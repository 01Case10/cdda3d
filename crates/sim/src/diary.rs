//! Diary + scores (Classic-menus slice 5): bounded
//! diary state behind CDDA's `)` (DEFAULTMODE `diary`
//! -> `diary::show_diary_ui`, src/diary_ui.cpp; DIARY
//! context: navigate_ui_list, leftright, PREV/NEXT_TAB,
//! CONFIRM = edit text, NEW_PAGE `n`, DELETE PAGE `d`,
//! EXPORT_DIARY `e`, VIEW_SCORES `v`, QUIT,
//! HELP_KEYBINDINGS) and the scores window it opens
//! (`show_scores_ui`, src/scores_ui.cpp: achievements /
//! conducts / scores / kills tabs).
//!
//! DECLARED MODEL: a CDDA diary page snapshots character
//! progression (stats/skills/traits/bionics/spells/
//! proficiencies/kills/missions — diary.h diary_page)
//! and the change list diffs it against the previous
//! page. The sim snapshots the counters it actually
//! knows (kills, crafts, missions completed/failed) and
//! diffs those; the rest of CDDA's snapshot is a named
//! gap, not faked lines. Events the sim knows are
//! recorded centrally through
//! `World::record_diary_event` and its typed wrappers:
//! player kills (CDDA kill_tracker counts avatar/
//! follower kills only — kill_tracker.cpp notify(); the
//! sim's equivalent seam is `World::log_player_hit`,
//! which every player-damage path already calls),
//! crafts (`confirm_craft`), mission transitions
//! (`complete_mission`/`fail_mission`), and days
//! survived (clock day rollover in `flush_turn` /
//! `advance_clock`). Export is CDDA's real file write
//! (`export_to_txt`: "<owner>s_diary.txt" in the world
//! save dir; the sim has no save dir, so the directory
//! is `World::diary_export_dir`, defaulting to
//! `./diary_exports` — declared). Achievements/conducts
//! have no sim state: their scores tabs read empty
//! honestly. Scores' TOGGLE_MONSTER_GROUP (`m`) /
//! TOGGLE_NPC_GROUP (`n`) grouping keys are unbound
//! (declared): the kill tracker keys by display name
//! with no monster/NPC split to group by.

use std::collections::BTreeMap;

/// Bounds (declared): the event log evicts oldest past
/// the cap; pages refuse past the cap. CDDA's diary is
/// unbounded on disk; the sim keeps session state
/// bounded like its other stores.
pub const MAX_DIARY_EVENTS: usize = 1024;
pub const MAX_DIARY_PAGES: usize = 512;

/// One recorded event (kill, craft, mission, day).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiaryEvent {
    pub turn: i64,
    pub text: String,
}

/// Counter snapshot a page carries for the change list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiarySnapshot {
    pub kills: u32,
    pub crafts: u32,
    pub missions_completed: u32,
    pub missions_failed: u32,
}

/// One diary page (CDDA diary_page bounded subset):
/// player text + creation turn + counter snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiaryPage {
    pub turn: i64,
    pub text: String,
    pub snapshot: DiarySnapshot,
}

/// World-side diary state.
#[derive(Debug, Clone, Default)]
pub struct DiaryState {
    pub pages: Vec<DiaryPage>,
    pub events: Vec<DiaryEvent>,
    /// Kill tracker (CDDA kill_tracker::kills): victim
    /// display name -> count. CDDA keys by monster type
    /// id; the sim's kill seam knows the display name.
    pub kills: BTreeMap<String, u32>,
    pub crafts: u32,
    pub missions_completed: u32,
    pub missions_failed: u32,
}

impl DiaryState {
    pub fn total_kills(&self) -> u32 {
        self.kills.values().sum()
    }

    pub fn snapshot(&self) -> DiarySnapshot {
        DiarySnapshot {
            kills: self.total_kills(),
            crafts: self.crafts,
            missions_completed: self.missions_completed,
            missions_failed: self.missions_failed,
        }
    }

    /// The one central event recorder. Every typed
    /// wrapper below funnels here; nothing else appends
    /// to `events`.
    pub fn record_event(&mut self, turn: i64, text: impl Into<String>) {
        self.events.push(DiaryEvent { turn, text: text.into() });
        if self.events.len() > MAX_DIARY_EVENTS {
            let excess = self.events.len() - MAX_DIARY_EVENTS;
            self.events.drain(..excess);
        }
    }

    pub fn record_kill(&mut self, turn: i64, victim_name: &str) {
        *self.kills.entry(victim_name.to_string()).or_insert(0) += 1;
        self.record_event(turn, format!("Killed a {victim_name}."));
    }

    pub fn record_craft(&mut self, turn: i64, result_name: &str, batch: usize) {
        self.crafts += batch as u32;
        if batch > 1 {
            self.record_event(turn, format!("Crafted {result_name} x{batch}."));
        } else {
            self.record_event(turn, format!("Crafted {result_name}."));
        }
    }

    /// New page at `turn` (CDDA new_page: empty text,
    /// progression snapshot). Returns the page index, or
    /// None at the declared cap.
    pub fn new_page(&mut self, turn: i64) -> Option<usize> {
        if self.pages.len() >= MAX_DIARY_PAGES {
            return None;
        }
        self.pages.push(DiaryPage {
            turn,
            text: String::new(),
            snapshot: self.snapshot(),
        });
        Some(self.pages.len() - 1)
    }

    pub fn delete_page(&mut self, idx: usize) -> bool {
        if idx < self.pages.len() {
            self.pages.remove(idx);
            true
        } else {
            false
        }
    }

    /// Change-list lines for page `idx`: counter diffs
    /// against the previous page (zero baseline for the
    /// first), CDDA's change-list shape. Empty diff reads
    /// as CDDA's blank change list (no lines).
    pub fn change_lines(&self, idx: usize) -> Vec<String> {
        let Some(page) = self.pages.get(idx) else {
            return Vec::new();
        };
        let prev = if idx == 0 {
            DiarySnapshot::default()
        } else {
            self.pages[idx - 1].snapshot
        };
        let cur = page.snapshot;
        let mut out = Vec::new();
        let mut push = |label: &str, now: u32, before: u32| {
            if now > before {
                out.push(format!("{label}: +{} (total {now})", now - before));
            }
        };
        push("Kills", cur.kills, prev.kills);
        push("Crafted items", cur.crafts, prev.crafts);
        push("Missions completed", cur.missions_completed, prev.missions_completed);
        push("Missions failed", cur.missions_failed, prev.missions_failed);
        out
    }
}
