//! Missions (Classic-menus slice 5): bounded mission
//! state behind CDDA's `M` (DEFAULTMODE `missions` and
//! OVERMAP `MISSIONS` -> `game::list_missions`,
//! src/mission_ui.cpp).
//!
//! DECLARED MODEL: CDDA missions are missiondef instances
//! with goals, deadlines, targets and reward tables
//! (mission.h); the sim has no missiondef corpus, NPC
//! givers or goal evaluation yet, so a mission here is
//! the bounded record the UI and other systems need:
//! name, description, origin ("Given by"), faction id,
//! target/objective text, reward text, optional deadline
//! turn, and status (active/completed/failed — CDDA's
//! three mission_ui tabs). State starts EMPTY (a fresh
//! survivor has no missions; the empty tabs read CDDA's
//! own empty lines) and is seeded by scene `[[missions]]`
//! tables or added at runtime through
//! `World::add_mission` — the seam NPC dialogue
//! (slice 11) will offer missions through.
//! `World::complete_mission` / `World::fail_mission` are
//! the only status transitions; CDDA's mission UI itself
//! has NO abandon/complete verb (mission_ui.cpp registers
//! navigate/leftright/NEXT_TAB/PREV_TAB/SELECT/CONFIRM/
//! QUIT/HELP_KEYBINDINGS only), so none is invented —
//! CONFIRM on the ACTIVE tab sets the current objective
//! (`avatar::set_active_mission`), exactly as upstream.

/// CDDA mission_ui tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionStatus {
    Active,
    Completed,
    Failed,
}

impl MissionStatus {
    pub fn parse(s: &str) -> Option<MissionStatus> {
        match s {
            "active" => Some(MissionStatus::Active),
            "completed" => Some(MissionStatus::Completed),
            "failed" => Some(MissionStatus::Failed),
            _ => None,
        }
    }
}

/// How a mission enters the world (scene seed, dialogue
/// offer, future missiondef instantiation).
#[derive(Debug, Clone, Default)]
pub struct MissionSpec {
    /// Missiondef id when one exists ("" = ad-hoc).
    pub type_id: String,
    pub name: String,
    pub description: String,
    /// "Given by" display text (CDDA: the giver NPC's
    /// name; the sim has no NPCs yet, so the giver is
    /// named text the offering system supplies).
    pub origin: String,
    /// Faction id (factions.rs seed ids; "" = none).
    pub faction: String,
    /// Objective/target text (CDDA shows target omt
    /// coordinates; the sim has no mission targets in
    /// worldgen, so the offering system names the target).
    pub target: String,
    /// Reward text (CDDA likely-rewards; display only —
    /// paying rewards is the offering system's job).
    pub reward: String,
    pub status: Option<MissionStatus>,
    pub deadline_turn: Option<i64>,
}

/// One bounded mission record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mission {
    pub id: u32,
    pub type_id: String,
    pub name: String,
    pub description: String,
    pub origin: String,
    pub faction: String,
    pub target: String,
    pub reward: String,
    pub status: MissionStatus,
    pub deadline_turn: Option<i64>,
    /// Calendar turn the mission completed/failed
    /// (mission_ui's "Completed:"/"Failed at:" line).
    pub finished_turn: Option<i64>,
}

/// World-side mission state.
#[derive(Debug, Clone, Default)]
pub struct MissionState {
    pub missions: Vec<Mission>,
    /// CDDA `avatar::active_mission` — the current
    /// objective, set by CONFIRM on the ACTIVE tab.
    pub active_objective: Option<u32>,
    next_id: u32,
}

impl MissionState {
    /// Add a mission; returns its id. Ids are never
    /// reused.
    pub fn add(&mut self, spec: MissionSpec) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.missions.push(Mission {
            id,
            type_id: spec.type_id,
            name: spec.name,
            description: spec.description,
            origin: spec.origin,
            faction: spec.faction,
            target: spec.target,
            reward: spec.reward,
            status: spec.status.unwrap_or(MissionStatus::Active),
            deadline_turn: spec.deadline_turn,
            finished_turn: None,
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&Mission> {
        self.missions.iter().find(|m| m.id == id)
    }

    pub fn by_status(&self, status: MissionStatus) -> Vec<&Mission> {
        self.missions.iter().filter(|m| m.status == status).collect()
    }

    pub fn count(&self, status: MissionStatus) -> usize {
        self.missions.iter().filter(|m| m.status == status).count()
    }

    /// Transition an ACTIVE mission to completed/failed
    /// at `turn`. False when unknown or already finished
    /// (no double transition). Finishing the current
    /// objective clears it.
    pub fn finish(&mut self, id: u32, status: MissionStatus, turn: i64) -> bool {
        let Some(m) = self.missions.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        if m.status != MissionStatus::Active || status == MissionStatus::Active {
            return false;
        }
        m.status = status;
        m.finished_turn = Some(turn);
        if self.active_objective == Some(id) {
            self.active_objective = None;
        }
        true
    }

    /// Set the current objective (CDDA CONFIRM on the
    /// ACTIVE tab). False unless the mission is active.
    pub fn set_objective(&mut self, id: u32) -> bool {
        if self.get(id).is_some_and(|m| m.status == MissionStatus::Active) {
            self.active_objective = Some(id);
            true
        } else {
            false
        }
    }
}
