//! Vehicle editing slice 1 (plan 2026-12-14 §2.2-2.4,
//! §2.6): sim state + session + shared view model.
//!
//! The sim owns one `VehEditSession` (on `Ui`, like every
//! other menu's session state) and one presentation-free
//! view model (`VehEditView`) built by the world from
//! session + vehicle store + defs. Classic (slice 3) and
//! Modern (slice 5) render the same view model; this slice
//! seats it minimally (interim grid + generic MenuView
//! rows) and executes NO verbs — verb verdicts are computed
//! `cant_do` data only, execution is slice 2.
//!
//! Keyboard: CDDA's VEH_INTERACT context (0.I-1
//! data/raw/keybindings.json) — verbs i/r/m/f/d/o/e/s/p/w/a,
//! QUIT q/Esc — plus the default movement actions upstream
//! routes through `get_direction_rel_ms` (arrows, vi
//! hjkl/yubn, numpad). WASD is NOT movement here: w/a/s/d
//! are crew/label/siphon/unload in this context. No binding
//! is invented (Joey's keyboard-parity rule); the one
//! interim addition is Tab cycling the selected part at
//! the cursor mount (upstream NEXT_TAB cycles panes, which
//! do not exist until slice 3 — declared assistant
//! default, slice 3 may remap).

use std::collections::HashMap;

use crate::defs::{Def, DefRegistry, Kind, VPartRequirement};
use crate::world::{VehiclePartState, VehicleState};

/// Assistant default (marked): a part whose def carries no
/// vpart block / durability (pre-slice-0 defs, or a def the
/// importer could not resolve) gets durability 255, making
/// real HP identical to the old `hp_frac` scale and never
/// dividing by zero.
pub const FALLBACK_DURABILITY: i32 = 255;

/// Full HP for a part def: its imported `durability`, else
/// the fallback above. Non-positive durability also falls
/// back (a zero-durability part cannot exist upstream).
pub fn durability_of(def: Option<&Def>) -> i32 {
    def.and_then(|d| d.vpart.as_ref())
        .and_then(|v| v.durability)
        .filter(|&d| d > 0)
        .unwrap_or(FALLBACK_DURABILITY)
}

/// Wire `hp_frac` derived from real HP (D5=A): nearest
/// rounding of `hp * 255 / durability`, clamped; a live
/// part (hp > 0) never reads 0/broken, full reads 255.
pub fn hp_frac_from_hp(hp: i32, durability: i32) -> u8 {
    if durability <= 0 {
        return hp.clamp(0, 255) as u8;
    }
    if hp <= 0 {
        return 0;
    }
    if hp >= durability {
        return 255;
    }
    let frac = (hp as i64 * 255 + durability as i64 / 2) / durability as i64;
    frac.clamp(1, 254) as u8
}

/// Scene `hp_frac` seed converted to real HP on load:
/// nearest rounding of `frac * durability / 255`; a live
/// seed (frac > 0) never seeds a dead part.
pub fn hp_from_frac(frac: u8, durability: i32) -> i32 {
    if durability <= 0 {
        return frac as i32;
    }
    if frac == 0 {
        return 0;
    }
    if frac == 255 {
        return durability;
    }
    let hp = (frac as i64 * durability as i64 + 127) / 255;
    (hp as i32).clamp(1, durability)
}

/// One part's stored fuel (slice 4 refill/siphon): the
/// fuel item id + charges. Sim-internal — `VehicleT` has
/// no contents slot; the wire form is slice 5's payload
/// problem (declared).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuelContents {
    pub item: String,
    pub charges: i64,
}

/// One part's bounded contents (plan §2.4): only what
/// refill/siphon/unload need. Empty by default; scene
/// seeding via `[[vpart]]` fuel_item/fuel_charges,
/// cargo = ["item:count", ...], ammo_item/ammo_charges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartContents {
    pub fuel: Option<FuelContents>,
    /// Cargo stacks as (item string id, count), list order.
    pub cargo: Vec<(String, u16)>,
    pub ammo: Option<FuelContents>,
}

impl PartContents {
    pub fn is_empty(&self) -> bool {
        self.fuel.is_none() && self.cargo.is_empty() && self.ammo.is_none()
    }
}

/// Session mode (plan §2.3). Only Browse is reachable in
/// slice 1; InstallList/Confirm arrive with slice 2's
/// verbs. The install filter/cursor fields below are
/// present-but-unused this slice (declared).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehEditMode {
    Browse,
    InstallList,
    Confirm,
}

/// The vehicle-interact session (plan §2.3): vehicle id,
/// cursor mount in VEHICLE-FRAME coordinates (the diagram
/// never rotates with `face_deg`, matching upstream),
/// selected part ordinal among the parts at the cursor
/// mount, mode, and the slice-2 install-list fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehEditSession {
    pub vehicle_id: u64,
    pub cursor_mount: [i32; 3],
    pub selected: usize,
    pub mode: VehEditMode,
    pub install_filter: String,
    pub install_cursor: usize,
    pub overview_scroll: usize,
}

impl VehEditSession {
    pub fn new(vehicle_id: u64, cursor_mount: [i32; 3], selected: usize) -> Self {
        VehEditSession {
            vehicle_id,
            cursor_mount,
            selected,
            mode: VehEditMode::Browse,
            install_filter: String::new(),
            install_cursor: 0,
            overview_scroll: 0,
        }
    }
}

/// The 12 upstream mode-bar verbs (veh_interact.cpp
/// display_mode), in upstream order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehVerb {
    Install,
    Repair,
    Mend,
    Refill,
    Remove,
    Siphon,
    Unload,
    Crew,
    Shape,
    Rename,
    Label,
    Back,
}

impl VehVerb {
    pub const ALL: [VehVerb; 12] = [
        VehVerb::Install,
        VehVerb::Repair,
        VehVerb::Mend,
        VehVerb::Refill,
        VehVerb::Remove,
        VehVerb::Siphon,
        VehVerb::Unload,
        VehVerb::Crew,
        VehVerb::Shape,
        VehVerb::Rename,
        VehVerb::Label,
        VehVerb::Back,
    ];
    /// CDDA's VEH_INTERACT hotkey for the verb.
    pub fn key(self) -> char {
        match self {
            VehVerb::Install => 'i',
            VehVerb::Repair => 'r',
            VehVerb::Mend => 'm',
            VehVerb::Refill => 'f',
            VehVerb::Remove => 'o',
            VehVerb::Siphon => 's',
            VehVerb::Unload => 'd',
            VehVerb::Crew => 'w',
            VehVerb::Shape => 'p',
            VehVerb::Rename => 'e',
            VehVerb::Label => 'a',
            VehVerb::Back => 'q',
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            VehVerb::Install => "install",
            VehVerb::Repair => "repair",
            VehVerb::Mend => "mend",
            VehVerb::Refill => "refill",
            VehVerb::Remove => "remove",
            VehVerb::Siphon => "siphon",
            VehVerb::Unload => "unload",
            VehVerb::Crew => "crew",
            VehVerb::Shape => "shape",
            VehVerb::Rename => "rename",
            VehVerb::Label => "label",
            VehVerb::Back => "back",
        }
    }
}

/// Upstream `task_reason` (veh_interact.h), bounded to the
/// reasons the sim can honestly compute. LowMorale/LowLight
/// are declared out (no morale/light model — plan §2.6);
/// DeclaredDisabled is crew/shape (D1=A: no NPC crew, no
/// shape variants — shown disabled with reason, not faked).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CantDoReason {
    CanDo,
    MovingVehicle,
    InvalidTarget,
    LackSkill,
    LackTools,
    NotFree,
    DeclaredDisabled,
}

impl CantDoReason {
    pub fn describe(self) -> &'static str {
        match self {
            CantDoReason::CanDo => "can do",
            CantDoReason::MovingVehicle => "vehicle is moving",
            CantDoReason::InvalidTarget => "no valid target",
            CantDoReason::LackSkill => "lack skill",
            CantDoReason::LackTools => "lack tools/components",
            CantDoReason::NotFree => "part is not free",
            CantDoReason::DeclaredDisabled => "not simulated",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerbVerdict {
    pub verb: VehVerb,
    pub reason: CantDoReason,
    /// Human detail (missing skill/tool names, counts).
    /// Presentation-free data; slices 3/5 format it.
    pub detail: String,
}

/// One diagram cell: a mount (x, y) in frame coords.
/// `glyph` is an interim assistant default — the first
/// letter of the topmost part's name (upstream part
/// symbols/variants are not imported); slice 3's Classic
/// screen owns the real symbol choice. `hp_frac` is the
/// tint data (worst part at the mount).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramCell {
    pub mount_xy: [i32; 2],
    pub glyph: char,
    pub hp_frac: u8,
    pub part_count: usize,
    pub is_cursor: bool,
}

/// One part at the cursor mount, display-ready data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehPartRow {
    /// Index into the vehicle's part store.
    pub index: usize,
    pub string_id: String,
    pub name: String,
    pub mount: [i32; 3],
    pub hp: i32,
    pub durability: i32,
    pub hp_frac: u8,
    pub broken: bool,
    pub label: Option<String>,
    pub location: Option<String>,
    pub contents: PartContents,
}

/// Overview stats the sim actually has — no invented
/// speed/offroad/draft numbers (plan §2.8).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VehOverview {
    pub part_count: usize,
    pub broken_count: usize,
    pub engine_on: bool,
    pub velocity: i32,
    pub cruise_velocity: i32,
    /// Fuel charges summed by item id, sorted by item.
    pub fuel_totals: Vec<(String, i64)>,
    pub cargo_stacks: usize,
}

/// The shared view model slices 3/5 render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehEditView {
    pub vehicle_id: u64,
    pub name: String,
    pub cursor_mount: [i32; 3],
    /// Diagram bounds (mount x/y min/max, padded by 1 so
    /// the cursor can step onto an empty install mount —
    /// assistant default; upstream's cursor is unbounded).
    pub bounds_min: [i32; 2],
    pub bounds_max: [i32; 2],
    pub cells: Vec<DiagramCell>,
    pub parts_at_cursor: Vec<VehPartRow>,
    pub selected: usize,
    pub overview: VehOverview,
    pub verbs: Vec<VerbVerdict>,
}

/// Diagram bounds for a vehicle: part mount x/y extent
/// padded by one cell on each side.
pub fn diagram_bounds(vehicle: &VehicleState) -> ([i32; 2], [i32; 2]) {
    let mut min = [i32::MAX, i32::MAX];
    let mut max = [i32::MIN, i32::MIN];
    for p in &vehicle.parts {
        min[0] = min[0].min(p.mount[0]);
        min[1] = min[1].min(p.mount[1]);
        max[0] = max[0].max(p.mount[0]);
        max[1] = max[1].max(p.mount[1]);
    }
    if vehicle.parts.is_empty() {
        return ([-1, -1], [1, 1]);
    }
    ([min[0] - 1, min[1] - 1], [max[0] + 1, max[1] + 1])
}

/// Store indices of the parts at a cursor mount (same x/y,
/// any z — the diagram is top-down; roof parts share the
/// mount column with body parts).
pub fn parts_at_mount(vehicle: &VehicleState, mount: [i32; 3]) -> Vec<usize> {
    vehicle
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.mount[0] == mount[0] && p.mount[1] == mount[1])
        .map(|(i, _)| i)
        .collect()
}

fn part_row(reg: &DefRegistry, vehicle: &VehicleState, index: usize) -> VehPartRow {
    let p = &vehicle.parts[index];
    let def = reg.def_by_id(Kind::VehiclePart, p.vpart);
    VehPartRow {
        index,
        string_id: def.map(|d| d.string_id.clone()).unwrap_or_default(),
        name: def
            .map(|d| {
                if d.name.is_empty() {
                    d.string_id.clone()
                } else {
                    d.name.clone()
                }
            })
            .unwrap_or_default(),
        mount: p.mount,
        hp: p.hp,
        durability: p.durability,
        hp_frac: p.hp_frac(),
        broken: p.hp <= 0,
        label: p.label.clone(),
        location: def
            .and_then(|d| d.vpart.as_ref())
            .and_then(|v| v.location.clone()),
        contents: p.contents.clone(),
    }
}

/// Requirement verdict in upstream `cant_do` order: tools/
/// components/qualities before skill (veh_interact.cpp
/// cant_do tail). Returns None when the requirement is met
/// (or absent). `have`/`qualities` are the crafting
/// inventory inputs (carried + ground radius), the same
/// data `craft_requirements` reads.
fn requirement_refusal(
    req: Option<&VPartRequirement>,
    skills: &HashMap<String, i32>,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
) -> Option<(CantDoReason, String)> {
    let req = req?;
    // Components: each alternative group needs one covered
    // alternative (cumulative allocation is slice 2's
    // execution concern; the verdict reads availability).
    for group in &req.components {
        let ok = group
            .iter()
            .any(|(id, n)| have.get(id).copied().unwrap_or(0) as i64 >= (*n).max(1));
        if !ok {
            let label = group
                .iter()
                .map(|(id, n)| format!("{n} {id}"))
                .collect::<Vec<_>>()
                .join(" or ");
            return Some((CantDoReason::LackTools, format!("missing {label}")));
        }
    }
    for group in &req.tools {
        let ok = group
            .iter()
            .any(|(id, _)| have.get(id).copied().unwrap_or(0) >= 1);
        if !ok {
            let label = group
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>()
                .join(" or ");
            return Some((CantDoReason::LackTools, format!("missing tool {label}")));
        }
    }
    for (qid, lvl) in &req.qualities {
        let avail = qualities.get(qid).copied().unwrap_or(0);
        if avail < *lvl {
            return Some((
                CantDoReason::LackTools,
                format!("tool with {qid} of {lvl} or more (have {avail})"),
            ));
        }
    }
    for (skill, need) in &req.skills {
        let level = skills.get(skill).copied().unwrap_or(0);
        if level < *need {
            return Some((
                CantDoReason::LackSkill,
                format!("{skill} {level} / {need} required"),
            ));
        }
    }
    None
}

/// Build the view model. `controlling` is whether the
/// player currently controls this vehicle (upstream
/// cant_do: controlling counts as moving).
#[allow(clippy::too_many_arguments)]
pub fn build_view(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    cursor_mount: [i32; 3],
    selected: usize,
    skills: &HashMap<String, i32>,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
    controlling: bool,
) -> VehEditView {
    let (bounds_min, bounds_max) = diagram_bounds(vehicle);
    // Diagram cells: one per occupied mount column.
    let mut cells: Vec<DiagramCell> = Vec::new();
    for p in &vehicle.parts {
        let xy = [p.mount[0], p.mount[1]];
        if let Some(cell) = cells.iter_mut().find(|c| c.mount_xy == xy) {
            cell.part_count += 1;
            cell.hp_frac = cell.hp_frac.min(p.hp_frac());
            continue;
        }
        let def = reg.def_by_id(Kind::VehiclePart, p.vpart);
        let glyph = def
            .map(|d| {
                let name = if d.name.is_empty() {
                    &d.string_id
                } else {
                    &d.name
                };
                name.chars().next().unwrap_or('?')
            })
            .unwrap_or('?');
        cells.push(DiagramCell {
            mount_xy: xy,
            glyph,
            hp_frac: p.hp_frac(),
            part_count: 1,
            is_cursor: xy == [cursor_mount[0], cursor_mount[1]],
        });
    }
    cells.sort_by_key(|c| (c.mount_xy[1], c.mount_xy[0]));

    let at_cursor = parts_at_mount(vehicle, cursor_mount);
    let selected = if at_cursor.is_empty() {
        0
    } else {
        selected.min(at_cursor.len() - 1)
    };
    let parts_at_cursor: Vec<VehPartRow> = at_cursor
        .iter()
        .map(|&i| part_row(reg, vehicle, i))
        .collect();
    let sel_part: Option<&VehiclePartState> = at_cursor.get(selected).map(|&i| &vehicle.parts[i]);
    let sel_def = sel_part.and_then(|p| reg.def_by_id(Kind::VehiclePart, p.vpart));
    let sel_reqs = sel_def
        .and_then(|d| d.vpart.as_ref())
        .and_then(|v| v.requirements.as_ref());

    let mut fuel_map: HashMap<String, i64> = HashMap::new();
    for p in &vehicle.parts {
        if let Some(f) = &p.contents.fuel {
            *fuel_map.entry(f.item.clone()).or_default() += f.charges;
        }
    }
    let mut fuel_totals: Vec<(String, i64)> = fuel_map.into_iter().collect();
    fuel_totals.sort();
    let overview = VehOverview {
        part_count: vehicle.parts.len(),
        broken_count: vehicle.parts.iter().filter(|p| p.hp <= 0).count(),
        engine_on: vehicle.engine_on,
        velocity: vehicle.velocity,
        cruise_velocity: vehicle.cruise_velocity,
        fuel_totals,
        cargo_stacks: vehicle.parts.iter().map(|p| p.contents.cargo.len()).sum(),
    };

    // Verb verdicts (upstream cant_do order: moving >
    // invalid target > lack tools > not free > lack skill;
    // morale/light declared out).
    let moving = vehicle.velocity.abs() > 100 || controlling;
    let verdict = |verb: VehVerb, reason: CantDoReason, detail: String| VerbVerdict {
        verb,
        reason,
        detail,
    };
    let mut verbs = Vec::with_capacity(12);
    for verb in VehVerb::ALL {
        let v = match verb {
            VehVerb::Back | VehVerb::Rename => verdict(verb, CantDoReason::CanDo, String::new()),
            VehVerb::Crew | VehVerb::Shape => verdict(
                verb,
                CantDoReason::DeclaredDisabled,
                if verb == VehVerb::Crew {
                    "no NPC crew model".into()
                } else {
                    "no part shape variants".into()
                },
            ),
            _ if moving => verdict(
                verb,
                CantDoReason::MovingVehicle,
                "vehicle is moving".into(),
            ),
            VehVerb::Install => {
                // Bounded slice-1 read: any installable part
                // whose item is on hand. Slot/frame/skill/
                // tool checks are per-part in slice 2's list.
                let candidates = reg
                    .defs()
                    .iter()
                    .filter(|d| d.kind == Kind::VehiclePart as i64)
                    .filter_map(|d| d.vpart.as_ref())
                    .filter(|v| !v.abstract_)
                    .filter_map(|v| v.item.as_ref())
                    .filter(|item| have.get(*item).copied().unwrap_or(0) >= 1)
                    .count();
                if candidates == 0 {
                    verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "no installable part item on hand".into(),
                    )
                } else {
                    verdict(
                        verb,
                        CantDoReason::CanDo,
                        format!("{candidates} installable part(s) on hand"),
                    )
                }
            }
            VehVerb::Repair | VehVerb::Mend => match sel_part {
                None => verdict(
                    verb,
                    CantDoReason::InvalidTarget,
                    "no part at cursor".into(),
                ),
                Some(p) if p.hp >= p.durability => verdict(
                    verb,
                    CantDoReason::InvalidTarget,
                    "part is undamaged".into(),
                ),
                Some(_) if verb == VehVerb::Mend => verdict(
                    verb,
                    CantDoReason::CanDo,
                    "faults not modelled; slice 2".into(),
                ),
                Some(_) => match requirement_refusal(
                    sel_reqs.and_then(|r| r.repair.as_ref()),
                    skills,
                    have,
                    qualities,
                ) {
                    Some((reason, detail)) => verdict(verb, reason, detail),
                    None => verdict(verb, CantDoReason::CanDo, String::new()),
                },
            },
            VehVerb::Refill => {
                let any_tank = vehicle.parts.iter().any(|p| {
                    reg.def_by_id(Kind::VehiclePart, p.vpart)
                        .and_then(|d| d.vpart.as_ref())
                        .is_some_and(|v| v.fuel_type.is_some())
                });
                if any_tank {
                    verdict(verb, CantDoReason::CanDo, String::new())
                } else {
                    verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "no fuel tank or battery".into(),
                    )
                }
            }
            VehVerb::Siphon => {
                let any_fuel = vehicle
                    .parts
                    .iter()
                    .any(|p| p.contents.fuel.as_ref().is_some_and(|f| f.charges > 0));
                if !any_fuel {
                    verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "no fuel to siphon".into(),
                    )
                } else if qualities.get("HOSE").copied().unwrap_or(0) < 1 {
                    verdict(
                        verb,
                        CantDoReason::LackTools,
                        "tool with HOSE of 1 or more".into(),
                    )
                } else {
                    verdict(verb, CantDoReason::CanDo, String::new())
                }
            }
            VehVerb::Unload => {
                let any = vehicle
                    .parts
                    .iter()
                    .any(|p| !p.contents.cargo.is_empty() || p.contents.ammo.is_some());
                if any {
                    verdict(verb, CantDoReason::CanDo, String::new())
                } else {
                    verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "nothing to unload".into(),
                    )
                }
            }
            VehVerb::Remove => match sel_part {
                None => verdict(
                    verb,
                    CantDoReason::InvalidTarget,
                    "no part at cursor".into(),
                ),
                Some(p) => {
                    // Bounded not-free read (upstream
                    // can_unmount): a structure part with
                    // other parts on its mount column holds
                    // them up. Full mount-graph rules are
                    // slice 2.
                    let is_structure = sel_def.is_some_and(|d| {
                        d.flags.iter().any(|f| f == "INITIAL_PART")
                            || d.vpart.as_ref().and_then(|v| v.location.as_deref())
                                == Some("structure")
                    });
                    let others_here = at_cursor.len() > 1;
                    let _ = p;
                    match requirement_refusal(
                        sel_reqs.and_then(|r| r.removal.as_ref()),
                        skills,
                        have,
                        qualities,
                    ) {
                        Some((CantDoReason::LackTools, detail)) => {
                            verdict(verb, CantDoReason::LackTools, detail)
                        }
                        _ if is_structure && others_here => verdict(
                            verb,
                            CantDoReason::NotFree,
                            "other parts are mounted here".into(),
                        ),
                        Some((reason, detail)) => verdict(verb, reason, detail),
                        None => verdict(verb, CantDoReason::CanDo, String::new()),
                    }
                }
            },
            VehVerb::Label => {
                if sel_part.is_some() {
                    verdict(verb, CantDoReason::CanDo, String::new())
                } else {
                    verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "no part at cursor".into(),
                    )
                }
            }
        };
        verbs.push(v);
    }

    VehEditView {
        vehicle_id: vehicle.id,
        name: vehicle.name.clone(),
        cursor_mount,
        bounds_min,
        bounds_max,
        cells,
        parts_at_cursor,
        selected,
        overview,
        verbs,
    }
}
