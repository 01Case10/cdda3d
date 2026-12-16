//! Vehicle editing slices 1-2 (plan 2026-12-14 §2.2-2.7):
//! sim state + session + shared view model + core verb
//! rules data. Execution itself lives in rules.rs
//! (`execute_veh_verb`, the one centralized dispatch);
//! this module owns the session, the presentation-free
//! view model, and every pure check both the verdicts and
//! the executor read (can_mount / can_unmount / cumulative
//! requirement allocation), so what the menu shows is
//! exactly what confirm can execute. Classic (slice 3) and
//! Modern (slice 5) render the same view model; interim
//! seating (grid + generic MenuView rows) stays until then.
//!
//! Slice 2 upstream semantics (0.I-1 veh_interact.cpp /
//! veh_utils.cpp / vehicle.cpp, read at build time):
//! repair restores FULL durability, cost = repair
//! requirement x repairable damage levels; a broken part
//! repairs as a replace (install requirement, breaks_into
//! scrap spawned); mend is faults-only (no fault model in
//! the sim — declared, verdict is InvalidTarget with
//! upstream's own "No faulty parts require mending.");
//! remove yields contents + part item (broken/smash:
//! breaks_into pieces); install consumes the base item
//! plus requirement components. Lift/jacking, morale,
//! light, ownership, engine-conflict and flag-requires-flag
//! checks are declared out (no sim model / flags not
//! imported) — named in the slice report, never faked.
//!
//! Keyboard: CDDA's VEH_INTERACT context (0.I-1
//! data/raw/keybindings.json) — verbs i/r/m/f/d/o/e/s/p/w/a,
//! QUIT q/Esc — plus the default movement actions upstream
//! routes through `get_direction_rel_ms` (arrows, vi
//! hjkl/yubn, numpad). WASD is NOT movement here: w/a/s/d
//! are crew/label/siphon/unload in this context. No binding
//! is invented (Joey's keyboard-parity rule). Slice 3
//! (Classic screen, `veh_classic.rs`) retired slice 1's
//! interim Tab-cycles-part default: upstream NEXT_TAB
//! cycles the install-list category tabs (veh_interact.cpp
//! do_install), DESC_LIST </, >/. scroll the part
//! descriptions, OVERVIEW {/} scroll the overview pane,
//! FUEL_LIST [/] scroll the fuel indicators, PAGE_UP/DOWN
//! page the descriptions (browse) / the install list.
//! Declared mapping: because slice 2's repair/remove/
//! label target the selected part (upstream opens a
//! choose-part sub-loop instead — verb semantics are
//! frozen), the DESC_LIST scroll position also moves the
//! selection to the first described part. PREV_TAB
//! (BACKTAB) has no key code in the input layer, so tabs
//! cycle forward only (upstream wraps, so every tab is
//! reachable).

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

/// Session mode (plan §2.3 + slice 2). Browse is the
/// diagram/parts screen; InstallList is upstream's
/// do_install sub-loop; Confirm is the requirement summary
/// before committing a verb (mockup detail pane);
/// TextEntry is rename/label string input (upstream
/// string_input_popup). Esc/q in a sub-mode returns to
/// Browse (upstream QUIT exits the sub-loop, not the
/// whole menu); Esc/q in Browse closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehEditMode {
    Browse,
    InstallList,
    Confirm,
    TextEntry,
    /// Slice 4 contents verbs: option list (refill source /
    /// siphon container / unload yields), then amount entry
    /// (upstream liquid-handler number prompt shape).
    ContentsList,
    ContentsAmount,
    /// Shape slice: upstream "Choose cosmetic variant:"
    /// chooser (veh_shape.cpp change_part_shape) seated as
    /// a session sub-mode. Enter commits, Esc/q reverts
    /// (upstream cancel keeps the old variant). Instant:
    /// upstream runs no activity for shape.
    ShapeList,
}

/// A verb awaiting Confirm-mode commitment. Exactly one
/// of `part_index` (repair/remove target) / `install_def`
/// (install candidate string id) is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingVehVerb {
    pub verb: VehVerb,
    pub part_index: Option<usize>,
    pub install_def: Option<String>,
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
    /// True while the install filter text is being typed
    /// (`/` FILTER upstream; Enter commits, Esc cancels
    /// the edit keeping the old filter).
    pub install_filter_editing: bool,
    pub install_cursor: usize,
    pub overview_scroll: usize,
    /// Slice 3 Classic pane state: install category tab
    /// (index into INSTALL_TABS), description scroll
    /// (upstream start_at), fuel-indicator scroll, and
    /// the msg-pane scroll for install/confirm
    /// requirements (upstream w_msg_scroll_offset).
    pub install_tab: usize,
    pub desc_scroll: usize,
    pub fuel_scroll: usize,
    pub msg_scroll: usize,
    /// Confirm-mode pending verb (slice 2).
    pub pending: Option<PendingVehVerb>,
    /// TextEntry target: Rename (vehicle) or Label (part
    /// store index), plus the edit buffer seeded with the
    /// current name/label (upstream relabel seeds the
    /// existing label; rename starts empty upstream).
    pub text_verb: Option<VehVerb>,
    pub text_part_index: Option<usize>,
    pub text_buffer: String,
    /// Slice 4 contents-verb state: verb + target part,
    /// option cursor, chosen option item (source fuel /
    /// container), amount edit buffer (empty = max).
    pub contents_verb: Option<VehVerb>,
    pub contents_part_index: Option<usize>,
    pub contents_cursor: usize,
    pub contents_item: Option<String>,
    pub amount_buffer: String,
    /// Shape slice: target part store index + chooser
    /// cursor (index into the sorted variant options).
    pub shape_part_index: Option<usize>,
    pub shape_cursor: usize,
}

impl VehEditSession {
    pub fn new(vehicle_id: u64, cursor_mount: [i32; 3], selected: usize) -> Self {
        VehEditSession {
            vehicle_id,
            cursor_mount,
            selected,
            mode: VehEditMode::Browse,
            install_filter: String::new(),
            install_filter_editing: false,
            install_cursor: 0,
            overview_scroll: 0,
            install_tab: 0,
            desc_scroll: 0,
            fuel_scroll: 0,
            msg_scroll: 0,
            pending: None,
            text_verb: None,
            text_part_index: None,
            text_buffer: String::new(),
            contents_verb: None,
            contents_part_index: None,
            contents_cursor: 0,
            contents_item: None,
            amount_buffer: String::new(),
            shape_part_index: None,
            shape_cursor: 0,
        }
    }

    /// Back to Browse from any sub-mode, dropping pending
    /// state. No turn, nothing consumed (cancel path).
    pub fn back_to_browse(&mut self) {
        self.mode = VehEditMode::Browse;
        self.pending = None;
        self.text_verb = None;
        self.text_part_index = None;
        self.text_buffer.clear();
        self.install_filter_editing = false;
        self.install_tab = 0;
        self.msg_scroll = 0;
        self.contents_verb = None;
        self.contents_part_index = None;
        self.contents_cursor = 0;
        self.contents_item = None;
        self.amount_buffer.clear();
        self.shape_part_index = None;
        self.shape_cursor = 0;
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
/// DeclaredDisabled is crew only (shape simulated in its
/// slice, Joey 2026-12-15; crew arrives with the NPC
/// programme — shown disabled with reason, not faked).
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
/// `glyph` is the displayed part's variant symbol at
/// 0 degrees (upstream veh_interact display:
/// get_symbol_curses(0_degrees, broken); shape slice
/// imported variants[].symbols/symbols_broken), falling
/// back to the name's first letter only when the def
/// carries no variant data.
/// `color` is the displayed part def's CDDA colour name
/// (imported; upstream vpart_info.color, color_broken
/// when broken — broken_color is likewise not imported,
/// so `broken` lets the renderer use dark gray, the
/// common upstream broken colour). `hp_frac` is the
/// worst part at the mount (Modern tint data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramCell {
    pub mount_xy: [i32; 2],
    pub glyph: char,
    pub color: Option<String>,
    pub broken: bool,
    pub hp_frac: u8,
    pub part_count: usize,
    pub is_cursor: bool,
    /// Slice 5 (Modern diagram): tileset sprite id of the
    /// displayed part, resolved as the game resolves it
    /// (`vp_<part>_<variant>` when a variant is set, else
    /// `vp_<part>`; engine falls back to the base sprite,
    /// then the glyph — never invented art), and the
    /// displayed part's name for the cell label/title.
    pub sprite_id: String,
    pub part_name: String,
    /// Displayed part's string id (engine sprite
    /// fallback resolution base).
    pub part_id: String,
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
    /// Slice 3 Classic data: def description (msg pane
    /// descriptions, upstream print_vparts_descs), flags
    /// (armor/structure brackets + contents annotations,
    /// upstream print_part_list), cargo capacity.
    pub description: Option<String>,
    pub flags: Vec<String>,
    pub size_ml: Option<i64>,
    /// Shape slice: current variant id + display label
    /// ("" label reads "Default", upstream menu shape).
    pub variant: String,
    pub variant_label: String,
    /// Variants the part offers (>1 = shape can change).
    pub variant_count: usize,
    /// Slice 5 (Modern detail pane, mockup PROPERTIES):
    /// install item, categories, fuel type.
    pub item: Option<String>,
    pub categories: Vec<String>,
    pub fuel_type: Option<String>,
}

/// One shape-chooser row (upstream veh_menu item):
/// variant id, label, diagram symbol, current marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeOption {
    pub variant_id: String,
    pub label: String,
    pub symbol: char,
    pub current: bool,
}

/// Shape sub-mode view: upstream title + sorted options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeView {
    pub part_index: usize,
    pub part_name: String,
    pub options: Vec<ShapeOption>,
    pub cursor: usize,
}

/// Variant options in upstream chooser order: veh_shape
/// sorts by line-drawing symbol order (LINE_XOXO first
/// ... LINE_OOXX last, other symbols by codepoint after
/// the line set). Symbols here are the unicode forms of
/// those ACS codes.
pub fn shape_options(def: &Def, current_variant: &str) -> Vec<ShapeOption> {
    fn rank(sym: char) -> (usize, u32) {
        // │ ─ ┌ ┐ ┼ ┘ └ = LINE_XOXO/OXOX/XOOX/XXOO/XXXX/OXXO/OOXX
        let order = ['\u{2502}', '\u{2500}', '\u{250c}', '\u{2510}',
                     '\u{253c}', '\u{2518}', '\u{2514}'];
        match order.iter().position(|&c| c == sym) {
            Some(i) => (i, 0),
            None => (order.len(), sym as u32),
        }
    }
    let mut opts: Vec<ShapeOption> = def
        .vpart
        .as_ref()
        .map(|info| {
            info.variants
                .iter()
                .map(|v| ShapeOption {
                    variant_id: v.id.clone(),
                    label: v.display_label().to_string(),
                    symbol: v.symbol(false),
                    current: v.id == current_variant,
                })
                .collect()
        })
        .unwrap_or_default();
    opts.sort_by_key(|o| rank(o.symbol));
    opts
}

/// One overview-pane row (upstream calc_overview part
/// options): part name + right-hand detail (fuel/ammo/
/// charge/crew the sim actually has).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewRow {
    pub name: String,
    pub detail: String,
}

/// One overview section (upstream overview_headers keys
/// 1_ENGINE..6_SEAT, in that order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewSection {
    pub header: String,
    pub header_right: String,
    pub rows: Vec<OverviewRow>,
}

/// Overview stats the sim actually has — no invented
/// speed/offroad/draft/power numbers (plan §2.8; upstream
/// display_stats speed/mass/drag/offroad and the engine
/// kW / battery W headers need the power model and part
/// weights, neither imported — declared gaps).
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
    /// Slice 3: overview sections, upstream status band
    /// (count_durability: like new/dented/battered/
    /// wrecked/destroyed over total damage), and the
    /// stats pane's most-damaged / needs-repair names.
    pub sections: Vec<OverviewSection>,
    pub status_text: String,
    pub most_damaged: Option<String>,
    pub needs_repair: Option<String>,
}

/// Install-list category tabs (0.I-1
/// data/json/vehicleparts/vp_categories.json, priority
/// order; `_all` first, `_filter` last as upstream's
/// tab_list construction yields). (id, name, short_name)
pub const INSTALL_TABS: [(&str, &str, &str); 12] = [
    ("_all", "All", "*"),
    ("movement", "Movement", "M"),
    ("operations", "Operations", "O"),
    ("energy", "Electric Generation", "G"),
    ("hull", "Hull", "H"),
    ("warfare", "Warfare", "W"),
    ("passengers", "Passengers", "P"),
    ("cargo", "Cargo", "C"),
    ("lighting", "Lighting", "L"),
    ("utility", "Utility", "U"),
    ("other", "Other", "~"),
    ("_filter", "Filter", "/"),
];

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
    /// Session mode + slice-2 sub-mode data (install list
    /// candidates with verdicts, confirm summary, text
    /// entry prompt/buffer). Empty/None outside their mode.
    pub mode: VehEditMode,
    pub install_candidates: Vec<InstallCandidate>,
    /// Slice 5: every install candidate at the cursor
    /// mount with only the text filter applied (no
    /// category-tab filter) — the Modern install list
    /// groups these under collapsible categories with a
    /// search box (approved mockup), while Classic keeps
    /// the upstream tab-filtered `install_candidates`.
    pub install_all: Vec<InstallCandidate>,
    pub install_cursor: usize,
    pub install_filter: String,
    pub confirm: Option<ConfirmSummary>,
    pub text_prompt: Option<(String, String)>,
    /// Slice 4 contents sub-mode data.
    pub contents: Option<ContentsView>,
    /// Shape slice chooser data (ShapeList mode only).
    pub shape: Option<ShapeView>,
    /// Slice 3 Classic pane state, mirrored from the
    /// session for the renderer.
    pub install_tab: usize,
    pub install_filter_editing: bool,
    pub overview_scroll: usize,
    pub desc_scroll: usize,
    pub fuel_scroll: usize,
    pub msg_scroll: usize,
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
        description: def.and_then(|d| d.description.clone()),
        flags: def.map(|d| d.flags.clone()).unwrap_or_default(),
        size_ml: def.and_then(|d| d.vpart.as_ref()).and_then(|v| v.size_ml),
        variant: p.variant.clone(),
        variant_label: def
            .and_then(|d| d.vpart.as_ref())
            .and_then(|info| info.variant(&p.variant))
            .map(|v| v.display_label().to_string())
            .unwrap_or_else(|| "Default".into()),
        variant_count: def
            .and_then(|d| d.vpart.as_ref())
            .map(|info| info.variants.len())
            .unwrap_or(0),
        item: def
            .and_then(|d| d.vpart.as_ref())
            .and_then(|v| v.item.clone()),
        categories: def
            .and_then(|d| d.vpart.as_ref())
            .map(|v| v.categories.clone())
            .unwrap_or_default(),
        fuel_type: def
            .and_then(|d| d.vpart.as_ref())
            .and_then(|v| v.fuel_type.clone()),
    }
}

/// Tileset sprite id for a part state (slice 5): the
/// game's own lookup order head — variant sprite first
/// (lowercased, tileset ids are lowercase), base sprite
/// otherwise. The engine tries the base id as fallback
/// when the variant sprite does not exist.
pub fn part_sprite_id(def: Option<&Def>, p: &VehiclePartState) -> String {
    let Some(def) = def else { return String::new() };
    if p.variant.is_empty() {
        format!("vp_{}", def.string_id)
    } else {
        format!("vp_{}_{}", def.string_id, p.variant.to_lowercase())
    }
}

/// Cumulative requirement allocation (slice 2): the exact
/// check verdicts and execution share. Components are
/// allocated once across all groups (first covered
/// alternative per group, crafting precedent), after
/// reserving `extra_consumed` (the install base item).
/// Tools/qualities are presence checks, never consumed
/// (crafting precedent: no tool-charge model). Refusal
/// order follows slice 1 / upstream cant_do tail:
/// components, tools, qualities (LackTools), then skill.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReqAllocation {
    /// (item string id, count) actually consumed.
    pub components: Vec<(String, i64)>,
}

pub fn allocate_requirement(
    req: Option<&VPartRequirement>,
    skills: &HashMap<String, i32>,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
    extra_consumed: &[(String, i64)],
) -> Result<ReqAllocation, (CantDoReason, String)> {
    let mut working: HashMap<String, i64> = have
        .iter()
        .map(|(k, v)| (k.clone(), *v as i64))
        .collect();
    for (id, n) in extra_consumed {
        let avail = working.get(id).copied().unwrap_or(0);
        if avail < *n {
            return Err((CantDoReason::LackTools, format!("missing {n} {id}")));
        }
        working.insert(id.clone(), avail - n);
    }
    let mut alloc = ReqAllocation::default();
    let Some(req) = req else {
        return Ok(alloc);
    };
    for group in &req.components {
        let chosen = group
            .iter()
            .find(|(id, n)| working.get(id).copied().unwrap_or(0) >= (*n).max(1));
        let Some((id, n)) = chosen else {
            let label = group
                .iter()
                .map(|(id, n)| format!("{} {id}", (*n).max(1)))
                .collect::<Vec<_>>()
                .join(" or ");
            return Err((CantDoReason::LackTools, format!("missing {label}")));
        };
        let need = (*n).max(1);
        *working.get_mut(id).unwrap() -= need;
        alloc.components.push((id.clone(), need));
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
            return Err((CantDoReason::LackTools, format!("missing tool {label}")));
        }
    }
    for (qid, lvl) in &req.qualities {
        let avail = qualities.get(qid).copied().unwrap_or(0);
        if avail < *lvl {
            return Err((
                CantDoReason::LackTools,
                format!("tool with {qid} of {lvl} or more (have {avail})"),
            ));
        }
    }
    for (skill, need) in &req.skills {
        let level = skills.get(skill).copied().unwrap_or(0);
        if level < *need {
            return Err((
                CantDoReason::LackSkill,
                format!("{skill} {level} / {need} required"),
            ));
        }
    }
    Ok(alloc)
}

fn requirement_refusal(
    req: Option<&VPartRequirement>,
    skills: &HashMap<String, i32>,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
) -> Option<(CantDoReason, String)> {
    allocate_requirement(req, skills, have, qualities, &[]).err()
}

/// Requirement scaled by damage levels (upstream
/// `repair_requirements() * levels`): component counts
/// and time scale; tool charge counts do not (tools are
/// presence-only in the sim — crafting precedent).
pub fn scaled_requirement(req: &VPartRequirement, levels: i64) -> VPartRequirement {
    let mut out = req.clone();
    for group in &mut out.components {
        for (_, n) in group.iter_mut() {
            *n = (*n).max(1) * levels.max(1);
        }
    }
    if let Some(t) = out.time_seconds {
        out.time_seconds = Some(t * levels.max(1));
    }
    out
}

/// Repairable damage levels (upstream
/// `item::repairable_levels` over `itype::damage_level`:
/// 0 undamaged, else clamp(1 + 4*damage/damage_max, 0, 5);
/// degradation 0 — the sim has no degradation model,
/// assistant default). Assistant-default mapping: part
/// damage = durability - hp, damage_max = durability.
pub fn repairable_levels(hp: i32, durability: i32) -> i64 {
    let damage = durability - hp;
    if damage <= 0 || durability <= 0 {
        return 0;
    }
    (1 + 4 * damage as i64 / durability as i64).clamp(1, 5)
}

fn def_name(def: &Def) -> String {
    if def.name.is_empty() {
        def.string_id.clone()
    } else {
        def.name.clone()
    }
}

fn has_flag(def: &Def, flag: &str) -> bool {
    def.flags.iter().any(|f| f == flag)
}

fn location_of(def: &Def) -> Option<&str> {
    def.vpart.as_ref().and_then(|v| v.location.as_deref())
}

/// Upstream `vehicle::can_mount` (vehicle.cpp), bounded
/// to the checks the imported data supports. Declared
/// out: animal/protrusion tow-cable rule, engine conflict
/// (fuel_type present but conflict model unbuilt),
/// flag-requires-flag (json_flag requires_flag not
/// imported), structural-removed exception. Returns the
/// upstream refusal sentence, or None when mountable.
pub fn can_mount_refusal(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    mount: [i32; 3],
    def: &Def,
) -> Option<String> {
    if has_flag(def, "NO_INSTALL_PLAYER") {
        return Some("This part cannot be installed.".into());
    }
    let here = parts_at_mount(vehicle, mount);
    if here.is_empty() && location_of(def) != Some("structure") {
        return Some("There's no structure to support it.".into());
    }
    for &i in &here {
        let other = reg.def_by_id(Kind::VehiclePart, vehicle.parts[i].vpart)?;
        if other.string_id == def.string_id && !has_flag(def, "POWER_TRANSFER") {
            return Some(format!("{} is already installed here.", def_name(def)));
        }
        if let (Some(loc), Some(oloc)) = (location_of(def), location_of(other)) {
            if loc == oloc {
                return Some(format!(
                    "The installed {} already occupies the '{}' location.",
                    def_name(other),
                    loc.replace('_', " ")
                ));
            }
        }
        if has_flag(def, "CARGO") && has_flag(other, "CARGO") {
            return Some(format!(
                "There can't be two cargo parts on the same tile.  Part conflicts with existing {}.",
                def_name(other)
            ));
        }
        if has_flag(def, "VISION") && !has_flag(def, "CAMERA") && has_flag(other, "OPAQUE") {
            return Some("Mirrors cannot be mounted on opaque parts.".into());
        }
        if has_flag(def, "OPAQUE") && has_flag(other, "VISION") && !has_flag(other, "CAMERA") {
            return Some("Opaque parts cannot be mounted on mirror parts.".into());
        }
        if has_flag(def, "TURRET_MOUNT") && has_flag(other, "TURRET_MOUNT") {
            return Some("Only one turret mount can be installed.".into());
        }
    }
    if !vehicle.parts.is_empty() {
        let structural_at = |x: i32, y: i32| {
            vehicle.parts.iter().any(|p| {
                p.mount[0] == x
                    && p.mount[1] == y
                    && reg
                        .def_by_id(Kind::VehiclePart, p.vpart)
                        .is_some_and(|d| location_of(d) == Some("structure"))
            })
        };
        let (x, y) = (mount[0], mount[1]);
        if !structural_at(x, y)
            && !structural_at(x + 1, y)
            && !structural_at(x, y + 1)
            && !structural_at(x - 1, y)
            && !structural_at(x, y - 1)
        {
            return Some("Part needs to be adjacent to or on existing structure.".into());
        }
    }
    None
}

/// Upstream `vehicle::can_unmount` (vehicle.cpp), bounded:
/// NO_UNINSTALL, structure-held parts, and the split
/// check (BFS over occupied mount columns, 4-directional).
/// Declared out: flag-requires-flag attached parts,
/// animal/carried/cable-port/locking rules (no such state).
pub fn can_unmount_refusal(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    part_index: usize,
) -> Option<String> {
    let part = vehicle.parts.get(part_index)?;
    let def = reg.def_by_id(Kind::VehiclePart, part.vpart)?;
    if has_flag(def, "NO_UNINSTALL") {
        return Some("This part cannot be uninstalled.".into());
    }
    if location_of(def) != Some("structure") {
        return None;
    }
    let here = parts_at_mount(vehicle, part.mount);
    let mut cable_here = false;
    for &i in &here {
        if i == part_index {
            continue;
        }
        let other = reg.def_by_id(Kind::VehiclePart, vehicle.parts[i].vpart)?;
        let is_cable = has_flag(other, "POWER_TRANSFER") || has_flag(other, "TOW_CABLE");
        cable_here = cable_here || is_cable;
        if location_of(other) != Some("structure") && !is_cable {
            return Some("Remove all other attached parts first.".into());
        }
    }
    if here.len() > 1 && !cable_here {
        return None;
    }
    // Adjacent occupied mount columns.
    let occupied: Vec<[i32; 2]> = {
        let mut cols: Vec<[i32; 2]> = vehicle
            .parts
            .iter()
            .map(|p| [p.mount[0], p.mount[1]])
            .collect();
        cols.sort();
        cols.dedup();
        cols
    };
    let (mx, my) = (part.mount[0], part.mount[1]);
    let adjacent: Vec<[i32; 2]> = [[1, 0], [-1, 0], [0, 1], [0, -1]]
        .iter()
        .map(|d| [mx + d[0], my + d[1]])
        .filter(|c| occupied.contains(c))
        .collect();
    if adjacent.is_empty() {
        return None;
    }
    if adjacent.len() == 1 {
        let only_protrusion = vehicle
            .parts
            .iter()
            .filter(|p| [p.mount[0], p.mount[1]] == adjacent[0])
            .filter_map(|p| reg.def_by_id(Kind::VehiclePart, p.vpart))
            .any(|d| has_flag(d, "PROTRUSION"));
        if only_protrusion {
            return Some("Remove other parts before removing last structure part.".into());
        }
        return None;
    }
    // Split check: every pair of adjacent columns must stay
    // connected without the excluded column.
    let connected = |from: [i32; 2], to: [i32; 2]| {
        let mut seen = vec![from];
        let mut stack = vec![from];
        while let Some(c) = stack.pop() {
            if c == to {
                return true;
            }
            for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let n = [c[0] + d[0], c[1] + d[1]];
                if n != [mx, my] && occupied.contains(&n) && !seen.contains(&n) {
                    seen.push(n);
                    stack.push(n);
                }
            }
        }
        false
    };
    for i in 0..adjacent.len() {
        for j in i + 1..adjacent.len() {
            if !connected(adjacent[i], adjacent[j]) {
                return Some("Removing this part would split the vehicle.".into());
            }
        }
    }
    None
}

/// One install-list candidate (approved install mockup):
/// a vpart whose base item is on hand, with its exact
/// verdict at the cursor mount. Greyed rows carry the
/// reason (slot occupied / lack skill / lack tools /
/// missing component).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallCandidate {
    pub string_id: String,
    pub name: String,
    pub item: String,
    pub categories: Vec<String>,
    pub location: Option<String>,
    pub reason: CantDoReason,
    pub detail: String,
    pub time_seconds: i64,
    /// (skill, yours, required)
    pub skills: Vec<(String, i32, i32)>,
    /// Slice 3 Classic data: def colour (list symbol),
    /// description + durability/capacity/fuel (details
    /// window, upstream display_details bounded to the
    /// imported fields).
    pub color: Option<String>,
    pub description: Option<String>,
    pub durability: Option<i32>,
    pub size_ml: Option<i64>,
    pub fuel_type: Option<String>,
    pub flags: Vec<String>,
    /// Requirement lines for the Classic msg pane
    /// (upstream update_part_requirements format_reqs).
    pub component_lines: Vec<String>,
    pub tool_lines: Vec<String>,
    pub quality_lines: Vec<String>,
}

pub fn install_candidates(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    mount: [i32; 3],
    skills: &HashMap<String, i32>,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
    filter: &str,
) -> Vec<InstallCandidate> {
    let filter = filter.to_ascii_lowercase();
    let mut out: Vec<InstallCandidate> = Vec::new();
    for def in reg.defs() {
        if def.kind != Kind::VehiclePart as i64 {
            continue;
        }
        let Some(v) = def.vpart.as_ref() else { continue };
        if v.abstract_ || has_flag(def, "NO_INSTALL_HIDDEN") || has_flag(def, "APPLIANCE") {
            continue;
        }
        let Some(item) = v.item.as_ref() else { continue };
        if have.get(item).copied().unwrap_or(0) < 1 {
            continue;
        }
        let name = def_name(def);
        if !filter.is_empty()
            && !name.to_ascii_lowercase().contains(&filter)
            && !def.string_id.to_ascii_lowercase().contains(&filter)
        {
            continue;
        }
        let req = v.requirements.as_ref().and_then(|r| r.install.as_ref());
        let alloc = allocate_requirement(req, skills, have, qualities, &[(item.clone(), 1)]);
        let (reason, detail) = match can_mount_refusal(reg, vehicle, mount, def) {
            Some(msg) => (CantDoReason::InvalidTarget, msg),
            None => match &alloc {
                Ok(_) => (CantDoReason::CanDo, String::new()),
                Err((r, d)) => (*r, d.clone()),
            },
        };
        let (_, component_lines, tool_lines, quality_lines) =
            req_lines(req, skills, qualities, &alloc, Some(item));
        out.push(InstallCandidate {
            string_id: def.string_id.clone(),
            name,
            item: item.clone(),
            categories: v.categories.clone(),
            location: v.location.clone(),
            reason,
            detail,
            time_seconds: req.and_then(|r| r.time_seconds).unwrap_or(0),
            skills: req
                .map(|r| {
                    r.skills
                        .iter()
                        .map(|(s, need)| {
                            (s.clone(), skills.get(s).copied().unwrap_or(0), *need)
                        })
                        .collect()
                })
                .unwrap_or_default(),
            color: def.color.clone(),
            description: def.description.clone(),
            durability: v.durability,
            size_ml: v.size_ml,
            fuel_type: v.fuel_type.clone(),
            flags: def.flags.clone(),
            component_lines,
            tool_lines,
            quality_lines,
        });
    }
    // Upstream order: potentially installable first, then
    // alphabetical within each tier.
    out.sort_by(|a, b| {
        let tier = |c: &InstallCandidate| c.reason != CantDoReason::CanDo;
        tier(a)
            .cmp(&tier(b))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
}

/// Deterministic breaks_into yields (plan §2.6: midpoint,
/// no RNG roll). Assistant defaults: midpoint floors,
/// `prob` ignored (always yields), charges yields become
/// carried units (crafting count precedent), item-group
/// yields skipped (no item-group model — declared gap).
pub fn breaks_into_yields(def: &Def) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let Some(v) = def.vpart.as_ref() else {
        return out;
    };
    for b in &v.breaks_into {
        let Some(item) = b.item.as_ref() else { continue };
        let n = match (b.count_min, b.count_max, b.charges_min, b.charges_max) {
            (Some(lo), Some(hi), _, _) => (lo + hi) / 2,
            (Some(lo), None, _, _) => lo,
            (_, _, Some(lo), Some(hi)) => (lo + hi) / 2,
            (_, _, Some(lo), None) => lo,
            _ => 1,
        };
        if n > 0 {
            out.push((item.clone(), n));
        }
    }
    out
}

/// What removing a part yields into carried inventory
/// (D8=A): cargo contents first (upstream resulting_items
/// order), then the part item — or breaks_into pieces when
/// broken or SMASH_REMOVE (upstream complete_vehicle 'o').
/// Fuel/ammo charges are NOT yielded: liquid/charges have
/// no carried form in the sim, so removal refuses while
/// they are present (see `remove_refusal`) instead of
/// silently destroying them — siphon/unload (slice 4) is
/// the honest drain path. Declared bounded model.
pub fn remove_yields(reg: &DefRegistry, part: &VehiclePartState) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = part
        .contents
        .cargo
        .iter()
        .map(|(id, n)| (id.clone(), *n as i64))
        .collect();
    let Some(def) = reg.def_by_id(Kind::VehiclePart, part.vpart) else {
        return out;
    };
    if part.hp <= 0 || has_flag(def, "SMASH_REMOVE") {
        out.extend(breaks_into_yields(def));
    } else if let Some(item) = def.vpart.as_ref().and_then(|v| v.item.as_ref()) {
        out.push((item.clone(), 1));
    }
    out
}

/// Non-requirement removal refusal: can_unmount plus the
/// contents rule above. None = removable (requirement
/// verdict is separate).
pub fn remove_refusal(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    part_index: usize,
) -> Option<(CantDoReason, String)> {
    if let Some(msg) = can_unmount_refusal(reg, vehicle, part_index) {
        return Some((CantDoReason::NotFree, msg));
    }
    let part = vehicle.parts.get(part_index)?;
    if part
        .contents
        .fuel
        .as_ref()
        .is_some_and(|f| f.charges > 0)
    {
        return Some((
            CantDoReason::InvalidTarget,
            "part still holds fuel; siphon or unload it first".into(),
        ));
    }
    if part
        .contents
        .ammo
        .as_ref()
        .is_some_and(|f| f.charges > 0)
    {
        return Some((
            CantDoReason::InvalidTarget,
            "part still holds ammo; unload it first".into(),
        ));
    }
    None
}

/// The requirement a repair actually spends: broken part
/// = install requirement (replace, upstream repair_part);
/// damaged = repair requirement x damage levels. None
/// with a refusal when the part cannot be repaired
/// (undamaged / NO_REPAIR / no repair requirement —
/// upstream is_repairable).
pub fn repair_requirement(
    def: &Def,
    part: &VehiclePartState,
) -> Result<Option<VPartRequirement>, String> {
    let reqs = def.vpart.as_ref().and_then(|v| v.requirements.as_ref());
    if part.hp <= 0 {
        return Ok(reqs.and_then(|r| r.install.clone()));
    }
    if part.hp >= part.durability {
        return Err("part is undamaged".into());
    }
    if has_flag(def, "NO_REPAIR") {
        return Err("This part cannot be repaired.".into());
    }
    match reqs.and_then(|r| r.repair.as_ref()) {
        Some(req) => Ok(Some(scaled_requirement(
            req,
            repairable_levels(part.hp, part.durability),
        ))),
        None => Err("This part cannot be repaired.".into()),
    }
}

/// Confirm-mode summary (mockup detail pane): everything
/// the commitment spends and yields, before Enter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmSummary {
    pub verb: VehVerb,
    pub title: String,
    /// (skill, yours, required)
    pub skills: Vec<(String, i32, i32)>,
    /// Consumed lines: base item + allocated components,
    /// or the missing label when unallocatable.
    pub component_lines: Vec<String>,
    pub tool_lines: Vec<String>,
    pub quality_lines: Vec<String>,
    pub yield_lines: Vec<String>,
    pub time_seconds: i64,
    pub reason: CantDoReason,
    pub detail: String,
    /// Slice 3: part description + details-window fields
    /// (upstream msg pane format_description + w_details).
    pub description: Option<String>,
    pub part_name: String,
    pub durability: Option<i32>,
    pub size_ml: Option<i64>,
    pub fuel_type: Option<String>,
    pub flags: Vec<String>,
    pub color: Option<String>,
}

fn req_lines(
    req: Option<&VPartRequirement>,
    skills: &HashMap<String, i32>,
    qualities: &HashMap<String, i32>,
    alloc: &Result<ReqAllocation, (CantDoReason, String)>,
    base_item: Option<&str>,
) -> (Vec<(String, i32, i32)>, Vec<String>, Vec<String>, Vec<String>) {
    let mut components: Vec<String> = Vec::new();
    if let Some(item) = base_item {
        components.push(format!("1 {item} (the part itself)"));
    }
    match alloc {
        Ok(a) => {
            for (id, n) in &a.components {
                components.push(format!("{n} {id}"));
            }
        }
        Err((_, detail)) => components.push(detail.clone()),
    }
    let tools = req
        .map(|r| {
            r.tools
                .iter()
                .map(|g| {
                    g.iter()
                        .map(|(id, _)| id.clone())
                        .collect::<Vec<_>>()
                        .join(" or ")
                })
                .collect()
        })
        .unwrap_or_default();
    let quals = req
        .map(|r| {
            r.qualities
                .iter()
                .map(|(q, lvl)| {
                    format!(
                        "{q} {lvl} (have {})",
                        qualities.get(q).copied().unwrap_or(0)
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let skill_lines = req
        .map(|r| {
            r.skills
                .iter()
                .map(|(s, need)| (s.clone(), skills.get(s).copied().unwrap_or(0), *need))
                .collect()
        })
        .unwrap_or_default();
    (skill_lines, components, tools, quals)
}

/// Build the confirm summary for a pending verb; also the
/// executor's pre-flight (same allocation, same verdict).
#[allow(clippy::too_many_arguments)]
pub fn build_confirm(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    mount: [i32; 3],
    pending: &PendingVehVerb,
    skills: &HashMap<String, i32>,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
    moving: bool,
) -> Option<ConfirmSummary> {
    let mut summary = ConfirmSummary {
        verb: pending.verb,
        title: String::new(),
        skills: Vec::new(),
        component_lines: Vec::new(),
        tool_lines: Vec::new(),
        quality_lines: Vec::new(),
        yield_lines: Vec::new(),
        time_seconds: 0,
        reason: CantDoReason::CanDo,
        detail: String::new(),
        description: None,
        part_name: String::new(),
        durability: None,
        size_ml: None,
        fuel_type: None,
        flags: Vec::new(),
        color: None,
    };
    if moving {
        summary.reason = CantDoReason::MovingVehicle;
        summary.detail = "vehicle is moving".into();
    }
    match pending.verb {
        VehVerb::Install => {
            let sid = pending.install_def.as_ref()?;
            let def = reg.def_by_string(Kind::VehiclePart, sid)?;
            let v = def.vpart.as_ref()?;
            let item = v.item.clone().unwrap_or_default();
            summary.title = format!("Install {} here?", def_name(def));
            summary.description = def.description.clone();
            summary.part_name = def_name(def);
            summary.durability = v.durability;
            summary.size_ml = v.size_ml;
            summary.fuel_type = v.fuel_type.clone();
            summary.flags = def.flags.clone();
            summary.color = def.color.clone();
            let req = v.requirements.as_ref().and_then(|r| r.install.as_ref());
            summary.time_seconds = req.and_then(|r| r.time_seconds).unwrap_or(0);
            let alloc = allocate_requirement(
                req,
                skills,
                have,
                qualities,
                &[(item.clone(), 1)],
            );
            let (s, c, t, q) = req_lines(req, skills, qualities, &alloc, Some(&item));
            summary.skills = s;
            summary.component_lines = c;
            summary.tool_lines = t;
            summary.quality_lines = q;
            if summary.reason == CantDoReason::CanDo {
                if let Some(msg) = can_mount_refusal(reg, vehicle, mount, def) {
                    summary.reason = CantDoReason::InvalidTarget;
                    summary.detail = msg;
                } else if let Err((r, d)) = alloc {
                    summary.reason = r;
                    summary.detail = d;
                }
            }
        }
        VehVerb::Repair | VehVerb::Remove => {
            let idx = pending.part_index?;
            let part = vehicle.parts.get(idx)?;
            let def = reg.def_by_id(Kind::VehiclePart, part.vpart)?;
            let reqs = def.vpart.as_ref().and_then(|v| v.requirements.as_ref());
            let (req_owned, verb_word) = if pending.verb == VehVerb::Repair {
                match repair_requirement(def, part) {
                    Ok(r) => (r, if part.hp <= 0 { "Replace" } else { "Repair" }),
                    Err(msg) => {
                        summary.title = format!("Repair {}?", def_name(def));
                        if summary.reason == CantDoReason::CanDo {
                            summary.reason = CantDoReason::InvalidTarget;
                            summary.detail = msg;
                        }
                        return Some(summary);
                    }
                }
            } else {
                (reqs.and_then(|r| r.removal.clone()), "Remove")
            };
            summary.title = format!("{verb_word} {}?", def_name(def));
            summary.description = def.description.clone();
            summary.part_name = def_name(def);
            summary.durability = def.vpart.as_ref().and_then(|v| v.durability);
            summary.size_ml = def.vpart.as_ref().and_then(|v| v.size_ml);
            summary.fuel_type = def
                .vpart
                .as_ref()
                .and_then(|v| v.fuel_type.clone());
            summary.flags = def.flags.clone();
            summary.color = def.color.clone();
            summary.time_seconds = req_owned
                .as_ref()
                .and_then(|r| r.time_seconds)
                .unwrap_or(0);
            // Broken-part repair consumes the base item via
            // the install requirement's components upstream;
            // our install requirements exclude it, so reserve
            // it explicitly (same as install).
            let base_item = if pending.verb == VehVerb::Repair && part.hp <= 0 {
                def.vpart.as_ref().and_then(|v| v.item.clone())
            } else {
                None
            };
            let extra: Vec<(String, i64)> = base_item
                .iter()
                .map(|i| (i.clone(), 1))
                .collect();
            let alloc = allocate_requirement(
                req_owned.as_ref(),
                skills,
                have,
                qualities,
                &extra,
            );
            let (s, c, t, q) = req_lines(
                req_owned.as_ref(),
                skills,
                qualities,
                &alloc,
                base_item.as_deref(),
            );
            summary.skills = s;
            summary.component_lines = c;
            summary.tool_lines = t;
            summary.quality_lines = q;
            if pending.verb == VehVerb::Remove {
                summary.yield_lines = remove_yields(reg, part)
                    .iter()
                    .map(|(id, n)| format!("{n} {id}"))
                    .collect();
            } else if part.hp <= 0 {
                summary.yield_lines = breaks_into_yields(def)
                    .iter()
                    .map(|(id, n)| format!("{n} {id} (broken part scrap)"))
                    .collect();
            }
            if summary.reason == CantDoReason::CanDo {
                if pending.verb == VehVerb::Remove {
                    if let Some((r, d)) = remove_refusal(reg, vehicle, idx) {
                        summary.reason = r;
                        summary.detail = d;
                    }
                }
                if summary.reason == CantDoReason::CanDo {
                    if let Err((r, d)) = alloc {
                        summary.reason = r;
                        summary.detail = d;
                    }
                }
            }
        }
        _ => return None,
    }
    Some(summary)
}

/// One contents-verb option row (slice 4): a refill source
/// item, a siphon container, or an unload yield stack.
/// `max_amount` is the exact transfer bound (source charges,
/// remaining capacity, container capacity — whichever binds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentsOption {
    pub item: String,
    pub name: String,
    pub available: i64,
    pub max_amount: i64,
    pub detail: String,
}

/// Contents sub-mode view data (slice 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentsView {
    pub verb: VehVerb,
    pub title: String,
    pub options: Vec<ContentsOption>,
    pub cursor: usize,
    /// Amount-entry state: (prompt, buffer, max). Buffer
    /// empty means max (upstream number prompt default).
    pub amount: Option<(String, String, i64)>,
}

fn item_def<'a>(reg: &'a DefRegistry, sid: &str) -> Option<&'a Def> {
    reg.def_by_string(Kind::Item, sid)
}

fn item_volume_ml(reg: &DefRegistry, sid: &str) -> i64 {
    item_def(reg, sid)
        .and_then(|d| d.item.as_ref())
        .and_then(|i| i.volume_ml)
        .map(|v| v as i64)
        .unwrap_or(0)
}

/// Charge capacity of a fuel/ammo store (slice 4 declared
/// conversion): capacity millilitres (part `size_ml` when
/// imported, else the base item's volume — pocket
/// max_contains_volume is not imported, and base volume is
/// its close sibling: metal_tank 60050 ml for a 60 L tank)
/// divided by the stored item's volume per charge
/// (gasoline 200 ml, battery 100 ml). Tank = 300 gasoline
/// charges, car battery = 100 battery charges (matches the
/// battery item's own count 100). None = capacity unknown
/// (turret magazines: no capacity imported — declared gap,
/// refill bounded by source only).
pub fn store_capacity_charges(reg: &DefRegistry, def: &Def, stored_item: &str) -> Option<i64> {
    if has_flag(def, "TURRET") {
        return None;
    }
    let cap_ml = def
        .vpart
        .as_ref()
        .and_then(|v| v.size_ml)
        .filter(|&s| s > 0)
        .or_else(|| {
            def.vpart
                .as_ref()
                .and_then(|v| v.item.as_deref())
                .map(|item| item_volume_ml(reg, item))
                .filter(|&v| v > 0)
        })?;
    let per = item_volume_ml(reg, stored_item);
    if per <= 0 {
        return None;
    }
    Some((cap_ml / per).max(1))
}

/// What a part can be refilled with (upstream can_reload,
/// bounded): tanks take liquid fuel items, batteries take
/// battery charges, fuel stores (reactors) take their
/// fuel_type, turrets take ammo matching the base gun's
/// ammo types. Engines are not stores (upstream: the tank
/// is). Returns accepted item ids present in `have`, or
/// the refusal detail.
fn refill_sources(
    reg: &DefRegistry,
    def: &Def,
    part: &VehiclePartState,
    have: &HashMap<String, u32>,
) -> Result<Vec<String>, String> {
    let current = part
        .contents
        .fuel
        .as_ref()
        .filter(|f| f.charges > 0)
        .map(|f| f.item.clone());
    let mut accepted: Vec<String> = Vec::new();
    if has_flag(def, "TURRET") {
        let ammo_types: Vec<String> = def
            .vpart
            .as_ref()
            .and_then(|v| v.item.as_deref())
            .and_then(|item| item_def(reg, item))
            .and_then(|d| d.item.as_ref())
            .and_then(|i| i.gun.as_ref())
            .map(|g| g.ammo.clone())
            .unwrap_or_default();
        let current_ammo = part
            .contents
            .ammo
            .as_ref()
            .filter(|a| a.charges > 0)
            .map(|a| a.item.clone());
        for sid in have.keys() {
            if let Some(cur) = &current_ammo {
                if sid != cur {
                    continue;
                }
            }
            let ammo_type = item_def(reg, sid)
                .and_then(|d| d.item.as_ref())
                .and_then(|i| i.ammo_type.clone());
            if ammo_type.is_some_and(|t| ammo_types.contains(&t)) {
                accepted.push(sid.clone());
            }
        }
    } else if has_flag(def, "BATTERY") {
        if have.contains_key("battery") {
            accepted.push("battery".into());
        }
    } else if has_flag(def, "FLUIDTANK") || has_flag(def, "REACTOR") {
        // Fixed fuel_type stores only accept that fuel;
        // plain tanks accept any liquid fuel item on hand
        // (upstream can_reload: no mixing, fuel_type pins).
        let pinned = def
            .vpart
            .as_ref()
            .and_then(|v| v.fuel_type.clone())
            .filter(|_| has_flag(def, "REACTOR"));
        for sid in have.keys() {
            if let Some(cur) = &current {
                if sid != cur {
                    continue;
                }
            }
            if let Some(pin) = &pinned {
                if sid != pin {
                    continue;
                }
            }
            // Liquid fuel items: category fuel with an ammo
            // type (gasoline/diesel/...). Phase is not
            // imported — declared bounded read.
            let is_fuel = item_def(reg, sid).is_some_and(|d| {
                d.item.as_ref().is_some_and(|i| {
                    i.category.as_deref() == Some("fuel") && i.ammo_type.is_some()
                })
            });
            if is_fuel {
                accepted.push(sid.clone());
            }
        }
    } else {
        return Err("this part cannot be refilled".into());
    }
    accepted.sort();
    if accepted.is_empty() {
        let need = current
            .or_else(|| {
                def.vpart
                    .as_ref()
                    .and_then(|v| v.fuel_type.clone())
                    .filter(|_| has_flag(def, "BATTERY") || has_flag(def, "REACTOR"))
            })
            .unwrap_or_else(|| "fuel".into());
        return Err(format!("no {need} on hand to refill with"));
    }
    Ok(accepted)
}

fn is_refillable(def: &Def) -> bool {
    has_flag(def, "FLUIDTANK")
        || has_flag(def, "BATTERY")
        || has_flag(def, "REACTOR")
        || has_flag(def, "TURRET")
}

/// Solid-fuel contents unload yields (upstream do_unload
/// removes solid fuel; slice 4 plan scope adds cargo +
/// turret ammo). Liquid fuel drains via siphon, battery
/// charge is not unloadable.
fn unload_yields(reg: &DefRegistry, def: &Def, part: &VehiclePartState) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = part
        .contents
        .cargo
        .iter()
        .map(|(id, n)| (id.clone(), *n as i64))
        .collect();
    if let Some(a) = &part.contents.ammo {
        if a.charges > 0 {
            out.push((a.item.clone(), a.charges));
        }
    }
    if has_flag(def, "REACTOR") {
        if let Some(f) = &part.contents.fuel {
            if f.charges > 0 {
                out.push((f.item.clone(), f.charges));
            }
        }
    }
    let _ = reg;
    out
}

/// Exact contents-verb verdict for the selected part
/// (slice 4; upstream cant_do order: moving handled by
/// caller, then invalid target, then lack tools).
pub fn contents_verdict(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    part_index: Option<usize>,
    verb: VehVerb,
    have: &HashMap<String, u32>,
    qualities: &HashMap<String, i32>,
) -> (CantDoReason, String) {
    let Some(idx) = part_index else {
        return (CantDoReason::InvalidTarget, "no part at cursor".into());
    };
    let Some(part) = vehicle.parts.get(idx) else {
        return (CantDoReason::InvalidTarget, "no part at cursor".into());
    };
    let Some(def) = reg.def_by_id(Kind::VehiclePart, part.vpart) else {
        return (CantDoReason::InvalidTarget, "unknown part".into());
    };
    match verb {
        VehVerb::Refill => {
            if !is_refillable(def) {
                return (
                    CantDoReason::InvalidTarget,
                    "No parts can currently be refilled.".into(),
                );
            }
            if part.hp <= 0 {
                return (CantDoReason::InvalidTarget, "part is broken".into());
            }
            // Full check before source check (upstream
            // can_reload false when full).
            let stored = if has_flag(def, "TURRET") {
                part.contents.ammo.as_ref()
            } else {
                part.contents.fuel.as_ref()
            };
            if let Some(f) = stored.filter(|f| f.charges > 0) {
                if let Some(cap) = store_capacity_charges(reg, def, &f.item) {
                    if f.charges >= cap {
                        return (
                            CantDoReason::InvalidTarget,
                            format!("{} is full", def_name(def)),
                        );
                    }
                }
            }
            match refill_sources(reg, def, part, have) {
                Ok(_) => (CantDoReason::CanDo, String::new()),
                Err(detail) => (CantDoReason::InvalidTarget, detail),
            }
        }
        VehVerb::Siphon => {
            let liquid = has_flag(def, "FLUIDTANK")
                && part
                    .contents
                    .fuel
                    .as_ref()
                    .is_some_and(|f| f.charges > 0);
            if !liquid {
                return (
                    CantDoReason::InvalidTarget,
                    "The vehicle has no liquid fuel left to siphon.".into(),
                );
            }
            if qualities.get("HOSE").copied().unwrap_or(0) < 1 {
                return (
                    CantDoReason::LackTools,
                    "You need a hose to siphon liquid fuel.".into(),
                );
            }
            if siphon_containers(reg, part, have).is_empty() {
                return (
                    CantDoReason::LackTools,
                    "no container on hand to siphon into".into(),
                );
            }
            (CantDoReason::CanDo, String::new())
        }
        VehVerb::Unload => {
            if unload_yields(reg, def, part).is_empty() {
                (
                    CantDoReason::InvalidTarget,
                    "nothing to unload from this part".into(),
                )
            } else {
                (CantDoReason::CanDo, String::new())
            }
        }
        _ => (CantDoReason::InvalidTarget, String::new()),
    }
}

/// Carried containers that can receive siphoned fuel:
/// category container with volume; capacity charges =
/// container volume / fuel charge volume (declared
/// conversion, same as store capacity). The sim has no
/// per-instance container contents, so siphoned fuel
/// rides as carried fuel units and the container bounds
/// one operation's amount — declared bounded model.
fn siphon_containers(
    reg: &DefRegistry,
    part: &VehiclePartState,
    have: &HashMap<String, u32>,
) -> Vec<ContentsOption> {
    let Some(fuel) = part.contents.fuel.as_ref().filter(|f| f.charges > 0) else {
        return Vec::new();
    };
    let per = item_volume_ml(reg, &fuel.item).max(1);
    let mut out: Vec<ContentsOption> = Vec::new();
    for (sid, n) in have {
        let Some(d) = item_def(reg, sid) else { continue };
        let is_container = d
            .item
            .as_ref()
            .is_some_and(|i| i.category.as_deref() == Some("container"));
        if !is_container {
            continue;
        }
        let cap = item_volume_ml(reg, sid) / per;
        if cap < 1 {
            continue;
        }
        out.push(ContentsOption {
            item: sid.clone(),
            name: def_name(d),
            available: *n as i64,
            max_amount: cap.min(fuel.charges),
            detail: format!("holds {cap} charges of {}", fuel.item),
        });
    }
    out.sort_by(|a, b| a.item.cmp(&b.item));
    out
}

/// Build the contents sub-mode view for the session, or
/// None outside contents modes / stale target.
pub fn build_contents(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    session: &VehEditSession,
    have: &HashMap<String, u32>,
) -> Option<ContentsView> {
    if !matches!(
        session.mode,
        VehEditMode::ContentsList | VehEditMode::ContentsAmount
    ) {
        return None;
    }
    let verb = session.contents_verb?;
    let idx = session.contents_part_index?;
    let part = vehicle.parts.get(idx)?;
    let def = reg.def_by_id(Kind::VehiclePart, part.vpart)?;
    let part_name = def_name(def);
    let (title, options) = match verb {
        VehVerb::Refill => {
            let sources = refill_sources(reg, def, part, have).unwrap_or_default();
            let stored_charges = if has_flag(def, "TURRET") {
                part.contents.ammo.as_ref().map(|a| a.charges).unwrap_or(0)
            } else {
                part.contents.fuel.as_ref().map(|f| f.charges).unwrap_or(0)
            };
            let options = sources
                .iter()
                .map(|sid| {
                    let avail = have.get(sid).copied().unwrap_or(0) as i64;
                    let space = store_capacity_charges(reg, def, sid)
                        .map(|cap| (cap - stored_charges).max(0))
                        .unwrap_or(i64::MAX);
                    ContentsOption {
                        item: sid.clone(),
                        name: item_def(reg, sid).map(def_name).unwrap_or_else(|| sid.clone()),
                        available: avail,
                        max_amount: avail.min(space),
                        detail: format!("{avail} on hand"),
                    }
                })
                .collect();
            (format!("Refill {part_name} with:"), options)
        }
        VehVerb::Siphon => (
            format!("Siphon {part_name} into:"),
            siphon_containers(reg, part, have),
        ),
        VehVerb::Unload => {
            let options = unload_yields(reg, def, part)
                .iter()
                .map(|(sid, n)| ContentsOption {
                    item: sid.clone(),
                    name: item_def(reg, sid).map(def_name).unwrap_or_else(|| sid.clone()),
                    available: *n,
                    max_amount: *n,
                    detail: format!("{n} aboard"),
                })
                .collect();
            (format!("Unload {part_name}:"), options)
        }
        _ => return None,
    };
    let cursor = if options.is_empty() {
        0
    } else {
        session.contents_cursor.min(options.len() - 1)
    };
    let amount = if session.mode == VehEditMode::ContentsAmount {
        let chosen = session
            .contents_item
            .as_ref()
            .and_then(|item| options.iter().find(|o| &o.item == item));
        chosen.map(|o| {
            (
                format!("How many charges of {}? (max {})", o.name, o.max_amount),
                session.amount_buffer.clone(),
                o.max_amount,
            )
        })
    } else {
        None
    };
    Some(ContentsView {
        verb,
        title,
        options,
        cursor,
        amount,
    })
}

/// Diagram glyph for a part: its variant's symbol
/// (broken set when broken), name-initial fallback only
/// for defs without variant data.
fn part_glyph(def: Option<&Def>, p: &VehiclePartState) -> char {
    if let Some(v) = def
        .and_then(|d| d.vpart.as_ref())
        .and_then(|info| info.variant(&p.variant))
    {
        return v.symbol(p.hp <= 0);
    }
    def.map(|d| def_name(d).chars().next().unwrap_or('?'))
        .unwrap_or('?')
}

/// Build the shape chooser view, or None outside
/// ShapeList / stale target.
pub fn build_shape(
    reg: &DefRegistry,
    vehicle: &VehicleState,
    session: &VehEditSession,
) -> Option<ShapeView> {
    if session.mode != VehEditMode::ShapeList {
        return None;
    }
    let idx = session.shape_part_index?;
    let part = vehicle.parts.get(idx)?;
    let def = reg.def_by_id(Kind::VehiclePart, part.vpart)?;
    let options = shape_options(def, &part.variant);
    if options.is_empty() {
        return None;
    }
    Some(ShapeView {
        part_index: idx,
        part_name: def_name(def),
        cursor: session.shape_cursor.min(options.len() - 1),
        options,
    })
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
    session: Option<&VehEditSession>,
) -> VehEditView {
    let (bounds_min, bounds_max) = diagram_bounds(vehicle);
    // Diagram cells: one per occupied mount column. The
    // displayed part approximates upstream
    // part_displayed_at (highest z_order wins; z_order is
    // not imported — declared): location priority
    // on_roof > center/engine_block > structure > under,
    // later store order wins ties.
    let loc_rank = |def: Option<&Def>| -> i32 {
        match def.and_then(|d| location_of(d)) {
            Some("on_roof") => 4,
            Some("center") | Some("engine_block") => 3,
            Some("structure") => 2,
            Some("under") => 0,
            _ => 1,
        }
    };
    let mut cells: Vec<DiagramCell> = Vec::new();
    let mut cell_rank: Vec<i32> = Vec::new();
    for p in &vehicle.parts {
        let xy = [p.mount[0], p.mount[1]];
        let def = reg.def_by_id(Kind::VehiclePart, p.vpart);
        let rank = loc_rank(def);
        if let Some(idx) = cells.iter().position(|c| c.mount_xy == xy) {
            cells[idx].part_count += 1;
            cells[idx].hp_frac = cells[idx].hp_frac.min(p.hp_frac());
            if rank < cell_rank[idx] {
                continue;
            }
            cell_rank[idx] = rank;
            let cell = &mut cells[idx];
            cell.glyph = part_glyph(def, p);
            cell.color = def.and_then(|d| d.color.clone());
            cell.broken = p.hp <= 0;
            cell.sprite_id = part_sprite_id(def, p);
            cell.part_name = def.map(def_name).unwrap_or_default();
            cell.part_id = def.map(|d| d.string_id.clone()).unwrap_or_default();
            continue;
        }
        cells.push(DiagramCell {
            mount_xy: xy,
            glyph: part_glyph(def, p),
            color: def.and_then(|d| d.color.clone()),
            broken: p.hp <= 0,
            hp_frac: p.hp_frac(),
            part_count: 1,
            is_cursor: xy == [cursor_mount[0], cursor_mount[1]],
            sprite_id: part_sprite_id(def, p),
            part_name: def.map(def_name).unwrap_or_default(),
            part_id: def.map(|d| d.string_id.clone()).unwrap_or_default(),
        });
        cell_rank.push(rank);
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
    // Overview sections (upstream calc_overview): engines,
    // tanks, batteries, reactors, turrets, seats — by
    // flag, store order within a section. Details are
    // bounded to sim contents (no power/crew models).
    let section_defs: [(&str, &str, fn(&Def) -> bool); 6] = [
        ("Engines", "Fuel     Use", |d| has_flag(d, "ENGINE")),
        ("Tanks", "Contents     Qty", |d| {
            has_flag(d, "FLUIDTANK")
                || (d.vpart.as_ref().is_some_and(|v| v.fuel_type.is_some())
                    && !has_flag(d, "ENGINE")
                    && !has_flag(d, "BATTERY")
                    && !has_flag(d, "TURRET"))
        }),
        ("Batteries", "Capacity  Status", |d| has_flag(d, "BATTERY")),
        ("Reactors", "Contents     Qty", |d| has_flag(d, "REACTOR")),
        ("Turrets", "Ammo     Qty", |d| has_flag(d, "TURRET")),
        ("Seats", "Who", |d| has_flag(d, "SEAT")),
    ];
    let mut sections: Vec<OverviewSection> = Vec::new();
    for (header, header_right, pred) in section_defs {
        let mut rows: Vec<OverviewRow> = Vec::new();
        for p in &vehicle.parts {
            let Some(def) = reg.def_by_id(Kind::VehiclePart, p.vpart) else {
                continue;
            };
            if !pred(def) {
                continue;
            }
            let detail = if header == "Engines" {
                let fuel = def
                    .vpart
                    .as_ref()
                    .and_then(|v| v.fuel_type.clone())
                    .unwrap_or_default();
                format!(
                    "{fuel}     {}",
                    if vehicle.engine_on { "Yes" } else { "No" }
                )
            } else if let Some(f) = &p.contents.fuel {
                format!("{}  {}", f.item, f.charges)
            } else if let Some(a) = &p.contents.ammo {
                format!("{}  {}", a.item, a.charges)
            } else if header == "Seats" {
                p.label.clone().unwrap_or_default()
            } else {
                String::new()
            };
            rows.push(OverviewRow {
                name: def_name(def),
                detail,
            });
        }
        if !rows.is_empty() {
            sections.push(OverviewSection {
                header: header.into(),
                header_right: header_right.into(),
                rows,
            });
        }
    }
    // Status band (upstream count_durability): total
    // damage / total durability percent.
    let (dmg, tot): (i64, i64) = vehicle.parts.iter().fold((0, 0), |(d, t), p| {
        (
            d + (p.durability - p.hp).max(0) as i64,
            t + p.durability.max(0) as i64,
        )
    });
    let pct = if tot > 0 { 100 * dmg / tot } else { 0 };
    let status_text = if pct < 5 {
        "like new"
    } else if pct < 33 {
        "dented"
    } else if pct < 66 {
        "battered"
    } else if pct < 100 {
        "wrecked"
    } else {
        "destroyed"
    }
    .to_string();
    let part_name = |p: &VehiclePartState| {
        reg.def_by_id(Kind::VehiclePart, p.vpart)
            .map(def_name)
            .unwrap_or_default()
    };
    let most_damaged = vehicle
        .parts
        .iter()
        .filter(|p| p.durability > 0 && p.hp < p.durability)
        .max_by_key(|p| (p.durability - p.hp) as i64 * 1000 / p.durability.max(1) as i64)
        .map(part_name);
    let needs_repair = vehicle
        .parts
        .iter()
        .filter(|p| {
            p.hp > 0
                && p.hp < p.durability
                && reg
                    .def_by_id(Kind::VehiclePart, p.vpart)
                    .is_some_and(|d| repair_requirement(d, p).is_ok())
        })
        .max_by_key(|p| (p.durability - p.hp) as i64 * 1000 / p.durability.max(1) as i64)
        .map(part_name);
    let overview = VehOverview {
        part_count: vehicle.parts.len(),
        broken_count: vehicle.parts.iter().filter(|p| p.hp <= 0).count(),
        engine_on: vehicle.engine_on,
        velocity: vehicle.velocity,
        cruise_velocity: vehicle.cruise_velocity,
        fuel_totals,
        cargo_stacks: vehicle.parts.iter().map(|p| p.contents.cargo.len()).sum(),
        sections,
        status_text,
        most_damaged,
        needs_repair,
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
            VehVerb::Crew => verdict(
                verb,
                CantDoReason::DeclaredDisabled,
                "crew arrives with the NPC programme".into(),
            ),
            VehVerb::Shape if moving => verdict(
                verb,
                CantDoReason::MovingVehicle,
                "vehicle is moving".into(),
            ),
            VehVerb::Shape => {
                // Upstream cant_do 'p': valid when a part is
                // at the cursor; the veh_shape part chooser
                // then disables <=1-variant parts with
                // "Only one shape". Selected-part targeting
                // (slice-2 precedent) folds both checks onto
                // the selected part — declared.
                match (sel_part, sel_def) {
                    (Some(p), Some(def)) => {
                        let opts = shape_options(def, &p.variant);
                        if opts.len() <= 1 {
                            verdict(
                                verb,
                                CantDoReason::InvalidTarget,
                                "Only one shape".into(),
                            )
                        } else {
                            let cur = opts
                                .iter()
                                .find(|o| o.current)
                                .map(|o| o.label.clone())
                                .unwrap_or_else(|| "Default".into());
                            verdict(
                                verb,
                                CantDoReason::CanDo,
                                format!("{} variants, current: {cur}", opts.len()),
                            )
                        }
                    }
                    _ => verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "no part here to change shape".into(),
                    ),
                }
            }
            _ if moving => verdict(
                verb,
                CantDoReason::MovingVehicle,
                "vehicle is moving".into(),
            ),
            VehVerb::Install => {
                // Exact slice-2 read: the candidate list
                // itself. CanDo = the list can open (any
                // candidate on hand, greyed rows included —
                // upstream opens the list and greys); detail
                // counts how many can actually install here.
                let candidates = install_candidates(
                    reg,
                    vehicle,
                    cursor_mount,
                    skills,
                    have,
                    qualities,
                    "",
                );
                if candidates.is_empty() {
                    verdict(
                        verb,
                        CantDoReason::InvalidTarget,
                        "no installable part item on hand".into(),
                    )
                } else {
                    let ok = candidates
                        .iter()
                        .filter(|c| c.reason == CantDoReason::CanDo)
                        .count();
                    verdict(
                        verb,
                        CantDoReason::CanDo,
                        format!("{ok} of {} candidate(s) installable here", candidates.len()),
                    )
                }
            }
            VehVerb::Mend => verdict(
                // Upstream mend is faults-only (cant_do 'm':
                // any part with faults); the sim has no fault
                // model, so the honest verdict is upstream's
                // own refusal — declared, never faked as a
                // damage repair.
                verb,
                CantDoReason::InvalidTarget,
                "No faulty parts require mending. (faults not modelled)".into(),
            ),
            VehVerb::Repair => match (sel_part, sel_def) {
                (Some(p), Some(def)) => match repair_requirement(def, p) {
                    Err(msg) => verdict(verb, CantDoReason::InvalidTarget, msg),
                    Ok(req) => {
                        let extra: Vec<(String, i64)> = if p.hp <= 0 {
                            def.vpart
                                .as_ref()
                                .and_then(|v| v.item.clone())
                                .map(|i| vec![(i, 1)])
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        match allocate_requirement(
                            req.as_ref(),
                            skills,
                            have,
                            qualities,
                            &extra,
                        ) {
                            Err((reason, detail)) => verdict(verb, reason, detail),
                            Ok(_) => verdict(verb, CantDoReason::CanDo, String::new()),
                        }
                    }
                },
                _ => verdict(
                    verb,
                    CantDoReason::InvalidTarget,
                    "no part at cursor".into(),
                ),
            },
            VehVerb::Refill | VehVerb::Siphon | VehVerb::Unload => {
                let (reason, detail) = contents_verdict(
                    reg,
                    vehicle,
                    at_cursor.get(selected).copied(),
                    verb,
                    have,
                    qualities,
                );
                verdict(verb, reason, detail)
            }
            VehVerb::Remove => match sel_part {
                None => verdict(
                    verb,
                    CantDoReason::InvalidTarget,
                    "no part at cursor".into(),
                ),
                Some(_) => {
                    let idx = at_cursor[selected];
                    // Upstream order: lack tools before
                    // not-free before lack skill (cant_do
                    // tail); contents refusal is invalid
                    // target and reads first.
                    match remove_refusal(reg, vehicle, idx) {
                        Some((CantDoReason::InvalidTarget, detail)) => {
                            verdict(verb, CantDoReason::InvalidTarget, detail)
                        }
                        refusal => match requirement_refusal(
                            sel_reqs.and_then(|r| r.removal.as_ref()),
                            skills,
                            have,
                            qualities,
                        ) {
                            Some((CantDoReason::LackTools, detail)) => {
                                verdict(verb, CantDoReason::LackTools, detail)
                            }
                            _ if refusal.is_some() => {
                                let (reason, detail) = refusal.unwrap();
                                verdict(verb, reason, detail)
                            }
                            Some((reason, detail)) => verdict(verb, reason, detail),
                            None => verdict(verb, CantDoReason::CanDo, String::new()),
                        },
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

    let mode = session.map(|s| s.mode).unwrap_or(VehEditMode::Browse);
    let install_tab = session
        .map(|s| s.install_tab.min(INSTALL_TABS.len() - 1))
        .unwrap_or(0);
    let install_candidates = if mode == VehEditMode::InstallList {
        // Upstream do_install tabs: `_all` shows every
        // candidate, a category tab filters by category,
        // `_filter` applies the text filter. The text
        // filter is inert outside the filter tab.
        let tab_id = INSTALL_TABS[install_tab].0;
        let text_filter = if tab_id == "_filter" {
            session.map(|s| s.install_filter.as_str()).unwrap_or("")
        } else {
            ""
        };
        let mut cands = install_candidates(
            reg,
            vehicle,
            cursor_mount,
            skills,
            have,
            qualities,
            text_filter,
        );
        if tab_id != "_all" && tab_id != "_filter" {
            cands.retain(|c| c.categories.iter().any(|cat| cat == tab_id));
        }
        cands
    } else {
        Vec::new()
    };
    let install_all = if mode == VehEditMode::InstallList {
        self::install_candidates(
            reg,
            vehicle,
            cursor_mount,
            skills,
            have,
            qualities,
            session.map(|s| s.install_filter.as_str()).unwrap_or(""),
        )
    } else {
        Vec::new()
    };
    let confirm = if mode == VehEditMode::Confirm {
        session.and_then(|s| s.pending.as_ref()).and_then(|p| {
            build_confirm(reg, vehicle, cursor_mount, p, skills, have, qualities, moving)
        })
    } else {
        None
    };
    let text_prompt = if mode == VehEditMode::TextEntry {
        session.map(|s| {
            let title = match s.text_verb {
                Some(VehVerb::Label) => "New label:".to_string(),
                _ => "Enter new vehicle name:".to_string(),
            };
            (title, s.text_buffer.clone())
        })
    } else {
        None
    };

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
        mode,
        install_cursor: session
            .map(|s| {
                if install_candidates.is_empty() {
                    0
                } else {
                    s.install_cursor.min(install_candidates.len() - 1)
                }
            })
            .unwrap_or(0),
        install_filter: session
            .map(|s| s.install_filter.clone())
            .unwrap_or_default(),
        install_candidates,
        install_all,
        confirm,
        text_prompt,
        contents: session.and_then(|s| build_contents(reg, vehicle, s, have)),
        shape: session.and_then(|s| build_shape(reg, vehicle, s)),
        install_tab,
        install_filter_editing: session
            .map(|s| s.install_filter_editing)
            .unwrap_or(false),
        overview_scroll: session.map(|s| s.overview_scroll).unwrap_or(0),
        desc_scroll: session.map(|s| s.desc_scroll).unwrap_or(0),
        fuel_scroll: session.map(|s| s.fuel_scroll).unwrap_or(0),
        msg_scroll: session.map(|s| s.msg_scroll).unwrap_or(0),
    }
}
