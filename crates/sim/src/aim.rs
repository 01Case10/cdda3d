//! Aim modes in targeting (Classic-menus slice 9).
//!
//! CDDA 0.I-1 reference: TARGET keybindings
//! (`data/raw/keybindings.json`) and `src/ranged.cpp`
//! (`target_ui::run`, `action_aim`, `action_drop_aim`,
//! `action_aim_and_shoot`, `Character::get_aim_types`,
//! `print_ranged_chance`, `panel_recoil`),
//! `src/dispersion.cpp` (linear source roll),
//! `src/ballistics.cpp` (`projectile_attack_roll`),
//! `src/game_constants.h` (`MAX_RECOIL`, accuracy bands),
//! `src/character.cpp` (`most_accurate_aiming_method_limit`,
//! `ranged_per_mod`, `point_shooting_limit`).
//!
//! BOUNDED DISPERSION MODEL (declared; the def table
//! carries no sight_dispersion / gun recoil / target-size
//! fields, so those inputs are CDDA defaults/constants,
//! never per-gun inventions):
//!
//! - Recoil (the dispersion ceiling, arcmin) starts a
//!   targeting session at `MAX_RECOIL` = 3000 (CDDA's
//!   snap/hip-shot level) and persists across aim turns
//!   while targeting stays open. It resets on stop-aim,
//!   on firing, and on (re)opening targeting — CDDA's
//!   recoil is character state that also decays/raises
//!   outside targeting; the session scope is the sim's
//!   declared bound.
//! - Sight floor = itype's default `sight_dispersion`
//!   30 (itype.h) + PER parallax
//!   `round(max(20 - PER, 0) * 1.2)` (`ranged_per_mod`;
//!   PER 8 -> 44). CDDA's point-shooting limit
//!   (200 - 10*skill) never binds below that floor at
//!   the sim's skill baseline, and gunmods/scope FOV
//!   are not modelled (no data).
//! - One AIM press costs one sim turn (the world
//!   flushes; creatures act) and quarters the excess
//!   over the floor: `recoil = floor + (recoil-floor)/4`
//!   (integer). CDDA's AIM is 10 moves of `aim_per_move`
//!   (skill/DEX/sight-speed/volume/length factors);
//!   the sim compresses it to its 1-second turn grain
//!   with a flat geometric step — skill/DEX aim speed
//!   is a named gap. Sequence at PER 8:
//!   3000 -> 783 -> 228 -> 90 -> 55 -> 46 -> 44.
//! - Aim-and-shoot thresholds are CDDA's
//!   `get_aim_types` fractions of the
//!   MAX_RECOIL-to-floor gap: Regular floor+10%,
//!   Careful floor+2.5% (CDDA /40), Precise floor.
//!   At PER 8: 339 / 117 / 44, reached in 2 / 3 / 6
//!   aim turns from unaimed. The shot then fires
//!   through the shared `exec_fire` path; if the
//!   threshold is already met it fires immediately.
//! - Each fired round rolls dispersion uniform in
//!   `[0, recoil]` arcmin from the seeded RNG
//!   (dispersion.cpp: a linear source rolls
//!   `rng_float(0, source)`; recoil enters
//!   `total_gun_dispersion` via `add_range`).
//!   `missed_by_tiles = range * tan(roll)` (arcmin ->
//!   rad; ballistics.cpp `iso_tangent`). A creature on
//!   the target tile is hit iff `missed_by_tiles < 1`
//!   (target size 1 tile declared; CDDA's
//!   `ranged_target_size` has no def data here), so
//!   P(hit) = min(1, atan(1/range) in arcmin / recoil).
//!   A miss impacts perpendicular to the shot line at
//!   `round(missed_by_tiles)` tiles (seeded side); a
//!   creature on the impact tile is hit instead. Burst
//!   rounds after the first roll at +600 recoil each
//!   (flat declared stand-in for ammo recoil data),
//!   capped at MAX_RECOIL.
//! - Throw targeting has NO aim actions upstream: AIM /
//!   STOPAIM / *_SHOT register only in Fire mode
//!   (`init_window_and_input`), and non-guns get only
//!   the default aim type. The aim family therefore
//!   refuses by name in throw targeting; the throw
//!   rule itself is unchanged (CDDA's
//!   `throwing_dispersion` is not modelled — declared).
//! - NEXT/PREV_TARGET cycle visible creatures in range
//!   sorted by distance (CDDA `update_target_list` +
//!   `cycle_targets`); wheel down/up is the same pair.
//! - Snap-to-target / shift-view are real toggle state:
//!   snap stores the view offset as cursor-minus-player
//!   and shift-view direction keys move that offset
//!   instead of the cursor (CDDA `toggle_snap_to_target`
//!   / `shifting_view`). Rendering the offset (camera
//!   follow) is an engine gap — the sim publishes the
//!   state, the Classic panel shows it.
//! - Named gaps: TOGGLE_TURRET_LINES `t` registers
//!   only in Turrets mode and the sim has no
//!   turret-targeting mode (turret defs exist, no
//!   firing model); TOGGLE_UNLOAD_RAS_WEAPON `-`
//!   registers only for RELOAD_AND_SHOOT weapons and
//!   the defs carry no such flag / RAS reload model.
//!   Both keys stay unbound in Fire/Throw targeting,
//!   exactly as upstream registers them.
//! - Aim turning penalty (CDDA
//!   `recalc_aim_turning_penalty`: reorienting raises
//!   recoil by angle * skill factor) is not modelled;
//!   moving the cursor keeps the session recoil. The
//!   tracked creature under the cursor when aiming
//!   starts IS reacquired after each aim turn (CDDA
//!   `try_reacquire_target`), so an approaching target
//!   stays under the cursor while it closes.

use proto::MessageT;

use crate::defs::DefRegistry;
use crate::rules::TARGET_MAX_RANGE;
use crate::ui::UiState;
use crate::world::World;

/// CDDA `MAX_RECOIL` (game_constants.h): the snap-shot
/// dispersion ceiling, arcmin.
pub const MAX_RECOIL: i32 = 3000;
/// itype.h's default gun `sight_dispersion` (the def
/// table carries no per-gun value).
pub const SIGHT_DISPERSION_DEFAULT: i32 = 30;
/// Flat per-round recoil degradation inside a burst
/// (declared stand-in; ammo recoil is not in the defs).
pub const BURST_RECOIL_PER_ROUND: i32 = 600;
/// Safety bound on aim-and-shoot aim turns (the
/// geometric step reaches the floor in <= 7 from any
/// start; CDDA breaks its loop with AIF_DURATION_LIMIT).
const MAX_AIM_TURNS: u32 = 12;

/// Session aim state (one targeting session; see the
/// module docs for the bounded model).
#[derive(Debug, Clone)]
pub struct AimState {
    /// Current dispersion ceiling (arcmin).
    pub recoil: i32,
    /// Aim turns spent this session.
    pub aim_turns: u32,
    /// Creature under the cursor when aiming started,
    /// reacquired after each aim turn.
    pub tracked: Option<u64>,
    /// TOGGLE_SNAP_TO_TARGET state (persists across
    /// sessions, CDDA's SNAP_TO_TARGET option shape).
    pub snap_to_target: bool,
    /// TOGGLE_MOVE_CURSOR_VIEW state.
    pub shifting_view: bool,
    /// Stored view offset (cursor-minus-player while
    /// snapping; direction keys move it while shifting).
    pub view_offset: [i32; 2],
}

impl Default for AimState {
    fn default() -> Self {
        AimState {
            recoil: MAX_RECOIL,
            aim_turns: 0,
            tracked: None,
            snap_to_target: false,
            shifting_view: false,
            view_offset: [0, 0],
        }
    }
}

/// The TARGET actions this slice executes (the
/// centralized dispatcher is
/// `World::execute_target_action`; SWITCH_AMMO /
/// SWITCH_MODE / FIRE keep their existing shared paths
/// `switch_ammo` / `switch_mode` / `confirm_targeting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetAction {
    Aim,
    StopAim,
    AimedShot,
    CarefulShot,
    PreciseShot,
    NextTarget,
    PrevTarget,
    ToggleSnapToTarget,
    ToggleShiftView,
    Center,
}

/// Sight floor for a perception score: default sight
/// dispersion + PER parallax (module docs).
pub fn sight_floor(perception: i32) -> i32 {
    let parallax = ((20 - perception).max(0) as f32 * 1.2).round() as i32;
    SIGHT_DISPERSION_DEFAULT + parallax
}

/// CDDA `get_aim_types` thresholds: (Regular, Careful,
/// Precise) recoil ceilings for a sight floor.
pub fn aim_thresholds(floor: i32) -> (i32, i32, i32) {
    let gap = MAX_RECOIL - floor;
    (floor + gap / 10, floor + gap / 40, floor)
}

/// One aim turn's recoil step (module docs).
pub fn recoil_after_aim(recoil: i32, floor: i32) -> i32 {
    floor + (recoil - floor).max(0) / 4
}

/// Aim turns needed to reach `threshold` from `recoil`.
pub fn aim_turns_to(recoil: i32, floor: i32, threshold: i32) -> u32 {
    let mut recoil = recoil;
    let mut turns = 0;
    while recoil > threshold && turns < MAX_AIM_TURNS {
        recoil = recoil_after_aim(recoil, floor);
        turns += 1;
    }
    turns
}

/// CDDA `calc_steadiness` shape: 100% at the floor,
/// 0% at MAX_RECOIL.
pub fn steadiness_pct(recoil: i32, floor: i32) -> i32 {
    let range = (MAX_RECOIL - floor).max(1) as f32;
    let steady = 1.0 - (recoil - floor).max(0) as f32 / range;
    (steady.clamp(0.0, 1.0) * 100.0).round() as i32
}

/// CDDA `panel_recoil` bands (High/Medium/Low/None at
/// 2/3, 1/2, 1/4 of the recoil range above the floor).
pub fn recoil_word(recoil: i32, floor: i32) -> &'static str {
    let range = MAX_RECOIL - floor;
    if recoil >= floor + range * 2 / 3 {
        "High"
    } else if recoil >= floor + range / 2 {
        "Medium"
    } else if recoil >= floor + range / 4 {
        "Low"
    } else {
        "None"
    }
}

/// Exact hit probability of the bounded model, percent:
/// P(uniform(0, recoil) arcmin < atan(1/range) arcmin).
pub fn hit_chance_pct(recoil: i32, range: f32) -> i32 {
    if range <= 0.0 || recoil <= 0 {
        return 100;
    }
    let arcmin = (1.0f32 / range).atan() * 180.0 * 60.0 / std::f32::consts::PI;
    ((arcmin / recoil as f32).min(1.0) * 100.0).round() as i32
}

/// One round's lateral miss distance in tiles for a
/// seeded uniform draw `u` in [0, 1): roll =
/// u * recoil arcmin, missed_by = range * tan(roll).
pub fn missed_by_tiles(recoil: i32, range: f32, u: f32) -> f32 {
    if range <= 0.0 {
        return 0.0;
    }
    let roll_rad = u.clamp(0.0, 1.0) * recoil as f32 * std::f32::consts::PI / (180.0 * 60.0);
    range * roll_rad.tan()
}

/// CDDA confidence wording (aim_confidence Great /
/// Normal / Graze / Miss) applied to the mean roll
/// (recoil/2) against the accuracy bands 0.2 / 0.8 /
/// 1.0 (game_constants.h) — declared mapping; the
/// panel also shows the exact hit percentage.
pub fn confidence_label(recoil: i32, range: f32) -> &'static str {
    let mean_missed = missed_by_tiles(recoil, range, 0.5);
    if mean_missed < 0.2 {
        "Great"
    } else if mean_missed < 0.8 {
        "Normal"
    } else if mean_missed < 1.0 {
        "Graze"
    } else {
        "Miss"
    }
}

impl World {
    /// The sight floor for the player's perception.
    pub fn aim_floor(&self) -> i32 {
        sight_floor(self.player_stats.perception)
    }

    /// Open targeting with a fresh aim session (the one
    /// entry every targeting opener uses).
    pub(crate) fn begin_targeting(&mut self, throw_source: Option<usize>, pos: Option<[i32; 3]>) {
        self.reset_aim_session();
        self.ui.open_targeting(throw_source, pos);
    }

    /// Reset per-session aim state (snap-to-target
    /// persists, CDDA's option shape).
    pub(crate) fn reset_aim_session(&mut self) {
        let snap = self.aim.snap_to_target;
        self.aim = AimState {
            snap_to_target: snap,
            ..AimState::default()
        };
    }

    /// Visible creatures in targeting range, nearest
    /// first (CDDA `update_target_list`; ties by id for
    /// determinism). Vehicles are not targets in the
    /// sim's model (declared).
    pub(crate) fn target_list(&self) -> Vec<[i32; 3]> {
        let Some(ppos) = self.player_pos() else {
            return Vec::new();
        };
        let mut targets: Vec<(i32, u64, [i32; 3])> = self
            .entities
            .iter()
            .filter(|e| Some(e.id) != self.player_id)
            .filter_map(|e| {
                let pos = self.entity_pos(e.id)?;
                if pos[2] != ppos[2] || !self.visible_tiles().contains(&pos) {
                    return None;
                }
                let (dx, dy) = (pos[0] - ppos[0], pos[1] - ppos[1]);
                let dist2 = dx * dx + dy * dy;
                if dist2 == 0 || dist2 > TARGET_MAX_RANGE * TARGET_MAX_RANGE {
                    return None;
                }
                Some((dist2, e.id, pos))
            })
            .collect();
        targets.sort();
        targets.into_iter().map(|(_, _, pos)| pos).collect()
    }

    /// Why aiming is refused right now, if it is (CDDA
    /// target_ui Status: BadTarget / OutOfAmmo /
    /// OutOfRange forbid AIM and *_SHOT; throw mode
    /// never registers them).
    fn aim_refusal(&self, reg: &DefRegistry) -> Option<String> {
        if self.ui.target_throw().is_some() {
            return Some("You can't aim a thrown item.".to_string());
        }
        if let Err(msg) = self.wielded_gun_ammo(reg) {
            return Some(msg);
        }
        let cursor = self.ui.look_cursor();
        if Some(cursor) == self.player_pos() {
            return Some("You can't aim at yourself.".to_string());
        }
        if let Some(ppos) = self.player_pos() {
            let (dx, dy) = (cursor[0] - ppos[0], cursor[1] - ppos[1]);
            if dx * dx + dy * dy > TARGET_MAX_RANGE * TARGET_MAX_RANGE {
                return Some("That is too far away to shoot.".to_string());
            }
        }
        None
    }

    /// One aim turn: steady the recoil, flush the world
    /// (creatures act), reacquire the tracked creature.
    /// The bool is false when the tracked target was lost
    /// (dead or out of range) — the caller stops there,
    /// still in targeting (CDDA's re-entry abort shape).
    fn aim_one_turn(&mut self, reg: &DefRegistry) -> (Vec<MessageT>, bool) {
        let floor = self.aim_floor();
        self.aim.recoil = recoil_after_aim(self.aim.recoil, floor);
        self.aim.aim_turns += 1;
        if let Some(id) = self.creature_id_at(self.ui.look_cursor()) {
            self.aim.tracked = Some(id);
        }
        let mut msgs = self.flush_turn(reg);
        if let Some(id) = self.aim.tracked {
            match self.entity_pos(id) {
                Some(pos) => {
                    let in_range = self.player_pos().is_some_and(|p| {
                        let (dx, dy) = (pos[0] - p[0], pos[1] - p[1]);
                        dx * dx + dy * dy <= TARGET_MAX_RANGE * TARGET_MAX_RANGE
                    });
                    if !in_range {
                        self.aim.tracked = None;
                        self.log("Your target moves out of range.");
                        msgs.extend(self.ui_flush(reg));
                        return (msgs, false);
                    }
                    self.ui.set_look_cursor(pos);
                }
                None => {
                    self.aim.tracked = None;
                    self.log("You lose track of your target.");
                    msgs.extend(self.ui_flush(reg));
                    return (msgs, false);
                }
            }
        }
        if self.aim.snap_to_target {
            self.sync_snap_offset();
        }
        msgs.extend(self.ui_flush(reg));
        (msgs, true)
    }

    fn sync_snap_offset(&mut self) {
        if let Some(ppos) = self.player_pos() {
            let cursor = self.ui.look_cursor();
            self.aim.view_offset = [cursor[0] - ppos[0], cursor[1] - ppos[1]];
        }
    }

    /// The centralized TARGET dispatcher (slice 9):
    /// aim family, target cycling, snap/shift toggles,
    /// center. SWITCH_AMMO / SWITCH_MODE / FIRE keep
    /// their existing shared paths.
    pub(crate) fn execute_target_action(
        &mut self,
        reg: &DefRegistry,
        action: TargetAction,
    ) -> Vec<MessageT> {
        debug_assert_eq!(self.ui.state(), UiState::Targeting);
        match action {
            TargetAction::Aim => {
                if let Some(msg) = self.aim_refusal(reg) {
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                self.aim_one_turn(reg).0
            }
            TargetAction::StopAim => {
                if self.ui.target_throw().is_some() {
                    self.log("You can't aim a thrown item.");
                    return self.ui_flush(reg);
                }
                // CDDA action_drop_aim: recoil = MAX_RECOIL.
                self.aim.recoil = MAX_RECOIL;
                self.aim.aim_turns = 0;
                self.aim.tracked = None;
                self.ui_flush(reg)
            }
            TargetAction::AimedShot
            | TargetAction::CarefulShot
            | TargetAction::PreciseShot => {
                if let Some(msg) = self.aim_refusal(reg) {
                    self.log(msg);
                    return self.ui_flush(reg);
                }
                let floor = self.aim_floor();
                let (regular, careful, precise) = aim_thresholds(floor);
                let threshold = match action {
                    TargetAction::AimedShot => regular,
                    TargetAction::CarefulShot => careful,
                    _ => precise,
                };
                let mut msgs = Vec::new();
                let mut turns = 0;
                while self.aim.recoil > threshold && turns < MAX_AIM_TURNS {
                    turns += 1;
                    let (m, ok) = self.aim_one_turn(reg);
                    msgs.extend(m);
                    if !ok {
                        // Target lost mid-aim: stay in
                        // targeting, do not fire.
                        return msgs;
                    }
                }
                msgs.extend(self.confirm_targeting(reg));
                msgs
            }
            TargetAction::NextTarget | TargetAction::PrevTarget => {
                let targets = self.target_list();
                if targets.is_empty() {
                    return self.ui_flush(reg);
                }
                let cursor = self.ui.look_cursor();
                let next = match targets.iter().position(|&p| p == cursor) {
                    Some(idx) => {
                        let n = targets.len() as i32;
                        let step = if action == TargetAction::NextTarget {
                            1
                        } else {
                            -1
                        };
                        targets[((idx as i32 + step).rem_euclid(n)) as usize]
                    }
                    // CDDA cycle_targets: no creature under
                    // the cursor -> closest (next) or
                    // farthest (prev).
                    None => {
                        if action == TargetAction::NextTarget {
                            targets[0]
                        } else {
                            targets[targets.len() - 1]
                        }
                    }
                };
                self.ui.set_look_cursor(next);
                self.aim.tracked = self.creature_id_at(next);
                if self.aim.snap_to_target {
                    self.sync_snap_offset();
                }
                self.ui_flush(reg)
            }
            TargetAction::ToggleSnapToTarget => {
                // CDDA toggle_snap_to_target: shifting
                // view turns off; turning snap on sets
                // the view offset to cursor-minus-player.
                self.aim.shifting_view = false;
                if !self.aim.snap_to_target {
                    self.sync_snap_offset();
                }
                self.aim.snap_to_target = !self.aim.snap_to_target;
                self.ui_flush(reg)
            }
            TargetAction::ToggleShiftView => {
                // CDDA TOGGLE_MOVE_CURSOR_VIEW: snap turns
                // off first, then shifting flips.
                if self.aim.snap_to_target {
                    self.aim.snap_to_target = false;
                }
                self.aim.shifting_view = !self.aim.shifting_view;
                self.ui_flush(reg)
            }
            TargetAction::Center => {
                if self.aim.shifting_view {
                    self.aim.view_offset = [0, 0];
                } else if let Some(ppos) = self.player_pos() {
                    self.ui.set_look_cursor(ppos);
                    self.aim.tracked = None;
                }
                self.ui_flush(reg)
            }
        }
    }
}
