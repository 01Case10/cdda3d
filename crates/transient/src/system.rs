//! The transient emitter lifecycle: ingest → active → expired.
//!
//! Time is an explicit millisecond clock the caller advances
//! (engine frame time in the live loop; scripted values in the
//! gates). Nothing here reads a wall clock, so every gate is
//! deterministic.

use std::collections::HashSet;

use proto::{EffectEventT, EffectKind, EffectsT};

use crate::params::{family_for, params_for_family, EffectFamily, EmitterParams};

/// Identity of one spawned emitter: the `Effects` message's seq
/// plus the event's index within it. A re-sent message (the
/// protocol's resync paths can produce one) re-presents the same
/// keys and spawns nothing twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EmitterKey {
    pub seq: u64,
    pub index: u32,
}

/// One live (or not-yet-expired) transient effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Emitter {
    pub key: EmitterKey,
    pub kind: EffectKind,
    /// Resolved effect family (a `Copy` enum — P1: the emitter
    /// carries no per-emitter `String`; the wire id is resolved
    /// once at ingest).
    pub family: EffectFamily,
    /// Stable per-effect seed for the engine's noise (FNV-1a over
    /// the original effect id, computed once at ingest — the same
    /// values the engine used to hash itself, so existing effects
    /// render pixel-identical).
    pub seed: u32,
    /// Unit direction of the effect in game tile space, for the
    /// effects that have one: a melee slash's attacker->victim
    /// axis, a projectile's flight direction. `None` for bursts,
    /// flashes, sounds, and for zero-length inputs (a slash or
    /// projectile whose from == to has no direction to draw).
    pub axis: Option<[f32; 3]>,
    /// Game tile coordinates as floats (x east, y south, z up).
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub start_ms: u64,
    pub duration_ms: u32,
    /// `None` for sound markers (no visual emitter; the record
    /// exists so the engine can route the marker to audio).
    pub params: Option<EmitterParams>,
}

impl Emitter {
    /// Progress in [0, 1] at `now_ms`. A zero-duration event is an
    /// instant marker: progress is 1 from its start instant on.
    pub fn progress(&self, now_ms: u64) -> f32 {
        if self.duration_ms == 0 {
            return if now_ms >= self.start_ms { 1.0 } else { 0.0 };
        }
        let elapsed = now_ms.saturating_sub(self.start_ms) as f32;
        (elapsed / self.duration_ms as f32).clamp(0.0, 1.0)
    }

    /// Alive at `now_ms`: started, and not yet at the end of its
    /// duration. The end instant itself is expired — an effect
    /// with duration D spawned at T occupies [T, T+D), so at T+D
    /// the next frame is clean (gate 8.5: no leftovers).
    pub fn alive(&self, now_ms: u64) -> bool {
        now_ms >= self.start_ms && now_ms < self.start_ms + self.duration_ms as u64
    }

    /// Current position in game tile space. Projectiles travel
    /// from → to linearly over the duration (the protocol carries
    /// endpoints + duration and no curve — see crate docs); every
    /// other kind sits at its target tile (`to`), which for a
    /// burst/flash is the tile the game says it happens on.
    pub fn position(&self, now_ms: u64) -> [f32; 3] {
        if self.kind != EffectKind::Projectile {
            return self.to;
        }
        let t = self.progress(now_ms);
        [
            self.from[0] + (self.to[0] - self.from[0]) * t,
            self.from[1] + (self.to[1] - self.from[1]) * t,
            self.from[2] + (self.to[2] - self.from[2]) * t,
        ]
    }
}

fn pos(p: &Option<proto::Vec3iT>) -> [f32; 3] {
    match p {
        Some(v) => [v.x as f32, v.y as f32, v.z as f32],
        None => [0.0, 0.0, 0.0],
    }
}

#[derive(Debug, Default)]
pub struct TransientSystem {
    emitters: Vec<Emitter>,
    spawned: HashSet<EmitterKey>,
    /// Highest seq ingested so far. The stale check compares
    /// against this field in O(1) (P1 — it used to re-scan the
    /// whole `spawned` set for its max on every message, so
    /// ingest cost grew linearly with session length).
    max_seq: u64,
    now_ms: u64,
}

impl TransientSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Highest `Effects` seq ingested so far.
    pub fn max_seq(&self) -> u64 {
        self.max_seq
    }

    /// How many (seq, index) keys are retained for idempotency.
    /// Pruned to the latest seq on every ingest (P1), so this
    /// stays bounded however long the session runs.
    pub fn spawned_len(&self) -> usize {
        self.spawned.len()
    }

    /// Ingest one `Effects` message at the current clock. Returns
    /// how many emitters were newly spawned. Events whose key was
    /// already spawned (re-send) are skipped; a message whose seq
    /// is older than one already ingested is dropped whole — its
    /// effects belong to a past the renderer has already shown,
    /// and replaying them would put effects on the wrong tiles at
    /// the wrong times (gate 8.5).
    pub fn ingest(&mut self, effects: &EffectsT) -> usize {
        if effects.seq < self.max_seq {
            return 0;
        }
        if effects.seq > self.max_seq {
            self.max_seq = effects.seq;
        }
        let mut spawned_now = 0;
        if let Some(events) = &effects.events {
            for (i, ev) in events.iter().enumerate() {
                let key = EmitterKey {
                    seq: effects.seq,
                    index: i as u32,
                };
                if !self.spawned.insert(key) {
                    continue;
                }
                self.emitters
                    .push(Emitter::from_event(key, ev, self.now_ms));
                spawned_now += 1;
            }
        }
        // Keys for older seqs can never be consulted again: any
        // message with seq < max_seq is dropped whole above, so
        // prune them (P1 — the set used to grow unboundedly with
        // session length).
        let max = self.max_seq;
        self.spawned.retain(|k| k.seq == max);
        spawned_now
    }

    /// Advance the clock and expire finished emitters. The clock
    /// is monotonic: moving it backwards is ignored (a stale frame
    /// timestamp must not resurrect expired effects). Retention
    /// is "not yet ended", not "alive": a delayed emitter whose
    /// start is still in the future must survive until its start
    /// (pruning it here would delete the impact flash before the
    /// bullet arrives). The alive-at-a-time view is the snapshot
    /// constructors' job (`TransientScene::from_effects`,
    /// `LiveWorld::transient_scene_at`, `TransientScene::at`).
    pub fn advance(&mut self, now_ms: u64) {
        if now_ms > self.now_ms {
            self.now_ms = now_ms;
        }
        let now = self.now_ms;
        self.emitters.retain(|e| now < e.start_ms + e.duration_ms as u64);
    }

    /// Cap the concurrent emitters (P1, slice 4 — a horde turn
    /// can queue dozens of effects in one flush, and the GPU
    /// overdraw is the cost, not the ingest). Priority emitters
    /// are kept first, in spawn order; the remaining slots go
    /// to the newest non-priority ones. Spawn order is preserved
    /// in the result, so rendering stays stable.
    pub fn cap_concurrent(&mut self, max: usize, priority: impl Fn(&Emitter) -> bool) {
        if self.emitters.len() <= max {
            return;
        }
        let mut keep = vec![false; self.emitters.len()];
        let mut kept = 0usize;
        for (i, e) in self.emitters.iter().enumerate() {
            if kept >= max {
                break;
            }
            if priority(e) {
                keep[i] = true;
                kept += 1;
            }
        }
        if kept < max {
            for (i, e) in self.emitters.iter().enumerate().rev() {
                if kept >= max {
                    break;
                }
                if !priority(e) && !keep[i] {
                    keep[i] = true;
                    kept += 1;
                }
            }
        }
        let mut i = 0;
        self.emitters.retain(|_| {
            let k = keep[i];
            i += 1;
            k
        });
    }

    /// Emitters retained by the system, in spawn order. This is
    /// the retained set, not the alive set: a delayed emitter
    /// whose start is still in the future is retained (see
    /// `advance`) and appears here. For the alive-at-a-time
    /// view, use the snapshot constructors.
    pub fn active(&self) -> &[Emitter] {
        &self.emitters
    }

    pub fn is_empty(&self) -> bool {
        self.emitters.is_empty()
    }
}

impl Emitter {
    fn from_event(key: EmitterKey, ev: &EffectEventT, start_ms: u64) -> Self {
        let id = ev.effect_id.as_deref().unwrap_or("");
        let from = pos(&ev.from_pos);
        let to = pos(&ev.to_pos);
        // A zero-length scratch is degenerate input: fall back to
        // a plain HitFlash (never panic, never a NaN-oriented
        // quad in slice 4). The id stays "melee_scratch", but the
        // scratch family is kind-gated, so the fallback resolves
        // to flash parameters — see `family_for`.
        let mut kind = ev.kind;
        if kind == EffectKind::MeleeSlash && from == to {
            kind = EffectKind::HitFlash;
        }
        // Unit axis for the effects that have one (slash axis,
        // flight direction). Zero-length inputs get None.
        let axis = if kind == EffectKind::MeleeSlash || kind == EffectKind::Projectile {
            let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if len > 0.0 {
                Some([d[0] / len, d[1] / len, d[2] / len])
            } else {
                None
            }
        } else {
            None
        };
        // FNV-1a over the wire id — the seed the engine used to
        // hash itself (same values, so existing effects render
        // pixel-identical); computed once here, not per frame.
        let mut seed = 2166136261u32;
        for b in id.bytes() {
            seed = (seed ^ b as u32).wrapping_mul(16777619);
        }
        let family = family_for(kind, id);
        Self {
            key,
            kind,
            family,
            seed,
            axis,
            from,
            to,
            // Delayed start: the emitter becomes alive at
            // ingest + delay_ms (a projectile's impact flash
            // waits out the flight) and expires at
            // start + duration. Default 0 — every pre-delay
            // emitter starts at ingest, as before.
            start_ms: start_ms + ev.delay_ms as u64,
            duration_ms: ev.duration_ms,
            params: params_for_family(family),
        }
    }
}
