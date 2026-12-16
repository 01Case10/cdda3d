//! Construction (Classic-menus slice 7): evaluation and
//! bounded execution behind CDDA's `*` (DEFAULTMODE
//! `construct` -> `construction_menu`, src/construction.cpp;
//! corpus data/json/construction/*.json imported as the
//! defs `constructions` / `construction_groups` /
//! `construction_categories` tables, source order kept so
//! stage order within a group is CDDA's).
//!
//! DECLARED MODEL (bounded, never faked):
//! - The menu lists GROUPS (construction_menu); each group
//!   holds its stage constructions. Confirming prompts
//!   "Construct where?" over the adjacent tiles (own tile
//!   excluded — can_construct's 3x3-minus-center); the
//!   stage built is the one valid at the chosen tile,
//!   later stages overwriting earlier per tile exactly as
//!   valid_constructions_near_player's map assignment does.
//! - Requirements are enforced honestly: required skills,
//!   component alternative groups (cumulative allocation,
//!   first covered alternative — the crafting evaluator's
//!   rule), tool alternative groups and quality alternative
//!   groups over carried + radius-6 ground (the crafting
//!   inventory). Tool CHARGES are presence-only, the same
//!   declared simplification as crafting (P4).
//! - Spot validity honors pre_terrain, pre_flags and this
//!   pre_special subset: check_empty, check_empty_lite,
//!   check_unblocked, check_no_trap, check_up_OK,
//!   check_down_OK, check_deconstruct. Every other
//!   pre_special (support/stable/channel/ramp/wiring/
//!   matching/nofloor) and every post_special except the
//!   plain post_terrain application REFUSES BY NAME
//!   ("unsupported construction special: X") — listed,
//!   never silently approximated. That bounds out
//!   appliances (done_appliance), wiring, graves, stairs,
//!   ramps, roofs and deconstruction yields for this
//!   slice; byproducts are not spawned (item-group rolls
//!   are not imported — declared).
//! - Execution is atomic: components consumed, time
//!   advanced by the construction's time (clamped to one
//!   day like crafting), post_terrain applied through
//!   set_terrain / set_furniture. No partial-construction
//!   state (CDDA's ACT_BUILD interruption) — declared.
//!   Ground items on the target tile are left in place
//!   (CDDA moves them off unless keep_items; check_empty
//!   already forbids items for most builds — declared).
//! - Darkness: CDDA refuses when the player cannot see to
//!   build and no stage is dark_craftable
//!   (player_can_see_to_build); bounded mapping reuses the
//!   crafting BLANK-lit player tile, declared.

use std::collections::HashMap;

use crate::defs::{ConstructionDef, DefRegistry, Kind};
use crate::world::World;

/// One stage's evaluation for the detail pane.
#[derive(Debug, Clone, Default)]
pub struct UiConstructionStage {
    pub id: String,
    /// Result display name (post_terrain def name, or the
    /// stage id when it builds nothing directly).
    pub result_name: String,
    pub result_desc: String,
    pub skills: Vec<(String, i32, bool)>, // (skill, level, met)
    pub time_seconds: i64,
    /// Requirement lines: (text, satisfied).
    pub requirements: Vec<(String, bool)>,
    pub pre_terrain_names: Vec<String>,
    pub pre_note: Option<String>,
    /// Named reasons this stage cannot be built here/now
    /// (empty = buildable somewhere adjacent).
    pub reasons: Vec<String>,
    pub buildable: bool,
}

/// One group row for the construction list.
#[derive(Debug, Clone, Default)]
pub struct UiConstructionGroup {
    pub group_id: String,
    pub name: String,
    pub category: String,
    /// Any stage buildable adjacent right now
    /// (player_can_build over the group's stages).
    pub buildable: bool,
    pub stages: Vec<UiConstructionStage>,
}

/// The construction screen's world-built data.
#[derive(Debug, Clone, Default)]
pub struct UiConstruction {
    /// (category id, display name) in tab order.
    pub categories: Vec<(String, String)>,
    /// Groups with at least one on_display stage, in
    /// first-contributing-construction order (CDDA's
    /// load_available order).
    pub groups: Vec<UiConstructionGroup>,
    pub too_dark: bool,
}

/// Why a stage cannot be built, or the allocation that
/// builds it. `missing` names every unmet requirement.
pub struct StageEval {
    pub reasons: Vec<String>,
    /// Chosen component alternative per group:
    /// (item string id, count).
    pub allocation: Vec<(String, i64)>,
}

const SUPPORTED_PRE: &[&str] = &[
    "check_empty",
    "check_empty_lite",
    "check_unblocked",
    "check_no_trap",
    "check_up_OK",
    "check_down_OK",
    "check_deconstruct",
];

impl World {
    /// Build the construction screen data: every group
    /// with an on_display stage, each stage evaluated
    /// against skills/requirements/adjacent spots.
    pub fn construction_view(&self, reg: &DefRegistry) -> UiConstruction {
        let (have, qualities, too_dark) = self.craft_view_data(reg);
        let mut groups: Vec<UiConstructionGroup> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for con in reg.constructions() {
            if !con.on_display {
                continue;
            }
            let gi = *index.entry(con.group.clone()).or_insert_with(|| {
                groups.push(UiConstructionGroup {
                    group_id: con.group.clone(),
                    name: reg
                        .construction_group(&con.group)
                        .map(|g| g.name.clone())
                        .unwrap_or_else(|| con.group.clone()),
                    category: con.category.clone(),
                    buildable: false,
                    stages: Vec::new(),
                });
                groups.len() - 1
            });
            let stage = self.stage_row(reg, con, &have, &qualities);
            if stage.buildable {
                groups[gi].buildable = true;
            }
            groups[gi].stages.push(stage);
        }
        UiConstruction {
            categories: reg
                .construction_categories()
                .iter()
                .map(|c| (c.id.clone(), c.name.clone()))
                .collect(),
            groups,
            too_dark,
        }
    }

    fn stage_row(
        &self,
        reg: &DefRegistry,
        con: &ConstructionDef,
        have: &HashMap<String, u32>,
        qualities: &HashMap<String, i32>,
    ) -> UiConstructionStage {
        let eval = self.eval_stage(reg, con, have, qualities, true);
        let (result_name, result_desc) = match &con.post_terrain {
            Some(post) => {
                let kind = if con.post_is_furniture() {
                    Kind::Furniture
                } else {
                    Kind::Terrain
                };
                match reg.def_by_string(kind, post) {
                    Some(def) => (
                        def.name.clone(),
                        def.description.clone().unwrap_or_default(),
                    ),
                    None => (post.clone(), String::new()),
                }
            }
            None => (con.id.clone(), String::new()),
        };
        let mut requirements = Vec::new();
        for group in &con.components {
            let text = group
                .iter()
                .map(|(id, n)| format!("{} x{n}", item_name(reg, id)))
                .collect::<Vec<_>>()
                .join(" or ");
            let ok = group.iter().any(|(id, n)| {
                have.get(id).copied().unwrap_or(0) as i64 >= (*n).max(1)
            });
            requirements.push((text, ok));
        }
        for group in &con.tools {
            let text = group
                .iter()
                .map(|(id, n)| {
                    if *n > 0 {
                        format!("{} ({n} charges)", item_name(reg, id))
                    } else {
                        item_name(reg, id)
                    }
                })
                .collect::<Vec<_>>()
                .join(" or ");
            let ok = group
                .iter()
                .any(|(id, _)| have.get(id).copied().unwrap_or(0) > 0);
            requirements.push((text, ok));
        }
        for group in &con.qualities {
            let text = group
                .iter()
                .map(|(id, lvl)| {
                    format!(
                        "tool with {} of {lvl} or more",
                        reg.quality_name(id).unwrap_or(id)
                    )
                })
                .collect::<Vec<_>>()
                .join(" or ");
            let ok = group.iter().any(|(id, lvl)| {
                qualities.get(id).copied().unwrap_or(0) >= *lvl
            });
            requirements.push((text, ok));
        }
        UiConstructionStage {
            id: con.id.clone(),
            result_name,
            result_desc,
            skills: con
                .required_skills
                .iter()
                .map(|(s, lvl)| (s.clone(), *lvl, self.player_skill(s) >= *lvl))
                .collect(),
            time_seconds: con.time_seconds.unwrap_or(0),
            requirements,
            pre_terrain_names: con
                .pre_terrain
                .iter()
                .map(|t| {
                    let kind = if t.starts_with("f_") {
                        Kind::Furniture
                    } else {
                        Kind::Terrain
                    };
                    reg.def_by_string(kind, t)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| t.clone())
                })
                .collect(),
            pre_note: con.pre_note.clone(),
            buildable: eval.reasons.is_empty(),
            reasons: eval.reasons,
        }
    }

    /// Evaluate one stage: skills, requirements
    /// (cumulative component allocation), supported
    /// specials, and — when `check_spot` — a valid
    /// adjacent tile (can_construct somewhere in the 3x3
    /// minus center).
    pub fn eval_stage(
        &self,
        reg: &DefRegistry,
        con: &ConstructionDef,
        have: &HashMap<String, u32>,
        qualities: &HashMap<String, i32>,
        check_spot: bool,
    ) -> StageEval {
        let mut reasons = Vec::new();
        for (skill, lvl) in &con.required_skills {
            let mine = self.player_skill(skill);
            if mine < *lvl {
                reasons.push(format!(
                    "missing skill: {skill} {lvl} (you have {mine})"
                ));
            }
        }
        for special in &con.pre_special {
            if !SUPPORTED_PRE.contains(&special.as_str()) {
                reasons.push(format!(
                    "unsupported construction special: {special}"
                ));
            }
        }
        for special in &con.post_special {
            reasons.push(format!(
                "unsupported construction special: {special}"
            ));
        }
        // Components: cumulative allocation, first covered
        // alternative per group (crafting rule).
        let mut working = have.clone();
        let mut allocation = Vec::new();
        for group in &con.components {
            let chosen = group.iter().find(|(id, n)| {
                working.get(id).copied().unwrap_or(0) as i64 >= (*n).max(1)
            });
            match chosen {
                Some((id, n)) => {
                    let need = (*n).max(1);
                    if let Some(entry) = working.get_mut(id) {
                        *entry = entry.saturating_sub(need as u32);
                    }
                    allocation.push((id.clone(), need));
                }
                None => {
                    let names = group
                        .iter()
                        .map(|(id, n)| {
                            format!(
                                "{} x{n} (have {})",
                                item_name(reg, id),
                                have.get(id).copied().unwrap_or(0)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" or ");
                    reasons.push(format!("missing components: {names}"));
                }
            }
        }
        for group in &con.tools {
            if !group
                .iter()
                .any(|(id, _)| have.get(id).copied().unwrap_or(0) > 0)
            {
                let names = group
                    .iter()
                    .map(|(id, _)| item_name(reg, id))
                    .collect::<Vec<_>>()
                    .join(" or ");
                reasons.push(format!("missing tool: {names}"));
            }
        }
        for group in &con.qualities {
            if !group.iter().any(|(id, lvl)| {
                qualities.get(id).copied().unwrap_or(0) >= *lvl
            }) {
                let names = group
                    .iter()
                    .map(|(id, lvl)| {
                        format!(
                            "{} {lvl}",
                            reg.quality_name(id).unwrap_or(id)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" or ");
                reasons.push(format!("missing tool quality: {names}"));
            }
        }
        if check_spot && !self.any_valid_spot(reg, con) {
            reasons.push(
                "no valid adjacent tile (preconditions unmet nearby)"
                    .to_string(),
            );
        }
        StageEval {
            reasons,
            allocation,
        }
    }

    /// can_construct(con): some adjacent non-center tile
    /// passes the spot checks.
    pub fn any_valid_spot(&self, reg: &DefRegistry, con: &ConstructionDef) -> bool {
        let Some(p) = self.player_pos() else {
            return false;
        };
        (-1..=1).any(|dy| {
            (-1..=1).any(|dx| {
                (dx != 0 || dy != 0)
                    && self.spot_valid(reg, con, [p[0] + dx, p[1] + dy, p[2]])
            })
        })
    }

    /// can_construct(con, p): pre_special subset,
    /// pre_terrain layer match, pre_flags, and the target
    /// is not already the post_terrain.
    pub fn spot_valid(
        &self,
        reg: &DefRegistry,
        con: &ConstructionDef,
        pos: [i32; 3],
    ) -> bool {
        if self.tile_at(pos).is_none() {
            return false;
        }
        for special in &con.pre_special {
            if !self.pre_special_ok(reg, special, pos) {
                return false;
            }
        }
        if !con.pre_terrain.is_empty() {
            let current = if con.pre_is_furniture() {
                self.furniture_at(pos)
                    .and_then(|id| reg.string_of(Kind::Furniture, id))
            } else {
                self.terrain_at(pos)
                    .and_then(|id| reg.string_of(Kind::Terrain, id))
            };
            match current {
                Some(cur) if con.pre_terrain.iter().any(|t| t == cur) => {}
                _ => return false,
            }
        }
        for (flag, force_terrain) in &con.pre_flags {
            if !self.tile_has_flag(reg, pos, flag, *force_terrain) {
                return false;
            }
        }
        if let Some(post) = &con.post_terrain {
            let current = if con.post_is_furniture() {
                self.furniture_at(pos)
                    .and_then(|id| reg.string_of(Kind::Furniture, id))
            } else {
                self.terrain_at(pos)
                    .and_then(|id| reg.string_of(Kind::Terrain, id))
            };
            if current == Some(post.as_str()) {
                return false;
            }
        }
        true
    }

    /// pre_flags rule (can_construct): the flag is read
    /// from furniture when furniture exists and the flag
    /// does not force terrain, else from terrain.
    fn tile_has_flag(
        &self,
        reg: &DefRegistry,
        pos: [i32; 3],
        flag: &str,
        force_terrain: bool,
    ) -> bool {
        let furn = self.furniture_at(pos).unwrap_or(0);
        if furn != 0 && !force_terrain {
            return reg
                .def_by_id(Kind::Furniture, furn)
                .is_some_and(|d| d.flags.iter().any(|f| f == flag));
        }
        let ter = self.terrain_at(pos).unwrap_or(0);
        reg.def_by_id(Kind::Terrain, ter)
            .is_some_and(|d| d.flags.iter().any(|f| f == flag))
    }

    fn pre_special_ok(
        &self,
        reg: &DefRegistry,
        special: &str,
        pos: [i32; 3],
    ) -> bool {
        let furn = self.furniture_at(pos).unwrap_or(0);
        let empty = self.tile_stacks(pos).is_empty()
            && self.creature_id_at(pos).is_none()
            && self.vehicle_part_at(pos).is_none();
        let no_trap = self.trap_at(pos).unwrap_or(0) == 0;
        match special {
            // check_empty: FLAT, no furniture, empty, no
            // trap/items/vehicle.
            "check_empty" => {
                furn == 0
                    && empty
                    && no_trap
                    && self.tile_has_flag(reg, pos, "FLAT", true)
            }
            // check_empty_lite: no furniture, passable,
            // no trap/items/vehicle.
            "check_empty_lite" => {
                furn == 0 && empty && no_trap && self.passable(reg, pos)
            }
            // check_unblocked: no furniture, empty or open
            // air, no trap/items/vehicle.
            "check_unblocked" => {
                furn == 0
                    && empty
                    && no_trap
                    && (self.passable(reg, pos)
                        || self.tile_has_flag(reg, pos, "NO_FLOOR", true))
            }
            "check_no_trap" => no_trap,
            // z bounds (OVERMAP_HEIGHT / DEPTH = 10).
            "check_up_OK" => pos[2] < crate::overmap::OVERMAP_HEIGHT,
            "check_down_OK" => pos[2] > -crate::overmap::OVERMAP_DEPTH,
            // check_deconstruct: the tile's furniture (not
            // EASY_DECONSTRUCT) or terrain carries
            // deconstruct data. The sim's defs carry
            // deconstruct yield ids when present.
            "check_deconstruct" => {
                if furn != 0 {
                    reg.def_by_id(Kind::Furniture, furn).is_some_and(|d| {
                        !d.flags.iter().any(|f| f == "EASY_DECONSTRUCT")
                            && !d.deconstruct_items.is_empty()
                    })
                } else {
                    let ter = self.terrain_at(pos).unwrap_or(0);
                    reg.def_by_id(Kind::Terrain, ter)
                        .is_some_and(|d| !d.deconstruct_items.is_empty())
                }
            }
            // Unsupported specials never pass a spot: the
            // stage refuses by name in eval_stage.
            _ => false,
        }
    }

    /// valid_constructions_near_player for one group:
    /// adjacent tile -> stage id that would build there
    /// (later stages overwrite earlier, CDDA's map rule),
    /// restricted to stages the player can build ignoring
    /// the spot.
    pub fn valid_targets(
        &self,
        reg: &DefRegistry,
        group_id: &str,
    ) -> HashMap<[i32; 3], String> {
        let (have, qualities, _) = self.craft_view_data(reg);
        let mut valid = HashMap::new();
        let Some(p) = self.player_pos() else {
            return valid;
        };
        for con in reg.construction_stages(group_id) {
            if !con.on_display {
                continue;
            }
            if !self
                .eval_stage(reg, con, &have, &qualities, false)
                .reasons
                .is_empty()
            {
                continue;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let pos = [p[0] + dx, p[1] + dy, p[2]];
                    if self.spot_valid(reg, con, pos) {
                        valid.insert(pos, con.id.clone());
                    }
                }
            }
        }
        valid
    }
}

fn item_name(reg: &DefRegistry, sid: &str) -> String {
    reg.def_by_string(Kind::Item, sid)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| sid.to_string())
}

/// CDDA time display for the detail pane, bounded:
/// seconds/minutes/hours/days with the game's unit words.
pub fn duration_label(seconds: i64) -> String {
    if seconds < 60 {
        format!("{seconds} seconds")
    } else if seconds < 3600 {
        let m = seconds / 60;
        if m == 1 {
            "1 minute".to_string()
        } else {
            format!("{m} minutes")
        }
    } else if seconds < 86_400 {
        let h = seconds as f64 / 3600.0;
        if (h - h.round()).abs() < 0.01 {
            format!("{} hours", h.round() as i64)
        } else {
            format!("{h:.1} hours")
        }
    } else {
        format!("{} days", seconds / 86_400)
    }
}
