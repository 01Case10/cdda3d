//! WASD control scheme (first-person plan Phase 3b): the
//! pure decisions the live window makes — the control
//! scheme + remap types the settings file persists, and
//! the diagonal chord state machine. Everything here is
//! fake-clock testable (the `fp_live` precedent); the
//! winit wiring in `main.rs` only feeds events in and
//! forwards the key codes that come out.
//!
//! The scheme, exactly as the plan scopes it:
//! - `Classic` (default): today's keys, untouched. The
//!   routing tests pin press AND release behaviour
//!   byte-identical to pre-3b.
//! - `Wasd`: in MapInput only (menus / text entry are
//!   UiInput and get raw keys), unshifted `w`/`a`/`s`/`d`
//!   move camera-relative (forward / strafe-left / back /
//!   strafe-right) in orbit and first person, forwarded
//!   as the absolute direction's numpad code — the Phase 3
//!   arrow translation, so direction prompts (open /
//!   close, which stay in MapInput) answer chords too.
//!   The commands WASD displaces move to rebindable keys
//!   (wield `w`->`h`, apply `a`->`j`, smash `s`->`k`,
//!   drop `d`->`l` by default; `hjkl` movement is what
//!   WASD replaces, so those letters are free). Shifted
//!   keys (`W`/`A`/`S`/`D`/`H`/`J`/`K`/`L`) pass through
//!   raw. Game bindings never change: translation is
//!   engine-side, before sending.
//!
//! Diagonals are the chord machine below: CDDA would
//! read W-then-D as two moves (two turns), so the engine
//! holds the first press for a short window and sends
//! ONE diagonal code when a perpendicular key joins.

use serde::Serialize;

use crate::fp_live::{camera_relative_delta, direction_key_code, RelativeDir};

/// Assistant default (Joey's call to flip): the chord
/// window — how long the first WASD press waits for a
/// perpendicular key before sending a straight step.
/// Tunable per player: persisted as
/// `wasd_chord_window_ms` in the engine settings JSON
/// (`video::VideoSettings`), clamped to
/// [`WASD_CHORD_WINDOW_MAX_MS`] on load; this constant
/// is the default a fresh / pre-3b settings file gets.
/// The plan's 60 ms.
pub const WASD_CHORD_WINDOW_DEFAULT_MS: u64 = 60;

/// Sanity cap for a hand-edited chord window: past a
/// quarter second a held key would feel broken, and a
/// corrupt file must not wedge movement.
pub const WASD_CHORD_WINDOW_MAX_MS: u64 = 250;

/// Assistant default (Joey's call to flip): how long a
/// held WASD key/chord waits for the sim to answer the
/// previous move before repeating anyway. The answer
/// that releases the wait is the move taking effect —
/// the player's position or the turn counter changing
/// ([`MoveReplyGate`], fp-review fix 2: any publish
/// releasing the wait let UI frames / light-only deltas
/// queue extra steps, including after release). The
/// timeout only fires when no such change comes back
/// (a blocked move that spends no turn, a wedged sim,
/// a peer publishing no player/turn facts), so a held
/// key cannot stick forever. 500 ms is well past a
/// healthy turn publish and short enough to notice as
/// a stall, not a hang.
pub const WASD_REPLY_TIMEOUT_MS: u64 = 500;

/// The control scheme setting (plan Phase 3b): one
/// two-way Options row, `Classic` default so adding the
/// row changes nothing until the player picks WASD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ControlScheme {
    #[default]
    Classic,
    Wasd,
}

impl ControlScheme {
    /// The settings-file / env spelling.
    pub fn name(self) -> &'static str {
        match self {
            ControlScheme::Classic => "classic",
            ControlScheme::Wasd => "wasd",
        }
    }

    /// The Options row label.
    pub fn label(self) -> &'static str {
        match self {
            ControlScheme::Classic => "Classic",
            ControlScheme::Wasd => "WASD",
        }
    }

    pub fn parse(s: &str) -> Option<ControlScheme> {
        match s {
            "classic" => Some(ControlScheme::Classic),
            "wasd" => Some(ControlScheme::Wasd),
            _ => None,
        }
    }
}

/// The four commands WASD displaces, in plan-table
/// order. Each is rebindable to a free letter; pressing
/// the bound key sends the command's Classic key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemapAction {
    /// Classic `w`.
    Wield,
    /// Classic `a`.
    Apply,
    /// Classic `s`.
    Smash,
    /// Classic `d`.
    Drop,
}

impl RemapAction {
    pub const ALL: [RemapAction; 4] = [
        RemapAction::Wield,
        RemapAction::Apply,
        RemapAction::Smash,
        RemapAction::Drop,
    ];

    /// The Classic key code this command sends.
    pub fn command_key(self) -> char {
        match self {
            RemapAction::Wield => 'w',
            RemapAction::Apply => 'a',
            RemapAction::Smash => 's',
            RemapAction::Drop => 'd',
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RemapAction::Wield => "wield",
            RemapAction::Apply => "apply",
            RemapAction::Smash => "smash",
            RemapAction::Drop => "drop",
        }
    }
}

/// The WASD scheme's four rebindable keys. Defaults are
/// the plan's `h`/`j`/`k`/`l` — free because WASD
/// replaces `hjkl` movement. Persisted in the engine
/// settings JSON (`wasd_remaps`); there is no rebind UI
/// yet (a key-capture shape needs a Modern mockup first
/// — see the Phase 3b report), so today these change by
/// editing the settings file, and [`WasdRemaps::try_set`]
/// is the conflict-rejecting write path a future UI
/// calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasdRemaps {
    pub wield: char,
    pub apply: char,
    pub smash: char,
    pub drop: char,
}

impl Default for WasdRemaps {
    fn default() -> Self {
        WasdRemaps {
            wield: 'h',
            apply: 'j',
            smash: 'k',
            drop: 'l',
        }
    }
}

impl WasdRemaps {
    pub fn key_for(&self, action: RemapAction) -> char {
        match action {
            RemapAction::Wield => self.wield,
            RemapAction::Apply => self.apply,
            RemapAction::Smash => self.smash,
            RemapAction::Drop => self.drop,
        }
    }

    fn set_key(&mut self, action: RemapAction, key: char) {
        match action {
            RemapAction::Wield => self.wield = key,
            RemapAction::Apply => self.apply = key,
            RemapAction::Smash => self.smash = key,
            RemapAction::Drop => self.drop = key,
        }
    }

    /// Why a binding set is unusable, or `Ok`. Conflicts
    /// rejected (assistant defaults, Joey's to widen):
    /// - a key bound to two commands;
    /// - `w`/`a`/`s`/`d` — movement owns them in this
    ///   scheme, a remap there could never fire;
    /// - `q` — the engine's orbit camera-yaw key in
    ///   MapInput, likewise unreachable;
    /// - anything but a lowercase ASCII letter — shifted
    ///   keys pass through raw by design, so an uppercase
    ///   (or non-letter) binding could never fire either.
    /// Other game letters (`e`, `i`, ...) are allowed:
    /// shadowing one is the player's explicit choice,
    /// exactly as rebinding in CDDA itself would.
    pub fn validate(&self) -> Result<(), String> {
        for action in RemapAction::ALL {
            let key = self.key_for(action);
            if !key.is_ascii_lowercase() {
                return Err(format!(
                    "{} key {key:?} is not a lowercase letter",
                    action.label()
                ));
            }
            if matches!(key, 'w' | 'a' | 's' | 'd') {
                return Err(format!(
                    "{} key {key:?} is a WASD movement key",
                    action.label()
                ));
            }
            if key == 'q' {
                return Err(format!(
                    "{} key 'q' is the engine camera-yaw key",
                    action.label()
                ));
            }
            for other in RemapAction::ALL {
                if other != action && self.key_for(other) == key {
                    return Err(format!(
                        "key {key:?} is bound to both {} and {}",
                        action.label(),
                        other.label()
                    ));
                }
            }
        }
        Ok(())
    }

    /// Rebind one command, rejecting conflicts: on
    /// `Err` the bindings are unchanged (the row / file
    /// keeps showing the working set, never a half-edit).
    pub fn try_set(&mut self, action: RemapAction, key: char) -> Result<(), String> {
        let mut candidate = *self;
        candidate.set_key(action, key);
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    /// The command key a pressed character sends in the
    /// WASD scheme, if it is one of the bound keys.
    /// Exact lowercase match only: shifted `H` is not
    /// `h` and passes through raw (the routing layer's
    /// rule; this lookup never sees a shifted char as a
    /// match because the bound keys are lowercase).
    pub fn translate(&self, ch: char) -> Option<char> {
        RemapAction::ALL
            .iter()
            .find(|&&action| self.key_for(action) == ch)
            .map(|action| action.command_key())
    }
}

/// One WASD movement key, by the letter it is (the
/// routing layer matches the unshifted character, the
/// same char the Classic scheme would forward — layout
/// follows the logical key, as every letter binding in
/// the live window does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasdKey {
    Forward,
    Back,
    Left,
    Right,
}

impl WasdKey {
    pub const ALL: [WasdKey; 4] = [
        WasdKey::Forward,
        WasdKey::Back,
        WasdKey::Left,
        WasdKey::Right,
    ];

    /// The unshifted character that names this key.
    pub fn ch(self) -> char {
        match self {
            WasdKey::Forward => 'w',
            WasdKey::Back => 's',
            WasdKey::Left => 'a',
            WasdKey::Right => 'd',
        }
    }

    pub fn from_char(ch: char) -> Option<WasdKey> {
        WasdKey::ALL.iter().copied().find(|key| key.ch() == ch)
    }

    fn index(self) -> usize {
        match self {
            WasdKey::Forward => 0,
            WasdKey::Back => 1,
            WasdKey::Left => 2,
            WasdKey::Right => 3,
        }
    }

    /// Camera-relative (forward, right) contribution.
    fn axes(self) -> (i32, i32) {
        match self {
            WasdKey::Forward => (1, 0),
            WasdKey::Back => (-1, 0),
            WasdKey::Left => (0, -1),
            WasdKey::Right => (0, 1),
        }
    }
}

/// The orbit camera's heading in the `fp_live`
/// convention (0 = north, clockwise), from its yaw.
///
/// Derivation, sign-checked against the camera code:
/// the orbit eye sits at target + (sin yaw, ·, cos yaw)
/// in world space (`OrbitCamera::eye`), world is
/// (grid x east, z up, -grid y south), so the eye's
/// grid offset is (sin yaw, -cos yaw) and the camera
/// looks the opposite way: forward grid direction
/// (-sin yaw, cos yaw). An FP heading `h` faces grid
/// (sin h, -cos h) (`FirstPersonCamera::forward`), so
/// `h = yaw + 180` — the same relation the wall-cutaway
/// seating already uses (`eye_dir_for_yaw(heading +
/// 180)` in FP, `eye_dir_for_yaw(yaw)` in orbit: the
/// orbit eye quadrant for a view is the FP quadrant of
/// heading + 180). Yaw 0: eye north of the target,
/// looking south, heading 180. Yaw 90: eye east,
/// looking west, heading 270 — W steps west, D (right
/// of west) steps north. Pinned by test below.
pub fn orbit_heading_deg(yaw_deg: f32) -> f32 {
    if yaw_deg.is_finite() {
        (yaw_deg + 180.0).rem_euclid(360.0)
    } else {
        180.0
    }
}

/// The diagonal chord state machine (plan Phase 3b).
///
/// Feed it WASD press/release events, a periodic
/// `tick`, and `reply` when the previous move has
/// taken effect (position/turn changed — the caller
/// gates publishes through [`MoveReplyGate`]); it
/// returns the key codes to forward (0 or 1 per call —
/// moves never queue). Time is injected
/// milliseconds on the caller's monotonic clock and the
/// heading is read at SEND time (assistant default,
/// documented in the report): a mouse-turn during the
/// 60 ms chord window, or while a chord is held between
/// turns, steers the step that actually executes,
/// because camera-relative means relative to where the
/// camera points when the step happens.
///
/// Behaviour, case by case (each pinned by a test):
/// - First press waits up to the chord window for a
///   perpendicular key; expiry sends the straight step.
/// - A tap released inside the window sends its straight
///   step immediately on release.
/// - W+D / W+A / S+D / S+A inside the window send ONE
///   diagonal at once (one turn), in either press order.
/// - A perpendicular press AFTER the window is a second
///   move: the first step already sent, the new key
///   joins the held set and the next repeat (on reply)
///   is the diagonal. Two moves, two turns.
/// - Opposite keys cancel: W+S (or A+D) sends nothing
///   while both are held. Releasing one opposite after
///   the window sends the remaining key's step at once;
///   releasing it inside the window leaves the pending
///   step to its deadline / tap rules — except a tap
///   that was cancelled mid-window sends nothing (the
///   player changed their mind, then let go).
/// - Three keys held: the axes sum (W+D+A = forward;
///   A and D cancel). A chord completed by a RELEASE
///   (W+D+A, release A) sends the diagonal at once if
///   nothing has sent yet.
/// - OS key repeat is ignored (`repeat` presses), as is
///   a duplicate press of an already-held key.
/// - Held keys repeat only after the previous move is
///   answered (`reply`), or the reply timeout expires:
///   one step per turn, never a queue. The repeat is
///   the CURRENT held combination, so rolling from W to
///   W+D mid-hold turns the next step diagonal, and
///   releasing D while holding W through a reply
///   repeats straight. A staggered release (both keys
///   let go, one slightly early, before the reply)
///   adds no step: nothing is held when the reply
///   lands.
/// - `clear` (focus loss, menu open, scheme switch)
///   drops all held state and sends nothing; later
///   releases of those keys are ignored, so no key can
///   stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChordMachine {
    window_ms: u64,
    reply_timeout_ms: u64,
    held: [bool; 4],
    /// A press (or press set) that has not sent yet,
    /// waiting out the chord window: the deadline, and
    /// whether the combination was cancelled (opposite
    /// keys) at any point during the wait — a cancelled
    /// tap sends nothing on release.
    pending: Option<(u64, bool)>,
    /// A move sent and not yet answered: when it sent.
    /// Held repeats wait for `reply` or the timeout.
    awaiting_since: Option<u64>,
    /// Whether this hold episode (held set non-empty
    /// since it was last empty) has sent a move. Gates
    /// the cancel-release send: releasing one of a
    /// cancelled pair sends only if nothing sent yet —
    /// after a chord, a staggered release must not add
    /// a straight step.
    episode_sent: bool,
}

impl Default for ChordMachine {
    fn default() -> Self {
        Self::new(WASD_CHORD_WINDOW_DEFAULT_MS)
    }
}

impl ChordMachine {
    pub fn new(window_ms: u64) -> Self {
        ChordMachine {
            window_ms: window_ms.min(WASD_CHORD_WINDOW_MAX_MS),
            reply_timeout_ms: WASD_REPLY_TIMEOUT_MS,
            held: [false; 4],
            pending: None,
            awaiting_since: None,
            episode_sent: false,
        }
    }

    /// Retune the chord window (a settings pick / file
    /// reload). A pending wait keeps its deadline.
    pub fn set_window_ms(&mut self, window_ms: u64) {
        self.window_ms = window_ms.min(WASD_CHORD_WINDOW_MAX_MS);
    }

    pub fn window_ms(&self) -> u64 {
        self.window_ms
    }

    /// Anything held, pending, or awaiting an answer —
    /// the window ticks the machine while this holds.
    pub fn is_active(&self) -> bool {
        self.pending.is_some() || self.awaiting_since.is_some() || self.held.iter().any(|&h| h)
    }

    pub fn is_held(&self, key: WasdKey) -> bool {
        self.held[key.index()]
    }

    /// The held combination as camera-relative axes;
    /// (0, 0) is cancelled / nothing held.
    fn combo(&self) -> (i32, i32) {
        let mut forward = 0;
        let mut right = 0;
        for key in WasdKey::ALL {
            if self.held[key.index()] {
                let (f, r) = key.axes();
                forward += f;
                right += r;
            }
        }
        (forward, right)
    }

    /// Send the current combination at `heading_deg`,
    /// if it names a direction. Marks the episode sent
    /// and starts the reply wait.
    fn send_combo(&mut self, now_ms: u64, heading_deg: f32) -> Vec<i32> {
        let (forward, right) = self.combo();
        if forward == 0 && right == 0 {
            return Vec::new();
        }
        self.pending = None;
        self.episode_sent = true;
        self.awaiting_since = Some(now_ms);
        vec![direction_key_code(camera_relative_delta(
            heading_deg,
            RelativeDir { forward, right },
        ))]
    }

    /// A WASD press. `repeat` is the OS key-repeat flag
    /// (winit `KeyEvent::repeat`): repeats never send,
    /// never extend the window — held repetition is the
    /// reply-gated path, not the OS's.
    pub fn press(
        &mut self,
        key: WasdKey,
        repeat: bool,
        now_ms: u64,
        heading_deg: f32,
    ) -> Vec<i32> {
        if repeat || self.held[key.index()] {
            return Vec::new();
        }
        self.held[key.index()] = true;
        if self.awaiting_since.is_some() {
            // A move is unanswered: the new key joins the
            // held set and shapes the NEXT repeat (on
            // reply), it does not queue a move of its
            // own. Unless the wait already timed out —
            // then this press is the release of the wait
            // and the current combination sends now.
            if self.reply_timed_out(now_ms) {
                self.awaiting_since = None;
                return self.send_combo(now_ms, heading_deg);
            }
            return Vec::new();
        }
        if let Some((deadline, cancelled)) = self.pending {
            let (forward, right) = self.combo();
            if forward != 0 && right != 0 {
                // Perpendicular key inside the window:
                // one diagonal, one turn, at once.
                return self.send_combo(now_ms, heading_deg);
            }
            // Opposite key (cancelled) or a third key
            // whose axes still name one direction: keep
            // waiting out the original window.
            let cancelled = cancelled || (forward == 0 && right == 0);
            self.pending = Some((deadline, cancelled));
            return Vec::new();
        }
        if self.window_ms == 0 {
            // A zero window is "no chord wait": send on
            // the press itself.
            return self.send_combo(now_ms, heading_deg);
        }
        self.pending = Some((now_ms.saturating_add(self.window_ms), false));
        Vec::new()
    }

    /// A WASD release.
    pub fn release(&mut self, key: WasdKey, now_ms: u64, heading_deg: f32) -> Vec<i32> {
        if !self.held[key.index()] {
            // Never pressed, or cleared under it (focus
            // loss / menu): no stuck key, no send.
            return Vec::new();
        }
        self.held[key.index()] = false;
        let (forward, right) = self.combo();
        if let Some((_, cancelled)) = self.pending {
            if !self.held.iter().any(|&h| h) {
                // Tap: released inside the window. Send
                // the straight step at once — unless the
                // tap was cancelled mid-window (W+S, let
                // go of both), which sends nothing.
                self.pending = None;
                self.episode_sent = false;
                if cancelled {
                    return Vec::new();
                }
                let (f, r) = key.axes();
                self.episode_sent = true;
                self.awaiting_since = Some(now_ms);
                return vec![direction_key_code(camera_relative_delta(
                    heading_deg,
                    RelativeDir {
                        forward: f,
                        right: r,
                    },
                ))];
            }
            if forward != 0 && right != 0 {
                // Chord completed by a release (W+D+A,
                // release A): the diagonal sends at once.
                return self.send_combo(now_ms, heading_deg);
            }
            // Still pending: the deadline stands. A
            // combination that is cancelled now marks
            // the pending tap cancelled.
            if forward == 0 && right == 0 {
                if let Some((deadline, _)) = self.pending {
                    self.pending = Some((deadline, true));
                }
            }
            return Vec::new();
        }
        if !self.held.iter().any(|&h| h) {
            self.episode_sent = false;
            return Vec::new();
        }
        if self.awaiting_since.is_none() && !self.episode_sent {
            // Releasing one of a cancelled pair after
            // the window (W+S held past it, release S):
            // the remaining key steps at once. After a
            // sent chord (`episode_sent`) this same
            // release is the staggered release and sends
            // nothing — the repeat path owns what a
            // still-held key does next.
            return self.send_combo(now_ms, heading_deg);
        }
        Vec::new()
    }

    fn reply_timed_out(&self, now_ms: u64) -> bool {
        self.awaiting_since
            .is_some_and(|since| now_ms.saturating_sub(since) >= self.reply_timeout_ms)
    }

    /// Periodic tick: chord-window expiry sends the
    /// pending step; reply-timeout expiry releases a
    /// held repeat. Called every frame by the window
    /// while [`ChordMachine::is_active`].
    pub fn tick(&mut self, now_ms: u64, heading_deg: f32) -> Vec<i32> {
        if let Some((deadline, _)) = self.pending {
            if now_ms >= deadline {
                self.pending = None;
                // Cancelled at expiry (W+S): nothing
                // sends, and the episode stays unsent so
                // releasing one opposite steps (release
                // path). A live combination sends.
                return self.send_combo(now_ms, heading_deg);
            }
            return Vec::new();
        }
        if self.reply_timed_out(now_ms) {
            self.awaiting_since = None;
            if self.held.iter().any(|&h| h) {
                return self.send_combo(now_ms, heading_deg);
            }
            self.episode_sent = false;
        }
        Vec::new()
    }

    /// The previous move took effect: the caller has
    /// seen the player's position or the turn counter
    /// change since the move was sent ([`MoveReplyGate`]
    /// — NOT any publish; UI frames and light-only
    /// deltas answer nothing). A still-held combination
    /// repeats at once, one step per answered move;
    /// nothing held (tap, or a staggered release that
    /// already let go) repeats nothing. A reply during
    /// the chord window does not shorten it: the pending
    /// step is not the move being answered.
    pub fn reply(&mut self, now_ms: u64, heading_deg: f32) -> Vec<i32> {
        if self.awaiting_since.take().is_none() {
            return Vec::new();
        }
        if self.held.iter().any(|&h| h) {
            return self.send_combo(now_ms, heading_deg);
        }
        self.episode_sent = false;
        Vec::new()
    }

    /// Drop all held state, sending nothing: focus
    /// loss, a menu opening (UiInput), or the scheme
    /// switching away from WASD. Releases that arrive
    /// afterwards are ignored (`release` guards on the
    /// held set), so no key sticks and no step fires
    /// from a chord the player can no longer see.
    pub fn clear(&mut self) {
        self.held = [false; 4];
        self.pending = None;
        self.awaiting_since = None;
        self.episode_sent = false;
    }
}

/// The facts that prove a sent move took effect: the
/// player's tile and the game turn, as last published
/// in the wire scene. Either may be absent (no player
/// entity yet, a peer sending no environment sample).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveStamp {
    pub player_pos: Option<[i32; 3]>,
    pub turn: Option<i64>,
}

/// Which publishes answer a sent WASD move
/// (fp-review fix 2). The pre-fix wiring released the
/// held repeat on ANY new UI frame or wire scene, so
/// a delta, a light update and a UI frame answering
/// one step could each release another — the player
/// kept walking after letting go. This gate releases
/// exactly once per move, and only when the player's
/// position or the turn counter has changed since
/// that move was sent; a blocked move (neither
/// changes) falls to the chord machine's reply
/// timeout, as before.
///
/// Shape: `arm` with the stamp current at send time,
/// then `observe` every newly published stamp. The
/// first observed change disarms and reports true;
/// further publishes report false until the next
/// `arm` (the repeat that change released). A field
/// absent at arm time is adopted from the first
/// publish that carries it WITHOUT releasing — a
/// fact appearing is not a fact changing — so a
/// peer that starts publishing turn mid-hold cannot
/// manufacture a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveReplyGate {
    baseline: Option<MoveStamp>,
}

impl MoveReplyGate {
    pub fn new() -> Self {
        MoveReplyGate { baseline: None }
    }

    /// A move was just sent against `stamp` (the last
    /// published facts at send time).
    pub fn arm(&mut self, stamp: MoveStamp) {
        self.baseline = Some(stamp);
    }

    /// Forget any armed move (focus loss / menu /
    /// scheme switch, alongside `ChordMachine::clear`):
    /// a later publish must not release a repeat for a
    /// hold episode that is already over.
    pub fn clear(&mut self) {
        self.baseline = None;
    }

    pub fn is_armed(&self) -> bool {
        self.baseline.is_some()
    }

    /// A publish landed carrying `stamp`. True exactly
    /// once per armed move: when position or turn
    /// differs from the arm-time baseline. Publishes
    /// that change neither (UI frames, light-only
    /// deltas, entity churn elsewhere) return false
    /// and leave the gate armed.
    pub fn observe(&mut self, stamp: MoveStamp) -> bool {
        let Some(mut baseline) = self.baseline else {
            return false;
        };
        let pos_changed = matches!(
            (baseline.player_pos, stamp.player_pos),
            (Some(a), Some(b)) if a != b
        );
        let turn_changed = matches!(
            (baseline.turn, stamp.turn),
            (Some(a), Some(b)) if a != b
        );
        if pos_changed || turn_changed {
            self.baseline = None;
            return true;
        }
        // No change: adopt facts the baseline lacked,
        // so their later change is measured from the
        // first value seen, not from absence.
        if baseline.player_pos.is_none() {
            baseline.player_pos = stamp.player_pos;
        }
        if baseline.turn.is_none() {
            baseline.turn = stamp.turn;
        }
        self.baseline = Some(baseline);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fp_live::FP_DIRECTIONS;
    use ui_share::input::KEY_KEYPAD_0;

    const NORTH: f32 = 0.0;
    // Numpad codes by compass point (direction_key_code).
    const KP_N: i32 = KEY_KEYPAD_0 + 8;
    const KP_NE: i32 = KEY_KEYPAD_0 + 9;
    const KP_NW: i32 = KEY_KEYPAD_0 + 7;
    const KP_E: i32 = KEY_KEYPAD_0 + 6;
    const KP_S: i32 = KEY_KEYPAD_0 + 2;
    const KP_W: i32 = KEY_KEYPAD_0 + 4;

    fn machine() -> ChordMachine {
        ChordMachine::new(60)
    }

    #[test]
    fn chord_inside_window_one_diagonal_either_order() {
        // Plan: W then D inside 60 ms = one NW at north (screen-right is west: left-handed world mapping, Joey PC 2026-12-29).
        let mut m = machine();
        assert!(m.press(WasdKey::Forward, false, 0, NORTH).is_empty());
        assert_eq!(m.press(WasdKey::Right, false, 30, NORTH), vec![KP_NW]);
        // D then W: the same one diagonal.
        let mut m = machine();
        assert!(m.press(WasdKey::Right, false, 0, NORTH).is_empty());
        assert_eq!(m.press(WasdKey::Forward, false, 59, NORTH), vec![KP_NW]);
        // Exactly at the deadline the window has expired:
        // tick sends the straight step first.
        let mut m = machine();
        assert!(m.press(WasdKey::Forward, false, 0, NORTH).is_empty());
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
    }

    #[test]
    fn chord_after_window_two_moves() {
        // Plan: W then D after the window = two moves.
        // The straight step sends at expiry; D joins the
        // held set and the reply repeat is the diagonal —
        // a second move, a second turn.
        let mut m = machine();
        assert!(m.press(WasdKey::Forward, false, 0, NORTH).is_empty());
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        assert!(m.press(WasdKey::Right, false, 120, NORTH).is_empty());
        assert_eq!(m.reply(150, NORTH), vec![KP_NW]);
    }

    #[test]
    fn quick_tap_one_straight_step_on_release() {
        let mut m = machine();
        assert!(m.press(WasdKey::Forward, false, 0, NORTH).is_empty());
        assert_eq!(m.release(WasdKey::Forward, 20, NORTH), vec![KP_N]);
        // Nothing repeats: the reply finds nothing held.
        assert!(m.reply(100, NORTH).is_empty());
        assert!(m.tick(1000, NORTH).is_empty());
        // A held press sends at window expiry, not before.
        let mut m = machine();
        assert!(m.press(WasdKey::Right, false, 0, NORTH).is_empty());
        assert!(m.tick(59, NORTH).is_empty());
        assert_eq!(m.tick(60, NORTH), vec![KP_W]);
    }

    #[test]
    fn staggered_release_after_chord_no_extra_step() {
        // Plan: W+D chord, release D slightly early, then
        // W, both before the reply: exactly one move.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.press(WasdKey::Right, false, 20, NORTH), vec![KP_NW]);
        assert!(m.release(WasdKey::Right, 80, NORTH).is_empty());
        assert!(m.release(WasdKey::Forward, 110, NORTH).is_empty());
        assert!(m.reply(150, NORTH).is_empty(), "no extra step");
        assert!(m.tick(2000, NORTH).is_empty());
        assert!(!m.is_active());
        // Defined counterpart: releasing D but HOLDING W
        // through the reply is a held-key repeat, straight.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.press(WasdKey::Right, false, 20, NORTH), vec![KP_NW]);
        assert!(m.release(WasdKey::Right, 80, NORTH).is_empty());
        assert_eq!(m.reply(150, NORTH), vec![KP_N]);
    }

    #[test]
    fn opposite_keys_cancel_and_release_behaviour() {
        // W+S inside the window: nothing while both held,
        // past the window too.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert!(m.press(WasdKey::Back, false, 20, NORTH).is_empty());
        assert!(m.tick(60, NORTH).is_empty(), "cancelled at expiry");
        assert!(m.tick(500, NORTH).is_empty());
        // Release behaviour (defined): releasing one
        // opposite after the window steps the remaining
        // key at once.
        assert_eq!(m.release(WasdKey::Back, 600, NORTH), vec![KP_N]);
        // A+D likewise.
        let mut m = machine();
        m.press(WasdKey::Left, false, 0, NORTH);
        m.press(WasdKey::Right, false, 10, NORTH);
        assert!(m.tick(100, NORTH).is_empty());
        assert_eq!(m.release(WasdKey::Right, 200, NORTH), vec![KP_E]);
        // Releasing one opposite INSIDE the window: the
        // pending step keeps its deadline.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        m.press(WasdKey::Back, false, 10, NORTH);
        assert!(m.release(WasdKey::Back, 20, NORTH).is_empty());
        assert!(m.tick(59, NORTH).is_empty());
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        // A cancelled tap let go entirely sends nothing.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        m.press(WasdKey::Back, false, 10, NORTH);
        assert!(m.release(WasdKey::Back, 20, NORTH).is_empty());
        assert!(m.release(WasdKey::Forward, 30, NORTH).is_empty());
        assert!(m.tick(500, NORTH).is_empty());
        assert!(!m.is_active());
    }

    #[test]
    fn three_keys_held_axes_sum() {
        // W+D sends the diagonal; A joins during the wait
        // (axes sum to forward) and shapes the repeat.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.press(WasdKey::Right, false, 10, NORTH), vec![KP_NW]);
        assert!(m.press(WasdKey::Left, false, 20, NORTH).is_empty());
        assert_eq!(m.reply(100, NORTH), vec![KP_N], "D+A cancel");
        // W+A+D inside the window: no diagonal (A+D
        // cancel), expiry sends forward; releasing A
        // completes the chord on release only when
        // nothing has sent — here forward already sent,
        // so the reply repeat is the diagonal.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.press(WasdKey::Left, false, 10, NORTH), vec![KP_NE]);
        // (W+A is the NW diagonal — sent at once.)
        // Chord completed by release: W+D+A cannot form
        // inside one window without W+D firing first, so
        // build it cancelled-first: A+D cancel, then W
        // (forward), release A inside the window.
        let mut m = machine();
        m.press(WasdKey::Left, false, 0, NORTH);
        m.press(WasdKey::Right, false, 10, NORTH);
        assert!(m.press(WasdKey::Forward, false, 20, NORTH).is_empty());
        assert_eq!(m.release(WasdKey::Left, 30, NORTH), vec![KP_NW]);
        // All four held: cancelled, nothing ever sends
        // until a release names a direction.
        let mut m = machine();
        for (i, key) in WasdKey::ALL.iter().enumerate() {
            m.press(*key, false, i as u64 * 10, NORTH);
        }
        assert!(m.tick(500, NORTH).is_empty());
        assert_eq!(m.release(WasdKey::Back, 600, NORTH), vec![KP_N]);
    }

    #[test]
    fn os_repeat_ignored() {
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        // OS repeats during the window: no send, no
        // window extension.
        assert!(m.press(WasdKey::Forward, true, 30, NORTH).is_empty());
        assert!(m.press(WasdKey::Forward, true, 50, NORTH).is_empty());
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        // Repeats while awaiting / held: nothing. A
        // duplicate non-repeat press of a held key is
        // likewise ignored.
        assert!(m.press(WasdKey::Forward, true, 200, NORTH).is_empty());
        assert!(m.press(WasdKey::Forward, false, 300, NORTH).is_empty());
        assert_eq!(m.reply(400, NORTH), vec![KP_N], "one repeat per reply");
    }

    #[test]
    fn focus_lost_mid_chord_nothing_sent_no_stuck_key() {
        // Plan: focus lost mid-chord = nothing sent, and
        // the releases that arrive later stick nothing.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        m.clear();
        assert!(m.tick(500, NORTH).is_empty());
        assert!(m.release(WasdKey::Forward, 600, NORTH).is_empty());
        assert!(!m.is_active());
        // A fresh press after clear works normally.
        m.press(WasdKey::Forward, false, 700, NORTH);
        assert_eq!(m.release(WasdKey::Forward, 720, NORTH), vec![KP_N]);
        // Clear while awaiting a reply: the reply repeats
        // nothing and the held key is forgotten.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        m.clear();
        assert!(m.reply(100, NORTH).is_empty());
        assert!(m.release(WasdKey::Forward, 110, NORTH).is_empty());
        assert!(!m.is_held(WasdKey::Forward));
    }

    #[test]
    fn every_chord_at_all_eight_headings() {
        // Plan: every chord (4 diagonals) at all 8
        // headings. Forward-right at heading octant i is
        // FP_DIRECTIONS[i+7], etc. (screen-right is
        // map-counterclockwise, fp_live convention).
        let chords = [
            (WasdKey::Forward, WasdKey::Right, 7usize),
            (WasdKey::Back, WasdKey::Right, 5),
            (WasdKey::Back, WasdKey::Left, 3),
            (WasdKey::Forward, WasdKey::Left, 1),
        ];
        for (i, _) in FP_DIRECTIONS.iter().enumerate() {
            let heading = i as f32 * 45.0;
            for (first, second, offset) in chords {
                let mut m = machine();
                assert!(m.press(first, false, 0, heading).is_empty());
                let want = direction_key_code(FP_DIRECTIONS[(i + offset) % 8]);
                assert_eq!(
                    m.press(second, false, 10, heading),
                    vec![want],
                    "heading {heading} chord {first:?}+{second:?}"
                );
            }
            // Straights too: W/S/A/D at this heading.
            for (key, offset) in [
                (WasdKey::Forward, 0usize),
                (WasdKey::Right, 6),
                (WasdKey::Back, 4),
                (WasdKey::Left, 2),
            ] {
                let mut m = machine();
                m.press(key, false, 0, heading);
                let want = direction_key_code(FP_DIRECTIONS[(i + offset) % 8]);
                assert_eq!(m.tick(60, heading), vec![want], "heading {heading} {key:?}");
            }
        }
    }

    #[test]
    fn held_repeat_gated_on_reply_and_timeout() {
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        // No reply, no repeat — ticking does not queue.
        assert!(m.tick(200, NORTH).is_empty());
        assert!(m.tick(500, NORTH).is_empty());
        // The reply releases exactly one repeat. Each
        // further answer releases exactly one more —
        // one step per answer, never two per answer,
        // and replies are never banked (below).
        assert_eq!(m.reply(520, NORTH), vec![KP_N]);
        assert_eq!(m.reply(530, NORTH), vec![KP_N]);
        // Timeout release: WASD_REPLY_TIMEOUT_MS after
        // the send, a still-held key repeats anyway.
        assert!(m.tick(530 + WASD_REPLY_TIMEOUT_MS - 1, NORTH).is_empty());
        assert_eq!(m.tick(530 + WASD_REPLY_TIMEOUT_MS, NORTH), vec![KP_N]);
        // A press after the timeout also releases the
        // wait, sending the new combination once.
        assert!(m.press(WasdKey::Right, false, 1100, NORTH).is_empty());
        let sent_at = 530 + WASD_REPLY_TIMEOUT_MS;
        assert_eq!(
            m.press(WasdKey::Left, false, sent_at + WASD_REPLY_TIMEOUT_MS, NORTH),
            vec![KP_N],
            "W+D+A after timeout sends the summed combo once"
        );
        // A reply with nothing awaiting banks nothing:
        // it neither sends nor pre-releases the tap's
        // later send.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert!(m.reply(10, NORTH).is_empty(), "reply during window");
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        assert!(m.tick(200, NORTH).is_empty(), "banked reply released a repeat");
        // Held chord repeats as a chord.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.press(WasdKey::Right, false, 10, NORTH), vec![KP_NW]);
        assert_eq!(m.reply(100, NORTH), vec![KP_NW]);
        assert_eq!(m.reply(200, NORTH), vec![KP_NW]);
    }

    #[test]
    fn heading_read_at_send_time() {
        // Defined behaviour: heading at SEND time. Press
        // facing north, turn east inside the window, the
        // step goes east.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, 0.0);
        assert_eq!(m.tick(60, 90.0), vec![KP_E]);
        // A chord completed after a turn likewise.
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, 0.0);
        assert_eq!(m.press(WasdKey::Right, false, 30, 90.0), vec![KP_NE]);
        // And a held repeat steers with the camera.
        assert_eq!(m.reply(100, 180.0), vec![KEY_KEYPAD_0 + 3]);
    }

    #[test]
    fn orbit_heading_sign_convention() {
        // Yaw 0: eye north of target, looking south.
        assert_eq!(orbit_heading_deg(0.0), 180.0);
        // Non-north proof: yaw 90 puts the orbit eye EAST
        // of the target (eye offset sin/cos), so the
        // camera looks WEST: heading 270, W steps west,
        // D (screen-right of west) steps south.
        assert_eq!(orbit_heading_deg(90.0), 270.0);
        let mut cam = crate::camera::OrbitCamera::new(glam::Vec3::ZERO);
        cam.yaw_deg = 90.0;
        assert!(cam.eye().x > 0.0, "eye east of target at yaw 90");
        let heading = orbit_heading_deg(cam.yaw_deg);
        let mut m = machine();
        m.press(WasdKey::Forward, false, 0, heading);
        assert_eq!(m.tick(60, heading), vec![KP_W], "W = west at orbit yaw 90");
        let mut m = machine();
        m.press(WasdKey::Right, false, 0, heading);
        assert_eq!(m.tick(60, heading), vec![KP_S], "D = south at orbit yaw 90");
        // Yaw 180: eye south, looking north — the default
        // view direction a Classic player expects W to
        // mean at heading 0.
        assert_eq!(orbit_heading_deg(180.0), 0.0);
        assert_eq!(orbit_heading_deg(f32::NAN), 180.0);
        assert_eq!(orbit_heading_deg(270.0), 90.0);
    }

    #[test]
    fn remap_defaults_translate_and_conflicts_rejected() {
        let remaps = WasdRemaps::default();
        assert_eq!(remaps.translate('h'), Some('w'), "h sends wield");
        assert_eq!(remaps.translate('j'), Some('a'), "j sends apply");
        assert_eq!(remaps.translate('k'), Some('s'), "k sends smash");
        assert_eq!(remaps.translate('l'), Some('d'), "l sends drop");
        // Shifted and unbound letters do not translate.
        assert_eq!(remaps.translate('H'), None);
        assert_eq!(remaps.translate('e'), None);
        assert!(remaps.validate().is_ok());

        let mut remaps = WasdRemaps::default();
        // A free letter rebinds and translates.
        assert!(remaps.try_set(RemapAction::Wield, 'u').is_ok());
        assert_eq!(remaps.translate('u'), Some('w'));
        assert_eq!(remaps.translate('h'), None);
        // Conflicts rejected, bindings unchanged: a key
        // already bound, a movement key, the yaw key, a
        // shifted / non-letter key.
        for bad in ['j', 'w', 'a', 's', 'd', 'q', 'U', '1', ';'] {
            let before = remaps;
            assert!(
                remaps.try_set(RemapAction::Wield, bad).is_err(),
                "{bad:?} must be rejected"
            );
            assert_eq!(remaps, before, "rejected rebind changes nothing");
        }
        // Rebinding to the key it already has is fine.
        assert!(remaps.try_set(RemapAction::Wield, 'u').is_ok());
        // A hand-built conflicting set fails validation
        // (the settings-file load path).
        let bad = WasdRemaps {
            wield: 'j',
            ..WasdRemaps::default()
        };
        assert!(bad.validate().is_err());
    }

    // fp-review fix 2: only a position/turn change
    // answers a sent move. The pre-fix wiring released
    // on any UI seq / wire-scene publish, so each of
    // these publishes queued another step.
    fn stamp(pos: [i32; 3], turn: i64) -> MoveStamp {
        MoveStamp {
            player_pos: Some(pos),
            turn: Some(turn),
        }
    }

    #[test]
    fn publish_without_move_does_not_release_repeat() {
        // Held W, step sent; a light-only delta, a UI
        // frame and an entity-churn delta all publish
        // with the same player tile and turn: no repeat
        // is released by any of them, and the gate stays
        // armed for the real answer.
        let mut m = machine();
        let mut gate = MoveReplyGate::new();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        gate.arm(stamp([10, 10, 0], 100));
        for _ in 0..3 {
            assert!(!gate.observe(stamp([10, 10, 0], 100)));
            assert!(gate.is_armed());
        }
        // The move lands: exactly one repeat.
        assert!(gate.observe(stamp([10, 9, 0], 101)));
        assert_eq!(m.reply(200, NORTH), vec![KP_N]);
        gate.arm(stamp([10, 9, 0], 101));
        // Re-observing the same publish (the delta AND
        // the UI frame carrying it) releases nothing.
        assert!(!gate.observe(stamp([10, 9, 0], 101)));
        assert!(!gate.observe(stamp([10, 9, 0], 101)));
    }

    #[test]
    fn turn_only_change_releases_once() {
        // A move that spends a turn without changing
        // tile (waiting against a wall the game charges
        // for, a slow step's first turn): turn alone
        // answers it, once.
        let mut gate = MoveReplyGate::new();
        gate.arm(stamp([10, 10, 0], 100));
        assert!(gate.observe(stamp([10, 10, 0], 101)));
        assert!(!gate.observe(stamp([10, 10, 0], 102)), "disarmed");
        // Position-only (a teleport / knockback with no
        // turn advance in the same publish) likewise.
        gate.arm(stamp([10, 10, 0], 102));
        assert!(gate.observe(stamp([11, 10, 0], 102)));
        assert!(!gate.observe(stamp([12, 10, 0], 103)), "disarmed");
    }

    #[test]
    fn blocked_move_falls_to_timeout_not_publishes() {
        // Blocked: publishes keep arriving, neither fact
        // changes, the repeat comes only from the 500 ms
        // reply timeout — unchanged from before.
        let mut m = machine();
        let mut gate = MoveReplyGate::new();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.tick(60, NORTH), vec![KP_N]);
        gate.arm(stamp([10, 10, 0], 100));
        for t in [100, 200, 300, 400, 500] {
            assert!(!gate.observe(stamp([10, 10, 0], 100)));
            assert!(m.tick(t, NORTH).is_empty(), "no publish-driven repeat at {t}");
        }
        assert_eq!(
            m.tick(60 + WASD_REPLY_TIMEOUT_MS, NORTH),
            vec![KP_N],
            "timeout releases the held repeat"
        );
    }

    #[test]
    fn staggered_release_adds_nothing_through_gate() {
        // W+D chord, both released before the answer:
        // the answering publish releases the gate, but
        // the chord machine finds nothing held and adds
        // no step (the review's walk-after-letting-go).
        let mut m = machine();
        let mut gate = MoveReplyGate::new();
        m.press(WasdKey::Forward, false, 0, NORTH);
        assert_eq!(m.press(WasdKey::Right, false, 20, NORTH), vec![KP_NW]);
        gate.arm(stamp([10, 10, 0], 100));
        assert!(m.release(WasdKey::Right, 80, NORTH).is_empty());
        assert!(m.release(WasdKey::Forward, 110, NORTH).is_empty());
        assert!(gate.observe(stamp([9, 9, 0], 101)));
        assert!(m.reply(150, NORTH).is_empty(), "no extra step");
        assert!(m.tick(2000, NORTH).is_empty());
        assert!(!m.is_active());
    }

    #[test]
    fn absent_facts_adopted_not_counted_as_change() {
        // Armed before any publish carried facts: the
        // first publish's facts are the baseline, not an
        // answer; their later change is.
        let mut gate = MoveReplyGate::new();
        gate.arm(MoveStamp::default());
        assert!(!gate.observe(stamp([10, 10, 0], 100)));
        assert!(!gate.observe(stamp([10, 10, 0], 100)));
        assert!(gate.observe(stamp([10, 9, 0], 100)));
        // One field absent at arm, the other present:
        // appearance of the absent one does not release,
        // change of the present one does.
        let mut gate = MoveReplyGate::new();
        gate.arm(MoveStamp {
            player_pos: Some([10, 10, 0]),
            turn: None,
        });
        assert!(!gate.observe(stamp([10, 10, 0], 100)));
        assert!(gate.observe(stamp([10, 10, 0], 101)));
        // Clear (focus loss) disarms: no stale release.
        gate.arm(stamp([10, 10, 0], 101));
        gate.clear();
        assert!(!gate.observe(stamp([10, 9, 0], 102)));
    }

    #[test]
    fn scheme_names_round_trip() {
        for scheme in [ControlScheme::Classic, ControlScheme::Wasd] {
            assert_eq!(ControlScheme::parse(scheme.name()), Some(scheme));
        }
        assert_eq!(ControlScheme::default(), ControlScheme::Classic);
        assert_eq!(ControlScheme::parse("WASD"), None);
        assert_eq!(ControlScheme::Wasd.label(), "WASD");
    }
}
