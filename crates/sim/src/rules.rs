//! Turn rules (slice S2): one pressed Key Input = one turn =
//! one flush (a Delta, or a fresh Snapshot on a map shift).
//!
//! Key map (key_code is the key's Unicode char, as in the
//! samples where 105 = 'i'):
//! - Movement: vi-keys `h` west, `j` south, `k` north, `l` east,
//!   `y` northwest, `u` northeast, `b` southwest, `n` southeast;
//!   `w` north and `a` west remain as aliases.
//! - `.` or ` ` waits.
//! - `o` / `c` arm a pending Open / Close, `s` arms a pending
//!   Bash (S6): the NEXT movement-direction key applies the
//!   action to the adjacent tile in that direction instead of
//!   moving (CDDA's `o`/<dir> pattern). Arming does not
//!   consume a turn and produces no message; any non-direction
//!   key cancels the pending action (and is then processed as
//!   its own key). A direction key that applies a pending
//!   action still consumes the turn.
//! - `g` / `d` / `D` open the Lane M1 pickup / drop /
//!   drop-to-adjacent SELECTOR menus (S6 rules, M1 menus;
//!   see below): Enter confirms and executes, one turn.
//! - `P` opens the message log; `e` examines (Lane P5,
//!   decision D3=A): CDDA's model — auto-select when exactly
//!   one valid target is adjacent, a direction prompt when
//!   several are, a "nothing nearby" message when none are;
//!   never a turn.
//! - `>` descends and `<` ascends (S8; see below).
//! - Any other pressed key consumes a turn with no effect. Key
//!   releases and non-Key inputs are not turns at all: no state
//!   change, no reply.
//!
//! **Keymap settlement (S6):** the action keys are the game's
//! own defaults from 0.I-1 `data/raw/keybindings.json` —
//! `smash` = `s`, `pickup` = `g`, `drop` = `d`, matching
//! `open` = `o` / `close` = `c` from S2. Where a real binding
//! collides with a movement alias, the real binding wins:
//! S2's WASD aliases `s` (south) and `d` (east) are REMOVED
//! (south is `j`, east is `l`); `w`/`a` stay because they
//! collide only with actions the sim does not model (wear /
//! apply). Gates written against the old aliases were amended
//! with the reason recorded in place.
//!
//! **Lane M2 amendment (2026-12-01):** the sim now models
//! wear and apply, so the settlement's condition for keeping
//! `w`/`a` no longer holds: `w` is the game's `wield` binding
//! and `a` its `activate` (apply) binding, and both aliases
//! are REMOVED the same way (north is `k`, west is `h`). The
//! full M2 verb keyset — `w` wield, `W` wear, `T` take off,
//! `E` consume, `a` apply, `R` read, `(` disassemble, `t`
//! throw, `f` fire, `|` wait, `$` sleep — is the DEFAULTMODE
//! keybindings.json set; execution rules are docs/test-sim-
//! engine.md §3.2's M2b section. Gates written against the
//! `w`/`a` aliases were amended with the reason recorded in
//! place, per the S6 precedent.
//!
//! Passability: CDDA's own rule, `map::move_cost_ter_furn`
//! (src/map.cpp at the pinned commit): terrain `move_cost` == 0
//! blocks; furniture `move_cost_mod` < 0 blocks; otherwise the
//! tile is passable iff terrain cost + furniture modifier > 0.
//! Plus the sim's creature rule: no stepping onto an occupied
//! tile. Bumping a closed door therefore blocks (t_door_c has
//! move_cost 0) and does NOT auto-open, per the §5 example —
//! the step is blocked but the turn is still consumed.
//!
//! History: S2 originally used the WALL hot-flag + `open_result`
//! + creature rule, which diverged from the game — `t_tree`,
//! `t_window` and `t_chainfence` carry neither a WALL flag nor
//! an open_result in the real data, so all three were walk-
//! through. The movecost rule replaced it 2026-11-23 (Joey's
//! call); the regression gate is `movecost_passability` in
//! tests/turn_gate.rs, which fails on the old rule. The cost
//! also scales turn length (see the Phase 11 follow-up
//! section below).
//!
//! S6 additions:
//! - **Bash (`s` + direction):** the adjacent tile advances
//!   ONE step along its bash chain. Resolution mirrors
//!   upstream `map::bash_ter_furn` (0.I-1 src/map.cpp:3932+):
//!   furniture is smashed first when the tile has any — a
//!   furniture def's `bash_result` (furn_set) becomes the new
//!   furniture, `"f_null"` removes it; terrain otherwise —
//!   its `bash_result` (ter_set) becomes the new terrain, and
//!   `"t_null"` destroys the tile to `t_open_air` (upstream
//!   `ter_set(p, ter_t_open_air)` when the result id is null,
//!   map.cpp:4203). Two named simplifications: (1) the sim
//!   has no strength stat, so one bash = one chain step,
//!   deterministic — upstream rolls `strength + damage >=
//!   str_max` with damage accruing across attempts; (2) a
//!   furniture def with NO `bash_result` is REMOVED outright
//!   (plan §3.2's rule) where upstream's missing bash spec
//!   falls through to the terrain — the plan's rule is the
//!   one the gates pin. Terrain with no `bash_result` is
//!   unbashable: a no-op, turn still consumed. A successful
//!   bash queues exactly one HitFlash + one Sound
//!   (`"smash_success"`, upstream's success sound id,
//!   map.cpp:4108) at the target tile. Bashing a creature's
//!   tile is out of scope (the bump attack owns creature
//!   tiles — the bash is a no-op), and so is bashing a tile
//!   holding a vehicle part (vehicle damage has its own
//!   entry point, `World::damage_vehicle_part`).
//! - **Pickup (`g`) / drop (`d`)**, own tile only (CDDA's
//!   adjacent-pickup UI is out of scope): pickup takes ONE
//!   unit from a chosen stack of the tile's pile and the
//!   unit joins the carried list (so the S4 inventory UI
//!   shows it). Drop removes one unit from a chosen carried
//!   stack onto the target tile: it merges into the pile's
//!   stack of that kind when one exists, else starts a new
//!   stack (which becomes the pile's top).
//!   **Parity P3 amendment (2026-12-01, decision D4=A):**
//!   the ground model is a per-tile LIST of stacks (the
//!   pre-P3 model held one kind per tile), so the S6-era
//!   mixed-pile drop REFUSAL is retired — a drop always
//!   lands. The destruction gate's T8 mixed-pile pin was
//!   re-derived with the reason recorded in place.
//!   Empty-tile pickup and empty-hands drop are no-op
//!   turns.
//!   **Lane M1 amendment (2026-11-30):** `g`/`d` no longer
//!   execute instantly — they open selector menus (ui.rs
//!   Pickup / Drop), and Enter confirms the chosen stacks
//!   under these same rules (`confirm_selector`: one unit
//!   per chosen stack, one turn total, mark-based
//!   multi-select as the named simplification). `D`
//!   (drop_adj) runs the same selector, then a direction
//!   prompt drops onto the adjacent tile. The S6-era gates
//!   that drove `g`/`d` as instant keys (T8) were re-driven
//!   through the menus with the change recorded in place.
//!
//! S8 additions:
//! - **Stairs / z-move (`>` / `<`):** `>` descends, `<`
//!   ascends — CDDA's own convention (0.I-1 src/action.cpp:
//!   498-501 maps the `move_down` / `move_up` actions;
//!   src/mapdata.h:184-185 documents the stair flags with
//!   exactly these keys). The move is legal only while
//!   standing on a tile whose terrain OR furniture def
//!   carries the matching flag — GOES_DOWN for `>`, GOES_UP
//!   for `<` (upstream's gate is `game::move_vertical`'s
//!   `has_flag(TFLAG_GOES_DOWN/GOES_UP, pos)` test,
//!   game.cpp:12430 / 12336, over ter_furn_flag, so both
//!   layers count). The destination is the same (x, y) one
//!   level over (upstream's `stairs` is `pos.xy()` at
//!   `pos.z() + movez`); the sim's landing rule: the
//!   destination must exist, be passable by the usual
//!   movecost rule, be unoccupied, and its terrain must not
//!   be NO_FLOOR (you land on a floor/stair, not into open
//!   air — the stair tiles themselves are floors). Anything
//!   else is a no-op turn (the attempted-action convention).
//!   Upstream's climbing fallback (no stair flag: climb
//!   checks, wall cling, swimming) is NOT modelled — the
//!   sim's rule is the stair path only, named here. A z
//!   change crosses a submap boundary (the submap index
//!   includes z), so the flush rides the existing map-shift
//!   path: fresh Snapshot, epoch + 1 — the contract's
//!   "snapshot window recentres", in the sim's no-culling
//!   form (a Snapshot carries all scene submaps).
//!
//! S9 additions (driving, T13):
//! - **Boarding:** upstream, stepping onto a tile whose
//!   vehicle part carries `VPFLAG_BOARDABLE` boards the
//!   avatar (`avatar_action::move` checks
//!   `part_with_feature(VPFLAG_BOARDABLE)` at the destination
//!   and calls `map::board_vehicle`, 0.I-1
//!   src/avatar_action.cpp:653-672; stepping off unboards
//!   first, :654-656). The real part flags (data/json/
//!   vehicleparts): seat = [SEAT, BOARDABLE, CARGO, BELTABLE],
//!   door = [..., OBSTACLE, OPENABLE, BOARDABLE, ...], trunk =
//!   [CARGO, ..., BOARDABLE], controls = [CONTROLS, NEED_LEG,
//!   ...] — the importer carries VehiclePart flag strings
//!   since S9, and [`World::vehicle_part_with_flag_at`] reads
//!   them. Named simplification: upstream passability is
//!   per-part (OBSTACLE / CARGO_PASSABLE / aisle parts let you
//!   walk through a vehicle); the sim's rule is
//!   boardable-or-blocked for entering, plus free walking
//!   between tiles of the SAME vehicle once boarded (the
//!   player is inside it). Creature passability is unchanged:
//!   `World::passable` still blocks every vehicle-part tile
//!   for everyone, and `try_move` applies the boarding
//!   exception for the player only, before consulting it.
//! - **Control (`^`):** CDDA's `control_vehicle` action
//!   (data/raw/keybindings.json: id "control_vehicle",
//!   bindings "^" / Shift+6), handled by
//!   `game::control_vehicle` (src/game.cpp:5931+): it
//!   requires the avatar in a vehicle with a CONTROLS part
//!   at their mount (`avail_part_with_feature(mount,
//!   "CONTROLS")`); with the engine off the first press
//!   starts the engines, and control proper is
//!   `vehicle::player_in_control` (src/vehicle.cpp:279).
//!   Named simplification: the sim folds engine-start +
//!   taking control into ONE '^' press (engine_on = true and
//!   controlling set together), and a second '^' releases
//!   the controls (cruise/velocity untouched — the vehicle
//!   rolls on and slows by drag, see motion below). Boarded
//!   without a CONTROLS part at the player's tile, '^' is a
//!   no-op turn with the message "You can't drive the
//!   vehicle from here."; off-vehicle it is a silent no-op
//!   turn.
//! - **pldrive routing:** upstream, when the avatar has
//!   vehicle control, movement actions call
//!   `pldrive(get_delta_from_movement_action(act))` instead
//!   of stepping (src/handle_action.cpp:2360-2367), and
//!   `handle_action::pldrive` (src/handle_action.cpp:500-577)
//!   re-checks CONTROLS at the player's part before
//!   `veh->pldrive(p.x(), p.y(), p.z())`. The sim mirrors
//!   that shape: while controlling, direction keys (vi-keys
//!   and arrows) call [`World::pldrive`] and flush a turn;
//!   '.'/' ' wait (the vehicle still rolls); '>'/'<' are
//!   no-op turns (upstream only rotorcraft use them under
//!   control); '^' releases; every other action key
//!   (o/c/s/g/d) is a no-op turn — upstream blocks most
//!   actions while driving, and the sim keeps the set closed
//!   rather than modelling each. The UI-open keys (i/&/;) are
//!   NOT turns and stay live while controlling, as do the
//!   pending-action cancellation and Esc (Esc never releases
//!   the controls).
//! - **`vehicle::pldrive`** (src/vehicle_move.cpp:1427+):
//!   steering sets `turn_dir` by `steer_increment` per unit
//!   of trn (steer_increment = 15_degrees, src/vehicle.h:88;
//!   trn = dx, so east/'l' = +15°); a nonzero acceleration
//!   calls `cruise_thrust(-acceleration * 400)`
//!   (src/vehicle_move.cpp:635+: cruise_velocity += amount,
//!   clamped to the vehicle's max_vel / max_rev_vel). Screen
//!   north is dy = -1, so 'k' gives acceleration -1 and
//!   cruise += 400; 'j' gives -400. The sim's caps are the
//!   named constants [`CRUISE_FORWARD_MAX`] /
//!   [`CRUISE_REVERSE_MAX`] — stand-ins for engine-power
//!   max_vel/max_rev_vel, which the def table does not carry.
//!   NOT modelled (named non-goals): steering fumbles, the
//!   driving skill, skidding — the sim has no driving
//!   skill/stat model, the same family as the no-strength
//!   bash simplification.
//! - **Motion (`tick_vehicles`, once per elapsed second):**
//!   upstream, `vehicle::gain_moves` (src/vehicle.cpp:6478+)
//!   moves velocity toward cruise_velocity under thrust when
//!   player-controlled, and drag slows an uncontrolled
//!   vehicle; `vehicle::move` (src/vehicle_move.cpp:~1837+)
//!   spends the second's travel budget: of_turn = 1 +
//!   of_turn_carry, turn_cost = vmiph_per_tile / |velocity|
//!   (vmiph_per_tile = 400.0, src/vehicle.h:86), displacing
//!   one tile per turn_cost along the tileray of turn_dir
//!   (face follows on displacement); |velocity| < 20 stops.
//!   The sim compresses thrust and drag to one rate
//!   ([`VEHICLE_SPEED_STEP`] vmiph per second toward the
//!   target — cruise when this vehicle is the controlled one
//!   with its engine on, else 0) and keeps the displacement
//!   math exact. Collisions are checked tile-by-tile before
//!   each step (tile exists, move cost > 0, no creature, no
//!   part of a DIFFERENT vehicle); a collision zeroes
//!   velocity + cruise, queues one HitFlash at the first
//!   blocking part tile and the message "The {name}
//!   crashes!" — part damage is NOT modelled (upstream
//!   collision damage is its own system; named scope cut).
//!   A boarded player rides the part they stand on: their
//!   new position is recomputed from that part's mount at
//!   the new origin/facing, NOT by the rigid delta (wrong
//!   when the facing changes).
//!
//! Movecost time scaling (Phase 11 follow-up, 2026-11-24):
//! - **Model.** Upstream runs on move points: 1 calendar
//!   turn = 1 second = 100 points (`time_duration::
//!   from_moves(t) = t/100` turns, `from_seconds(t) = t`
//!   turns — src/calendar.h:216-222); `do_turn()` advances
//!   `calendar::turn += 1_turns` once per call (src/
//!   do_turn.cpp:475) and each creature's points replenish
//!   by its speed per second (`moves += get_speed()`,
//!   src/creature.cpp:388). A walking step deducts
//!   `run_cost(combined_movecost(from, to))` points
//!   (src/game.cpp:10804-10814); `combined_movecost`
//!   (src/map.cpp:2466-2488) is `(cost_from + cost_to) *
//!   mult / 2` over the tiles' raw JSON costs, mult 50
//!   cardinal / 71 diagonal. The sim's avatar is the
//!   unmodified baseline (speed 100, `run_cost` the
//!   identity), so a floor->floor step costs exactly 100
//!   points. The player acts while their balance is > 0
//!   (src/do_turn.cpp:564-605); when a step drives it to
//!   <= 0, more do_turns elapse before the next action —
//!   the sim carries the balance across actions
//!   (`World::move_balance`, `spend_move_points`) and
//!   `flush_turn` lives through one second per refill, so
//!   upstream's aggregate timing is exact: cost-250 steps
//!   alternate 2 s / 3 s from a full balance.
//! - **Per-second systems.** Fields and creatures tick
//!   once per do_turn upstream (`m.process_fields()`,
//!   src/do_turn.cpp:655; `monmove()`, :666) — i.e. once
//!   per elapsed SECOND, not once per player action — so
//!   a 3-second step gives the world 3 field ticks and 3
//!   creature rounds, and weather-script entries fire at
//!   their absolute calendar turn inside the span. (At
//!   the 1-second span of every other action this is
//!   indistinguishable from the old per-action tick.)
//!   Creature MOVEMENT within a round still uses the
//!   sim's per-round rule (one tile, S5) — creature move
//!   points/speeds are not modelled, named here.
//! - **Scope.** ONLY successful movement steps spend
//!   points: horizontal steps by the formula above, and
//!   stair z-moves at `move_vertical`'s base 100 points
//!   (`int move_cost = 100`, src/game.cpp:12331, deducted
//!   at :12621; the +500 climbing surcharges belong to
//!   the unmodelled climbing fallback). Everything else
//!   stays exactly 1 s and never touches the balance:
//!   waits, Open/Close, Bash, pickup/drop, bump attacks,
//!   blocked steps, no-op keys. Upstream gives several of
//!   those their own point costs (a wait deducts
//!   `get_speed()` = 100, src/avatar_action.cpp:529;
//!   pickup deducts the item's obtain cost, :1192) — at
//!   the baseline avatar those are all 100-point actions
//!   whose timing equals the sim's flat 1 s anyway; the
//!   follow-up's scope was the terrain-driven scaling,
//!   and melee/weapon costs are outside the sim's
//!   fixed-damage abstraction. Gate:
//!   tests/movecost_time_gate.rs.
//!
//! S5 additions:
//! - **Bump attack:** stepping into a creature's tile is a
//!   melee attack (CDDA's rule), not a step: the creature
//!   takes `PLAYER_MELEE_DAMAGE`, a HitFlash rides the flush,
//!   the player does not move, the turn is consumed.
//! - **Creature phase** (after the player's action, once per
//!   turn, creatures in id order): a creature adjacent to the
//!   player attacks (its def's expected melee damage; player
//!   hp_frac falls; HitFlash + Sound effects); else if it can
//!   see the player (flood LOS + the player's tile lit !=
//!   BLANK in the computed cache) it takes one greedy 8-way
//!   chase step minimising Chebyshev distance, under the same
//!   passability as the player (it cannot open doors and
//!   cannot enter occupied tiles); else it wanders one seeded
//!   step or stays. Death (HP <= 0, from any source) removes
//!   the entity and drops a corpse item — see
//!   `World::damage_entity`.
//! - **Field phase** (before the creature phase): fire and
//!   smoke tick — see `tick_fields` for the rule set and its
//!   upstream grounding. Field damage lands here, so a
//!   creature killed by its fire does not act that turn.
//!
//! S4 routing (plan §2.7/§3.3): inputs route by the UI mode.
//! - In `UiInput` mode, Key/MouseButton/Wheel inputs are
//!   consumed by the UI state machine (`crate::ui`): a change
//!   publishes exactly one UiFrame; the world does NOT change
//!   and no turn is consumed. Movement keys move the list /
//!   look cursor — never the player (gate T2).
//!   The execution intercepts are the exceptions (selector
//!   confirm, verb/action confirm, targeting, wait, and —
//!   slice 3 — Enter in Crafting, which crafts): those run
//!   world rules and flush a turn.
//! - In `MapInput` mode, the UI-open bindings (`i` Inventory,
//!   `&` Crafting, `;` LookAround) are not turns either: they
//!   publish one UiFrame and nothing else. Lane M1 adds the
//!   same class: `P` MessageLog, `g`/`d`/`D` selectors, and
//!   `e` Examine (Lane P5: CDDA's target-set model —
//!   auto-select / direction prompt / "nothing nearby"
//!   message; the M1 panel state is retired). All other
//!   pressed Keys follow the S2/S3 turn rules below.
//! - Text inputs never drive the world: the Key channel
//!   carries actions (the engine sends both for printable
//!   keys), and the sim's UI states have no text fields — Text
//!   is accepted and ignored in both modes, so a Key+Text pair
//!   can never double-drive anything. ONE exception (slice
//!   8): a Text input `menu-action:<element-id>` is a Modern
//!   document click with no CDDA key (section toggle, tab /
//!   row / part selection, can-craft checkbox, requirements
//!   close) and dispatches through the display-model methods
//!   in the open menu's effective Modern style only; Classic
//!   ignores it, and every other Text keeps the rule above.
//! - MouseButton in MapInput: the engine does not forward
//!   terrain clicks as Inputs (it picks and answers with a
//!   PickResult message instead — gate 4.11); panel clicks do
//!   arrive, and the sim's panels are display-only, so they
//!   are accepted and ignored. MouseMove/Focus likewise.

use std::collections::HashMap;

use proto::{
    EffectEventT, EffectKind, InputKind, InputT, LitLevel, MessageT, MsgCategory, MsgSegKind,
    UiMode, Vec3iT,
};

use crate::defs::{Def, DefRegistry, Kind};
use crate::ui::{ItemVerb, LogSegment, MsgClass, UiState};
use crate::visibility;
use crate::world::World;

/// The player's bump-attack damage (S5 sim constant): a
/// fixed melee value, roughly an unarmed hit — CDDA derives
/// the avatar's melee damage from stats/skills/equipment,
/// none of which the sim models; the constant is named here
/// so gates can do exact HP arithmetic (mon_zombie: 80 HP =
/// 10 bumps).
pub const PLAYER_MELEE_DAMAGE: i32 = 8;

/// CDDA format_money over cents ("$1.23").
fn money_str(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let a = cents.abs();
    format!("{sign}${}.{:02}", a / 100, a % 100)
}

/// The throw/fire targeting range cap, in tiles (Euclidean)
/// — Lane M2b's named simplification: the imported gun
/// summary carries no range field and upstream's thrown
/// range is a strength formula the sim has no stats for, so
/// both verbs share one flat cap rather than an invented
/// per-item model. Targets beyond it refuse, no turn.
pub const TARGET_MAX_RANGE: i32 = 12;

/// Fire damage per turn to a creature (or the player)
/// standing in fd_fire, by intensity 1..=3 (S5): upstream
/// rolls rng(2,6) / rng(6,12) / rng(10,20) plus a flat 3 for
/// flesh creatures (0.I-1 map_field.cpp, the creature
/// field-effects section of `field_processor_fd_fire`'s
/// file — `cur_field_type == fd_fire` in the damage loop);
/// the sim deals the expectations 3+4 / 3+9 / 3+15. No
/// material/armour model (the registry carries neither), and
/// the FIREPROOF/FIREY exemption is not applied — monster
/// flag strings are not in the def table (the importer
/// carries flags for terrain/furniture only).
pub const FIRE_DAMAGE: [i32; 3] = [7, 12, 18];
/// Turns of burning between intensity growth steps (S5).
pub const FIRE_GROW_EVERY: i32 = 8;
/// Turns between intensity decay steps once fuel is gone.
pub const FIRE_DECAY_EVERY: i32 = 6;
/// Fuel (turns) a fire draws from its tile, by flammability
/// class: FLAMMABLE / FLAMMABLE_ASH tiles feed a fire for
/// FUEL_FLAMMABLE turns; FLAMMABLE_HARD-only tiles burn
/// slower and longer (upstream consumes their fuel at
/// one_in(3) per turn vs every turn); a non-flammable tile
/// gives FUEL_NONE — "nothing to burn = fire should be dying
/// out faster" (map_field.cpp, fd_fire processor). Upstream
/// fuel is measured in field age (tens of minutes); the sim
/// compresses the timescale so a cabin fire lives and dies
/// inside a gate's horizon — the shape (grow while fuelled,
/// decay when spent, intensity caps from burning neighbours)
/// is upstream's, the constants are the sim's.
pub const FUEL_FLAMMABLE: i32 = 90;
/// See `FUEL_FLAMMABLE`.
pub const FUEL_HARD: i32 = 150;
/// See `FUEL_FLAMMABLE`.
pub const FUEL_NONE: i32 = 8;
/// Turns before an undrifted smoke entry loses an intensity
/// level (the sim's stand-in for fd_smoke's 2-minute
/// half-life at gate timescale).
pub const SMOKE_DECAY_EVERY: i32 = 12;
/// HitFlash / melee Sound duration on the wire (ms).
pub const HIT_EFFECT_MS: u32 = 100;

/// Cruise ceiling in vmiph (S9): the sim's stand-in for a
/// vehicle's engine-power `max_vel` in upstream's
/// `cruise_thrust` clamp (vehicle_move.cpp:635+) — the def
/// table carries no engine power, so the cap is a named sim
/// constant: 8 throttle steps of 400.
pub const CRUISE_FORWARD_MAX: i32 = 3200;
/// Cruise reverse floor in vmiph (S9): the `max_rev_vel`
/// stand-in, 2 throttle steps of 400.
pub const CRUISE_REVERSE_MAX: i32 = -800;
/// Throttle step in vmiph (S9): upstream's pldrive calls
/// `cruise_thrust(-acceleration * 400)` per input
/// (vehicle_move.cpp:1427+), so one key press is ±400.
pub const CRUISE_STEP: i32 = 400;
/// Steering step in degrees (S9): upstream's
/// `steer_increment` (15_degrees, vehicle.h:88).
pub const STEER_STEP_DEG: f32 = 15.0;
/// Velocity approach rate in vmiph per second (S9):
/// `gain_moves`' thrust and the uncontrolled slowdown drag
/// compressed to one rate (see the module docs).
pub const VEHICLE_SPEED_STEP: i32 = 400;
/// Tiles-per-hour cost of one tile of travel (S9):
/// upstream's `vmiph_per_tile` (400.0, vehicle.h:86) — a
/// vehicle at velocity V vmiph crosses V / 400 tiles per
/// second.
pub const VMIPH_PER_TILE: f32 = 400.0;

/// The 8 movement directions in fixed (row-major) order —
/// every neighbour scan in the turn rules uses this order,
/// so seeded-RNG draws and tie-breaks are deterministic.
pub const DIRS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// The sim's wind: a single downwind step, +x. The sim has
/// no weather wind model — the EnvironmentUpdate carries the
/// fixture constants (5 mph, wind_dir_deg 90; see
/// environment.rs) — and 90 degrees maps to the vector (1, 0)
/// by the game's own `convert_wind_to_coord` (0.I-1
/// weather.cpp:852-863: the 60..120 band yields (1, 0)).
pub const WIND_STEP: (i32, i32) = (1, 0);

fn v3(pos: [i32; 3]) -> Vec3iT {
    Vec3iT {
        x: pos[0],
        y: pos[1],
        z: pos[2],
    }
}

/// A HitFlash at a tile: effect id "hit" (the transient
/// system's recognised id — crates/transient gate
/// convention), from == to == the struck tile. `delay_ms`
/// starts the flash late: a projectile's impact flash is
/// delayed by the flight time, so it appears when the
/// projectile arrives, not when the shot is fired (a muzzle
/// panel at +30 ms shows no hit flash yet). Instant hits
/// (melee, bash, crash) pass 0.
fn hit_flash(pos: [i32; 3], delay_ms: u32) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = EffectKind::HitFlash;
    e.effect_id = Some("hit".to_string());
    e.from_pos = Some(v3(pos));
    e.to_pos = Some(v3(pos));
    e.duration_ms = HIT_EFFECT_MS;
    e.delay_ms = delay_ms;
    e
}

/// A melee Sound: from the attacker to the struck tile.
/// Sound ids are soundpack strings upstream (no closed set);
/// the sim's is "melee_hit".
fn melee_sound(from: [i32; 3], to: [i32; 3]) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = EffectKind::Sound;
    e.effect_id = Some("melee_hit".to_string());
    e.from_pos = Some(v3(from));
    e.to_pos = Some(v3(to));
    e.duration_ms = HIT_EFFECT_MS;
    e
}

/// A bash Sound at the smashed tile: upstream plays the
/// success sound AT the bashed position
/// (`sounds::sound(p, ..., "smash_success")`, map.cpp:4108),
/// so from == to == the target.
fn bash_sound(pos: [i32; 3]) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = EffectKind::Sound;
    e.effect_id = Some("smash_success".to_string());
    e.from_pos = Some(v3(pos));
    e.to_pos = Some(v3(pos));
    e.duration_ms = HIT_EFFECT_MS;
    e
}

/// Melee scratch duration on the wire (ms — D7's assistant
/// default, ~180 ms).
pub const SCRATCH_MS: u32 = 180;
/// Bullet flight time per tile (ms — D7's assistant default).
pub const BULLET_MS_PER_TILE: u32 = 35;
/// Bullet duration clamp (ms — D7: [80, 400]).
pub const BULLET_MS_MIN: u32 = 80;
pub const BULLET_MS_MAX: u32 = 400;
/// Thrown-item flight time per tile (ms — D7's assistant
/// default, ~80 ms/tile: a thrown rock is slow enough to
/// follow, a bullet is not).
pub const THROWN_MS_PER_TILE: u32 = 80;
/// Muzzle flash duration (ms — assistant default: a brief
/// bloom at the shooter, gone before the tracer arrives).
pub const MUZZLE_MS: u32 = 60;

/// A melee scratch from the attacker to the victim: kind
/// `MeleeSlash`, id `melee_scratch` (the slice-1 wire
/// convention). The transient system derives the slash axis
/// from from -> to; a zero-length scratch is degenerate input
/// and falls back to a plain HitFlash there, never here.
fn melee_scratch(from: [i32; 3], to: [i32; 3]) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = EffectKind::MeleeSlash;
    e.effect_id = Some("melee_scratch".to_string());
    e.from_pos = Some(v3(from));
    e.to_pos = Some(v3(to));
    e.duration_ms = SCRATCH_MS;
    e
}

/// A muzzle flash: kind Projectile, id `muzzle_flash`,
/// from = shooter, to = target — the shot direction, so the
/// engine can seat the star forward of the shooter at the
/// muzzle (a point flash at the shooter tile would sit
/// behind the player billboard). The transient system
/// derives the flash axis from from -> to; the quad's long
/// spike points forward along it.
fn muzzle_flash(from: [i32; 3], to: [i32; 3]) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = EffectKind::Projectile;
    e.effect_id = Some("muzzle_flash".to_string());
    e.from_pos = Some(v3(from));
    e.to_pos = Some(v3(to));
    e.duration_ms = MUZZLE_MS;
    e
}

/// A projectile event (bullet / thrown): kind Projectile,
/// from the shooter, to the impact tile. The sim's ammo has
/// no flame/shrapnel types, so a fired round is always id
/// `bullet`; the fork maps real ammo types to
/// `bullet_flame` / `bullet_shrapnel` in slice 5.
fn projectile_event(id: &str, from: [i32; 3], to: [i32; 3], duration_ms: u32) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = EffectKind::Projectile;
    e.effect_id = Some(id.to_string());
    e.from_pos = Some(v3(from));
    e.to_pos = Some(v3(to));
    e.duration_ms = duration_ms;
    e
}

/// Euclidean tile distance between two tiles (the flight
/// length the wire durations are computed from).
fn flight_len(from: [i32; 3], to: [i32; 3]) -> f32 {
    let (dx, dy) = ((to[0] - from[0]) as f32, (to[1] - from[1]) as f32);
    (dx * dx + dy * dy).sqrt()
}

/// Bullet flight time for a flight length: ~35 ms/tile,
/// clamped to [80, 400] (D7).
fn bullet_duration_ms(dist: f32) -> u32 {
    ((dist * BULLET_MS_PER_TILE as f32) as u32).clamp(BULLET_MS_MIN, BULLET_MS_MAX)
}

/// Thrown flight time for a flight length: ~80 ms/tile, in
/// whole tiles, floored at 80 ms (D7).
fn thrown_duration_ms(dist: f32) -> u32 {
    ((dist.ceil() as u32) * THROWN_MS_PER_TILE).max(THROWN_MS_PER_TILE)
}

/// Tiles on the straight 2D flight from `from` to `to`
/// (Bresenham, same z — the sim's flights are flat; the
/// fork's real ballistics walk 3D, but the sim never changes
/// z mid-flight).
fn line_tiles(from: [i32; 3], to: [i32; 3]) -> Vec<[i32; 3]> {
    let (mut x, mut y) = (from[0], from[1]);
    let dx = (to[0] - from[0]).abs();
    let dy = -(to[1] - from[1]).abs();
    let sx = (to[0] - from[0]).signum();
    let sy = (to[1] - from[1]).signum();
    let mut err = dx + dy;
    let mut out = vec![from];
    while x != to[0] || y != to[1] {
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
        out.push([x, y, from[2]]);
    }
    out
}

/// D6, melee: emit the scratch when the victim is seen or is
/// the player — an unseen attacker still reads, because the
/// player feels where the hit came from. `visible` is the last
/// recomputed visible set: for player actions it is the
/// pre-flush set (positions have not moved this turn); for
/// creature attacks it is the fresh set the flush recomputed
/// before `tick_creatures`.
fn melee_visible(
    victim: [i32; 3],
    player_pos: Option<[i32; 3]>,
    visible: &std::collections::HashSet<[i32; 3]>,
) -> bool {
    Some(victim) == player_pos || visible.contains(&victim)
}

/// D6, projectiles: emit when any point of the flight is
/// seen, or when the shooter or the target is the player.
fn projectile_visible(
    from: [i32; 3],
    to: [i32; 3],
    player_pos: Option<[i32; 3]>,
    visible: &std::collections::HashSet<[i32; 3]>,
) -> bool {
    if Some(from) == player_pos || Some(to) == player_pos {
        return true;
    }
    line_tiles(from, to).iter().any(|t| visible.contains(t))
}

/// Chebyshev distance (8-way movement's natural metric).
fn chebyshev(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs()).max((a[2] - b[2]).abs())
}

/// Whether a def carries a flag (Lane P5's examine model).
fn has_flag(def: Option<&crate::defs::Def>, flag: &str) -> bool {
    def.is_some_and(|d| d.flags.iter().any(|f| f == flag))
}

/// Whether a def's `examine_action` resolves to a real
/// actor (0.I-1 mapdata.cpp's can_examine + iexamine's
/// function table): absent, "none" and "invalid" do not
/// count; every other named actor counts (the harvest
/// actors' state-dependence is not modelled — see
/// `World::can_examine_at`).
fn examine_action_resolves(def: Option<&crate::defs::Def>) -> bool {
    matches!(def.and_then(|d| d.examine_action.as_deref()),
        Some(a) if a != "none" && a != "invalid")
}

/// An armed Open/Close/Bash awaiting its direction key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingAction {
    Open,
    Close,
    Bash,
    /// Examine (Lane P5, decision D3=A): armed by `e` only
    /// when several valid examine targets are adjacent; a
    /// direction key examines that tile if it is in the
    /// valid set (`.`/` ` = the player's own tile), any
    /// other direction ends the prompt silently. Examining
    /// is NOT a turn.
    Examine,
    /// Drop-to-adjacent (Lane M1): armed by confirming the
    /// `D` selector; a direction key drops the chosen stacks
    /// (in `World::pending_drop`) onto the adjacent tile and
    /// flushes the turn.
    DropAdjacent,
    /// Modern drop-to-adjacent (FO4 transfer rework): armed
    /// by `D` itself; the direction key picks the tile, then
    /// the transfer screen opens on it. Not a turn.
    TransferAdjacent,
}

/// Advanced-inventory execution actions (slice 3): the
/// ADVANCED_INVENTORY keys that execute world rules,
/// dispatched centrally in `execute_adv_action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdvAction {
    MoveSingle,
    MoveStack,
    MoveAll,
    MoveSome,
    Unload,
    ToggleAutoPickup,
    ExamineContents,
}

/// Movement direction (dx, dy) for a key char, if it is one.
/// The vi-keys are the full set. The WASD aliases are GONE
/// (Lane M2 amendment to the S6 keymap settlement — see the
/// module docs): `s` and `d` became the game's smash/drop
/// keys in S6, and `w` (wield) and `a` (apply) are real
/// DEFAULTMODE bindings the sim now models, so per the
/// settlement's own rule — "where a real binding collides
/// with a movement alias, the real binding wins" — the
/// aliases yield. North/west remain on `k`/`h`.
/// Move points a step from one tile to the next costs
/// (movecost time scaling): upstream's `map::
/// combined_movecost` (0.I-1 src/map.cpp:2466-2488) over
/// the two tiles' raw costs — `(cost_from + cost_to) *
/// mult / 2` with mult = 50 for a cardinal step and 71
/// for a diagonal (the trigdist table {0, 50, 71, 100}:
/// 100% / 141% of the two-tile average). The walking code
/// deducts `run_cost(that value)` (src/game.cpp:10804-
/// 10814); for the sim's unmodified baseline avatar
/// `run_cost` (src/character.cpp:10363) returns it
/// unchanged — its diagonal divide/re-multiply by sqrt(2)
/// cancels against the mult table and it has no cost
/// effects to apply. Floor (raw 2) to floor is therefore
/// (2+2)*50/2 = 100 points = exactly 1 second.
fn step_move_points(cost_from: i32, cost_to: i32, dir: (i32, i32)) -> i32 {
    let mult = if dir.0 != 0 && dir.1 != 0 { 71 } else { 50 };
    (cost_from + cost_to) * mult / 2
}

pub fn direction_for_key(key: char) -> Option<(i32, i32)> {
    Some(match key {
        'h' => (-1, 0),
        'j' => (0, 1),
        'k' => (0, -1),
        'l' => (1, 0),
        'y' => (-1, -1),
        'u' => (1, -1),
        'b' => (-1, 1),
        'n' => (1, 1),
        _ => return None,
    })
}

/// A def's transform string, with "" normalised to none (the
/// importer stores JSON null as None, but be liberal).
fn transform<'a>(def: &'a Def, which: fn(&Def) -> &Option<String>) -> Option<&'a str> {
    which(def).as_deref().filter(|s| !s.is_empty())
}

impl World {
    /// Drive one Input (in-process mode: no socket involved).
    /// Returns the input's message flush: a turn's Delta /
    /// Snapshot (+ LightUpdate / EnvironmentUpdate, S3), or a
    /// single UiFrame for a UI publish (S4), or an empty Vec
    /// when the input produces nothing (key release, an
    /// Open/Close arming key, an ignored input kind, a UI key
    /// that changed nothing). The server sends the returned
    /// messages verbatim; tests assert on them directly.
    pub fn apply_input(&mut self, reg: &DefRegistry, input: &InputT) -> Vec<MessageT> {
        match input.kind {
            InputKind::Key => {
                if !input.pressed {
                    return Vec::new();
                }
                self.apply_key(reg, input.key_code, input.modifiers)
            }
            InputKind::MouseButton => {
                if !input.pressed {
                    return Vec::new();
                }
                // Slice 9: a right-button press in Gameplay is
                // the contextual dropdown's anchor (Modern
                // only); the tile itself arrives as the
                // engine's terrain PickResult, which opens the
                // dropdown (world.rs `apply_pick_result`).
                // Classic parks nothing and the pick is
                // ignored there — right-click unchanged.
                if input.button == 2 && self.ui.state() == UiState::Gameplay {
                    if self.ui.modern_selectors() {
                        self.ui.set_pending_context_anchor((input.mouse_x, input.mouse_y));
                    }
                    return Vec::new();
                }
                if self.ui.mode() != UiMode::UiInput {
                    return Vec::new();
                }
                // Right button (upstream MOUSE_RIGHT = QUIT
                // in most menus): back out exactly as Escape
                // does — never a row selection. `apply_click`
                // is button-blind, so a right-click sent there
                // would wrongly SELECT the clicked row.
                // Every other value (0 = left, -1 = the schema
                // default for "none") keeps the old behaviour:
                // a click that selects. The engine always sets
                // the button explicitly (0/2); -1 only arrives
                // from senders that leave it unset.
                if input.button == 2 {
                    // Slice 8: MOUSE_RIGHT is QUIT in the
                    // manager contexts — route through the
                    // manager key path (save prompt etc).
                    if self.ui.state().is_manager() {
                        let view = self.ui_view(reg);
                        let (changed, action) = self.ui.apply_manager_key(
                            ui_share::input::KEY_ESCAPE,
                            &view,
                        );
                        if let Some(action) = action {
                            return self.execute_manager_action(reg, action);
                        }
                        if changed {
                            return self.ui_flush(reg);
                        }
                        return Vec::new();
                    }
                    // Slice 12: right-click backs out of
                    // debug/editmap through their own Esc.
                    // Slice 13: right-click is QUIT in the
                    // minigame contexts (MOUSE_RIGHT).
                    if self.ui.state().is_minigame() {
                        let (changed, action) = self
                            .ui
                            .apply_minigame_key(ui_share::input::KEY_ESCAPE);
                        if let Some(action) = action {
                            return self.execute_minigame_action(reg, action);
                        }
                        if changed {
                            return self.ui_flush(reg);
                        }
                        return Vec::new();
                    }
                    if matches!(
                        self.ui.state(),
                        UiState::DebugMenu
                            | UiState::DebugMode
                            | UiState::DebugPick
                            | UiState::EditMap
                    ) {
                        let view = self.ui_view(reg);
                        let (changed, action) = if self.ui.state() == UiState::EditMap {
                            self.ui.apply_editmap_key(ui_share::input::KEY_ESCAPE, &view)
                        } else {
                            self.ui.apply_debug_key(ui_share::input::KEY_ESCAPE, &view)
                        };
                        if let Some(action) = action {
                            return self.execute_debug_ui_action(reg, action);
                        }
                        if changed {
                            return self.ui_flush(reg);
                        }
                        return Vec::new();
                    }
                    let view = self.ui_view(reg);
                    let bounds = self.look_bounds();
                    if self
                        .ui
                        .apply_ui_key(ui_share::input::KEY_ESCAPE, &view, bounds)
                    {
                        if let Some(action) = self.ui.take_cg_pending() {
                            return self.execute_new_game_action(reg, action);
                        }
                        return self.ui_flush(reg);
                    }
                    return Vec::new();
                }
                let view = self.ui_view(reg);
                if self.ui.apply_click(input.mouse_x, input.mouse_y, &view) {
                    // Slice 13 board click may have exited a
                    // game (win/boom confirm click).
                    if let Some(action) = self.ui.take_minigame_pending() {
                        return self.execute_minigame_action(reg, action);
                    }
                    // Slice 10 click-parked action.
                    if let Some(action) = self.ui.take_cg_pending() {
                        return self.execute_new_game_action(reg, action);
                    }
                    if let Some(kind) = self.ui.mgr_open_pending() {
                        self.snapshot_manager(kind);
                    }
                    // Slice 8: clicking the selected
                    // manager row / a picker row confirms
                    // through the Enter key path itself.
                    if self.ui.state().is_manager()
                        && self.ui.take_mgr_click_confirm()
                    {
                        let view = self.ui_view(reg);
                        let (changed, action) = self.ui.apply_manager_key(
                            ui_share::input::KEY_ENTER,
                            &view,
                        );
                        if let Some(action) = action {
                            return self.execute_manager_action(reg, action);
                        }
                        if changed {
                            return self.ui_flush(reg);
                        }
                        return Vec::new();
                    }
                    // Transfer grid click: the click asked the
                    // world to execute (row = Enter, footer =
                    // TAKE ALL) — same paths as the keys.
                    // Slice 6 Modern grid clicks execute
                    // through the same paths as their keys.
                    if let Some(idx) = self.ui.take_context_click() {
                        return self.execute_context_entry(reg, idx);
                    }
                    match self.ui.take_remaining_click() {
                        Some(crate::ui::RemainingClick::ActionMenuEntry(idx)) => {
                            return self.execute_action_menu_entry(reg, idx);
                        }
                        Some(crate::ui::RemainingClick::BlindThrow) => {
                            return self.open_blind_throw(reg);
                        }
                        Some(crate::ui::RemainingClick::ConfirmTarget) => {
                            return self.confirm_targeting(reg);
                        }
                        Some(crate::ui::RemainingClick::SwitchAmmo) => {
                            return self.switch_ammo(reg);
                        }
                        Some(crate::ui::RemainingClick::SwitchMode) => {
                            return self.switch_mode(reg);
                        }
                        Some(crate::ui::RemainingClick::WaitEntry(idx)) => {
                            self.ui.set_cursor(idx);
                            return self.confirm_wait(reg, ui_share::input::KEY_ENTER);
                        }
                        Some(crate::ui::RemainingClick::RepairConfirm) => {
                            return self.confirm_repair(reg);
                        }
                        Some(crate::ui::RemainingClick::AdvMoveSingle) => {
                            return self
                                .execute_adv_action(reg, AdvAction::MoveSingle);
                        }
                        Some(crate::ui::RemainingClick::MissionObjective(id)) => {
                            return self.execute_mission_action(
                                reg,
                                crate::ui::MissionAction::SetObjective { id },
                            );
                        }
                        Some(crate::ui::RemainingClick::BionicToggle(index)) => {
                            return self.execute_bionic_action(
                                reg,
                                crate::ui::BionicAction::Toggle { index },
                            );
                        }
                        Some(crate::ui::RemainingClick::MutationToggle(index)) => {
                            return self.execute_mutation_action(
                                reg,
                                crate::ui::MutationAction::Toggle { index },
                            );
                        }
                        Some(
                            crate::ui::RemainingClick::ConstructionConfirm,
                        ) => {
                            let view = self.ui_view(reg);
                            let rows =
                                self.ui.construction_display_rows(&view);
                            if let Some(g) =
                                rows.get(self.ui.cursor()).cloned()
                            {
                                return self.execute_construction_action(
                                    reg,
                                    crate::ui::ConstructionAction::Confirm {
                                        group_id: g.group_id,
                                    },
                                );
                            }
                            return self.ui_flush(reg);
                        }
                        Some(crate::ui::RemainingClick::ZoneEdit) => {
                            // Enter shape: open the edit menu
                            // through the key path itself.
                            let view = self.ui_view(reg);
                            let (changed, action) = self.ui.apply_zones_key(
                                ui_share::input::KEY_ENTER,
                                &view,
                            );
                            if let Some(action) = action {
                                return self.execute_zone_action(reg, action);
                            }
                            if changed {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        Some(crate::ui::RemainingClick::ChatEntry(idx)) => {
                            return self.execute_chat_action(
                                reg,
                                crate::ui::ChatAction::Choose(idx),
                            );
                        }
                        Some(crate::ui::RemainingClick::ChatSelectEntry(idx)) => {
                            return self.execute_chat_select_action(
                                reg,
                                crate::ui::ChatSelectAction::Choose(idx),
                            );
                        }
                        Some(crate::ui::RemainingClick::DialogueResponse(idx)) => {
                            return self.execute_dialogue_action(
                                reg,
                                crate::ui::DialogueAction::Choose(idx),
                            );
                        }
                        Some(crate::ui::RemainingClick::NpcMenuEntry(idx)) => {
                            return self.execute_npc_menu_action(
                                reg,
                                crate::ui::NpcMenuAction::Choose(idx),
                            );
                        }
                        Some(crate::ui::RemainingClick::DebugConfirm) => {
                            let view = self.ui_view(reg);
                            let (changed, action) = self.ui.apply_debug_key(
                                ui_share::input::KEY_ENTER,
                                &view,
                            );
                            if let Some(action) = action {
                                return self.execute_debug_ui_action(reg, action);
                            }
                            if changed {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        Some(crate::ui::RemainingClick::EditConfirm) => {
                            return self.execute_edit_confirm(reg);
                        }
                        Some(crate::ui::RemainingClick::MinigameConfirm) => {
                            let (changed, action) = self
                                .ui
                                .apply_minigame_key(ui_share::input::KEY_ENTER);
                            if let Some(action) = action {
                                return self.execute_minigame_action(reg, action);
                            }
                            if changed {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        None => {}
                    }
                    match self.ui.take_transfer_click() {
                        Some(crate::ui::TransferClick::Enter) => {
                            return self.transfer_enter(reg);
                        }
                        Some(crate::ui::TransferClick::TakeAll) => {
                            return self.transfer_take_all(reg);
                        }
                        None => {}
                    }
                    return self.ui_flush(reg);
                }
                Vec::new()
            }
            InputKind::Wheel => {
                if self.ui.mode() != UiMode::UiInput {
                    return Vec::new();
                }
                // Slice 9: TARGET wheel cycles targets
                // (CDDA SCROLL_DOWN = NEXT_TARGET,
                // SCROLL_UP = PREV_TARGET).
                if self.ui.state() == UiState::Targeting && input.wheel_delta != 0 {
                    return self.execute_target_action(
                        reg,
                        if input.wheel_delta > 0 {
                            crate::aim::TargetAction::NextTarget
                        } else {
                            crate::aim::TargetAction::PrevTarget
                        },
                    );
                }
                let view = self.ui_view(reg);
                if self.ui.apply_wheel(input.mouse_x, input.mouse_y, input.wheel_delta, &view) {
                    return self.ui_flush(reg);
                }
                Vec::new()
            }
            InputKind::Text => {
                // Slice 8: only the `menu-action:<id>`
                // prefix is intercepted (Modern document
                // clicks with no CDDA key). Every other
                // Text input keeps its old meaning:
                // accepted, no effect, no reply (the
                // scenario runner's Text steps rely on
                // that).
                match input
                    .text
                    .as_deref()
                    .and_then(|t| t.strip_prefix("menu-action:"))
                {
                    Some(id) => {
                        let id = id.to_string();
                        self.apply_menu_action(reg, &id)
                    }
                    None => Vec::new(),
                }
            }
            // MouseMove, Focus: accepted, no effect, no reply.
            _ => Vec::new(),
        }
    }

    /// Slice 8/8b click dispatch: a Modern document click
    /// with no CDDA key arrives as a Text input
    /// `menu-action:<element-id>` (mouse-only actions:
    /// section toggles, tab/subtab/row/part selection,
    /// the can-craft checkbox, requirements close).
    /// Clicks WITH a CDDA key never come here — the
    /// payload's `action_keys` send the keys themselves
    /// (verb buttons Enter+hotkey, Craft Enter,
    /// favourite `*`, search `/`). Dispatch reuses the
    /// display-model methods exactly as the engine's
    /// in-process `forward_*_click` does, per open
    /// state, and only in that menu's effective Modern
    /// style — Classic ignores every menu-action (its
    /// grid clicks are MouseButton inputs, unchanged).
    /// A change publishes like any other UI input
    /// (`ui_flush`: HudView/MenuView/verdict + UiFrame);
    /// a no-op, unknown id, or Classic menu-action
    /// publishes nothing. Right-click row selection +
    /// Enter is engine-side (action + Enter key input),
    /// not here.
    /// Replay one Classic key through the one input path
    /// (detail buttons carrying that key; menu-action
    /// twins funnel here so logic never duplicates).
    fn replay_key(&mut self, reg: &DefRegistry, key_code: i32) -> Vec<MessageT> {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = key_code;
        input.pressed = true;
        self.apply_input(reg, &input)
    }

    fn apply_menu_action(
        &mut self,
        reg: &DefRegistry,
        id: &str,
    ) -> Vec<MessageT> {
        use crate::ui::{
            craft_slug, CharacterTab, CraftDisplayRow, MenuId, MenuStyle,
            TransferSide, INVENTORY_TABS,
        };
        let modern = |ui: &crate::ui::Ui, menu: MenuId| {
            ui.effective_menu_style(menu) == MenuStyle::Modern
        };
        let changed = match self.ui.state() {
            UiState::Inventory if modern(&self.ui, MenuId::Inventory) => {
                if id == "inv-search" || id == "inv-match-count" {
                    // Search-box click opens filter entry
                    // (the `/` key path); already editing
                    // is a no-op — `/` typed then would
                    // enter the filter text.
                    if self.ui.sel_editing() {
                        false
                    } else {
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = '/' as i32;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                } else if let Some(name) = id.strip_prefix("tab-") {
                    match INVENTORY_TABS
                        .iter()
                        .position(|t| t.to_ascii_lowercase() == name)
                    {
                        Some(tab) if tab != self.ui.inventory_tab() => {
                            self.ui.set_inventory_tab(tab);
                            true
                        }
                        _ => false,
                    }
                } else if let Some(category) = id
                    .strip_prefix("inv-heading-")
                    .or_else(|| id.strip_prefix("inv-toggle-"))
                {
                    self.ui.toggle_inventory_section(category)
                } else if let Some(n) = id
                    .strip_prefix("inv-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    // Respect the selector display model:
                    // the ordinal must be a visible item
                    // row (headings/collapsed rows have no
                    // ordinal), exactly the range j/k walk.
                    let view = self.ui_view(reg);
                    self.ui.sel_ensure(&view);
                    if n < self.ui.sel_item_count() && n != self.ui.cursor() {
                        self.ui.set_cursor(n);
                        true
                    } else {
                        false
                    }
                } else if let Some(source) = match id {
                    "uni-src-carried" => Some(crate::ui::InvSource::Carried),
                    "uni-src-worn" => Some(crate::ui::InvSource::Worn),
                    "uni-src-ground" => Some(crate::ui::InvSource::Ground),
                    "uni-src-adjacent" => Some(crate::ui::InvSource::Adjacent),
                    "uni-src-vehicle" => Some(crate::ui::InvSource::Vehicle),
                    "uni-src-container" => {
                        Some(crate::ui::InvSource::Container)
                    }
                    _ => None,
                } {
                    // M2 source picker + per-entry memory.
                    self.ui.set_uni_source(source);
                    self.ui.uni_remember_source('i', source);
                    true
                } else if id == "uni-equipment" {
                    // M2b entry from the Worn source.
                    self.ui.open_equipment(UiState::Inventory);
                    true
                } else if id == "uni-favorite" {
                    let view = self.ui_view(reg);
                    self.ui.sel_ensure(&view);
                    match self.ui.cursor_source() {
                        Some(src) => {
                            let rows = match self.ui.uni_source() {
                                crate::ui::InvSource::Ground => {
                                    &view.ground_rows
                                }
                                crate::ui::InvSource::Adjacent => {
                                    &view.adjacent_rows
                                }
                                crate::ui::InvSource::Vehicle => {
                                    return Vec::new();
                                }
                                _ => &view.carried_rows,
                            };
                            match rows.get(src) {
                                Some(row) if !row.item_id.is_empty() => {
                                    let item_id = row.item_id.clone();
                                    self.ui.toggle_item_favorite(&item_id);
                                    true
                                }
                                _ => false,
                            }
                        }
                        None => false,
                    }
                } else if id == "uni-pin" {
                    let view = self.ui_view(reg);
                    self.ui.uni_toggle_pin(&view)
                } else if id == "uni-open-container" {
                    return self.examine_contents_inventory(reg);
                } else if id == "uni-container-back" {
                    self.ui.close_contents();
                    true
                } else if id == "uni-repair" {
                    if self.ui.uni_source().is_noncarried() {
                        return Vec::new();
                    }
                    // M2 detail Repair: same execute_repair
                    // dispatcher/costs/refusals as Classic;
                    // the unified screen stays open.
                    let view = self.ui_view(reg);
                    self.ui.sel_ensure(&view);
                    let Some(src) = self.ui.cursor_source() else {
                        return Vec::new();
                    };
                    let Some(&(target_id, _)) =
                        self.carried_items().get(src)
                    else {
                        return Vec::new();
                    };
                    let Some(offer) = self.repair_offer_for(reg, target_id)
                    else {
                        return Vec::new();
                    };
                    if offer.refusal.is_some() {
                        let _ = self.execute_repair(reg, offer.tool_id, target_id);
                        return self.ui_flush(reg);
                    }
                    return match self.execute_repair(reg, offer.tool_id, target_id) {
                        Some(seconds) => {
                            self.set_turn_seconds(
                                seconds.clamp(1, 86_400) as i32,
                            );
                            let mut msgs = self.flush_turn(reg);
                            msgs.extend(self.ui_flush(reg));
                            msgs
                        }
                        None => self.ui_flush(reg),
                    };
                } else {
                    false
                }
            }
            UiState::Crafting if modern(&self.ui, MenuId::Crafting) => {
                // The requirements menu is modal: Close /
                // backdrop dismisses, every other action
                // is swallowed so nothing moves under it
                // (the in-process forward's rule).
                if self.ui.craft_requirements_open() {
                    if id == "craft-req-close" || id == "craft-req-backdrop" {
                        self.ui.close_craft_requirements()
                    } else {
                        false
                    }
                } else if id == "craft-search"
                    || id == "craft-match-count"
                {
                    if self.ui.craft_editing() {
                        false
                    } else {
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = '/' as i32;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                } else if id == "craft-can-craft" {
                    let view = self.ui_view(reg);
                    self.ui.toggle_craft_can_craft_only(&view)
                } else if id == "craft-req-close"
                    || id == "craft-req-backdrop"
                {
                    self.ui.close_craft_requirements()
                } else if let Some(slug) = id.strip_prefix("craft-tab-") {
                    let view = self.ui_view(reg);
                    let display = self.ui.craft_display(&view);
                    match display
                        .tabs
                        .iter()
                        .position(|t| craft_slug(&t.id) == slug)
                    {
                        Some(tab) => self.ui.select_craft_tab(tab),
                        None => false,
                    }
                } else if let Some(sub) = id
                    .strip_prefix("craft-sub-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    self.ui.select_craft_sub(sub)
                } else if let Some(slug) = id
                    .strip_prefix("craft-heading-")
                    .or_else(|| id.strip_prefix("craft-toggle-"))
                {
                    let view = self.ui_view(reg);
                    let display = self.ui.craft_display(&view);
                    let key = display.rows.iter().find_map(|row| match row {
                        CraftDisplayRow::Heading { key, .. }
                            if craft_slug(key) == slug =>
                        {
                            Some(key.clone())
                        }
                        _ => None,
                    });
                    match key {
                        Some(key) => {
                            self.ui.toggle_craft_section(&key, &view)
                        }
                        None => false,
                    }
                } else if let Some(n) = id
                    .strip_prefix("craft-fav-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    // Select the row, then the `*` key
                    // path (the in-process forward's
                    // shape) — one favourite toggle,
                    // through the keyboard rules.
                    let view = self.ui_view(reg);
                    self.ui.select_craft_row(n, &view);
                    let mut input = InputT::default();
                    input.kind = InputKind::Key;
                    input.key_code = '*' as i32;
                    input.pressed = true;
                    return self.apply_input(reg, &input);
                } else if id == "craft-batch-plus" || id == "craft-batch-minus" {
                    // M2 batch stepper (same batch mode `b`
                    // cycles; size clamps 1..=50).
                    let view = self.ui_view(reg);
                    let size = self.ui.craft_batch_size();
                    let next = if id == "craft-batch-plus" {
                        size + 1
                    } else {
                        size.saturating_sub(1).max(1)
                    };
                    self.ui.craft_set_batch(&view, next)
                } else if let Some(ri) = id
                    .strip_prefix("craft-related-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.related_jump_to(&view, ri)
                } else if let Some(n) = id
                    .strip_prefix("craft-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.select_craft_row(n, &view)
                } else {
                    false
                }
            }
            UiState::Character if modern(&self.ui, MenuId::Character) => {
                if let Some(slug) = id.strip_prefix("char-tab-") {
                    match CharacterTab::ALL.iter().find(|t| t.slug() == slug)
                    {
                        Some(tab) => self.ui.set_character_tab(*tab),
                        None => false,
                    }
                } else if let Some(key) = id
                    .strip_prefix("char-heading-")
                    .or_else(|| id.strip_prefix("char-toggle-"))
                {
                    self.ui.toggle_character_section(key)
                } else if id == "char-equipment" {
                    // M2b entry from the encumbrance tab.
                    self.ui.open_equipment(UiState::Character);
                    true
                } else if let Some(part) = id
                    .strip_prefix("char-row-part-")
                    .or_else(|| id.strip_prefix("char-part-"))
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    self.ui.select_character_part(part)
                } else {
                    false
                }
            }
            // Slice 8b: the remaining Modern menus follow
            // the global style (`modern_selectors` /
            // `modern_remaining` are both the global style).
            // Clicks with a CDDA key (look buttons/pad,
            // description tabs, wait rows, log buttons,
            // main-menu tabs, item-action verbs, transfer
            // footer/prompt steppers) never come here —
            // their payload `action_keys` send the keys.
            UiState::Pickup | UiState::Drop | UiState::DropAdjacent
                if self.ui.modern_selectors() =>
            {
                // The amount popup is modal: while it is
                // open only its quick choices dispatch
                // (steppers/confirm/cancel are keys); a
                // click behind the backdrop moves nothing.
                if self.ui.transfer_prompt().is_some() {
                    let prompt = self.ui.transfer_prompt().cloned();
                    match (id, prompt) {
                        ("tr-prompt-one", Some(_)) => {
                            self.ui.set_transfer_prompt_qty(1)
                        }
                        ("tr-prompt-half", Some(prompt)) => self
                            .ui
                            .set_transfer_prompt_qty((prompt.count / 2).max(1)),
                        ("tr-prompt-all", Some(prompt)) => {
                            self.ui.set_transfer_prompt_qty(prompt.count)
                        }
                        _ => false,
                    }
                } else if let Some(rest) = id.strip_prefix("tr-row-") {
                    // FO4: click moves the stack — select
                    // it, then Enter (the world's transfer
                    // path), exactly the in-process
                    // forward's shape.
                    let parsed = rest
                        .strip_prefix("left-")
                        .map(|n| (TransferSide::Inventory, n))
                        .or_else(|| {
                            rest.strip_prefix("right-")
                                .map(|n| (TransferSide::Ground, n))
                        })
                        .and_then(|(side, n)| {
                            n.parse::<usize>().ok().map(|o| (side, o))
                        });
                    match parsed {
                        Some((side, ordinal)) => {
                            let view = self.ui_view(reg);
                            if ordinal >= self.ui.transfer_rows(&view, side).len()
                            {
                                false
                            } else {
                                self.ui.set_transfer_cursor(&view, side, ordinal);
                                let mut input = InputT::default();
                                input.kind = InputKind::Key;
                                input.key_code =
                                    ui_share::input::KEY_ENTER;
                                input.pressed = true;
                                return self.apply_input(reg, &input);
                            }
                        }
                        None => false,
                    }
                } else if let Some((side, delta)) = match id {
                    "tr-cat-left-prev" => Some((TransferSide::Inventory, -1)),
                    "tr-cat-left-next" => Some((TransferSide::Inventory, 1)),
                    "tr-cat-right-prev" => Some((TransferSide::Ground, -1)),
                    "tr-cat-right-next" => Some((TransferSide::Ground, 1)),
                    _ => None,
                } {
                    let view = self.ui_view(reg);
                    self.ui.cycle_transfer_category(&view, side, delta)
                } else if let Some(src) = id
                    .strip_prefix("uni-worn-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    // Drop-worn directly: whole worn stack
                    // through execute_transfer (unwears).
                    let qty = self
                        .carried_items()
                        .get(src)
                        .map(|&(_, n)| n as usize)
                        .unwrap_or(0);
                    if qty == 0 {
                        false
                    } else {
                        return self.execute_transfer(
                            reg,
                            TransferSide::Inventory,
                            src,
                            qty,
                        );
                    }
                } else if let Some(rest) = id.strip_prefix("uni-dest-") {
                    // 3x3 destination picker click.
                    let mut parts = rest.split('-');
                    let dx = parts.next().and_then(|v| v.parse::<i32>().ok());
                    // Negative coords encode as uni-dest--1-0:
                    // reparse from the full id instead.
                    let parsed = (|| {
                        let tail = id.strip_prefix("uni-dest-")?;
                        // dx,dy each -1/0/1: try splits.
                        for (a, b) in [
                            ("-1", "-1"), ("-1", "0"), ("-1", "1"),
                            ("0", "-1"), ("0", "1"),
                            ("1", "-1"), ("1", "0"), ("1", "1"),
                        ] {
                            if tail == format!("{a}-{b}") {
                                return Some((
                                    a.parse::<i32>().ok()?,
                                    b.parse::<i32>().ok()?,
                                ));
                            }
                        }
                        None
                    })();
                    let _ = dx;
                    match (parsed, self.player_pos()) {
                        (Some((dx, dy)), Some(pos)) => {
                            self.ui.set_transfer_target(Some([
                                pos[0] + dx,
                                pos[1] + dy,
                                pos[2],
                            ]));
                            self.ui.set_uni_dest_armed(false);
                            true
                        }
                        _ => false,
                    }
                } else if id == "uni-move-one" || id == "uni-move-stack" {
                    let view = self.ui_view(reg);
                    match self.ui.transfer_selected(&view) {
                        Some((side, src, row)) => {
                            let qty = if id == "uni-move-one" {
                                1
                            } else {
                                row.count.max(1) as usize
                            };
                            return self.execute_transfer(reg, side, src, qty);
                        }
                        None => false,
                    }
                } else if id == "uni-move-some" {
                    let view = self.ui_view(reg);
                    self.ui.open_transfer_prompt(&view)
                } else if id == "uni-move-all" {
                    return self.transfer_take_all(reg);
                } else if id == "tr-sort" {
                    let view = self.ui_view(reg);
                    self.ui.cycle_transfer_sort(&view)
                } else if id == "tr-take-all" {
                    // Mouse-only action: the world path
                    // directly, same rules/turn cost as
                    // the grid click.
                    return self.transfer_take_all(reg);
                } else if id == "tr-amount-option" || id == "tr-amount" {
                    let view = self.ui_view(reg);
                    self.ui.open_transfer_prompt(&view)
                } else {
                    false
                }
            }
            UiState::VerbSelect if self.ui.modern_selectors() => {
                if id == "sel-search" || id == "sel-match-count" {
                    if self.ui.sel_editing() {
                        false
                    } else {
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = '/' as i32;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                } else if let Some(category) = id
                    .strip_prefix("sel-heading-")
                    .or_else(|| id.strip_prefix("sel-toggle-"))
                {
                    self.ui.toggle_selector_section(category)
                } else if let Some(n) = id
                    .strip_prefix("sel-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.sel_ensure(&view);
                    if n < self.ui.sel_item_count() && n != self.ui.cursor() {
                        self.ui.set_cursor(n);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            UiState::Palette if self.ui.modern_selectors() => {
                // Row click: select the entry, then Enter
                // — the world executes it through its
                // key's path (the in-process forward).
                match id
                    .strip_prefix("pal-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    Some(n) if n < self.ui.palette_entries().len() => {
                        self.ui.set_palette_cursor(n);
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = ui_share::input::KEY_ENTER;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                    _ => false,
                }
            }
            // Vehicle-editing slice 6: the extended
            // description's vehicle tab links into
            // VEH_INTERACT (mouse-only button; no key is
            // invented for EXTENDED_DESCRIPTION). Same
            // examine path, cursor on the looked-at mount;
            // out of reach refuses by name.
            UiState::ExtendedDesc if id == "rem-desc-edit-vehicle" => {
                let tile = self.ui.look_cursor();
                let in_reach = self.player_pos().is_some_and(|p| {
                    tile[2] == p[2]
                        && (tile[0] - p[0]).abs().max((tile[1] - p[1]).abs()) <= 1
                });
                if in_reach && self.vehicle_part_at(tile).is_some() {
                    self.ui.open(UiState::Gameplay, self.player_pos());
                    self.apply_examine(reg, tile);
                } else {
                    self.log("No vehicle within reach to edit.");
                }
                return self.ui_flush(reg);
            }
            UiState::MessageLog if self.ui.modern_remaining() => {
                if id == "rem-log-search" {
                    // The in-process forward sends `/`
                    // unconditionally (opens filter entry;
                    // while editing the key handler owns
                    // what `/` means).
                    let mut input = InputT::default();
                    input.kind = InputKind::Key;
                    input.key_code = '/' as i32;
                    input.pressed = true;
                    return self.apply_input(reg, &input);
                }
                false
            }
            UiState::MainMenu if self.ui.modern_remaining() => {
                match id
                    .strip_prefix("rem-menu-item-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    Some(n) => {
                        let view = self.ui_view(reg);
                        if n >= self.ui.menu_sub_items(&view).len() {
                            false
                        } else {
                            self.ui.set_sub_cursor(n);
                            // Settings > Options/managers
                            // and New Game / World entries
                            // open on click (Enter's path,
                            // the Classic grid click's
                            // shape); Load/Tutorial stay
                            // display-only (save excluded).
                            if (self.ui.cursor()
                                == crate::ui::TAB_SETTINGS
                                && matches!(n, 0 | 2 | 3 | 4))
                                || matches!(
                                    self.ui.cursor(),
                                    crate::ui::TAB_NEW_GAME
                                        | crate::ui::TAB_WORLD
                                )
                            {
                                let mut input = InputT::default();
                                input.kind = InputKind::Key;
                                input.key_code =
                                    ui_share::input::KEY_ENTER;
                                input.pressed = true;
                                return self.apply_input(reg, &input);
                            }
                            true
                        }
                    }
                    None => false,
                }
            }
            // M1: Help + List items (global Modern only;
            // Classic ignores every menu-action). Search
            // clicks open filter entry through the `/` key
            // path when not already editing (log shape);
            // tabs/headings/rows are mouse-only selection;
            // Help's "open that menu" executes through the
            // centralized dispatcher, exactly the palette.
            UiState::Help if self.ui.modern_remaining() => {
                if id == "help-search" {
                    if self.ui.help_filter().editing() {
                        false
                    } else {
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = '/' as i32;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                } else if id == "help-open" {
                    match self.ui.help_open_key() {
                        Some(key) => {
                            return self.execute_menu_action(
                                reg,
                                crate::ui::PaletteAction::Key(key),
                            );
                        }
                        None => false,
                    }
                } else if let Some(tab) = match id {
                    "help-tab-all" => Some(crate::ui::HelpTab::All),
                    "help-tab-gameplay" => Some(crate::ui::HelpTab::Gameplay),
                    "help-tab-menus" => Some(crate::ui::HelpTab::Menus),
                    _ => None,
                } {
                    self.ui.set_help_tab(tab)
                } else if let Some(ctx) = id.strip_prefix("help-heading-") {
                    // Heading ids carry the lowercased
                    // context; resolve against the table.
                    match crate::ui::KEYBINDINGS
                        .iter()
                        .map(|(c, _, _, _)| *c)
                        .find(|c| c.to_ascii_lowercase() == ctx)
                    {
                        Some(ctx) => self.ui.toggle_help_section(ctx),
                        None => false,
                    }
                } else if let Some(n) = id
                    .strip_prefix("help-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if n < self.ui.help_rows().len() {
                        self.ui.set_cursor(n);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            UiState::ListItems if self.ui.modern_remaining() => {
                if id == "list-search" {
                    if self.ui.list_filter_editing() {
                        false
                    } else {
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = '/' as i32;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                } else if let Some(tab) = match id {
                    "list-tab-items" => Some(crate::ui::ListTab::Items),
                    "list-tab-monsters" => Some(crate::ui::ListTab::Monsters),
                    "list-tab-both" => Some(crate::ui::ListTab::Both),
                    _ => None,
                } {
                    self.ui.set_list_tab(tab)
                } else if id == "list-heading-items" {
                    self.ui.toggle_list_section(false)
                } else if id == "list-heading-monsters" {
                    self.ui.toggle_list_section(true)
                } else if let Some(n) = id
                    .strip_prefix("list-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    if n < self.ui.list_display_entries(&view).len() {
                        self.ui.set_cursor(n);
                        true
                    } else {
                        false
                    }
                } else {
                    // list-compare / list-walk: disabled
                    // (Classic does not bind them) — a
                    // click is an honest no-op.
                    false
                }
            }
            UiState::ContextMenu if self.ui.modern_selectors() => {
                // Entry click executes through the sim's
                // tile-action path (the in-process
                // forward's `execute_context_entry`).
                match id
                    .strip_prefix("ctx-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    Some(n) if n < self.ui.context_entries().len() => {
                        return self.execute_context_entry(reg, n);
                    }
                    _ => false,
                }
            }
            // M2 two-source mode mouse dispatch.
            UiState::AdvancedInventory if self.ui.modern_selectors() => {
                if let Some(rest) = id.strip_prefix("uni-adv-") {
                    if let Some(n) = rest
                        .strip_prefix("left-")
                        .and_then(|n| n.parse::<usize>().ok())
                    {
                        self.ui.adv_mouse_select(0, n)
                    } else if let Some(n) = rest
                        .strip_prefix("right-")
                        .and_then(|n| n.parse::<usize>().ok())
                    {
                        self.ui.adv_mouse_select(1, n)
                    } else if let Some(source) = match rest {
                        "src-carried" => Some(crate::ui::AdvSource::Inventory),
                        "src-worn" => Some(crate::ui::AdvSource::Worn),
                        "src-ground" => Some(crate::ui::AdvSource::Tile(0, 0)),
                        // M4: Adjacent = Around aggregate,
                        // Vehicle = Classic dragged-vehicle
                        // refusal, Container = cursor item.
                        "src-adjacent" => Some(crate::ui::AdvSource::Around),
                        "src-vehicle" => {
                            Some(crate::ui::AdvSource::DraggedVehicle)
                        }
                        "src-container" => {
                            Some(crate::ui::AdvSource::Container(0))
                        }
                        _ => None,
                    } {
                        let view = self.ui_view(reg);
                        self.ui.adv_mouse_source(&view, source)
                    } else {
                        match id {
                            "uni-adv-move-one" => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::MoveSingle,
                                )
                            }
                            "uni-adv-move-stack" => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::MoveStack,
                                )
                            }
                            "uni-adv-move-all" => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::MoveAll,
                                )
                            }
                            "uni-adv-move-some" => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::MoveSome,
                                )
                            }
                            _ => false,
                        }
                    }
                } else {
                    false
                }
            }
            UiState::RepairSelect if self.ui.modern_selectors() => {
                match id
                    .strip_prefix("uni-repair-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    Some(n) => {
                        self.ui.set_cursor(n);
                        true
                    }
                    None => false,
                }
            }
            UiState::CompareSelect | UiState::Compare
                if self.ui.modern_selectors() =>
            {
                // Unified browse rows under compare states.
                match id
                    .strip_prefix("inv-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    Some(n) => {
                        self.ui.set_cursor(n);
                        true
                    }
                    None => false,
                }
            }
            UiState::RelatedRecipes if self.ui.modern_selectors() => {
                if let Some(ri) = id
                    .strip_prefix("craft-related-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.related_jump_to(&view, ri)
                } else if id == "craft-batch-plus" || id == "craft-batch-minus" {
                    let view = self.ui_view(reg);
                    let size = self.ui.craft_batch_size();
                    let next = if id == "craft-batch-plus" {
                        size + 1
                    } else {
                        size.saturating_sub(1).max(1)
                    };
                    self.ui.craft_set_batch(&view, next)
                } else {
                    false
                }
            }
            // M2b Equipment clicks (Modern-only; Classic
            // never enters the state). Slot/item selection
            // is view state; candidates and buttons execute
            // through execute_equipment_action.
            UiState::Equipment if self.ui.modern_selectors() => {
                if let Some(slug) = id.strip_prefix("eq-slot-") {
                    match crate::ui::EQUIP_SLOTS
                        .iter()
                        .position(|(s, _)| *s == slug)
                    {
                        Some(slot) => self.ui.equip_select_slot(slot),
                        None => false,
                    }
                } else if let Some(rest) = id.strip_prefix("eq-item-") {
                    // eq-item-<slot-slug>-<carried source>
                    let parsed = crate::ui::EQUIP_SLOTS
                        .iter()
                        .enumerate()
                        .find_map(|(slot, (slug, _))| {
                            rest.strip_prefix(&format!("{slug}-"))
                                .and_then(|n| n.parse::<usize>().ok())
                                .map(|src| (slot, src))
                        });
                    match parsed
                        .and_then(|(slot, src)| {
                            self.carried_items()
                                .get(src)
                                .map(|&(item_id, _)| (slot, item_id))
                        }) {
                        Some((slot, item_id)) => {
                            self.ui.equip_select_item(slot, item_id)
                        }
                        None => false,
                    }
                } else if let Some(src) = id
                    .strip_prefix("eq-cand-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    return self.execute_equipment_action(
                        reg,
                        crate::ui::EquipmentAction::Candidate { source: src },
                    );
                } else if id == "eq-keep" {
                    self.ui.equip_keep()
                } else if id == "eq-pin" {
                    let view = self.ui_view(reg);
                    self.ui.equip_toggle_pin(&view)
                } else if let Some(action) = match id {
                    "eq-take-off" => Some(crate::ui::EquipmentAction::TakeOffOnly),
                    "eq-unwield" => Some(crate::ui::EquipmentAction::Unwield),
                    "eq-layer-up" => Some(crate::ui::EquipmentAction::LayerUp),
                    "eq-layer-down" => Some(crate::ui::EquipmentAction::LayerDown),
                    "eq-auto-sort" => Some(crate::ui::EquipmentAction::AutoSort),
                    "eq-repair" => Some(crate::ui::EquipmentAction::Repair),
                    "eq-drop" => Some(crate::ui::EquipmentAction::DropSelected),
                    _ => None,
                } {
                    return self.execute_equipment_action(reg, action);
                } else {
                    false
                }
            }
            // M3 Bionics clicks (global Modern only):
            // search/tabs/headings/rows are mouse-only
            // selection; verbs carry Classic keys.
            UiState::Bionics if self.ui.modern_remaining() => {
                if id == "bio-search" {
                    self.ui.bio_open_search()
                } else if let Some(tab) = match id {
                    "bio-tab-all" => Some(crate::ui::BioTab::All),
                    "bio-tab-active" => Some(crate::ui::BioTab::Active),
                    "bio-tab-passive" => Some(crate::ui::BioTab::Passive),
                    "bio-tab-faulty" => Some(crate::ui::BioTab::Faulty),
                    _ => None,
                } {
                    self.ui.set_bio_tab(tab)
                } else if id == "bio-head-installed" {
                    self.ui.toggle_bio_section(false)
                } else if id == "bio-head-power" {
                    self.ui.toggle_bio_section(true)
                } else if let Some(index) = id
                    .strip_prefix("bio-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.bio_click_row(&view, index)
                } else {
                    false
                }
            }
            // M3 Mutations clicks. Hiding-mode row click
            // toggles the sprite through the centralized
            // mutation dispatcher.
            UiState::Mutations if self.ui.modern_remaining() => {
                if id == "mut-search" {
                    self.ui.mut_open_search()
                } else if let Some(tab) = match id {
                    "mut-tab-all" => Some(crate::ui::MutTab::All),
                    "mut-tab-positive" => Some(crate::ui::MutTab::Positive),
                    "mut-tab-negative" => Some(crate::ui::MutTab::Negative),
                    "mut-tab-activatable" => {
                        Some(crate::ui::MutTab::Activatable)
                    }
                    _ => None,
                } {
                    self.ui.set_mut_tab(tab)
                } else if id == "mut-head-traits" {
                    self.ui.toggle_mut_section(false)
                } else if id == "mut-head-categories" {
                    self.ui.toggle_mut_section(true)
                } else if let Some(index) = id
                    .strip_prefix("mut-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if self.ui.mutation_hiding() {
                        // Revalidate against the visible
                        // rows before executing.
                        let view = self.ui_view(reg);
                        if self
                            .ui
                            .mutation_modern_rows(&view)
                            .iter()
                            .any(|r| r.index == index)
                        {
                            return self.execute_mutation_action(
                                reg,
                                crate::ui::MutationAction::ToggleSprite {
                                    index,
                                },
                            );
                        }
                        false
                    } else {
                        let view = self.ui_view(reg);
                        self.ui.mut_click_row(&view, index)
                    }
                } else {
                    false
                }
            }
            // M3 Medical/Body clicks: tab switch, section
            // collapse, part/effect/stat selection, and
            // treatment buttons through the shared
            // Apply/heal dispatcher (revalidated: the
            // carried source must still hold a heal item).
            UiState::Medical | UiState::BodyStatus
                if self.ui.modern_remaining() =>
            {
                if id == "med-tab-body" {
                    self.ui.med_switch_tab(true)
                } else if id == "med-tab-medical" {
                    self.ui.med_switch_tab(false)
                } else if let Some(section) =
                    id.strip_prefix("med-head-")
                {
                    self.ui.toggle_med_section(section)
                } else if let Some(part) = id
                    .strip_prefix("med-part-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    self.ui.med_click_part(part)
                } else if let Some(row) = id
                    .strip_prefix("med-effect-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.med_click_column_row(&view, 1, row)
                } else if let Some(row) = id
                    .strip_prefix("med-stat-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.med_click_column_row(&view, 2, row)
                } else if let Some(source) = id
                    .strip_prefix("med-treat-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match self.medical_treatments(reg).iter().find(|t| {
                        t.source == source
                    }) {
                        Some(t) => {
                            let item_id = t.id;
                            return self.execute_apply_action(reg, item_id);
                        }
                        // Stale/forged click: honest no-op,
                        // no turn, screen stays.
                        None => false,
                    }
                } else {
                    false
                }
            }
            // M4 Construction clicks (global Modern only):
            // search/tabs/headings/rows are mouse-only
            // selection; Build/directions carry Classic keys.
            UiState::Construction if self.ui.modern_remaining() => {
                if id == "con-search" {
                    self.ui.con_open_search()
                } else if let Some(tab) = id
                    .strip_prefix("con-tab-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.set_con_tab(tab, &view)
                } else if id == "con-head-can" {
                    self.ui.toggle_con_section(false)
                } else if id == "con-head-missing" {
                    self.ui.toggle_con_section(true)
                } else if let Some(n) = id
                    .strip_prefix("con-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.con_click_row(&view, n)
                } else {
                    false
                }
            }
            // M4 Zones clicks: tabs/headings/rows/type rows
            // are mouse-only selection; edit-submenu entries
            // and new-of-type enter the Classic flows;
            // execution stays execute_zone_action.
            UiState::Zones if self.ui.modern_remaining() => {
                if id == "zone-tab-zones" {
                    self.ui.set_zone_types_tab(false)
                } else if id == "zone-tab-types" {
                    self.ui.set_zone_types_tab(true)
                } else if id == "zone-head-zones" {
                    self.ui.toggle_zone_section(false)
                } else if id == "zone-head-types" {
                    self.ui.toggle_zone_section(true)
                } else if id == "zone-search" {
                    self.ui.zone_open_search()
                } else if let Some(zid) = id
                    .strip_prefix("zone-row-")
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.zone_click_row(&view, zid)
                } else if let Some(n) = id
                    .strip_prefix("zone-typepick-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.zone_click_typepick(&view, n)
                } else if let Some(n) = id
                    .strip_prefix("zone-type-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.zone_click_type(&view, n)
                } else if let Some(idx) = match id {
                    "zone-edit-name" => Some(0),
                    "zone-edit-type" => Some(1),
                    "zone-edit-options" => Some(2),
                    "zone-edit-position" => Some(3),
                    "zone-move-position" => Some(4),
                    _ => id
                        .strip_prefix("zone-edit-entry-")
                        .and_then(|n| n.parse::<usize>().ok()),
                } {
                    let view = self.ui_view(reg);
                    match self.ui.zone_mouse_edit_pick(&view, idx) {
                        Some(action) => {
                            return self.execute_zone_action(reg, action)
                        }
                        None => true,
                    }
                } else if id == "zone-new-type"
                    || id == "zone-new-type-personal"
                {
                    let view = self.ui_view(reg);
                    match self.ui.zone_start_add_type(
                        &view,
                        id == "zone-new-type-personal",
                    ) {
                        Some(action) => {
                            return self.execute_zone_action(reg, action)
                        }
                        None => true,
                    }
                } else {
                    false
                }
            }
            // M5 Overmap clicks (global Modern only): tabs,
            // grid cells, note/danger rows are mouse-only
            // selection; overlay toggles send their Classic
            // key through the one OVERMAP key path, so
            // toggle interplay/notices cannot drift.
            UiState::Overmap if self.ui.modern_remaining() => {
                if let Some(tab) = match id {
                    "ovm-tab-map" => Some(crate::ui::OvermapTab::Map),
                    "ovm-tab-notes" => Some(crate::ui::OvermapTab::Notes),
                    "ovm-tab-danger" => Some(crate::ui::OvermapTab::Danger),
                    "ovm-tab-overlays" => {
                        Some(crate::ui::OvermapTab::Overlays)
                    }
                    _ => None,
                } {
                    let view = self.ui_view(reg);
                    self.ui.set_overmap_tab(tab, &view)
                } else if let Some(rest) = id.strip_prefix("ovm-cell_") {
                    match rest.split_once('_').and_then(|(x, y)| {
                        Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
                    }) {
                        Some((x, y)) => self.ui.overmap_click_cell(x, y),
                        None => false,
                    }
                } else if let Some(n) = id
                    .strip_prefix("ovm-note-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.overmap_click_note(&view, n, false)
                } else if let Some(n) = id
                    .strip_prefix("ovm-danger-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.overmap_click_note(&view, n, true)
                } else if let Some(key) = match id {
                    "ovm-toggle-overlays" => Some('O'),
                    "ovm-toggle-blinking" => Some('B'),
                    "ovm-toggle-map-notes" => Some('G'),
                    "ovm-toggle-city-labels" => Some('C'),
                    "ovm-toggle-land-use" => Some('A'),
                    "ovm-toggle-map-reveals" => Some('V'),
                    "ovm-toggle-hordes" => Some('H'),
                    "ovm-toggle-weather" => Some('w'),
                    "ovm-toggle-forest-trails" => Some('T'),
                    "ovm-toggle-fast-travel" => Some('x'),
                    "ovm-toggle-fast-scroll" => Some('f'),
                    _ => None,
                } {
                    // Modal text entry captures keys: a
                    // toggle click there must not type.
                    if self.ui.overmap_capturing()
                        && !matches!(
                            self.ui.overmap_mode(),
                            crate::ui::OvermapMode::NotesList { .. }
                        )
                    {
                        false
                    } else {
                        let mut input = InputT::default();
                        input.kind = InputKind::Key;
                        input.key_code = key as i32;
                        input.pressed = true;
                        return self.apply_input(reg, &input);
                    }
                } else {
                    false
                }
            }
            // M6 Missions clicks (global Modern only):
            // search/tabs/rows mouse-only selection; Track
            // revalidates the selected Active mission and
            // runs the centralized mission dispatcher
            // (Classic CONFIRM). Abandon is grey (no
            // Classic verb): forged clicks are no-ops.
            UiState::Missions if self.ui.modern_remaining() => {
                if id == "mis-search" {
                    self.ui.mis_open_search()
                } else if let Some(tab) = match id {
                    "mis-tab-active" => Some(0),
                    "mis-tab-completed" => Some(1),
                    "mis-tab-failed" => Some(2),
                    _ => None,
                } {
                    self.ui.set_mission_tab(tab)
                } else if let Some(mid) = id
                    .strip_prefix("mis-row-")
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.mission_click_row(&view, mid)
                } else if id == "mis-track" {
                    let view = self.ui_view(reg);
                    match self.ui.mission_selected_id(&view) {
                        Some(mid) => {
                            return self.execute_mission_action(
                                reg,
                                crate::ui::MissionAction::SetObjective {
                                    id: mid,
                                },
                            );
                        }
                        None => false,
                    }
                } else {
                    false
                }
            }
            // M6 Factions clicks: search/tabs/rows only;
            // the verb button is grey (unmodelled Classic
            // CONFIRM), forged clicks no-op.
            UiState::Factions if self.ui.modern_remaining() => {
                if id == "fac-search" {
                    self.ui.fac_open_search()
                } else if let Some(tab) = match id {
                    "fac-tab-your" => Some(0),
                    "fac-tab-followers" => Some(1),
                    "fac-tab-other" => Some(2),
                    "fac-tab-lore" => Some(3),
                    "fac-tab-creatures" => Some(4),
                    _ => None,
                } {
                    self.ui.set_faction_tab(tab)
                } else if let Some(fid) = id.strip_prefix("fac-row-") {
                    let view = self.ui_view(reg);
                    self.ui.faction_click_row(&view, fid)
                } else {
                    false
                }
            }
            // M6 Chat / ChatSelect clicks: row = choose,
            // through the centralized chat dispatchers
            // (same turn costs as the hotkeys). Text entry
            // captures: row clicks there are no-ops.
            UiState::ChatMenu if self.ui.modern_remaining() => {
                if self.ui.chat_capturing() {
                    false
                } else if let Some(i) = id
                    .strip_prefix("chat-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if i < self.chat_entries().len() {
                        self.ui.set_cursor(i);
                        return self.execute_chat_action(
                            reg,
                            crate::ui::ChatAction::Choose(i),
                        );
                    }
                    false
                } else {
                    false
                }
            }
            UiState::ChatSelect if self.ui.modern_remaining() => {
                if let Some(i) = id
                    .strip_prefix("chat-sel-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if i < self.chat_select.len() {
                        self.ui.set_cursor(i);
                        return self.execute_chat_select_action(
                            reg,
                            crate::ui::ChatSelectAction::Choose(i),
                        );
                    }
                    false
                } else {
                    false
                }
            }
            // M6 Dialogue clicks: response rows and the D7
            // side buttons both resolve against the CURRENT
            // session (stale/forged ids no-op) and run the
            // centralized dialogue dispatcher. Give is
            // grey: no Classic give response exists.
            UiState::Dialogue if self.ui.modern_remaining() => {
                use crate::ui::DialogueSideAction as A;
                let want = match id {
                    "dlg-act-trade" => Some(A::Trade),
                    "dlg-act-ask" => Some(A::AskMission),
                    "dlg-act-follow" => Some(A::Follow),
                    "dlg-act-wait" => Some(A::Wait),
                    _ => None,
                };
                if let Some(want) = want {
                    match self.dialogue_view().and_then(|d| {
                        d.response_actions.iter().position(|a| *a == want)
                    }) {
                        Some(i) => {
                            self.ui.set_cursor(i);
                            return self.execute_dialogue_action(
                                reg,
                                crate::ui::DialogueAction::Choose(i),
                            );
                        }
                        None => false,
                    }
                } else if id == "dlg-close" {
                    return self.execute_dialogue_action(
                        reg,
                        crate::ui::DialogueAction::Quit,
                    );
                } else if let Some(i) = id
                    .strip_prefix("dlg-resp-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let len = self
                        .dialogue
                        .as_ref()
                        .map_or(0, |d| d.responses.len());
                    if i < len {
                        self.ui.set_cursor(i);
                        return self.execute_dialogue_action(
                            reg,
                            crate::ui::DialogueAction::Choose(i),
                        );
                    }
                    false
                } else {
                    false
                }
            }
            // M6 Trade clicks: pane rows focus/select (click
            // selected toggles mark, Classic grid shape);
            // mark/count buttons reuse the Ui trade logic.
            // Confirm/cancel/auto/bank carry Classic keys.
            UiState::Trade if self.ui.modern_remaining() => {
                if id == "trd-mark" {
                    let view = self.ui_view(reg);
                    self.ui.trade_click_mark(&view)
                } else if id == "trd-plus" {
                    let view = self.ui_view(reg);
                    self.ui.trade_click_adjust(&view, 1)
                } else if id == "trd-minus" {
                    let view = self.ui_view(reg);
                    self.ui.trade_click_adjust(&view, -1)
                } else if let Some(i) = id
                    .strip_prefix("trd-npc-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.trade_click_row(&view, 0, i)
                } else if let Some(i) = id
                    .strip_prefix("trd-you-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.trade_click_row(&view, 1, i)
                } else {
                    false
                }
            }
            // M6 NPC-menu clicks: row = choose through the
            // centralized dispatcher (disabled entries give
            // the same refusal detail as Classic Enter).
            UiState::NpcMenu if self.ui.modern_remaining() => {
                if let Some(i) = id
                    .strip_prefix("npc-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let len = self
                        .npc_menu_view()
                        .map_or(0, |m| m.entries.len());
                    if i < len {
                        self.ui.set_cursor(i);
                        return self.execute_npc_menu_action(
                            reg,
                            crate::ui::NpcMenuAction::Choose(i),
                        );
                    }
                    false
                } else {
                    false
                }
            }
            // M7 Managers hub clicks (global Modern only):
            // tabs switch manager state through the
            // centralized dispatcher (Classic prompts
            // first); search/scope/rows are mouse-only
            // selection; detail-editor verbs either replay
            // their Classic key or set the Classic column
            // and run the one CONFIRM path.
            UiState::AutoPickup
            | UiState::Safemode
            | UiState::AutoNotes
            | UiState::Distraction
            | UiState::Colors
                if self.ui.modern_remaining() =>
            {
                if id == "mgr-search" {
                    self.ui.mgr_open_search()
                } else if let Some(kind) = id
                    .strip_prefix("mgr-tab-")
                    .and_then(|slug| {
                        crate::ui::ManagerKind::HUB
                            .iter()
                            .copied()
                            .find(|k| k.slug() == slug)
                    })
                {
                    return self.execute_manager_action(
                        reg,
                        crate::ui::ManagerAction::SwitchTab { kind },
                    );
                } else if id == "mgr-scope-global" {
                    self.ui.mgr_click_scope(crate::managers::RuleScope::Global)
                } else if id == "mgr-scope-character" {
                    self.ui
                        .mgr_click_scope(crate::managers::RuleScope::Character)
                } else if let Some(idx) = id
                    .strip_prefix("mgr-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let view = self.ui_view(reg);
                    self.ui.mgr_click_row(&view, idx)
                } else if let Some(idx) = id
                    .strip_prefix("mgr-pick-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match self.ui.mgr_choose_pick(idx) {
                        Some(action) => {
                            return self.execute_manager_action(reg, action)
                        }
                        None => false,
                    }
                } else if let Some(col) = match id {
                    "mgr-edit" | "mgr-toggle" | "mgr-color-normal" => Some(0),
                    "mgr-toggle-exclude" | "mgr-cycle-attitude"
                    | "mgr-color-invert" => Some(1),
                    "mgr-edit-proximity" => Some(2),
                    "mgr-toggle-whitelist" => Some(3),
                    "mgr-toggle-category" => Some(4),
                    "mgr-cycle-movement" => Some(5),
                    _ => None,
                } {
                    let view = self.ui_view(reg);
                    match self.ui.mgr_detail_confirm(&view, col) {
                        Some(action) => {
                            return self.execute_manager_action(reg, action)
                        }
                        // Edit/picker opened: republish.
                        None => true,
                    }
                } else if id == "mgr-color-remove"
                    || id == "mgr-color-remove-invert"
                {
                    let names = crate::managers::color_row_names();
                    match names.get(self.ui.cursor()) {
                        Some(row) => {
                            return self.execute_manager_action(
                                reg,
                                crate::ui::ManagerAction::ColorRemoveCustom {
                                    row: row.clone(),
                                    invert: id == "mgr-color-remove-invert",
                                },
                            )
                        }
                        None => false,
                    }
                } else if id == "mgr-add"
                    && self.ui.state() == UiState::Safemode
                {
                    // Classic `a` appends an empty rule;
                    // Enter on the rule column edits it —
                    // the Add button is those two keys.
                    self.replay_key(reg, 'a' as i32);
                    return self.replay_key(
                        reg,
                        ui_share::input::KEY_ENTER,
                    );
                } else if let Some(key) = match id {
                    "mgr-add" => Some('a'),
                    "mgr-delete" => Some('r'),
                    "mgr-copy" => Some('c'),
                    "mgr-swap" => Some('m'),
                    "mgr-enable" => Some('e'),
                    "mgr-disable" => Some('d'),
                    "mgr-move-down" | "mgr-custom-symbol" => Some('='),
                    "mgr-move-up" => Some('-'),
                    "mgr-test" | "mgr-template" => Some('t'),
                    "mgr-option" => Some('s'),
                    "mgr-default-ruleset" => Some('~'),
                    "mgr-base-theme" => Some('c'),
                    "mgr-save-yes" | "mgr-master-yes" => Some('y'),
                    "mgr-save-no" | "mgr-master-no" => Some('n'),
                    _ => None,
                } {
                    // Modal text entry captures keys: a
                    // verb click there must not type.
                    if self.ui.mgr_capturing() {
                        false
                    } else {
                        return self.replay_key(reg, key as i32);
                    }
                } else {
                    false
                }
            }
            // M7 Diary clicks: tabs enter the Classic
            // Diary/Scores states; page rows select;
            // verbs replay their Classic keys (n/Enter/
            // d/e/v, query y/n).
            UiState::Diary | UiState::Scores
                if self.ui.modern_remaining() =>
            {
                if let Some(tab) = match id {
                    "dia-tab-diary" => Some(0),
                    "dia-tab-scores" => Some(1),
                    "dia-tab-kills" => Some(2),
                    _ => None,
                } {
                    self.ui.diary_click_tab(tab)
                } else if let Some(idx) = id
                    .strip_prefix("dia-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let pages = self.diary.pages.len();
                    self.ui.diary_click_page(idx, pages)
                } else if let Some(key) = match id {
                    "dia-new" | "dia-no" => Some('n' as i32),
                    "dia-edit" => Some(ui_share::input::KEY_ENTER),
                    "dia-delete" => Some('d' as i32),
                    "dia-export" => Some('e' as i32),
                    "dia-scores" => Some('v' as i32),
                    "dia-yes" => Some('y' as i32),
                    "dia-back" | "dia-close" => {
                        Some(ui_share::input::KEY_ESCAPE)
                    }
                    _ => None,
                } {
                    if (self.ui.diary_capturing()
                        && !matches!(id, "dia-yes" | "dia-no" | "dia-close"))
                        || (!self.ui.diary_capturing()
                            && matches!(id, "dia-yes" | "dia-no"))
                    {
                        false
                    } else {
                        return self.replay_key(reg, key);
                    }
                } else {
                    false
                }
            }
            // M8 Chargen + worldgen clicks (global Modern
            // only): step/category tabs, row choose,
            // steppers, search, collapse and modal rows
            // are mouse-only selection through Ui methods;
            // every world mutation returns a NewGameAction
            // for the centralized executor; detail verbs
            // with a Classic key replay that key. Modal
            // text/confirm capture guards key replays so a
            // click behind a popup never types.
            UiState::CharGen
            | UiState::WorldGen
            | UiState::WorldGenMods
            | UiState::WorldGenOptions
            | UiState::TemplateSelect
            | UiState::WorldManage
                if self.ui.modern_remaining() =>
            {
                let view = self.ui_view(reg);
                // Modal rows/buttons first.
                if let Some(idx) = id
                    .strip_prefix("cg-loc-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match self.ui.cg_click_location(&view, idx) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if let Some(step) = match id {
                    "cg-step-scenario" => Some(0usize),
                    "cg-step-profession" => Some(1),
                    "cg-step-stats" => Some(2),
                    "cg-step-traits" => Some(3),
                    "cg-step-skills" => Some(4),
                    "cg-step-review" => Some(5),
                    _ => None,
                } {
                    self.ui.cg_click_step(&view, step)
                } else if let Some(tab) = match id {
                    "cg-sub-scenario" => Some(1usize),
                    "cg-sub-points" => Some(0),
                    "cg-sub-profession" => Some(2),
                    "cg-sub-background" => Some(3),
                    _ => None,
                } {
                    self.ui.cg_click_subtab(&view, tab)
                } else if id == "cg-search" {
                    self.ui.cg_open_search()
                } else if let Some(section) = match id {
                    "cg-heading-positive" => Some("positive"),
                    "cg-heading-negative" => Some("negative"),
                    "cg-heading-neutral" => Some("neutral"),
                    _ => None,
                } {
                    self.ui.cg_toggle_trait_section(section)
                } else if let Some(rest) = id.strip_prefix("cg-stat-") {
                    // Derived stepper ids cg-stat-{i}-minus/plus.
                    let parsed = rest
                        .strip_suffix("-minus")
                        .map(|n| (n, -1))
                        .or_else(|| rest.strip_suffix("-plus").map(|n| (n, 1)))
                        .and_then(|(n, dir)| {
                            n.parse::<usize>().ok().map(|i| (i, dir))
                        });
                    match parsed
                        .and_then(|(i, dir)| self.ui.cg_click_stat_stepper(i, dir))
                    {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if let Some(rest) = id.strip_prefix("cg-skill-") {
                    let parsed = rest
                        .strip_suffix("-minus")
                        .map(|n| (n, -1))
                        .or_else(|| rest.strip_suffix("-plus").map(|n| (n, 1)))
                        .and_then(|(n, dir)| {
                            n.parse::<usize>().ok().map(|i| (i, dir))
                        });
                    match parsed.and_then(|(i, dir)| {
                        self.ui.cg_click_skill_stepper(&view, i, dir)
                    }) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if let Some(idx) = id
                    .strip_prefix("cg-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match self.ui.cg_click_row(&view, idx) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        // Stats/skills select-only click.
                        None => true,
                    }
                } else if id == "cg-stat-minus" || id == "cg-stat-plus" {
                    let dir = if id.ends_with("minus") { -1 } else { 1 };
                    // Cursor stat stepper (detail button).
                    let idx = self
                        .ui
                        .chargen_menu_view(&view)
                        .cursor
                        .clamp(0, 3) as usize;
                    match self.ui.cg_click_stat_stepper(idx, dir) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if id == "cg-skill-minus" || id == "cg-skill-plus" {
                    let dir = if id.ends_with("minus") { -1 } else { 1 };
                    let idx = self
                        .ui
                        .chargen_menu_view(&view)
                        .cursor
                        .max(0) as usize;
                    match self.ui.cg_click_skill_stepper(&view, idx, dir) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if id == "cg-randomize" {
                    match self.ui.cg_randomize_action(&view) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if id == "cg-reset" {
                    match self.ui.cg_reset_action() {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if id == "cg-name-edit" {
                    self.ui.cg_edit_name(&view)
                } else if let Some(tab) = match id {
                    "wg-tab-world" => Some(0usize),
                    "wg-tab-cities" => Some(1),
                    "wg-tab-monsters" => Some(2),
                    "wg-tab-items" => Some(3),
                    "wg-tab-mods" => Some(4),
                    _ => None,
                } {
                    let (changed, action) = self.ui.wg_click_tab(tab);
                    match action {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => changed,
                    }
                } else if id == "wg-search" {
                    self.ui.wg_open_search()
                } else if let Some(rest) = id.strip_prefix("wg-slider-") {
                    let parsed = rest
                        .strip_suffix("-minus")
                        .map(|n| (n, -1))
                        .or_else(|| rest.strip_suffix("-plus").map(|n| (n, 1)))
                        .and_then(|(n, dir)| {
                            n.parse::<usize>().ok().map(|i| (i, dir))
                        });
                    match parsed.and_then(|(i, dir)| {
                        self.ui.wg_click_slider_stepper(i, dir)
                    }) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if let Some(rest) = id.strip_prefix("wg-opt-") {
                    if rest == "minus" || rest == "plus" {
                        let dir = if rest == "minus" { -1 } else { 1 };
                        let row = self
                            .ui
                            .worldgen_menu_view(&view)
                            .cursor
                            .clamp(0, 16) as usize;
                        match self.ui.wg_click_option_stepper(row, dir) {
                            Some(action) => {
                                return self.execute_new_game_action(reg, action)
                            }
                            None => false,
                        }
                    } else {
                        let parsed = rest
                            .strip_suffix("-minus")
                            .map(|n| (n, -1))
                            .or_else(|| {
                                rest.strip_suffix("-plus").map(|n| (n, 1))
                            })
                            .and_then(|(n, dir)| {
                                n.parse::<usize>().ok().map(|i| (i, dir))
                            });
                        match parsed {
                            Some((row, dir)) => {
                                match self.ui.wg_click_option_stepper(row, dir)
                                {
                                    Some(action) => {
                                        return self
                                            .execute_new_game_action(reg, action)
                                    }
                                    None => false,
                                }
                            }
                            None => match rest.parse::<usize>() {
                                Ok(row) => self.ui.wg_click_option(row),
                                Err(_) => false,
                            },
                        }
                    }
                } else if id == "wg-seed-minus" || id == "wg-seed-plus" {
                    let dir = if id.ends_with("minus") { -1 } else { 1 };
                    match self.ui.wg_click_option_stepper(16, dir) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if id == "wg-slider-minus" || id == "wg-slider-plus" {
                    let dir = if id.ends_with("minus") { -1 } else { 1 };
                    let cursor = self
                        .ui
                        .worldgen_menu_view(&view)
                        .cursor
                        .clamp(1, 3) as usize;
                    match self.ui.wg_click_slider_stepper(cursor - 1, dir) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => false,
                    }
                } else if let Some(idx) = match id {
                    "wg-name" => Some(0usize),
                    "wg-slider-0" => Some(1),
                    "wg-slider-1" => Some(2),
                    "wg-slider-2" => Some(3),
                    "wg-action-finish" => Some(4),
                    "wg-action-reset" => Some(5),
                    "wg-action-randomize" => Some(6),
                    _ => None,
                } {
                    match self.ui.wg_click_basic(&view, idx) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => true,
                    }
                } else if id == "wg-seed" {
                    // Seed row: jump to its advanced row.
                    let (changed, _) = self.ui.wg_click_tab(1);
                    self.ui.wg_click_option(16);
                    changed || true
                } else if id == "wg-create" {
                    self.ui.wg_click_finish(&view)
                } else if id == "wg-reset" {
                    self.ui.wg_click_reset()
                } else if let Some(idx) = id
                    .strip_prefix("tmpl-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match self.ui.tmpl_click_row(&view, idx) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => true,
                    }
                } else if let Some(idx) = id
                    .strip_prefix("wg-manage-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match self.ui.manage_click_row(idx) {
                        Some(action) => {
                            return self.execute_new_game_action(reg, action)
                        }
                        None => true,
                    }
                } else if let Some(key) = match id {
                    // Detail verbs replay their Classic key.
                    "cg-choose" | "wg-opt-edit" | "wg-name-edit"
                    | "wg-mod-toggle" | "tmpl-choose"
                    | "cg-edit-confirm" | "wg-edit-confirm"
                    | "tmpl-edit-confirm" | "cg-date-confirm"
                    | "wg-date-confirm" => Some(ui_share::input::KEY_ENTER),
                    "cg-next" | "cg-begin" => Some(ui_share::input::KEY_TAB),
                    "cg-quit" | "wg-abort" | "wg-back" | "tmpl-back"
                    | "wg-manage-back" | "cg-edit-cancel"
                    | "wg-edit-cancel" | "tmpl-edit-cancel"
                    | "cg-loc-cancel" | "cg-date-cancel"
                    | "wg-date-cancel" => Some(ui_share::input::KEY_ESCAPE),
                    "cg-sort" => Some('s' as i32),
                    "cg-filter-reset" => Some('r' as i32),
                    "cg-gender" => Some('@' as i32),
                    "cg-outfit" => Some('$' as i32),
                    "cg-random-name" => Some('n' as i32),
                    "cg-random-desc" => Some('*' as i32),
                    "cg-save-template" => Some('!' as i32),
                    "cg-location" => Some('/' as i32),
                    "cg-date-cataclysm" => Some('#' as i32),
                    "cg-date-game" => Some('&' as i32),
                    "cg-reset-calendar" => Some('~' as i32),
                    "cg-reroll" => Some('%' as i32),
                    "cg-reroll-scenario" => Some('^' as i32),
                    "wg-random-name" => Some('*' as i32),
                    "wg-randomize" => Some('a' as i32),
                    "wg-advanced" => Some('s' as i32),
                    "wg-mods" => Some('m' as i32),
                    "wg-mod-save-default" => Some('s' as i32),
                    "wg-mod-description" => Some('v' as i32),
                    "cg-confirm-yes" | "wg-confirm-yes"
                    | "tmpl-confirm-yes" => Some('y' as i32),
                    "cg-confirm-no" | "wg-confirm-no"
                    | "tmpl-confirm-no" => Some('n' as i32),
                    "cg-template-load" | "tmpl-template-load" => {
                        Some('l' as i32)
                    }
                    "cg-template-delete" | "tmpl-template-delete" => {
                        Some('d' as i32)
                    }
                    "cg-template-cancel" | "tmpl-template-cancel" => {
                        Some('c' as i32)
                    }
                    "cg-date-day-minus" | "wg-date-day-minus" => {
                        Some(ui_share::input::KEY_LEFT)
                    }
                    "cg-date-day-plus" | "wg-date-day-plus" => {
                        Some(ui_share::input::KEY_RIGHT)
                    }
                    "cg-date-week-minus" | "wg-date-week-minus" => {
                        Some(ui_share::input::KEY_PAGE_UP)
                    }
                    "cg-date-week-plus" | "wg-date-week-plus" => {
                        Some(ui_share::input::KEY_PAGE_DOWN)
                    }
                    "cg-date-hour-minus" | "wg-date-hour-minus" => {
                        Some(ui_share::input::KEY_DOWN)
                    }
                    "cg-date-hour-plus" | "wg-date-hour-plus" => {
                        Some(ui_share::input::KEY_UP)
                    }
                    "cg-date-reset" | "wg-date-reset" => Some('~' as i32),
                    "wg-manage-choose" => {
                        // Cursor entry's hotkey.
                        let cursor = self
                            .ui
                            .world_manage_menu_view(&view)
                            .cursor
                            .clamp(0, 5) as usize;
                        Some(['m', 's', 't', 'c', 'd', 'r'][cursor] as i32)
                    }
                    _ => None,
                } {
                    // Capturing guards: filter entry takes
                    // printable keys as text; modal modes
                    // only answer their own buttons (the
                    // ids above that belong to the modal).
                    let modal = self.ui.cg_capturing()
                        && !self.ui.cg_filter_editing()
                        && !self.ui.wg_search_capturing();
                    let modal_button = [
                        "-confirm-yes", "-confirm-no", "-edit-confirm",
                        "-edit-cancel", "-template-load",
                        "-template-delete", "-template-cancel",
                        "-loc-cancel", "-date-day-minus",
                        "-date-day-plus", "-date-week-minus",
                        "-date-week-plus", "-date-hour-minus",
                        "-date-hour-plus", "-date-confirm",
                        "-date-cancel", "-date-reset",
                    ]
                    .iter()
                    .any(|suffix| id.ends_with(suffix));
                    if (self.ui.cg_filter_editing()
                        || self.ui.wg_search_capturing())
                        && key != ui_share::input::KEY_ESCAPE
                        && key != ui_share::input::KEY_ENTER
                    {
                        false
                    } else if modal && !modal_button {
                        false
                    } else if !modal && modal_button {
                        // Modal buttons only exist inside
                        // their modal.
                        false
                    } else {
                        return self.replay_key(reg, key);
                    }
                } else {
                    false
                }
            }
            UiState::VehicleInteract
                if self.ui.menu_style() == MenuStyle::Modern =>
            {
                // Slice 5: Modern vehicle-interact mouse
                // dispatch. Verb/confirm buttons carry
                // their CDDA key in action_keys and never
                // come here; these are the mouse-only
                // selections (diagram cell, part row,
                // install/contents/shape row, section
                // toggle, search box). Row picks seat the
                // session cursor exactly as j/k would, then
                // synthesize Enter so execution stays on
                // the one veh_edit_key path.
                use crate::veh_edit::{VehEditMode, INSTALL_TABS};
                let enter = |world: &mut Self| {
                    let mut input = InputT::default();
                    input.kind = InputKind::Key;
                    input.key_code = ui_share::input::KEY_ENTER;
                    input.pressed = true;
                    world.apply_input(reg, &input)
                };
                if let Some(key) = id
                    .strip_prefix("veh-toggle-")
                    .or_else(|| id.strip_prefix("veh-heading-"))
                {
                    self.ui.toggle_veh_section(key)
                } else if id == "veh-search" || id == "veh-match-count" {
                    // Search-box click opens filter entry
                    // on the upstream _filter tab (typing is
                    // rules-intercepted; Enter commits).
                    match self.ui.veh_edit_session_mut() {
                        Some(s)
                            if s.mode == VehEditMode::InstallList
                                && !s.install_filter_editing =>
                        {
                            s.install_tab = INSTALL_TABS.len() - 1;
                            s.install_filter_editing = true;
                            true
                        }
                        _ => false,
                    }
                } else if let Some(rest) = id.strip_prefix("veh-cell-") {
                    // veh-cell-<x>-<y>, coords may be negative.
                    let parse = |t: &str| -> Option<(i32, i32)> {
                        let bytes = t.as_bytes();
                        for i in 1..bytes.len() {
                            if bytes[i] == b'-' {
                                if let (Ok(x), Ok(y)) = (
                                    t[..i].parse::<i32>(),
                                    t[i + 1..].parse::<i32>(),
                                ) {
                                    return Some((x, y));
                                }
                            }
                        }
                        None
                    };
                    match (parse(rest), self.veh_edit_view(reg)) {
                        (Some((x, y)), Some(view))
                            if x >= view.bounds_min[0]
                                && x <= view.bounds_max[0]
                                && y >= view.bounds_min[1]
                                && y <= view.bounds_max[1] =>
                        {
                            match self.ui.veh_edit_session_mut() {
                                Some(s)
                                    if s.mode == VehEditMode::Browse
                                        && s.cursor_mount[..2] != [x, y] =>
                                {
                                    s.cursor_mount[0] = x;
                                    s.cursor_mount[1] = y;
                                    s.selected = 0;
                                    s.desc_scroll = 0;
                                    true
                                }
                                _ => false,
                            }
                        }
                        _ => false,
                    }
                } else if let Some(n) = id
                    .strip_prefix("veh-part-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match (self.veh_edit_view(reg), self.ui.veh_edit_session_mut()) {
                        (Some(view), Some(s))
                            if s.mode == VehEditMode::Browse
                                && n < view.parts_at_cursor.len() =>
                        {
                            s.selected = n;
                            s.desc_scroll = n;
                            true
                        }
                        _ => false,
                    }
                } else if let Some(sid) = id.strip_prefix("veh-install-") {
                    // Seat the tab-list cursor on this
                    // candidate (switching to the _all tab /
                    // clearing a hiding filter when needed),
                    // then Enter opens its confirm — the
                    // keyboard path, mouse-seated.
                    let Some(view) = self.veh_edit_view(reg) else {
                        return Vec::new();
                    };
                    if view.mode != VehEditMode::InstallList
                        || !view.install_all.iter().any(|c| c.string_id == sid)
                    {
                        false
                    } else {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.install_tab = 0;
                            if !view
                                .install_candidates
                                .iter()
                                .any(|c| c.string_id == sid)
                            {
                                s.install_filter.clear();
                            }
                        }
                        let view = self.veh_edit_view(reg);
                        let pos = view.and_then(|v| {
                            v.install_candidates
                                .iter()
                                .position(|c| c.string_id == sid)
                        });
                        match pos {
                            Some(pos) => {
                                if let Some(s) = self.ui.veh_edit_session_mut() {
                                    s.install_cursor = pos;
                                    s.msg_scroll = 0;
                                }
                                return enter(self);
                            }
                            None => false,
                        }
                    }
                } else if let Some(n) = id
                    .strip_prefix("veh-contents-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let ok = match self.ui.veh_edit_session_mut() {
                        Some(s) if s.mode == VehEditMode::ContentsList => {
                            s.contents_cursor = n;
                            true
                        }
                        _ => false,
                    };
                    if ok {
                        return enter(self);
                    }
                    false
                } else if let Some(n) = id
                    .strip_prefix("veh-shape-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let ok = match self.ui.veh_edit_session_mut() {
                        Some(s) if s.mode == VehEditMode::ShapeList => {
                            s.shape_cursor = n;
                            true
                        }
                        _ => false,
                    };
                    if ok {
                        return enter(self);
                    }
                    false
                } else {
                    false
                }
            }
            // M9: ActionMenu / debug / editmap / wish /
            // minigames (mockups 23-26), global Modern.
            UiState::ActionMenu
            | UiState::DebugMenu
            | UiState::DebugMode
            | UiState::DebugPick
            | UiState::EditMap
            | UiState::GameChoice
            | UiState::Sokoban
            | UiState::Minesweeper
            | UiState::LightsOn
                if self.ui.modern_remaining() =>
            {
                return self.apply_m9_menu_action(reg, id);
            }
            _ => false,
        };
        if changed {
            self.ui_flush(reg)
        } else {
            Vec::new()
        }
    }

    /// M9 menu-action dispatch (mockups 23-26 +
    /// ActionMenu): centralized -- debug entries run
    /// `execute_debug_action`, picks `execute_pick_action`,
    /// games replay Classic keys, exit spends 900s via
    /// `execute_minigame_action`. Wish count/target,
    /// editmap brush paint/undo are the Modern
    /// conveniences; Classic keys unchanged.
    fn apply_m9_menu_action(
        &mut self,
        reg: &DefRegistry,
        id: &str,
    ) -> Vec<MessageT> {
        use ui_share::input::{KEY_ENTER, KEY_ESCAPE, KEY_TAB};
        let state = self.ui.state();
        // Capturing guard: while search/text/count entry
        // is open, only confirm/cancel/search ids act.
        if self.ui.debug_capturing()
            && !matches!(
                id,
                "dbg-search" | "dbg-close" | "dbg-confirm" | "dbg-cancel"
            )
        {
            return Vec::new();
        }
        match state {
            UiState::ActionMenu => {
                if let Some(n) = id
                    .strip_prefix("act-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if n < self.ui.action_menu_rows().len() {
                        return self.execute_action_menu_entry(reg, n);
                    }
                    return Vec::new();
                }
                match id {
                    "act-enter" => self.replay_key(reg, KEY_ENTER),
                    "act-close" => self.replay_key(reg, KEY_ESCAPE),
                    _ => Vec::new(),
                }
            }
            UiState::DebugMenu
            | UiState::DebugMode
            | UiState::DebugPick
            | UiState::EditMap => {
                // Tabs.
                if let Some(tab) = id.strip_prefix("dbg-tab-") {
                    if tab == "editmap" && state != UiState::EditMap {
                        // Fresh editor centred on player,
                        // unless returning from its picker.
                        let from_picker = state == UiState::DebugPick;
                        if from_picker {
                            self.ui.open_editmap_keep();
                        } else {
                            self.ui.open_editmap(
                                self.player_pos(),
                                crate::ui::EditMode::Normal,
                            );
                        }
                        return self.ui_flush(reg);
                    }
                    if self.ui.dbg_click_tab(tab) {
                        return self.ui_flush(reg);
                    }
                    return Vec::new();
                }
                if id == "dbg-search" {
                    let changed = match state {
                        UiState::DebugPick => {
                            // Picker filter: the `/` key path.
                            return self.replay_key(reg, '/' as i32);
                        }
                        _ => self.ui.dbg_open_search(),
                    };
                    return if changed {
                        self.ui_flush(reg)
                    } else {
                        Vec::new()
                    };
                }
                if let Some(slug) = id.strip_prefix("dbg-heading-") {
                    let name = crate::debug::DEBUG_CATEGORIES
                        .iter()
                        .find(|c| {
                            c.name.to_ascii_lowercase().replace(' ', "-")
                                == slug
                        })
                        .map(|c| c.name);
                    return match name {
                        Some(name) if self.ui.dbg_toggle_section(name) => {
                            self.ui_flush(reg)
                        }
                        _ => Vec::new(),
                    };
                }
                if let Some(rest) = id.strip_prefix("dbg-row-") {
                    let mut parts = rest.split('-');
                    let cat = parts.next().and_then(|v| v.parse::<usize>().ok());
                    let idx = parts.next().and_then(|v| v.parse::<usize>().ok());
                    if let (Some(cat), Some(idx)) = (cat, idx) {
                        return match self.ui.dbg_activate_entry(cat, idx) {
                            Some(action) => {
                                self.execute_debug_ui_action(reg, action)
                            }
                            None => self.ui_flush(reg),
                        };
                    }
                    return Vec::new();
                }
                if let Some(row) = id
                    .strip_prefix("dbg-mode-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if row < 2 + crate::debug::DEBUG_FILTERS.len() {
                        self.ui.set_cursor(
                            self.ui
                                .debug_mode_visible_rows()
                                .iter()
                                .position(|&r| r == row)
                                .unwrap_or(0),
                        );
                        return self.execute_debug_ui_action(
                            reg,
                            crate::ui::Ui::debug_mode_action(row),
                        );
                    }
                    return Vec::new();
                }
                if let Some(n) = id
                    .strip_prefix("dbg-pick-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    // Click selects; Choose/Enter executes
                    // (huge lists: detail first).
                    let view = self.ui_view(reg);
                    if n < self.ui.pick_display_rows(&view).len() {
                        self.ui.set_cursor(n);
                        return self.ui_flush(reg);
                    }
                    return Vec::new();
                }
                match id {
                    "dbg-run" => match state {
                        UiState::DebugMenu => {
                            let visible = self.ui.debug_visible_entries();
                            let idx = self
                                .ui
                                .cursor()
                                .min(visible.len().saturating_sub(1));
                            match visible.get(idx) {
                                Some(&(cat, e)) => {
                                    match self.ui.dbg_activate_entry(cat, e) {
                                        Some(action) => self
                                            .execute_debug_ui_action(reg, action),
                                        None => self.ui_flush(reg),
                                    }
                                }
                                None => Vec::new(),
                            }
                        }
                        UiState::DebugMode => {
                            let visible = self.ui.debug_mode_visible_rows();
                            let idx = self
                                .ui
                                .cursor()
                                .min(visible.len().saturating_sub(1));
                            match visible.get(idx) {
                                Some(&row) => self.execute_debug_ui_action(
                                    reg,
                                    crate::ui::Ui::debug_mode_action(row),
                                ),
                                None => Vec::new(),
                            }
                        }
                        _ => Vec::new(),
                    },
                    "dbg-pick-choose" => {
                        let view = self.ui_view(reg);
                        let (changed, action) =
                            self.ui.dbg_pick_activate_cursor(&view);
                        match action {
                            Some(action) => {
                                self.execute_debug_ui_action(reg, action)
                            }
                            None if changed => self.ui_flush(reg),
                            None => Vec::new(),
                        }
                    }
                    "dbg-wish-count-minus" => {
                        if self.ui.wish_adjust_count(-1) {
                            self.ui_flush(reg)
                        } else {
                            Vec::new()
                        }
                    }
                    "dbg-wish-count-plus" => {
                        if self.ui.wish_adjust_count(1) {
                            self.ui_flush(reg)
                        } else {
                            Vec::new()
                        }
                    }
                    "dbg-wish-count-edit" => {
                        if self.ui.wish_open_count_edit() {
                            self.ui_flush(reg)
                        } else {
                            Vec::new()
                        }
                    }
                    "dbg-wish-target-inventory" => {
                        if self.ui.wish_set_target(false) {
                            self.ui_flush(reg)
                        } else {
                            Vec::new()
                        }
                    }
                    "dbg-wish-target-ground" => {
                        if self.ui.wish_set_target(true) {
                            self.ui_flush(reg)
                        } else {
                            Vec::new()
                        }
                    }
                    "dbg-wish-spawn" => self.execute_wish_spawn(reg),
                    "edit-brush-terrain"
                    | "edit-brush-furniture"
                    | "edit-brush-trap" => {
                        let (key, purpose, title) = match id {
                            "edit-brush-terrain" => (
                                'e',
                                crate::debug::PickPurpose::EditTerrain,
                                "Paint terrain",
                            ),
                            "edit-brush-furniture" => (
                                'r',
                                crate::debug::PickPurpose::EditFurniture,
                                "Paint furniture",
                            ),
                            _ => (
                                't',
                                crate::debug::PickPurpose::EditTrap,
                                "Paint trap",
                            ),
                        };
                        let _ = key;
                        self.ui.set_edit_brush_pick(true);
                        self.ui.open_pick(purpose, title, UiState::EditMap);
                        self.ui_flush(reg)
                    }
                    "edit-brush-clear" => {
                        self.ui.set_edit_brush(None);
                        self.ui_flush(reg)
                    }
                    "edit-undo" => self.execute_edit_undo(reg),
                    "edit-shape" => self.replay_key(reg, KEY_TAB),
                    "edit-show-all" => self.replay_key(reg, 'v' as i32),
                    "edit-confirm" => self.replay_key(reg, KEY_ENTER),
                    "edit-close" | "dbg-close" | "dbg-cancel" => {
                        self.replay_key(reg, KEY_ESCAPE)
                    }
                    "dbg-confirm" => self.replay_key(reg, KEY_ENTER),
                    _ => {
                        if let Some(key) = id
                            .strip_prefix("edit-feature-")
                            .and_then(|s| s.chars().next())
                        {
                            return self.execute_edit_feature(reg, key);
                        }
                        if let Some(rest) = id.strip_prefix("edit-cell_") {
                            let mut parts = rest.split('_');
                            let x = parts
                                .next()
                                .and_then(|v| v.parse::<i32>().ok());
                            let y = parts
                                .next()
                                .and_then(|v| v.parse::<i32>().ok());
                            if let (Some(x), Some(y)) = (x, y) {
                                let z = self.ui.edit_state().cursor[2];
                                return self.execute_edit_click(
                                    reg,
                                    [x, y, z],
                                );
                            }
                        }
                        Vec::new()
                    }
                }
            }
            UiState::GameChoice
            | UiState::Sokoban
            | UiState::Minesweeper
            | UiState::LightsOn => {
                if let Some(n) = id
                    .strip_prefix("game-row-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    // Choice / difficulty row: cursor +
                    // the Classic Enter path.
                    self.ui.set_cursor(n);
                    return self.replay_key(reg, KEY_ENTER);
                }
                if let Some(rest) = id.strip_prefix("game-flag-") {
                    let mut parts = rest.split('-');
                    let x = parts.next().and_then(|v| v.parse::<usize>().ok());
                    let y = parts.next().and_then(|v| v.parse::<usize>().ok());
                    if let (Some(x), Some(y)) = (x, y) {
                        if self.ui.game_flag_cell(x, y) {
                            return self.ui_flush(reg);
                        }
                    }
                    return Vec::new();
                }
                if let Some(rest) = id.strip_prefix("game-cell-") {
                    let mut parts = rest.split('-');
                    let x = parts.next().and_then(|v| v.parse::<usize>().ok());
                    let y = parts.next().and_then(|v| v.parse::<usize>().ok());
                    if let (Some(x), Some(y)) = (x, y) {
                        let (changed, action) =
                            self.ui.game_click_cell(x, y);
                        if let Some(action) = action {
                            return self.execute_minigame_action(reg, action);
                        }
                        if changed {
                            return self.ui_flush(reg);
                        }
                    }
                    return Vec::new();
                }
                if let Some(rest) = id.strip_prefix("game-lights-size-") {
                    let mut parts = rest.split('x');
                    let w = parts.next().and_then(|v| v.parse::<usize>().ok());
                    let h = parts.next().and_then(|v| v.parse::<usize>().ok());
                    if let (Some(w), Some(h)) = (w, h) {
                        if self.ui.game_lights_resize(Some((w, h))) {
                            return self.ui_flush(reg);
                        }
                    }
                    return Vec::new();
                }
                match id {
                    "game-choose" | "game-confirm" | "game-reveal" => {
                        self.replay_key(reg, KEY_ENTER)
                    }
                    "game-quit" | "game-back" => {
                        self.replay_key(reg, KEY_ESCAPE)
                    }
                    "game-pad-up" => self.replay_key(reg, 'k' as i32),
                    "game-pad-down" => self.replay_key(reg, 'j' as i32),
                    "game-pad-left" => self.replay_key(reg, 'h' as i32),
                    "game-pad-right" => self.replay_key(reg, 'l' as i32),
                    "game-undo" => self.replay_key(reg, 'u' as i32),
                    "game-restart" => self.replay_key(reg, 'r' as i32),
                    "game-next" => self.replay_key(reg, '=' as i32),
                    "game-prev" => self.replay_key(reg, '-' as i32),
                    "game-flag-btn" => self.replay_key(reg, 'f' as i32),
                    "game-new" => match state {
                        UiState::LightsOn => {
                            if self.ui.game_lights_resize(None) {
                                self.ui_flush(reg)
                            } else {
                                Vec::new()
                            }
                        }
                        _ => self.replay_key(reg, 'n' as i32),
                    },
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    /// Modern wish spawn (mockup 23): count + target over
    /// the Classic single carried grant.
    fn execute_wish_spawn(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let view = self.ui_view(reg);
        let Some(id) = self.ui.wish_selected_id(&view) else {
            return Vec::new();
        };
        let item = reg.id_of(crate::Kind::Item, &id);
        if item == 0 {
            self.log(format!("No such item: {id}"));
            return self.debug_done(reg);
        }
        let count = self.ui.wish_count().clamp(1, 999);
        if self.ui.wish_ground() {
            let Some(pos) = self.player_pos() else {
                return Vec::new();
            };
            if !self.add_tile_item(pos, item, count as u16) {
                self.ui.set_debug_notice(
                    "Ground spawn refused: no tile under you.".to_string(),
                );
                return self.ui_flush(reg);
            }
            self.log(format!(
                "You wish for {} x{count} (ground).",
                Self::item_display_name(reg, item)
            ));
        } else {
            for _ in 0..count {
                self.carried_add(item);
            }
            self.log(format!(
                "You wish for {} x{count}.",
                Self::item_display_name(reg, item)
            ));
        }
        self.debug_done(reg)
    }

    /// Snapshot terrain/furniture/trap at targets for
    /// editmap undo (paint + Classic feature apply).
    fn edit_snapshot(
        &self,
        targets: &[[i32; 3]],
    ) -> Vec<([i32; 3], u32, u32, u32)> {
        targets
            .iter()
            .filter_map(|&pos| {
                let (b, i) = self.tile_at(pos)?;
                let t = &self.blocks[b].tiles[i];
                Some((pos, t.terrain, t.furniture, t.trap))
            })
            .collect()
    }

    /// Editmap Modern cell click: paint / move / confirm.
    fn execute_edit_click(
        &mut self,
        reg: &DefRegistry,
        pos: [i32; 3],
    ) -> Vec<MessageT> {
        use crate::ui::EditClick;
        match self.ui.edit_click_cell(pos) {
            EditClick::None => Vec::new(),
            EditClick::Moved => self.ui_flush(reg),
            EditClick::Confirm => {
                self.replay_key(reg, ui_share::input::KEY_ENTER)
            }
            EditClick::Paint(pos) => {
                let Some((kind, id, _label)) = self.ui.edit_brush() else {
                    return Vec::new();
                };
                let snapshot = self.edit_snapshot(&[pos]);
                let done = match kind {
                    'e' => {
                        let terrain = reg.id_of(crate::Kind::Terrain, &id);
                        terrain != 0 && self.set_terrain(pos, terrain)
                    }
                    'r' => {
                        let furniture = if id.is_empty() {
                            0
                        } else {
                            reg.id_of(crate::Kind::Furniture, &id)
                        };
                        self.set_furniture(pos, furniture)
                    }
                    't' => {
                        let trap = if id.is_empty() {
                            0
                        } else {
                            reg.id_of(crate::Kind::Trap, &id)
                        };
                        self.set_trap(pos, trap)
                    }
                    _ => false,
                };
                if done {
                    self.ui.push_edit_undo(snapshot);
                    self.recompute_visibility(reg);
                    self.ui.edit_state_mut().notice = format!(
                        "painted {} at ({}, {})",
                        if id.is_empty() { "(none)" } else { &id },
                        pos[0],
                        pos[1]
                    );
                    self.debug_flush(reg)
                } else {
                    self.ui.edit_state_mut().notice =
                        format!("paint refused at ({}, {})", pos[0], pos[1]);
                    self.ui_flush(reg)
                }
            }
        }
    }

    /// Editmap undo: restore the last paint/apply
    /// snapshot (terrain/furniture/trap).
    fn execute_edit_undo(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(snapshot) = self.ui.pop_edit_undo() else {
            return Vec::new();
        };
        let n = snapshot.len();
        for (pos, terrain, furniture, trap) in snapshot {
            if terrain != 0 {
                self.set_terrain(pos, terrain);
            }
            self.set_furniture(pos, furniture);
            self.set_trap(pos, trap);
        }
        self.recompute_visibility(reg);
        self.ui.edit_state_mut().notice =
            format!("undid edit on {n} tile(s)");
        self.debug_flush(reg)
    }

    /// Publish the UI after a state-machine change: the
    /// pre-frame messages (HudView / MenuView / crafting
    /// verdict, slice 8 order) + their UiFrame, or
    /// nothing if
    /// the store write failed (`refresh_ui` logs it) — a
    /// MenuView is never sent without its UiFrame, so the
    /// engine's pairing rule cannot strand a stale menu.
    pub(crate) fn ui_flush(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        // HudView / MenuView / crafting verdict ride
        // immediately before their UiFrame, in that
        // order (ui_messages pairing rule).
        self.ui_messages(reg)
    }

    /// One pressed Key, routed by the UI mode (S4).
    pub(crate) fn apply_key(&mut self, reg: &DefRegistry, key_code: i32, modifiers: u32) -> Vec<MessageT> {
        // Command palette opener: F4 (Joey 2026-12-09:
        // keyboard matches CDDA exactly; the palette maps
        // to a key with no CDDA action bound). F4 is bound
        // in NO context in CDDA 0.I-1's default
        // keybindings (data/raw/keybindings.json — checked
        // every context; F4/F6-F12 and ':' are the unbound
        // keys), so it collides with nothing. Modern only,
        // from Gameplay or any UiInput state except
        // MainMenu (no game behind it) and Options; F4
        // inside the palette closes it back. In Classic
        // (and MainMenu/Options) F4 does what CDDA does
        // with an unbound key: nothing, no turn. Ctrl+K
        // (the slice-5 invention) is gone: it is the plain
        // `k` key again in both styles. Modifiers are
        // otherwise ignored, as before.
        let _ = modifiers;
        if key_code == ui_share::input::KEY_F1 + 3 {
            if !self.ui.modern_selectors()
                || matches!(self.ui.state(), UiState::MainMenu | UiState::Options)
                || self.ui.state().is_new_game()
            {
                return Vec::new();
            }
            if self.ui.state() == UiState::Palette {
                self.ui.close_palette();
            } else {
                // Recipe entries need the crafting index;
                // install it the way first publish does.
                if !self.ui.has_crafting_index() {
                    self.ui.set_crafting_index(std::sync::Arc::new(
                        crate::ui::CraftingIndex::build(reg),
                    ));
                }
                self.ui.open_palette();
            }
            return self.ui_flush(reg);
        }
        // Enter in the contextual dropdown executes the
        // cursor entry (slice 9; j/k/arrows navigate — CDDA
        // menu navigation, no invented bindings).
        if key_code == ui_share::input::KEY_ENTER
            && self.ui.state() == UiState::ContextMenu
        {
            let idx = self.ui.cursor();
            return self.execute_context_entry(reg, idx);
        }
        // Enter in the action menu executes the cursor
        // entry (slice 1; category/back navigation is
        // Ui-side, action execution is the world's
        // centralized dispatcher).
        if key_code == ui_share::input::KEY_ENTER
            && self.ui.state() == UiState::ActionMenu
        {
            let idx = self.ui.cursor();
            return self.execute_action_menu_entry(reg, idx);
        }
        // `?` (HELP_KEYBINDINGS) over Look / ListItems /
        // ActionMenu: CDDA registers it in those contexts
        // too; Help returns to the state it opened over.
        if char::from_u32(key_code as u32) == Some('?')
            && (matches!(
                self.ui.state(),
                UiState::LookAround | UiState::ListItems | UiState::ActionMenu
            ) || (self.ui.state() == UiState::AdvancedInventory
                && !self.ui.adv_filter_editing()
                && !self.ui.adv_detail_open()
                && self.ui.adv_qty_prompt().is_none()
                && self.ui.contents_for().is_none())
            || (self.ui.state() == UiState::Overmap
                && !self.ui.overmap_capturing())
            || ((self.ui.state() == UiState::Missions
                && !self.ui.mis_capturing())
                || (self.ui.state() == UiState::Factions
                    && !self.ui.fac_capturing())
                || self.ui.state() == UiState::Scores)
            || (self.ui.state() == UiState::Diary && !self.ui.diary_capturing())
            || (matches!(
                self.ui.state(),
                UiState::Bionics
                    | UiState::Mutations
                    | UiState::Medical
                    | UiState::BodyStatus
                    | UiState::SortArmor
            ) && !self.ui.slice6_capturing())
            || (matches!(
                self.ui.state(),
                UiState::Construction | UiState::Zones
            ) && !self.ui.slice7_capturing())
            || (self.ui.state().is_manager() && !self.ui.mgr_capturing())
            || (matches!(
                self.ui.state(),
                UiState::ChatMenu
                    | UiState::ChatSelect
                    | UiState::Dialogue
                    | UiState::Trade
                    | UiState::NpcMenu
            ) && !self.ui.chat_capturing())
            || (self.ui.state().is_new_game() && !self.ui.cg_capturing())
            || (matches!(
                self.ui.state(),
                UiState::DebugMenu | UiState::DebugMode | UiState::EditMap
            ) && !self.ui.debug_capturing())
            || self.ui.state().is_minigame())
        {
            let prev = self.ui.state();
            self.ui.open_help(prev);
            return self.ui_flush(reg);
        }
        // Enter in the palette executes the selected entry
        // through its own key's path (world intercept, the
        // selector-Enter shape).
        if key_code == ui_share::input::KEY_ENTER
            && self.ui.state() == UiState::Palette
        {
            return self.confirm_palette(reg);
        }
        // UiInput: the state machine consumes the key; the
        // world does not change and no turn is consumed.
        if self.ui.mode() == UiMode::UiInput {
            // Vehicle editing slice 1: session invalidation
            // is checked on input — if the vehicle is gone
            // (all parts removed / vehicle removed) or the
            // player is out of examine range of every part,
            // the session closes with a message instead of
            // acting on stale state. Never a turn.
            if self.ui.state() == UiState::VehicleInteract {
                let valid = match (self.ui.veh_edit_session(), self.player_pos()) {
                    (Some(session), Some(player)) => self
                        .vehicles
                        .iter()
                        .find(|v| v.id == session.vehicle_id)
                        .is_some_and(|v| {
                            !v.parts.is_empty()
                                && v.parts.iter().any(|p| {
                                    let abs = v.part_abs(p);
                                    abs[2] == player[2]
                                        && (abs[0] - player[0]).abs() <= 1
                                        && (abs[1] - player[1]).abs() <= 1
                                })
                        }),
                    _ => false,
                };
                if !valid {
                    self.ui.close_vehicle_interact();
                    self.log("The vehicle is no longer within reach.");
                    return self.ui_flush(reg);
                }
            }
            // Vehicle editing slice 2: verb/confirm/text
            // keys execute world rules — intercepted here,
            // before pure UI navigation (selector shape).
            if self.ui.state() == UiState::VehicleInteract {
                if let Some(msgs) = self.veh_edit_key(reg, key_code) {
                    return msgs;
                }
            }
            // Lane M1: Enter in a selector state CONFIRMS —
            // confirmation executes world rules (pickup /
            // drop), so the world intercepts it here, before
            // the state machine (which treats Enter as a
            // no-op). Every other key is pure UI.
            // Modern transfer screen (FO4 rework): Enter
            // transfers the highlighted stack whole (or
            // confirms the amount popup). TAKE ALL is a
            // mouse footer button only (Joey 2026-12-09:
            // keyboard matches CDDA; FO4's R is not a CDDA
            // binding) — the grid click path below and the
            // Blitz document both call transfer_take_all.
            // Classic selectors keep confirm_selector below.
            if self.ui.is_transfer() && key_code == ui_share::input::KEY_ENTER {
                return self.transfer_enter(reg);
            }
            if key_code == ui_share::input::KEY_ENTER && self.ui.state().is_selector() {
                return self.confirm_selector(reg);
            }
            // Lane M2 intercepts, same shape: keys that
            // EXECUTE world rules are the world's, not the
            // state machine's.
            // - Enter in the verb selector confirms the
            //   cursor's verb on the cursor's stack.
            if key_code == ui_share::input::KEY_ENTER
                && self.ui.state() == UiState::VerbSelect
            {
                return self.confirm_verb(reg);
            }
            // - Enter in the repair selector executes the
            // repair (slice 2b).
            if key_code == ui_share::input::KEY_ENTER
                && self.ui.state() == UiState::RepairSelect
            {
                return self.confirm_repair(reg);
            }
            // - Enter in Inventory opens the item-action menu
            //   for the cursor's stack (CDDA's
            //   inventory_item_menu). M2 Modern: Enter/%
            //   focus the detail-pane verbs on the unified
            //   screen (no separate menu); Esc unfocuses
            //   first; a verb hotkey while focused executes
            //   through confirm_action_menu; Enter while
            //   focused executes the first verb (Classic
            //   ItemAction Enter shape).
            if self.ui.state() == UiState::Inventory
                && self.ui.effective_menu_style(crate::ui::MenuId::Inventory)
                    == crate::ui::MenuStyle::Modern
                && !self.ui.sel_editing()
                && self.ui.contents_for().is_none()
            {
                let ch = char::from_u32(key_code as u32);
                if key_code == ui_share::input::KEY_ESCAPE
                    && self.ui.uni_verbs_focused()
                {
                    self.ui.set_uni_verbs_focused(false);
                    return self.ui_flush(reg);
                }
                if key_code == ui_share::input::KEY_ENTER || ch == Some('%') {
                    if self.ui.uni_verbs_focused()
                        && key_code == ui_share::input::KEY_ENTER
                    {
                        return self.confirm_action_menu(reg, key_code);
                    }
                    let view = self.ui_view(reg);
                    self.ui.sel_ensure(&view);
                    if let Some(src) = self.ui.cursor_source() {
                        if self.ui.uni_source()
                            != crate::ui::InvSource::Ground
                        {
                            self.ui.set_action_source(src);
                        }
                    }
                    self.ui.set_uni_verbs_focused(true);
                    return self.ui_flush(reg);
                }
                if self.ui.uni_verbs_focused() {
                    if let Some(src) = self.ui.action_source() {
                        let entries = self.item_action_entries(reg, src);
                        if ch.is_some_and(|c| entries.iter().any(|e| e.key == c)) {
                            return self.confirm_action_menu(reg, key_code);
                        }
                    }
                }
            }
            if key_code == ui_share::input::KEY_ENTER
                && self.ui.state() == UiState::Inventory
                && !(self.ui.sel_editing()
                    && self.ui.effective_menu_style(crate::ui::MenuId::Inventory)
                        == crate::ui::MenuStyle::Modern)
            {
                return self.open_action_menu(reg);
            }
            // M2 destination picker: direction keys choose
            // the DropAdjacent destination while armed.
            if self.ui.state() == UiState::DropAdjacent
                && self.ui.modern_selectors()
                && self.ui.uni_dest_armed()
            {
                let ch = char::from_u32(key_code as u32);
                let dir = match key_code {
                    k if k == ui_share::input::KEY_UP => Some((0, -1)),
                    k if k == ui_share::input::KEY_DOWN => Some((0, 1)),
                    k if k == ui_share::input::KEY_LEFT => Some((-1, 0)),
                    k if k == ui_share::input::KEY_RIGHT => Some((1, 0)),
                    _ => ch.and_then(direction_for_key),
                };
                if let (Some((dx, dy)), Some(pos)) = (dir, self.player_pos()) {
                    self.ui.set_transfer_target(Some([
                        pos[0] + dx,
                        pos[1] + dy,
                        pos[2],
                    ]));
                    self.ui.set_uni_dest_armed(false);
                    return self.ui_flush(reg);
                }
            }
            // - Enter in the item-action menu, and any of the
            //   menu entries' hotkey chars, execute the verb.
            if self.ui.state() == UiState::ItemAction {
                let src = self.ui.action_source();
                let entries = src.map_or(Vec::new(), |s| self.item_action_entries(reg, s));
                let ch = char::from_u32(key_code as u32);
                if key_code == ui_share::input::KEY_ENTER
                    || ch.is_some_and(|c| entries.iter().any(|e| e.key == c))
                {
                    return self.confirm_action_menu(reg, key_code);
                }
            }
            // - Enter in Crafting crafts the selected recipe
            //   (slice 3: Joey reversed D2=A display-only).
            //   While filter entry is open Enter commits the
            //   filter instead (the state machine's arm).
            if key_code == ui_share::input::KEY_ENTER
                && self.ui.state() == UiState::Crafting
                && !self.ui.craft_editing()
                && !self.ui.craft_requirements_open()
            {
                return self.confirm_craft(reg);
            }
            // - Enter in Targeting confirms the throw/shot.
            if key_code == ui_share::input::KEY_ENTER
                && self.ui.state() == UiState::Targeting
            {
                return self.confirm_targeting(reg);
            }
            // - Enter in the wait picker, and any of its
            //   entries' hotkey chars, start the wait.
            if self.ui.state() == UiState::WaitMenu {
                let entries = self.wait_entry_list();
                let ch = char::from_u32(key_code as u32);
                if key_code == ui_share::input::KEY_ENTER
                    || ch.is_some_and(|c| entries.iter().any(|e| e.key == c))
                {
                    return self.confirm_wait(reg, key_code);
                }
            }
            // Slice 6: blind throw (`t` in LookAround,
            // LOK-08 — upstream LOOK throw_blind) and
            // targeting ammo/mode switches (`o`, `s`/`F`,
            // TAR-07 — upstream TARGET SWITCH_AMMO /
            // SWITCH_MODE). Both styles; no turn.
            if self.ui.state() == UiState::LookAround
                && char::from_u32(key_code as u32) == Some('t')
            {
                return self.open_blind_throw(reg);
            }
            // `V` in Look (LOOK LIST_ITEMS): list items /
            // monsters, Esc returns to Look.
            if self.ui.state() == UiState::LookAround
                && char::from_u32(key_code as u32) == Some('V')
            {
                return self.open_list_items(reg, UiState::LookAround);
            }
            // Slice 9 TARGET context (CDDA keybindings +
            // ranged.cpp target_ui): the executing keys
            // are the world's. Aim family / cycle /
            // toggles / center go through the centralized
            // execute_target_action dispatcher; SWITCH_AMMO
            // `o`, SWITCH_MODE `s`/`F` and FIRE `f` keep
            // their existing shared paths. `t` (turret
            // lines, Turrets mode only) and `-` (unload
            // RAS, RELOAD_AND_SHOOT only) are unbound in
            // Fire/Throw targeting upstream and stay
            // unbound here (named gaps, aim.rs).
            if self.ui.state() == UiState::Targeting {
                use crate::aim::TargetAction;
                let ch = char::from_u32(key_code as u32);
                if self.ui.target_throw().is_none() {
                    match ch {
                        Some('o') => return self.switch_ammo(reg),
                        Some('s' | 'F') => return self.switch_mode(reg),
                        _ => {}
                    }
                }
                match key_code {
                    k if k == ui_share::input::KEY_TAB => {
                        // BackTab = Shift+Tab (modifier bit 1).
                        return self.execute_target_action(
                            reg,
                            if modifiers & 1 != 0 {
                                TargetAction::PrevTarget
                            } else {
                                TargetAction::NextTarget
                            },
                        );
                    }
                    k if k == ui_share::input::KEY_PAGE_DOWN => {
                        return self.execute_target_action(reg, TargetAction::NextTarget);
                    }
                    k if k == ui_share::input::KEY_PAGE_UP => {
                        return self.execute_target_action(reg, TargetAction::PrevTarget);
                    }
                    k if k == ui_share::input::KEY_KEYPAD_PERIOD
                        || k == ui_share::input::KEY_KEYPAD_0 + 5 =>
                    {
                        return self.execute_target_action(reg, TargetAction::Aim);
                    }
                    k if k == ui_share::input::KEY_KEYPAD_MULTIPLY => {
                        return self
                            .execute_target_action(reg, TargetAction::ToggleSnapToTarget);
                    }
                    k if k == ui_share::input::KEY_KEYPAD_0 => {
                        return self.execute_target_action(reg, TargetAction::Center);
                    }
                    _ => {}
                }
                match ch {
                    Some('.' | '5') => {
                        return self.execute_target_action(reg, TargetAction::Aim);
                    }
                    Some(',') => {
                        return self.execute_target_action(reg, TargetAction::StopAim);
                    }
                    Some('a') => {
                        return self.execute_target_action(reg, TargetAction::AimedShot);
                    }
                    Some('c') => {
                        return self.execute_target_action(reg, TargetAction::CarefulShot);
                    }
                    Some('p') => {
                        return self.execute_target_action(reg, TargetAction::PreciseShot);
                    }
                    Some('*') => {
                        return self
                            .execute_target_action(reg, TargetAction::ToggleSnapToTarget);
                    }
                    Some('v') => {
                        return self
                            .execute_target_action(reg, TargetAction::ToggleShiftView);
                    }
                    Some('0') => {
                        return self.execute_target_action(reg, TargetAction::Center);
                    }
                    // FIRE is `f` as well as Enter (both
                    // modes: fire and throw).
                    Some('f') => return self.confirm_targeting(reg),
                    _ => {}
                }
                // Shift-view: direction keys move the
                // stored view offset, not the cursor
                // (CDDA shifting_view).
                if self.aim.shifting_view {
                    let dir = match key_code {
                        k if k == ui_share::input::KEY_UP => Some((0, -1)),
                        k if k == ui_share::input::KEY_DOWN => Some((0, 1)),
                        k if k == ui_share::input::KEY_LEFT => Some((-1, 0)),
                        k if k == ui_share::input::KEY_RIGHT => Some((1, 0)),
                        _ => match ch {
                            Some('h' | '4') => Some((-1, 0)),
                            Some('l' | '6') => Some((1, 0)),
                            Some('k' | '8') => Some((0, -1)),
                            Some('j' | '2') => Some((0, 1)),
                            Some('y' | '7') => Some((-1, -1)),
                            Some('u' | '9') => Some((1, -1)),
                            Some('b' | '1') => Some((-1, 1)),
                            Some('n' | '3') => Some((1, 1)),
                            _ => None,
                        },
                    };
                    if let Some((dx, dy)) = dir {
                        self.aim.view_offset[0] += dx;
                        self.aim.view_offset[1] += dy;
                        return self.ui_flush(reg);
                    }
                }
            }
            // Slice 2 compare openers (`I`): Crafting is
            // CDDA COMPARE; Inventory is the task-directed
            // extension (declared in ui.rs). Not while a
            // filter edit is open (`I` types there) or the
            // Modern requirements menu is modal.
            if char::from_u32(key_code as u32) == Some('I')
                && matches!(self.ui.state(), UiState::Inventory | UiState::Crafting)
                && !self.ui.sel_editing()
                && !self.ui.craft_editing()
                && !self.ui.craft_requirements_open()
            {
                // M2 Modern browse: I pins/unpins compare
                // in place; Classic/Crafting keep the
                // compare screens.
                if self.ui.state() == UiState::Inventory
                    && self.ui.effective_menu_style(crate::ui::MenuId::Inventory)
                        == crate::ui::MenuStyle::Modern
                {
                    let view = self.ui_view(reg);
                    self.ui.uni_toggle_pin(&view);
                    return self.ui_flush(reg);
                }
                return self.open_compare(reg);
            }
            // Slice 3 advanced inventory execution keys
            // (ADVANCED_INVENTORY context): Enter single /
            // quantity confirm, M stack, , all, u unload,
            // p auto-pickup, o examine contents. While the
            // quantity prompt / filter / detail / contents
            // overlay captures keys, only Enter (quantity
            // confirm) executes; the rest are view keys.
            if self.ui.state() == UiState::AdvancedInventory {
                let capturing = self.ui.contents_for().is_some()
                    || self.ui.adv_detail_open()
                    || self.ui.adv_filter_editing();
                let qty_open = self.ui.adv_qty_prompt().is_some();
                if !capturing {
                    if key_code == ui_share::input::KEY_ENTER {
                        return self.execute_adv_action(
                            reg,
                            if qty_open {
                                AdvAction::MoveSome
                            } else {
                                AdvAction::MoveSingle
                            },
                        );
                    }
                    if !qty_open {
                        match char::from_u32(key_code as u32) {
                            Some('M') => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::MoveStack,
                                )
                            }
                            Some(',') => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::MoveAll,
                                )
                            }
                            Some('u' | 'U') => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::Unload,
                                )
                            }
                            Some('p') => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::ToggleAutoPickup,
                                )
                            }
                            Some('o') => {
                                return self.execute_adv_action(
                                    reg,
                                    AdvAction::ExamineContents,
                                )
                            }
                            _ => {}
                        }
                    }
                }
            }
            // Slice 3 Inventory examine-contents (`o`,
            // INVENTORY EXAMINE_CONTENTS) + overlay keys.
            if self.ui.state() == UiState::Inventory {
                if self.ui.contents_for().is_some() {
                    let view = self.ui_view(reg);
                    match key_code {
                        k if k == ui_share::input::KEY_ESCAPE => {
                            self.ui.close_contents();
                            return self.ui_flush(reg);
                        }
                        k if k == ui_share::input::KEY_DOWN => {
                            if self.ui.contents_move(&view, 1) {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        k if k == ui_share::input::KEY_UP => {
                            if self.ui.contents_move(&view, -1) {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        _ => {}
                    }
                    match char::from_u32(key_code as u32) {
                        Some('q') => {
                            self.ui.close_contents();
                            return self.ui_flush(reg);
                        }
                        Some('j') => {
                            if self.ui.contents_move(&view, 1) {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        Some('k') => {
                            if self.ui.contents_move(&view, -1) {
                                return self.ui_flush(reg);
                            }
                            return Vec::new();
                        }
                        _ => return Vec::new(),
                    }
                }
                if char::from_u32(key_code as u32) == Some('o')
                    && !self.ui.sel_editing()
                {
                    return self.examine_contents_inventory(reg);
                }
            }
            // Slice 11 chat/dialogue/trade/npc-menu: view
            // keys are the Ui's, execution dispatches
            // centrally (execute_chat_action et al).
            if self.ui.state() == UiState::ChatMenu {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_chat_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_chat_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::ChatSelect {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_chat_select_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_chat_select_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::Dialogue {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_dialogue_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_dialogue_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::Trade {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_trade_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_trade_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::NpcMenu {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_npc_menu_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_npc_menu_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 5 missions/diary: view keys are the
            // Ui's, world-mutating keys dispatch centrally
            // (the overmap shape).
            if self.ui.state() == UiState::Missions {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_missions_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_mission_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::Diary {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_diary_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_diary_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 6 bionics/mutations/sort-armor: view
            // keys are the Ui's, world-mutating keys
            // dispatch centrally (the overmap shape).
            if self.ui.state() == UiState::Bionics {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_bionics_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_bionic_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::Mutations {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_mutations_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_mutation_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::Medical {
                // MEDICAL APPLY (`A`): CDDA
                // avatar_action::use_item — the shared
                // Apply verb selector (heal dispatch
                // inside execute_apply_action).
                if char::from_u32(key_code as u32) == Some('A') {
                    return self.open_verb(reg, ItemVerb::Apply);
                }
                let view = self.ui_view(reg);
                if self.ui.apply_medical_key(key_code, &view) {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::BodyStatus {
                let view = self.ui_view(reg);
                if self.ui.apply_body_key(key_code, &view) {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // M2b Equipment keys: view keys are the Ui's,
            // execution dispatches centrally.
            if self.ui.state() == UiState::Equipment {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_equipment_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_equipment_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::SortArmor {
                // EQUIP_ARMOR (`e`) / EQUIP_ARMOR_HERE
                // (`E`): the shared Wear selector, returning
                // to Sort Armor (verb_return).
                if matches!(char::from_u32(key_code as u32), Some('e' | 'E'))
                    && !self.ui.slice6_capturing()
                {
                    let here = char::from_u32(key_code as u32) == Some('E');
                    let view = self.ui_view(reg);
                    let insert_index =
                        here.then(|| self.ui.sort_insert_index(&view));
                    let ret = crate::ui::VerbReturn {
                        sort_tab: self.ui.sort_tab(),
                        sort_cursor: self.ui.cursor(),
                        insert_index,
                    };
                    if self.verb_eligible(reg, ItemVerb::Wear).is_empty() {
                        self.log(ItemVerb::Wear.empty_message());
                        return self.ui_flush(reg);
                    }
                    self.ui.open_verb(ItemVerb::Wear, self.player_pos());
                    self.ui.set_verb_return(Some(ret));
                    return self.ui_flush(reg);
                }
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_sort_armor_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_sort_armor_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Verb selector Esc with a sort-armor return
            // context goes back to Sort Armor, not
            // Gameplay (slice 6 equip).
            if self.ui.state() == UiState::VerbSelect
                && key_code == ui_share::input::KEY_ESCAPE
            {
                if let Some(ret) = self.ui.verb_return() {
                    self.ui.reopen_sort_armor(ret.sort_tab, ret.sort_cursor);
                    return self.ui_flush(reg);
                }
            }
            // Slice 7 construction/zones: view keys are
            // the Ui's, world-mutating keys dispatch
            // centrally (the overmap shape).
            if self.ui.state() == UiState::Construction {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_construction_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_construction_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::Zones {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_zones_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_zone_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 12 debug/editmap: view keys are the
            // Ui's, execution dispatches centrally.
            if matches!(
                self.ui.state(),
                UiState::DebugMenu | UiState::DebugMode | UiState::DebugPick
            ) {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_debug_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_debug_ui_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            if self.ui.state() == UiState::EditMap {
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_editmap_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_debug_ui_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 13 minigames: logic keys are the Ui's,
            // exit dispatches centrally (15-minute chunk).
            if self.ui.state().is_minigame() {
                let (changed, action) = self.ui.apply_minigame_key(key_code);
                if let Some(action) = action {
                    return self.execute_minigame_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 4 overmap: view keys are the Ui's,
            // world-mutating keys dispatch centrally.
            if self.ui.state() == UiState::Overmap {
                // Slice 12 overmap debug editor / long
                // teleport keys intercept first.
                if let Some(msgs) = self.apply_overmap_debug_key(reg, key_code) {
                    return msgs;
                }
                let view = self.ui_view(reg);
                let (changed, action) = self.ui.apply_overmap_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_overmap_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 10 worldgen/chargen: view keys are
            // the Ui's, world-mutating keys dispatch
            // centrally (modifiers for Shift+Tab).
            if self.ui.state().is_new_game() {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_new_game_key(key_code, modifiers, &view);
                let _ = self.ui.take_cg_pending();
                if let Some(action) = action {
                    return self.execute_new_game_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            // Slice 8 managers: view keys are the Ui's,
            // world-mutating keys dispatch centrally.
            if self.ui.state().is_manager() {
                let view = self.ui_view(reg);
                let (changed, action) =
                    self.ui.apply_manager_key(key_code, &view);
                if let Some(action) = action {
                    return self.execute_manager_action(reg, action);
                }
                if changed {
                    return self.ui_flush(reg);
                }
                return Vec::new();
            }
            let view = self.ui_view(reg);
            let bounds = self.look_bounds();
            if self.ui.apply_ui_key(key_code, &view, bounds) {
                // Slice 10: MainMenu New Game / World
                // Enter parked its action.
                if let Some(action) = self.ui.take_cg_pending() {
                    return self.execute_new_game_action(reg, action);
                }
                // Settings > manager entry (slice 8):
                // snapshot for the save-changes revert.
                if let Some(kind) = self.ui.mgr_open_pending() {
                    self.snapshot_manager(kind);
                }
                // Slice 9 snap-to-target: the stored view
                // offset tracks the cursor.
                if self.ui.state() == UiState::Targeting && self.aim.snap_to_target {
                    if let Some(ppos) = self.player_pos() {
                        let cursor = self.ui.look_cursor();
                        self.aim.view_offset =
                            [cursor[0] - ppos[0], cursor[1] - ppos[1]];
                    }
                }
                return self.ui_flush(reg);
            }
            return Vec::new();
        }

        // Escape on the map closes nothing (menus close from
        // UiInput, handled above): it cancels an armed pending
        // action and is NOT a turn. Before this, Esc fell
        // through to the no-op-turn arm and advanced the clock
        // — and in the windowed app it never even arrived,
        // because the window treated Esc as "quit".
        if key_code == ui_share::input::KEY_ESCAPE {
            self.pending = None;
            self.pending_drop.clear();
            return Vec::new();
        }

        // Arrow keys are directions on the map (the same four
        // cardinals the UI cursor uses in UiInput mode): the
        // special key codes have no char form, so translate
        // them before the char path.
        let arrow_dir = match key_code {
            ui_share::input::KEY_LEFT => Some((-1, 0)),
            ui_share::input::KEY_RIGHT => Some((1, 0)),
            ui_share::input::KEY_UP => Some((0, -1)),
            ui_share::input::KEY_DOWN => Some((0, 1)),
            // Numpad directions (KEYPAD_1..9 around the
            // centre 5, which stays a wait/no-op turn):
            // the engine forwards them distinct from
            // main-row digits, and Look/Targeting read the
            // same set (ui.rs `keypad_dir`).
            k if (ui_share::input::KEY_KEYPAD_0 + 1..=ui_share::input::KEY_KEYPAD_0 + 9)
                .contains(&k)
                && k != ui_share::input::KEY_KEYPAD_0 + 5 =>
            {
                let n = k - ui_share::input::KEY_KEYPAD_0;
                Some(((n - 1) % 3 - 1, 1 - (n - 1) / 3))
            }
            _ => None,
        };
        let key = char::from_u32(key_code as u32).unwrap_or('\0');

        // A pending Open/Close/Bash takes the next direction key.
        if let Some(action) = self.pending.take() {
            // Examine of the player's OWN tile (Lane P5): the
            // wait keys name the tile underfoot — upstream's
            // points_in_radius(pos, 1) includes the avatar's
            // own tile in its choices. A tile outside the
            // valid set ends the prompt silently (a chosen
            // direction not among the highlighted tiles
            // returns nullopt upstream — no message).
            if action == PendingAction::Examine && matches!(key, '.' | ' ') {
                if let Some(pos) = self.player_pos() {
                    if self.examine_targets(reg).contains(&pos) {
                        self.apply_examine(reg, pos);
                        return self.ui_flush(reg);
                    }
                }
                return Vec::new();
            }
            if let Some(dir) = arrow_dir.or_else(|| direction_for_key(key)) {
                match action {
                    PendingAction::Bash => self.apply_bash(reg, dir),
                    PendingAction::Open | PendingAction::Close => {
                        self.apply_open_close(reg, action, dir)
                    }
                    // Examine (Lane P5): the direction names
                    // the tile; a tile in the valid target set
                    // is examined (message-log feedback, no
                    // turn), any other direction ends the
                    // prompt silently — upstream returns
                    // nullopt when the chosen point is not
                    // among the highlighted valid tiles.
                    PendingAction::Examine => {
                        let Some(pos) = self.player_pos() else {
                            return Vec::new();
                        };
                        let target = [pos[0] + dir.0, pos[1] + dir.1, pos[2]];
                        if self.examine_targets(reg).contains(&target) {
                            self.apply_examine(reg, target);
                            return self.ui_flush(reg);
                        }
                        return Vec::new();
                    }
                    // Drop-to-adjacent (Lane M1): drop the
                    // selector's chosen stacks onto the
                    // adjacent tile; the turn flushes.
                    PendingAction::TransferAdjacent => {
                        // Destination picked: open the transfer
                        // screen on that tile. Not a turn.
                        let Some(pos) = self.player_pos() else {
                            return Vec::new();
                        };
                        let target = [pos[0] + dir.0, pos[1] + dir.1, pos[2]];
                        self.ui.open_transfer_adjacent(target, Some(pos));
                        return self.ui_flush(reg);
                    }
                    PendingAction::DropAdjacent => {
                        self.apply_drop_adjacent(reg, dir);
                        // Slice 5: quantity turn cost (max
                        // chosen quantity, as confirm_selector).
                        let turns = self.pending_drop_turns.max(1);
                        self.pending_drop_turns = 1;
                        let mut msgs = Vec::new();
                        for _ in 0..turns {
                            msgs.extend(self.flush_turn(reg));
                        }
                        return msgs;
                    }
                }
                return self.flush_turn(reg);
            }
            // Any other key cancels the pending action and is
            // then processed as its own key below. (A cancelled
            // DropAdjacent forgets its chosen stacks.)
            if action == PendingAction::DropAdjacent {
                self.pending_drop.clear();
            }
        }

        // S9 control ('^', CDDA's control_vehicle binding):
        // take/release the controls of the boarded vehicle.
        // Like every other action it flushes a turn.
        if key == '^' {
            self.control_vehicle(reg);
            return self.flush_turn(reg);
        }
        // Live emitters: 'F' toggles vehicle lights while
        // boarded/controlling (ASSISTANT DEFAULT binding —
        // upstream uses the electronics menu; Joey's call).
        if key == 'F'
            && (self.controlling_vehicle.is_some() || self.player_vehicle.is_some())
        {
            self.execute_toggle_vehicle_lights_action();
            return self.flush_turn(reg);
        }

        // S9 pldrive routing: while controlling a vehicle,
        // direction keys drive (pldrive) instead of stepping,
        // and every other key that reaches here is a no-op
        // turn (the vehicle still rolls in the flush). The
        // UI-open keys (i/&/;) stay live under control — they
        // are not turns — so they bypass this block and reach
        // their match arms below.
        if self.controlling_vehicle.is_some()
            && key_code != ui_share::input::KEY_ENTER
            && key_code != ui_share::input::KEY_KEYPAD_0
            && !matches!(key, 'i' | 'I' | '&' | ';' | 'x' | 'P' | '@' | 'e' | '?' | '0' | 'V' | '/' | 'm' | 'M' | '#' | ')' | 'p' | '[' | 'N' | '{' | '+' | '*' | 'Y' | '!' | 'C')
        {
            if let Some(dir) = arrow_dir.or_else(|| direction_for_key(key)) {
                self.pldrive(dir);
            }
            // '.'/' ' wait, '>'/'<' and the action keys are
            // no-op turns under control (module docs).
            return self.flush_turn(reg);
        }

        // Action menu (CDDA `action_menu` = Enter /
        // KEYPAD_ENTER, slice 1): not a turn. Before this
        // Enter fell through to the no-op-turn arm.
        if key_code == ui_share::input::KEY_ENTER {
            self.ui.open_actions_menu();
            return self.ui_flush(reg);
        }
        // Help `0` / KEYPAD_0 (DEFAULTMODE `help`).
        if key_code == ui_share::input::KEY_KEYPAD_0 {
            self.ui.open_help(UiState::Gameplay);
            return self.ui_flush(reg);
        }
        // KEYPAD_DIVIDE is advinv's keyboard_code binding.
        if key_code == ui_share::input::KEY_KEYPAD_DIVIDE {
            self.ui
                .open(UiState::AdvancedInventory, self.player_pos());
            return self.ui_flush(reg);
        }
        // KEYPAD_MULTIPLY is construct's keyboard_code
        // binding (slice 7).
        if key_code == ui_share::input::KEY_KEYPAD_MULTIPLY {
            return self.open_construction(reg);
        }

        match key {
            // UI-open bindings (§3.3): not turns — one UiFrame,
            // no Delta, the clock does not advance.
            'i' => {
                // M2: browse, per-entry source memory
                // (default Carried).
                let source = self.ui.uni_entry_source('i');
                self.ui.open(UiState::Inventory, self.player_pos());
                self.ui.set_uni_source(source);
                self.ui_flush(reg)
            }
            // Compare two items (CDDA DEFAULTMODE `compare`
            // = `I`, slice 2): pick two carried items,
            // side-by-side def fields. Not a turn.
            'I' => {
                // M2 Modern: compare-pin browse on the
                // unified screen; Classic keeps CompareSelect.
                if self.ui.effective_menu_style(crate::ui::MenuId::Inventory)
                    == crate::ui::MenuStyle::Modern
                {
                    if self.carried_items().is_empty() {
                        self.log("There are no items to compare.".to_string());
                        return self.ui_flush(reg);
                    }
                    self.ui.open(UiState::Inventory, self.player_pos());
                    self.ui.set_uni_compare_mode(true);
                    self.ui_flush(reg)
                } else {
                    self.open_compare(reg)
                }
            }
            '&' => {
                self.ui.open(UiState::Crafting, self.player_pos());
                self.ui_flush(reg)
            }
            // Character (slice 4; CDDA "player_data" = '@'):
            // not a turn — one UiFrame.
            '@' => {
                self.ui.open(UiState::Character, self.player_pos());
                self.ui_flush(reg)
            }
            // Look around ("look" = ';' and 'x' in 0.I-1's
            // keybindings; ';' is the sim's long-standing
            // key, 'x' added by Lane P5).
            ';' | 'x' => {
                self.ui.open(UiState::LookAround, self.player_pos());
                self.ui_flush(reg)
            }
            // Message log (Lane M1; 0.I-1 keybindings:
            // "messages" = 'P'): not a turn — one UiFrame.
            'P' => {
                self.ui.open(UiState::MessageLog, self.player_pos());
                self.ui_flush(reg)
            }
            // Help (slice 1): `?` is CDDA's global
            // HELP_KEYBINDINGS action (registered in
            // DEFAULTMODE, game.cpp; input_context
            // display_menu) and `0` is DEFAULTMODE `help`
            // (display_help) — both real bindings, both
            // open the searchable keybinding list. Not a
            // turn.
            '?' | '0' => {
                self.ui.open_help(UiState::Gameplay);
                self.ui_flush(reg)
            }
            // List items/monsters (CDDA `listitems` = `V`).
            'V' => self.open_list_items(reg, UiState::Gameplay),
            // Advanced inventory (CDDA `advinv` = `/`,
            // slice 3): two-pane Classic screen, not a turn.
            '/' => {
                self.ui
                    .open(UiState::AdvancedInventory, self.player_pos());
                self.ui_flush(reg)
            }
            // Overmap (CDDA DEFAULTMODE `m` "View map",
            // slice 4): synthetic scene-derived overmap,
            // not a turn.
            'm' => {
                self.ui.open(UiState::Overmap, self.player_pos());
                self.ui_flush(reg)
            }
            // Missions (CDDA DEFAULTMODE `missions` = `M`,
            // slice 5): not a turn.
            'M' => {
                self.ui.open_missions(UiState::Gameplay);
                self.ui_flush(reg)
            }
            // Factions (CDDA DEFAULTMODE `factions` = `#`,
            // slice 5): not a turn.
            '#' => {
                self.ui.open(UiState::Factions, self.player_pos());
                self.ui_flush(reg)
            }
            // Diary (CDDA DEFAULTMODE `diary` = `)`,
            // slice 5): opens on the last page like CDDA
            // (diary_last_page). Not a turn.
            ')' => {
                self.ui.open(UiState::Diary, self.player_pos());
                self.ui.diary_goto_last_page(self.diary.pages.len());
                self.ui_flush(reg)
            }
            // Bionics (CDDA DEFAULTMODE `bionics` = `p`,
            // slice 6): not a turn. Initial tab ACTIVE
            // when any activatable bionic is installed.
            'p' => {
                let any_active = self
                    .player_bionics
                    .iter()
                    .any(|b| reg.bionic(&b.id).map(|d| d.activatable()).unwrap_or(false));
                self.ui.open_bionics(any_active);
                self.ui_flush(reg)
            }
            // Mutations (CDDA DEFAULTMODE `mutations` =
            // `[`, slice 6): not a turn.
            '[' => {
                let any_active = self
                    .player_traits
                    .iter()
                    .any(|t| reg.mutation(&t.id).map(|d| d.active).unwrap_or(false));
                self.ui.open_mutations(any_active);
                self.ui_flush(reg)
            }
            // Medical (CDDA DEFAULTMODE `medical` = `N`,
            // slice 6): not a turn.
            'N' => {
                self.ui.open(UiState::Medical, self.player_pos());
                self.ui_flush(reg)
            }
            // Body status (CDDA DEFAULTMODE `bodystatus`
            // = `{`, slice 6): not a turn.
            '{' => {
                self.ui.open(UiState::BodyStatus, self.player_pos());
                self.ui_flush(reg)
            }
            // Sort armor (CDDA DEFAULTMODE `sort_armor` =
            // `+`, slice 6): not a turn. M3: Modern folds
            // sort armor into the M2b Equipment screen
            // (layer order lives there), so Modern `+`
            // opens Equipment; Classic `+` is unchanged.
            // Palette/Help `+` ride this same path.
            '+' => {
                if self.ui.modern_selectors() {
                    self.ui.open_equipment(UiState::Gameplay);
                } else {
                    self.ui.open(UiState::SortArmor, self.player_pos());
                }
                self.ui_flush(reg)
            }
            // Construction (CDDA DEFAULTMODE `construct`
            // = `*`, slice 7): not a turn.
            '*' => self.open_construction(reg),
            // Zones manager (CDDA DEFAULTMODE `zones` =
            // `Y`, slice 7): not a turn.
            'Y' => self.open_zones(reg),
            // Examine (Lane P5, decision D3=A; "examine" =
            // 'e'): CDDA's game::examine over the valid
            // target set (examine_targets). No target: the
            // "nothing nearby" message. Exactly one: examined
            // immediately — the AUTOSELECT_SINGLE_VALID_
            // TARGET option, on by default upstream. Several:
            // arm the direction prompt. Examining is never a
            // turn: every path is one UiFrame or nothing.
            // Chat (DEFAULTMODE `chat` = 'C', game::chat):
            // opens the chat menu; the chosen action costs
            // the turn, cancelling does not.
            'C' => self.open_chat(reg),
            'e' => {
                // While driving, upstream examines the
                // current tile without asking (game::examine
                // player_in_control branch) — slice 1: that
                // opens VEH_INTERACT on the controls mount.
                if self.controlling_vehicle.is_some() {
                    if let Some(pos) = self.player_pos() {
                        self.apply_examine(reg, pos);
                    }
                    return self.ui_flush(reg);
                }
                let targets = self.examine_targets(reg);
                match targets.len() {
                    0 => {
                        self.log("There is nothing that can be examined nearby.");
                        self.ui_flush(reg)
                    }
                    1 => {
                        self.apply_examine(reg, targets[0]);
                        self.ui_flush(reg)
                    }
                    _ => {
                        self.pending = Some(PendingAction::Examine);
                        Vec::new()
                    }
                }
            }
            'o' => {
                self.pending = Some(PendingAction::Open);
                Vec::new()
            }
            'c' => {
                self.pending = Some(PendingAction::Close);
                Vec::new()
            }
            // Smash (0.I-1 keybindings: "smash" = 's'): arm a
            // pending Bash, exactly like Open/Close.
            's' => {
                self.pending = Some(PendingAction::Bash);
                Vec::new()
            }
            // Pickup ("pickup" = 'g', Lane M1): opens the
            // pickup SELECTOR over the player's tile stack —
            // not a turn. Enter in the selector executes the
            // S6 pickup rule (see `confirm_selector`); the
            // pre-M1 instant pickup is gone, not a second path.
            'g' => {
                self.ui.open(UiState::Pickup, self.player_pos());
                self.ui_flush(reg)
            }
            // Drop ("drop" = 'd', Lane M1): opens the drop
            // selector over the carried list — not a turn.
            // Enter executes the S6 drop rule for the chosen
            // stacks onto the player's own tile.
            'd' => {
                self.ui.open(UiState::Drop, self.player_pos());
                self.ui_flush(reg)
            }
            // Drop-to-adjacent ("drop_adj" = 'D', Lane M1):
            // the same selector; confirming arms a direction
            // prompt (PendingAction::DropAdjacent) and the
            // direction key executes the drops there.
            'D' => {
                if self.ui.modern_selectors() {
                    // M2: unified transfer opens immediately
                    // with the 3x3 destination picker armed;
                    // click a tile or press a direction.
                    self.ui.open(UiState::DropAdjacent, self.player_pos());
                    self.ui.set_uni_dest_armed(true);
                    self.log("Drop where? Choose a direction.".to_string());
                    self.ui_flush(reg)
                } else {
                    self.ui.open(UiState::DropAdjacent, self.player_pos());
                    self.ui_flush(reg)
                }
            }
            // Item verbs (Lane M2; 0.I-1 keybindings:
            // "wield" = 'w', "wear" = 'W', "take_off" = 'T',
            // "eat" = 'E', "activate" = 'a', "read" = 'R',
            // "disassemble" = '(', "throw" = 't'): each opens
            // the shared verb selector over its eligible
            // stacks — or, when the eligibility set is empty,
            // logs CDDA's refusal and opens nothing. Neither
            // path is a turn (execution, on confirm, is).
            'w' => self.open_verb(reg, crate::ui::ItemVerb::Wield),
            'W' => self.open_verb(reg, crate::ui::ItemVerb::Wear),
            'T' => self.open_verb(reg, crate::ui::ItemVerb::TakeOff),
            'E' => self.open_verb(reg, crate::ui::ItemVerb::Consume),
            'a' => self.open_verb(reg, crate::ui::ItemVerb::Apply),
            'R' => self.open_verb(reg, crate::ui::ItemVerb::Read),
            '(' => self.open_verb(reg, crate::ui::ItemVerb::Disassemble),
            't' => self.open_verb(reg, crate::ui::ItemVerb::Throw),
            // Fire ("fire" = 'f'): straight to targeting with
            // the wielded gun — CDDA's flow (the fire menu's
            // weapon choice is the wielded weapon in the
            // sim's one-weapon model). The gun/ammo gates run
            // here, with CDDA-class refusals.
            'f' => self.open_fire_targeting(reg),
            // Wait ("wait" = '|' and '\' in 0.I-1's bindings)
            // and sleep ("sleep" = '$'): the duration picker.
            // Not turns — the chosen duration, on confirm, is.
            '|' | '\\' => {
                self.ui.open_wait(false);
                self.ui_flush(reg)
            }
            '$' => {
                self.ui.open_wait(true);
                self.ui_flush(reg)
            }
            // Safemode (slice 8; DEFAULTMODE `safemode`
            // = `!`, `ignore_enemy` = `'`,
            // `whitelist_enemy` = `~`): not turns.
            '!' => self.toggle_safemode_key(reg),
            '\'' => self.ignore_enemy_key(reg),
            '~' => self.whitelist_enemy_key(reg),
            // Stairs (S8): '>' descends, '<' ascends, only
            // from a tile carrying the matching GOES_* flag.
            '>' => {
                if self.safemode_blocks(reg) {
                    return self.ui_flush(reg);
                }
                self.try_z_move(reg, -1);
                self.flush_turn(reg)
            }
            '<' => {
                if self.safemode_blocks(reg) {
                    return self.ui_flush(reg);
                }
                self.try_z_move(reg, 1);
                self.flush_turn(reg)
            }
            _ => {
                // Slice 8 safemode STOP: movement and
                // wait refuse with no turn (bounded
                // check_safe_mode_allowed). Other no-op
                // keys keep their turn.
                let is_move_or_wait = arrow_dir.is_some()
                    || direction_for_key(key).is_some()
                    || matches!(key, '.' | ' ');
                if is_move_or_wait && self.safemode_blocks(reg) {
                    return self.ui_flush(reg);
                }
                if let Some(dir) = arrow_dir.or_else(|| direction_for_key(key)) {
                    self.try_move(reg, dir);
                }
                // '.' / ' ' wait; every other key is a no-op turn.
                self.flush_turn(reg)
            }
        }
    }

    /// Attempt to step the player by `dir`. A blocked step
    /// changes nothing (the caller still flushes the turn).
    /// Stepping into a creature's tile is a bump attack
    /// (S5): the creature takes `PLAYER_MELEE_DAMAGE` and a
    /// HitFlash is queued; the player does not move.
    fn try_move(&mut self, reg: &DefRegistry, dir: (i32, i32)) {
        let Some(pos) = self.player_pos() else {
            return;
        };
        let target = [pos[0] + dir.0, pos[1] + dir.1, pos[2]];
        if let Some(zid) = self.creature_id_at(target) {
            let name = self.entity_display_name(reg, zid);
            let killed = self.damage_entity(reg, zid, PLAYER_MELEE_DAMAGE);
            self.log_player_hit(&name, PLAYER_MELEE_DAMAGE, killed);
            // Slice 11: attacking an NPC turns it hostile
            // (opinion + attitude), if it survives.
            if !killed {
                if let Some(n) = self.npcs.get_mut(zid) {
                    n.opinion.anger += 5;
                    n.opinion.trust -= 5;
                    n.attitude = crate::npc::NpcAttitude::Hostile;
                }
            }
            self.push_effect(hit_flash(target, 0));
            // The scratch runs attacker -> victim (D1); the
            // victim flash above is unchanged.
            if melee_visible(target, self.player_pos(), &self.visible_tiles()) {
                self.push_effect(melee_scratch(pos, target));
            }
            return;
        }
        // S9 boarding (module docs): the player's step onto a
        // vehicle tile follows the boarding rule, not the
        // generic vehicle-block in `passable` (which still
        // governs creatures, and the player entering any
        // non-boardable tile of a vehicle they are not in).
        if let Some((vid, _)) = self.vehicle_part_at(target) {
            let boarded = self.player_vehicle;
            let enters = match boarded {
                // Walking within the vehicle the player is in:
                // any tile of the same vehicle is allowed.
                Some(v) if v == vid => true,
                // Entering from outside: only onto a BOARDABLE
                // part's tile.
                _ => self
                    .vehicle_part_with_flag_at(reg, target, "BOARDABLE")
                    .is_some_and(|(v, _)| v == vid),
            };
            if !enters {
                return; // blocked step; the turn still flushes
            }
            // The ground under the vehicle tile must still be
            // a real tile (a vehicle part over open air is not
            // a floor the sim will board onto).
            if self.tile_at(target).is_none() {
                return;
            }
            self.set_player_pos(target);
            self.player_vehicle = Some(vid);
            self.auto_pickup_at(reg, target);
            // Boarding steps keep the flat 1 s turn: upstream
            // charges the tile's movecost, but the tile under
            // a vehicle part is the vehicle's floor, not the
            // ground's — no move points are spent (the sim's
            // attempted-action convention covers the timing).
            return;
        }
        // map::move_cost_ter_furn, mirrored exactly (see
        // module docs) — `World::passable`.
        if !self.passable(reg, target) {
            return;
        }
        // S9: a successful step off the vehicle (the target
        // holds no part of it — handled above) unboards and
        // releases the controls.
        if self.player_vehicle.is_some() {
            self.player_vehicle = None;
            self.controlling_vehicle = None;
        }
        // Movecost time scaling (Phase 11 follow-up; model
        // in the module docs): the step spends its combined
        // move points from the player's balance, and any
        // refills that drives are elapsed seconds the flush
        // will live through.
        let points = step_move_points(
            self.tile_move_cost(reg, pos),
            self.tile_move_cost(reg, target),
            dir,
        );
        self.set_player_pos(target);
        self.auto_pickup_at(reg, target);
        self.spend_move_points(reg, points);
    }

    /// Attempt a z-move (S8): `dz` -1 descends (`>`), +1
    /// ascends (`<`). See the module docs for the rule and
    /// its upstream grounding. A failed attempt changes
    /// nothing (the caller still flushes the turn).
    fn try_z_move(&mut self, reg: &DefRegistry, dz: i32) {
        let Some(pos) = self.player_pos() else {
            return;
        };
        let flag = if dz < 0 { "GOES_DOWN" } else { "GOES_UP" };
        // Upstream tests ter_furn_flag at the player's tile:
        // either layer (terrain or furniture) can carry it.
        let has = |kind: Kind, id: u32| {
            id != 0
                && reg
                    .def_by_id(kind, id)
                    .is_some_and(|d| d.flags.iter().any(|f| f == flag))
        };
        let terrain = self.terrain_at(pos).unwrap_or(0);
        let furniture = self.furniture_at(pos).unwrap_or(0);
        if !has(Kind::Terrain, terrain) && !has(Kind::Furniture, furniture) {
            return;
        }
        let dest = [pos[0], pos[1], pos[2] + dz];
        // Landing rule: the destination must be a real,
        // passable, unoccupied floor — not open air.
        let Some(dest_terrain) = self.terrain_at(dest) else {
            return;
        };
        let Some(dest_def) = reg.def_by_id(Kind::Terrain, dest_terrain) else {
            return;
        };
        if dest_def.flags.iter().any(|f| f == "NO_FLOOR") {
            return;
        }
        if self.creature_id_at(dest).is_some() || !self.passable(reg, dest) {
            return;
        }
        self.set_player_pos(dest);
        self.auto_pickup_at(reg, dest);
        // A stair move costs upstream's base 100 move points
        // (`game::move_vertical`: `int move_cost = 100`,
        // game.cpp:12331, deducted via `u.mod_moves(
        // -move_cost)` at :12621; the +500 climbing cases
        // are the fallback the sim does not model). From a
        // full balance that is the same 1 s as a floor step.
        self.spend_move_points(reg, 100);
    }

    /// Apply an armed Open/Close to the tile adjacent to the
    /// player in `dir`, following the terrain def's
    /// `open_result` / `close_result` through the registry. A
    /// tile without the transform is a no-op and produces NO
    /// TileChange (nothing mutates, nothing is dirtied). A
    /// transform naming a def the registry does not have is
    /// logged and treated as a no-op — scene/registry problems
    /// must never panic mid-game.
    fn apply_open_close(&mut self, reg: &DefRegistry, action: PendingAction, dir: (i32, i32)) {
        let Some(pos) = self.player_pos() else {
            return;
        };
        let target = [pos[0] + dir.0, pos[1] + dir.1, pos[2]];
        let Some(terrain) = self.terrain_at(target) else {
            return;
        };
        let Some(def) = reg.def_by_id(Kind::Terrain, terrain) else {
            return;
        };
        let sid = match action {
            PendingAction::Open => transform(def, |d| &d.open_result),
            PendingAction::Close => transform(def, |d| &d.close_result),
            // Bash / Examine / DropAdjacent never reach here
            // (apply_key routes them elsewhere); no transform.
            PendingAction::Bash
            | PendingAction::Examine
            | PendingAction::DropAdjacent
            | PendingAction::TransferAdjacent => None,
        };
        let Some(sid) = sid else {
            return; // no such transform: no-op
        };
        let sid = sid.to_string();
        let new_id = reg.id_of(Kind::Terrain, &sid);
        if new_id == 0 {
            eprintln!("sim: {action:?} transform target '{sid}' is not in the registry; no-op");
            return;
        }
        self.set_terrain(target, new_id);
        // The message log (gameplay sidebar) records the action.
        self.log(match action {
            PendingAction::Open => "You open the door.".to_string(),
            PendingAction::Close => "You close the door.".to_string(),
            PendingAction::Bash => "You smash it.".to_string(),
            // Unreachable: Examine / DropAdjacent have no
            // terrain transform (their sid is None above, so
            // this function already returned).
            PendingAction::Examine
            | PendingAction::DropAdjacent
            | PendingAction::TransferAdjacent => {
                "You look closely.".to_string()
            }
        });
    }

    /// The valid examine target set (Lane P5, decision
    /// D3=A): CDDA's game::examine candidate set —
    /// `points_in_radius(player, 1)` (the 3×3 around the
    /// player, the player's own tile included) filtered by
    /// `can_examine_at`, PLUS vehicle tiles (vehicle
    /// editing slice 1: upstream `game::exam_vehicle`
    /// opens VEH_INTERACT there; the pre-slice-1 exclusion
    /// is removed). `can_examine_at` itself is unchanged;
    /// slice 6 opened the dropdown seam separately
    /// (`tile_actions` Edit vehicle entry, same
    /// `apply_examine` path).
    pub fn examine_targets(&self, reg: &DefRegistry) -> Vec<[i32; 3]> {
        let Some(pos) = self.player_pos() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = [pos[0] + dx, pos[1] + dy, pos[2]];
                if self.can_examine_at(reg, p) || self.vehicle_part_at(p).is_some() {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Whether a tile can be examined (0.I-1 action.cpp's
    /// `can_examine_at`, as far as the sim models it): a
    /// creature stands there (not the player), the terrain
    /// or furniture carries the CONSOLE flag, a trap def is
    /// present, or the terrain/furniture def's
    /// `examine_action` resolves to a real actor
    /// (mapdata.cpp's can_examine: "none" and "invalid" do
    /// not count; the harvest actors count — whether the
    /// plant is currently harvestable is state the sim does
    /// not carry, declared).
    pub(crate) fn can_examine_at(&self, reg: &DefRegistry, pos: [i32; 3]) -> bool {
        if self.creature_id_at(pos).is_some() {
            return true;
        }
        let Some(t) = self.tile_at(pos).map(|(b, i)| &self.blocks[b].tiles[i]) else {
            return false;
        };
        if t.trap != 0 {
            return true;
        }
        let ter = reg.def_by_id(Kind::Terrain, t.terrain);
        let furn = if t.furniture != 0 {
            reg.def_by_id(Kind::Furniture, t.furniture)
        } else {
            None
        };
        has_flag(ter, "CONSOLE")
            || has_flag(furn, "CONSOLE")
            || examine_action_resolves(ter)
            || examine_action_resolves(furn)
    }

    /// Examine one valid target (Lane P5): CDDA's
    /// game::examine outcome order, at the level the sim
    /// honestly supports — message-log lines only (the
    /// actor UIs/menus are other lanes' work, declared per
    /// action type in the docs):
    /// 1. a creature: "There is a %s." (upstream's monster
    ///    branch; pet/mech menus not modelled);
    /// 2. the furniture's examine outcome, else the
    ///    terrain's — the generic actor result is
    ///    iexamine::none's line naming the tile
    ///    (map::name: furniture name if furniture stands
    ///    here, else terrain name);
    /// 3. the epilogue lines: a SEALED tile whose defs
    ///    carry no examine action reads as sealed, and an
    ///    empty CONTAINER likewise ("It is empty.").
    /// A console tile's outcome is the generic line (the
    /// computer UI is not modelled, declared); a trap
    /// tile's likewise names the trap. Never a turn.
    ///
    /// Vehicle editing slice 1: a vehicle tile opens
    /// VEH_INTERACT (upstream `game::exam_vehicle`) with
    /// the cursor on that tile's mount — checked after
    /// the creature branch, before terrain/furniture.
    pub(crate) fn apply_examine(&mut self, reg: &DefRegistry, pos: [i32; 3]) {
        // Slice 11: examining an NPC opens npc_menu
        // (game::examine's NPC branch), not the monster
        // "There is a %s." line.
        if let Some(npc_id) = self.npc_at(pos) {
            self.npc_menu_target = Some(npc_id);
            self.ui.open(UiState::NpcMenu, self.player_pos());
            return;
        }
        if let Some(cid) = self.creature_id_at(pos) {
            if let Some(e) = self.entities.iter().find(|e| e.id == cid) {
                let name = reg
                    .def_by_id(Kind::Monster, e.type_def)
                    .map(|d| {
                        if d.name.is_empty() {
                            d.string_id.clone()
                        } else {
                            d.name.clone()
                        }
                    })
                    .unwrap_or_else(|| e.sprite_id.clone().unwrap_or_default());
                self.log(&format!("There is a {name}."));
            }
            return;
        }
        if let Some((vehicle_id, part_index)) = self.vehicle_part_at(pos) {
            if let Some(vehicle) = self.vehicles.iter().find(|v| v.id == vehicle_id) {
                let mount = vehicle.parts[part_index].mount;
                let selected = crate::veh_edit::parts_at_mount(vehicle, mount)
                    .iter()
                    .position(|&i| i == part_index)
                    .unwrap_or(0);
                self.ui.open_vehicle_interact(crate::veh_edit::VehEditSession::new(
                    vehicle_id, mount, selected,
                ));
            }
            return;
        }
        let Some(t) = self
            .tile_at(pos)
            .map(|(b, i)| self.blocks[b].tiles[i].clone())
        else {
            return;
        };
        let ter = reg.def_by_id(Kind::Terrain, t.terrain);
        let furn = if t.furniture != 0 {
            reg.def_by_id(Kind::Furniture, t.furniture)
        } else {
            None
        };
        // map::name: the furniture's name when furniture
        // stands here, else the terrain's.
        let tile_name = match furn {
            Some(d) if !d.name.is_empty() => d.name.clone(),
            Some(d) => d.string_id.clone(),
            None => match ter {
                Some(d) if !d.name.is_empty() => d.name.clone(),
                Some(d) => d.string_id.clone(),
                None => String::new(),
            },
        };
        if t.trap != 0 {
            let trap_name = reg
                .def_by_id(Kind::Trap, t.trap)
                .map(|d| {
                    if d.name.is_empty() {
                        d.string_id.clone()
                    } else {
                        d.name.clone()
                    }
                })
                .unwrap_or_default();
            self.log(&format!("That is a {trap_name}."));
            return;
        }
        self.log(&format!("That is a {tile_name}."));
        // Epilogue (game::examine): only when neither def
        // carries an examine action of its own.
        let none = !examine_action_resolves(ter) && !examine_action_resolves(furn);
        if none && (has_flag(ter, "SEALED") || has_flag(furn, "SEALED")) {
            if has_flag(ter, "UNSTABLE") || has_flag(furn, "UNSTABLE") {
                self.log(&format!(
                    "The {tile_name} is too unstable to remove anything."
                ));
            } else {
                self.log(&format!("The {tile_name} is firmly sealed."));
            }
        } else if none
            && t.items.is_empty()
            && (has_flag(ter, "CONTAINER") || has_flag(furn, "CONTAINER"))
        {
            self.log("It is empty.");
        }
    }

    /// Apply an armed Bash to the tile adjacent to the player
    /// in `dir` (S6; the rule set and its upstream grounding
    /// are in the module docs). One chain step on success,
    /// exactly one HitFlash + Sound; every failure mode is a
    /// silent no-op (the caller still flushes the turn).
    fn apply_bash(&mut self, reg: &DefRegistry, dir: (i32, i32)) {
        let Some(pos) = self.player_pos() else {
            return;
        };
        let target = [pos[0] + dir.0, pos[1] + dir.1, pos[2]];
        self.bash_tile(reg, target);
    }

    /// Smash the tile at `target`: one step along its bash
    /// chain (furniture first, then terrain — `apply_bash`'s
    /// resolution, shared verbatim). Returns true when a smash
    /// landed (chain step or furniture removal; the HitFlash +
    /// Sound effects are queued for the caller's flush).
    ///
    /// This is the position-based entry point the S7 scenario
    /// DSL's `bash` / `damage_tile` steps wrap: tiles have no
    /// HP in the sim, so "damage a tile" IS one bash-chain
    /// step, with no player involved. The scoping is the
    /// player's own: creature tiles belong to the bump attack
    /// and vehicle-part tiles to the vehicle damage API, so
    /// both are no-ops here too.
    pub fn bash_tile(&mut self, reg: &DefRegistry, target: [i32; 3]) -> bool {
        // Scope: creature tiles belong to the bump attack, and
        // vehicle-part tiles to the vehicle damage API.
        if self.creature_id_at(target).is_some() {
            return false;
        }
        if self.vehicle_part_at(target).is_some() {
            return false;
        }
        // Furniture first (upstream's priority in
        // bash_ter_furn): any furniture on the tile is the
        // bash target.
        let furniture = self.furniture_at(target).unwrap_or(0);
        if furniture != 0 {
            let result = reg
                .def_by_id(Kind::Furniture, furniture)
                .and_then(|d| transform(d, |d| &d.bash_result).map(str::to_string));
            match result {
                // A furn_set chain step; "f_null" is the
                // removal sentinel (id 0).
                Some(sid) => {
                    let new_id = reg.id_of(Kind::Furniture, &sid);
                    if new_id == 0 && sid != "f_null" {
                        eprintln!(
                            "sim: bash result '{sid}' is not in the registry; no-op"
                        );
                        return false;
                    }
                    self.set_furniture(target, new_id);
                }
                // No bash_result: the furniture is destroyed
                // outright (plan §3.2's rule — see module
                // docs for the upstream divergence).
                None => {
                    self.set_furniture(target, 0);
                }
            }
            self.push_effect(hit_flash(target, 0));
            self.push_effect(bash_sound(target));
            self.log_entry(
                MsgClass::Neutral,
                MsgCategory::PlayerAction,
                false,
                vec![
                    LogSegment::new("You", MsgSegKind::Player),
                    LogSegment::plain(" smash it."),
                ],
            );
            return true;
        }
        // Terrain: no bash_result = unbashable.
        let Some(terrain) = self.terrain_at(target) else {
            return false;
        };
        let Some(def) = reg.def_by_id(Kind::Terrain, terrain) else {
            return false;
        };
        let Some(sid) = transform(def, |d| &d.bash_result).map(str::to_string) else {
            return false;
        };
        // "t_null" destroys the tile: upstream's ter_set with
        // a null result id lands on t_open_air (map.cpp:4203).
        let new_id = if sid == "t_null" {
            reg.id_of(Kind::Terrain, "t_open_air")
        } else {
            reg.id_of(Kind::Terrain, &sid)
        };
        if new_id == 0 {
            eprintln!("sim: bash result '{sid}' is not in the registry; no-op");
            return false;
        }
        self.set_terrain(target, new_id);
        self.push_effect(hit_flash(target, 0));
        self.push_effect(bash_sound(target));
        self.log_entry(
                MsgClass::Neutral,
                MsgCategory::PlayerAction,
                false,
                vec![
                    LogSegment::new("You", MsgSegKind::Player),
                    LogSegment::plain(" smash it."),
                ],
            );
        true
    }

    /// Pickup (S6 rule, Lane M1 execution, Parity P3
    /// per-stack): take one unit of the item kind `id` from
    /// the pile on the player's own tile into the carried
    /// list. Returns true when a unit moved. An absent kind
    /// is a no-op (the caller still flushes the turn when a
    /// selection was confirmed).
    fn pickup_from_stack(&mut self, reg: &DefRegistry, id: u32) -> bool {
        let Some(pos) = self.player_pos() else {
            return false;
        };
        self.pickup_from_stack_at(reg, id, pos)
    }

    /// Pickup one unit from the pile on tile `pos` (the
    /// transfer screen's ground side may be an adjacent
    /// tile, DropAdjacent).
    fn pickup_from_stack_at(&mut self, reg: &DefRegistry, id: u32, pos: [i32; 3]) -> bool {
        if self.remove_tile_item(pos, id, 1) == 0 {
            return false;
        }
        self.carried_add(id);
        let name = Self::item_display_name(reg, id);
        self.log_you_item("pick up", &name, MsgCategory::Item, false);
        true
    }

    /// Drop (S6 rule, Lane M1 execution): place one unit of
    /// the carried stack `id` onto the tile `target` — it
    /// merges into the pile's stack of that kind when one
    /// exists, else starts a new stack on top (Parity P3:
    /// the pre-P3 mixed-pile refusal is retired with the
    /// one-kind-per-tile model that forced it). Returns
    /// true when a unit moved.
    fn drop_stack_at(&mut self, reg: &DefRegistry, id: u32, target: [i32; 3]) -> bool {
        if !self.carried_remove_one(id) {
            return false;
        }
        if !self.add_tile_item(target, id, 1) {
            // Target outside the scene: put the unit back
            // rather than deleting it.
            self.carried_add(id);
            return false;
        }
        // DRO-06 (slice 2): dropping a worn item unwears
        // it. The worn designation is stack-level in the
        // sim model, so dropping one unit of a worn stack
        // unwears the stack (declared bounded model).
        if self.is_worn(id) {
            self.set_worn(id, false);
        }
        // Lane M2: dropping the last unit of a designated
        // stack clears the designation (dropping the wielded
        // item unwields it — the M2a carried-model rule).
        self.prune_designations();
        let name = Self::item_display_name(reg, id);
        self.log_you_item("drop", &name, MsgCategory::Item, false);
        true
    }

    /// Execute the palette's selected entry (slice 5):
    /// a Key entry replays exactly that gameplay key from
    /// Gameplay (same dispatch, same turn cost, same
    /// refusal); a recipe entry opens Crafting on it.
    /// No entry (empty filter): nothing, palette stays.
    fn confirm_palette(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(entry) = self.ui.palette_selected() else {
            return Vec::new();
        };
        self.execute_menu_action(reg, entry.action)
    }

    /// The centralized menu-action dispatcher (slice 1):
    /// palette and action-menu entries execute here and
    /// nowhere else — a Key entry replays exactly that
    /// gameplay key from Gameplay (same dispatch, turn
    /// cost, refusal), a recipe opens Crafting on it,
    /// Options opens with a Gameplay return origin.
    fn execute_menu_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::PaletteAction,
    ) -> Vec<MessageT> {
        match action {
            crate::ui::PaletteAction::Key(key) => {
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.apply_key(reg, key as i32, 0)
            }
            crate::ui::PaletteAction::CraftRecipe(idx) => {
                let Some(name) = self.ui.craft_recipe_result_name(idx) else {
                    return Vec::new();
                };
                self.ui.open_crafting_recipe(&name, self.player_pos());
                self.ui_flush(reg)
            }
            crate::ui::PaletteAction::Options => {
                self.ui
                    .open_options(crate::ui::OptionsOrigin::Gameplay);
                self.ui_flush(reg)
            }
            crate::ui::PaletteAction::Manager(kind) => {
                self.open_manager(reg, kind)
            }
            crate::ui::PaletteAction::DebugMenu => {
                self.ui.open_debug_menu(self.player_pos());
                self.ui_flush(reg)
            }
            crate::ui::PaletteAction::DebugMode => {
                self.ui.open_debug_mode(self.player_pos());
                self.ui_flush(reg)
            }
            crate::ui::PaletteAction::PlayGame => self.open_play_game(reg),
            crate::ui::PaletteAction::Equipment => {
                self.ui.open_equipment(UiState::Gameplay);
                self.ui_flush(reg)
            }
            crate::ui::PaletteAction::EditVehicle => {
                self.open_edit_vehicle(reg)
            }
        }
    }

    /// Vehicle-editing slice 6 palette entry: open
    /// VEH_INTERACT on a vehicle in reach through examine
    /// `e`'s exact path (`apply_examine` vehicle branch).
    /// Assistant default target choice: the player's own
    /// tile first (sitting in/on the vehicle), then the
    /// adjacent ring in examine_targets order. No vehicle
    /// in reach refuses by name, no turn (PlayGame shape).
    fn open_edit_vehicle(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(pos) = self.player_pos() else {
            return Vec::new();
        };
        let mut ring = vec![pos];
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx != 0 || dy != 0 {
                    ring.push([pos[0] + dx, pos[1] + dy, pos[2]]);
                }
            }
        }
        match ring.into_iter().find(|&p| self.vehicle_part_at(p).is_some()) {
            Some(tile) => {
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.apply_examine(reg, tile);
            }
            None => {
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.log("No vehicle within reach to edit.");
            }
        }
        self.ui_flush(reg)
    }

    /// Slice 13 declared entry: "Play a game" opens the
    /// CDDA choice only with a carried PORTABLE_GAME
    /// device; otherwise refuses by name (minigames.rs).
    fn open_play_game(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let device = self.carried_items().iter().find_map(|&(id, _)| {
            let is_device = reg
                .def_by_id(Kind::Item, id)
                .and_then(|d| d.item.as_ref())
                .is_some_and(|it| {
                    it.use_actions.iter().any(|a| a == "PORTABLE_GAME")
                });
            is_device.then(|| Self::item_display_name(reg, id))
        });
        match device {
            Some(name) => {
                let seed = self.rng.next_u64() as i64;
                self.ui.open_game_choice(name, seed);
            }
            None => {
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.log(
                    "You need a handheld game system or similar device to play a game.",
                );
            }
        }
        self.ui_flush(reg)
    }

    /// The centralized minigame-exit dispatcher (slice
    /// 13): CDDA's 15-minute ACT_GAME chunk as one turn,
    /// the play line, and the score (morale unmodelled,
    /// declared in minigames.rs).
    fn execute_minigame_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::MinigameAction,
    ) -> Vec<MessageT> {
        let crate::ui::MinigameAction::Exit {
            kind,
            raw_score,
            device,
            message,
        } = action;
        if let Some(message) = message {
            self.log(message);
        }
        self.log(format!("You play on your {device} for a while."));
        self.log(format!(
            "{} score: {} (morale bonus {} in CDDA; morale not modelled).",
            kind.label(),
            raw_score,
            kind.morale_score(raw_score)
        ));
        self.set_turn_seconds(crate::minigames::GAME_SECONDS);
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Execute action-menu row `idx` (Enter or click):
    /// category/back navigation is Ui-side; an action
    /// row goes through `execute_menu_action`.
    fn execute_action_menu_entry(
        &mut self,
        reg: &DefRegistry,
        idx: usize,
    ) -> Vec<MessageT> {
        match self.ui.action_menu_activate(idx) {
            Some(action) => self.execute_menu_action(reg, action),
            None => self.ui_flush(reg),
        }
    }

    /// Open ListItems (slice 1) over `prev`: CDDA logs
    /// "You don't see any items or monsters around you!"
    /// and opens nothing when both lists are empty;
    /// otherwise the non-empty list is the initial tab.
    fn open_list_items(
        &mut self,
        reg: &DefRegistry,
        prev: UiState,
    ) -> Vec<MessageT> {
        let (items, monsters) = self.nearby_list_entries(reg);
        if items.is_empty() && monsters.is_empty() {
            self.log("You don't see any items or monsters around you!");
            return self.ui_flush(reg);
        }
        self.ui.open_list_items(prev, items.is_empty());
        self.ui_flush(reg)
    }

    /// Open compare (slice 2) from Gameplay / Inventory /
    /// Crafting — one opener, origin by current state.
    /// Empty carried set logs CDDA's refusal
    /// (compare_recipe_with_item / inv::compare popup:
    /// "There are no items to compare.") and opens
    /// nothing. Never a turn.
    fn open_compare(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let view = self.ui_view(reg);
        let opened = match self.ui.state() {
            UiState::Inventory => self.ui.open_compare_from_inventory(&view),
            UiState::Crafting => self.ui.open_compare_from_crafting(&view),
            _ => {
                if view.carried_rows.is_empty() {
                    false
                } else {
                    self.ui.open_compare_select(
                        crate::ui::CompareOrigin::Gameplay,
                        None,
                    );
                    true
                }
            }
        };
        if !opened {
            self.log("There are no items to compare.");
        }
        self.ui_flush(reg)
    }

    /// The tile the transfer screen's ground side reads:
    /// the DropAdjacent destination, else the player's tile.
    fn transfer_ground_tile(&self) -> Option<[i32; 3]> {
        self.ui.transfer_target().or_else(|| self.player_pos())
    }

    /// Enter on the Modern transfer screen (FO4): with the
    /// amount popup open, confirm the chosen amount; else
    /// transfer the highlighted stack WHOLE at once — the
    /// fast path. Choosing a specific amount is its own
    /// explicit option ("Take amount…" mouse button, Joey
    /// 2026-12-09) opening the popup; plain transfer never
    /// prompts. The screen stays open after a transfer —
    /// Esc exits.
    fn transfer_enter(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let view = self.ui_view(reg);
        if let Some(prompt) = self.ui.transfer_prompt().cloned() {
            return self.execute_transfer(reg, prompt.side, prompt.source, prompt.qty);
        }
        let Some((side, src, row)) = self.ui.transfer_selected(&view) else {
            return Vec::new();
        };
        self.execute_transfer(reg, side, src, row.count.max(1) as usize)
    }

    /// Move `qty` units of one stack across the transfer
    /// screen. One rules path with Classic: the same
    /// pickup/drop unit rules, the same capacity refusal
    /// (PIC-07: nothing moves, no turn, screen stays open,
    /// prompt stays up so the quantity can come down), and
    /// the slice-5 turn model — a turn per unit, the cost
    /// of that many Classic one-unit confirms.
    fn execute_transfer(
        &mut self,
        reg: &DefRegistry,
        side: crate::ui::TransferSide,
        source: usize,
        qty: usize,
    ) -> Vec<MessageT> {
        use crate::ui::TransferSide;
        let Some(tile) = self.transfer_ground_tile() else {
            return Vec::new();
        };
        let (id, count) = match side {
            TransferSide::Ground => match self.tile_stacks(tile).get(source) {
                Some(&(id, n)) => (id, n),
                None => return Vec::new(),
            },
            TransferSide::Inventory => match self.carried_items().get(source) {
                Some(&(id, n)) => (id, n),
                None => return Vec::new(),
            },
        };
        let qty = qty.min(count as usize).max(1);
        if side == TransferSide::Ground {
            let row = Self::item_row(reg, id, count);
            let add_g = row.weight_g * qty as u64
                + self.container_contents_weight_g(reg, id);
            if self.carried_weight_g(reg) + add_g > self.weight_capacity_g() {
                self.log("That is too big to carry.".to_string());
                return self.ui_flush(reg);
            }
            // Slice 3 volume refusal, same shape as weight.
            let (add_ml, add_cap) = if self.is_container(reg, id) {
                (
                    self.container_contents_volume_ml(reg, id),
                    self.container_capacity_ml(reg, id) * qty as u64,
                )
            } else {
                (row.volume_ml * qty as u64, 0)
            };
            if !self.volume_fits(reg, add_ml, add_cap) {
                self.log("That is too big to carry.".to_string());
                return self.ui_flush(reg);
            }
        }
        self.ui.close_transfer_prompt();
        for _ in 0..qty {
            match side {
                TransferSide::Ground => {
                    self.pickup_from_stack_at(reg, id, tile);
                }
                TransferSide::Inventory => {
                    self.drop_stack_at(reg, id, tile);
                }
            }
        }
        let mut msgs = Vec::new();
        for _ in 0..qty {
            msgs.extend(self.flush_turn(reg));
        }
        let view = self.ui_view(reg);
        self.ui.clamp_transfer_cursors(&view);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    // -------------------------------------------------------------
    // Classic-menus slice 4: overmap execution.
    //
    // One centralized dispatcher for every overmap key
    // that mutates world state or needs a world refusal.
    // Notes/danger/destination/explored are real bounded
    // sim state (overmap.rs); travel execution is a
    // declared refusal (no worldgen travel) — never
    // faked. MISSIONS opens the slice-5 missions screen.
    // Nothing here is a turn.
    // -------------------------------------------------------------

    /// Execute one missions action (slice 5): CONFIRM /
    /// click-selected sets the current objective. Not a
    /// turn. No abandon/complete verb exists in CDDA's
    /// mission UI, so none is dispatched here —
    /// transitions arrive via `complete_mission` /
    /// `fail_mission`.
    // -------------------------------------------------
    // Classic-menus slice 6 dispatchers: bionics /
    // mutations / sort armor / heal. Centralized
    // execute_* paths (Joey's rule): keys, invlets and
    // clicks all land here; no handler duplicates logic.
    // -------------------------------------------------

    /// Execute one bionic action. Activation model
    /// (CDDA Character::activate_bionic /
    /// deactivate_bionic, bionics.cpp), bounded:
    /// - passive (def not activatable): CDDA popup text,
    ///   no turn, screen stays.
    /// - powered toggled bionic: deactivate, pays
    ///   deact_cost (refusal named when short).
    /// - unpowered: pays act_cost (refusal named when
    ///   short); powered afterwards iff BIONIC_TOGGLED
    ///   or charge_time > 0 (fire-and-forget otherwise).
    /// - fueled bionics with no fuel carried and no
    ///   power: CDDA fuel refusal.
    /// Power pool is joules (declared). Activation/
    /// deactivation/refuel cost one turn (CDDA charges
    /// moves inside the menu; bounded to the sim turn);
    /// refusals and toggles are not turns. The screen
    /// stays open (CDDA bionics_ui loop). React/trigger
    /// drain over time is not ticked (no power ticking
    /// in the sim — declared gap).
    fn execute_bionic_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::BionicAction,
    ) -> Vec<MessageT> {
        use crate::ui::BionicAction;
        match action {
            BionicAction::Toggle { index } => {
                let Some(entry) = self.player_bionics.get(index).cloned() else {
                    return self.ui_flush(reg);
                };
                let def = reg.bionic(&entry.id).cloned();
                let name = def
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| entry.name.clone());
                let Some(def) = def else {
                    let msg = format!(
                        "You can not activate {name} (no bionic def in defs)."
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                };
                if !def.activatable() {
                    let invlet = if entry.invlet == '\0' {
                        '?'
                    } else {
                        entry.invlet
                    };
                    let msg = format!(
                        "You can not activate {name}! To read a description of {name}, press '!', then '{invlet}'."
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                if entry.activated {
                    // Deactivate (toggled/charge bionics).
                    if !def.toggled() && def.charge_time_s.unwrap_or(0) == 0 {
                        let msg = format!("You can't deactivate your {name} manually!");
                        self.ui.set_slice6_notice(msg.clone());
                        self.log(msg);
                        return self.ui_flush(reg);
                    }
                    let cost = def.deact_cost_j.unwrap_or(0);
                    if self.player_power.0 < cost {
                        let msg = format!(
                            "You don't have the power to deactivate your {name}."
                        );
                        self.ui.set_slice6_notice(msg.clone());
                        self.log(msg);
                        return self.ui_flush(reg);
                    }
                    self.player_power.0 -= cost;
                    self.player_bionics[index].activated = false;
                    self.log(format!("You deactivate your {name}."));
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    return msgs;
                }
                // Activate.
                if def.fueled()
                    && def.fuel_options.iter().any(|f| f != "metabolism" && f != "muscle")
                    && self.player_power.0 <= 0
                    && self.bionic_fuel(reg).is_empty()
                {
                    let msg = format!("Your {name} does not have enough fuel to start.");
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                let cost = def.act_cost_j.unwrap_or(0);
                if self.player_power.0 < cost {
                    let msg = format!(
                        "You don't have the power to activate your {name}."
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                self.player_power.0 -= cost;
                self.player_bionics[index].activated =
                    def.toggled() || def.charge_time_s.unwrap_or(0) > 0;
                self.log(format!("You activate your {name}."));
                let mut msgs = self.flush_turn(reg);
                msgs.extend(self.ui_flush(reg));
                msgs
            }
            BionicAction::Refuel { index } => {
                let Some(entry) = self.player_bionics.get(index).cloned() else {
                    return self.ui_flush(reg);
                };
                let def = reg.bionic(&entry.id).cloned();
                let name = def
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| entry.name.clone());
                let Some(def) = def.filter(|d| !d.fuel_options.is_empty()) else {
                    let msg = format!("Your {name} cannot be refueled.");
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                };
                if def
                    .fuel_options
                    .iter()
                    .all(|f| f == "metabolism" || f == "muscle")
                {
                    let msg = format!(
                        "Your {name} refuels itself; there is nothing to add."
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                if self.player_power.0 >= self.player_power.1 {
                    let msg = "Your bionic power is already full.".to_string();
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                // Consume carried fuel units (material
                // match) until the pool fills. Bounded
                // energy model, declared: one unit = 1 kJ
                // x fuel_efficiency (CDDA: 1 battery =
                // 1 kJ; other fuels' fuel_energy is not in
                // the def import, so the same nominal unit
                // is declared rather than invented per
                // item).
                let eff = def.fuel_efficiency.unwrap_or(1.0) as f64;
                let per_unit = (1000.0 * eff).round() as i64;
                let mut gained = 0i64;
                let mut consumed = 0u32;
                'outer: for &(id, n) in &self.carried_items().to_vec() {
                    let is_fuel = reg
                        .def_by_id(Kind::Item, id)
                        .and_then(|d| d.item.as_ref())
                        .is_some_and(|info| {
                            info.materials
                                .iter()
                                .any(|m| def.fuel_options.contains(m))
                        });
                    if !is_fuel {
                        continue;
                    }
                    for _ in 0..n {
                        if self.player_power.0 + gained >= self.player_power.1 {
                            break 'outer;
                        }
                        if self.carried_remove_one(id) {
                            consumed += 1;
                            gained += per_unit.max(1);
                        }
                    }
                }
                if consumed == 0 {
                    let msg = format!(
                        "You have no fuel for your {name} (needs {}).",
                        def.fuel_options.join(" / ")
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                self.prune_designations();
                self.player_power.0 =
                    (self.player_power.0 + gained).min(self.player_power.1);
                self.log(format!(
                    "You refuel your {name} with {consumed} unit(s) of fuel."
                ));
                let mut msgs = self.flush_turn(reg);
                msgs.extend(self.ui_flush(reg));
                msgs
            }
            BionicAction::ToggleSafeFuel { index } => {
                let Some(entry) = self.player_bionics.get(index).cloned() else {
                    return self.ui_flush(reg);
                };
                let fueled = reg
                    .bionic(&entry.id)
                    .map(|d| d.fueled())
                    .unwrap_or(false);
                if !fueled {
                    let msg =
                        "You can't toggle fuel saving mode on a non-fueled CBM."
                            .to_string();
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                self.player_bionics[index].safe_fuel =
                    !self.player_bionics[index].safe_fuel;
                let on = self.player_bionics[index].safe_fuel;
                self.log(format!(
                    "Fuel saving mode {}.",
                    if on { "ON" } else { "OFF" }
                ));
                self.ui_flush(reg)
            }
            BionicAction::ToggleAutoStart { index } => {
                if let Some(entry) = self.player_bionics.get_mut(index) {
                    entry.auto_start = !entry.auto_start;
                    let on = entry.auto_start;
                    let name = reg
                        .bionic(&entry.id)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| entry.name.clone());
                    self.log(format!(
                        "Auto-start {} for your {name}.",
                        if on { "enabled" } else { "disabled" }
                    ));
                }
                self.ui_flush(reg)
            }
            BionicAction::ToggleSprite { index } => {
                if let Some(entry) = self.player_bionics.get_mut(index) {
                    entry.show_sprite = !entry.show_sprite;
                }
                self.ui_flush(reg)
            }
            BionicAction::Reassign { index, invlet } => {
                // Swap with whoever holds the letter
                // (CDDA reassign swaps).
                if invlet != '\0' {
                    if let Some(other) = self
                        .player_bionics
                        .iter()
                        .position(|b| b.invlet == invlet)
                    {
                        if other != index {
                            let mine = self.player_bionics[index].invlet;
                            self.player_bionics[other].invlet = mine;
                        }
                    }
                }
                if let Some(entry) = self.player_bionics.get_mut(index) {
                    entry.invlet = invlet;
                }
                self.ui_flush(reg)
            }
        }
    }

    /// Execute one mutation action. Bounded activation
    /// (CDDA mutation_ui.cpp + activate_cached_mutation):
    /// - passive: CDDA popup, no turn, screen stays.
    /// - powered: deactivate, "You stop using your %s.",
    ///   screen closes, one turn.
    /// - unpowered activatable: refusal when a flagged
    ///   vital is past CDDA's threshold (thirst > 400,
    ///   sleepiness/weariness > 400; hunger bounded
    ///   mapping: hunger vital > 400 — CDDA's kcal
    ///   percent has no sim counterpart, declared);
    ///   cost drains into flagged vitals (kcal ->
    ///   hunger, thirst -> thirst, sleepiness ->
    ///   weariness; mana is not modelled — mana-flagged
    ///   mutations activate without a mana drain,
    ///   declared gap); activation_msg logged; screen
    ///   closes; one turn. Cooldowns are displayed, not
    ///   enforced (no mutation ticking — declared).
    fn execute_mutation_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::MutationAction,
    ) -> Vec<MessageT> {
        use crate::ui::MutationAction;
        match action {
            MutationAction::Toggle { index } => {
                let Some(entry) = self.player_traits.get(index).cloned() else {
                    return self.ui_flush(reg);
                };
                let def = reg.mutation(&entry.id).cloned();
                let name = def
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| entry.name.clone());
                let Some(def) = def.filter(|d| d.active) else {
                    let msg = format!(
                        "You cannot activate {name}! To read a description of {name}, press '!'."
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                };
                if entry.powered {
                    self.player_traits[index].powered = false;
                    self.log(format!("You stop using your {name}."));
                    self.ui.open(UiState::Gameplay, self.player_pos());
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    return msgs;
                }
                let v = self.player_vitals;
                let blocked = (def.kcal && v.hunger > 400)
                    || (def.thirst && v.thirst > 400)
                    || (def.sleepiness && v.weariness > 400);
                if blocked {
                    let msg = format!(
                        "You don't have enough in you to activate your {name}!"
                    );
                    self.ui.set_slice6_notice(msg.clone());
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                let cost = def.cost.unwrap_or(0) as i64;
                if def.kcal {
                    self.player_vitals.hunger += cost;
                }
                if def.thirst {
                    self.player_vitals.thirst += cost;
                }
                if def.sleepiness {
                    self.player_vitals.weariness += cost;
                }
                self.player_traits[index].powered = true;
                let msg = def
                    .activation_msg
                    .clone()
                    .map(|m| m.replace("%s", &name))
                    .unwrap_or_else(|| format!("You activate your {name}."));
                self.log(msg);
                self.ui.open(UiState::Gameplay, self.player_pos());
                let mut msgs = self.flush_turn(reg);
                msgs.extend(self.ui_flush(reg));
                msgs
            }
            MutationAction::ToggleSprite { index } => {
                if let Some(entry) = self.player_traits.get_mut(index) {
                    entry.show_sprite = !entry.show_sprite;
                }
                self.ui_flush(reg)
            }
            MutationAction::Reassign { index, invlet } => {
                if invlet != '\0' {
                    if let Some(other) = self
                        .player_traits
                        .iter()
                        .position(|t| t.invlet == invlet)
                    {
                        if other != index {
                            let mine = self.player_traits[index].invlet;
                            self.player_traits[other].invlet = mine;
                        }
                    }
                }
                if let Some(entry) = self.player_traits.get_mut(index) {
                    entry.invlet = invlet;
                }
                self.ui_flush(reg)
            }
        }
    }

    /// Execute one sort-armor action. Move/sort/hide/
    /// side/assign edit real worn state, no turn (CDDA
    /// menu edits); remove shares the TakeOff verb
    /// (one turn, screen stays — CDDA's takeoff activity
    /// returns to the sort screen). Equip shares the
    /// Wear verb selector (see the `e`/`E` intercept).

    /// M2b Equipment execution (centralized): every verb
    /// runs the shared dispatcher Classic uses — swap is
    /// TakeOff then Wear through `exec_verb` (two turns,
    /// T+W), equip is Wear (one), wield switch/unwield is
    /// the Wield verb / `exec_unwield` (one), layer move /
    /// auto-sort are Sort armor's actions (no turn),
    /// repair is `execute_repair`, drop is the shared
    /// one-unit drop rule. Refusals (stale candidate,
    /// integrated armor, nothing selected) log and spend
    /// no turn; the screen stays open throughout.
    fn execute_equipment_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::EquipmentAction,
    ) -> Vec<MessageT> {
        use crate::ui::{EquipmentAction, EQUIP_WIELDED};
        let slot = self.ui.equip_slot();
        let view = self.ui_view(reg);
        let eq = view.equipment.clone().unwrap_or_default();
        let selected = eq.selected.clone();
        // One verb + its turn, screen stays open.
        let verb_turn = |world: &mut Self, verb: ItemVerb, id: u32| -> Vec<MessageT> {
            if world.exec_verb(reg, verb, id) {
                let mut msgs = world.flush_turn(reg);
                msgs.extend(world.ui_flush(reg));
                msgs
            } else {
                world.ui_flush(reg)
            }
        };
        match action {
            EquipmentAction::Candidate { source } => {
                // Re-validate fit exactly as the candidate
                // list was built; a stale/non-fitting click
                // refuses with no effect and no turn.
                if !self.equip_fit_sources(reg, slot).contains(&source) {
                    let name = self
                        .carried_items()
                        .get(source)
                        .map(|&(id, _)| Self::item_display_name(reg, id))
                        .unwrap_or_else(|| "that".to_string());
                    self.log(format!("The {name} does not fit this slot."));
                    return self.ui_flush(reg);
                }
                let cand_id = self.carried_items()[source].0;
                if slot == EQUIP_WIELDED {
                    return verb_turn(self, ItemVerb::Wield, cand_id);
                }
                match selected {
                    Some(sel) => {
                        if sel.integrated {
                            self.log("You can't remove your integrated armor!");
                            return self.ui_flush(reg);
                        }
                        // Swap: take off old (T), wear new
                        // (W) — two turns, Classic costs.
                        // Wear eligibility was validated
                        // above, so no partial swap.
                        if !self.exec_verb(reg, ItemVerb::TakeOff, sel.id) {
                            return self.ui_flush(reg);
                        }
                        let mut msgs = self.flush_turn(reg);
                        if self.exec_verb(reg, ItemVerb::Wear, cand_id) {
                            msgs.extend(self.flush_turn(reg));
                        }
                        self.ui.equip_select_item(slot, cand_id);
                        msgs.extend(self.ui_flush(reg));
                        msgs
                    }
                    None => {
                        if !self.exec_verb(reg, ItemVerb::Wear, cand_id) {
                            return self.ui_flush(reg);
                        }
                        let mut msgs = self.flush_turn(reg);
                        self.ui.equip_select_item(slot, cand_id);
                        msgs.extend(self.ui_flush(reg));
                        msgs
                    }
                }
            }
            EquipmentAction::TakeOffOnly => match selected {
                Some(sel) if slot != EQUIP_WIELDED => {
                    if sel.integrated {
                        self.log("You can't remove your integrated armor!");
                        return self.ui_flush(reg);
                    }
                    self.ui.equip_select_slot(slot);
                    verb_turn(self, ItemVerb::TakeOff, sel.id)
                }
                _ => self.ui_flush(reg),
            },
            EquipmentAction::Unwield => {
                if self.exec_unwield(reg) {
                    self.ui.equip_select_slot(slot);
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    msgs
                } else {
                    self.ui_flush(reg)
                }
            }
            EquipmentAction::LayerUp | EquipmentAction::LayerDown => {
                // Move within the full worn order toward
                // outer (up, index+1) / inner (down,
                // index-1): Sort armor's Move action.
                let Some(sel) = selected else {
                    return self.ui_flush(reg);
                };
                if sel.integrated {
                    self.log("Can't move your integrated armor!");
                    return self.ui_flush(reg);
                }
                let worn: Vec<u32> = self.worn_items().to_vec();
                let Some(from) = worn.iter().position(|&id| id == sel.id) else {
                    return self.ui_flush(reg);
                };
                let to = if action == EquipmentAction::LayerUp {
                    (from + 1).min(worn.len().saturating_sub(1))
                } else {
                    from.saturating_sub(1)
                };
                if to == from {
                    return self.ui_flush(reg);
                }
                self.execute_sort_armor_action(
                    reg,
                    crate::ui::SortArmorAction::Move { from, to },
                )
            }
            EquipmentAction::AutoSort => self.execute_sort_armor_action(
                reg,
                crate::ui::SortArmorAction::SortLayers,
            ),
            EquipmentAction::Repair => {
                let Some(sel) = selected else {
                    return self.ui_flush(reg);
                };
                let Some(offer) = self.repair_offer_for(reg, sel.id) else {
                    return self.ui_flush(reg);
                };
                if offer.refusal.is_some() {
                    let _ = self.execute_repair(reg, offer.tool_id, sel.id);
                    return self.ui_flush(reg);
                }
                match self.execute_repair(reg, offer.tool_id, sel.id) {
                    Some(seconds) => {
                        self.set_turn_seconds(seconds.clamp(1, 86_400) as i32);
                        let mut msgs = self.flush_turn(reg);
                        msgs.extend(self.ui_flush(reg));
                        msgs
                    }
                    None => self.ui_flush(reg),
                }
            }
            EquipmentAction::DropSelected => {
                let Some(sel) = selected else {
                    return self.ui_flush(reg);
                };
                let Some(pos) = self.player_pos() else {
                    return self.ui_flush(reg);
                };
                self.ui.equip_select_slot(slot);
                if self.drop_stack_at(reg, sel.id, pos) {
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    msgs
                } else {
                    self.ui_flush(reg)
                }
            }
        }
    }

    fn execute_sort_armor_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::SortArmorAction,
    ) -> Vec<MessageT> {
        use crate::ui::SortArmorAction;
        match action {
            SortArmorAction::Move { from, to } => {
                self.move_worn(from, to);
                self.ui_flush(reg)
            }
            SortArmorAction::SortLayers => {
                let ranks: std::collections::HashMap<u32, i32> = self
                    .worn_rows(reg)
                    .iter()
                    .map(|r| (r.id, r.layer_rank))
                    .collect();
                self.sort_worn_by_rank(|id| ranks.get(&id).copied().unwrap_or(2));
                self.log("You sort your armor into its natural layer order.");
                self.ui_flush(reg)
            }
            SortArmorAction::Remove { id } => {
                if self.exec_verb(reg, ItemVerb::TakeOff, id) {
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    msgs
                } else {
                    self.ui_flush(reg)
                }
            }
            SortArmorAction::ToggleHidden { id } => {
                let hidden = !self.worn_hidden(id);
                self.set_worn_hidden(id, hidden);
                self.ui_flush(reg)
            }
            SortArmorAction::ChangeSide { id } => {
                let flipped = !self.worn_side_flipped(id);
                self.set_worn_side_flipped(id, flipped);
                let name = Self::item_display_name(reg, id);
                self.log(format!("You swap the {name} to the other side."));
                self.ui_flush(reg)
            }
            SortArmorAction::AssignInvlets => {
                // CDDA: trailing inv_chars assigned to worn
                // armor from outermost inward.
                let worn: Vec<u32> = self.worn_items().to_vec();
                let chars: Vec<char> =
                    crate::world::INVLET_CHARS.chars().collect();
                for (i, id) in worn.iter().rev().enumerate() {
                    if let Some(c) = chars.get(chars.len().saturating_sub(1 + i)) {
                        self.set_item_invlet(*id, Some(*c));
                    }
                }
                self.log("Inventory letters reassigned for armor.");
                self.ui_flush(reg)
            }
        }
    }

    /// Heal execution (slice 6): the `heal` use action
    /// through the centralized Apply dispatcher.
    /// Bounded model, declared (CDDA heal_actor):
    /// - target is the most-damaged part (CDDA prompts
    ///   for a bodypart; the sim has no bodypart picker
    ///   in the Apply flow).
    /// - instant power: limb/head/torso power by target
    ///   part, loader defaults head 0.8x limb / torso
    ///   1.5x limb, plus 0.25x power per firstaid level
    ///   (scaling default); HP capped at part max.
    /// - bandages_power -> `bandaged` effect intensity
    ///   (rounded), disinfectant_power -> `disinfected`;
    ///   bleed removes that many `bleed` intensity
    ///   levels; bite/infect chances are not rolled
    ///   (declared) but disinfectant clears `bite` /
    ///   `infected` when its chance is >= 0.5.
    /// - consumes one unit when SINGLE_USE or charged
    ///   (the generic Apply consumption rule, extended
    ///   to SINGLE_USE heal items).
    /// - turn seconds = move_cost / 100 (CDDA moves).
    /// Refusal (no turn, nothing consumed) when nothing
    /// is treatable.
    fn execute_heal_action(
        &mut self,
        reg: &DefRegistry,
        id: u32,
        heal: &crate::defs::HealInfo,
    ) -> Vec<MessageT> {
        let name = Self::item_display_name(reg, id);
        let info = reg.def_by_id(Kind::Item, id).and_then(|d| d.item.as_ref());
        let single_use = info
            .map(|i| i.flags.iter().any(|f| f == "SINGLE_USE"))
            .unwrap_or(false);
        let charged = info
            .map(|i| {
                i.tool.as_ref().is_some_and(|t| t.charges_per_use.is_some())
                    || i.charges.is_some()
            })
            .unwrap_or(false);
        let target = (0..6)
            .min_by_key(|&p| self.player_parts[p])
            .unwrap_or(crate::world::BP_TORSO);
        let limb = heal.limb_power.unwrap_or(0.0);
        let power = match target {
            crate::world::BP_HEAD => heal.head_power.unwrap_or(limb * 0.8),
            crate::world::BP_TORSO => heal.torso_power.unwrap_or(limb * 1.5),
            _ => limb,
        };
        let skill = self.player_skill("firstaid") as f32;
        let hp_gain = (power + power * 0.25 * skill).round() as i32;
        let bleed_levels = heal.bleed.unwrap_or(0);
        let has_bleed = self
            .player_effects
            .iter()
            .any(|e| e.id == "bleed" && e.intensity > 0);
        let treatable = (hp_gain > 0
            && self.player_parts[target] < crate::world::PLAYER_PART_MAX_HP)
            || heal.bandages_power.is_some()
            || heal.disinfectant_power.is_some()
            || (bleed_levels > 0 && has_bleed);
        let pos = self.player_pos();
        self.ui.open(UiState::Gameplay, pos);
        if !treatable {
            self.log("You have no injuries to treat.");
            return self.ui_flush(reg);
        }
        if single_use || charged {
            if !self.carried_remove_one(id) {
                return self.ui_flush(reg);
            }
            self.prune_designations();
        }
        if hp_gain > 0 {
            self.player_parts[target] = (self.player_parts[target] + hp_gain)
                .min(crate::world::PLAYER_PART_MAX_HP);
            self.refresh_player_aggregate(reg);
        }
        if let Some(bandages) = heal.bandages_power {
            let intensity = (bandages + bandages * 0.25 * skill).round() as i64;
            self.add_player_effect(crate::world::EffectEntry {
                id: "bandaged".to_string(),
                name: "bandaged".to_string(),
                intensity: intensity.max(1),
                duration_seconds: None,
            });
        }
        if let Some(disinfectant) = heal.disinfectant_power {
            let intensity =
                (disinfectant + disinfectant * 0.25 * skill).round() as i64;
            self.add_player_effect(crate::world::EffectEntry {
                id: "disinfected".to_string(),
                name: "disinfected".to_string(),
                intensity: intensity.max(1),
                duration_seconds: None,
            });
            if heal.bite.unwrap_or(0.0) >= 0.5 {
                self.player_effects.retain(|e| e.id != "bite");
            }
            if heal.infect.unwrap_or(0.0) >= 0.5 {
                self.player_effects.retain(|e| e.id != "infected");
            }
        }
        if bleed_levels > 0 {
            for e in self.player_effects.iter_mut() {
                if e.id == "bleed" {
                    e.intensity -= bleed_levels as i64;
                }
            }
            self.player_effects
                .retain(|e| !(e.id == "bleed" && e.intensity <= 0));
        }
        self.log_you_item("use", &name, MsgCategory::PlayerAction, false);
        let secs = (heal.move_cost.unwrap_or(100) / 100).clamp(1, 86_400);
        self.set_turn_seconds(secs);
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Open Construction (slice 7): restore the last
    /// group cursor (CDDA uistate) once the view exists.
    fn open_construction(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        self.ui.open(UiState::Construction, self.player_pos());
        let view = self.ui_view(reg);
        self.ui.restore_construction_cursor(&view);
        self.ui_flush(reg)
    }

    /// Open the Zones manager (slice 7): snapshot the
    /// zone state for the save-changes revert (CDDA's
    /// zmgr-temp).
    fn open_zones(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        self.zones_snapshot = Some(self.zones.clone());
        self.ui.open(UiState::Zones, self.player_pos());
        self.ui_flush(reg)
    }

    /// Execute one construction action (slice 7),
    /// centrally: Confirm validates the group
    /// (player_can_build over its stages + darkness) and
    /// arms the target prompt or refuses by name with
    /// CDDA's popup text; Build revalidates at the chosen
    /// tile, consumes components, applies post_terrain,
    /// and advances time. Refusals consume nothing and
    /// cost no turn.
    fn execute_construction_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::ConstructionAction,
    ) -> Vec<MessageT> {
        use crate::ui::ConstructionAction;
        match action {
            ConstructionAction::Confirm { group_id } => {
                let view = self.construction_view(reg);
                let Some(group) =
                    view.groups.iter().find(|g| g.group_id == group_id)
                else {
                    return self.ui_flush(reg);
                };
                if !group.buildable {
                    // CDDA popup: "You can't build that!"
                    // plus the first stage's named reasons
                    // (bounded: CDDA shows the popup only;
                    // reasons are the detail pane's job,
                    // repeated here so the refusal is
                    // named on-screen).
                    let reasons = group
                        .stages
                        .first()
                        .map(|s| s.reasons.join("; "))
                        .unwrap_or_default();
                    let notice = if reasons.is_empty() {
                        "You can't build that!".to_string()
                    } else {
                        format!("You can't build that! {reasons}")
                    };
                    self.log(notice.clone());
                    self.ui.set_construction_notice(notice);
                    return self.ui_flush(reg);
                }
                // Darkness (player_can_see_to_build,
                // bounded BLANK-tile mapping): refuse and
                // exit, CDDA's shape.
                let dark_ok = reg
                    .construction_stages(&group_id)
                    .iter()
                    .any(|c| c.dark_craftable);
                if view.too_dark && !dark_ok {
                    self.log("It is too dark to construct right now.");
                    self.ui.open(UiState::Gameplay, self.player_pos());
                    return self.ui_flush(reg);
                }
                self.ui.arm_construction_target(group_id);
                self.ui_flush(reg)
            }
            ConstructionAction::Build { group_id, dir } => {
                let Some(player) = self.player_pos() else {
                    return self.ui_flush(reg);
                };
                let target = [player[0] + dir.0, player[1] + dir.1, player[2]];
                let valid = self.valid_targets(reg, &group_id);
                let Some(stage_id) = valid.get(&target).cloned() else {
                    // place_construction explain_failure.
                    let deconstruct = group_id.contains("deconstruct");
                    self.log(if deconstruct {
                        "You cannot deconstruct this!"
                    } else {
                        "You cannot build there!"
                    });
                    self.ui.open(UiState::Gameplay, self.player_pos());
                    return self.ui_flush(reg);
                };
                let Some(con) = reg.construction(&stage_id).cloned() else {
                    self.ui.open(UiState::Gameplay, self.player_pos());
                    return self.ui_flush(reg);
                };
                // Re-derive the allocation (same evaluator
                // the menu used; valid_targets already
                // proved it satisfiable).
                let (have, qualities, _) = self.craft_view_data(reg);
                let eval = self.eval_stage(reg, &con, &have, &qualities, false);
                if !eval.reasons.is_empty() {
                    self.log(format!(
                        "You can't build that! {}",
                        eval.reasons.join("; ")
                    ));
                    self.ui.open(UiState::Gameplay, self.player_pos());
                    return self.ui_flush(reg);
                }
                // Consume components: carried first, then
                // ground within the crafting radius (the
                // confirm_craft rule).
                for (sid, need) in &eval.allocation {
                    let item_id = reg.id_of(Kind::Item, sid);
                    let mut remaining = *need;
                    while remaining > 0 && self.carried_remove_one(item_id) {
                        remaining -= 1;
                    }
                    if remaining > 0 {
                        for dx in -6..=6 {
                            for dy in -6..=6 {
                                if remaining <= 0 {
                                    break;
                                }
                                let pos =
                                    [player[0] + dx, player[1] + dy, player[2]];
                                let taken = self.remove_tile_item(
                                    pos,
                                    item_id,
                                    remaining.min(u16::MAX as i64) as u16,
                                );
                                remaining -= taken as i64;
                            }
                        }
                    }
                }
                self.prune_designations();
                // Apply post_terrain (complete_construction
                // furn_set / ter_set).
                if let Some(post) = &con.post_terrain {
                    if con.post_is_furniture() {
                        let id = reg.id_of(Kind::Furniture, post);
                        if id != 0 {
                            self.set_furniture(target, id);
                        }
                    } else {
                        let id = reg.id_of(Kind::Terrain, post);
                        if id != 0 {
                            self.set_terrain(target, id);
                        }
                    }
                }
                let group_name = reg
                    .construction_group(&group_id)
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| group_id.clone());
                self.log(format!(
                    "{} finished construction: {}.",
                    self.name, group_name
                ));
                self.ui.open(UiState::Gameplay, self.player_pos());
                let secs =
                    con.time_seconds.unwrap_or(1).clamp(1, 86_400);
                self.set_turn_seconds(secs as i32);
                let mut msgs = self.flush_turn(reg);
                msgs.extend(self.ui_flush(reg));
                msgs
            }
        }
    }

    /// Execute one zones-manager action (slice 7),
    /// centrally. No action is a turn (zones_manager is
    /// a menu; CDDA charges no time for it).
    fn execute_zone_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::ZoneAction,
    ) -> Vec<MessageT> {
        use crate::ui::ZoneAction;
        match action {
            ZoneAction::Add {
                name,
                type_id,
                personal,
                start,
                end,
                options,
            } => {
                let id =
                    self.zones.add(name, type_id, personal, start, end, options);
                // CDDA: the new zone becomes active.
                let view = self.ui_view(reg);
                let rows = self.ui.zone_display_rows(&view);
                if let Some(i) = rows.iter().position(|z| z.id == id) {
                    self.ui.set_cursor(i);
                }
                self.ui.zone_show_zones_tab();
            }
            ZoneAction::Remove { id } => {
                self.zones.remove(id);
            }
            ZoneAction::Swap { id, dir } => {
                self.zones.swap(id, dir);
            }
            ZoneAction::SetEnabled { id, enabled } => {
                if let Some(z) = self.zones.get_mut(id) {
                    z.enabled = enabled;
                }
            }
            ZoneAction::ToggleDisplay { id } => {
                if let Some(z) = self.zones.get_mut(id) {
                    z.displayed = !z.displayed;
                }
            }
            ZoneAction::SetPersonalEnabled { ids, enabled } => {
                for id in ids {
                    if let Some(z) = self.zones.get_mut(id) {
                        z.enabled = enabled;
                    }
                }
            }
            ZoneAction::EditName { id, name } => {
                if let Some(z) = self.zones.get_mut(id) {
                    z.name = name;
                }
            }
            ZoneAction::EditType {
                id,
                type_id,
                options,
            } => {
                if let Some(z) = self.zones.get_mut(id) {
                    z.type_id = type_id;
                    z.options = options;
                }
            }
            ZoneAction::EditOptions { id, options } => {
                if let Some(z) = self.zones.get_mut(id) {
                    z.options = options;
                }
            }
            ZoneAction::SetPosition { id, start, end } => {
                if let Some(z) = self.zones.get_mut(id) {
                    z.start = start;
                    z.end = end;
                }
            }
            ZoneAction::ShowOnMap { id } => {
                let player = self.player_pos().unwrap_or([0, 0, 0]);
                if let Some(z) = self.zones.get(id) {
                    let center =
                        crate::overmap::omt_of(z.center(player));
                    self.ui.open_overmap_from_zones(center);
                }
            }
            ZoneAction::QuitSave => {
                self.zones_snapshot = None;
            }
            ZoneAction::QuitRevert => {
                if let Some(snapshot) = self.zones_snapshot.take() {
                    self.zones = snapshot;
                }
            }
        }
        self.ui_flush(reg)
    }

    // -----------------------------------------------------
    // Classic-menus slice 10: character creation +
    // worldgen options. One centralized dispatcher
    // (`execute_new_game_action`) for every worldgen /
    // chargen / template / world-manage key and click
    // (chargen.rs module docs carry the CDDA citations
    // and the honored-vs-state-only option split).
    // Opening/navigating is never a turn; finishing
    // chargen starts gameplay with the created character
    // applied onto the scene map (declared stand-in for
    // the generated world).
    // -----------------------------------------------------

    fn new_game_session(
        &mut self,
        origin: crate::chargen::SessionOrigin,
    ) -> crate::chargen::NewGameSession {
        use crate::chargen::*;
        // Reuse the created world's options when one
        // exists (CDDA pick_world reuses an empty world);
        // otherwise fresh defaults named for the scene,
        // seeded from the scene seed.
        let world = self
            .world_options
            .clone()
            .unwrap_or_else(|| WorldOptions::new(self.name.clone(), self.scene_seed));
        let pool = world.initial_pool();
        NewGameSession {
            origin,
            world,
            build: CharBuild::default_build(),
            pool,
            allow_reroll: origin == SessionOrigin::Random,
        }
    }

    fn execute_new_game_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::chargen::NewGameAction,
    ) -> Vec<MessageT> {
        use crate::chargen::*;
        match action {
            NewGameAction::MenuEnter { tab, sub } => {
                self.new_game_menu_enter(reg, tab, sub)
            }
            NewGameAction::SliderAdjust { slider, dir } => {
                if let Some(session) = &mut self.new_game {
                    if session.world.custom {
                        // CDDA: moving a slider while custom
                        // asks to reset options to defaults;
                        // bounded: first move clears custom
                        // and re-applies slider values.
                        session.world.custom = false;
                        for i in 0..3 {
                            let level = session.world.sliders[i];
                            session.world.apply_slider(i, level);
                        }
                    }
                    let levels = SLIDERS[slider].levels.len() as i32;
                    let next = (session.world.sliders[slider] as i32 + dir)
                        .clamp(0, levels - 1) as usize;
                    session.world.apply_slider(slider, next);
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetWorldName(name) => {
                if let Some(session) = &mut self.new_game {
                    session.world.name = name;
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomWorldName => {
                let mut rng = crate::world::Rng::new(
                    self.new_game.as_ref().map_or(1, |s| s.world.seed)
                        ^ (self.game_turn + 0x5eed),
                );
                if let Some(session) = &mut self.new_game {
                    session.world.name = random_world_name(&mut rng);
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeSliders => {
                if let Some(session) = &mut self.new_game {
                    let mut rng = crate::world::Rng::new(session.world.seed ^ 0x51de);
                    session.world.custom = false;
                    for i in 0..3 {
                        let level =
                            rng.below(SLIDERS[i].levels.len() as u64) as usize;
                        session.world.apply_slider(i, level);
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::ResetWorld => {
                if let Some(session) = &mut self.new_game {
                    session.world.reset();
                }
                self.ui_flush(reg)
            }
            NewGameAction::FinishWorld => self.finish_worldgen(reg),
            NewGameAction::AbortWorld => {
                let origin = self.new_game.as_ref().map(|s| s.origin);
                self.new_game = None;
                match origin {
                    Some(SessionOrigin::CreateWorld) => {
                        self.ui.open_main_menu(crate::ui::TAB_WORLD, 0)
                    }
                    _ => self.ui.open_main_menu(crate::ui::TAB_NEW_GAME, 0),
                }
                self.ui_flush(reg)
            }
            NewGameAction::ToggleMod => {
                self.ui.cg_set_notice(
                    "Dark Days Ahead is the core mod and cannot be disabled."
                        .to_string(),
                );
                self.ui_flush(reg)
            }
            NewGameAction::SaveDefaultMods => {
                if let Some(session) = &mut self.new_game {
                    session.world.mods_default_saved = true;
                }
                self.ui
                    .cg_set_notice("Saved as default mods.".to_string());
                self.ui_flush(reg)
            }
            NewGameAction::AdvancedAdjust { row, dir } => {
                if let Some(session) = &mut self.new_game {
                    session.world.advanced_adjust(row, dir);
                    if row == 3 {
                        session.pool = session.world.initial_pool();
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::AdvancedSetText { row, text } => {
                let ok = self
                    .new_game
                    .as_mut()
                    .is_some_and(|s| s.world.advanced_set_text(row, &text));
                if !ok {
                    self.ui.cg_set_notice(format!("Not a number: {text}"));
                }
                self.ui_flush(reg)
            }
            NewGameAction::BackToWorldGen => {
                let origin = self.new_game.as_ref().map(|s| s.origin);
                match origin {
                    Some(SessionOrigin::CopySettings)
                    | Some(SessionOrigin::ShowMods) => {
                        // Copy-settings edits land on the
                        // stored world (CDDA options save
                        // on exit); back to the manage list.
                        if let Some(session) = &self.new_game {
                            self.world_options = Some(session.world.clone());
                        }
                        self.ui.open(UiState::WorldManage, None);
                    }
                    _ => self.ui.open(UiState::WorldGen, None),
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetPool(pool) => {
                if let Some(session) = &mut self.new_game {
                    session.pool = pool;
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetScenario(id) => {
                self.set_scenario(reg, &id);
                self.ui_flush(reg)
            }
            NewGameAction::SetProfession(id) => {
                if let Some(session) = &mut self.new_game {
                    session.build.profession = id;
                }
                self.ui_flush(reg)
            }
            NewGameAction::ToggleHobby(id) => {
                if let Some(session) = &mut self.new_game {
                    if let Some(i) = session.build.hobbies.iter().position(|h| *h == id)
                    {
                        session.build.hobbies.remove(i);
                    } else {
                        session.build.hobbies.push(id);
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::StatAdjust { index, dir } => {
                if let Some(session) = &mut self.new_game {
                    let max = if session.pool == PoolType::Freeform {
                        20
                    } else {
                        14
                    };
                    if let Some(stat) = session.build.stats.get_mut(index) {
                        *stat = (*stat + dir).clamp(4, max);
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::ToggleTrait(id) => {
                let locked = self
                    .new_game
                    .as_ref()
                    .is_some_and(|s| s.build.locked_traits(reg).contains(&id));
                if locked {
                    self.ui.cg_set_notice(
                        "That trait is locked by your scenario/profession."
                            .to_string(),
                    );
                } else if let Some(session) = &mut self.new_game {
                    if let Some(i) = session.build.traits.iter().position(|t| *t == id)
                    {
                        session.build.traits.remove(i);
                    } else {
                        session.build.traits.push(id);
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::SkillAdjust { id, dir } => {
                if let Some(session) = &mut self.new_game {
                    let level = session.build.skills.get(&id).copied().unwrap_or(0);
                    // Legacy pools: first point buys level 2
                    // (cost table); freeform steps by 1.
                    let next = if session.pool == PoolType::Freeform {
                        (level + dir).clamp(0, 10)
                    } else if dir > 0 {
                        match level {
                            0 => 2,
                            _ => (level + 1).min(10),
                        }
                    } else {
                        match level {
                            2 => 0,
                            _ => (level - 1).max(0),
                        }
                    };
                    if next == 0 {
                        session.build.skills.remove(&id);
                    } else {
                        session.build.skills.insert(id, next);
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetName(name) => {
                if let Some(session) = &mut self.new_game {
                    session.build.name = name;
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomName => {
                if let Some(session) = &mut self.new_game {
                    let mut rng =
                        crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0xaa11));
                    session.build.name =
                        random_char_name(&mut rng, session.build.male);
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomDescription => {
                if let Some(session) = &mut self.new_game {
                    let mut rng =
                        crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0xde5c));
                    session.build.male = rng.below(2) == 0;
                    session.build.outfit_male = session.build.male;
                    session.build.age = 16 + rng.below(40) as i32;
                    session.build.height_cm = 150 + rng.below(50) as i32;
                    session.build.name =
                        random_char_name(&mut rng, session.build.male);
                }
                self.ui_flush(reg)
            }
            NewGameAction::ToggleGender => {
                if let Some(session) = &mut self.new_game {
                    session.build.male = !session.build.male;
                }
                self.ui_flush(reg)
            }
            NewGameAction::ToggleOutfit => {
                if let Some(session) = &mut self.new_game {
                    session.build.outfit_male = !session.build.outfit_male;
                }
                self.ui_flush(reg)
            }
            NewGameAction::AgeAdjust(dir) => {
                if let Some(session) = &mut self.new_game {
                    session.build.age = (session.build.age + dir).clamp(16, 55);
                }
                self.ui_flush(reg)
            }
            NewGameAction::HeightAdjust(dir) => {
                if let Some(session) = &mut self.new_game {
                    session.build.height_cm =
                        (session.build.height_cm + dir).clamp(120, 220);
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetAge(age) => {
                if let Some(session) = &mut self.new_game {
                    session.build.age = age.clamp(16, 55);
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetHeight(height) => {
                if let Some(session) = &mut self.new_game {
                    session.build.height_cm = height.clamp(120, 220);
                }
                self.ui_flush(reg)
            }
            NewGameAction::BloodCycle(dir) => {
                const BLOOD: [&str; 8] =
                    ["O-", "O+", "A-", "A+", "B-", "B+", "AB-", "AB+"];
                if let Some(session) = &mut self.new_game {
                    let at = BLOOD
                        .iter()
                        .position(|b| *b == session.build.blood)
                        .unwrap_or(1);
                    let next = (at as i32 + dir).rem_euclid(8) as usize;
                    session.build.blood = BLOOD[next].to_string();
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetLocation(location) => {
                if let Some(session) = &mut self.new_game {
                    session.build.location = location;
                }
                self.ui_flush(reg)
            }
            NewGameAction::SetDate { game, date } => {
                if let Some(session) = &mut self.new_game {
                    if game {
                        session.build.start_game = date;
                    } else {
                        session.build.start_cataclysm = date;
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::ResetCalendar => {
                if let Some(session) = &mut self.new_game {
                    let scen = reg.scenario(&session.build.scenario);
                    session.build.start_cataclysm = CalDate::from_def(
                        scen.and_then(|s| s.start_of_cataclysm.as_ref()),
                        CalDate::default_cataclysm(),
                    );
                    session.build.start_game = CalDate::from_def(
                        scen.and_then(|s| s.start_of_game.as_ref()),
                        CalDate::default_game(),
                    );
                }
                self.ui_flush(reg)
            }
            NewGameAction::SaveTemplate(name) => {
                let name = if name.trim().is_empty() {
                    "Template".to_string()
                } else {
                    name.trim().to_string()
                };
                if let Some(session) = &self.new_game {
                    let template = CharTemplate {
                        name: name.clone(),
                        build: session.build.clone(),
                        pool: session.pool,
                    };
                    self.templates.retain(|t| t.name != name);
                    self.templates.push(template);
                    self.ui.cg_set_notice(format!(
                        "Saved template {name} (in-memory; save system excluded)."
                    ));
                }
                self.ui_flush(reg)
            }
            NewGameAction::Reroll { with_scenario } => {
                if let Some(session) = &mut self.new_game {
                    let mut rng =
                        crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0x9e37));
                    let fixed = if with_scenario {
                        None
                    } else {
                        Some(session.build.scenario.clone())
                    };
                    session.build = randomize_build(
                        reg,
                        &mut rng,
                        session.world.meta_progress,
                        fixed.as_deref(),
                        &session.build,
                    );
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeScenario => {
                if let Some(session) = &self.new_game {
                    let meta = session.world.meta_progress;
                    let ids: Vec<String> = reg
                        .scenarios()
                        .iter()
                        .filter(|s| !(meta && s.requirement.is_some()))
                        .map(|s| s.id.clone())
                        .collect();
                    if !ids.is_empty() {
                        let mut rng =
                            crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0x5ce1));
                        let id = ids[rng.below(ids.len() as u64) as usize].clone();
                        self.set_scenario(reg, &id);
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeProfession => {
                if let Some(session) = &mut self.new_game {
                    let profs = permitted_professions(
                        reg,
                        &session.build.scenario,
                        session.world.meta_progress,
                    );
                    if !profs.is_empty() {
                        let mut rng =
                            crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0x970f));
                        session.build.profession =
                            profs[rng.below(profs.len() as u64) as usize]
                                .id
                                .clone();
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeHobby => {
                if let Some(session) = &mut self.new_game {
                    let hobbies: Vec<String> = reg
                        .professions()
                        .iter()
                        .filter(|p| p.hobby)
                        .map(|p| p.id.clone())
                        .collect();
                    if !hobbies.is_empty() {
                        let mut rng =
                            crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0x40bb));
                        let id =
                            hobbies[rng.below(hobbies.len() as u64) as usize].clone();
                        if !session.build.hobbies.contains(&id) {
                            session.build.hobbies.push(id);
                        }
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeTraits => {
                if let Some(session) = &mut self.new_game {
                    let starting: Vec<String> = reg
                        .mutations()
                        .iter()
                        .filter(|m| m.starting_trait && m.valid && m.player_display)
                        .map(|m| m.id.clone())
                        .collect();
                    let mut rng =
                        crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0x72a1));
                    session.build.traits.clear();
                    for _ in 0..rng.below(4) {
                        if starting.is_empty() {
                            break;
                        }
                        let id =
                            starting[rng.below(starting.len() as u64) as usize].clone();
                        if !session.build.traits.contains(&id) {
                            session.build.traits.push(id);
                        }
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::FinishChar => self.finish_chargen(reg),
            NewGameAction::QuitChar => {
                self.new_game = None;
                self.ui.open_main_menu(crate::ui::TAB_NEW_GAME, 0);
                self.ui_flush(reg)
            }
            NewGameAction::LoadTemplate(name) => {
                let template = self
                    .templates
                    .iter()
                    .find(|t| t.name == name)
                    .cloned();
                match template {
                    Some(template) => {
                        let mut session =
                            self.new_game_session(SessionOrigin::Template);
                        session.build = template.build;
                        session.pool = template.pool;
                        self.new_game = Some(session);
                        self.ui.open(UiState::WorldGen, None);
                    }
                    None => {
                        self.ui.cg_set_notice("No templates found!".to_string());
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::DeleteTemplate(name) => {
                self.templates.retain(|t| t.name != name);
                self.ui_flush(reg)
            }
            NewGameAction::ManageWorld(idx) => self.manage_world(reg, idx),
            NewGameAction::ResetChargenStep(tab) => {
                // M8 step reset: that Classic tab's
                // choices back to the default build's.
                if let Some(session) = &mut self.new_game {
                    let default = CharBuild::default_build();
                    match tab {
                        0 => session.pool = session.world.initial_pool(),
                        1 => {
                            session.build.scenario = default.scenario;
                            session.build.location = None;
                            session.build.start_cataclysm =
                                default.start_cataclysm;
                            session.build.start_game = default.start_game;
                        }
                        2 => session.build.profession = default.profession,
                        3 => session.build.hobbies = default.hobbies,
                        4 => session.build.stats = default.stats,
                        5 => session.build.traits.clear(),
                        6 => session.build.skills.clear(),
                        _ => {
                            session.build.name = default.name;
                            session.build.male = default.male;
                            session.build.outfit_male = default.outfit_male;
                            session.build.age = default.age;
                            session.build.height_cm = default.height_cm;
                            session.build.blood = default.blood;
                            session.build.location = None;
                        }
                    }
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeStats => {
                if let Some(session) = &mut self.new_game {
                    let mut rng = crate::world::Rng::new(
                        session.world.seed ^ (self.game_turn + 0x57a7),
                    );
                    session.build.stats = [
                        6 + rng.below(7) as i32,
                        6 + rng.below(7) as i32,
                        6 + rng.below(7) as i32,
                        6 + rng.below(7) as i32,
                    ];
                }
                self.ui_flush(reg)
            }
            NewGameAction::RandomizeSkills => {
                if let Some(session) = &mut self.new_game {
                    let mut rng = crate::world::Rng::new(
                        session.world.seed ^ (self.game_turn + 0x51c1),
                    );
                    session.build.skills.clear();
                    let skills: Vec<String> = reg
                        .skills()
                        .iter()
                        .filter(|sk| {
                            sk.display_category.as_deref() != Some("none")
                        })
                        .map(|sk| sk.id.clone())
                        .collect();
                    for _ in 0..3 {
                        if skills.is_empty() {
                            break;
                        }
                        let id =
                            skills[rng.below(skills.len() as u64) as usize]
                                .clone();
                        session
                            .build
                            .skills
                            .insert(id, 1 + rng.below(3) as i32);
                    }
                }
                self.ui_flush(reg)
            }
        }
    }

    /// MainMenu New Game / World entry (main_menu.cpp
    /// new_character_tab / world_tab).
    fn new_game_menu_enter(
        &mut self,
        reg: &DefRegistry,
        tab: usize,
        sub: usize,
    ) -> Vec<MessageT> {
        use crate::chargen::*;
        if tab == crate::ui::TAB_NEW_GAME {
            match sub {
                0 => {
                    self.new_game =
                        Some(self.new_game_session(SessionOrigin::Custom));
                    self.ui.open(UiState::WorldGen, None);
                }
                1 => {
                    self.ui.open(UiState::TemplateSelect, None);
                }
                2 => {
                    self.new_game =
                        Some(self.new_game_session(SessionOrigin::Random));
                    self.ui.open(UiState::WorldGen, None);
                }
                3 => return self.play_now(reg, true),
                4 => return self.play_now(reg, false),
                _ => {}
            }
        } else if tab == crate::ui::TAB_WORLD {
            if sub == 0 {
                self.new_game =
                    Some(self.new_game_session(SessionOrigin::CreateWorld));
                self.ui.open(UiState::WorldGen, None);
            } else {
                // Manage the created world (or the scene
                // stand-in before any creation).
                self.new_game =
                    Some(self.new_game_session(SessionOrigin::CopySettings));
                self.ui.open(UiState::WorldManage, None);
            }
        }
        self.ui_flush(reg)
    }

    /// Play Now! / Play Now! (Default Scenario): no
    /// worldgen/chargen screens (main_menu.cpp suppresses
    /// the world prompt), random character applied.
    fn play_now(&mut self, reg: &DefRegistry, default_scenario: bool) -> Vec<MessageT> {
        use crate::chargen::*;
        let mut session = self.new_game_session(SessionOrigin::Custom);
        let mut rng = crate::world::Rng::new(session.world.seed ^ (self.game_turn + 0x91a7));
        session.build = randomize_build(
            reg,
            &mut rng,
            session.world.meta_progress,
            default_scenario.then_some("evacuee"),
            &session.build,
        );
        self.new_game = Some(session);
        self.finish_chargen(reg)
    }

    fn finish_worldgen(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        use crate::chargen::*;
        let Some(mut session) = self.new_game.take() else {
            return self.ui_flush(reg);
        };
        if session.world.name.trim().is_empty() {
            let mut rng = crate::world::Rng::new(session.world.seed ^ 0x9a11);
            session.world.name = random_world_name(&mut rng);
        }
        match session.origin {
            SessionOrigin::CreateWorld => {
                self.world_options = Some(session.world);
                self.ui.open_main_menu(crate::ui::TAB_WORLD, 1);
            }
            SessionOrigin::Random => {
                let mut rng = crate::world::Rng::new(session.world.seed ^ 0x9a11);
                session.build = randomize_build(
                    reg,
                    &mut rng,
                    session.world.meta_progress,
                    None,
                    &session.build,
                );
                self.new_game = Some(session);
                self.ui.open(UiState::CharGen, None);
                self.ui.cg_set_tab(7);
            }
            SessionOrigin::Template => {
                self.new_game = Some(session);
                self.ui.open(UiState::CharGen, None);
                self.ui.cg_set_tab(7);
            }
            _ => {
                self.new_game = Some(session);
                self.ui.open(UiState::CharGen, None);
            }
        }
        self.ui_flush(reg)
    }

    /// Scenario selection side effects: calendar defaults,
    /// profession permission, default backgrounds
    /// (newcharacter.cpp set_scenario).
    fn set_scenario(&mut self, reg: &DefRegistry, id: &str) {
        use crate::chargen::*;
        let Some(session) = &mut self.new_game else {
            return;
        };
        session.build.scenario = id.to_string();
        session.build.location = None;
        let scen = reg.scenario(id);
        session.build.start_cataclysm = CalDate::from_def(
            scen.and_then(|s| s.start_of_cataclysm.as_ref()),
            CalDate::default_cataclysm(),
        );
        session.build.start_game = CalDate::from_def(
            scen.and_then(|s| s.start_of_game.as_ref()),
            CalDate::default_game(),
        );
        let permitted = permitted_professions(reg, id, session.world.meta_progress);
        if !permitted.iter().any(|p| p.id == session.build.profession) {
            session.build.profession = permitted
                .first()
                .map(|p| p.id.clone())
                .unwrap_or_else(|| "unemployed".to_string());
        }
        let skip_backgrounds = scen.is_some_and(|s| {
            s.has_flag("SKIP_DEFAULT_BACKGROUND")
        }) || reg
            .profession(&session.build.profession)
            .is_some_and(|p| p.has_flag("SKIP_DEFAULT_BACKGROUND"));
        if !skip_backgrounds {
            for bg in DEFAULT_BACKGROUNDS {
                if !session.build.hobbies.iter().any(|h| h == bg) {
                    session.build.hobbies.push(bg.to_string());
                }
            }
        }
    }

    fn manage_world(&mut self, reg: &DefRegistry, idx: usize) -> Vec<MessageT> {
        use crate::chargen::*;
        match idx {
            0 => {
                if let Some(session) = &mut self.new_game {
                    session.origin = SessionOrigin::ShowMods;
                }
                self.ui.open(UiState::WorldGenMods, None);
            }
            1 => {
                if let Some(session) = &mut self.new_game {
                    session.origin = SessionOrigin::CopySettings;
                }
                self.ui.open(UiState::WorldGenOptions, None);
            }
            2 => {
                self.ui.cg_set_notice(
                    "Character to Template needs a saved character (save system excluded)."
                        .to_string(),
                );
            }
            3 => {
                if let Some(session) = &mut self.new_game {
                    session.world.compression = !session.world.compression;
                    let world = session.world.clone();
                    self.world_options = Some(world);
                }
            }
            4 => {
                self.world_options = None;
                self.new_game = None;
                self.ui.open_main_menu(crate::ui::TAB_WORLD, 0);
            }
            5 => {
                if let Some(session) = &mut self.new_game {
                    session.world.reset();
                    let world = session.world.clone();
                    self.world_options = Some(world);
                }
                self.ui
                    .cg_set_notice("World reset to default options.".to_string());
            }
            _ => {}
        }
        self.ui_flush(reg)
    }

    /// Finish chargen: apply the created character +
    /// honored world options, start gameplay. Returns a
    /// fresh Snapshot (population/gear changed) + the UI
    /// publish.
    fn finish_chargen(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        use crate::chargen::*;
        let Some(session) = self.new_game.take() else {
            return self.ui_flush(reg);
        };
        let world = session.world.clone();
        let mut build = session.build.clone();
        if build.name.trim().is_empty() {
            let mut rng = crate::world::Rng::new(world.seed ^ 0x9a11);
            build.name = random_char_name(&mut rng, build.male);
        }
        // "Last Character" template (CDDA saves it on
        // finish; in-memory here).
        self.templates.retain(|t| t.name != "Last Character");
        self.templates.push(CharTemplate {
            name: "Last Character".to_string(),
            build: build.clone(),
            pool: session.pool,
        });
        self.apply_created_character(reg, &world, &build);
        self.world_options = Some(world);
        self.ui.open(UiState::Gameplay, self.player_pos());
        let mut msgs = vec![MessageT::Snapshot(Box::new(self.snapshot(reg)))];
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    fn apply_created_character(
        &mut self,
        reg: &DefRegistry,
        world: &crate::chargen::WorldOptions,
        build: &crate::chargen::CharBuild,
    ) {
        // Identity + stats.
        self.player_name = build.name.clone();
        self.player_profession = build.profession.clone();
        self.player_scenario = build.scenario.clone();
        self.player_stats = crate::world::PlayerStats {
            strength: build.stats[0],
            dexterity: build.stats[1],
            intelligence: build.stats[2],
            perception: build.stats[3],
        };
        // Skills: allocated + profession + hobby bonuses
        // (hobby XP catch-up approximated as level add,
        // declared).
        let mut skills = build.skills.clone();
        if let Some(prof) = reg.profession(&build.profession) {
            for (id, lvl) in &prof.skills {
                *skills.entry(id.clone()).or_default() += lvl;
            }
        }
        for hobby in &build.hobbies {
            if let Some(prof) = reg.profession(hobby) {
                for (id, lvl) in &prof.skills {
                    *skills.entry(id.clone()).or_default() += lvl;
                }
            }
        }
        skills.retain(|_, lvl| *lvl > 0);
        self.player_skills = skills;
        // Traits: chosen + locked; proficiencies from
        // profession/hobbies. Scene-seeded character
        // systems are replaced, not merged.
        self.player_traits.clear();
        self.player_bionics.clear();
        self.player_effects.clear();
        self.player_proficiencies.clear();
        let mut traits = build.traits.clone();
        for id in build.locked_traits(reg) {
            if !traits.contains(&id) {
                traits.push(id);
            }
        }
        for id in &traits {
            self.add_player_trait(id);
        }
        if let Some(prof) = reg.profession(&build.profession) {
            for id in &prof.proficiencies {
                self.add_player_proficiency(id);
            }
        }
        for hobby in &build.hobbies {
            if let Some(prof) = reg.profession(hobby) {
                for id in &prof.proficiencies {
                    self.add_player_proficiency(id);
                }
            }
        }
        // Profession gear (add_profession_items bounded
        // form): armor auto-worn unless no_auto_equip,
        // auto_wield wielded, the rest carried.
        self.clear_carried();
        let mut missing: Vec<String> = Vec::new();
        if let Some(prof) = reg.profession(&build.profession) {
            for row in prof.items_for(build.outfit_male) {
                let id = reg.id_of(crate::defs::Kind::Item, &row.item);
                if id == 0 {
                    missing.push(row.item.clone());
                    continue;
                }
                for _ in 0..row.count.max(1) {
                    self.carried_add(id);
                }
                let is_armor = reg
                    .def_by_id(crate::defs::Kind::Item, id)
                    .and_then(|d| d.item.as_ref())
                    .is_some_and(|info| !info.armor.is_empty());
                if row.auto_wield && self.wielded_item().is_none() {
                    self.set_wielded(Some(id));
                } else if is_armor && !row.no_auto_equip {
                    self.set_worn(id, true);
                }
            }
        }
        // Calendar + honored world options.
        self.game_turn = build.start_game.to_turn();
        self.rng = crate::world::Rng::new(world.seed);
        self.monster_speed_pct = world.monster_speed;
        self.monster_move_credit = 0;
        self.scale_monster_population(reg, world.spawn_density);
        self.scale_ground_items(world.item_spawnrate);
        self.scale_monster_hp(reg, world.monster_resilience);
        if world.black_road {
            self.spawn_surrounded(reg, 8);
        }
        // Start messages: scenario description (CDDA
        // main_menu add_msg) + identity line.
        if let Some(scen) = reg.scenario(&build.scenario) {
            if let Some(desc) = &scen.description {
                self.log(desc.clone());
            }
        }
        let profession_name = reg
            .profession(&build.profession)
            .map(|p| p.display_name(build.male).to_string())
            .unwrap_or_else(|| build.profession.clone());
        let scenario_name = reg
            .scenario(&build.scenario)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| build.scenario.clone());
        self.log(format!(
            "You are {}, a {} ({}) in {}.",
            build.name, profession_name, scenario_name, world.name
        ));
        if !missing.is_empty() {
            self.log(format!(
                "Some starting gear is not in the def corpus: {}",
                missing.join(", ")
            ));
        }
    }

    // -----------------------------------------------------
    // Classic-menus slice 8: managers. One centralized
    // dispatcher (`execute_manager_action`) for every
    // manager key/click; behaviour hooks below it
    // (auto-pickup on step, safemode stop/ignore/
    // whitelist, auto-notes discovery). Opening,
    // navigating and editing managers is never a turn.
    // -----------------------------------------------------

    /// Open a manager (action menu / palette / `~`
    /// whitelist fallback): snapshot the revertible state
    /// for the save-changes prompt, Gameplay origin.
    fn open_manager(
        &mut self,
        reg: &DefRegistry,
        kind: crate::ui::ManagerKind,
    ) -> Vec<MessageT> {
        self.snapshot_manager(kind);
        self.ui
            .open_manager(kind, crate::ui::OptionsOrigin::Gameplay, 0);
        self.ui_flush(reg)
    }

    /// Snapshot the open manager's revertible state
    /// (CDDA's temp rules; option toggles excluded —
    /// CDDA saves those immediately).
    fn snapshot_manager(&mut self, kind: crate::ui::ManagerKind) {
        use crate::ui::ManagerKind;
        use crate::world::ManagerSnapshot;
        self.manager_snapshot = match kind {
            ManagerKind::AutoPickup => Some(ManagerSnapshot::AutoPickup {
                global: self.autopickup.global.clone(),
                character: self.autopickup.character.clone(),
            }),
            ManagerKind::Safemode => Some(ManagerSnapshot::Safemode {
                global: self.safemode.global.clone(),
                character: self.safemode.character.clone(),
            }),
            ManagerKind::AutoNotes => Some(ManagerSnapshot::AutoNotes {
                character_enabled: self.autonotes.character_enabled.clone(),
                global_disabled: self.autonotes.global_disabled.clone(),
                character_custom: self.autonotes.character_custom.clone(),
                global_custom: self.autonotes.global_custom.clone(),
            }),
            // Distraction has no save prompt; colors
            // snapshots Ui-side.
            ManagerKind::Distraction | ManagerKind::Colors => None,
        };
    }

    /// Whether the open manager's revertible state
    /// differs from its snapshot (CDDA stuff_changed).
    fn manager_changed(&self) -> bool {
        use crate::world::ManagerSnapshot;
        match &self.manager_snapshot {
            Some(ManagerSnapshot::AutoPickup { global, character }) => {
                *global != self.autopickup.global
                    || *character != self.autopickup.character
            }
            Some(ManagerSnapshot::Safemode { global, character }) => {
                *global != self.safemode.global
                    || *character != self.safemode.character
            }
            Some(ManagerSnapshot::AutoNotes {
                character_enabled,
                global_disabled,
                character_custom,
                global_custom,
            }) => {
                *character_enabled != self.autonotes.character_enabled
                    || *global_disabled != self.autonotes.global_disabled
                    || *character_custom != self.autonotes.character_custom
                    || *global_custom != self.autonotes.global_custom
            }
            None => self.ui.colors_changed(),
        }
    }

    fn manager_revert(&mut self) {
        use crate::world::ManagerSnapshot;
        match self.manager_snapshot.take() {
            Some(ManagerSnapshot::AutoPickup { global, character }) => {
                self.autopickup.global = global;
                self.autopickup.character = character;
            }
            Some(ManagerSnapshot::Safemode { global, character }) => {
                self.safemode.global = global;
                self.safemode.character = character;
            }
            Some(ManagerSnapshot::AutoNotes {
                character_enabled,
                global_disabled,
                character_custom,
                global_custom,
            }) => {
                self.autonotes.character_enabled = character_enabled;
                self.autonotes.global_disabled = global_disabled;
                self.autonotes.character_custom = character_custom;
                self.autonotes.global_custom = global_custom;
            }
            None => self.ui.colors_revert(),
        }
    }

    /// Close the open manager after save/revert: the
    /// auto-notes master-option prompt comes first when
    /// map-extras is on but AUTO_NOTES is off
    /// (auto_note.cpp show() exit).
    fn manager_close(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        if self.ui.state() == UiState::AutoNotes
            && self.autonotes.map_extras_enabled
            && !self.autonotes.master_enabled
        {
            self.ui.set_mgr_mode(crate::ui::MgrMode::MasterConfirm);
            return self.ui_flush(reg);
        }
        self.manager_snapshot = None;
        self.manager_finish_close(reg)
    }

    /// After save/revert/master-prompt: a pending M7 hub
    /// tab opens on the same origin (fresh snapshot);
    /// otherwise back to the origin, as Classic.
    fn manager_finish_close(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        if let Some(kind) = self.ui.take_mgr_pending_tab() {
            let origin = self.ui.mgr_origin();
            let row = self.ui.mgr_settings_row();
            self.snapshot_manager(kind);
            self.ui.open_manager(kind, origin, row);
            return self.ui_flush(reg);
        }
        self.ui.manager_back();
        self.ui_flush(reg)
    }

    /// Execute one manager action, centrally. No action
    /// is a turn.
    fn execute_manager_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::ManagerAction,
    ) -> Vec<MessageT> {
        use crate::managers::RuleScope;
        use crate::ui::ManagerAction;
        let state = self.ui.state();
        match action {
            ManagerAction::QuitRequest => {
                if self.manager_changed() {
                    self.ui.set_mgr_mode(crate::ui::MgrMode::SaveConfirm);
                    return self.ui_flush(reg);
                }
                return self.manager_close(reg);
            }
            ManagerAction::QuitSave => {
                self.manager_snapshot = None;
                self.ui.colors_commit();
                return self.manager_close(reg);
            }
            ManagerAction::SwitchTab { kind } => {
                // M7 hub tab click: Classic close semantics
                // first (save-changes prompt, then the
                // auto-notes master prompt), pending tab
                // parked on the Ui until they resolve.
                if kind.state() == state || self.ui.mgr_capturing() {
                    return Vec::new();
                }
                self.ui.set_mgr_pending_tab(Some(kind));
                if self.manager_changed() {
                    self.ui.set_mgr_mode(crate::ui::MgrMode::SaveConfirm);
                    return self.ui_flush(reg);
                }
                return self.manager_close(reg);
            }
            ManagerAction::QuitRevert => {
                self.manager_revert();
                return self.manager_close(reg);
            }
            ManagerAction::MasterPrompt { enable } => {
                if enable {
                    self.autonotes.master_enabled = true;
                }
                self.manager_snapshot = None;
                return self.manager_finish_close(reg);
            }
            ManagerAction::ToggleOption => match state {
                UiState::AutoPickup => {
                    self.autopickup.enabled = !self.autopickup.enabled;
                }
                UiState::Safemode => {
                    self.set_safemode_enabled(!self.safemode.enabled);
                }
                UiState::AutoNotes => {
                    self.autonotes.map_extras_enabled =
                        !self.autonotes.map_extras_enabled;
                }
                _ => {}
            },
            ManagerAction::AddRule { pattern } => match state {
                UiState::AutoPickup => {
                    let scope = self.ui.mgr_scope();
                    self.autopickup
                        .rules_mut(scope)
                        .push(crate::managers::AutoPickupRule::new(&pattern));
                }
                UiState::Safemode => {
                    let scope = self.ui.mgr_scope();
                    self.safemode
                        .rules_mut(scope)
                        .push(crate::managers::SafemodeRule::new(&pattern));
                }
                _ => {}
            },
            ManagerAction::EditRule { scope, idx, pattern } => match state {
                UiState::AutoPickup => {
                    if let Some(r) = self.autopickup.rules_mut(scope).get_mut(idx) {
                        r.pattern = crate::managers::wildcard_trim_rule(&pattern);
                    }
                }
                UiState::Safemode => {
                    if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                        r.pattern = crate::managers::wildcard_trim_rule(&pattern);
                    }
                }
                _ => {}
            },
            ManagerAction::RemoveRule { scope, idx } => match state {
                UiState::AutoPickup => {
                    let rules = self.autopickup.rules_mut(scope);
                    if idx < rules.len() {
                        rules.remove(idx);
                    }
                }
                UiState::Safemode => {
                    let rules = self.safemode.rules_mut(scope);
                    if idx < rules.len() {
                        rules.remove(idx);
                    }
                }
                _ => {}
            },
            ManagerAction::CopyRule { scope, idx } => match state {
                UiState::AutoPickup => {
                    if let Some(r) = self.autopickup.rules(scope).get(idx).cloned() {
                        self.autopickup.rules_mut(scope).push(r);
                    }
                }
                UiState::Safemode => {
                    if let Some(r) = self.safemode.rules(scope).get(idx).cloned() {
                        self.safemode.rules_mut(scope).push(r);
                    }
                }
                _ => {}
            },
            ManagerAction::SwapRule { scope, idx } => {
                let other = match scope {
                    RuleScope::Global => RuleScope::Character,
                    RuleScope::Character => RuleScope::Global,
                };
                match state {
                    UiState::AutoPickup => {
                        if idx < self.autopickup.rules(scope).len() {
                            let r = self.autopickup.rules_mut(scope).remove(idx);
                            self.autopickup.rules_mut(other).push(r);
                        }
                    }
                    UiState::Safemode => {
                        if idx < self.safemode.rules(scope).len() {
                            let r = self.safemode.rules_mut(scope).remove(idx);
                            self.safemode.rules_mut(other).push(r);
                        }
                    }
                    _ => {}
                }
            }
            ManagerAction::SetRuleActive { scope, idx, active } => match state {
                UiState::AutoPickup => {
                    if let Some(r) = self.autopickup.rules_mut(scope).get_mut(idx) {
                        r.active = active;
                    }
                }
                UiState::Safemode => {
                    if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                        r.active = active;
                    }
                }
                _ => {}
            },
            ManagerAction::MoveRule { scope, idx, delta } => {
                let j = idx as i32 + delta;
                match state {
                    UiState::AutoPickup => {
                        let rules = self.autopickup.rules_mut(scope);
                        if j >= 0 && (j as usize) < rules.len() && idx < rules.len() {
                            rules.swap(idx, j as usize);
                        }
                    }
                    UiState::Safemode => {
                        let rules = self.safemode.rules_mut(scope);
                        if j >= 0 && (j as usize) < rules.len() && idx < rules.len() {
                            rules.swap(idx, j as usize);
                        }
                    }
                    _ => {}
                }
            }
            ManagerAction::ToggleExclude { scope, idx } => {
                if let Some(r) = self.autopickup.rules_mut(scope).get_mut(idx) {
                    r.exclude = !r.exclude;
                }
            }
            ManagerAction::TestRule { scope, idx } => {
                let (title, lines) = self.manager_test_rule(reg, scope, idx);
                self.ui.set_mgr_mode(crate::ui::MgrMode::Test {
                    title,
                    lines,
                    scroll: 0,
                });
            }
            ManagerAction::AddDefaultRuleset { scope } => {
                self.safemode.add_default_ruleset(scope);
            }
            ManagerAction::CycleAttitude { scope, idx } => {
                if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                    r.attitude = r.attitude.cycled();
                }
            }
            ManagerAction::SetProximity { scope, idx, value } => {
                if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                    r.proximity = value;
                }
            }
            ManagerAction::ToggleWhitelist { scope, idx } => {
                if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                    r.whitelist = !r.whitelist;
                }
            }
            ManagerAction::ToggleCategory { scope, idx } => {
                if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                    r.category = match r.category {
                        crate::managers::SafeCategory::Hostile => {
                            crate::managers::SafeCategory::Sound
                        }
                        crate::managers::SafeCategory::Sound => {
                            crate::managers::SafeCategory::Hostile
                        }
                    };
                }
            }
            ManagerAction::CycleMovement { scope, idx } => {
                if let Some(r) = self.safemode.rules_mut(scope).get_mut(idx) {
                    r.movement = r.movement.cycled();
                }
            }
            ManagerAction::AutoNoteSetEnabled { scope, cat, on } => {
                self.autonotes.set_enabled(scope, cat, on);
            }
            ManagerAction::AutoNoteSetCustom { scope, cat, custom } => {
                self.autonotes.set_custom(scope, cat, custom);
            }
            ManagerAction::DistractionToggle { idx } => {
                if idx < crate::managers::DISTRACTIONS.len() {
                    self.distractions.enabled[idx] =
                        !self.distractions.enabled[idx];
                } else {
                    // Toggle all: flip its own flag and
                    // set every row to it
                    // (distraction_manager.cpp).
                    self.distractions.toggle_all =
                        !self.distractions.toggle_all;
                    let on = self.distractions.toggle_all;
                    self.distractions.enabled = [on; 15];
                }
            }
            ManagerAction::ColorSetCustom { row, invert, target } => {
                let colors = self.ui.colors_mut();
                if invert {
                    colors.invert_custom.insert(row, target);
                } else {
                    colors.custom.insert(row, target);
                }
            }
            ManagerAction::ColorRemoveCustom { row, invert } => {
                let colors = self.ui.colors_mut();
                if invert {
                    colors.invert_custom.remove(&row);
                } else {
                    colors.custom.remove(&row);
                }
            }
            ManagerAction::ColorLoadTemplate { file } => {
                if let Some(t) = crate::managers::COLOR_TEMPLATES
                    .iter()
                    .find(|t| t.file == file)
                {
                    self.ui.colors_mut().load_template(t);
                }
            }
            ManagerAction::ColorLoadBase { file } => {
                // CDDA copies the theme to base_colors.json
                // (restart applies it); the sim applies it
                // immediately to the grid remap — declared
                // deviation, same state.
                self.ui.colors_mut().base_theme = file;
            }
        }
        self.ui_flush(reg)
    }

    /// TEST_RULE (auto_pickup.cpp / safemode_ui.cpp):
    /// match the rule pattern against the imported item /
    /// monster def corpus — CDDA iterates the whole
    /// factory, and so does this (stronger than a
    /// carried/ground-only test; declared).
    fn manager_test_rule(
        &self,
        reg: &DefRegistry,
        scope: crate::managers::RuleScope,
        idx: usize,
    ) -> (String, Vec<String>) {
        match self.ui.state() {
            UiState::AutoPickup => {
                let Some(rule) = self.autopickup.rules(scope).get(idx) else {
                    return (String::new(), Vec::new());
                };
                let mut names: Vec<String> = reg
                    .defs()
                    .iter()
                    .filter(|d| d.kind == Kind::Item as i64)
                    .filter(|d| {
                        let mats = Self::item_material_names(reg, d);
                        rule.matches(&d.name, &mats)
                    })
                    .map(|d| d.name.clone())
                    .collect();
                names.sort();
                names.dedup();
                (
                    format!("{} items match: {}", names.len(), rule.pattern),
                    names,
                )
            }
            UiState::Safemode => {
                let Some(rule) = self.safemode.rules(scope).get(idx) else {
                    return (String::new(), Vec::new());
                };
                let mut names: Vec<String> = reg
                    .defs()
                    .iter()
                    .filter(|d| d.kind == Kind::Monster as i64)
                    .filter(|d| {
                        crate::managers::wildcard_match(&d.name, &rule.pattern)
                    })
                    .map(|d| d.name.clone())
                    .collect();
                names.sort();
                names.dedup();
                let mut lines = names;
                lines.push(String::new());
                lines.push(
                    "Lists monsters regardless of their attitude.".to_string(),
                );
                (
                    format!("{} monsters match: {}", lines.len() - 2, rule.pattern),
                    lines,
                )
            }
            _ => (String::new(), Vec::new()),
        }
    }

    /// Material display names of an item def (CDDA
    /// material rules match names, auto_pickup.cpp).
    fn item_material_names(reg: &DefRegistry, def: &crate::defs::Def) -> Vec<String> {
        def.item
            .as_ref()
            .map(|info| {
                info.materials
                    .iter()
                    .map(|id| {
                        reg.material(id)
                            .and_then(|m| m.name.clone())
                            .unwrap_or_else(|| id.clone())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Auto-pickup behaviour (pickup.cpp `autopickup`,
    /// bounded): on stepping onto a tile, pick up every
    /// whitelisted stack whole, subject to the shared
    /// weight/volume capacity refusals; a NO_AUTO_PICKUP
    /// zone over the tile suppresses it (slice 7 seam).
    /// CDDA's adjacent/owned/container-contents/liquid
    /// selection and pickup-activity timing are the named
    /// remainder — the pickup rides the movement turn.
    fn auto_pickup_at(&mut self, reg: &DefRegistry, pos: [i32; 3]) {
        if !self.autopickup.enabled {
            return;
        }
        let Some(player) = self.player_pos() else {
            return;
        };
        if self
            .zones
            .contains_enabled("NO_AUTO_PICKUP", player, pos)
        {
            return;
        }
        for (id, count) in self.tile_stacks(pos) {
            let Some(def) = reg.def_by_id(Kind::Item, id) else {
                continue;
            };
            let mats = Self::item_material_names(reg, def);
            if self.autopickup.check(&def.name, &mats) != Some(true) {
                continue;
            }
            // Whole stack, unit by unit against capacity
            // (the transfer refusal shape).
            let row = Self::item_row(reg, id, count);
            let mut refused = false;
            for _ in 0..count {
                let add_g = row.weight_g
                    + self.container_contents_weight_g(reg, id);
                let (add_ml, add_cap) = if self.is_container(reg, id) {
                    (
                        self.container_contents_volume_ml(reg, id),
                        self.container_capacity_ml(reg, id),
                    )
                } else {
                    (row.volume_ml, 0)
                };
                if self.carried_weight_g(reg) + add_g > self.weight_capacity_g()
                    || !self.volume_fits(reg, add_ml, add_cap)
                {
                    refused = true;
                    break;
                }
                if !self.pickup_from_stack_at(reg, id, pos) {
                    break;
                }
            }
            if refused {
                self.log("That is too big to carry.".to_string());
            }
        }
    }

    /// Safemode option set (`!` / manager `s` share this
    /// state): toggling resets the stop and the seen
    /// count (handle_action.cpp safemode toggle).
    fn set_safemode_enabled(&mut self, on: bool) {
        self.safemode.enabled = on;
        self.safemode.stop = false;
        self.safemode.warning_logged = false;
        self.safemode.mostseen = 0;
        self.safemode.ignored.clear();
    }

    /// DEFAULTMODE `safemode` (`!`): toggle + CDDA log
    /// line. Not a turn.
    fn toggle_safemode_key(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let on = !self.safemode.enabled;
        self.set_safemode_enabled(on);
        self.log(if on { "Safe mode ON!" } else { "Safe mode OFF!" }.to_string());
        self.ui_flush(reg)
    }

    /// Blacklisted hostiles currently in view (game.cpp
    /// mon_info, bounded): visible, not ignored, and —
    /// with rules — check_monster; with no rules, any
    /// hostile (the sim's monsters are all hostile; no
    /// attitude model) within the proximity option
    /// (0 = max view). Returns (entity id, name, dist).
    fn safemode_seen(&self, reg: &DefRegistry) -> Vec<(u64, String, i32)> {
        let Some(player) = self.player_pos() else {
            return Vec::new();
        };
        let Some(player_id) = self.player_id else {
            return Vec::new();
        };
        let driving = self.controlling_vehicle.is_some();
        let mut out = Vec::new();
        for e in &self.entities {
            if e.id == player_id || self.safemode.ignored.contains(&e.id) {
                continue;
            }
            // Slice 11: only a Hostile-attitude NPC counts
            // as a hostile; other NPCs never trip safemode.
            if let Some(npc) = self.npcs.get(e.id) {
                if npc.attitude != crate::npc::NpcAttitude::Hostile {
                    continue;
                }
            }
            let Some(p) = &e.pos else { continue };
            let pos = [p.x, p.y, p.z];
            if pos[2] != player[2] || !self.visible_tiles().contains(&pos) {
                continue;
            }
            let dist = crate::zones::rl_dist(player, pos);
            let name = self.entity_display_name(reg, e.id);
            let blacklisted = if self.safemode.empty() {
                let prox = crate::managers::SAFEMODE_PROXIMITY_DEFAULT;
                prox == 0 || dist <= prox
            } else {
                self.safemode.check_monster(
                    &name,
                    crate::managers::Attitude::Hostile,
                    dist,
                    driving,
                )
            };
            if blacklisted {
                out.push((e.id, name, dist));
            }
        }
        out.sort_by_key(|&(_, _, dist)| dist);
        out
    }

    /// Safemode evaluation after each turn flush
    /// (game.cpp mon_info): when the blacklisted-seen
    /// count grows and the hostile-spotted distraction
    /// is enabled, log the spotted line and enter STOP.
    /// Ignored creatures that left view are forgotten.
    pub(crate) fn evaluate_safemode(&mut self, reg: &DefRegistry) {
        if !self.safemode.ignored.is_empty() {
            let visible: Vec<u64> = self
                .entities
                .iter()
                .filter(|e| {
                    e.pos.as_ref().is_some_and(|p| {
                        self.visible_tiles().contains(&[p.x, p.y, p.z])
                    })
                })
                .map(|e| e.id)
                .collect();
            self.safemode.ignored.retain(|id| visible.contains(id));
        }
        if !self.safemode.enabled || self.safemode.stop {
            return;
        }
        let seen = self.safemode_seen(reg);
        let newseen = seen.len();
        if newseen > self.safemode.mostseen
            && self.distractions.enabled
                [crate::managers::DISTRACTION_HOSTILE_SPOTTED]
        {
            if let Some((_, name, dist)) = seen.first() {
                self.safemode.last_whitelist = name.clone();
                self.log(format!("Spotted {name} {dist} tiles away."));
            }
            self.safemode.stop = true;
            self.safemode.warning_logged = false;
        }
        self.safemode.mostseen = newseen;
    }

    /// Movement/wait refusal while STOP (game.cpp
    /// check_safe_mode_allowed, bounded to movement +
    /// wait + stairs): log the CDDA warning once per
    /// stop episode, consume no turn.
    fn safemode_blocks(&mut self, reg: &DefRegistry) -> bool {
        if !self.safemode.enabled || !self.safemode.stop {
            return false;
        }
        if !self.safemode.warning_logged {
            self.safemode.warning_logged = true;
            let seen = self.safemode_seen(reg);
            let (name, dist) = seen
                .first()
                .map(|(_, n, d)| (n.clone(), *d))
                .unwrap_or_else(|| (self.safemode.last_whitelist.clone(), 0));
            let whitelist = if self.safemode.empty() {
                ""
            } else {
                ", or ~ to whitelist the monster"
            };
            self.log(format!(
                "Spotted {name} {dist} tiles away -- safe mode is on! \
                 (! to turn it off, ' to ignore monster{whitelist})"
            ));
        }
        true
    }

    /// DEFAULTMODE `ignore_enemy` (`'`): in STOP, ignore
    /// the spotted creatures and resume (handle_action
    /// .cpp). Outside STOP it does nothing (CDDA).
    fn ignore_enemy_key(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        if self.safemode.enabled && self.safemode.stop {
            for (id, _, _) in self.safemode_seen(reg) {
                self.safemode.ignored.insert(id);
            }
            self.safemode.stop = false;
            self.safemode.mostseen = 0;
            self.log("Ignoring enemy!".to_string());
        }
        self.ui_flush(reg)
    }

    /// DEFAULTMODE `whitelist_enemy` (`~`): in STOP with
    /// rules defined, add a character whitelist rule for
    /// the spotted creature (attitude Any) and resume;
    /// otherwise open the safemode manager
    /// (handle_action.cpp).
    fn whitelist_enemy_key(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        if self.safemode.enabled
            && self.safemode.stop
            && !self.safemode.empty()
            && !self.safemode.last_whitelist.is_empty()
        {
            let name = self.safemode.last_whitelist.clone();
            let mut rule = crate::managers::SafemodeRule::new(&name);
            rule.whitelist = true;
            rule.attitude = crate::managers::Attitude::Any;
            rule.proximity = 0;
            self.safemode.character.push(rule);
            self.safemode.stop = false;
            self.safemode.mostseen = 0;
            self.log(format!("Creature whitelisted: {name}"));
            return self.ui_flush(reg);
        }
        self.open_manager(reg, crate::ui::ManagerKind::Safemode)
    }

    /// Auto-notes evaluation after each turn flush
    /// (overmap.cpp add_extra_note, bounded): visible
    /// tiles are scanned for the declared detectable
    /// categories; sighting marks the category discovered
    /// (even with options off), and with AUTO_NOTES +
    /// AUTO_NOTES_MAP_EXTRAS on and the category enabled
    /// (character scope), the overmap note is written
    /// once per category per omt cell. An existing note
    /// on the cell is never overwritten (CDDA).
    pub(crate) fn evaluate_autonotes(&mut self, reg: &DefRegistry) {
        let Some(player) = self.player_pos() else {
            return;
        };
        // Detect per category: first visible matching
        // tile's omt cell (grove needs a stand of trees).
        let mut found: Vec<(&'static crate::managers::AutoNoteCategory, [i32; 3])> =
            Vec::new();
        let mut tree_cells: std::collections::HashMap<[i32; 3], usize> =
            std::collections::HashMap::new();
        for &pos in self.visible_tiles().iter() {
            if pos[2] != player[2] {
                continue;
            }
            let omt = crate::overmap::omt_of(pos);
            let terrain = self
                .terrain_at(pos)
                .and_then(|id| reg.string_of(Kind::Terrain, id))
                .unwrap_or("");
            let cat_id = match terrain {
                "t_water_sh" | "t_water_dp" => Some("mx_pond"),
                "t_shrub" => Some("mx_shrubbery"),
                "t_clay" => Some("mx_clay_deposit"),
                "t_sand" => Some("mx_sand_patch"),
                "t_tree" | "t_tree_young" => {
                    *tree_cells.entry(omt).or_insert(0) += 1;
                    None
                }
                _ => None,
            };
            if let Some(id) = cat_id {
                if let Some(cat) = crate::managers::AUTONOTE_CATEGORIES
                    .iter()
                    .find(|c| c.id == id)
                {
                    if !found.iter().any(|(c, o)| c.id == id && *o == omt) {
                        found.push((cat, omt));
                    }
                }
            }
            if self.burned.contains(&pos) {
                if let Some(cat) = crate::managers::AUTONOTE_CATEGORIES
                    .iter()
                    .find(|c| c.id == "mx_burned_ground")
                {
                    if !found.iter().any(|(c, o)| c.id == cat.id && *o == omt) {
                        found.push((cat, omt));
                    }
                }
            }
            // Spent casings on the ground.
            let has_casing = self.tile_stacks(pos).iter().any(|&(id, _)| {
                reg.string_of(Kind::Item, id)
                    .is_some_and(|sid| sid.ends_with("_casing"))
            });
            if has_casing {
                if let Some(cat) = crate::managers::AUTONOTE_CATEGORIES
                    .iter()
                    .find(|c| c.id == "mx_casings")
                {
                    if !found.iter().any(|(c, o)| c.id == cat.id && *o == omt) {
                        found.push((cat, omt));
                    }
                }
            }
        }
        for (omt, count) in tree_cells {
            if count >= 4 {
                if let Some(cat) = crate::managers::AUTONOTE_CATEGORIES
                    .iter()
                    .find(|c| c.id == "mx_grove")
                {
                    found.push((cat, omt));
                }
            }
        }
        for (cat, omt) in found {
            self.autonotes.discovered.insert(cat.id);
            if !self.autonotes.master_enabled
                || !self.autonotes.map_extras_enabled
                || !self
                    .autonotes
                    .enabled(crate::managers::RuleScope::Character, cat.id)
                || self.autonotes.noted.contains(&(omt, cat.id))
                || self.overmap.notes.contains_key(&omt)
            {
                continue;
            }
            let text = self.autonotes.note_text(cat);
            self.overmap.notes.insert(
                omt,
                crate::overmap::OvermapNote {
                    text,
                    danger_radius: None,
                },
            );
            self.autonotes.noted.insert((omt, cat.id));
        }
    }

    // -----------------------------------------------------
    // Classic-menus slice 11: NPC chat / dialogue / trade /
    // examine-NPC menu. Centralized execute_* dispatchers;
    // topic construction is the bounded common_chat set
    // (npc.rs module docs declare the bounds).
    // -----------------------------------------------------

    fn open_chat(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        self.ui.open(UiState::ChatMenu, self.player_pos());
        self.ui_flush(reg)
    }

    fn execute_chat_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::ChatAction,
    ) -> Vec<MessageT> {
        use crate::npc::{ChatKind, OrderKind};
        match action {
            crate::ui::ChatAction::Cancel => {
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.ui_flush(reg)
            }
            crate::ui::ChatAction::Text(kind, text) => {
                if text.is_empty() {
                    return self.ui_flush(reg);
                }
                match kind {
                    ChatKind::Emote => self.log(format!("You {text}")),
                    _ => self.log(format!("You yell: {text}")),
                }
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.flush_turn(reg)
            }
            crate::ui::ChatAction::Choose(idx) => {
                let entries = self.chat_entries();
                let Some(entry) = entries.get(idx) else {
                    return self.ui_flush(reg);
                };
                match entry.kind {
                    ChatKind::Talk => {
                        let talkable = self.talkable_npcs();
                        if talkable.len() == 1 {
                            self.start_dialogue(reg, talkable[0], true)
                        } else if talkable.len() > 1 {
                            self.chat_select = talkable;
                            self.ui.open(UiState::ChatSelect, self.player_pos());
                            self.ui_flush(reg)
                        } else {
                            self.ui_flush(reg)
                        }
                    }
                    ChatKind::Yell => {
                        self.log("You yell loudly.");
                        self.ui.open(UiState::Gameplay, self.player_pos());
                        self.flush_turn(reg)
                    }
                    kind @ (ChatKind::YellSentence | ChatKind::Emote) => {
                        self.ui.chat_begin_text(kind);
                        self.ui_flush(reg)
                    }
                    ChatKind::Order(order) => {
                        let positions: std::collections::HashMap<u64, [i32; 3]> = self
                            .npcs
                            .npcs
                            .iter()
                            .filter_map(|n| {
                                self.entity_pos(n.entity_id)
                                    .map(|pos| (n.entity_id, pos))
                            })
                            .collect();
                        for npc in &mut self.npcs.npcs {
                            if !npc.is_ally() {
                                continue;
                            }
                            match order {
                                OrderKind::Guard if npc.is_following() => {
                                    npc.attitude = crate::npc::NpcAttitude::Guard;
                                    if let Some(pos) = positions.get(&npc.entity_id) {
                                        npc.home_pos = *pos;
                                    }
                                }
                                OrderKind::Follow
                                    if npc.attitude
                                        == crate::npc::NpcAttitude::Guard =>
                                {
                                    npc.attitude = crate::npc::NpcAttitude::Follow;
                                }
                                _ => {}
                            }
                        }
                        self.log(match order {
                            OrderKind::Guard => {
                                "You tell your followers to guard this position."
                            }
                            _ => "You tell your guards to follow you.",
                        });
                        self.ui.open(UiState::Gameplay, self.player_pos());
                        self.flush_turn(reg)
                    }
                }
            }
        }
    }

    fn execute_chat_select_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::ChatSelectAction,
    ) -> Vec<MessageT> {
        match action {
            crate::ui::ChatSelectAction::Cancel => {
                self.ui.open(UiState::ChatMenu, self.player_pos());
                self.ui_flush(reg)
            }
            crate::ui::ChatSelectAction::Choose(idx) => {
                match self.chat_select.get(idx).copied() {
                    Some(id) => self.start_dialogue(reg, id, true),
                    None => self.ui_flush(reg),
                }
            }
        }
    }

    fn start_dialogue(
        &mut self,
        reg: &DefRegistry,
        npc_id: u64,
        chat_turn: bool,
    ) -> Vec<MessageT> {
        let Some(npc) = self.npcs.get(npc_id) else {
            return self.ui_flush(reg);
        };
        let (topic, _) = crate::npc::greeting(npc);
        self.dialogue = Some(crate::npc::DialogueSession {
            npc_id,
            stack: Vec::new(),
            line: String::new(),
            responses: Vec::new(),
        });
        self.dialogue_chat_turn = chat_turn;
        self.ui.open(UiState::Dialogue, self.player_pos());
        self.set_dialogue_topic(reg, topic, true);
        self.ui_flush(reg)
    }

    /// Push/replace the current topic and seed its line
    /// into the history (dialogue_win history shape).
    fn set_dialogue_topic(&mut self, reg: &DefRegistry, topic: &str, push: bool) {
        let Some(session) = &self.dialogue else {
            return;
        };
        let npc_id = session.npc_id;
        let Some(npc) = self.npcs.get(npc_id).cloned() else {
            return;
        };
        let topic = if topic == "TALK_GREETING" {
            crate::npc::greeting(&npc).0.to_string()
        } else {
            topic.to_string()
        };
        let (line, responses) = self.dialogue_topic(reg, &npc, &topic);
        if let Some(session) = &mut self.dialogue {
            if push {
                session.stack.push(topic);
            } else if let Some(top) = session.stack.last_mut() {
                *top = topic;
            } else {
                session.stack.push(topic);
            }
            session.line = line.clone();
            session.responses = responses;
        }
        self.ui.dialogue_push_history(&npc.name, &line);
    }

    fn end_dialogue(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        self.dialogue = None;
        self.trade_npc = None;
        self.ui.open(UiState::Gameplay, self.player_pos());
        if self.dialogue_chat_turn {
            self.dialogue_chat_turn = false;
            self.flush_turn(reg)
        } else {
            self.ui_flush(reg)
        }
    }

    fn execute_dialogue_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::DialogueAction,
    ) -> Vec<MessageT> {
        use crate::ui::DialogueAction as A;
        let Some(session) = &self.dialogue else {
            return self.ui_flush(reg);
        };
        let npc_id = session.npc_id;
        match action {
            A::Side(key) => {
                let topic = match key {
                    'L' => "TALK_LOOK_AT",
                    'S' => "TALK_SIZE_UP",
                    'A' => "TALK_ASSESS_PERSON",
                    'Y' => {
                        self.log("You yell.");
                        "TALK_SHOUT"
                    }
                    _ => "TALK_OPINION",
                };
                self.set_dialogue_topic(reg, topic, true);
                self.ui_flush(reg)
            }
            A::Quit => {
                // dialogue::opt QUIT: the best quit response
                // (single, or no-trial/no-effect TALK_DONE).
                let responses = session.responses.clone();
                let idx = responses.iter().position(|r| {
                    r.next_topic == "TALK_DONE"
                        && r.trial.is_none()
                        && r.effect == crate::npc::DialogueEffect::None
                });
                match idx {
                    Some(i) => self.choose_dialogue_response(reg, npc_id, i),
                    // Bounded deviation from
                    // get_best_quit_response's single-response
                    // rule: the bounded topics' single
                    // responses loop back to a greeting, so
                    // QUIT ends the conversation directly
                    // (declared, npc.rs).
                    None => {
                        self.ui.dialogue_push_history("You", "Bye.");
                        self.end_dialogue(reg)
                    }
                }
            }
            A::Choose(idx) => self.choose_dialogue_response(reg, npc_id, idx),
        }
    }

    fn choose_dialogue_response(
        &mut self,
        reg: &DefRegistry,
        npc_id: u64,
        idx: usize,
    ) -> Vec<MessageT> {
        let Some(response) = self
            .dialogue
            .as_ref()
            .and_then(|s| s.responses.get(idx).cloned())
        else {
            return Vec::new();
        };
        self.ui.dialogue_push_history("You", &response.text);
        // Trial roll (seeded world RNG): rng(0,99) < chance.
        if let Some(trial) = &response.trial {
            let chance = self
                .npcs
                .get(npc_id)
                .map(|npc| {
                    trial.chance(
                        npc,
                        self.player_stats.strength,
                        self.player_stats.intelligence,
                        self.player_stats.perception,
                        self.player_skill("speech"),
                    )
                })
                .unwrap_or(0);
            if (self.rng.below(100) as i32) >= chance {
                // Failure: fail opinion/effect/topic.
                if let Some(npc) = self.npcs.get_mut(npc_id) {
                    npc.opinion.add(trial.fail_opinion);
                }
                self.apply_dialogue_effect(reg, npc_id, trial.fail_effect);
                if trial.fail_topic == "TALK_DONE" {
                    let name = self
                        .npcs
                        .get(npc_id)
                        .map(|n| n.name.clone())
                        .unwrap_or_default();
                    self.ui.dialogue_push_history(&name, trial.fail_line);
                    return self.end_dialogue(reg);
                }
                self.set_dialogue_topic(reg, trial.fail_topic, false);
                return self.ui_flush(reg);
            }
        }
        if let Some(npc) = self.npcs.get_mut(npc_id) {
            npc.opinion.add(response.opinion);
        }
        let effect = response.effect;
        self.apply_dialogue_effect(reg, npc_id, effect);
        match response.next_topic {
            "TALK_DONE" => {
                if effect == crate::npc::DialogueEffect::StartTrade {
                    self.open_trade(reg, npc_id)
                } else {
                    self.end_dialogue(reg)
                }
            }
            "TALK_NONE" => {
                // Pop to the previous topic (or greeting).
                let prev = self.dialogue.as_mut().and_then(|s| {
                    s.stack.pop();
                    s.stack.last().cloned()
                });
                match prev {
                    Some(topic) => {
                        self.set_dialogue_topic(reg, &topic, false);
                        self.ui_flush(reg)
                    }
                    None => {
                        self.set_dialogue_topic(reg, "TALK_GREETING", true);
                        self.ui_flush(reg)
                    }
                }
            }
            topic => {
                self.set_dialogue_topic(reg, topic, true);
                self.ui_flush(reg)
            }
        }
    }

    /// The one dialogue-effect dispatcher (bounded
    /// talk_effect subset).
    fn apply_dialogue_effect(
        &mut self,
        reg: &DefRegistry,
        npc_id: u64,
        effect: crate::npc::DialogueEffect,
    ) {
        use crate::npc::{DialogueEffect as E, NpcAttitude};
        let Some(npc) = self.npcs.get(npc_id).cloned() else {
            return;
        };
        match effect {
            E::None | E::StartTrade => {}
            E::Follow => {
                let old_faction = npc.faction.clone();
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.faction = "your_followers".to_string();
                    n.attitude = NpcAttitude::Follow;
                }
                self.set_faction_known(&old_faction, true);
                self.log(format!("{} begins to follow you.", npc.name));
            }
            E::DenyFollow => {
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.asked_to_follow_until = self.game_turn + 21_600;
                }
            }
            E::AssignGuard => {
                let pos = self.entity_pos(npc_id);
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.attitude = NpcAttitude::Guard;
                    if let Some(pos) = pos {
                        n.home_pos = pos;
                    }
                }
                self.log(format!("{} will guard this position.", npc.name));
            }
            E::StopGuard => {
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.attitude = NpcAttitude::Follow;
                }
                self.log(format!("{} begins to follow you.", npc.name));
            }
            E::Leave => {
                let faction = if npc.original_faction == "your_followers" {
                    "no_faction".to_string()
                } else {
                    npc.original_faction.clone()
                };
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.faction = faction;
                    n.attitude = NpcAttitude::Null;
                }
                self.log(format!("{} leaves your party.", npc.name));
            }
            E::AssignMission => {
                if let Some(offer) = &npc.mission_offer {
                    let item_name = Self::item_display_name(
                        reg,
                        reg.id_of(Kind::Item, &offer.item),
                    );
                    let reward = if offer.reward_item.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "{} x {}",
                            offer.reward_count,
                            Self::item_display_name(
                                reg,
                                reg.id_of(Kind::Item, &offer.reward_item),
                            )
                        )
                    };
                    let id = self.add_mission(crate::missions::MissionSpec {
                        type_id: "MISSION_FIND_ITEM".to_string(),
                        name: offer.name.clone(),
                        description: offer.description.clone(),
                        origin: npc.name.clone(),
                        faction: npc.faction.clone(),
                        target: format!("Bring {} x {item_name} to {}", offer.count, npc.name),
                        reward,
                        status: None,
                        deadline_turn: None,
                    });
                    if let Some(n) = self.npcs.get_mut(npc_id) {
                        n.assigned_mission = Some(id);
                    }
                    self.set_faction_known(&npc.faction, true);
                    self.adjust_faction_opinion(&npc.faction, 1, 0, 1);
                }
            }
            E::MissionSuccess => {
                if let (Some(offer), Some(mission_id)) =
                    (&npc.mission_offer, npc.assigned_mission)
                {
                    let item_id = reg.id_of(Kind::Item, &offer.item);
                    for _ in 0..offer.count {
                        self.carried_remove_one(item_id);
                    }
                    self.complete_mission(mission_id);
                    if !offer.reward_item.is_empty() {
                        let reward_id = reg.id_of(Kind::Item, &offer.reward_item);
                        for _ in 0..offer.reward_count {
                            self.carried_add(reward_id);
                        }
                    }
                    if let Some(n) = self.npcs.get_mut(npc_id) {
                        n.assigned_mission = None;
                        n.mission_offer = None;
                    }
                    self.set_faction_known(&npc.faction, true);
                    self.adjust_faction_opinion(&npc.faction, 5, 2, 2);
                }
            }
            E::Flee => {
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.attitude = NpcAttitude::Flee;
                }
            }
            E::Hostile => {
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.attitude = NpcAttitude::Hostile;
                    n.opinion.anger += 5;
                }
            }
            E::StrangerNeutral => {
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    n.attitude = NpcAttitude::Null;
                }
            }
        }
    }

    fn open_trade(&mut self, reg: &DefRegistry, npc_id: u64) -> Vec<MessageT> {
        self.dialogue = None;
        self.trade_npc = Some(npc_id);
        self.ui.open(UiState::Trade, self.player_pos());
        self.ui_flush(reg)
    }

    fn execute_trade_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::TradeAction,
    ) -> Vec<MessageT> {
        use crate::ui::TradeAction as A;
        let Some(npc_id) = self.trade_npc else {
            return self.ui_flush(reg);
        };
        match action {
            A::Cancel => self.end_dialogue(reg),
            A::Confirm => {
                let view = self.ui_view(reg);
                let balance = self.ui.trade_balance(&view);
                let Some(npc) = self.npcs.get(npc_id).cloned() else {
                    return self.end_dialogue(reg);
                };
                // npc_will_accept_trade: ally exchange, or
                // balance + max_credit_extended >= 0.
                if !npc.exchanges_freely()
                    && balance + npc.max_credit_extended() < 0
                {
                    let credit = npc.max_credit_extended();
                    let notice = if credit <= 0 {
                        "You'll need to offer me more than that.".to_string()
                    } else {
                        format!(
                            "Sorry, I'm only willing to extend you {} in credit.",
                            money_str(credit)
                        )
                    };
                    self.ui.set_trade_notice(notice);
                    return self.ui_flush(reg);
                }
                if !self.ui.trade_confirming() {
                    // query_yn "Looks like a deal! …" — the
                    // Ui holds the prompt; y re-enters here.
                    self.ui.set_trade_confirm(true);
                    return self.ui_flush(reg);
                }
                self.ui.set_trade_confirm(false);
                // Execute the transfer both ways.
                let marks = self.ui.trade_marks();
                let npc_items: Vec<(u32, u16)> = npc.items.clone();
                let player_items: Vec<(u32, u16)> = self.carried_items().to_vec();
                let mut given_value: i64 = 0;
                for (i, &(id, _)) in player_items.iter().enumerate() {
                    let n = marks[1].get(i).copied().unwrap_or(0);
                    for _ in 0..n {
                        if self.carried_remove_one(id) {
                            given_value +=
                                self.trading_price_cents(reg, &npc, id, false);
                            if let Some(npc_mut) = self.npcs.get_mut(npc_id) {
                                npc_mut.add_item(id, 1);
                            }
                        }
                    }
                }
                for (i, &(id, _)) in npc_items.iter().enumerate() {
                    let n = marks[0].get(i).copied().unwrap_or(0);
                    let mut moved = 0;
                    if let Some(npc_mut) = self.npcs.get_mut(npc_id) {
                        if npc_mut.remove_item(id, n) {
                            moved = n;
                        }
                    }
                    for _ in 0..moved {
                        self.carried_add(id);
                    }
                }
                if let Some(n) = self.npcs.get_mut(npc_id) {
                    // Owed = the balance, capped at what the
                    // NPC is willing to owe (bounded; CDDA
                    // queries instead — declared).
                    n.opinion.owed =
                        balance.min(n.max_willing_to_owe()).max(-1_000_000) as i32;
                    n.opinion.sold += given_value as i32;
                    if given_value > 0 || marks[0].iter().any(|&m| m > 0) {
                        n.opinion.trust += 1;
                        n.opinion.value += 1;
                    }
                }
                self.set_faction_known(&npc.faction, true);
                self.adjust_faction_opinion(&npc.faction, 1, 0, 1);
                self.log(format!("You trade with {}.", npc.name));
                self.end_dialogue(reg)
            }
        }
    }

    fn execute_npc_menu_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::NpcMenuAction,
    ) -> Vec<MessageT> {
        use crate::ui::NpcMenuAction as A;
        let Some(npc_id) = self.npc_menu_target else {
            return self.ui_flush(reg);
        };
        match action {
            A::Cancel => {
                self.npc_menu_target = None;
                self.ui.open(UiState::Gameplay, self.player_pos());
                self.ui_flush(reg)
            }
            A::Choose(idx) => {
                let Some(view) = self.npc_menu_view() else {
                    return self.ui_flush(reg);
                };
                let Some((key, _, enabled)) = view.entries.get(idx).map(|(k, _, e)| (*k, (), *e)) else {
                    return self.ui_flush(reg);
                };
                if !enabled {
                    let name = view.name.clone();
                    self.ui.set_npc_menu_detail(vec![format!(
                        "{name} won't do that."
                    )]);
                    return self.ui_flush(reg);
                }
                match key {
                    't' => {
                        self.npc_menu_target = None;
                        self.start_dialogue(reg, npc_id, false)
                    }
                    'b' => {
                        self.npc_menu_target = None;
                        self.dialogue_chat_turn = false;
                        self.open_trade(reg, npc_id)
                    }
                    'e' | 'w' => {
                        let lines = self.npc_detail_lines(reg, npc_id, key == 'w');
                        self.ui.set_npc_menu_detail(lines);
                        self.ui_flush(reg)
                    }
                    's' => {
                        // Swap positions (npc_menu; moves
                        // -200 upstream = two turns, bounded).
                        let (Some(player), Some(npc_pos)) =
                            (self.player_pos(), self.entity_pos(npc_id))
                        else {
                            return self.ui_flush(reg);
                        };
                        let name = self.entity_display_name(reg, npc_id);
                        self.set_entity_pos(npc_id, player);
                        self.set_player_pos(npc_pos);
                        self.log(format!("You swap places with {name}."));
                        self.npc_menu_target = None;
                        self.ui.open(UiState::Gameplay, self.player_pos());
                        let mut out = self.flush_turn(reg);
                        out.extend(self.flush_turn(reg));
                        out
                    }
                    'p' => {
                        // Push away: opinion cost, step away
                        // from the player if a tile allows.
                        let (Some(player), Some(npc_pos)) =
                            (self.player_pos(), self.entity_pos(npc_id))
                        else {
                            return self.ui_flush(reg);
                        };
                        if let Some(n) = self.npcs.get_mut(npc_id) {
                            n.opinion.anger += 3;
                            n.opinion.trust -= 3;
                            n.opinion.value -= 1;
                        }
                        let dx = (npc_pos[0] - player[0]).signum();
                        let dy = (npc_pos[1] - player[1]).signum();
                        let dst = [npc_pos[0] + dx, npc_pos[1] + dy, npc_pos[2]];
                        if self.passable(reg, dst)
                            && self.creature_id_at(dst).is_none()
                        {
                            self.set_entity_pos(npc_id, dst);
                        }
                        let name = self.entity_display_name(reg, npc_id);
                        self.log(format!("You push {name} away."));
                        self.ui_flush(reg)
                    }
                    'a' => {
                        let name = self.entity_display_name(reg, npc_id);
                        let killed =
                            self.damage_entity(reg, npc_id, PLAYER_MELEE_DAMAGE);
                        self.log_player_hit(&name, PLAYER_MELEE_DAMAGE, killed);
                        if !killed {
                            if let Some(n) = self.npcs.get_mut(npc_id) {
                                n.opinion.anger += 5;
                                n.opinion.trust -= 5;
                                n.attitude = crate::npc::NpcAttitude::Hostile;
                            }
                        }
                        self.npc_menu_target = None;
                        self.ui.open(UiState::Gameplay, self.player_pos());
                        self.flush_turn(reg)
                    }
                    _ => self.ui_flush(reg),
                }
            }
        }
    }

    /// Examine status / wounds detail (bounded honest
    /// state: name, faction, attitude, opinion, HP).
    fn npc_detail_lines(
        &self,
        _reg: &DefRegistry,
        npc_id: u64,
        wounds: bool,
    ) -> Vec<String> {
        let Some(npc) = self.npcs.get(npc_id) else {
            return Vec::new();
        };
        let hp_frac = self
            .entities
            .iter()
            .find(|e| e.id == npc_id)
            .map_or(255, |e| e.hp_frac);
        let mut lines = vec![
            npc.name.clone(),
            format!("Faction: {}", self.faction_display_name(&npc.faction)),
            format!("Attitude: {}", npc.attitude.label()),
        ];
        if wounds {
            lines.push(format!(
                "Health: {}%",
                (hp_frac as i32 * 100 + 127) / 255
            ));
        }
        lines.extend(
            npc.opinion
                .opinion_text()
                .lines()
                .map(|l| l.to_string()),
        );
        lines
    }

    /// The bounded dialogue topic set: (NPC line,
    /// responses) for a topic id, over live NPC/world
    /// state. Lines/response texts are the common_chat
    /// JSON's, verbatim where the bounded set keeps them.
    fn dialogue_topic(
        &self,
        reg: &DefRegistry,
        npc: &crate::npc::Npc,
        topic: &str,
    ) -> (String, Vec<crate::npc::DialogueResponse>) {
        use crate::npc::{
            DialogueEffect as E, DialogueResponse as R, NpcOpinion, Trial, TrialKind,
        };
        let op = |trust, fear, value, anger| NpcOpinion {
            trust,
            fear,
            value,
            anger,
            owed: 0,
            sold: 0,
        };
        let bye = || R::new("Bye.", "TALK_DONE");
        let okay = || R::new("Okay.", "TALK_NONE");
        let trade = || {
            R::new("Care to trade?", "TALK_DONE").effect(E::StartTrade)
        };
        let mission_entry = |npc: &crate::npc::Npc| -> R {
            if npc.assigned_mission.is_some() {
                R::new("About that job…", "TALK_MISSION_INQUIRE")
            } else {
                R::new("Can I do anything for you?", "TALK_MISSION_LIST")
            }
        };
        match topic {
            "TALK_STRANGER_FRIENDLY" | "TALK_STRANGER_NEUTRAL" => {
                let line = if topic.ends_with("FRIENDLY") {
                    "Hey there."
                } else {
                    "Hello there."
                };
                let mut responses = vec![R::new(
                    "Another survivor! We should travel together.",
                    "TALK_SUGGEST_FOLLOW",
                )];
                if npc.assigned_mission.is_some() {
                    responses.push(mission_entry(npc));
                }
                responses.push(R::new("What are you doing?", "TALK_DESCRIBE_MISSION"));
                if npc.assigned_mission.is_none() {
                    responses.push(mission_entry(npc));
                }
                responses.push(trade());
                responses.push(bye());
                (line.to_string(), responses)
            }
            "TALK_STRANGER_WARY" | "TALK_STRANGER_SCARED" => {
                let line = if topic.ends_with("SCARED") {
                    "Keep your distance!"
                } else {
                    "Okay, no sudden movements…"
                };
                (
                    line.to_string(),
                    vec![
                        R::new(
                            "Don't worry, I'm not going to hurt you.",
                            "TALK_STRANGER_NEUTRAL",
                        )
                        .opinion(op(1, -1, 0, 0))
                        .trial(Trial {
                            kind: TrialKind::Persuade,
                            difficulty: 50,
                            mods: &[],
                            fail_topic: "TALK_STRANGER_SCARED",
                            fail_line: "Stay back!",
                            fail_effect: E::Flee,
                            fail_opinion: op(-1, 2, 0, 1),
                        }),
                        R::new("What are you doing?", "TALK_DESCRIBE_MISSION"),
                        bye(),
                    ],
                )
            }
            "TALK_STRANGER_AGGRESSIVE" => (
                "This is my territory.".to_string(),
                vec![
                    R::new("Back off. I'm not looking for trouble.", "TALK_STRANGER_NEUTRAL")
                        .opinion(op(0, 1, 0, -1))
                        .trial(Trial {
                            kind: TrialKind::Intimidate,
                            difficulty: 30,
                            mods: &[],
                            fail_topic: "TALK_DONE",
                            fail_line: "Then you'll die here!",
                            fail_effect: E::Hostile,
                            fail_opinion: op(0, 0, 0, 3),
                        }),
                    bye(),
                ],
            ),
            "TALK_FRIEND" => (
                "What is it, friend?".to_string(),
                vec![
                    R::new("I have orders for you.", "TALK_ALLY_ORDERS"),
                    R::new("Let's trade items.", "TALK_DONE").effect(E::StartTrade),
                    mission_entry(npc),
                    R::new("We should part ways.", "TALK_LEAVE"),
                    bye(),
                ],
            ),
            "TALK_FRIEND_GUARD" => (
                "I'm on watch.".to_string(),
                vec![
                    R::new("I need you to come with me.", "TALK_FRIEND")
                        .effect(E::StopGuard),
                    R::new("Let's talk.", "TALK_FRIEND"),
                    R::new("Let's trade items.", "TALK_DONE").effect(E::StartTrade),
                    bye(),
                ],
            ),
            "TALK_SUGGEST_FOLLOW" => {
                if self.game_turn < npc.asked_to_follow_until {
                    return (
                        "You asked me that recently. The answer is still no."
                            .to_string(),
                        vec![okay()],
                    );
                }
                let deny = |difficulty| Trial {
                    kind: TrialKind::Persuade,
                    difficulty,
                    mods: &[],
                    fail_topic: "TALK_DENY_FOLLOW",
                    fail_line: "No, I don't think so.",
                    fail_effect: E::DenyFollow,
                    fail_opinion: op(0, 0, -1, 1),
                };
                let mut safe = deny(20);
                safe.mods = &[("FEAR", 8), ("VALUE", 2), ("TRUST", 2), ("BRAVERY", -2)];
                let mut keep = deny(0);
                keep.mods = &[
                    ("ALTRUISM", 6),
                    ("POS_FEAR", -6),
                    ("BRAVERY", 2),
                    ("ANGER", -6),
                    ("VALUE", 2),
                ];
                (
                    "Why should I travel with you?".to_string(),
                    vec![
                        R::new("I can keep you safe.", "TALK_AGREE_FOLLOW")
                            .effect(E::Follow)
                            .opinion(op(1, 0, 1, 0))
                            .trial(safe),
                        R::new("You can keep me safe.", "TALK_AGREE_FOLLOW")
                            .effect(E::Follow)
                            .opinion(op(0, 0, -1, 0))
                            .trial(keep),
                        R::new("Never mind.", "TALK_NONE"),
                    ],
                )
            }
            "TALK_AGREE_FOLLOW" => (
                "Alright, I'll travel with you.".to_string(),
                vec![R::new("Great!", "TALK_FRIEND")],
            ),
            "TALK_DENY_FOLLOW" => ("No, I don't think so.".to_string(), vec![okay()]),
            "TALK_DESCRIBE_MISSION" => {
                let line = if npc.is_ally() {
                    "I'm travelling with you."
                } else if npc.mission_offer.is_some() {
                    "I'm looking for someone to help me with a job."
                } else {
                    "Just trying to survive, same as you."
                };
                (line.to_string(), vec![okay()])
            }
            "TALK_MISSION_LIST" => {
                if npc.assigned_mission.is_some() {
                    (
                        "You're already working on a job for me.".to_string(),
                        vec![
                            R::new("About that job…", "TALK_MISSION_INQUIRE"),
                            R::new("Never mind.", "TALK_NONE"),
                        ],
                    )
                } else if npc.mission_offer.is_some() {
                    (
                        "I have a job for you. Want to hear about it?".to_string(),
                        vec![
                            R::new("Sure, what is it?", "TALK_MISSION_OFFER"),
                            R::new("Not interested.", "TALK_NONE"),
                        ],
                    )
                } else {
                    ("I don't have any jobs for you.".to_string(), vec![okay()])
                }
            }
            "TALK_MISSION_OFFER" => {
                let Some(offer) = &npc.mission_offer else {
                    return ("I don't have any jobs for you.".to_string(), vec![okay()]);
                };
                (
                    format!("{}: {}", offer.name, offer.description),
                    vec![
                        R::new("I'll do it!", "TALK_MISSION_ACCEPTED")
                            .effect(E::AssignMission)
                            .opinion(op(1, 0, 1, 0)),
                        R::new("Not interested.", "TALK_NONE"),
                    ],
                )
            }
            "TALK_MISSION_ACCEPTED" => {
                let line = match &npc.mission_offer {
                    Some(offer) => format!(
                        "Great. Bring me {} x {}.",
                        offer.count,
                        Self::item_display_name(reg, reg.id_of(Kind::Item, &offer.item))
                    ),
                    None => "Great.".to_string(),
                };
                (
                    line,
                    vec![R::new("I'll be back soon!", "TALK_GREETING")],
                )
            }
            "TALK_MISSION_INQUIRE" => {
                let done = npc.mission_offer.as_ref().is_some_and(|offer| {
                    let id = reg.id_of(Kind::Item, &offer.item);
                    self.carried_items()
                        .iter()
                        .find(|&&(i, _)| i == id)
                        .map_or(0, |&(_, n)| n)
                        >= offer.count
                });
                if done {
                    (
                        "Did you get it?".to_string(),
                        vec![
                            R::new("Yup! Here it is!", "TALK_MISSION_SUCCESS")
                                .effect(E::MissionSuccess)
                                .opinion(op(2, 0, 2, -1)),
                            R::new("Not yet.", "TALK_NONE"),
                        ],
                    )
                } else {
                    (
                        "Have you found it yet?".to_string(),
                        vec![R::new("Not yet.", "TALK_NONE")],
                    )
                }
            }
            "TALK_MISSION_SUCCESS" => (
                "Thanks! Here's your reward.".to_string(),
                vec![R::new("You're welcome.", "TALK_GREETING")],
            ),
            "TALK_ALLY_ORDERS" => (
                "What are your orders?".to_string(),
                vec![
                    R::new("Guard this position.", "TALK_FRIEND_GUARD")
                        .effect(E::AssignGuard),
                    R::new("Follow me.", "TALK_FRIEND").effect(E::StopGuard),
                    R::new("Never mind.", "TALK_NONE"),
                ],
            ),
            "TALK_LEAVE" => (
                "You're really leaving?".to_string(),
                vec![
                    R::new("Yes, we should part ways.", "TALK_DONE")
                        .effect(E::Leave)
                        .opinion(op(-2, 0, 0, 1)),
                    R::new("No, stay with me.", "TALK_NONE"),
                ],
            ),
            "TALK_LOOK_AT" => (
                format!(
                    "{} of {}. Currently {}.",
                    npc.name,
                    self.faction_display_name(&npc.faction),
                    npc.attitude.label()
                ),
                vec![okay()],
            ),
            "TALK_SIZE_UP" => (
                format!(
                    "Intelligence {}, perception {}, speech {}. {}",
                    npc.intelligence,
                    npc.perception,
                    npc.speech,
                    if npc.is_ally() {
                        "A trusted ally."
                    } else if npc.attitude == crate::npc::NpcAttitude::Hostile {
                        "Hostile."
                    } else {
                        "Not obviously dangerous."
                    }
                ),
                vec![okay()],
            ),
            "TALK_ASSESS_PERSON" => (
                format!(
                    "Bravery {}, altruism {}, aggression {}.",
                    npc.bravery, npc.altruism, npc.aggression
                ),
                vec![okay()],
            ),
            "TALK_OPINION" => (npc.opinion.opinion_text(), vec![okay()]),
            "TALK_SHOUT" => ("You yell.".to_string(), vec![okay()]),
            _ => ("Hello there.".to_string(), vec![bye()]),
        }
    }

    fn execute_mission_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::MissionAction,
    ) -> Vec<MessageT> {
        match action {
            crate::ui::MissionAction::SetObjective { id } => {
                self.missions.set_objective(id);
            }
        }
        self.ui_flush(reg)
    }

    /// Execute one diary action (slice 5): new page /
    /// set text / delete page / export .txt. Not a turn.
    /// Export failure is a log line naming the error,
    /// never a silent no-op.
    fn execute_diary_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::DiaryAction,
    ) -> Vec<MessageT> {
        use crate::ui::DiaryAction;
        match action {
            DiaryAction::NewPage => {
                if self.diary.new_page(self.game_turn).is_some() {
                    self.ui.diary_goto_last_page(self.diary.pages.len());
                } else {
                    self.log("Your diary is full.".to_string());
                }
            }
            DiaryAction::SetPageText { idx, text } => {
                if let Some(page) = self.diary.pages.get_mut(idx) {
                    page.text = text;
                }
            }
            DiaryAction::DeletePage { idx } => {
                self.diary.delete_page(idx);
            }
            DiaryAction::Export => match self.export_diary() {
                Ok(path) => {
                    self.log(format!("Diary exported to {}.", path.display()));
                }
                Err(e) => {
                    self.log(e);
                }
            },
        }
        self.ui_flush(reg)
    }

    // -----------------------------------------------------
    // Classic-menus slice 12: debug / editmap execution.
    // One centralized dispatcher per surface; every
    // implemented catalogue entry executes real bounded
    // state here and nowhere else. Nothing is a turn
    // except ChangeTime's own clock advance. World
    // mutations flush through compose (Delta) + UiFrame
    // via `debug_flush`, never UiFrame alone.
    // -----------------------------------------------------

    fn debug_flush(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let mut msgs = self.compose_flush_pub(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    fn debug_done(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        // CDDA debug() returns to the game after one action.
        self.ui.open(UiState::Gameplay, self.player_pos());
        self.debug_flush(reg)
    }

    fn execute_debug_ui_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::DebugUiAction,
    ) -> Vec<MessageT> {
        use crate::ui::DebugUiAction as D;
        match action {
            D::Entry(a) => self.execute_debug_action(reg, a),
            D::ToggleMode => {
                self.debug.mode = !self.debug.mode;
                self.log(if self.debug.mode { "Debug mode ON!" } else { "Debug mode OFF!" });
                self.ui_flush(reg)
            }
            D::ToggleAllFilters => {
                let all_on = self.debug.filters.iter().all(|f| *f);
                for f in &mut self.debug.filters {
                    *f = !all_on;
                }
                self.ui_flush(reg)
            }
            D::ToggleFilter(i) => {
                if let Some(f) = self.debug.filters.get_mut(i) {
                    *f = !*f;
                }
                self.ui_flush(reg)
            }
            D::Pick(purpose, id) => self.execute_pick_action(reg, purpose, &id),
            D::Text(purpose, text, ret) => self.execute_text_action(reg, purpose, &text, ret),
            D::EditConfirm => self.execute_edit_confirm(reg),
            D::EditFeature(key) => self.execute_edit_feature(reg, key),
        }
    }

    fn execute_debug_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::debug::DebugAction,
    ) -> Vec<MessageT> {
        use crate::debug::{DebugAction as A, PickPurpose as P, TextPurpose as T};
        match action {
            A::CheckGameState => {
                let monsters = self.entities.iter().filter(|e| Some(e.id) != self.player_id && !self.npcs.is_npc(e.id)).count();
                self.log(format!(
                    "Game state: turn {}, {} entities ({} monsters, {} NPCs), {} vehicles, weather {}, debug mode {}.",
                    self.game_turn,
                    self.entities.len(),
                    monsters,
                    self.npcs.npcs.len(),
                    self.vehicles.len(),
                    self.weather.preset,
                    if self.debug.mode { "ON" } else { "OFF" },
                ));
                self.debug_done(reg)
            }
            A::DisplayWeather => {
                self.log(format!("Weather: {} (wind/temperature not modelled).", self.weather.preset));
                self.debug_done(reg)
            }
            A::ShowMutCat => {
                let mut cats: Vec<(String, usize)> = Vec::new();
                for t in &self.player_traits {
                    if let Some(m) = reg.mutation(&t.id) {
                        for c in &m.category {
                            match cats.iter_mut().find(|(name, _)| name == c) {
                                Some(entry) => entry.1 += 1,
                                None => cats.push((c.clone(), 1)),
                            }
                        }
                    }
                }
                if cats.is_empty() {
                    self.log("Mutation categories: none (no traits).");
                } else {
                    for (name, n) in cats {
                        self.log(format!("Mutation category {name}: {n} trait(s)."));
                    }
                }
                self.debug_done(reg)
            }
            A::PrintFactionInfo => {
                let lines: Vec<String> = self
                    .factions
                    .factions
                    .iter()
                    .map(|f| {
                        format!(
                            "Faction {} ({}): likes_u {}, respects_u {}, trusts_u {}, size {}, power {}.",
                            f.name, f.id, f.likes_u, f.respects_u, f.trusts_u, f.size, f.power
                        )
                    })
                    .collect();
                for line in lines {
                    self.log(line);
                }
                self.debug_done(reg)
            }
            A::ShowMsg => {
                self.log("Debug message.");
                self.debug_done(reg)
            }
            A::QuitNoSave => {
                self.ui.open(UiState::MainMenu, self.player_pos());
                self.ui_flush(reg)
            }
            A::WishItem => {
                self.ui.open_pick(P::WishItem, "Spawn an item", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::SpawnMon => {
                self.ui.open_pick(P::SpawnMonster, "Spawn monster", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::SpawnNpc => self.debug_spawn_npc(reg, None),
            A::SpawnNamedNpc => {
                self.ui.open_text(T::NamedNpc, "Spawn named NPC - name?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::Mutate => {
                self.ui.open_pick(P::Trait, "Mutate", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::ChangeSkills => {
                self.ui.open_pick(P::Skill, "Change all skills", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::EditPlayer => {
                self.ui.open_pick(P::EditWho, "Edit player/NPC", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::DamageSelf => {
                self.ui.open_pick(P::DamagePartPick, "Damage self - which part?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::BleedSelf => {
                self.ui.open_pick(P::BleedPartPick, "Bleed self - which part?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::EditMonster => {
                self.ui.open_pick(P::MonsterPick, "Edit monster", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::EditFaction => {
                self.ui.open_pick(P::FactionPick, "Edit faction", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::DeleteVehicle => {
                self.ui.open_pick(P::VehiclePick, "Delete vehicle", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::ShortTeleport => {
                self.ui.open_editmap(self.player_pos(), crate::ui::EditMode::Teleport);
                self.ui_flush(reg)
            }
            A::LongTeleport => {
                self.ui.open(UiState::Overmap, self.player_pos());
                self.ui.set_overmap_debug(crate::ui::OvermapDebugMode::TeleportLong);
                self.log("Teleport - long range: choose a point, Enter teleports.");
                self.ui_flush(reg)
            }
            A::OmTeleport => {
                self.ui.open_pick(P::Direction, "Teleport - adjacent overmap - direction?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::OmTeleportCoordinates => {
                self.ui.open_text(T::Coordinates, "Teleport - coordinates (x,y,z)?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::KillArea => {
                self.ui.open_editmap(self.player_pos(), crate::ui::EditMode::KillArea);
                self.ui_flush(reg)
            }
            A::KillNpcs => {
                let ids: Vec<u64> = self.npcs.npcs.iter().map(|n| n.entity_id).collect();
                let names: Vec<String> = self.npcs.npcs.iter().map(|n| n.name.clone()).collect();
                for (id, name) in ids.iter().zip(names.iter()) {
                    self.log(format!("{name}'s head implodes!"));
                    self.kill_entity(reg, *id);
                }
                if ids.is_empty() {
                    self.log("No NPCs to kill.");
                }
                self.debug_done(reg)
            }
            A::MapEditor => {
                self.ui.open_editmap(self.player_pos(), crate::ui::EditMode::Normal);
                self.ui_flush(reg)
            }
            A::ChangeWeather => {
                self.ui.open_pick(P::Weather, "Change weather", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::KillMons => {
                let ids: Vec<u64> = self
                    .entities
                    .iter()
                    .filter(|e| {
                        Some(e.id) != self.player_id
                            && !self.npcs.is_npc(e.id)
                            && e.sprite_id.as_deref() != Some("mon_generator")
                    })
                    .map(|e| e.id)
                    .collect();
                for id in &ids {
                    self.kill_entity(reg, *id);
                }
                self.log(format!("Killed {} monster(s).", ids.len()));
                self.debug_done(reg)
            }
            A::ChangeTime => {
                self.ui.open_pick(P::TimeAdvance, "Change time", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            A::OmEditor => {
                self.ui.open(UiState::Overmap, self.player_pos());
                self.ui.set_overmap_debug(crate::ui::OvermapDebugMode::Editor);
                self.log("Overmap editor: r reveal map, d teleport to cursor, Esc close.");
                self.ui_flush(reg)
            }
            A::QuickSetup => {
                // CDDA do_debug_quick_setup, bounded: mode
                // on + filters cleared, normalize, skills
                // 10, reveal. Setup mutations / debug
                // backpack / worn clearing are declared
                // omissions (debug.rs).
                if !self.debug.mode {
                    self.debug.mode = true;
                    self.log("Debug mode ON!");
                }
                for f in &mut self.debug.filters {
                    *f = false;
                }
                self.debug_normalize_body(reg);
                let skills: Vec<String> = reg.skills().iter().map(|s| s.id.clone()).collect();
                for skill in skills {
                    self.set_player_skill(&skill, 10);
                }
                self.debug_reveal_map();
                self.log("Quick setup done (bounded: no setup mutations/backpack in the sim).");
                self.debug_done(reg)
            }
            A::NormalizeBody => {
                self.debug_normalize_body(reg);
                self.log("Body normalized.");
                self.debug_done(reg)
            }
            A::InstallAllBionics => {
                let ids: Vec<String> = reg.bionics().iter().map(|b| b.id.clone()).collect();
                let n = ids.len();
                for id in ids {
                    self.add_player_bionic(&id);
                }
                self.log(format!("Installed all {n} bionics (bounded power model)."));
                self.debug_done(reg)
            }
        }
    }

    fn debug_spawn_npc(&mut self, reg: &DefRegistry, name: Option<String>) -> Vec<MessageT> {
        let Some(pos) = self.debug_spawn_tile(reg) else {
            self.log("No free tile beside you to spawn an NPC.");
            return self.debug_done(reg);
        };
        let name = name.unwrap_or_else(|| "Survivor".to_string());
        match self.spawn_npc_debug(&name, pos) {
            Some(_) => self.log(format!("{name} appears beside you.")),
            None => self.log("NPC spawn failed: tile outside the scene."),
        }
        self.debug_done(reg)
    }

    fn execute_pick_action(
        &mut self,
        reg: &DefRegistry,
        purpose: crate::debug::PickPurpose,
        id: &str,
    ) -> Vec<MessageT> {
        use crate::debug::{PickPurpose as P, TextPurpose as T};
        match purpose {
            P::WishItem => {
                let item = reg.id_of(crate::Kind::Item, id);
                if item == 0 {
                    self.log(format!("No such item: {id}"));
                } else {
                    self.carried_add(item);
                    self.log(format!("You wish for {}.", Self::item_display_name(reg, item)));
                }
                self.debug_done(reg)
            }
            P::SpawnMonster => {
                match self.debug_spawn_tile(reg) {
                    Some(pos) => match self.spawn_monster(reg, id, pos) {
                        Some(_) => self.log(format!("A {id} appears beside you.")),
                        None => self.log(format!("No such monster: {id}")),
                    },
                    None => self.log("No free tile beside you to spawn a monster."),
                }
                self.debug_done(reg)
            }
            P::Skill => {
                self.ui.open_pick(P::SkillLevel(id.to_string()), "Set skill level", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::SkillLevel(skill) => {
                let level: i32 = id.parse().unwrap_or(0);
                self.set_player_skill(&skill, level);
                self.log(format!("Skill {skill} set to {level}."));
                self.debug_done(reg)
            }
            P::Trait => {
                if self.player_traits.iter().any(|t| t.id == id) {
                    self.player_traits.retain(|t| t.id != id);
                    self.log(format!("Trait removed: {id} (bounded: no mutation side effects)."));
                } else if reg.mutation(id).is_some() {
                    self.add_player_trait(id);
                    self.log(format!("Trait granted: {id} (bounded: no mutation side effects)."));
                } else {
                    self.log(format!("No such trait: {id}"));
                }
                self.debug_done(reg)
            }
            P::Bionic => {
                if reg.bionic(id).is_some() {
                    self.add_player_bionic(id);
                    self.log(format!("Bionic installed: {id}."));
                } else {
                    self.log(format!("No such bionic: {id}"));
                }
                self.debug_done(reg)
            }
            P::Weather => {
                match self.set_weather(reg, id) {
                    Ok(mut msgs) => {
                        self.log(format!("Weather changed to {id}."));
                        self.ui.open(UiState::Gameplay, self.player_pos());
                        msgs.extend(self.ui_flush(reg));
                        msgs
                    }
                    Err(e) => {
                        self.log(format!("Weather refused: {e}"));
                        self.debug_done(reg)
                    }
                }
            }
            P::TimeAdvance => {
                let secs: i64 = id.parse().unwrap_or(0);
                let mut msgs = self.advance_clock(reg, secs);
                self.log(format!("Time advanced by {secs} seconds (bounded forward-only)."));
                self.ui.open(UiState::Gameplay, self.player_pos());
                msgs.extend(self.ui_flush(reg));
                msgs
            }
            P::Direction => {
                let mut parts = id.split(',');
                let dx: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let dy: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let Some(p) = self.player_pos() else { return self.debug_done(reg) };
                // One overmap = 180x180 OMTs x 24 tiles in
                // CDDA; the sim scene is far smaller, so
                // this refuses honestly unless the scene
                // ever covers the destination.
                let dest = [p[0] + dx * 24, p[1] + dy * 24, p[2]];
                if self.tile_at(dest).is_some() {
                    self.set_player_pos(dest);
                    self.recompute_visibility(reg);
                    self.log(format!("You teleport to ({}, {}, {}).", dest[0], dest[1], dest[2]));
                } else {
                    self.log("Adjacent overmap teleport refused: destination is outside the scene (no worldgen).");
                }
                self.debug_done(reg)
            }
            P::EditWho => {
                let who = if id == "you" { None } else { id.parse::<u64>().ok() };
                self.ui.open_pick(P::EditPlayerMenu(who), "Edit player/NPC", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::EditPlayerMenu(who) => self.execute_edit_player_pick(reg, who, id),
            P::StatPick => {
                self.ui.open_text(T::Amount(format!("stat:{id}")), "Set stat to?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::HpPartPick => {
                let kind = if id == "all" { "hp_all".to_string() } else { format!("hp_part:{id}") };
                self.ui.open_text(T::Amount(kind), "Set hit points to?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::DamagePartPick => {
                self.ui.open_text(T::Amount(format!("damage:{id}")), "Damage amount?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::BleedPartPick => {
                self.ui.open_text(T::Amount(format!("bleed_intensity:{id}")), "Bleed intensity?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::MonsterPick => {
                let Ok(entity) = id.parse::<u64>() else { return self.debug_done(reg) };
                self.ui.open_pick(P::MonsterMenu(entity), "Edit monster", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            P::MonsterMenu(entity) => match id {
                "hp" => {
                    self.ui.open_text(T::Amount(format!("monster_hp:{entity}")), "Set hit points to?", UiState::DebugMenu);
                    self.ui_flush(reg)
                }
                "teleport" => {
                    match self.debug_spawn_tile(reg) {
                        Some(pos) => {
                            self.set_entity_pos(entity, pos);
                            self.log("Monster teleported beside you.");
                        }
                        None => self.log("No free tile beside you."),
                    }
                    self.debug_done(reg)
                }
                "kill" => {
                    self.kill_entity(reg, entity);
                    self.log("Monster killed.");
                    self.debug_done(reg)
                }
                _ => self.debug_done(reg),
            },
            P::FactionPick => {
                self.ui.open_text(
                    T::Amount(format!("faction_opinion:{id}")),
                    "Set faction likes_u to?",
                    UiState::DebugMenu,
                );
                self.ui_flush(reg)
            }
            P::VehiclePick => {
                let Ok(vid) = id.parse::<u64>() else { return self.debug_done(reg) };
                let before = self.vehicles.len();
                self.vehicles.retain(|v| v.id != vid);
                if self.vehicles.len() < before {
                    self.log("Vehicle deleted.");
                } else {
                    self.log("No such vehicle.");
                }
                self.debug_done(reg)
            }
            // Editmap feature pickers: apply, stay in editor.
            // M9 brush pick: arm the brush instead.
            P::EditTerrain if self.ui.edit_brush_pick() => {
                self.ui.set_edit_brush(Some((
                    'e',
                    id.to_string(),
                    id.to_string(),
                )));
                self.ui.edit_state_mut().notice =
                    format!("brush: terrain {id}");
                self.ui.open_editmap_keep();
                self.ui_flush(reg)
            }
            P::EditFurniture if self.ui.edit_brush_pick() => {
                self.ui.set_edit_brush(Some((
                    'r',
                    id.to_string(),
                    if id.is_empty() {
                        "(none)".to_string()
                    } else {
                        id.to_string()
                    },
                )));
                self.ui.edit_state_mut().notice = format!(
                    "brush: furniture {}",
                    if id.is_empty() { "(none)" } else { id }
                );
                self.ui.open_editmap_keep();
                self.ui_flush(reg)
            }
            P::EditTrap if self.ui.edit_brush_pick() => {
                self.ui.set_edit_brush(Some((
                    't',
                    id.to_string(),
                    if id.is_empty() {
                        "(none)".to_string()
                    } else {
                        id.to_string()
                    },
                )));
                self.ui.edit_state_mut().notice = format!(
                    "brush: trap {}",
                    if id.is_empty() { "(none)" } else { id }
                );
                self.ui.open_editmap_keep();
                self.ui_flush(reg)
            }
            P::EditTerrain => {
                let terrain = reg.id_of(crate::Kind::Terrain, id);
                let targets = self.edit_targets();
                let snapshot = self.edit_snapshot(&targets);
                let mut done = 0;
                for pos in &targets {
                    if terrain != 0 && self.set_terrain(*pos, terrain) {
                        done += 1;
                    }
                }
                if done > 0 {
                    self.ui.push_edit_undo(snapshot);
                }
                self.recompute_visibility(reg);
                self.ui.edit_state_mut().notice = format!("terrain {id} on {done} tile(s)");
                self.ui.open_editmap_keep();
                self.debug_flush(reg)
            }
            P::EditFurniture => {
                let furniture = if id.is_empty() { 0 } else { reg.id_of(crate::Kind::Furniture, id) };
                let targets = self.edit_targets();
                let snapshot = self.edit_snapshot(&targets);
                let mut done = 0;
                for pos in &targets {
                    if self.set_furniture(*pos, furniture) {
                        done += 1;
                    }
                }
                if done > 0 {
                    self.ui.push_edit_undo(snapshot);
                }
                self.recompute_visibility(reg);
                self.ui.edit_state_mut().notice =
                    format!("furniture {} on {done} tile(s)", if id.is_empty() { "(none)" } else { id });
                self.ui.open_editmap_keep();
                self.debug_flush(reg)
            }
            P::EditTrap => {
                let trap = if id.is_empty() { 0 } else { reg.id_of(crate::Kind::Trap, id) };
                let targets = self.edit_targets();
                let snapshot = self.edit_snapshot(&targets);
                let mut done = 0;
                for pos in &targets {
                    if self.set_trap(*pos, trap) {
                        done += 1;
                    }
                }
                if done > 0 {
                    self.ui.push_edit_undo(snapshot);
                }
                self.ui.edit_state_mut().notice =
                    format!("trap {} on {done} tile(s)", if id.is_empty() { "(none)" } else { id });
                self.ui.open_editmap_keep();
                self.debug_flush(reg)
            }
            P::EditField => {
                if id.is_empty() {
                    let targets = self.edit_targets();
                    for pos in &targets {
                        let fields: Vec<u32> = self
                            .tile_at(*pos)
                            .map(|(b, i)| self.blocks[b].tiles[i].fields.iter().map(|(f, _)| *f).collect())
                            .unwrap_or_default();
                        for f in fields {
                            self.set_field(*pos, f, 0);
                        }
                    }
                    self.ui.edit_state_mut().notice = "fields cleared".to_string();
                    self.ui.open_editmap_keep();
                    self.debug_flush(reg)
                } else {
                    self.ui.open_pick(
                        P::EditFieldIntensity(id.to_string()),
                        "Field intensity",
                        UiState::EditMap,
                    );
                    self.ui_flush(reg)
                }
            }
            P::EditFieldIntensity(field) => {
                let intensity: u8 = id.parse().unwrap_or(0);
                let fid = reg.id_of(crate::Kind::Field, &field);
                let targets = self.edit_targets();
                let mut done = 0;
                for pos in &targets {
                    if fid != 0 && self.set_field(*pos, fid, intensity) {
                        done += 1;
                    }
                }
                self.ui.edit_state_mut().notice = format!("field {field} intensity {intensity} on {done} tile(s)");
                self.ui.open_editmap_keep();
                self.debug_flush(reg)
            }
            P::EditItems => {
                let cursor = self.ui.edit_state().cursor;
                if id == "add" {
                    self.ui.open_pick(P::EditAddItem, "Add item", UiState::EditMap);
                    self.ui_flush(reg)
                } else if let Some(item_id) = id.strip_prefix("remove:") {
                    let item = reg.id_of(crate::Kind::Item, item_id);
                    let taken = self.remove_tile_item(cursor, item, 1);
                    self.ui.edit_state_mut().notice = format!("removed {taken} x {item_id}");
                    self.ui.open_editmap_keep();
                    self.debug_flush(reg)
                } else {
                    self.ui.open_editmap_keep();
                    self.ui_flush(reg)
                }
            }
            P::EditAddItem => {
                let cursor = self.ui.edit_state().cursor;
                let item = reg.id_of(crate::Kind::Item, id);
                if item != 0 && self.add_tile_item(cursor, item, 1) {
                    self.ui.edit_state_mut().notice = format!("placed {id}");
                } else {
                    self.ui.edit_state_mut().notice = format!("cannot place {id} here");
                }
                self.ui.open_editmap_keep();
                self.debug_flush(reg)
            }
            P::EditCreature(entity) => match id {
                "hp" => {
                    self.ui.open_text(
                        T::Amount(format!("monster_hp:{entity}")),
                        "Set hit points to?",
                        UiState::EditMap,
                    );
                    self.ui_flush(reg)
                }
                "kill" => {
                    self.kill_entity(reg, entity);
                    self.ui.edit_state_mut().notice = "creature killed".to_string();
                    self.ui.open_editmap_keep();
                    self.debug_flush(reg)
                }
                _ => {
                    self.ui.open_editmap_keep();
                    self.ui_flush(reg)
                }
            },
            P::EditSpawnMonster => {
                let cursor = self.ui.edit_state().cursor;
                match self.spawn_monster(reg, id, cursor) {
                    Some(_) => self.ui.edit_state_mut().notice = format!("spawned {id}"),
                    None => {
                        self.ui.edit_state_mut().notice =
                            format!("cannot spawn {id} here (outside scene?)")
                    }
                }
                self.ui.open_editmap_keep();
                self.debug_flush(reg)
            }
            P::ShapePick => {
                use crate::editmap::EditShape;
                let shape = match id {
                    "rect" => EditShape::Rect,
                    "rect_filled" => EditShape::RectFilled,
                    "line" => EditShape::Line,
                    "circle" => EditShape::CircleFilled,
                    _ => EditShape::Point,
                };
                let edit = self.ui.edit_state_mut();
                edit.shape = shape;
                if shape == EditShape::Point {
                    edit.origin = edit.cursor;
                    edit.move_all = true;
                }
                edit.notice = format!("shape: {}", shape.label());
                self.ui.open_editmap_keep();
                self.ui_flush(reg)
            }
        }
    }

    fn edit_targets(&self) -> Vec<[i32; 3]> {
        let edit = self.ui.edit_state();
        crate::editmap::target_cells(edit.shape, edit.origin, edit.cursor)
    }

    fn execute_edit_player_pick(
        &mut self,
        reg: &DefRegistry,
        who: Option<u64>,
        id: &str,
    ) -> Vec<MessageT> {
        use crate::debug::{PickPurpose as P, TextPurpose as T};
        match id {
            "skills" => {
                self.ui.open_pick(P::Skill, "Edit skills", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "stats" => {
                self.ui.open_pick(P::StatPick, "Edit stats", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "grant" => {
                self.ui.open_pick(P::WishItem, "Grant items", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "delete_items" => {
                self.clear_carried();
                self.log("All carried items deleted.");
                self.debug_done(reg)
            }
            "hp" => match who {
                None => {
                    self.ui.open_pick(P::HpPartPick, "Set hit points", UiState::DebugMenu);
                    self.ui_flush(reg)
                }
                Some(entity) => {
                    self.ui.open_text(
                        T::Amount(format!("npc_hp:{entity}")),
                        "Set hit points to?",
                        UiState::DebugMenu,
                    );
                    self.ui_flush(reg)
                }
            },
            "stamina" => {
                self.ui.open_text(T::Amount("stamina".to_string()), "Set stamina percent to?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "pain" => {
                self.ui.open_text(T::Amount("pain".to_string()), "Cause pain - amount?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "needs" => {
                self.ui.open_text(T::Amount("hunger".to_string()), "Set hunger to? (bounded needs)", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "normalize" => {
                self.debug_normalize_body(reg);
                self.log("Body normalized.");
                self.debug_done(reg)
            }
            "mutate" => {
                self.ui.open_pick(P::Trait, "Mutate", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "bionics" => {
                self.ui.open_pick(P::Bionic, "Edit [b]ionics", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            "teleport" => match who {
                None => {
                    self.ui.open_editmap(self.player_pos(), crate::ui::EditMode::Teleport);
                    self.ui_flush(reg)
                }
                Some(entity) => {
                    match self.debug_spawn_tile(reg) {
                        Some(pos) => {
                            self.set_entity_pos(entity, pos);
                            self.log("NPC teleported beside you.");
                        }
                        None => self.log("No free tile beside you."),
                    }
                    self.debug_done(reg)
                }
            },
            "effect" => {
                self.ui.open_text(T::EffectId, "Add an effect - effect id?", UiState::DebugMenu);
                self.ui_flush(reg)
            }
            _ => self.debug_done(reg),
        }
    }

    fn execute_text_action(
        &mut self,
        reg: &DefRegistry,
        purpose: crate::debug::TextPurpose,
        text: &str,
        return_state: UiState,
    ) -> Vec<MessageT> {
        use crate::debug::TextPurpose as T;
        match purpose {
            T::Coordinates => {
                let nums: Vec<i32> = text
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if nums.len() < 2 {
                    self.log(format!("Bad coordinates: {text:?} (want x,y,z)"));
                    return self.debug_done(reg);
                }
                let dest = [nums[0], nums[1], nums.get(2).copied().unwrap_or(0)];
                if self.tile_at(dest).is_some() {
                    self.set_player_pos(dest);
                    self.recompute_visibility(reg);
                    self.log(format!("You teleport to ({}, {}, {}).", dest[0], dest[1], dest[2]));
                } else {
                    self.log(format!(
                        "Coordinate teleport refused: ({}, {}, {}) is outside the scene.",
                        dest[0], dest[1], dest[2]
                    ));
                }
                self.debug_done(reg)
            }
            T::NamedNpc => {
                let name = if text.trim().is_empty() { "Survivor".to_string() } else { text.trim().to_string() };
                self.debug_spawn_npc(reg, Some(name))
            }
            T::EffectId => {
                let id = text.trim().to_string();
                if id.is_empty() {
                    self.log("No effect id given.");
                } else {
                    self.add_player_effect(crate::world::EffectEntry::from_id(&id));
                    self.log(format!("Effect added: {id} (bounded display state)."));
                }
                self.debug_done(reg)
            }
            T::Amount(kind) => self.execute_amount(reg, &kind, text, return_state),
        }
    }

    fn execute_amount(&mut self, reg: &DefRegistry, kind: &str, text: &str, return_state: UiState) -> Vec<MessageT> {
        let Ok(value) = text.trim().parse::<i64>() else {
            self.log(format!("Not a number: {text:?}"));
            if return_state == UiState::EditMap {
                self.ui.open_editmap_keep();
                return self.ui_flush(reg);
            }
            return self.debug_done(reg);
        };
        let mut split = kind.splitn(2, ':');
        let head = split.next().unwrap_or("");
        let tail = split.next().unwrap_or("");
        match head {
            "hp_all" => {
                self.player_parts = [value.clamp(0, 100) as i32; 6];
                self.refresh_player_aggregate(reg);
                self.log(format!("Hit points set to {} (all parts).", value.clamp(0, 100)));
            }
            "hp_part" => {
                if let Ok(i) = tail.parse::<usize>() {
                    if i < 6 {
                        self.player_parts[i] = value.clamp(0, 100) as i32;
                        self.refresh_player_aggregate(reg);
                    }
                }
                self.log("Hit points set.");
            }
            "stat" => {
                let v = value.clamp(0, 100) as i32;
                match tail {
                    "0" => self.player_stats.strength = v,
                    "1" => self.player_stats.dexterity = v,
                    "2" => self.player_stats.intelligence = v,
                    "3" => self.player_stats.perception = v,
                    _ => {}
                }
                self.log(format!("Stat set to {v}."));
            }
            "damage" => {
                if let Ok(i) = tail.parse::<usize>() {
                    if i < 6 {
                        self.player_parts[i] = (self.player_parts[i] - value as i32).max(0);
                        self.refresh_player_aggregate(reg);
                    }
                }
                self.log(format!("You take {value} damage (bounded: no death state)."));
            }
            "bleed_intensity" => {
                self.ui.open_text(
                    crate::debug::TextPurpose::Amount(format!("bleed_duration:{tail}:{value}")),
                    "Bleed duration (minutes)?",
                    UiState::DebugMenu,
                );
                return self.ui_flush(reg);
            }
            "bleed_duration" => {
                let mut it = tail.split(':');
                let part: usize = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
                let intensity: i64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
                let part_name = ["head", "torso", "left arm", "right arm", "left leg", "right leg"]
                    .get(part)
                    .copied()
                    .unwrap_or("torso");
                let mut effect = crate::world::EffectEntry::from_id("bleed");
                effect.name = format!("Bleeding ({part_name})");
                effect.intensity = intensity;
                effect.duration_seconds = Some(value.max(0) * 60);
                self.add_player_effect(effect);
                self.log(format!(
                    "You start bleeding from your {part_name} (intensity {intensity}, {value} min; bounded effect state, no bleed ticking)."
                ));
            }
            "faction_opinion" => {
                if let Some(f) = self.factions.get_mut(tail) {
                    f.likes_u = value as i32;
                    f.known_by_u = true;
                    self.log(format!("Faction {tail} likes_u set to {value}."));
                } else {
                    self.log(format!("No such faction: {tail}"));
                }
            }
            "monster_hp" | "npc_hp" => {
                if let Ok(entity) = tail.parse::<u64>() {
                    let max = self.max_hp(reg, entity);
                    self.hp.insert(entity, (value as i32).clamp(0, max.max(1)));
                    self.sync_hp_frac(reg, entity);
                    self.log(format!("Hit points set to {}.", (value as i32).clamp(0, max.max(1))));
                }
                if return_state == UiState::EditMap {
                    self.ui.open_editmap_keep();
                    return self.debug_flush(reg);
                }
            }
            "stamina" => {
                self.player_vitals.stamina_percent = value.clamp(0, 100);
                self.log("Stamina set.");
            }
            "pain" => {
                self.player_vitals.pain = value.max(0);
                self.log("Pain set.");
            }
            "hunger" => {
                self.player_vitals.hunger = value.max(0);
                self.log("Hunger set (bounded needs).");
            }
            "rads" => {
                let cursor = self.ui.edit_state().cursor;
                self.radiation.insert(cursor, value as i32);
                self.ui.edit_state_mut().notice = format!("radiation set to {value}");
                self.ui.open_editmap_keep();
                return self.debug_flush(reg);
            }
            _ => {
                self.log(format!("Unknown amount kind: {kind}"));
            }
        }
        self.debug_done(reg)
    }

    fn execute_edit_confirm(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let edit = self.ui.edit_state().clone();
        match edit.mode {
            crate::ui::EditMode::Teleport => {
                if self.tile_at(edit.cursor).is_some() {
                    self.set_player_pos(edit.cursor);
                    self.recompute_visibility(reg);
                    self.log(format!(
                        "You teleport to point ({}, {}, {}).",
                        edit.cursor[0], edit.cursor[1], edit.cursor[2]
                    ));
                } else {
                    self.log("Teleport refused: that tile is outside the scene.");
                }
                self.debug_done(reg)
            }
            crate::ui::EditMode::KillArea => match edit.kill_first {
                None => {
                    self.ui.edit_state_mut().kill_first = Some(edit.cursor);
                    self.ui.edit_state_mut().notice = "first point set".to_string();
                    self.ui_flush(reg)
                }
                Some(first) => {
                    let (x0, x1) = (first[0].min(edit.cursor[0]), first[0].max(edit.cursor[0]));
                    let (y0, y1) = (first[1].min(edit.cursor[1]), first[1].max(edit.cursor[1]));
                    let ids: Vec<u64> = self
                        .entities
                        .iter()
                        .filter(|e| {
                            Some(e.id) != self.player_id
                                && e.pos.as_ref().is_some_and(|p| {
                                    p.z == edit.cursor[2]
                                        && (x0..=x1).contains(&p.x)
                                        && (y0..=y1).contains(&p.y)
                                })
                        })
                        .map(|e| e.id)
                        .collect();
                    for id in &ids {
                        self.kill_entity(reg, *id);
                    }
                    self.log(format!("Killed {} creature(s) in area.", ids.len()));
                    self.debug_done(reg)
                }
            },
            crate::ui::EditMode::Normal => self.ui_flush(reg),
        }
    }

    fn execute_edit_feature(&mut self, reg: &DefRegistry, key: char) -> Vec<MessageT> {
        use crate::debug::{PickPurpose as P, TextPurpose as T};
        let cursor = self.ui.edit_state().cursor;
        match key {
            'e' => {
                self.ui.open_pick(P::EditTerrain, "Edit terrain", UiState::EditMap);
                self.ui_flush(reg)
            }
            'r' => {
                self.ui.open_pick(P::EditFurniture, "Edit furniture", UiState::EditMap);
                self.ui_flush(reg)
            }
            't' => {
                self.ui.open_pick(P::EditTrap, "Edit traps", UiState::EditMap);
                self.ui_flush(reg)
            }
            'f' => {
                self.ui.open_pick(P::EditField, "Field effects", UiState::EditMap);
                self.ui_flush(reg)
            }
            'a' => {
                let cur = self.radiation.get(&cursor).copied().unwrap_or(0);
                self.ui.open_text(
                    T::Amount("rads".to_string()),
                    &format!("Set rads to?  Currently: {cur}"),
                    UiState::EditMap,
                );
                self.ui_flush(reg)
            }
            'i' => {
                self.ui.open_pick(P::EditItems, "Edit items", UiState::EditMap);
                self.ui_flush(reg)
            }
            'm' => match self.creature_id_at(cursor) {
                Some(entity) => {
                    self.ui.open_pick(P::EditCreature(entity), "Edit monster", UiState::EditMap);
                    self.ui_flush(reg)
                }
                None => {
                    // CDDA EDIT_MONSTER edits an existing
                    // creature; spawning at the cursor is
                    // the declared bounded extension (task:
                    // place/remove creatures).
                    self.ui.open_pick(P::EditSpawnMonster, "Spawn monster at cursor", UiState::EditMap);
                    self.ui_flush(reg)
                }
            },
            'o' => {
                self.ui.edit_state_mut().notice =
                    "Edit overmap/mapgen unavailable: no mapgen in the sim".to_string();
                self.ui_flush(reg)
            }
            's' => {
                self.ui.open_pick(P::ShapePick, "Selection type", UiState::EditMap);
                self.ui_flush(reg)
            }
            _ => self.ui_flush(reg),
        }
    }

    /// Overmap debug keys (editor / long teleport):
    /// returns Some(messages) when consumed.
    fn apply_overmap_debug_key(
        &mut self,
        reg: &DefRegistry,
        key_code: i32,
    ) -> Option<Vec<MessageT>> {
        use crate::ui::OvermapDebugMode;
        let mode = self.ui.overmap_debug();
        if mode == OvermapDebugMode::None {
            return None;
        }
        let ch = char::from_u32(key_code as u32);
        if key_code == ui_share::input::KEY_ESCAPE {
            self.ui.set_overmap_debug(OvermapDebugMode::None);
            self.ui.open(UiState::Gameplay, self.player_pos());
            return Some(self.ui_flush(reg));
        }
        if mode == OvermapDebugMode::Editor && ch == Some('r') {
            self.debug_reveal_map();
            self.log("Current overmap revealed.");
            return Some(self.debug_flush(reg));
        }
        if ch == Some('d') || key_code == ui_share::input::KEY_ENTER {
            let cursor = self.ui.overmap_cursor();
            let dest = [
                cursor[0] * crate::overmap::OMT_TILES + crate::overmap::OMT_TILES / 2,
                cursor[1] * crate::overmap::OMT_TILES + crate::overmap::OMT_TILES / 2,
                cursor[2],
            ];
            self.ui.set_overmap_debug(OvermapDebugMode::None);
            if self.tile_at(dest).is_some() {
                self.set_player_pos(dest);
                self.recompute_visibility(reg);
                self.log(format!("You teleport to submap ({}, {}, {}).", dest[0], dest[1], dest[2]));
            } else {
                self.log("Teleport refused: that overmap cell is outside the scene (no worldgen).");
            }
            self.ui.open(UiState::Gameplay, self.player_pos());
            return Some(self.debug_flush(reg));
        }
        None
    }

    fn execute_overmap_action(
        &mut self,
        reg: &DefRegistry,
        action: crate::ui::OvermapAction,
    ) -> Vec<MessageT> {
        use crate::ui::OvermapAction;
        match action {
            OvermapAction::SetNote { pos, text } => {
                let entry = self
                    .overmap
                    .notes
                    .entry(pos)
                    .or_insert(crate::overmap::OvermapNote {
                        text: String::new(),
                        danger_radius: None,
                    });
                entry.text = text;
            }
            OvermapAction::DeleteNote { pos } => {
                self.overmap.notes.remove(&pos);
            }
            OvermapAction::MarkDanger { pos, radius } => {
                if let Some(note) = self.overmap.notes.get_mut(&pos) {
                    note.danger_radius = radius;
                }
            }
            OvermapAction::ToggleExplored { pos } => {
                let view = self.overmap_view(reg);
                let current = view.cell(pos).is_some_and(|c| c.explored);
                self.overmap.explored_override.insert(pos, !current);
            }
            OvermapAction::ChooseDestination { pos } => {
                if self.overmap.destination == Some(pos) {
                    // CDDA: choosing the same destination
                    // again starts travel. Declared refusal:
                    // the sim has no worldgen travel, so the
                    // marker stands and nothing moves.
                    self.log(
                        "You cannot travel there: overmap travel is not simulated (no worldgen)."
                            .to_string(),
                    );
                } else {
                    self.overmap.destination = Some(pos);
                }
            }
            OvermapAction::GoToDestination => {
                if self.overmap.destination.is_some() {
                    self.log(
                        "You cannot travel there: overmap travel is not simulated (no worldgen)."
                            .to_string(),
                    );
                }
            }
            OvermapAction::Missions => {
                // OVERMAP MISSIONS (slice 5): the same
                // missions screen; Esc returns to the map.
                self.ui.open_missions(UiState::Overmap);
            }
            OvermapAction::Look { pos } => {
                // CDDA `look` in OVERMAP opens look_around
                // at the cursor cell; the sim's look cursor
                // is a map tile, so land on the cell centre
                // clamped to the world extent.
                let centre = [
                    pos[0] * crate::overmap::OMT_TILES + crate::overmap::OMT_TILES / 2,
                    pos[1] * crate::overmap::OMT_TILES + crate::overmap::OMT_TILES / 2,
                    pos[2],
                ];
                let bounds = self.look_bounds();
                let clamped = [
                    centre[0].clamp(bounds.0[0], bounds.1[0]),
                    centre[1].clamp(bounds.0[1], bounds.1[1]),
                    centre[2].clamp(bounds.0[2], bounds.1[2]),
                ];
                self.ui.open(UiState::LookAround, self.player_pos());
                self.ui.set_look_cursor(clamped);
            }
        }
        self.ui_flush(reg)
    }

    // -------------------------------------------------------------
    // Classic-menus slice 3: advanced inventory execution.
    //
    // One centralized dispatcher (`execute_adv_action`)
    // for every advinv execution key and the click path;
    // one move engine (`execute_adv_move`) for single /
    // stack / all / some / unload, so capacity refusals
    // and turn costs cannot drift between them. Turn
    // model: a turn per unit of the largest quantity moved
    // (the pickup/drop/transfer model); open / navigate /
    // source-select / sort / examine / toggle are no turn.
    // -------------------------------------------------------------

    /// Execute one advinv action (Enter/M/,/m-confirm/u/
    /// p/o and the click-selected-row path).
    fn execute_adv_action(
        &mut self,
        reg: &DefRegistry,
        action: AdvAction,
    ) -> Vec<MessageT> {
        use crate::ui::AdvSource;
        let view = self.ui_view(reg);
        let focus = self.ui.adv_focus();
        let sources = self.ui.adv_sources();
        let (src, dst) = (sources[focus], sources[1 - focus]);
        match action {
            AdvAction::ToggleAutoPickup => {
                let Some(sel) = self.ui.adv_selected(&view) else {
                    return Vec::new();
                };
                if sel.row.item_id.is_empty() {
                    return Vec::new();
                }
                let on = self.toggle_auto_pickup(&sel.row.name.clone());
                self.log(format!(
                    "Auto pickup for {}: {}{}.",
                    sel.row.name,
                    if on { "on" } else { "off" },
                    if on && !self.autopickup.enabled {
                        " (auto pickup option is off)"
                    } else {
                        ""
                    }
                ));
                self.ui_flush(reg)
            }
            AdvAction::ExamineContents => {
                let Some(sel) = self.ui.adv_selected(&view) else {
                    return Vec::new();
                };
                if sel.row.container_capacity_ml == 0 {
                    // CDDA NO_CONTENTS_TO_EXAMINE falls back
                    // to examining the item itself.
                    self.ui.set_adv_notice(format!(
                        "{}: {}",
                        sel.row.name,
                        sel.row
                            .props
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "no contents".to_string())
                    ));
                    return self.ui_flush(reg);
                }
                self.ui.open_contents(sel.item);
                self.ui_flush(reg)
            }
            AdvAction::Unload => {
                // CDDA action_unload: unload the cursor
                // container (or the pane's container) into
                // the destination pane. Bounded: contents
                // move through the same move engine.
                let container = match src {
                    AdvSource::Container(id) => Some(id),
                    _ => self
                        .ui
                        .adv_selected(&view)
                        .filter(|sel| sel.row.container_capacity_ml > 0)
                        .map(|sel| sel.item),
                };
                let Some(container) = container else {
                    self.ui
                        .set_adv_notice("Nothing to unload.".to_string());
                    return self.ui_flush(reg);
                };
                if self.container_contents(container).is_empty() {
                    self.ui
                        .set_adv_notice("Nothing to unload.".to_string());
                    return self.ui_flush(reg);
                }
                let rows: Vec<(u32, Option<[i32; 3]>, u16)> = self
                    .container_contents(container)
                    .iter()
                    .map(|&(id, n)| (id, None, n))
                    .collect();
                // Unloading into the container's own pane
                // source (e.g. inventory pane focused on the
                // backpack, destination also inventory via
                // swap) targets the destination as-is; when
                // src is not the container, the contents
                // source is the container itself.
                // Unloading toward the container's own
                // pane means unload to inventory (CDDA
                // `avatar::unload` with no dest container).
                let dst = if dst == AdvSource::Container(container) {
                    AdvSource::Inventory
                } else {
                    dst
                };
                self.execute_adv_move(
                    reg,
                    AdvSource::Container(container),
                    dst,
                    rows,
                )
            }
            AdvAction::MoveSingle
            | AdvAction::MoveStack
            | AdvAction::MoveSome
            | AdvAction::MoveAll => {
                let rows: Vec<(u32, Option<[i32; 3]>, u16)> =
                    if action == AdvAction::MoveAll {
                        self.ui
                            .adv_display_rows(&view, focus)
                            .iter()
                            .map(|r| (r.item, r.tile, r.row.count))
                            .collect()
                    } else {
                        let Some(sel) = self.ui.adv_selected(&view) else {
                            self.ui.set_adv_notice(
                                "There is nothing to move.".to_string(),
                            );
                            return self.ui_flush(reg);
                        };
                        let qty = match action {
                            AdvAction::MoveSingle => 1,
                            AdvAction::MoveStack => sel.row.count,
                            AdvAction::MoveSome => {
                                let buf = self
                                    .ui
                                    .adv_qty_prompt()
                                    .unwrap_or("")
                                    .to_string();
                                self.ui.close_adv_qty();
                                match buf.parse::<u16>() {
                                    Ok(n) if n > 0 => n.min(sel.row.count),
                                    _ => {
                                        self.ui.set_adv_notice(
                                            "Move cancelled.".to_string(),
                                        );
                                        return self.ui_flush(reg);
                                    }
                                }
                            }
                            _ => unreachable!(),
                        };
                        vec![(sel.item, sel.tile, qty)]
                    };
                if rows.is_empty() {
                    self.ui
                        .set_adv_notice("There is nothing to move.".to_string());
                    return self.ui_flush(reg);
                }
                self.execute_adv_move(reg, src, dst, rows)
            }
        }
    }

    /// Move `rows` (item, ground tile, qty) from `src` to
    /// `dst`. All-or-nothing: every capacity/eligibility
    /// refusal is checked before anything moves, named in
    /// the notice line + log, no turn. Success flushes a
    /// turn per unit of the largest quantity.
    fn execute_adv_move(
        &mut self,
        reg: &DefRegistry,
        src: crate::ui::AdvSource,
        dst: crate::ui::AdvSource,
        rows: Vec<(u32, Option<[i32; 3]>, u16)>,
    ) -> Vec<MessageT> {
        use crate::ui::AdvSource;
        let refuse = |world: &mut World, msg: String| {
            world.ui.set_adv_notice(msg.clone());
            world.log(msg);
            world.ui_flush(reg)
        };
        if src == dst {
            return refuse(self, "Those are already there.".to_string());
        }
        match dst {
            AdvSource::Around => {
                // CDDA queries a destination square for
                // AIM_ALL; the bounded screen refuses by
                // name instead of inventing a prompt.
                return refuse(self, "You can't put items there.".to_string());
            }
            AdvSource::DraggedVehicle => {
                return refuse(
                    self,
                    "You aren't dragging a vehicle.".to_string(),
                );
            }
            _ => {}
        }
        // Destination checks.
        match dst {
            AdvSource::Container(container) => {
                let cname = Self::item_display_name(reg, container);
                let add_ml: u64 = rows
                    .iter()
                    .map(|&(id, _, qty)| {
                        reg.def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref())
                            .and_then(|it| it.volume_ml)
                            .unwrap_or(0)
                            * qty as u64
                    })
                    .sum();
                if self.container_contents_volume_ml(reg, container) + add_ml
                    > self.container_pool_capacity_ml(reg, container)
                {
                    return refuse(
                        self,
                        format!("That doesn't fit in the {cname}."),
                    );
                }
                let weight_cap =
                    self.container_pool_weight_capacity_g(reg, container);
                if weight_cap > 0 {
                    let add_g: u64 = rows
                        .iter()
                        .map(|&(id, _, qty)| {
                            reg.def_by_id(Kind::Item, id)
                                .and_then(|d| d.item.as_ref())
                                .and_then(|it| it.weight_g)
                                .unwrap_or(0)
                                * qty as u64
                        })
                        .sum();
                    if self.container_contents_weight_g(reg, container) + add_g
                        > weight_cap
                    {
                        return refuse(
                            self,
                            format!("That is too heavy for the {cname}."),
                        );
                    }
                }
                let max_len = reg
                    .def_by_id(Kind::Item, container)
                    .and_then(|d| d.item.as_ref())
                    .and_then(|it| it.container_max_item_length_mm());
                for &(id, _, _) in &rows {
                    if self.container_subtree_contains(id, container) {
                        return refuse(
                            self,
                            format!(
                                "You can't put the {} inside itself.",
                                Self::item_display_name(reg, id)
                            ),
                        );
                    }
                    if let Some(max_len) = max_len {
                        let len = reg
                            .def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref())
                            .and_then(|it| it.length_mm)
                            .unwrap_or(0);
                        if len > max_len {
                            return refuse(
                                self,
                                format!(
                                    "The {} is too long for the {cname}.",
                                    Self::item_display_name(reg, id)
                                ),
                            );
                        }
                    }
                }
            }
            AdvSource::Inventory | AdvSource::Worn => {
                // Weight + volume caps for anything entering
                // carried from the ground (rows already
                // carried / in a carried container add
                // neither — their weight/volume is counted).
                let from_ground = matches!(
                    src,
                    AdvSource::Tile(_, _) | AdvSource::Around
                ) || matches!(src, AdvSource::Container(c)
                    if !self.carried_items().iter().any(|&(id, _)| id == c));
                if from_ground {
                    let mut add_g = 0u64;
                    let mut add_ml = 0u64;
                    let mut add_cap = 0u64;
                    for &(id, _, qty) in &rows {
                        let info = reg
                            .def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref());
                        add_g += info.and_then(|it| it.weight_g).unwrap_or(0)
                            * qty as u64;
                        add_g += self.container_contents_weight_g(reg, id);
                        if self.is_container(reg, id) {
                            add_cap +=
                                self.container_capacity_ml(reg, id) * qty as u64;
                            add_ml +=
                                self.container_contents_volume_ml(reg, id);
                        } else {
                            add_ml += info
                                .and_then(|it| it.volume_ml)
                                .unwrap_or(0)
                                * qty as u64;
                        }
                    }
                    if self.carried_weight_g(reg) + add_g
                        > self.weight_capacity_g()
                    {
                        return refuse(
                            self,
                            "That is too big to carry.".to_string(),
                        );
                    }
                    if !self.volume_fits(reg, add_ml, add_cap) {
                        return refuse(
                            self,
                            "That is too big to carry.".to_string(),
                        );
                    }
                }
                if dst == AdvSource::Worn {
                    for &(id, _, _) in &rows {
                        let wearable = reg
                            .def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref())
                            .is_some_and(|it| !it.armor.is_empty());
                        if !wearable {
                            return refuse(
                                self,
                                format!(
                                    "You can't wear the {}.",
                                    Self::item_display_name(reg, id)
                                ),
                            );
                        }
                    }
                }
            }
            _ => {}
        }
        // Apply: remove from src, add to dst, per row.
        let turns = rows.iter().map(|&(_, _, q)| q as usize).max().unwrap_or(1);
        for &(id, tile, qty) in &rows {
            // Removal.
            match src {
                AdvSource::Tile(_, _) | AdvSource::Around => {
                    if let Some(tile) = tile {
                        self.remove_tile_item(tile, id, qty);
                    }
                }
                AdvSource::Container(container) => {
                    self.container_remove(container, id, qty);
                }
                AdvSource::Inventory | AdvSource::Worn => {
                    if !(src == AdvSource::Worn && dst == AdvSource::Inventory)
                        && !(src == AdvSource::Inventory
                            && dst == AdvSource::Worn)
                    {
                        for _ in 0..qty {
                            self.carried_remove_one(id);
                        }
                        if self.is_worn(id) && dst != AdvSource::Worn {
                            self.set_worn(id, false);
                        }
                    }
                }
                AdvSource::DraggedVehicle => {}
            }
            // Addition.
            match dst {
                AdvSource::Tile(dx, dy) => {
                    if let Some(p) = self.player_pos() {
                        let target = [p[0] + dx, p[1] + dy, p[2]];
                        if !self.add_tile_item(target, id, qty) {
                            // Outside the scene: put it back
                            // rather than deleting it.
                            for _ in 0..qty {
                                self.carried_add(id);
                            }
                        }
                    }
                }
                AdvSource::Container(container) => {
                    self.container_add(container, id, qty);
                }
                AdvSource::Inventory => {
                    if src == AdvSource::Worn {
                        self.set_worn(id, false);
                    } else if !matches!(src, AdvSource::Inventory) {
                        for _ in 0..qty {
                            self.carried_add(id);
                        }
                    }
                }
                AdvSource::Worn => {
                    if !matches!(src, AdvSource::Inventory | AdvSource::Worn) {
                        for _ in 0..qty {
                            self.carried_add(id);
                        }
                    }
                    self.set_worn(id, true);
                }
                AdvSource::Around | AdvSource::DraggedVehicle => {}
            }
            let name = Self::item_display_name(reg, id);
            if qty > 1 {
                self.log(format!("You move {name} x{qty}."));
            } else {
                self.log_you_item("move", &name, MsgCategory::Item, false);
            }
        }
        self.prune_designations();
        self.ui.set_adv_notice(String::new());
        let mut msgs = Vec::new();
        for _ in 0..turns {
            msgs.extend(self.flush_turn(reg));
        }
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Inventory `o` (CDDA INVENTORY EXAMINE_CONTENTS):
    /// open the contents overlay for the cursor container;
    /// a non-container falls back to a notice (CDDA falls
    /// back to examining the item). No turn.
    fn examine_contents_inventory(
        &mut self,
        reg: &DefRegistry,
    ) -> Vec<MessageT> {
        // Cursor source is a carried index only for
        // Carried/Worn/Container browse sources.
        if self.ui.uni_source().is_noncarried() {
            return Vec::new();
        }
        let view = self.ui_view(reg);
        self.ui.sel_ensure(&view);
        let Some(src) = self.ui.cursor_source() else {
            return Vec::new();
        };
        let Some(&(id, _)) = self.carried_items().get(src) else {
            return Vec::new();
        };
        if !self.is_container(reg, id) {
            self.log(format!(
                "The {} has no contents to examine.",
                Self::item_display_name(reg, id)
            ));
            return self.ui_flush(reg);
        }
        self.ui.open_contents(id);
        self.ui_flush(reg)
    }

    /// TAKE ALL (FO4's R): everything on the ground side
    /// that fits, whole stacks first in pile order, a
    /// partial stack when only part fits. What does not fit
    /// stays and is named — no partial silent loss. Turn
    /// cost is the largest quantity taken from one stack:
    /// exactly Classic mark-all with those quantities
    /// confirmed (slice-5 model). Nothing fits / empty
    /// pile: message, no turn.
    pub fn transfer_take_all(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(tile) = self.transfer_ground_tile() else {
            return Vec::new();
        };
        let stacks = self.tile_stacks(tile);
        if stacks.is_empty() {
            self.log("There is nothing to take.".to_string());
            return self.ui_flush(reg);
        }
        let mut remaining = self
            .weight_capacity_g()
            .saturating_sub(self.carried_weight_g(reg));
        // Slice 3: volume headroom too (signed — taking a
        // container adds capacity). Net per unit is own
        // volume for plain items, contents-minus-capacity
        // for containers (contents counted once per kind).
        let mut remaining_ml = self.volume_capacity_ml(reg) as i64
            - self.volume_used_ml(reg) as i64;
        let mut plan: Vec<(u32, usize)> = Vec::new();
        let mut left: Vec<String> = Vec::new();
        for (id, count) in &stacks {
            let row = Self::item_row(reg, *id, *count);
            let by_weight = if row.weight_g == 0 {
                *count as usize
            } else {
                (*count as usize).min((remaining / row.weight_g) as usize)
            };
            let net_ml = if self.is_container(reg, *id) {
                self.container_contents_volume_ml(reg, *id) as i64
                    - self.container_capacity_ml(reg, *id) as i64
            } else {
                row.volume_ml as i64
            };
            let by_volume = if net_ml <= 0 {
                *count as usize
            } else if remaining_ml <= 0 {
                0
            } else {
                (*count as usize).min((remaining_ml / net_ml) as usize)
            };
            let take = by_weight.min(by_volume);
            if take > 0 {
                remaining -= row.weight_g * take as u64;
                remaining_ml -= net_ml * take as i64;
                plan.push((*id, take));
            }
            if take < *count as usize {
                left.push(format!(
                    "{} x{}",
                    Self::item_display_name(reg, *id),
                    *count as usize - take
                ));
            }
        }
        if plan.is_empty() {
            self.log(format!(
                "That is too big to carry. Left behind: {}.",
                left.join(", ")
            ));
            return self.ui_flush(reg);
        }
        let turns = plan.iter().map(|&(_, q)| q).max().unwrap_or(1);
        for (id, qty) in plan {
            for _ in 0..qty {
                self.pickup_from_stack_at(reg, id, tile);
            }
        }
        if !left.is_empty() {
            self.log(format!(
                "Left behind (too heavy or too big): {}.",
                left.join(", ")
            ));
        }
        let mut msgs = Vec::new();
        for _ in 0..turns {
            msgs.extend(self.flush_turn(reg));
        }
        let view = self.ui_view(reg);
        self.ui.clamp_transfer_cursors(&view);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Confirm a selector with Enter: execute the chosen
    /// rows at their chosen quantities (slice 5: quantity
    /// prompt, `+/-`; default 1 = the historical one unit
    /// per stack), close the menu, and flush a turn per
    /// unit of the largest chosen quantity — the cost of
    /// that many repeated one-unit confirms. Pickup over
    /// weight capacity refuses (PIC-07): selector stays
    /// open, no turn. Multi-select is mark-based; Enter
    /// with no marks acts on the cursor row alone. An
    /// empty selection closes and spends NO turn.
    fn confirm_selector(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let state = self.ui.state();
        let view = self.ui_view(reg);
        // Install the display-row model the confirm reads
        // (same install the render path performs).
        self.ui.sel_ensure(&view);
        let selected = self.ui.selection_quantities();
        // The chosen (item id, quantity) pairs, resolved
        // BEFORE any mutation; quantity clamped to the
        // stack's count (slice 5 quantity prompt — absent
        // quantity = 1, the Classic one-unit rule).
        let chosen: Vec<(u32, usize)> = match state {
            UiState::Pickup => {
                let stacks = self.player_pos().map(|p| self.tile_stacks(p));
                selected
                    .iter()
                    .filter_map(|&(i, qty)| {
                        stacks.as_ref().and_then(|s| s.get(i)).map(|stack| {
                            (stack.0, qty.min(stack.1 as usize).max(1))
                        })
                    })
                    .collect()
            }
            _ => selected
                .iter()
                .filter_map(|&(i, qty)| {
                    self.carried_items()
                        .get(i)
                        .map(|s| (s.0, qty.min(s.1 as usize).max(1)))
                })
                .collect(),
        };
        let pos = self.player_pos();
        if selected.is_empty() || chosen.is_empty() {
            self.ui.open(UiState::Gameplay, pos);
            return self.ui_flush(reg);
        }
        // PIC-07 refusal with reason (slice 5; CDDA refuses
        // over-capacity pickup, the sim always succeeded):
        // if the chosen units would push carried weight
        // over capacity, refuse — nothing moves, no turn,
        // the selector stays open with its marks.
        if state == UiState::Pickup {
            let add_g: u64 = selected
                .iter()
                .filter_map(|&(i, qty)| {
                    view.ground_rows
                        .get(i)
                        .map(|r| r.weight_g * qty.min(r.count as usize) as u64)
                })
                .sum();
            if view.carried_weight_g + add_g > view.weight_capacity_g {
                self.log("That is too big to carry.".to_string());
                return self.ui_flush(reg);
            }
            // Slice 3 volume refusal (D4): same PIC-07
            // shape — nothing moves, no turn, selector
            // stays open. Picking up a container adds its
            // pocket capacity (its contents volume counts
            // as used).
            let (mut add_ml, mut add_cap) = (0u64, 0u64);
            for &(id, qty) in &chosen {
                if self.is_container(reg, id) {
                    add_cap += self.container_capacity_ml(reg, id) * qty as u64;
                    add_ml += self.container_contents_volume_ml(reg, id);
                } else {
                    add_ml += reg
                        .def_by_id(Kind::Item, id)
                        .and_then(|d| d.item.as_ref())
                        .and_then(|it| it.volume_ml)
                        .unwrap_or(0)
                        * qty as u64;
                }
            }
            if !self.volume_fits(reg, add_ml, add_cap) {
                self.log("That is too big to carry.".to_string());
                return self.ui_flush(reg);
            }
        }
        // Turn cost: the largest chosen quantity — one unit
        // per stack is the historical 1 turn; taking 3 of
        // one stack costs the 3 turns three Classic confirms
        // would (slice 5 decision, gated dual-drive).
        let turns = chosen.iter().map(|&(_, q)| q).max().unwrap_or(1);
        self.ui.open(UiState::Gameplay, pos);
        match state {
            UiState::Pickup => {
                for (id, qty) in chosen {
                    for _ in 0..qty {
                        self.pickup_from_stack(reg, id);
                    }
                }
            }
            UiState::Drop => {
                let Some(target) = pos else {
                    return self.ui_flush(reg);
                };
                for (id, qty) in chosen {
                    for _ in 0..qty {
                        self.drop_stack_at(reg, id, target);
                    }
                }
            }
            // DropAdjacent: the drops wait for the direction
            // prompt — no turn yet, just the closing frame.
            // Quantities ride as repeated ids.
            UiState::DropAdjacent => {
                self.pending_drop = chosen
                    .into_iter()
                    .flat_map(|(id, qty)| std::iter::repeat_n(id, qty))
                    .collect();
                self.pending_drop_turns = turns;
                self.pending = Some(PendingAction::DropAdjacent);
                return self.ui_flush(reg);
            }
            _ => return self.ui_flush(reg),
        }
        let mut msgs = Vec::new();
        for _ in 0..turns {
            msgs.extend(self.flush_turn(reg));
        }
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    // -------------------------------------------------------------
    // Lane M2: verb selectors, the item-action menu, targeting,
    // the wait picker — openers, confirms, and the M2b execution
    // rules. The pattern is uniform: an execution closes its
    // menu, mutates the world, logs one message line, and
    // flushes exactly one turn (Delta + the closing UiFrame);
    // a refusal logs its line and publishes the frame only —
    // no turn, no Delta.
    // -------------------------------------------------------------

    /// Open a verb selector (Lane M2a), or log CDDA's
    /// refusal when the verb's eligibility set is empty (the
    /// selector never opens — `game_menus::inv::*`'s
    /// none-messages). Wield's set always contains the
    /// "Nothing" row, so its emptiness test is the carried
    /// list itself.
    fn open_verb(&mut self, reg: &DefRegistry, verb: ItemVerb) -> Vec<MessageT> {
        let empty = if verb == ItemVerb::Wield {
            self.carried_items().is_empty()
        } else {
            self.verb_eligible(reg, verb).is_empty()
        };
        if empty {
            self.log(verb.empty_message());
            return self.ui_flush(reg);
        }
        self.ui.open_verb(verb, self.player_pos());
        self.ui_flush(reg)
    }

    /// The fire gate, shared by the `f` opener and the
    /// targeting confirm: Ok((wielded gun id, ammo stack's
    /// carried index)) when the wielded item is a gun (its
    /// def's gun summary) AND a carried stack's ammo type is
    /// one of the gun's; Err with the CDDA-class refusal
    /// otherwise (avatar_action.cpp's fire refusals: not
    /// wielding a ranged weapon / no ammunition).
    pub(crate) fn wielded_gun_ammo(&self, reg: &DefRegistry) -> Result<(u32, usize), String> {
        let Some(wid) = self.wielded_item() else {
            return Err("You are not wielding a gun.".to_string());
        };
        let name = Self::item_display_name(reg, wid);
        let info = reg
            .def_by_id(Kind::Item, wid)
            .and_then(|d| d.item.as_ref());
        let Some(gun) = info.and_then(|i| i.gun.as_ref()) else {
            return Err(format!("The {name} is not a ranged weapon."));
        };
        let compat = |aid: u32| {
            reg.def_by_id(Kind::Item, aid)
                .and_then(|d| d.item.as_ref())
                .is_some_and(|ai| {
                    let t = ai
                        .ammo
                        .as_ref()
                        .and_then(|a| a.ammo_type.as_deref())
                        .or(ai.ammo_type.as_deref());
                    t.is_some_and(|t| gun.ammo.iter().any(|g| g == t))
                })
        };
        // Slice 6 (TAR-07): the selected ammo stack wins
        // when it is still carried and compatible.
        let ammo_idx = self
            .selected_ammo
            .and_then(|sel| {
                self.carried_items()
                    .iter()
                    .position(|&(aid, _)| aid == sel && compat(aid))
            })
            .or_else(|| self.carried_items().iter().position(|&(aid, _)| compat(aid)));
        match ammo_idx {
            Some(i) => Ok((wid, i)),
            None => Err(format!("You have no ammunition for the {name}.")),
        }
    }

    /// Open fire targeting (Lane M2a): the gun/ammo gates
    /// run first — a refusal logs and opens nothing.
    fn open_fire_targeting(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        match self.wielded_gun_ammo(reg) {
            Ok(_) => {
                self.begin_targeting(None, self.player_pos());
                self.ui_flush(reg)
            }
            Err(msg) => {
                self.log(msg);
                self.ui_flush(reg)
            }
        }
    }

    /// Compatible carried ammo stack indices for the
    /// wielded gun, carried order (slice 6, TAR-07).
    fn compatible_ammo(&self, reg: &DefRegistry) -> Vec<usize> {
        let Some(wid) = self.wielded_item() else { return Vec::new() };
        let Some(gun) = reg
            .def_by_id(Kind::Item, wid)
            .and_then(|d| d.item.as_ref())
            .and_then(|i| i.gun.as_ref())
        else {
            return Vec::new();
        };
        self.carried_items()
            .iter()
            .enumerate()
            .filter(|&(_, &(aid, _))| {
                reg.def_by_id(Kind::Item, aid)
                    .and_then(|d| d.item.as_ref())
                    .is_some_and(|ai| {
                        let t = ai
                            .ammo
                            .as_ref()
                            .and_then(|a| a.ammo_type.as_deref())
                            .or(ai.ammo_type.as_deref());
                        t.is_some_and(|t| gun.ammo.iter().any(|g| g == t))
                    })
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Switch ammo (`o` in targeting, TAR-07): cycle the
    /// selected compatible stack. One compatible stack:
    /// message naming it, selection unchanged. No turn.
    fn switch_ammo(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let compat = self.compatible_ammo(reg);
        if compat.is_empty() {
            return self.ui_flush(reg);
        }
        let current = self
            .selected_ammo
            .and_then(|sel| compat.iter().position(|&i| self.carried_items()[i].0 == sel))
            .unwrap_or(0);
        let next = compat[(current + 1) % compat.len()];
        let id = self.carried_items()[next].0;
        self.selected_ammo = Some(id);
        let name = Self::item_display_name(reg, id);
        self.log_entry(
            MsgClass::Neutral,
            MsgCategory::Item,
            false,
            vec![
                LogSegment::new("You", MsgSegKind::Player),
                LogSegment::plain(" switch to "),
                LogSegment::new(name.clone(), MsgSegKind::Item),
                LogSegment::plain("."),
            ],
        );
        self.ui_flush(reg)
    }

    /// Switch firing mode (`s`/`F` in targeting, TAR-07):
    /// Single <-> Burst (3). Gun defs carry no mode data
    /// (named gap), so both modes exist for every gun.
    /// No turn.
    fn switch_mode(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        self.fire_burst = !self.fire_burst;
        self.log(if self.fire_burst {
            "You switch to burst fire."
        } else {
            "You switch to single shots."
        });
        self.ui_flush(reg)
    }

    /// Blind throw (LOK-08): `t` in LookAround opens the
    /// throw selector with the look tile preset as the
    /// target (upstream plthrow with peek position — item
    /// prompt, no targeting phase). Empty eligibility
    /// refuses like the throw verb opener. No turn.
    fn open_blind_throw(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        if self.verb_eligible(reg, ItemVerb::Throw).is_empty() {
            self.log(ItemVerb::Throw.empty_message());
            return self.ui_flush(reg);
        }
        let target = self.ui.look_cursor();
        self.ui.open_blind_throw(target, self.player_pos());
        self.ui_flush(reg)
    }

    /// Confirm the verb selector with Enter (Lane M2a):
    /// execute the verb on the CURSOR row's stack (the
    /// selector is single-choice — marks play no part, as in
    /// CDDA's per-verb menus). Throw defers to targeting.
    fn confirm_verb(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let verb = self.ui.verb();
        let view = self.ui_view(reg);
        self.ui.sel_ensure(&view);
        let rows = self.ui.selection_sources();
        let elig = self.verb_eligible(reg, verb);
        let pos = self.player_pos();
        let Some(&mapped) = rows.first().and_then(|r| elig.get(*r)) else {
            self.ui.open(UiState::Gameplay, pos);
            return self.ui_flush(reg);
        };
        if verb == ItemVerb::Throw {
            // Blind throw (LOK-08): target preset from the
            // look cursor — execute directly, same throw
            // rule, turn cost and refusals as targeting.
            if let Some(target) = self.ui.blind_throw_target() {
                self.ui.open(UiState::Gameplay, pos);
                let id = self.carried_items()[mapped as usize].0;
                if self.exec_throw(reg, id, target) {
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    return msgs;
                }
                return self.ui_flush(reg);
            }
            self.begin_targeting(Some(mapped as usize), pos);
            return self.ui_flush(reg);
        }
        if verb == ItemVerb::Apply && mapped >= 0 {
            let id = self.carried_items()[mapped as usize].0;
            return self.execute_apply_action(reg, id);
        }
        // Slice 6: sort-armor equip returns to Sort Armor
        // (EQUIP_ARMOR_HERE splices at the cursor's
        // worn-order position after the shared Wear verb).
        let verb_return = self.ui.verb_return();
        self.ui.open(UiState::Gameplay, pos);
        let executed = if mapped < 0 {
            // The Wield selector's "Nothing" row.
            self.exec_unwield(reg)
        } else {
            let id = self.carried_items()[mapped as usize].0;
            let ok = self.exec_verb(reg, verb, id);
            if ok {
                if let Some(ret) = verb_return {
                    if let Some(insert) = ret.insert_index {
                        self.insert_worn_at(id, insert);
                    }
                }
            }
            ok
        };
        if let Some(ret) = verb_return {
            self.ui.reopen_sort_armor(ret.sort_tab, ret.sort_cursor);
        }
        if executed {
            let mut msgs = self.flush_turn(reg);
            msgs.extend(self.ui_flush(reg));
            msgs
        } else {
            self.ui_flush(reg)
        }
    }

    /// Open the item-action menu (Lane M2a) for the
    /// inventory cursor's stack.
    fn open_action_menu(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let view = self.ui_view(reg);
        self.ui.sel_ensure(&view);
        let Some(src) = self.ui.cursor_source() else {
            return Vec::new();
        };
        self.ui.open_action_menu(src);
        self.ui_flush(reg)
    }

    /// Confirm the item-action menu (Lane M2a): Enter acts
    /// on the menu cursor's entry, a hotkey char on its own
    /// entry (CDDA's uilist semantics — the hotkey IS the
    /// confirm). Throw hands off to targeting; Drop runs the
    /// shared one-unit drop rule; every other verb runs
    /// `exec_verb`.
    fn confirm_action_menu(&mut self, reg: &DefRegistry, key_code: i32) -> Vec<MessageT> {
        let Some(src) = self.ui.action_source() else {
            return Vec::new();
        };
        let entries = self.item_action_entries(reg, src);
        let chosen = if key_code == ui_share::input::KEY_ENTER {
            entries.get(self.ui.action_cursor()).copied()
        } else {
            let ch = char::from_u32(key_code as u32);
            entries.iter().find(|e| Some(e.key) == ch).copied()
        };
        let Some(entry) = chosen else {
            return Vec::new();
        };
        let pos = self.player_pos();
        let Some(&(id, _)) = self.carried_items().get(src) else {
            self.ui.open(UiState::Inventory, pos);
            return self.ui_flush(reg);
        };
        match entry.verb {
            ItemVerb::Throw => {
                self.begin_targeting(Some(src), pos);
                self.ui_flush(reg)
            }
            ItemVerb::Drop => {
                self.ui.open(UiState::Gameplay, pos);
                let Some(target) = pos else {
                    return self.ui_flush(reg);
                };
                if self.drop_stack_at(reg, id, target) {
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    msgs
                } else {
                    self.ui_flush(reg)
                }
            }
            ItemVerb::Apply => self.execute_apply_action(reg, id),
            verb => {
                self.ui.open(UiState::Gameplay, pos);
                if self.exec_verb(reg, verb, id) {
                    let mut msgs = self.flush_turn(reg);
                    msgs.extend(self.ui_flush(reg));
                    msgs
                } else {
                    self.ui_flush(reg)
                }
            }
        }
    }

    /// The centralized Apply dispatcher (slice 2b): a
    /// `repair_item` tool opens CDDA's repair selector
    /// (or logs its no-candidates refusal, no turn); any
    /// other usable item runs the generic Apply verb.
    /// Both Apply entries (`a` selector, item-action
    /// activate) land here — one path, no duplicated
    /// handler logic.
    fn execute_apply_action(&mut self, reg: &DefRegistry, id: u32) -> Vec<MessageT> {
        // Slice 13: a PORTABLE_GAME device opens CDDA's
        // "What do you want to play?" (iuse::portable_game).
        let is_game_device = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .is_some_and(|it| it.use_actions.iter().any(|a| a == "PORTABLE_GAME"));
        if is_game_device {
            let seed = self.rng.next_u64() as i64;
            self.ui
                .open_game_choice(Self::item_display_name(reg, id), seed);
            return self.ui_flush(reg);
        }
        let is_repair_tool = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .is_some_and(|it| it.repair.is_some());
        // Slice 6: heal items run the heal dispatcher.
        let heal = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .and_then(|it| it.heal.clone());
        if let Some(heal) = heal {
            return self.execute_heal_action(reg, id, &heal);
        }
        // Live emitters: transform items (flashlight ->
        // flashlight_on) swap kind — CDDA's on/off model.
        let transform_target = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .and_then(|it| it.transform_target.clone());
        if let Some(target) = transform_target {
            return self.execute_transform_action(reg, id, &target);
        }
        let pos = self.player_pos();
        if is_repair_tool {
            if self.repair_candidates(reg, id).is_empty() {
                self.ui.open(UiState::Gameplay, pos);
                self.log(format!(
                    "You have no items that could be repaired with a {}.",
                    Self::item_display_name(reg, id)
                ));
                return self.ui_flush(reg);
            }
            self.ui.open_repair(id, pos);
            return self.ui_flush(reg);
        }
        self.ui.open(UiState::Gameplay, pos);
        if self.exec_verb(reg, ItemVerb::Apply, id) {
            let mut msgs = self.flush_turn(reg);
            msgs.extend(self.ui_flush(reg));
            msgs
        } else {
            self.ui_flush(reg)
        }
    }

    /// Transform one carried unit of `id` into its target
    /// kind (live emitters): wielded/worn designations follow
    /// the transformed unit. Charges/fire requirements are
    /// not modelled (bounded: the sim has no per-instance
    /// charge state) — declared, not hidden.
    fn execute_transform_action(
        &mut self,
        reg: &DefRegistry,
        id: u32,
        target: &str,
    ) -> Vec<MessageT> {
        let pos = self.player_pos();
        self.ui.open(UiState::Gameplay, pos);
        let target_id = reg.id_of(Kind::Item, target);
        if target_id == 0 || !self.carried_remove_one(id) {
            self.log("Nothing happens.");
            return self.ui_flush(reg);
        }
        self.carried_add(target_id);
        if self.wielded_item() == Some(id) {
            self.set_wielded(Some(target_id));
        }
        // Worn designation follows (headlamp worn on).
        self.replace_worn(id, target_id);
        self.log(format!(
            "You use the {}.",
            Self::item_display_name(reg, id)
        ));
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Toggle the boarded/controlling vehicle's lights (live
    /// emitters; upstream electronics-menu TOGGLE_HEADLIGHT
    /// family, one bounded switch for all light classes).
    pub fn execute_toggle_vehicle_lights_action(&mut self) -> bool {
        let vid = self.controlling_vehicle.or(self.player_vehicle);
        let Some(vid) = vid else {
            return false;
        };
        if let Some(v) = self.vehicles.iter_mut().find(|v| v.id == vid) {
            v.lights_on = !v.lights_on;
            let on = v.lights_on;
            self.log(if on {
                "You turn the vehicle lights on."
            } else {
                "You turn the vehicle lights off."
            });
            true
        } else {
            false
        }
    }

    /// Confirm the repair selector (slice 2b): execute
    /// through `World::execute_repair`; a refusal stays
    /// in the selector with no turn (CDDA re-queries the
    /// target), a repair spends its elapsed seconds as
    /// the turn and returns to Gameplay.
    fn confirm_repair(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(tool_id) = self.ui.repair_tool_id() else {
            self.ui.open(UiState::Gameplay, self.player_pos());
            return self.ui_flush(reg);
        };
        let candidates = self.repair_candidates(reg, tool_id);
        let Some(row) = candidates.get(self.ui.cursor()) else {
            return self.ui_flush(reg);
        };
        let target_id = self.carried_items()[row.source].0;
        // Refusal check first so the selector stays open
        // (execute_repair re-checks and logs; here we only
        // decide whether to close).
        if self.repair_refusal(reg, tool_id, target_id).is_some() {
            let _ = self.execute_repair(reg, tool_id, target_id);
            return self.ui_flush(reg);
        }
        let pos = self.player_pos();
        self.ui.open(UiState::Gameplay, pos);
        match self.execute_repair(reg, tool_id, target_id) {
            Some(seconds) => {
                self.set_turn_seconds(seconds.clamp(1, 86_400) as i32);
                let mut msgs = self.flush_turn(reg);
                msgs.extend(self.ui_flush(reg));
                msgs
            }
            None => self.ui_flush(reg),
        }
    }

    /// Confirm targeting with Enter (Lane M2a): execute the
    /// throw or the shot at the look cursor's tile.
    pub(crate) fn confirm_targeting(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let target = self.ui.look_cursor();
        let throw_src = self.ui.target_throw();
        let pos = self.player_pos();
        self.ui.open(UiState::Gameplay, pos);
        let executed = match throw_src {
            Some(src) => match self.carried_items().get(src).map(|s| s.0) {
                Some(id) => self.exec_throw(reg, id, target),
                None => false,
            },
            None => self.exec_fire(reg, target),
        };
        // The aim session ends with the shot/throw
        // (slice 9; exec_fire read the recoil first).
        self.reset_aim_session();
        if executed {
            let mut msgs = self.flush_turn(reg);
            msgs.extend(self.ui_flush(reg));
            msgs
        } else {
            self.ui_flush(reg)
        }
    }

    /// Vehicle-editing verb dispatch (slice 2): the ONE
    /// execution path every presentation lands in —
    /// Classic keys and Modern MenuView action_keys send
    /// the same key codes here. Returns Some(messages)
    /// when the key was consumed by the session (verb,
    /// confirm, text entry, install-list Enter), None to
    /// fall through to pure UI navigation. No duplicated
    /// verb logic in handlers: browse verb keys only open
    /// sub-modes or log the verdict refusal; commitment
    /// happens in `execute_veh_verb`.
    fn veh_edit_key(&mut self, reg: &DefRegistry, key_code: i32) -> Option<Vec<MessageT>> {
        use crate::veh_edit::{CantDoReason, PendingVehVerb, VehEditMode, VehVerb};
        let session = self.ui.veh_edit_session()?.clone();
        let ch = char::from_u32(key_code as u32);
        match session.mode {
            VehEditMode::TextEntry => {
                // Typing owns every key (verb letters type).
                if key_code == ui_share::input::KEY_ESCAPE {
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        s.back_to_browse();
                    }
                    return Some(self.ui_flush(reg));
                }
                if key_code == ui_share::input::KEY_ENTER {
                    return Some(self.commit_veh_text(reg));
                }
                if key_code == ui_share::input::KEY_BACKSPACE {
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        s.text_buffer.pop();
                    }
                    return Some(self.ui_flush(reg));
                }
                if let Some(c) = ch.filter(|c| !c.is_control()) {
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        // Upstream string_input_popup width 20
                        // for rename/label.
                        if s.text_buffer.chars().count() < 20 {
                            s.text_buffer.push(c);
                        }
                    }
                    return Some(self.ui_flush(reg));
                }
                Some(Vec::new())
            }
            VehEditMode::Confirm => {
                if key_code == ui_share::input::KEY_ENTER {
                    let pending = session.pending.clone()?;
                    return Some(self.execute_veh_verb(reg, &pending));
                }
                None // q/Esc cancel is UI navigation
            }
            VehEditMode::ShapeList => {
                if key_code == ui_share::input::KEY_ENTER {
                    return Some(self.commit_veh_shape(reg));
                }
                None // j/k/q/Esc are UI navigation
            }
            VehEditMode::ContentsList => {
                if key_code == ui_share::input::KEY_ENTER {
                    let view = self.veh_edit_view(reg)?;
                    let contents = view.contents?;
                    if contents.verb == VehVerb::Unload {
                        return Some(self.execute_veh_contents(reg, None));
                    }
                    let option = contents.options.get(contents.cursor)?.clone();
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        s.mode = VehEditMode::ContentsAmount;
                        s.contents_item = Some(option.item);
                        s.amount_buffer.clear();
                    }
                    return Some(self.ui_flush(reg));
                }
                None // j/k/q/Esc are UI navigation
            }
            VehEditMode::ContentsAmount => {
                if key_code == ui_share::input::KEY_ENTER {
                    let amount = if session.amount_buffer.is_empty() {
                        None // empty = max
                    } else {
                        Some(session.amount_buffer.parse::<i64>().unwrap_or(0))
                    };
                    return Some(self.execute_veh_contents(reg, amount));
                }
                if key_code == ui_share::input::KEY_BACKSPACE {
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        s.amount_buffer.pop();
                    }
                    return Some(self.ui_flush(reg));
                }
                if let Some(c) = ch.filter(|c| c.is_ascii_digit()) {
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        if s.amount_buffer.len() < 9 {
                            s.amount_buffer.push(c);
                        }
                    }
                    return Some(self.ui_flush(reg));
                }
                None // q/Esc cancel is UI navigation
            }
            VehEditMode::InstallList => {
                if session.install_filter_editing {
                    if key_code == ui_share::input::KEY_ENTER {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.install_filter_editing = false;
                            s.install_cursor = 0;
                            // Upstream FILTER commit moves to
                            // the filter tab (do_install).
                            s.install_tab =
                                crate::veh_edit::INSTALL_TABS.len() - 1;
                        }
                        return Some(self.ui_flush(reg));
                    }
                    if key_code == ui_share::input::KEY_ESCAPE {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.install_filter_editing = false;
                        }
                        return Some(self.ui_flush(reg));
                    }
                    if key_code == ui_share::input::KEY_BACKSPACE {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.install_filter.pop();
                            s.install_cursor = 0;
                        }
                        return Some(self.ui_flush(reg));
                    }
                    if let Some(c) = ch.filter(|c| !c.is_control()) {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.install_filter.push(c);
                            s.install_cursor = 0;
                        }
                        return Some(self.ui_flush(reg));
                    }
                    return Some(Vec::new());
                }
                if key_code == ui_share::input::KEY_ENTER {
                    let view = self.veh_edit_view(reg)?;
                    let Some(candidate) =
                        view.install_candidates.get(view.install_cursor).cloned()
                    else {
                        return Some(Vec::new());
                    };
                    if candidate.reason != CantDoReason::CanDo {
                        self.log(format!(
                            "Cannot install {}: {}",
                            candidate.name, candidate.detail
                        ));
                        return Some(self.ui_flush(reg));
                    }
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        s.mode = VehEditMode::Confirm;
                        s.pending = Some(PendingVehVerb {
                            verb: VehVerb::Install,
                            part_index: None,
                            install_def: Some(candidate.string_id),
                        });
                    }
                    return Some(self.ui_flush(reg));
                }
                None
            }
            VehEditMode::Browse => {
                let verb = match ch {
                    Some('i') => VehVerb::Install,
                    Some('r') => VehVerb::Repair,
                    Some('m') => VehVerb::Mend,
                    Some('f') => VehVerb::Refill,
                    Some('o') => VehVerb::Remove,
                    Some('s') => VehVerb::Siphon,
                    Some('d') => VehVerb::Unload,
                    Some('w') => VehVerb::Crew,
                    Some('p') => VehVerb::Shape,
                    Some('e') => VehVerb::Rename,
                    Some('a') => VehVerb::Label,
                    _ => return None,
                };
                let view = self.veh_edit_view(reg)?;
                let verdict = view.verbs.iter().find(|v| v.verb == verb)?;
                if verdict.reason != CantDoReason::CanDo {
                    // Refusal: upstream message shape, no
                    // turn, nothing consumed. Contents verbs
                    // are slice 4 even when their verdict is
                    // CanDo (handled below).
                    let msg = match verb {
                        VehVerb::Mend => {
                            "No faulty parts require mending.".to_string()
                        }
                        VehVerb::Crew => {
                            "Crew assignment arrives with the NPC programme.".into()
                        }
                        VehVerb::Shape => {
                            // Upstream sentences: moving /
                            // "Only one shape" (veh_shape
                            // part-chooser predicate).
                            if verdict.detail.is_empty() {
                                "Only one shape".into()
                            } else {
                                verdict.detail.clone()
                            }
                        }
                        _ => format!(
                            "Cannot {}: {}",
                            verb.label(),
                            if verdict.detail.is_empty() {
                                verdict.reason.describe().to_string()
                            } else {
                                verdict.detail.clone()
                            }
                        ),
                    };
                    self.log(msg);
                    return Some(self.ui_flush(reg));
                }
                match verb {
                    VehVerb::Refill | VehVerb::Siphon | VehVerb::Unload => {
                        let Some(row) = view.parts_at_cursor.get(view.selected) else {
                            return Some(Vec::new());
                        };
                        let part_index = row.index;
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.mode = VehEditMode::ContentsList;
                            s.contents_verb = Some(verb);
                            s.contents_part_index = Some(part_index);
                            s.contents_cursor = 0;
                            s.contents_item = None;
                            s.amount_buffer.clear();
                        }
                        Some(self.ui_flush(reg))
                    }
                    VehVerb::Shape => {
                        let Some(row) = view.parts_at_cursor.get(view.selected) else {
                            return Some(Vec::new());
                        };
                        let part_index = row.index;
                        // Cursor starts on the current
                        // variant (upstream menu .select()).
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.mode = VehEditMode::ShapeList;
                            s.shape_part_index = Some(part_index);
                            s.shape_cursor = crate::veh_edit::shape_options(
                                match reg.def_by_string(
                                    crate::defs::Kind::VehiclePart,
                                    &row.string_id,
                                ) {
                                    Some(d) => d,
                                    None => return Some(Vec::new()),
                                },
                                &row.variant,
                            )
                            .iter()
                            .position(|o| o.current)
                            .unwrap_or(0);
                        }
                        Some(self.ui_flush(reg))
                    }
                    VehVerb::Install => {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.mode = VehEditMode::InstallList;
                            s.install_cursor = 0;
                            s.install_filter.clear();
                            s.install_tab = 0;
                            s.msg_scroll = 0;
                        }
                        Some(self.ui_flush(reg))
                    }
                    VehVerb::Repair | VehVerb::Remove => {
                        let Some(row) = view.parts_at_cursor.get(view.selected) else {
                            return Some(Vec::new());
                        };
                        let part_index = row.index;
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.mode = VehEditMode::Confirm;
                            s.pending = Some(PendingVehVerb {
                                verb,
                                part_index: Some(part_index),
                                install_def: None,
                            });
                        }
                        Some(self.ui_flush(reg))
                    }
                    VehVerb::Rename => {
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.mode = VehEditMode::TextEntry;
                            s.text_verb = Some(VehVerb::Rename);
                            s.text_part_index = None;
                            // Upstream rename starts empty.
                            s.text_buffer.clear();
                        }
                        Some(self.ui_flush(reg))
                    }
                    VehVerb::Label => {
                        let Some(row) = view.parts_at_cursor.get(view.selected) else {
                            return Some(Vec::new());
                        };
                        let (part_index, seed) =
                            (row.index, row.label.clone().unwrap_or_default());
                        if let Some(s) = self.ui.veh_edit_session_mut() {
                            s.mode = VehEditMode::TextEntry;
                            s.text_verb = Some(VehVerb::Label);
                            s.text_part_index = Some(part_index);
                            s.text_buffer = seed;
                        }
                        Some(self.ui_flush(reg))
                    }
                    _ => Some(Vec::new()),
                }
            }
        }
    }

    /// Commit rename/label text entry: no turn (upstream).
    /// Rename with empty text keeps the old name (upstream
    /// `if !name.empty()`); label commits even empty
    /// (upstream confirmed() sets the label, empty clears).
    fn commit_veh_text(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        use crate::veh_edit::VehVerb;
        let Some(session) = self.ui.veh_edit_session().cloned() else {
            return Vec::new();
        };
        let text = session.text_buffer.trim().to_string();
        if let Some(vehicle) = self
            .vehicles
            .iter_mut()
            .find(|v| v.id == session.vehicle_id)
        {
            match session.text_verb {
                Some(VehVerb::Rename) => {
                    if !text.is_empty() {
                        vehicle.name = text;
                    }
                }
                Some(VehVerb::Label) => {
                    if let Some(part) = session
                        .text_part_index
                        .and_then(|i| vehicle.parts.get_mut(i))
                    {
                        part.label = if text.is_empty() { None } else { Some(text) };
                    }
                }
                _ => {}
            }
        }
        if let Some(s) = self.ui.veh_edit_session_mut() {
            s.back_to_browse();
        }
        self.ui_flush(reg)
    }

    /// Commit the shape chooser: set the selected part's
    /// variant. Instant, no turn (upstream veh_shape runs
    /// no activity; the menu is cosmetic). Re-derives the
    /// option list at commitment; a stale target or a
    /// vehicle that started moving refuses with the
    /// upstream sentence and changes nothing.
    fn commit_veh_shape(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(session) = self.ui.veh_edit_session().cloned() else {
            return Vec::new();
        };
        let view = match self.veh_edit_view(reg) {
            Some(v) => v,
            None => return Vec::new(),
        };
        let Some(shape) = view.shape else {
            if let Some(s) = self.ui.veh_edit_session_mut() {
                s.back_to_browse();
            }
            return self.ui_flush(reg);
        };
        let Some(option) = shape.options.get(shape.cursor).cloned() else {
            return Vec::new();
        };
        let mut log_line = String::new();
        if let Some(vehicle) = self
            .vehicles
            .iter_mut()
            .find(|v| v.id == session.vehicle_id)
        {
            if vehicle.velocity.abs() > 100
                || self.controlling_vehicle == Some(vehicle.id)
            {
                log_line = "You can't change shape on a moving vehicle.".into();
            } else if let Some(part) = vehicle.parts.get_mut(shape.part_index) {
                part.variant = option.variant_id.clone();
                log_line = format!(
                    "The {} is now {} ({}).",
                    shape.part_name, option.label, option.symbol
                );
            }
        }
        if !log_line.is_empty() {
            self.log(log_line);
        }
        if let Some(s) = self.ui.veh_edit_session_mut() {
            s.back_to_browse();
        }
        self.ui_flush(reg)
    }

    /// Consume allocated components + base item: carried
    /// units first, then ground piles within the crafting
    /// radius (confirm_craft precedent — crafting
    /// inventory is carried + nearby ground).
    fn consume_veh_items(&mut self, reg: &DefRegistry, items: &[(String, i64)]) {
        let player = self.player_pos();
        for (sid, n) in items {
            let item_id = reg.id_of(crate::defs::Kind::Item, sid);
            let mut remaining = *n;
            while remaining > 0 && self.carried_remove_one(item_id) {
                remaining -= 1;
            }
            if remaining > 0 {
                if let Some(p) = player {
                    for dx in -6..=6 {
                        for dy in -6..=6 {
                            if remaining <= 0 {
                                break;
                            }
                            let taken = self.remove_tile_item(
                                [p[0] + dx, p[1] + dy, p[2]],
                                item_id,
                                remaining.min(u16::MAX as i64) as u16,
                            );
                            remaining -= taken as i64;
                        }
                    }
                }
            }
        }
        self.prune_designations();
    }

    /// Execute a confirmed core verb (slice 2): ONE shared
    /// rules path for install/remove/repair. Re-derives the
    /// confirm summary + allocation at commitment (never
    /// trusts stale verdicts), refuses with the named
    /// reason and no turn when anything no longer holds,
    /// else consumes, mutates, and elapses the requirement
    /// time as one atomic turn cost (D3=A; world ticks per
    /// second through flush_turn). Session stays open in
    /// Browse afterwards (upstream returns to the menu);
    /// removing the last part closes it (vehicle gone).
    fn execute_veh_verb(
        &mut self,
        reg: &DefRegistry,
        pending: &crate::veh_edit::PendingVehVerb,
    ) -> Vec<MessageT> {
        use crate::defs::Kind;
        use crate::veh_edit::{
            allocate_requirement, breaks_into_yields, build_confirm, durability_of,
            remove_yields, repair_requirement, CantDoReason, VehVerb,
        };
        let Some(session) = self.ui.veh_edit_session().cloned() else {
            return Vec::new();
        };
        let (have, qualities, _dark) = self.craft_view_data(reg);
        let Some(vehicle) = self
            .vehicles
            .iter()
            .find(|v| v.id == session.vehicle_id)
            .cloned()
        else {
            self.ui.close_vehicle_interact();
            return self.ui_flush(reg);
        };
        let moving = vehicle.velocity.abs() > 100
            || self.controlling_vehicle == Some(vehicle.id);
        let Some(summary) = build_confirm(
            reg,
            &vehicle,
            session.cursor_mount,
            pending,
            &self.player_skills,
            &have,
            &qualities,
            moving,
        ) else {
            return Vec::new();
        };
        if summary.reason != CantDoReason::CanDo {
            self.log(format!(
                "Cannot {}: {}",
                pending.verb.label(),
                summary.detail
            ));
            if let Some(s) = self.ui.veh_edit_session_mut() {
                s.back_to_browse();
            }
            return self.ui_flush(reg);
        }

        // Resolve requirement + yields per verb, then the
        // shared consume/mutate/time tail.
        let mut consume: Vec<(String, i64)> = Vec::new();
        let mut yields: Vec<(String, i64)> = Vec::new();
        let req_owned;
        match pending.verb {
            VehVerb::Install => {
                let sid = pending.install_def.clone().unwrap_or_default();
                let Some(def) = reg.def_by_string(Kind::VehiclePart, &sid) else {
                    return Vec::new();
                };
                let item = def
                    .vpart
                    .as_ref()
                    .and_then(|v| v.item.clone())
                    .unwrap_or_default();
                req_owned = def
                    .vpart
                    .as_ref()
                    .and_then(|v| v.requirements.as_ref())
                    .and_then(|r| r.install.clone());
                let alloc = allocate_requirement(
                    req_owned.as_ref(),
                    &self.player_skills,
                    &have,
                    &qualities,
                    &[(item.clone(), 1)],
                );
                let Ok(alloc) = alloc else {
                    return Vec::new(); // summary already gated
                };
                consume.push((item, 1));
                consume.extend(alloc.components);
            }
            VehVerb::Repair => {
                let idx = pending.part_index.unwrap_or(usize::MAX);
                let Some(part) = vehicle.parts.get(idx) else {
                    return Vec::new();
                };
                let Some(def) = reg.def_by_id(Kind::VehiclePart, part.vpart) else {
                    return Vec::new();
                };
                req_owned = match repair_requirement(def, part) {
                    Ok(r) => r,
                    Err(_) => return Vec::new(),
                };
                let extra: Vec<(String, i64)> = if part.hp <= 0 {
                    def.vpart
                        .as_ref()
                        .and_then(|v| v.item.clone())
                        .map(|i| vec![(i, 1)])
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let alloc = allocate_requirement(
                    req_owned.as_ref(),
                    &self.player_skills,
                    &have,
                    &qualities,
                    &extra,
                );
                let Ok(alloc) = alloc else {
                    return Vec::new();
                };
                consume.extend(extra);
                consume.extend(alloc.components);
                if part.hp <= 0 {
                    yields = breaks_into_yields(def);
                }
            }
            VehVerb::Remove => {
                let idx = pending.part_index.unwrap_or(usize::MAX);
                let Some(part) = vehicle.parts.get(idx) else {
                    return Vec::new();
                };
                let Some(def) = reg.def_by_id(Kind::VehiclePart, part.vpart) else {
                    return Vec::new();
                };
                req_owned = def
                    .vpart
                    .as_ref()
                    .and_then(|v| v.requirements.as_ref())
                    .and_then(|r| r.removal.clone());
                let alloc = allocate_requirement(
                    req_owned.as_ref(),
                    &self.player_skills,
                    &have,
                    &qualities,
                    &[],
                );
                let Ok(alloc) = alloc else {
                    return Vec::new();
                };
                consume.extend(alloc.components);
                yields = remove_yields(reg, part);
            }
            _ => return Vec::new(),
        }

        // D8=A capacity: yields join carried; refuse over
        // capacity naming the item that does not fit,
        // before consuming anything. Net of consumed
        // carried weight is not credited (assistant
        // default: components may come from the ground, so
        // only the yield side is charged).
        if !yields.is_empty() {
            let weight_of = |sid: &str| -> u64 {
                reg.def_by_string(Kind::Item, sid)
                    .and_then(|d| d.item.as_ref())
                    .and_then(|i| i.weight_g)
                    .unwrap_or(0)
            };
            let carried_w = self.carried_weight_g(reg);
            let capacity = self.weight_capacity_g();
            let mut running = carried_w;
            for (sid, n) in &yields {
                running += weight_of(sid) * (*n).max(0) as u64;
                if running > capacity {
                    let name = reg
                        .def_by_string(Kind::Item, sid)
                        .map(|d| {
                            if d.name.is_empty() {
                                d.string_id.clone()
                            } else {
                                d.name.clone()
                            }
                        })
                        .unwrap_or_else(|| sid.clone());
                    self.log(format!(
                        "You cannot carry the {name}; removing it would exceed your carrying capacity."
                    ));
                    if let Some(s) = self.ui.veh_edit_session_mut() {
                        s.back_to_browse();
                    }
                    return self.ui_flush(reg);
                }
            }
        }

        self.consume_veh_items(reg, &consume);
        for (sid, n) in &yields {
            let item_id = reg.id_of(Kind::Item, sid);
            if item_id != 0 {
                for _ in 0..*n {
                    self.carried_add(item_id);
                }
            }
        }

        // Mutate the vehicle.
        let mut log_line = String::new();
        let mut vehicle_gone = false;
        if let Some(vehicle) = self
            .vehicles
            .iter_mut()
            .find(|v| v.id == session.vehicle_id)
        {
            match pending.verb {
                VehVerb::Install => {
                    let sid = pending.install_def.clone().unwrap_or_default();
                    if let Some(def) = reg.def_by_string(Kind::VehiclePart, &sid) {
                        let durability = durability_of(Some(def));
                        vehicle.parts.push(crate::world::VehiclePartState {
                            vpart: def.id,
                            mount: session.cursor_mount,
                            hp: durability,
                            durability,
                            flags: 0,
                            contents: Default::default(),
                            label: None,
                            // Upstream install: variant =
                            // variant_default, then the shape
                            // menu opens when variants > 1
                            // (complete_vehicle); the session
                            // seating is in execute_veh_verb's
                            // tail.
                            variant: def
                                .vpart
                                .as_ref()
                                .map(|info| info.variant_default.clone())
                                .unwrap_or_default(),
                        });
                        let name = if def.name.is_empty() {
                            def.string_id.clone()
                        } else {
                            def.name.clone()
                        };
                        log_line = format!(
                            "You install a {name} into the {}.",
                            vehicle.name
                        );
                    }
                }
                VehVerb::Repair => {
                    let idx = pending.part_index.unwrap_or(usize::MAX);
                    if let Some(part) = vehicle.parts.get_mut(idx) {
                        let broken = part.hp <= 0;
                        part.hp = part.durability;
                        let name = reg
                            .def_by_id(Kind::VehiclePart, part.vpart)
                            .map(|d| {
                                if d.name.is_empty() {
                                    d.string_id.clone()
                                } else {
                                    d.name.clone()
                                }
                            })
                            .unwrap_or_default();
                        log_line = if broken {
                            format!("You replace the {}'s {name}.", vehicle.name)
                        } else {
                            format!("You repair the {}'s {name}.", vehicle.name)
                        };
                    }
                }
                VehVerb::Remove => {
                    let idx = pending.part_index.unwrap_or(usize::MAX);
                    if idx < vehicle.parts.len() {
                        let part = vehicle.parts.remove(idx);
                        let name = reg
                            .def_by_id(Kind::VehiclePart, part.vpart)
                            .map(|d| {
                                if d.name.is_empty() {
                                    d.string_id.clone()
                                } else {
                                    d.name.clone()
                                }
                            })
                            .unwrap_or_default();
                        log_line = if part.hp <= 0 {
                            format!(
                                "You remove the broken {name} from the {}.",
                                vehicle.name
                            )
                        } else {
                            format!("You remove the {name} from the {}.", vehicle.name)
                        };
                        vehicle_gone = vehicle.parts.is_empty();
                    }
                }
                _ => {}
            }
        }
        if !log_line.is_empty() {
            self.log(log_line);
        }
        if vehicle_gone {
            self.vehicles.retain(|v| v.id != session.vehicle_id);
            self.ui.close_vehicle_interact();
        } else if let Some(s) = self.ui.veh_edit_session_mut() {
            s.back_to_browse();
            s.selected = 0;
            // Upstream complete_vehicle: installing a part
            // with >1 variants opens the shape menu on the
            // new part (Esc keeps variant_default).
            if pending.verb == VehVerb::Install {
                if let Some(sid) = &pending.install_def {
                    if let Some(def) =
                        reg.def_by_string(crate::defs::Kind::VehiclePart, sid)
                    {
                        let opts = crate::veh_edit::shape_options(
                            def,
                            &def.vpart
                                .as_ref()
                                .map(|i| i.variant_default.clone())
                                .unwrap_or_default(),
                        );
                        if opts.len() > 1 {
                            if let Some(vehicle) = self
                                .vehicles
                                .iter()
                                .find(|v| v.id == session.vehicle_id)
                            {
                                if let Some(idx) = vehicle
                                    .parts
                                    .iter()
                                    .rposition(|p| {
                                        p.vpart == def.id
                                            && p.mount == session.cursor_mount
                                    })
                                {
                                    s.mode = crate::veh_edit::VehEditMode::ShapeList;
                                    s.shape_part_index = Some(idx);
                                    s.shape_cursor = opts
                                        .iter()
                                        .position(|o| o.current)
                                        .unwrap_or(0);
                                }
                            }
                        }
                    }
                }
            }
        }
        // D3=A: requirement time elapses atomically, world
        // ticks per second. Timeless requirement = 1s
        // minimum (crafting precedent); clamp a day.
        let secs = summary.time_seconds.clamp(1, 86_400);
        self.set_turn_seconds(secs as i32);
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Execute a contents verb (slice 4): refill / siphon /
    /// unload through the same centralized dispatch.
    /// Re-derives verdict + bounds at commitment (never
    /// trusts stale rows), clamps the amount to the exact
    /// max, conserves charges (carried units <-> part
    /// charges, 1 unit = 1 charge — crafting precedent),
    /// capacity-checks yields naming the item (D8 shape),
    /// and elapses 1 second per charge/unit moved (plan
    /// §2.6 transfer precedent; upstream refill activity
    /// time is 0 and siphon/unload are instant — declared
    /// bounded model, time is never free here).
    fn execute_veh_contents(
        &mut self,
        reg: &DefRegistry,
        amount: Option<i64>,
    ) -> Vec<MessageT> {
        use crate::defs::Kind;
        use crate::veh_edit::{contents_verdict, CantDoReason, FuelContents, VehVerb};
        let Some(session) = self.ui.veh_edit_session().cloned() else {
            return Vec::new();
        };
        let (Some(verb), Some(part_index)) =
            (session.contents_verb, session.contents_part_index)
        else {
            return Vec::new();
        };
        let refuse = |world: &mut Self, msg: String| {
            world.log(msg);
            if let Some(s) = world.ui.veh_edit_session_mut() {
                s.back_to_browse();
            }
            world.ui_flush(reg)
        };
        let (have, qualities, _dark) = self.craft_view_data(reg);
        let Some(vehicle) = self
            .vehicles
            .iter()
            .find(|v| v.id == session.vehicle_id)
            .cloned()
        else {
            self.ui.close_vehicle_interact();
            return self.ui_flush(reg);
        };
        if vehicle.velocity.abs() > 100 || self.controlling_vehicle == Some(vehicle.id) {
            return refuse(self, format!("You can't {} a moving vehicle.", verb.label()));
        }
        let (reason, detail) =
            contents_verdict(reg, &vehicle, Some(part_index), verb, &have, &qualities);
        if reason != CantDoReason::CanDo {
            return refuse(self, format!("Cannot {}: {detail}", verb.label()));
        }
        let view = match self.veh_edit_view(reg) {
            Some(v) => v,
            None => return Vec::new(),
        };
        let Some(contents) = view.contents else {
            return Vec::new();
        };
        let part = &vehicle.parts[part_index];
        let part_name = reg
            .def_by_id(Kind::VehiclePart, part.vpart)
            .map(|d| {
                if d.name.is_empty() {
                    d.string_id.clone()
                } else {
                    d.name.clone()
                }
            })
            .unwrap_or_default();

        // Resolve (consume, yields, moved) per verb. Yields
        // are capacity-checked before anything moves.
        let mut consume: Vec<(String, i64)> = Vec::new();
        let mut yields: Vec<(String, i64)> = Vec::new();
        let moved: i64;
        let log_line: String;
        match verb {
            VehVerb::Refill => {
                let Some(item) = session.contents_item.clone() else {
                    return Vec::new();
                };
                let Some(option) = contents.options.iter().find(|o| o.item == item) else {
                    return refuse(self, format!("Cannot refill: no {item} on hand"));
                };
                moved = amount.unwrap_or(option.max_amount).clamp(0, option.max_amount);
                if moved <= 0 {
                    return refuse(self, "Nothing to refill.".into());
                }
                consume.push((item.clone(), moved));
                log_line = format!(
                    "You refill the {}'s {part_name} with {moved} charges of {item}.",
                    vehicle.name
                );
                // Mutate after capacity check below (no yields).
                self.consume_veh_items(reg, &consume);
                if let Some(v) = self.vehicles.iter_mut().find(|v| v.id == session.vehicle_id) {
                    let p = &mut v.parts[part_index];
                    let is_turret = reg
                        .def_by_id(Kind::VehiclePart, p.vpart)
                        .is_some_and(|d| d.flags.iter().any(|f| f == "TURRET"));
                    let slot = if is_turret {
                        &mut p.contents.ammo
                    } else {
                        &mut p.contents.fuel
                    };
                    match slot {
                        Some(f) if f.item == item => f.charges += moved,
                        _ => {
                            *slot = Some(FuelContents {
                                item: item.clone(),
                                charges: moved,
                            })
                        }
                    }
                }
            }
            VehVerb::Siphon => {
                let Some(container) = session.contents_item.clone() else {
                    return Vec::new();
                };
                let Some(option) = contents.options.iter().find(|o| o.item == container)
                else {
                    return refuse(
                        self,
                        "Cannot siphon: no container on hand to siphon into".into(),
                    );
                };
                moved = amount.unwrap_or(option.max_amount).clamp(0, option.max_amount);
                if moved <= 0 {
                    return refuse(self, "Nothing to siphon.".into());
                }
                let fuel_item = part
                    .contents
                    .fuel
                    .as_ref()
                    .map(|f| f.item.clone())
                    .unwrap_or_default();
                yields.push((fuel_item.clone(), moved));
                log_line = format!(
                    "You siphon {moved} charges of {fuel_item} from the {}'s {part_name}.",
                    vehicle.name
                );
                if let Some(msg) = self.veh_yield_capacity_refusal(reg, &yields) {
                    return refuse(self, msg);
                }
                if let Some(v) = self.vehicles.iter_mut().find(|v| v.id == session.vehicle_id) {
                    let p = &mut v.parts[part_index];
                    if let Some(f) = &mut p.contents.fuel {
                        f.charges = (f.charges - moved).max(0);
                    }
                }
            }
            VehVerb::Unload => {
                yields = contents
                    .options
                    .iter()
                    .map(|o| (o.item.clone(), o.max_amount))
                    .collect();
                moved = yields.iter().map(|(_, n)| *n).sum();
                if moved <= 0 {
                    return refuse(self, "Nothing to unload.".into());
                }
                log_line = format!(
                    "You unload the {}'s {part_name}.",
                    vehicle.name
                );
                if let Some(msg) = self.veh_yield_capacity_refusal(reg, &yields) {
                    return refuse(self, msg);
                }
                if let Some(v) = self.vehicles.iter_mut().find(|v| v.id == session.vehicle_id) {
                    let p = &mut v.parts[part_index];
                    p.contents.cargo.clear();
                    p.contents.ammo = None;
                    let is_reactor = reg
                        .def_by_id(Kind::VehiclePart, p.vpart)
                        .is_some_and(|d| d.flags.iter().any(|f| f == "REACTOR"));
                    if is_reactor {
                        p.contents.fuel = None;
                    }
                }
            }
            _ => return Vec::new(),
        }
        for (sid, n) in &yields {
            let item_id = reg.id_of(Kind::Item, sid);
            if item_id != 0 {
                for _ in 0..*n {
                    self.carried_add(item_id);
                }
            }
        }
        self.log(log_line);
        if let Some(s) = self.ui.veh_edit_session_mut() {
            s.back_to_browse();
        }
        self.set_turn_seconds(moved.clamp(1, 86_400) as i32);
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// D8 capacity check for contents yields: Some(refusal
    /// naming the item that does not fit) or None.
    fn veh_yield_capacity_refusal(
        &self,
        reg: &DefRegistry,
        yields: &[(String, i64)],
    ) -> Option<String> {
        let mut running = self.carried_weight_g(reg);
        let capacity = self.weight_capacity_g();
        for (sid, n) in yields {
            let weight = reg
                .def_by_string(crate::defs::Kind::Item, sid)
                .and_then(|d| d.item.as_ref())
                .and_then(|i| i.weight_g)
                .unwrap_or(0);
            running += weight * (*n).max(0) as u64;
            if running > capacity {
                let name = reg
                    .def_by_string(crate::defs::Kind::Item, sid)
                    .map(|d| {
                        if d.name.is_empty() {
                            d.string_id.clone()
                        } else {
                            d.name.clone()
                        }
                    })
                    .unwrap_or_else(|| sid.clone());
                return Some(format!(
                    "You cannot carry the {name}; unloading it would exceed your carrying capacity."
                ));
            }
        }
        None
    }

    /// Craft the selected recipe (slice 3 — Joey reversed
    /// parity D2=A display-only, 2026-12-08: "it should
    /// show the crafting button. We should add that to the
    /// sim"). The ONE execution path: Classic Enter and
    /// the Modern Craft button (which sends Enter) both
    /// land here — same checks, same consumption, same
    /// turn cost, same message.
    ///
    /// Bounded faithful scope, named decisions:
    /// - Requirements are `ui::craft_requirements`, the
    ///   same evaluation the verdict / detail pane / button
    ///   read: components allocated cumulatively from
    ///   carried + ground piles within the crafting radius
    ///   (CDDA's crafting inventory; consumption takes
    ///   carried units first, then nearby ground units —
    ///   wielded/worn designations prune if their stack
    ///   empties, as every carried mutation does), tools
    ///   present, qualities at level, light enough unless
    ///   BLIND_EASY.
    /// - Tools are not consumed and charges are not spent
    ///   (no charge model — the P4 simplification).
    /// - Skill IS checked (the skill model, Joey
    ///   2026-12-08): level in `skill_used` must meet
    ///   `difficulty`. There is no failure roll, XP gain,
    ///   or learning yet — named follow-ups.
    /// - Time: the recipe's `time_seconds` is the turn
    ///   span (1 turn = 1 second; the reading/wait
    ///   `set_turn_seconds` mechanism, so fields and
    ///   creatures tick per elapsed second). No
    ///   interruptible activity. Batch (`b`, slice 2)
    ///   scales components/result/time linearly (no
    ///   batch_time_factors in defs — declared). Times clamp to
    ///   a day like reading/wait (the corpus max is ~56
    ///   days; an activity system is the follow-up), and
    ///   a timeless recipe takes the 1-second minimum.
    /// - Result: one unit into carried (the corpus has no
    ///   result-count/charges/byproduct fields — named
    ///   data gap), regardless of capacity (the sim
    ///   enforces no carry cap anywhere; overweight only
    ///   slows the player).
    /// - Refusal: nothing consumed, no turn, message
    ///   naming everything missing. In Modern the attempt
    ///   also opens the requirements menu over the crafting
    ///   screen (Joey 2026-12-08), grouped Skills /
    ///   Materials / Tools; Classic keeps the message only
    ///   (same capability, presentation differs). The menu
    ///   stays open either way (CDDA returns to the
    ///   crafting screen after a craft; batch mode stays
    ///   up at the same size until `b` exits it).
    fn confirm_craft(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let view = self.ui_view(reg);
        let Some(recipe) = self.ui.craft_selected_recipe(&view) else {
            return Vec::new();
        };
        // Batch (slice 2, CRA-08): size from the shared
        // state machine (`b` batch mode; 1 outside it).
        // Components/result/time scale linearly — defs
        // carry no batch_time_factors, so CDDA's batch
        // time discount is not invented (declared in
        // ui::craft_requirements_batch). Insufficient
        // components for the FULL batch refuse below with
        // the scaled need named; no partial batch.
        let batch = self.ui.craft_batch_size();
        let req = crate::ui::craft_requirements_batch(&recipe, &view, batch);
        if !req.can_craft {
            self.log(format!(
                "You cannot craft the {}: missing {}.",
                recipe.result_name,
                req.missing.join(", ")
            ));
            // Modern: the attempt opens the requirements
            // menu (the message still fires for the log).
            // Classic: message only, look unchanged.
            self.ui.open_craft_requirements();
            return self.ui_flush(reg);
        }
        // Consume the allocated components: re-derive the
        // allocation (first covered alternative per group,
        // cumulative) and take carried units first, then
        // ground units within the crafting radius.
        let mut working = view.craft_have.clone();
        let player = self.player_pos();
        for group in &recipe.components {
            let chosen = group
                .iter()
                .find(|(id, _, n)| {
                    working.get(id).copied().unwrap_or(0) as i64
                        >= (*n).max(1) * batch as i64
                })
                .cloned();
            let Some((sid, _, n)) = chosen else {
                // Requirements said craftable; allocation
                // cannot disagree (same evaluation).
                continue;
            };
            let need = n.max(1) * batch as i64;
            if let Some(entry) = working.get_mut(&sid) {
                *entry = entry.saturating_sub(need as u32);
            }
            let item_id = reg.id_of(Kind::Item, &sid);
            let mut remaining = need;
            while remaining > 0 && self.carried_remove_one(item_id) {
                remaining -= 1;
            }
            if remaining > 0 {
                if let Some(p) = player {
                    for dx in -6..=6 {
                        for dy in -6..=6 {
                            if remaining <= 0 {
                                break;
                            }
                            let pos = [p[0] + dx, p[1] + dy, p[2]];
                            let taken = self.remove_tile_item(
                                pos,
                                item_id,
                                remaining.min(u16::MAX as i64) as u16,
                            );
                            remaining -= taken as i64;
                        }
                    }
                }
            }
        }
        self.prune_designations();
        let result_id = reg.id_of(Kind::Item, &recipe.result);
        if result_id != 0 {
            for _ in 0..batch {
                self.carried_add(result_id);
            }
        }
        // Slice 5 diary hook: crafts recorded centrally.
        self.diary
            .record_craft(self.game_turn, &recipe.result_name, batch);
        if batch > 1 {
            self.log(format!(
                "You craft the {} x{batch}.",
                recipe.result_name
            ));
        } else {
            self.log_you_item("craft", &recipe.result_name, MsgCategory::PlayerAction, false);
        }
        let secs = (recipe.time_seconds.unwrap_or(1) * batch as i64).clamp(1, 86_400);
        self.set_turn_seconds(secs as i32);
        // The list must rebuild against the new inventory
        // (have-counts, craftable tier) on the next publish.
        self.ui.invalidate_craft_cache();
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Confirm the wait/sleep picker (Lane M2): the chosen
    /// duration becomes the turn's length, so the clock
    /// advances through the ordinary turn engine (fields,
    /// vehicles, visibility, creatures all tick per elapsed
    /// second, as for any long turn). Sleep is the same
    /// mechanism with its own opening line — the named
    /// simplification: nothing interrupts it (the sim's
    /// creature AI has no wake-up rule; docs §3.2).
    fn confirm_wait(&mut self, reg: &DefRegistry, key_code: i32) -> Vec<MessageT> {
        let entries = self.wait_entry_list();
        let chosen = if key_code == ui_share::input::KEY_ENTER {
            entries.get(self.ui.cursor()).cloned()
        } else {
            let ch = char::from_u32(key_code as u32);
            entries.iter().find(|e| Some(e.key) == ch).cloned()
        };
        let Some(entry) = chosen else {
            return Vec::new();
        };
        let sleep = self.ui.wait_sleep();
        let pos = self.player_pos();
        self.ui.open(UiState::Gameplay, pos);
        if sleep {
            self.log("You fall asleep.");
        }
        self.set_turn_seconds(entry.seconds.clamp(1, 86_400) as i32);
        let mut msgs = self.flush_turn(reg);
        msgs.extend(self.ui_flush(reg));
        msgs
    }

    /// Unwield (the Wield selector's "Nothing" row): the
    /// wielded stack returns to plain carried. No-op (no
    /// turn) when the hands are already empty.
    fn exec_unwield(&mut self, reg: &DefRegistry) -> bool {
        let Some(wid) = self.wielded_item() else {
            return false;
        };
        self.set_wielded(None);
        let name = Self::item_display_name(reg, wid);
        self.log_you_item("unwield", &name, MsgCategory::Item, false);
        true
    }

    /// Execute one verb on one carried stack (Lane M2b).
    /// Returns true when the execution happened (the caller
    /// flushes the one turn); a gated verb logs CDDA's
    /// refusal and returns false (no turn). The per-verb
    /// rules and their named simplifications are docs/test-
    /// sim-engine.md §3.2's M2b section; in brief:
    ///  - Wield: the designation moves to this stack (the
    ///    old wielded stack is plain carried again — a swap
    ///    is just the designation moving).
    ///  - Wear / TakeOff: gated on the def's armor portions
    ///    and the worn set.
    ///  - Consume: one unit leaves carried. The comestible
    ///    summary's calories are REPORTED in the log line
    ///    from the def data — the sim has no hunger/thirst/
    ///    morale model, so nothing else is applied (fun and
    ///    health effects likewise unmodelled, declared).
    ///  - Apply: gated on `use_actions`. The effect is the
    ///    message + turn; a charges-bearing tool (per-use
    ///    charge cost on its tool summary, or charges on the
    ///    item) is consumed by the use, an unpowered tool is
    ///    not.
    ///  - Read: gated on the book summary; the turn lasts
    ///    the book's `time_seconds` (60 s fallback when the
    ///    summary carries none); the book is not consumed.
    ///  - Disassemble: resolves through `disassemble_recipe`
    ///    (reverse crafting lookup — the uncraft corpus was
    ///    never imported); yields are the first alternative
    ///    of each component group, joining carried as new
    ///    stacks.
    /// Throw and Drop never reach here (targeting / the
    /// shared drop rule own them).
    fn exec_verb(&mut self, reg: &DefRegistry, verb: ItemVerb, id: u32) -> bool {
        let name = Self::item_display_name(reg, id);
        let info = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref());
        match verb {
            ItemVerb::Wield => {
                if self.wielded_item() == Some(id) {
                    return false;
                }
                self.set_wielded(Some(id));
                self.log_you_item("wield", &name, MsgCategory::Item, false);
                true
            }
            ItemVerb::Wear => {
                if !info.is_some_and(|it| !it.armor.is_empty()) {
                    self.log(format!("You cannot wear the {name}."));
                    return false;
                }
                if self.is_worn(id) {
                    return false;
                }
                self.set_worn(id, true);
                self.log_you_item("wear", &name, MsgCategory::Item, false);
                true
            }
            ItemVerb::TakeOff => {
                if !self.is_worn(id) {
                    return false;
                }
                self.set_worn(id, false);
                self.log_you_item("take off", &name, MsgCategory::Item, false);
                true
            }
            ItemVerb::Consume => {
                let Some(com) = info.and_then(|it| it.comestible.as_ref()) else {
                    self.log(format!("You cannot consume the {name}."));
                    return false;
                };
                let word = match com.comestible_type.as_deref() {
                    Some("DRINK") => "drink",
                    Some("FOOD") => "eat",
                    _ => "consume",
                };
                let kcal = com.calories;
                if !self.carried_remove_one(id) {
                    return false;
                }
                self.prune_designations();
                match kcal {
                    Some(k) => self.log_entry(
                        MsgClass::Neutral,
                        MsgCategory::Item,
                        false,
                        vec![
                            LogSegment::new("You", MsgSegKind::Player),
                            LogSegment::plain(format!(" {word} the ")),
                            LogSegment::new(name.clone(), MsgSegKind::Item),
                            LogSegment::plain(format!(" ({k} kcal).")),
                        ],
                    ),
                    None => self.log_you_item(word, &name, MsgCategory::Item, false),
                }
                true
            }
            ItemVerb::Apply => {
                let Some(it) = info else {
                    return false;
                };
                if it.use_actions.is_empty() {
                    return false;
                }
                let charged = it
                    .tool
                    .as_ref()
                    .is_some_and(|t| t.charges_per_use.is_some())
                    || it.charges.is_some();
                if charged {
                    if !self.carried_remove_one(id) {
                        return false;
                    }
                    self.prune_designations();
                }
                self.log_you_item("use", &name, MsgCategory::PlayerAction, false);
                true
            }
            ItemVerb::Read => {
                let Some(book) = info.and_then(|it| it.book.as_ref()) else {
                    self.log(format!("You cannot read the {name}."));
                    return false;
                };
                let secs = book.time_seconds.unwrap_or(60);
                self.log_you_item("read", &name, MsgCategory::PlayerAction, false);
                self.set_turn_seconds(secs.clamp(1, 86_400) as i32);
                true
            }
            ItemVerb::Disassemble => {
                let Some(recipe) = self.disassemble_recipe(reg, id) else {
                    // CDDA's own refusal (crafting.cpp
                    // can_disassemble).
                    self.log("You cannot disassemble this.");
                    return false;
                };
                // Yields resolve BEFORE the unit is removed:
                // the first alternative of each component
                // group, at its listed count.
                let mut yields: Vec<(u32, i64)> = Vec::new();
                for group in &recipe.components {
                    if let Some((sid, n)) = group.first() {
                        let yid = reg.id_of(Kind::Item, sid);
                        if yid != 0 {
                            yields.push((yid, *n));
                        }
                    }
                }
                if !self.carried_remove_one(id) {
                    return false;
                }
                for (yid, n) in yields {
                    for _ in 0..n.max(0) {
                        self.carried_add(yid);
                    }
                }
                self.prune_designations();
                self.log_you_item("disassemble", &name, MsgCategory::PlayerAction, false);
                true
            }
            ItemVerb::Throw | ItemVerb::Drop => false,
        }
    }

    /// The throw rule (Lane M2b): one unit of the stack
    /// leaves carried and lands as a ground stack on the
    /// target tile (the P3 ground model); a creature on the
    /// tile takes the sim's fixed player-attack damage
    /// (`PLAYER_MELEE_DAMAGE`, the bump attack's constant)
    /// with a HitFlash — no new ballistics model. Refusals
    /// (no turn): beyond `TARGET_MAX_RANGE`, or a target
    /// tile that is not passable and holds no creature
    /// ("something in the way" — the item cannot land
    /// there).
    fn exec_throw(&mut self, reg: &DefRegistry, id: u32, target: [i32; 3]) -> bool {
        let name = Self::item_display_name(reg, id);
        let Some(pos) = self.player_pos() else {
            return false;
        };
        let (dx, dy) = (target[0] - pos[0], target[1] - pos[1]);
        if dx * dx + dy * dy > TARGET_MAX_RANGE * TARGET_MAX_RANGE {
            self.log("That is too far away to throw.");
            return false;
        }
        let creature = self.creature_id_at(target);
        if creature.is_none() && !self.passable(reg, target) {
            self.log("There is something in the way.");
            return false;
        }
        if !self.carried_remove_one(id) {
            return false;
        }
        // The flight draws even on a miss (D2/D3): the
        // projectile is one event, shooter -> impact tile,
        // slower than a bullet (~80 ms/tile). The impact flash
        // is delayed by the flight time: it appears when the
        // rock arrives, not when the throw starts.
        let flight_ms = thrown_duration_ms(flight_len(pos, target));
        if projectile_visible(pos, target, self.player_pos(), &self.visible_tiles()) {
            self.push_effect(projectile_event(
                "thrown",
                pos,
                target,
                flight_ms,
            ));
        }
        // Action line before the result line (BG3 log
        // order: fire/throw, then the hit it caused).
        self.log_you_item("throw", &name, MsgCategory::PlayerAction, true);
        if let Some(zid) = creature {
            let target_name = self.entity_display_name(reg, zid);
            let killed = self.damage_entity(reg, zid, PLAYER_MELEE_DAMAGE);
            self.log_player_hit(&target_name, PLAYER_MELEE_DAMAGE, killed);
            self.push_effect(hit_flash(target, flight_ms));
        }
        // The thrown item lands on the target tile — on a
        // hit, the creature's tile keeps it (CDDA drops the
        // projectile at the impact point).
        if !self.add_tile_item(target, id, 1) {
            self.carried_add(id);
        }
        self.prune_designations();
        true
    }

    /// The fire rule (Lane M2b + slice 9 dispersion):
    /// re-run the gun/ammo gate (a refusal here spends
    /// no turn and no round), consume the round(s), and
    /// resolve each round through the bounded
    /// dispersion model (aim.rs): a seeded uniform roll
    /// in [0, recoil] arcmin, missed_by_tiles =
    /// range * tan(roll); the target creature is hit
    /// iff missed_by < 1 tile, a miss impacts
    /// perpendicular at round(missed_by) tiles (seeded
    /// side) and can hit a creature there instead.
    /// Burst rounds after the first degrade recoil by
    /// the declared flat step. No blocking model: the
    /// round passes intervening tiles (declared, as
    /// before). Range is the shared TARGET_MAX_RANGE cap.
    fn exec_fire(&mut self, reg: &DefRegistry, target: [i32; 3]) -> bool {
        let (wid, ammo_idx) = match self.wielded_gun_ammo(reg) {
            Ok(v) => v,
            Err(msg) => {
                self.log(msg);
                return false;
            }
        };
        let Some(pos) = self.player_pos() else {
            return false;
        };
        let (dx, dy) = (target[0] - pos[0], target[1] - pos[1]);
        if dx * dx + dy * dy > TARGET_MAX_RANGE * TARGET_MAX_RANGE {
            self.log("That is too far away to shoot.");
            return false;
        }
        let (ammo_id, ammo_count) = self.carried_items()[ammo_idx];
        // Slice 6 (TAR-07): burst mode fires up to 3
        // rounds from the selected stack in the one turn.
        let rounds = if self.fire_burst {
            (ammo_count as usize).min(3)
        } else {
            1
        };
        let mut fired = 0usize;
        for _ in 0..rounds {
            if self.carried_remove_one(ammo_id) {
                fired += 1;
            }
        }
        if fired == 0 {
            return false;
        }
        self.prune_designations();
        // Slice 9: resolve every round's dispersion
        // before effects/logging, in round order (the
        // seeded draw order is part of the model).
        let range = ((dx * dx + dy * dy) as f32).sqrt();
        let target_creature = self.creature_id_at(target);
        let mut impacts: Vec<[i32; 3]> = Vec::new();
        // (creature id, hits) in first-hit order.
        let mut hits: Vec<(u64, i32, [i32; 3])> = Vec::new();
        let mut missed_creature = false;
        for round in 0..fired {
            let recoil = (self.aim.recoil
                + crate::aim::BURST_RECOIL_PER_ROUND * round as i32)
                .min(crate::aim::MAX_RECOIL);
            let u = (self.rng.next_u64() % 1_000_000) as f32 / 1_000_000.0;
            let missed = crate::aim::missed_by_tiles(recoil, range, u);
            let impact = if missed < 1.0 {
                target
            } else {
                // Perpendicular offset, seeded side.
                let side = if self.rng.below(2) == 0 { 1.0 } else { -1.0 };
                let offset = missed.round().max(1.0) * side;
                let (px, py) = if range > 0.0 {
                    (-(dy as f32) / range, dx as f32 / range)
                } else {
                    (0.0, 0.0)
                };
                [
                    target[0] + (px * offset).round() as i32,
                    target[1] + (py * offset).round() as i32,
                    target[2],
                ]
            };
            impacts.push(impact);
            match self.creature_id_at(impact) {
                Some(id) => {
                    if let Some(entry) = hits.iter_mut().find(|(h, _, _)| *h == id) {
                        entry.1 += 1;
                    } else {
                        hits.push((id, 1, impact));
                    }
                }
                None => {
                    if target_creature.is_some() {
                        missed_creature = true;
                    }
                }
            }
        }
        // Effects: muzzle flash at the shooter (carrying
        // the shot direction so the engine seats it
        // forward), one tracer per round to its impact
        // tile, hit flashes delayed by the flight time.
        let flight_ms = bullet_duration_ms(flight_len(pos, target));
        if projectile_visible(pos, target, self.player_pos(), &self.visible_tiles()) {
            self.push_effect(muzzle_flash(pos, target));
            for impact in &impacts {
                self.push_effect(projectile_event("bullet", pos, *impact, flight_ms));
            }
        }
        // Action line before the result lines.
        let name = Self::item_display_name(reg, wid);
        if fired > 1 {
            self.log_entry(
                MsgClass::Neutral,
                MsgCategory::PlayerAction,
                true,
                vec![
                    LogSegment::new("You", MsgSegKind::Player),
                    LogSegment::plain(" fire a burst from the "),
                    LogSegment::new(name.clone(), MsgSegKind::Item),
                    LogSegment::plain(format!(". ({fired} rounds)")),
                ],
            );
        } else {
            self.log_you_item("fire", &name, MsgCategory::PlayerAction, true);
        }
        for (id, count, ipos) in hits {
            let target_name = self.entity_display_name(reg, id);
            let mut killed = false;
            for _ in 0..count {
                killed |= self.damage_entity(reg, id, PLAYER_MELEE_DAMAGE);
            }
            self.log_player_hit(
                &target_name,
                PLAYER_MELEE_DAMAGE * count,
                killed,
            );
            self.push_effect(hit_flash(ipos, flight_ms));
        }
        if missed_creature {
            // CDDA creature.cpp: "You miss!"
            self.log("You miss!");
        }
        true
    }

    /// Execute a directed DropAdjacent (Lane M1): one unit
    /// of each chosen stack onto the adjacent tile in `dir`,
    /// under the S6 drop rule per stack.
    fn apply_drop_adjacent(&mut self, reg: &DefRegistry, dir: (i32, i32)) {
        let ids = std::mem::take(&mut self.pending_drop);
        let Some(pos) = self.player_pos() else {
            return;
        };
        let target = [pos[0] + dir.0, pos[1] + dir.1, pos[2]];
        for id in ids {
            self.drop_stack_at(reg, id, target);
        }
    }

    /// The '^' control action (S9; module docs): release the
    /// controls when controlling; otherwise take control of
    /// the boarded vehicle when a CONTROLS part sits at the
    /// player's own tile (the mount test upstream performs —
    /// controls and seat share mount (0,0) in the test cars,
    /// so "a CONTROLS part on the player's tile" IS the mount
    /// test here), starting the engine in the same press.
    fn control_vehicle(&mut self, reg: &DefRegistry) {
        if let Some(vid) = self.controlling_vehicle.take() {
            let name = self
                .vehicles
                .iter()
                .find(|v| v.id == vid)
                .map(|v| v.name.clone())
                .unwrap_or_default();
            self.log(format!("You release the controls of the {name}."));
            return;
        }
        let Some(vid) = self.player_vehicle else {
            return; // off-vehicle: silent no-op turn
        };
        let Some(pos) = self.player_pos() else {
            return;
        };
        let has_controls = self
            .vehicle_part_with_flag_at(reg, pos, "CONTROLS")
            .is_some_and(|(v, _)| v == vid);
        if !has_controls {
            self.log("You can't drive the vehicle from here.");
            return;
        }
        if let Some(v) = self.vehicles.iter_mut().find(|v| v.id == vid) {
            v.engine_on = true;
            let name = v.name.clone();
            self.controlling_vehicle = Some(vid);
            self.log(format!("You take control of the {name}."));
        }
    }

    /// One driving input (S9): upstream `vehicle::pldrive`
    /// reduced to steering + cruise (module docs). `dir` is
    /// the movement key's (dx, dy): dx steers, dy throttles
    /// (screen north dy=-1 is acceleration -1, i.e. forward).
    fn pldrive(&mut self, dir: (i32, i32)) {
        let Some(vid) = self.controlling_vehicle else {
            return;
        };
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == vid) else {
            return;
        };
        let (trn, accel) = (dir.0, dir.1);
        if trn != 0 {
            v.turn_dir_deg = (v.turn_dir_deg + STEER_STEP_DEG * trn as f32).rem_euclid(360.0);
        }
        if accel != 0 {
            v.cruise_velocity = (v.cruise_velocity - accel * CRUISE_STEP)
                .clamp(CRUISE_REVERSE_MAX, CRUISE_FORWARD_MAX);
        }
    }
}

// ---------------------------------------------------------------------
// S5 turn processing: fields, then creatures. Called from
// `World::flush_turn` (the player's own action has already
// resolved). NOT called by `advance_clock` — the fast-forward
// is a harness time skip, not a per-second simulation, so
// fields and creatures do not tick during it.
// ---------------------------------------------------------------------

/// A tile's flammability class (S5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FuelClass {
    /// No FLAMMABLE* flag on either layer.
    None,
    /// FLAMMABLE or FLAMMABLE_ASH on terrain or furniture.
    Standard,
    /// FLAMMABLE_HARD only.
    Hard,
}

impl FuelClass {
    fn fuel_turns(self) -> i32 {
        match self {
            FuelClass::None => FUEL_NONE,
            FuelClass::Standard => FUEL_FLAMMABLE,
            FuelClass::Hard => FUEL_HARD,
        }
    }
}

impl World {
    /// Flammability of a tile: the game's fuel flags across
    /// the terrain + furniture layers. Upstream's tests are a
    /// disjunction (ter_furn_has_flag over FLAMMABLE /
    /// FLAMMABLE_ASH at the low power gate, FLAMMABLE_HARD at
    /// the high one — 0.I-1 map_field.cpp:908-910 for spread
    /// targets, 1051-1099 for fuel), so the easiest applicable
    /// class wins: FLAMMABLE furniture on a FLAMMABLE_HARD
    /// floor burns by the FLAMMABLE rule.
    fn fuel_class(&self, reg: &DefRegistry, pos: [i32; 3]) -> FuelClass {
        let has = |kind: Kind, id: u32, flag: &str| {
            id != 0
                && reg
                    .def_by_id(kind, id)
                    .is_some_and(|d| d.flags.iter().any(|f| f == flag))
        };
        let ter = self.terrain_at(pos).unwrap_or(0);
        let furn = self.furniture_at(pos).unwrap_or(0);
        let any = |flag: &str| {
            has(Kind::Terrain, ter, flag) || has(Kind::Furniture, furn, flag)
        };
        if any("FLAMMABLE") || any("FLAMMABLE_ASH") {
            FuelClass::Standard
        } else if any("FLAMMABLE_HARD") {
            FuelClass::Hard
        } else {
            FuelClass::None
        }
    }

    /// One turn of field processing (S5): fire lifecycle +
    /// spread, smoke production/drift/decay, and field damage
    /// to whoever stands in fire. Deterministic: tiles are
    /// processed in block/row-major order, neighbours in
    /// `DIRS` order, and the only randomness is the world's
    /// seeded RNG (spread rolls).
    ///
    /// The rule set compresses upstream's age-based fire
    /// processor (`field_processor_fd_fire`, 0.I-1
    /// map_field.cpp:945+) to gate timescale while keeping
    /// its structure:
    /// - A fire draws fuel from its tile (class-based budget;
    ///   see the FUEL_* constants). While fuel remains it can
    ///   GROW: +1 intensity per `FIRE_GROW_EVERY` turns, up to
    ///   a cap of 1 + (its tile is flammable) + the neighbour
    ///   rule — upstream's maximum intensity is 1 for a lone
    ///   fire, 2 with fuel or >= 3 burning neighbours, 3 with
    ///   >= 7 (map_field.cpp:1243-1261; the fuel path to 2 is
    ///   its age < -50 min branch).
    /// - When the fuel is spent, intensity decays
    ///   (`FIRE_DECAY_EVERY`) and the fire goes out, leaving
    ///   its smoke; the tile is marked burned (fuel gone for
    ///   good — the sim's stand-in for terrain consumption).
    /// - Spread: per neighbour per turn, upstream's chance
    ///   `25 * (intensity - 1)` rolled as rng(1,100) < chance
    ///   (map_field.cpp:1310-1330); the target must be
    ///   flammable and unburned; FLAMMABLE_HARD-only targets
    ///   need a raging (intensity 3) source, upstream's
    ///   power >= 3 gate. New fires start at intensity 1.
    /// - Smoke: a burning tile carries fd_smoke at the fire's
    ///   intensity (upstream creates it on the fire tile,
    ///   map_field.cpp:1417), pinned while the fire lives.
    ///   Free smoke follows `gas_spread_to`'s shape
    ///   (map_field.cpp:250-274): one intensity unit moves to
    ///   the downwind neighbour per turn when the source is
    ///   at intensity >= 2 and the destination is passable
    ///   with weaker/no smoke (upstream's percent-spread roll
    ///   and intensity > 1 gate, made deterministic); what
    ///   cannot drift decays (`SMOKE_DECAY_EVERY`).
    /// - Damage: standing in fd_fire costs `FIRE_DAMAGE` per
    ///   turn (creatures and the player alike).
    pub fn tick_fields(&mut self, reg: &DefRegistry) {
        let fire_id = reg.id_of(Kind::Field, "fd_fire");
        let smoke_id = reg.id_of(Kind::Field, "fd_smoke");
        if fire_id == 0 || smoke_id == 0 {
            return;
        }

        // Every field entry ages one turn (an entry's age
        // resets whenever its intensity changes).
        for b in &mut self.blocks {
            for t in &mut b.tiles {
                for meta in &mut t.field_meta {
                    meta.0 += 1;
                }
            }
        }

        // Field positions, in deterministic (block, row-major)
        // order, snapshotted before any mutation: entries
        // created this tick do not process until the next.
        let mut fire_tiles: Vec<[i32; 3]> = Vec::new();
        let mut smoke_tiles: Vec<[i32; 3]> = Vec::new();
        for b in &self.blocks {
            for (i, t) in b.tiles.iter().enumerate() {
                let pos = [
                    b.origin.x + (i % crate::scenes::SUBMAP) as i32,
                    b.origin.y + (i / crate::scenes::SUBMAP) as i32,
                    b.origin.z,
                ];
                if t.field_intensity(fire_id).is_some() {
                    fire_tiles.push(pos);
                }
                if t.field_intensity(smoke_id).is_some() {
                    smoke_tiles.push(pos);
                }
            }
        }
        let fire_set: std::collections::HashSet<[i32; 3]> =
            fire_tiles.iter().copied().collect();

        // --- Fire: fuel, growth, decay, smoke, spread. ---
        for &pos in &fire_tiles {
            let (b, i) = self.tile_at(pos).expect("field tile is in the scene");
            let class = self.fuel_class(reg, pos);
            let burning_neighbours = DIRS
                .iter()
                .filter(|&&(dx, dy)| fire_set.contains(&[pos[0] + dx, pos[1] + dy, pos[2]]))
                .count();
            let cap = if burning_neighbours >= 7 {
                3
            } else if burning_neighbours >= 3 || class != FuelClass::None {
                2
            } else {
                1
            };
            let mut died = false;
            {
                let t = &mut self.blocks[b].tiles[i];
                let fi = t.field_index(fire_id).expect("fire present");
                if t.field_meta[fi].1 < 0 {
                    t.field_meta[fi].1 = class.fuel_turns();
                }
                let (age, fuel) = t.field_meta[fi];
                let intensity = t.fields[fi].1;
                if fuel > 0 {
                    t.field_meta[fi].1 = fuel - 1;
                    if age >= FIRE_GROW_EVERY && intensity < cap {
                        t.set_field_at(fi, intensity + 1, None);
                    }
                } else if age >= FIRE_DECAY_EVERY {
                    if intensity <= 1 {
                        t.remove_field_at(fi);
                        died = true;
                    } else {
                        t.set_field_at(fi, intensity - 1, None);
                    }
                }
            }
            if died {
                self.burned.insert(pos);
                continue;
            }
            let intensity = self.blocks[b].tiles[i]
                .field_intensity(fire_id)
                .unwrap_or(0);
            // Smoke on the burning tile, at the fire's
            // intensity, pinned while the fire lives.
            {
                let t = &mut self.blocks[b].tiles[i];
                match t.field_index(smoke_id) {
                    Some(si) => t.set_field_at(si, intensity, None),
                    None => t.add_field(smoke_id, intensity, -1),
                }
            }
            // Spread.
            if intensity >= 2 {
                let chance = 25 * (intensity as i32 - 1);
                for (dx, dy) in DIRS {
                    let dst = [pos[0] + dx, pos[1] + dy, pos[2]];
                    if self.burned.contains(&dst) {
                        continue;
                    }
                    let Some((db, di)) = self.tile_at(dst) else {
                        continue;
                    };
                    if self.blocks[db].tiles[di].field_intensity(fire_id).is_some() {
                        continue;
                    }
                    let dclass = self.fuel_class(reg, dst);
                    if dclass == FuelClass::None {
                        continue;
                    }
                    if dclass == FuelClass::Hard && intensity < 3 {
                        continue;
                    }
                    if self.rng.roll_under(chance) {
                        self.blocks[db].tiles[di].add_field(fire_id, 1, -1);
                    }
                }
            }
        }

        // --- Smoke: downwind drift, else decay. ---
        for &pos in &smoke_tiles {
            let Some((b, i)) = self.tile_at(pos) else {
                continue;
            };
            // Pinned under a live fire (handled above).
            if self.blocks[b].tiles[i].field_intensity(fire_id).is_some() {
                continue;
            }
            let Some(si) = self.blocks[b].tiles[i].field_index(smoke_id) else {
                continue;
            };
            let intensity = self.blocks[b].tiles[i].fields[si].1;
            let age = self.blocks[b].tiles[i].field_meta[si].0;
            let mut moved = false;
            if intensity >= 2 {
                let dst = [pos[0] + WIND_STEP.0, pos[1] + WIND_STEP.1, pos[2]];
                if let Some((db, di)) = self.tile_at(dst) {
                    let dst_ok = self.passable(reg, dst)
                        && self.blocks[db].tiles[di].field_intensity(fire_id).is_none()
                        && self.blocks[db].tiles[di]
                            .field_intensity(smoke_id)
                            .is_none_or(|s| s < intensity);
                    if dst_ok {
                        match self.blocks[db].tiles[di].field_index(smoke_id) {
                            Some(dsi) => {
                                let cur = self.blocks[db].tiles[di].fields[dsi].1;
                                self.blocks[db].tiles[di]
                                    .set_field_at(dsi, (cur + 1).min(3), None);
                            }
                            None => {
                                self.blocks[db].tiles[di].add_field(smoke_id, 1, -1);
                            }
                        }
                        self.blocks[b].tiles[i].set_field_at(si, intensity - 1, None);
                        moved = true;
                    }
                }
            }
            if !moved && age >= SMOKE_DECAY_EVERY {
                let t = &mut self.blocks[b].tiles[i];
                if let Some(si) = t.field_index(smoke_id) {
                    let cur = t.fields[si].1;
                    if cur <= 1 {
                        t.remove_field_at(si);
                    } else {
                        t.set_field_at(si, cur - 1, None);
                    }
                }
            }
        }

        // --- Field damage: whoever stands in fire burns. ---
        let mut victims: Vec<(u64, i32)> = Vec::new();
        for e in &self.entities {
            let Some(p) = e.pos.as_ref() else { continue };
            let pos = [p.x, p.y, p.z];
            if let Some((b, i)) = self.tile_at(pos) {
                if let Some(intensity) = self.blocks[b].tiles[i].field_intensity(fire_id) {
                    let dmg = FIRE_DAMAGE[((intensity.max(1) - 1) as usize).min(2)];
                    victims.push((e.id, dmg));
                }
            }
        }
        for (id, dmg) in victims {
            self.damage_entity(reg, id, dmg);
        }
    }

    /// One second of vehicle motion (S9), vehicles in id
    /// order. Called from `World::flush_turn`'s per-second
    /// loop between the field tick and the visibility
    /// recompute. The rule set and its upstream grounding
    /// (`gain_moves` / `vehicle::move`) are in the module
    /// docs; the collision scope cut (no part damage) is
    /// named there too.
    pub fn tick_vehicles(&mut self, reg: &DefRegistry) {
        let mut ids: Vec<u64> = self.vehicles.iter().map(|v| v.id).collect();
        ids.sort_unstable();
        for vid in ids {
            // Velocity chases its target by at most
            // VEHICLE_SPEED_STEP per second: the cruise value
            // while this vehicle is the controlled one with
            // its engine on, else 0 (drag).
            let (target, velocity) = {
                let v = self.vehicles.iter().find(|v| v.id == vid).expect("id from store");
                let target = if self.controlling_vehicle == Some(vid) && v.engine_on {
                    v.cruise_velocity
                } else {
                    0
                };
                (target, v.velocity)
            };
            let velocity = velocity + (target - velocity).clamp(-VEHICLE_SPEED_STEP, VEHICLE_SPEED_STEP);
            {
                let v = self.vehicles.iter_mut().find(|v| v.id == vid).expect("id from store");
                v.velocity = velocity;
                if velocity == 0 {
                    v.of_turn_carry = 0.0;
                    continue;
                }
            }
            // Spend the second's travel budget: of_turn =
            // 1 + carry, each tile costs VMIPH_PER_TILE /
            // |velocity| of it. The budget math runs in f64
            // (the carry field stays f32) so the pldrive
            // velocities — always multiples of 400 — divide
            // exactly: 400 -> 1 tile/s, 800 -> 2, 1200 -> 3,
            // with no float residue eating a tile.
            let turn_cost = VMIPH_PER_TILE as f64 / velocity.unsigned_abs() as f64;
            let sgn = velocity.signum();
            let mut of_turn = {
                let v = self.vehicles.iter().find(|v| v.id == vid).expect("id from store");
                1.0 + v.of_turn_carry as f64
            };
            let mut crashed = false;
            while of_turn >= turn_cost {
                let turn_dir = self
                    .vehicles
                    .iter()
                    .find(|v| v.id == vid)
                    .expect("id from store")
                    .turn_dir_deg;
                let rel = crate::world::vehicle_precalc(turn_dir, [sgn, 0, 0]);
                let delta = [rel[0], rel[1], 0];
                // The part the player stands on, if they ride
                // this vehicle: its mount pins their post-move
                // position (recomputed, not rigid-shifted).
                let rider_mount = if self.player_vehicle == Some(vid) {
                    self.player_pos().and_then(|pos| {
                        let v = self.vehicles.iter().find(|v| v.id == vid).expect("id from store");
                        v.parts
                            .iter()
                            .find(|p| v.part_abs(p) == pos)
                            .map(|p| p.mount)
                    })
                } else {
                    None
                };
                // Collision check over the candidate pose.
                let (candidate, blocked_at) = {
                    let v = self.vehicles.iter().find(|v| v.id == vid).expect("id from store");
                    let candidate = [
                        v.origin[0] + delta[0],
                        v.origin[1] + delta[1],
                        v.origin[2] + delta[2],
                    ];
                    let mut blocked_at = None;
                    for p in &v.parts {
                        let rel = crate::world::vehicle_precalc(turn_dir, p.mount);
                        let abs = [candidate[0] + rel[0], candidate[1] + rel[1], candidate[2] + rel[2]];
                        let blocked = self.tile_at(abs).is_none()
                            || self.tile_move_cost(reg, abs) == 0
                            || self.creature_id_at(abs).is_some()
                            || self
                                .vehicle_part_at(abs)
                                .is_some_and(|(other, _)| other != vid);
                        if blocked {
                            blocked_at = Some(abs);
                            break;
                        }
                    }
                    (candidate, blocked_at)
                };
                if let Some(at) = blocked_at {
                    let name = {
                        let v = self.vehicles.iter_mut().find(|v| v.id == vid).expect("id from store");
                        v.velocity = 0;
                        v.cruise_velocity = 0;
                        v.of_turn_carry = 0.0;
                        v.name.clone()
                    };
                    // The driver keeps the controls (and the
                    // engine) — only speed and cruise die;
                    // releasing is '^'s job.
                    self.push_effect(hit_flash(at, 0));
                    self.log_entry(
                        MsgClass::Bad,
                        MsgCategory::Ambient,
                        false,
                        vec![LogSegment::new(
                            format!("The {name} crashes!"),
                            MsgSegKind::Ambient,
                        )],
                    );
                    crashed = true;
                    break;
                }
                // Displace: origin + facing follow turn_dir.
                {
                    let v = self.vehicles.iter_mut().find(|v| v.id == vid).expect("id from store");
                    v.origin = candidate;
                    v.face_deg = turn_dir;
                }
                of_turn -= turn_cost;
                if let Some(mount) = rider_mount {
                    let rel = crate::world::vehicle_precalc(turn_dir, mount);
                    self.set_player_pos([
                        candidate[0] + rel[0],
                        candidate[1] + rel[1],
                        candidate[2] + rel[2],
                    ]);
                }
            }
            if !crashed {
                let v = self.vehicles.iter_mut().find(|v| v.id == vid).expect("id from store");
                v.of_turn_carry = of_turn as f32;
            }
        }
    }

    /// One turn of creature AI (S5), creatures in ascending
    /// id order (deterministic RNG draw order). Per creature:
    /// attack if adjacent to the player; else chase if it can
    /// see the player (flood LOS from the creature, and the
    /// player's tile lit != BLANK in the computed cache —
    /// §3.2's visibility test); else wander. See the module
    /// docs for the rule details.
    pub fn tick_creatures(&mut self, reg: &DefRegistry) {
        let Some(player_pos) = self.player_pos() else {
            return;
        };
        let Some(player_id) = self.player_id else {
            return;
        };
        let mut ids: Vec<u64> = self
            .entities
            .iter()
            .map(|e| e.id)
            .filter(|&id| id != player_id)
            .collect();
        ids.sort_unstable();
        // E1: one id->index map and one tile->id map for the
        // whole tick, instead of a linear find per creature
        // (entity_pos + the def lookup) and per chase
        // candidate (entity_at). Membership never changes
        // inside the tick — the only damage dealt here is to
        // the player, who never dies — so the id map stays
        // valid; the tile map is updated on every move below.
        // The id check on read is defensive: a stale index
        // must skip, never hit the wrong entity.
        let mut by_id: HashMap<u64, usize> = HashMap::with_capacity(self.entities.len());
        let mut by_pos: HashMap<[i32; 3], u64> = HashMap::with_capacity(self.entities.len());
        for (i, e) in self.entities.iter().enumerate() {
            by_id.insert(e.id, i);
            if let Some(p) = &e.pos {
                by_pos.insert([p.x, p.y, p.z], e.id);
            }
        }
        for id in ids {
            let Some(&idx) = by_id.get(&id) else {
                continue; // died earlier this turn (field damage)
            };
            let Some(pos) = self.entities.get(idx).and_then(|e| {
                if e.id != id {
                    return None;
                }
                e.pos.as_ref().map(|p| [p.x, p.y, p.z])
            }) else {
                continue;
            };
            let dist = chebyshev(pos, player_pos);
            // Slice 11 bounded NPC AI: Follow closes to
            // adjacency, Guard/Null stay, Flee steps away,
            // Hostile falls through to the monster logic
            // below (chase + melee). NPCs never
            // chase-attack otherwise.
            if let Some(npc) = self.npcs.get(id) {
                use crate::npc::NpcAttitude as NA;
                match npc.attitude {
                    NA::Null | NA::Guard => continue,
                    NA::Follow if dist <= 1 => continue,
                    NA::Follow => {
                        let mut best: Option<[i32; 3]> = None;
                        let mut best_dist = dist;
                        for (dx, dy) in DIRS {
                            let dst = [pos[0] + dx, pos[1] + dy, pos[2]];
                            let d = chebyshev(dst, player_pos);
                            if d >= best_dist {
                                continue;
                            }
                            if !self.passable(reg, dst) || by_pos.contains_key(&dst) {
                                continue;
                            }
                            best = Some(dst);
                            best_dist = d;
                        }
                        if let Some(dst) = best {
                            by_pos.remove(&pos);
                            by_pos.insert(dst, id);
                            self.set_entity_pos_at(idx, dst);
                        }
                        continue;
                    }
                    NA::Flee => {
                        if dist <= 6 {
                            let mut best: Option<[i32; 3]> = None;
                            let mut best_dist = dist;
                            for (dx, dy) in DIRS {
                                let dst = [pos[0] + dx, pos[1] + dy, pos[2]];
                                let d = chebyshev(dst, player_pos);
                                if d <= best_dist {
                                    continue;
                                }
                                if !self.passable(reg, dst)
                                    || by_pos.contains_key(&dst)
                                {
                                    continue;
                                }
                                best = Some(dst);
                                best_dist = d;
                            }
                            if let Some(dst) = best {
                                by_pos.remove(&pos);
                                by_pos.insert(dst, id);
                                self.set_entity_pos_at(idx, dst);
                            }
                        }
                        continue;
                    }
                    NA::Hostile => {}
                }
            }
            if dist <= 1 {
                // Attack: the def's expected melee damage,
                // HitFlash at the player + a Sound + the
                // scratch from the attacker to the player
                // (D1/D6 — the victim IS the player, so the
                // scratch always emits, even when the attacker
                // is unseen).
                let dmg = if self.npcs.is_npc(id) {
                    // Bounded unarmed NPC melee (declared;
                    // no weapon model for NPCs).
                    4
                } else {
                    by_id
                        .get(&id)
                        .and_then(|&i| self.entities.get(i))
                        .filter(|e| e.id == id)
                        .and_then(|e| reg.def_by_id(Kind::Monster, e.type_def))
                        .map_or(0, |d| d.melee_expected())
                };
                self.damage_entity(reg, player_id, dmg);
                if dmg > 0 {
                    self.log_creature_hit(reg, id, dmg);
                }
                self.push_effect(hit_flash(player_pos, 0));
                self.push_effect(melee_sound(pos, player_pos));
                if melee_visible(player_pos, self.player_pos(), &self.visible_tiles()) {
                    self.push_effect(melee_scratch(pos, player_pos));
                }
            } else if visibility::has_line_of_sight(reg, &self.blocks, pos, player_pos)
                && self
                    .lit_at(player_pos)
                    .is_some_and(|l| l != LitLevel::BLANK)
            {
                // Greedy chase: the step minimising Chebyshev
                // distance (first in DIRS order on ties),
                // under the player's passability rule, into an
                // unoccupied tile. No door opening: a closed
                // door's tile is impassable, full stop.
                let mut best: Option<[i32; 3]> = None;
                let mut best_dist = dist;
                for (dx, dy) in DIRS {
                    let dst = [pos[0] + dx, pos[1] + dy, pos[2]];
                    let d = chebyshev(dst, player_pos);
                    if d >= best_dist {
                        continue;
                    }
                    if !self.passable(reg, dst) || by_pos.contains_key(&dst) {
                        continue;
                    }
                    best = Some(dst);
                    best_dist = d;
                }
                if let Some(dst) = best {
                    by_pos.remove(&pos);
                    by_pos.insert(dst, id);
                    self.set_entity_pos_at(idx, dst);
                }
            } else {
                // Wander: one seeded step (a roll of 8 = stay).
                let roll = self.rng.below(9);
                if roll < 8 {
                    let (dx, dy) = DIRS[roll as usize];
                    let dst = [pos[0] + dx, pos[1] + dy, pos[2]];
                    if self.passable(reg, dst) && !by_pos.contains_key(&dst) {
                        by_pos.remove(&pos);
                        by_pos.insert(dst, id);
                        self.set_entity_pos_at(idx, dst);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod combat_effect_tests {
    use std::collections::HashSet;

    use super::{
        bullet_duration_ms, flight_len, line_tiles, melee_visible, projectile_visible,
        thrown_duration_ms,
    };

    fn visible_set(tiles: &[[i32; 3]]) -> HashSet<[i32; 3]> {
        tiles.iter().copied().collect()
    }

    #[test]
    fn line_tiles_covers_cardinal_and_diagonal() {
        assert_eq!(
            line_tiles([0, 0, 0], [3, 0, 0]),
            vec![[0, 0, 0], [1, 0, 0], [2, 0, 0], [3, 0, 0]]
        );
        assert_eq!(
            line_tiles([0, 0, 0], [0, 2, 0]),
            vec![[0, 0, 0], [0, 1, 0], [0, 2, 0]]
        );
        assert_eq!(
            line_tiles([5, 5, 0], [3, 3, 0]),
            vec![[5, 5, 0], [4, 4, 0], [3, 3, 0]]
        );
        // A single point is a one-tile flight (a zero-length
        // projectile has no axis downstream, but the line
        // itself is still its own tile).
        assert_eq!(line_tiles([2, 2, 0], [2, 2, 0]), vec![[2, 2, 0]]);
    }

    #[test]
    fn bullet_duration_clamps() {
        assert_eq!(bullet_duration_ms(0.0), 80, "floor");
        assert_eq!(bullet_duration_ms(1.0), 80, "1 tile at 35 ms/tile clamps to 80");
        assert_eq!(bullet_duration_ms(3.0), 105);
        assert_eq!(bullet_duration_ms(12.0), 400, "420 ms clamps to the 400 ceiling");
        assert_eq!(bullet_duration_ms(20.0), 400, "ceiling");
    }

    #[test]
    fn thrown_duration_is_slow() {
        assert_eq!(thrown_duration_ms(0.0), 80, "floor");
        assert_eq!(thrown_duration_ms(4.0), 320);
        assert_eq!(
            thrown_duration_ms(flight_len([5, 10, 0], [7, 12, 0])),
            240,
            "sqrt(8) tiles rounds up to 3 whole tiles"
        );
    }

    #[test]
    fn d6_melee_emits_when_victim_seen_or_is_player() {
        let vis = visible_set(&[[5, 10, 0], [6, 10, 0]]);
        let player = Some([5, 10, 0]);
        assert!(melee_visible([6, 10, 0], player, &vis), "seen victim");
        assert!(melee_visible([5, 10, 0], player, &vis), "victim is the player");
        assert!(
            melee_visible([5, 10, 0], None, &vis),
            "victim is the player even with no player_pos on record"
        );
        assert!(
            !melee_visible([9, 9, 0], player, &vis),
            "an unseen non-player victim emits nothing"
        );
    }

    #[test]
    fn d6_projectile_emits_when_any_flight_point_seen() {
        let vis = visible_set(&[[5, 10, 0], [8, 10, 0]]);
        let player = Some([5, 10, 0]);
        // Shooter is the player: always.
        assert!(projectile_visible([5, 10, 0], [9, 10, 0], player, &vis));
        // Target is the player: always.
        assert!(projectile_visible([9, 10, 0], [5, 10, 0], player, &vis));
        // Neither endpoint is the player, but a mid-flight
        // tile is seen.
        assert!(
            projectile_visible([7, 10, 0], [9, 10, 0], Some([0, 0, 0]), &vis),
            "mid-flight visibility is enough"
        );
        // The whole flight is unseen and nobody involved is
        // the player: silent.
        assert!(
            !projectile_visible([11, 10, 0], [13, 10, 0], player, &vis),
            "an entirely unseen flight emits nothing"
        );
    }
}
