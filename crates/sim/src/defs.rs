//! Def registry (slice S1): the sim's TileDefs table, loaded from
//! the S1a importer's generated table
//! (`tools/sim-defs/generated/defs.json`, 14,262 defs at the pinned
//! commit) and indexed both ways — `(kind, string_id) -> def` and
//! `(kind, id) -> def`.
//!
//! Wire ids are PER-KIND (the real adapter emits each kind's own
//! game int ids, which collide across kinds; context is the tile
//! field). The importer assigns them deterministically as sorted
//! 1..N within a kind; 0 always means "none".
//!
//! Path resolution for the defs file, in order:
//! 1. an explicit path (server `--defs`, or [`DefRegistry::load`]),
//! 2. the `CDDA_SIM_DEFS` environment variable,
//! 3. `tools/sim-defs/generated/defs.json` relative to the current
//!    working directory.
//! There is deliberately NO exe-relative guessing: if none of the
//! above finds a file, the error names everything that was tried.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use proto::{TileDefT, TileDefsT, TileKind, PROTOCOL_VERSION};
use serde::Deserialize;

/// Def kinds, matching the importer's `kind` ints and the schema's
/// `TileKind` enum order (schema/cdda_ipc.fbs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Terrain = 0,
    Furniture = 1,
    Trap = 2,
    Field = 3,
    Monster = 4,
    Item = 5,
    VehiclePart = 6,
}

impl Kind {
    pub fn from_int(n: i64) -> Option<Kind> {
        Some(match n {
            0 => Kind::Terrain,
            1 => Kind::Furniture,
            2 => Kind::Trap,
            3 => Kind::Field,
            4 => Kind::Monster,
            5 => Kind::Item,
            6 => Kind::VehiclePart,
            _ => return None,
        })
    }

    pub fn to_tile_kind(self) -> TileKind {
        match self {
            Kind::Terrain => TileKind::Terrain,
            Kind::Furniture => TileKind::Furniture,
            Kind::Trap => TileKind::Trap,
            Kind::Field => TileKind::Field,
            Kind::Monster => TileKind::Monster,
            Kind::Item => TileKind::Item,
            Kind::VehiclePart => TileKind::VehiclePart,
        }
    }
}

/// One def, as stored in the generated table (S1a). Mirrors the
/// wire `TileDef` field for field.
#[derive(Debug, Clone, Deserialize)]
pub struct Def {
    pub id: u32,
    pub string_id: String,
    #[serde(default)]
    pub name: String,
    pub kind: i64,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub hot_flags: u64,
    /// CDDA movement cost: terrain `move_cost` (0 = impassable),
    /// furniture `move_cost_mod` (negative = impassable). Present
    /// only for terrain/furniture in the generated table.
    /// Sim-internal — TileDef has no such field on the wire; the
    /// passability rule (rules.rs) mirrors the game's
    /// `map::move_cost_ter_furn`.
    #[serde(default)]
    pub move_cost: Option<i32>,
    /// Monster hit points (S5): the def's `hp` from the game
    /// JSON, extracted by the importer like `move_cost`.
    /// Sim-internal — not on the wire. `None` for non-monsters
    /// (and for any monster whose JSON carries no `hp`; the
    /// 0.I-1 table has none — all 1,123 monsters carry one).
    #[serde(default)]
    pub hp: Option<i32>,
    /// Monster melee dice (S5): `melee_dice` × d`melee_dice_sides`
    /// + `melee_bonus` (the summed flat `melee_damage` amounts).
    /// Sim-internal; 0 for non-monsters.
    #[serde(default)]
    pub melee_dice: i32,
    #[serde(default)]
    pub melee_dice_sides: i32,
    #[serde(default)]
    pub melee_bonus: i32,
    #[serde(default)]
    pub connect_groups: Vec<u16>,
    #[serde(default)]
    pub connects_to_groups: Vec<u16>,
    #[serde(default)]
    pub rotate_to_groups: Vec<u16>,
    pub open_result: Option<String>,
    pub close_result: Option<String>,
    pub bash_result: Option<String>,
    pub looks_like: Option<String>,
    pub roof_result: Option<String>,
    /// The def's CDDA colour NAME (Lane J), as extracted by the
    /// importer from the game data (`color` field, looks_like
    /// inheritance applied importer-side). `None` = the def
    /// carries no colour; the engine falls back to its hash
    /// palette for such defs. An older defs.json without the
    /// key deserialises as all-None (serde default).
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default = "minus_one")]
    pub fg_ref: i32,
    #[serde(default = "minus_one")]
    pub bg_ref: i32,
    /// Parity P1 (map §4.2): the def's prose `description`
    /// from the game JSON (items, terrain, furniture,
    /// monsters — any kind that carries one). Sim-internal,
    /// not on the wire. `None` when the JSON has none or in
    /// an older defs.json without the key.
    #[serde(default)]
    pub description: Option<String>,
    /// Furniture/terrain concealment input (`coverage` in
    /// the JSON). Sim-internal; terrain/furniture only.
    #[serde(default)]
    pub coverage: Option<i32>,
    /// The def's CDDA examine action name (`examine_action`;
    /// the object form is reduced importer-side to its
    /// `type`). Presence is what converts examine from
    /// "describes anything" to CDDA's target set (map E1/E2).
    #[serde(default)]
    pub examine_action: Option<String>,
    /// Deconstruct yield item ids (display data; no rules).
    #[serde(default)]
    pub deconstruct_items: Vec<String>,
    /// Bash yield item ids (display data; no rules).
    #[serde(default)]
    pub bash_items: Vec<String>,
    /// The P1 item-data summary (map §4.2), present only on
    /// item defs whose JSON carries any of it. Sim-internal.
    #[serde(default)]
    pub item: Option<ItemInfo>,
    /// The vehicle-editing slice-0 block (plan 2026-12-14
    /// §2.5), present on every VehiclePart def. Sim-internal —
    /// TileDef has no such fields on the wire. `None` for
    /// other kinds and in a pre-slice-0 defs.json.
    #[serde(default)]
    pub vpart: Option<VPartInfo>,
    /// Def light emission (live emitters, 2026-12-26):
    /// terrain/furniture `light_emitted` on the game's scale
    /// (sun peaks 125). 0 = emits nothing — f_street_light /
    /// f_floor_lamp correctly carry none (dead without
    /// electricity). Sim-internal, not on the wire.
    #[serde(default)]
    pub light_emitted: f32,
    /// Field-type `light_emitted` per intensity level
    /// (index = intensity-1). Empty for non-fields.
    #[serde(default)]
    pub light_emitted_levels: Vec<f32>,
}

/// One install/removal/repair requirement of a vehicle part
/// (vehicle-editing slice 0), in exactly the recipe
/// requirement shape: the importer folds the JSON `using`
/// bundles through the same expansion recipes use, so one
/// requirement evaluator serves crafting and vehicle editing.
/// `components`/`tools` are alternative groups (a list of
/// groups, each a list of (item id, count) alternatives; a
/// negative tool count is the game's "tool with charges"
/// convention, carried verbatim from the expansion).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct VPartRequirement {
    /// (skill id, level) pairs, e.g. ("mechanics", 3).
    #[serde(default)]
    pub skills: Vec<(String, i32)>,
    /// The verb's duration in seconds (JSON `"60 m"` -> 3600).
    #[serde(default)]
    pub time_seconds: Option<i64>,
    #[serde(default)]
    pub components: Vec<Vec<(String, i64)>>,
    #[serde(default)]
    pub tools: Vec<Vec<(String, i64)>>,
    /// (quality id, level) pairs, e.g. ("WRENCH", 2).
    #[serde(default)]
    pub qualities: Vec<(String, i32)>,
}

/// A vehicle part's install/removal/repair requirements.
/// Each verb is present only when the JSON defines it
/// (turret_generic, hence every synthesized turret, has
/// install/removal but no repair).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct VPartRequirements {
    #[serde(default)]
    pub install: Option<VPartRequirement>,
    #[serde(default)]
    pub removal: Option<VPartRequirement>,
    #[serde(default)]
    pub repair: Option<VPartRequirement>,
}

/// One `breaks_into` yield of a destroyed/removed-broken
/// part: an item (or an item-group id in `group` — the
/// bare-string JSON form) with count/charges ranges split
/// into min/max (the armor encumbrance precedent), an
/// optional probability percent, container item, and damage
/// range. Only the fields the JSON carries are present.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BreaksInto {
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub count_min: Option<i64>,
    #[serde(default)]
    pub count_max: Option<i64>,
    #[serde(default)]
    pub charges_min: Option<i64>,
    #[serde(default)]
    pub charges_max: Option<i64>,
    #[serde(default)]
    pub prob: Option<i32>,
    #[serde(default)]
    pub container_item: Option<String>,
    #[serde(default)]
    pub damage_min: Option<i64>,
    #[serde(default)]
    pub damage_max: Option<i64>,
}

/// The vehicle-editing slice-0 summary (plan 2026-12-14
/// §2.5): the editing data extracted importer-side from the
/// resolved vehicle_part JSON. Every field is optional — a
/// part carries only what its JSON defines — except
/// `abstract_`, which is always false on an emitted def
/// (abstract entries are copy-from parents, never emitted;
/// the flag is explicit so slice 1 need not guess).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct VPartInfo {
    #[serde(default, rename = "abstract")]
    pub abstract_: bool,
    /// The inventory item that installs as this part.
    #[serde(default)]
    pub item: Option<String>,
    /// Full part HP (the denominator slice 1's real-HP model
    /// derives the wire `hp_frac` from).
    #[serde(default)]
    pub durability: Option<i32>,
    /// Mount slot: "under", "center", "on_roof", "structure",
    /// "engine_block", ... Absent on parts with no slot.
    #[serde(default)]
    pub location: Option<String>,
    /// Install-menu categories ("movement", "hull", ...).
    #[serde(default)]
    pub categories: Vec<String>,
    /// Fuel the part burns/stores ("gasoline", "battery",
    /// ...), when it has one.
    #[serde(default)]
    pub fuel_type: Option<String>,
    /// Accepted fuel item ids, when the JSON lists them
    /// (multi-fuel engines).
    #[serde(default)]
    pub fuel_options: Vec<String>,
    /// Cargo capacity in millilitres (JSON `size`).
    #[serde(default)]
    pub size_ml: Option<i64>,
    #[serde(default)]
    pub breaks_into: Vec<BreaksInto>,
    #[serde(default)]
    pub requirements: Option<VPartRequirements>,
    /// Shape slice: cosmetic variants (veh_type.cpp
    /// vpart_variant), finalize-generated set sorted by id
    /// (upstream std::map order). Every part has >= 1.
    #[serde(default)]
    pub variants: Vec<VPartVariant>,
    /// Upstream variant_default: first loaded variant id.
    #[serde(default)]
    pub variant_default: String,
}

/// One cosmetic variant of a vehicle part (upstream
/// vpart_variant): id + label ("" = Default in menus),
/// 1-or-8-char symbol strings per facing dir8, broken set
/// likewise.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct VPartVariant {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub symbols: String,
    #[serde(default)]
    pub symbols_broken: String,
}

impl VPartVariant {
    /// Menu label: upstream uilist shows "Default" for the
    /// empty label (do_change_shape_menu).
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            "Default"
        } else {
            &self.label
        }
    }
    /// Diagram symbol at 0 degrees (veh_interact display
    /// uses get_symbol_curses(0_degrees, broken)): dir8 0,
    /// a 1-char string fills all facings.
    pub fn symbol(&self, broken: bool) -> char {
        let s = if broken {
            &self.symbols_broken
        } else {
            &self.symbols
        };
        s.chars().next().unwrap_or('?')
    }
}

impl VPartInfo {
    pub fn variant(&self, id: &str) -> Option<&VPartVariant> {
        self.variants.iter().find(|v| v.id == id)
    }
}

/// One armor portion of an item (P1): body parts covered,
/// coverage %, encumbrance range, material thickness.
#[derive(Debug, Clone, Deserialize)]
pub struct ArmorPortion {
    #[serde(default)]
    pub covers: Vec<String>,
    #[serde(default)]
    pub coverage: Option<i32>,
    #[serde(default)]
    pub encumbrance_min: Option<i32>,
    #[serde(default)]
    pub encumbrance_max: Option<i32>,
    #[serde(default)]
    pub material_thickness: Option<f32>,
    /// Slice 2b: portion layer override (`layers` in the
    /// JSON); empty = the item's layers apply.
    #[serde(default)]
    pub layers: Vec<String>,
    /// Slice 2b: portion material override as
    /// (material id, covered_by_mat %, thickness) triples;
    /// empty = the item's materials at the portion
    /// thickness (item_factory.cpp's populate rule).
    #[serde(default)]
    pub materials: Vec<(String, f32, Option<f32>)>,
}

/// The `repair_item` use-action parameters (slice 2b;
/// 0.I-1 iuse_actor.cpp `repair_item_actor::load`): the
/// materials this tool can repair, the skill it rolls, the
/// component cost scaling, tool quality bonus, per-attempt
/// move cost, and the ITEM_ACTIONS id (`repair_fabric` /
/// `repair_metal`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RepairInfo {
    #[serde(default)]
    pub materials: Vec<String>,
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub cost_scaling: Option<f32>,
    #[serde(default)]
    pub tool_quality: Option<i32>,
    #[serde(default)]
    pub move_cost: Option<i32>,
    #[serde(default)]
    pub item_action_type: Option<String>,
}

/// One entry of the slice-2b material table: the resolved
/// `material` JSON (data/json/materials.json) fields
/// durability/repair/protection read. Every field beyond
/// `id` is optional — a material carries only what its
/// JSON defines.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MaterialDef {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Component item repairs of this material consume
    /// (`repaired_with`, e.g. cotton -> cotton_patchwork).
    #[serde(default)]
    pub repaired_with: Option<String>,
    #[serde(default)]
    pub repair_difficulty: Option<i32>,
    /// Resistance per damage type id ("bash", "cut",
    /// "acid", "heat", "bullet", ...).
    #[serde(default)]
    pub resist: std::collections::BTreeMap<String, f32>,
    /// Condition adjectives for damage levels 2..=5
    /// (material.cpp `dmg_adj`; level <= 1 is unnamed).
    #[serde(default)]
    pub dmg_adj: Vec<String>,
    #[serde(default)]
    pub chip_resist: Option<i32>,
}


/// The `heal` use-action parameters (slice 6; 0.I-1
/// iuse_actor.cpp `heal_actor::load`): instant limb/head/
/// torso power, bandages/disinfectant power, bleed levels
/// removed, bite/infect cure chances, move cost. Only
/// present fields ride; the loader's derived defaults
/// (head 0.8x limb, torso 1.5x limb, scalings 0.25x
/// power) are applied by the heal dispatcher, not baked
/// in here.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct HealInfo {
    #[serde(default)]
    pub limb_power: Option<f32>,
    #[serde(default)]
    pub head_power: Option<f32>,
    #[serde(default)]
    pub torso_power: Option<f32>,
    #[serde(default)]
    pub bandages_power: Option<f32>,
    #[serde(default)]
    pub disinfectant_power: Option<f32>,
    #[serde(default)]
    pub bleed: Option<i32>,
    #[serde(default)]
    pub bite: Option<f32>,
    #[serde(default)]
    pub infect: Option<f32>,
    #[serde(default)]
    pub move_cost: Option<i32>,
}

/// One entry of the slice-6 bionic table: the resolved
/// `bionic` JSON (data/json/bionics.json) fields the
/// Bionics screen + activation dispatcher read (0.I-1
/// bionics.cpp `bionic_data::load`). Costs/capacity are
/// joules (importer-converted from the JSON energy
/// strings); charge_time is seconds.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BionicDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub act_cost_j: Option<i64>,
    #[serde(default)]
    pub deact_cost_j: Option<i64>,
    /// JSON `react_cost` (power_over_time).
    #[serde(default)]
    pub react_cost_j: Option<i64>,
    #[serde(default)]
    pub trigger_cost_j: Option<i64>,
    #[serde(default)]
    pub capacity_j: Option<i64>,
    #[serde(default)]
    pub charge_time_s: Option<i64>,
    #[serde(default)]
    pub fuel_options: Vec<String>,
    #[serde(default)]
    pub fuel_efficiency: Option<f32>,
    #[serde(default)]
    pub is_remote_fueled: bool,
    #[serde(default)]
    pub activated_on_install: bool,
    #[serde(default)]
    pub occupied_bodyparts: Vec<(String, i32)>,
    #[serde(default)]
    pub encumbrance: Vec<(String, i32)>,
}

impl BionicDef {
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
    /// CDDA `bionic_data::activated` (bionics.cpp load):
    /// toggled, gun, act cost, spell, or charge time.
    /// (spell_on_activate is not imported; no 0.I-1 bionic
    /// sets it — declared in the slice-6 report.)
    pub fn activatable(&self) -> bool {
        self.has_flag("BIONIC_TOGGLED")
            || self.has_flag("BIONIC_GUN")
            || self.act_cost_j.unwrap_or(0) > 0
            || self.charge_time_s.unwrap_or(0) > 0
    }
    pub fn toggled(&self) -> bool {
        self.has_flag("BIONIC_TOGGLED")
    }
    /// Fueled = burns a fuel (fuel_options or remote).
    pub fn fueled(&self) -> bool {
        !self.fuel_options.is_empty() || self.is_remote_fueled
    }
}

/// One entry of the slice-6 mutation table: the resolved
/// `mutation` JSON (data/json/mutations/*.json). CDDA
/// traits ARE mutation defs (mutation_data.cpp
/// `mutation_branch::load`); `starting_trait` marks the
/// chargen subset, `active` the activatable subset.
/// Loader defaults (player_display/valid/purifiable
/// true) are materialised importer-side as explicit
/// false only.
#[derive(Debug, Clone, Deserialize)]
pub struct MutationDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub points: Option<i32>,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub starts_active: bool,
    #[serde(default)]
    pub cost: Option<i32>,
    /// JSON `kcal`: activation drains stored calories.
    #[serde(default)]
    pub kcal: bool,
    #[serde(default)]
    pub thirst: bool,
    #[serde(default)]
    pub sleepiness: bool,
    #[serde(default)]
    pub mana: bool,
    #[serde(default)]
    pub cooldown_s: Option<i64>,
    #[serde(default = "default_true")]
    pub player_display: bool,
    #[serde(default)]
    pub starting_trait: bool,
    #[serde(default = "default_true")]
    pub valid: bool,
    #[serde(default = "default_true")]
    pub purifiable: bool,
    #[serde(default)]
    pub category: Vec<String>,
    #[serde(default)]
    pub activation_msg: Option<String>,
}

/// One entry of the slice-7 construction table: a resolved
/// `construction` JSON entry (data/json/construction/*.json)
/// in SOURCE order — stage order within a group is a
/// load-order semantic (construction.cpp). Requirement
/// groups carry LIST refs spliced and `using` bundles
/// folded importer-side, exactly as recipes; qualities are
/// alternative groups (any one alternative in a group
/// satisfies it — requirements.cpp load_obj_list).
#[derive(Debug, Clone, Deserialize)]
pub struct ConstructionDef {
    pub id: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub category: String,
    /// [[skill, level], ...]; the legacy skill+difficulty
    /// form folds to one pair importer-side
    /// (load_construction).
    #[serde(default)]
    pub required_skills: Vec<(String, i32)>,
    #[serde(default)]
    pub time_seconds: Option<i64>,
    #[serde(default)]
    pub components: Vec<Vec<(String, i64)>>,
    #[serde(default)]
    pub tools: Vec<Vec<(String, i64)>>,
    #[serde(default)]
    pub qualities: Vec<Vec<(String, i32)>>,
    #[serde(default)]
    pub pre_terrain: Vec<String>,
    /// [[flag, force_terrain], ...] (load_construction).
    #[serde(default)]
    pub pre_flags: Vec<(String, bool)>,
    #[serde(default)]
    pub pre_special: Vec<String>,
    #[serde(default)]
    pub post_special: Vec<String>,
    #[serde(default)]
    pub post_terrain: Option<String>,
    #[serde(default)]
    pub pre_note: Option<String>,
    #[serde(default = "default_true")]
    pub on_display: bool,
    #[serde(default)]
    pub dark_craftable: bool,
    #[serde(default)]
    pub strict: bool,
}

impl ConstructionDef {
    /// CDDA infers the layer from the `f_` prefix
    /// (load_construction: pre_is_furniture /
    /// post_is_furniture).
    pub fn pre_is_furniture(&self) -> bool {
        self.pre_terrain
            .first()
            .is_some_and(|t| t.starts_with("f_"))
    }
    pub fn post_is_furniture(&self) -> bool {
        self.post_terrain
            .as_deref()
            .is_some_and(|t| t.starts_with("f_"))
    }
}

/// One `construction_group` entry: the menu lists groups,
/// each holding its stage constructions.
#[derive(Debug, Clone, Deserialize)]
pub struct ConstructionGroupDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// One `construction_category` entry, in file order
/// (ALL first, FILTER last) — the menu's tab order.
#[derive(Debug, Clone, Deserialize)]
pub struct ConstructionCategoryDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// One entry of the slice-7 zone-type table: a resolved
/// `LOOT_ZONE` JSON entry (data/json/loot_zones.json +
/// zones.json; clzones.cpp zone_type::load).
#[derive(Debug, Clone, Deserialize)]
pub struct ZoneTypeDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub display_field: Option<String>,
    #[serde(default)]
    pub can_be_personal: bool,
    #[serde(default)]
    pub hidden: bool,
}

/// One profession starting-item row (slice 10), flattened
/// importer-side from the item-group entries: `count` is the
/// JSON count, else charges (ammo/magazines), else 1;
/// `auto_wield` / `no_auto_equip` are the custom-flags
/// newcharacter.cpp `add_profession_items` reads.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProfessionItem {
    pub item: String,
    #[serde(default = "one_u16")]
    pub count: u16,
    #[serde(default)]
    pub auto_wield: bool,
    #[serde(default)]
    pub no_auto_equip: bool,
}

fn one_u16() -> u16 {
    1
}

/// One entry of the slice-10 profession table: resolved
/// `profession` JSON (professions.json + hobbies.json;
/// `hobby` = subtype "hobby", the BACKGROUND tab).
/// `items_both/male/female` are the outfit sets
/// (profession.cpp load); distribution item groups yielded
/// their first entry importer-side (declared bounded form).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProfessionDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_male: Option<String>,
    #[serde(default)]
    pub name_female: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub points: Option<i32>,
    #[serde(default)]
    pub hobby: bool,
    #[serde(default)]
    pub skills: Vec<(String, i32)>,
    /// Locked traits granted by the profession/hobby.
    #[serde(default)]
    pub traits: Vec<String>,
    #[serde(default)]
    pub proficiencies: Vec<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    /// Meta-progression achievement gate id, when present.
    #[serde(default)]
    pub requirement: Option<String>,
    #[serde(default)]
    pub items_both: Vec<ProfessionItem>,
    #[serde(default)]
    pub items_male: Vec<ProfessionItem>,
    #[serde(default)]
    pub items_female: Vec<ProfessionItem>,
}

impl ProfessionDef {
    pub fn point_cost(&self) -> i32 {
        self.points.unwrap_or(0)
    }
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
    /// CDDA gender_appropriate_name.
    pub fn display_name(&self, male: bool) -> &str {
        if male {
            self.name_male.as_deref().unwrap_or(&self.name)
        } else {
            self.name_female.as_deref().unwrap_or(&self.name)
        }
    }
    /// Starting items for an outfit (both + male/female set).
    pub fn items_for(&self, male_outfit: bool) -> Vec<&ProfessionItem> {
        let mut out: Vec<&ProfessionItem> = self.items_both.iter().collect();
        out.extend(if male_outfit { &self.items_male } else { &self.items_female });
        out
    }
}

/// One entry of the slice-10 skill table (skills.json), in
/// sort_rank order -- the chargen SKILLS tab order.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SkillDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub display_category: Option<String>,
    #[serde(default)]
    pub sort_rank: Option<i32>,
}

/// A scenario calendar date (scenario.cpp start_of_*):
/// hour/day/season/year, each optional in the JSON.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ScenarioDate {
    #[serde(default)]
    pub hour: Option<i32>,
    #[serde(default)]
    pub day: Option<i32>,
    #[serde(default)]
    pub season: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
}

/// One entry of the slice-10 scenario table
/// (scenarios.json). `professions` restricts the permitted
/// professions when non-empty (scenario.cpp
/// permitted_professions); `forced_traits` are locked on.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ScenarioDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub points: Option<i32>,
    #[serde(default)]
    pub start_name: Option<String>,
    #[serde(default)]
    pub allowed_locs: Vec<String>,
    #[serde(default)]
    pub professions: Vec<String>,
    #[serde(default)]
    pub add_professions: Vec<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub forced_traits: Vec<String>,
    #[serde(default)]
    pub traits: Vec<String>,
    #[serde(default)]
    pub forbidden_traits: Vec<String>,
    #[serde(default)]
    pub requirement: Option<String>,
    #[serde(default)]
    pub start_of_cataclysm: Option<ScenarioDate>,
    #[serde(default)]
    pub start_of_game: Option<ScenarioDate>,
}

impl ScenarioDef {
    pub fn point_cost(&self) -> i32 {
        self.points.unwrap_or(0)
    }
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
}

/// One start-location def (slice 10): the CHOOSE_LOCATION
/// list entry name for a scenario's allowed_locs.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct StartLocationDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

fn default_true() -> bool {
    true
}

/// Comestible summary (P1), read importer-side from the item
/// root fields 0.I-1 uses (`calories`, `quench`, `healthy`,
/// `fun`, `comestible_type`, `spoils_in`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ComestibleInfo {
    #[serde(default)]
    pub calories: Option<i32>,
    #[serde(default)]
    pub quench: Option<i32>,
    #[serde(default)]
    pub healthy: Option<i32>,
    #[serde(default)]
    pub fun: Option<i32>,
    #[serde(default)]
    pub comestible_type: Option<String>,
    #[serde(default)]
    pub spoils_in_seconds: Option<i64>,
}

/// Book summary (P1), from the item root fields 0.I-1 uses
/// (`read_skill`, `max_level`, `required_level`,
/// `intelligence`, `chapters`, `time`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BookInfo {
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub max_level: Option<i32>,
    #[serde(default)]
    pub required_level: Option<i32>,
    #[serde(default)]
    pub intelligence: Option<i32>,
    #[serde(default)]
    pub chapters: Option<i32>,
    #[serde(default)]
    pub time_seconds: Option<i64>,
}

/// Tool summary (P1): charge economy from the item root
/// (`charges_per_use`, `max_charges`); both absent on
/// unpowered tools.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ToolInfo {
    #[serde(default)]
    pub charges_per_use: Option<i64>,
    #[serde(default)]
    pub max_charges: Option<i64>,
}

/// Gun summary (P1): accepted ammo types, gun skill, reload
/// moves — all root fields in 0.I-1.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GunInfo {
    #[serde(default)]
    pub ammo: Vec<String>,
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub reload_moves: Option<i32>,
}

/// Ammo summary (P1): the ammo type and default stack count.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AmmoInfo {
    #[serde(default)]
    pub ammo_type: Option<String>,
    #[serde(default)]
    pub count: Option<i64>,
}

/// The P1 item-data summary (map §4.2): the fields CDDA's
/// inventory/crafting panes display, extracted importer-side
/// from the resolved item JSON. Quantities are base units:
/// grams, millilitres, millimetres, cents. Every field is
/// optional — an item carries only what its JSON defines.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ItemInfo {
    #[serde(default)]
    pub weight_g: Option<u64>,
    #[serde(default)]
    pub volume_ml: Option<u64>,
    #[serde(default)]
    pub length_mm: Option<u64>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub materials: Vec<String>,
    #[serde(default)]
    pub price_cents: Option<i64>,
    #[serde(default)]
    pub charges: Option<i64>,
    #[serde(default)]
    pub count: Option<i64>,
    #[serde(default)]
    pub ammo_type: Option<String>,
    /// (quality id, level) pairs, e.g. ("HAMMER", 3).
    #[serde(default)]
    pub qualities: Vec<(String, i32)>,
    /// Use-action names (the string form, or an action
    /// object's `type`).
    #[serde(default)]
    pub use_actions: Vec<String>,
    /// Transform use-action target item id (flashlight ->
    /// flashlight_on). The transform is CDDA's on/off model
    /// for held lights; `None` = no transform action.
    #[serde(default)]
    pub transform_target: Option<String>,
    #[serde(default)]
    pub armor: Vec<ArmorPortion>,
    /// Slice 2b: clothing warmth (root `warmth`).
    #[serde(default)]
    pub warmth: Option<i32>,
    /// Slice 2b: the item's own flags (NO_REPAIR,
    /// UNBREAKABLE, FRAGILE, STURDY, VARSIZE, FIT, layer
    /// flags, ...). The def row's `flags` carries
    /// ter/furn/vpart flags only, so item flags ride here.
    #[serde(default)]
    pub flags: Vec<String>,
    /// Slice 2b: derived armor layers (importer-side,
    /// item_factory.cpp's flag mapping + portion layers;
    /// empty for non-armor).
    #[serde(default)]
    pub layers: Vec<String>,
    /// Slice 2b: repair-tool parameters when the item
    /// carries a `repair_item` use action.
    #[serde(default)]
    pub repair: Option<RepairInfo>,
    /// Slice 6: heal use-action parameters when the item
    /// carries a `heal` action (bandages, disinfectant).
    #[serde(default)]
    pub heal: Option<HealInfo>,
    /// Slice 3: the item's pockets (resolved `pocket_data`,
    /// item_pocket.cpp `pocket_data::load`). Empty when the
    /// def carries none / pre-slice-3 defs.json.
    #[serde(default)]
    pub pockets: Vec<PocketInfo>,
    #[serde(default)]
    pub comestible: Option<ComestibleInfo>,
    #[serde(default)]
    pub book: Option<BookInfo>,
    #[serde(default)]
    pub tool: Option<ToolInfo>,
    #[serde(default)]
    pub gun: Option<GunInfo>,
    #[serde(default)]
    pub ammo: Option<AmmoInfo>,
}

/// One pocket of an item def (slice 3): CDDA
/// `pocket_data` reduced to the fields container/volume
/// rules read. Quantities are base units (ml / g / mm).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PocketInfo {
    #[serde(default = "default_pocket_type")]
    pub pocket_type: String,
    #[serde(default)]
    pub max_contains_volume_ml: Option<u64>,
    #[serde(default)]
    pub max_contains_weight_g: Option<u64>,
    #[serde(default)]
    pub max_item_length_mm: Option<u64>,
    #[serde(default)]
    pub holster: bool,
}

fn default_pocket_type() -> String {
    "CONTAINER".to_string()
}

impl ItemInfo {
    /// Total CONTAINER pocket volume capacity in ml — CDDA
    /// `item::get_total_capacity` over CONTAINER pockets
    /// (item_contents.cpp `total_container_capacity`;
    /// bounded: holster-full / restricted-pocket special
    /// cases are not modelled, every CONTAINER pocket
    /// counts its full `max_contains_volume`).
    pub fn container_capacity_ml(&self) -> u64 {
        self.pockets
            .iter()
            .filter(|p| p.pocket_type == "CONTAINER")
            .map(|p| p.max_contains_volume_ml.unwrap_or(0))
            .sum()
    }

    /// Total CONTAINER pocket weight capacity in grams
    /// (0 when no pocket declares one).
    pub fn container_weight_capacity_g(&self) -> u64 {
        self.pockets
            .iter()
            .filter(|p| p.pocket_type == "CONTAINER")
            .map(|p| p.max_contains_weight_g.unwrap_or(0))
            .sum()
    }

    /// Whether this item is a container at all (any
    /// CONTAINER pocket with volume).
    pub fn is_container(&self) -> bool {
        self.container_capacity_ml() > 0
    }

    /// Largest `max_item_length` over CONTAINER pockets
    /// (mm), when any pocket declares one.
    pub fn container_max_item_length_mm(&self) -> Option<u64> {
        self.pockets
            .iter()
            .filter(|p| p.pocket_type == "CONTAINER")
            .filter_map(|p| p.max_item_length_mm)
            .max()
    }
}

/// One entry of the item-category table (P1): the id items
/// reference, the display name the selector prints, and
/// CDDA's sort rank.
#[derive(Debug, Clone, Deserialize)]
pub struct ItemCategory {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sort_rank: i32,
}

/// One recipe from the P1 recipe corpus (map §4.2). `id` is
/// the game's recipe identity (result + id_suffix, assigned
/// importer-side — recipes carry no `id` in the JSON).
/// `components`/`tools` are alternative groups: a list of
/// groups, each a list of (item id, count) alternatives.
#[derive(Debug, Clone, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub result: String,
    #[serde(default)]
    pub id_suffix: Option<String>,
    /// The item variant this recipe produces (part of the
    /// recipe identity: result + variant, e.g. hoodie_shark).
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub subcategory: Option<String>,
    #[serde(default)]
    pub skill_used: Option<String>,
    #[serde(default)]
    pub difficulty: Option<i32>,
    #[serde(default)]
    pub time_seconds: Option<i64>,
    #[serde(default)]
    pub components: Vec<Vec<(String, i64)>>,
    #[serde(default)]
    pub tools: Vec<Vec<(String, i64)>>,
    /// (quality id, level) pairs the recipe requires.
    #[serde(default)]
    pub qualities: Vec<(String, i32)>,
    #[serde(default)]
    pub flags: Vec<String>,
}

/// One entry of the crafting category table (P4): a
/// `recipe_category` id (e.g. "CC_WEAPON") and its declared
/// subcategory ids in the game's tab order ("CSC_ALL" first
/// for real categories). The crafting GUI's tab organisation
/// comes from here, not from the recipe corpus.
#[derive(Debug, Clone, Deserialize)]
pub struct RecipeCategory {
    pub id: String,
    #[serde(default)]
    pub subcategories: Vec<String>,
}

/// One tool quality (P4): id ("HAMMER") -> display name
/// ("hammering"), for the crafting detail pane's
/// "tool with <name> of <level> or more" lines.
#[derive(Debug, Clone, Deserialize)]
pub struct Quality {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// The defs file's `meta` section (P1): MOTD text and the
/// tip-of-the-day corpus for the main menu (map M4/M5).
/// Lane P6 adds the ASCII title art (line list, colour tags
/// kept) and the credits text on the same import path.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MetaInfo {
    #[serde(default)]
    pub motd: Option<String>,
    #[serde(default)]
    pub tips: Vec<String>,
    #[serde(default)]
    pub title: Vec<String>,
    #[serde(default)]
    pub credits: Option<String>,
}

fn minus_one() -> i32 {
    -1
}

impl Def {
    pub fn kind_enum(&self) -> Kind {
        Kind::from_int(self.kind).expect("importer emits kinds 0..=6")
    }

    /// Expected melee damage of one hit (S5): the dice's mean,
    /// dice * (sides + 1) / 2, plus the flat bonus, rounded.
    /// The game rolls the dice per hit (mtype melee spec in
    /// the monster JSON); the sim deals the expectation — a
    /// named simplification that keeps combat deterministic
    /// per seed. mon_zombie: 2d3+0 = 4.
    pub fn melee_expected(&self) -> i32 {
        let dice = (self.melee_dice as f32 * (self.melee_dice_sides as f32 + 1.0) / 2.0).round()
            as i32;
        dice + self.melee_bonus
    }

    /// The item category this def files under in CDDA's
    /// inventory UI (Parity P3): the JSON's explicit `category`
    /// when present, else `calc_category` from 0.I-1
    /// src/item_factory.cpp — gun (not gunmod) → guns, magazine
    /// → magazines, ammo → ammo, tool → tools, armor → clothing,
    /// comestible → drugs when its type is MED else food, book →
    /// books, gunmod → mods, bionic → bionics, a real melee
    /// weapon → weapons, anything else → other. Two branches
    /// are unreachable with the P1 item summary (it carries no
    /// magazine/gunmod/bionic marker and no per-type melee
    /// damage), so those items fall to `other` — recorded here
    /// rather than guessed at. None for non-item defs and for
    /// item defs with no summary.
    pub fn item_category_id(&self) -> Option<String> {
        let info = self.item.as_ref()?;
        if let Some(cat) = &info.category {
            return Some(cat.clone());
        }
        if info.gun.is_some() {
            return Some("guns".to_string());
        }
        if info.ammo.is_some() {
            return Some("ammo".to_string());
        }
        if info.tool.is_some() {
            return Some("tools".to_string());
        }
        if !info.armor.is_empty() {
            return Some("clothing".to_string());
        }
        if let Some(com) = &info.comestible {
            let med = com.comestible_type.as_deref() == Some("MED");
            return Some(if med { "drugs" } else { "food" }.to_string());
        }
        if info.book.is_some() {
            return Some("books".to_string());
        }
        Some("other".to_string())
    }

    fn to_tile_def(&self) -> TileDefT {
        let non_empty = |v: &Vec<String>| {
            if v.is_empty() {
                None
            } else {
                Some(v.clone())
            }
        };
        let non_empty_u16 = |v: &Vec<u16>| {
            if v.is_empty() {
                None
            } else {
                Some(v.clone())
            }
        };
        // Generated table types are #[non_exhaustive] outside the
        // proto crate: build via Default + field assignment.
        let mut t = TileDefT::default();
        t.id = self.id;
        t.string_id = Some(self.string_id.clone());
        t.name = if self.name.is_empty() {
            None
        } else {
            Some(self.name.clone())
        };
        t.kind = self.kind_enum().to_tile_kind();
        t.flags = non_empty(&self.flags);
        t.hot_flags = self.hot_flags;
        t.connect_groups = non_empty_u16(&self.connect_groups);
        t.connects_to_groups = non_empty_u16(&self.connects_to_groups);
        t.rotate_to_groups = non_empty_u16(&self.rotate_to_groups);
        // The importer stores JSON null for "no transform"; an
        // empty string would mean the same on the wire (senders
        // use absent), so normalise both to None.
        t.open_result = self.open_result.clone().filter(|s| !s.is_empty());
        t.close_result = self.close_result.clone().filter(|s| !s.is_empty());
        t.bash_result = self.bash_result.clone().filter(|s| !s.is_empty());
        t.looks_like = self.looks_like.clone().filter(|s| !s.is_empty());
        t.fg_ref = self.fg_ref;
        t.bg_ref = self.bg_ref;
        t.roof_result = self.roof_result.clone().filter(|s| !s.is_empty());
        t.color = self.color.clone().filter(|s| !s.is_empty());
        t
    }
}

#[derive(Debug, Deserialize)]
struct DefsFile {
    #[serde(default)]
    connect_groups: Vec<String>,
    defs: Vec<Def>,
    /// Parity P1 sections — all defaulted, so a pre-P1
    /// defs.json (or a test fixture) loads with empty
    /// sections.
    #[serde(default)]
    item_categories: Vec<ItemCategory>,
    #[serde(default)]
    recipes: Vec<Recipe>,
    /// Parity P4 sections — defaulted like the P1 ones.
    #[serde(default)]
    recipe_categories: Vec<RecipeCategory>,
    #[serde(default)]
    qualities: Vec<Quality>,
    /// Slice 2b material table — defaulted like the rest.
    #[serde(default)]
    materials: Vec<MaterialDef>,
    /// Slice 6 bionic/mutation tables — defaulted.
    #[serde(default)]
    bionics: Vec<BionicDef>,
    #[serde(default)]
    mutations: Vec<MutationDef>,
    /// Slice 7 construction/zone tables — defaulted.
    #[serde(default)]
    constructions: Vec<ConstructionDef>,
    #[serde(default)]
    construction_groups: Vec<ConstructionGroupDef>,
    #[serde(default)]
    construction_categories: Vec<ConstructionCategoryDef>,
    #[serde(default)]
    zone_types: Vec<ZoneTypeDef>,
    /// Slice 10 chargen tables — defaulted.
    #[serde(default)]
    professions: Vec<ProfessionDef>,
    #[serde(default)]
    skills: Vec<SkillDef>,
    #[serde(default)]
    scenarios: Vec<ScenarioDef>,
    #[serde(default)]
    start_locations: Vec<StartLocationDef>,
    #[serde(default)]
    meta: MetaInfo,
}

/// The loaded registry: every def, indexed by (kind, string_id)
/// and by (kind, id), plus the connect-group registry table.
#[derive(Debug)]
pub struct DefRegistry {
    defs: Vec<Def>,
    by_string: HashMap<(Kind, String), usize>,
    by_id: HashMap<(Kind, u32), usize>,
    connect_groups: Vec<String>,
    /// The built wire table (built once at load; the server sends
    /// it verbatim at every connect).
    tiledefs: TileDefsT,
    /// Parity P1: the item-category table, in file order
    /// (sort_rank, id).
    item_categories: Vec<ItemCategory>,
    /// Parity P1: the recipe corpus and its indices (by
    /// recipe id, by result item id, by category).
    recipes: Vec<Recipe>,
    recipes_by_id: HashMap<String, usize>,
    recipes_by_result: HashMap<String, Vec<usize>>,
    recipes_by_category: HashMap<String, Vec<usize>>,
    /// Parity P4: the crafting category table (tab order) and
    /// the tool-quality display names.
    recipe_categories: Vec<RecipeCategory>,
    qualities: Vec<Quality>,
    /// Slice 2b: the material table + its id index.
    materials: Vec<MaterialDef>,
    materials_by_id: HashMap<String, usize>,
    /// Slice 6: bionic/mutation tables + id indices.
    bionics: Vec<BionicDef>,
    bionics_by_id: HashMap<String, usize>,
    mutations: Vec<MutationDef>,
    mutations_by_id: HashMap<String, usize>,
    /// Slice 7: construction tables (source order) + id
    /// indices, and the zone-type table.
    constructions: Vec<ConstructionDef>,
    constructions_by_id: HashMap<String, usize>,
    construction_groups: Vec<ConstructionGroupDef>,
    construction_groups_by_id: HashMap<String, usize>,
    construction_categories: Vec<ConstructionCategoryDef>,
    zone_types: Vec<ZoneTypeDef>,
    zone_types_by_id: HashMap<String, usize>,
    /// Slice 10 chargen tables + id indices.
    professions: Vec<ProfessionDef>,
    professions_by_id: HashMap<String, usize>,
    skills: Vec<SkillDef>,
    skills_by_id: HashMap<String, usize>,
    scenarios: Vec<ScenarioDef>,
    scenarios_by_id: HashMap<String, usize>,
    start_locations: Vec<StartLocationDef>,
    start_locations_by_id: HashMap<String, usize>,
    /// Parity P1: MOTD + tips.
    meta: MetaInfo,
}

impl DefRegistry {
    /// Load from an explicit path.
    pub fn load(path: &Path) -> Result<DefRegistry, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read defs file {}: {e}", path.display()))?;
        Self::from_json(&text)
    }

    /// Resolve the defs path (explicit -> `CDDA_SIM_DEFS` ->
    /// CWD-relative default) and load. The error names what was
    /// tried.
    pub fn load_resolved(explicit: Option<&Path>) -> Result<DefRegistry, String> {
        let path = resolve_defs_path(explicit)?;
        Self::load(&path)
    }

    pub fn from_json(text: &str) -> Result<DefRegistry, String> {
        let file: DefsFile =
            serde_json::from_str(text).map_err(|e| format!("defs JSON parse failed: {e}"))?;
        let mut by_string = HashMap::with_capacity(file.defs.len());
        let mut by_id = HashMap::with_capacity(file.defs.len());
        for (i, d) in file.defs.iter().enumerate() {
            let kind = Kind::from_int(d.kind)
                .ok_or_else(|| format!("def {} has unknown kind {}", d.string_id, d.kind))?;
            if by_string.insert((kind, d.string_id.clone()), i).is_some() {
                return Err(format!(
                    "duplicate def (kind {kind:?}, string_id {})",
                    d.string_id
                ));
            }
            if by_id.insert((kind, d.id), i).is_some() {
                return Err(format!("duplicate def (kind {kind:?}, id {})", d.id));
            }
        }
        let mut tiledefs = TileDefsT::default();
        tiledefs.connect_groups = Some(file.connect_groups.clone());
        tiledefs.protocol_version = PROTOCOL_VERSION;
        tiledefs.defs = Some(file.defs.iter().map(|d| d.to_tile_def()).collect());
        let mut recipes_by_id = HashMap::with_capacity(file.recipes.len());
        let mut recipes_by_result: HashMap<String, Vec<usize>> = HashMap::new();
        let mut recipes_by_category: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, r) in file.recipes.iter().enumerate() {
            if recipes_by_id.insert(r.id.clone(), i).is_some() {
                return Err(format!("duplicate recipe id {}", r.id));
            }
            recipes_by_result
                .entry(r.result.clone())
                .or_default()
                .push(i);
            if let Some(cat) = &r.category {
                recipes_by_category.entry(cat.clone()).or_default().push(i);
            }
        }
        let materials_by_id = file
            .materials
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.clone(), i))
            .collect();
        let bionics_by_id = file
            .bionics
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.clone(), i))
            .collect();
        let mutations_by_id = file
            .mutations
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.clone(), i))
            .collect();
        let constructions_by_id = file
            .constructions
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        let construction_groups_by_id = file
            .construction_groups
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id.clone(), i))
            .collect();
        let zone_types_by_id = file
            .zone_types
            .iter()
            .enumerate()
            .map(|(i, z)| (z.id.clone(), i))
            .collect();
        let professions_by_id = file
            .professions
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
        let skills_by_id = file
            .skills
            .iter()
            .enumerate()
            .map(|(i, k)| (k.id.clone(), i))
            .collect();
        let scenarios_by_id = file
            .scenarios
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        let start_locations_by_id = file
            .start_locations
            .iter()
            .enumerate()
            .map(|(i, l)| (l.id.clone(), i))
            .collect();
        Ok(DefRegistry {
            materials: file.materials,
            materials_by_id,
            bionics: file.bionics,
            bionics_by_id,
            mutations: file.mutations,
            mutations_by_id,
            constructions: file.constructions,
            constructions_by_id,
            construction_groups: file.construction_groups,
            construction_groups_by_id,
            construction_categories: file.construction_categories,
            zone_types: file.zone_types,
            zone_types_by_id,
            professions: file.professions,
            professions_by_id,
            skills: file.skills,
            skills_by_id,
            scenarios: file.scenarios,
            scenarios_by_id,
            start_locations: file.start_locations,
            start_locations_by_id,
            defs: file.defs,
            by_string,
            by_id,
            connect_groups: file.connect_groups,
            tiledefs,
            item_categories: file.item_categories,
            recipes: file.recipes,
            recipes_by_id,
            recipes_by_result,
            recipes_by_category,
            recipe_categories: file.recipe_categories,
            qualities: file.qualities,
            meta: file.meta,
        })
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    /// Every def, in file order (kind by kind, sorted
    /// string_id within a kind).
    pub fn defs(&self) -> &[Def] {
        &self.defs
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn connect_groups(&self) -> &[String] {
        &self.connect_groups
    }

    /// The wire TileDefs message (all defs + the registry table).
    pub fn tiledefs(&self) -> &TileDefsT {
        &self.tiledefs
    }

    pub fn def_by_string(&self, kind: Kind, string_id: &str) -> Option<&Def> {
        self.by_string
            .get(&(kind, string_id.to_string()))
            .map(|&i| &self.defs[i])
    }

    pub fn def_by_id(&self, kind: Kind, id: u32) -> Option<&Def> {
        self.by_id.get(&(kind, id)).map(|&i| &self.defs[i])
    }

    /// Wire id for a string id within a kind; 0 if unknown.
    pub fn id_of(&self, kind: Kind, string_id: &str) -> u32 {
        self.def_by_string(kind, string_id).map_or(0, |d| d.id)
    }

    /// String id for a wire id within a kind (parity/test helper).
    pub fn string_of(&self, kind: Kind, id: u32) -> Option<&str> {
        self.def_by_id(kind, id).map(|d| d.string_id.as_str())
    }

    /// The P1 item-category table, in (sort_rank, id) order.
    pub fn item_categories(&self) -> &[ItemCategory] {
        &self.item_categories
    }

    /// Display name for an item category id, if known.
    pub fn item_category_name(&self, category_id: &str) -> Option<&str> {
        self.item_categories
            .iter()
            .find(|c| c.id == category_id)
            .map(|c| c.name.as_str())
    }

    /// The whole P1 recipe corpus.
    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    pub fn recipe_count(&self) -> usize {
        self.recipes.len()
    }

    /// One recipe by its recipe id (result + id_suffix).
    pub fn recipe_by_id(&self, recipe_id: &str) -> Option<&Recipe> {
        self.recipes_by_id.get(recipe_id).map(|&i| &self.recipes[i])
    }

    /// Every recipe producing the given item id (a result can
    /// have several: difficulty/suffix variants).
    pub fn recipes_for_result(&self, result_id: &str) -> Vec<&Recipe> {
        self.recipes_by_result
            .get(result_id)
            .map(|idxs| idxs.iter().map(|&i| &self.recipes[i]).collect())
            .unwrap_or_default()
    }

    /// Every recipe in a crafting category (e.g. "CC_ARMOR").
    pub fn recipes_in_category(&self, category: &str) -> Vec<&Recipe> {
        self.recipes_by_category
            .get(category)
            .map(|idxs| idxs.iter().map(|&i| &self.recipes[i]).collect())
            .unwrap_or_default()
    }

    /// The P4 crafting category table, in the game's tab
    /// order (empty when the defs file predates P4).
    pub fn recipe_categories(&self) -> &[RecipeCategory] {
        &self.recipe_categories
    }

    /// Display name for a tool quality id ("HAMMER" ->
    /// "hammering"), if the P4 qualities section knows it.
    pub fn quality_name(&self, quality_id: &str) -> Option<&str> {
        self.qualities
            .iter()
            .find(|q| q.id == quality_id)
            .map(|q| q.name.as_str())
    }

    /// The slice-2b material table, in id order.
    pub fn materials(&self) -> &[MaterialDef] {
        &self.materials
    }

    /// One material by id, if the table knows it.
    pub fn material(&self, id: &str) -> Option<&MaterialDef> {
        self.materials_by_id
            .get(id)
            .map(|&i| &self.materials[i])
    }

    /// The slice-6 bionic table, in id order.
    pub fn bionics(&self) -> &[BionicDef] {
        &self.bionics
    }

    /// One bionic def by id, if the table knows it.
    pub fn bionic(&self, id: &str) -> Option<&BionicDef> {
        self.bionics_by_id.get(id).map(|&i| &self.bionics[i])
    }

    /// The slice-6 mutation table, in id order.
    pub fn mutations(&self) -> &[MutationDef] {
        &self.mutations
    }

    /// One mutation/trait def by id, if known.
    pub fn mutation(&self, id: &str) -> Option<&MutationDef> {
        self.mutations_by_id
            .get(id)
            .map(|&i| &self.mutations[i])
    }

    /// The slice-10 profession table, in id order
    /// (professions + hobbies; `hobby` distinguishes).
    pub fn professions(&self) -> &[ProfessionDef] {
        &self.professions
    }
    pub fn profession(&self, id: &str) -> Option<&ProfessionDef> {
        self.professions_by_id.get(id).map(|&i| &self.professions[i])
    }
    /// The slice-10 skill table, in sort_rank order.
    pub fn skills(&self) -> &[SkillDef] {
        &self.skills
    }
    pub fn skill(&self, id: &str) -> Option<&SkillDef> {
        self.skills_by_id.get(id).map(|&i| &self.skills[i])
    }
    /// The slice-10 scenario table, in id order.
    pub fn scenarios(&self) -> &[ScenarioDef] {
        &self.scenarios
    }
    pub fn scenario(&self, id: &str) -> Option<&ScenarioDef> {
        self.scenarios_by_id.get(id).map(|&i| &self.scenarios[i])
    }
    /// The slice-10 start-location table, in id order.
    pub fn start_locations(&self) -> &[StartLocationDef] {
        &self.start_locations
    }
    pub fn start_location(&self, id: &str) -> Option<&StartLocationDef> {
        self.start_locations_by_id
            .get(id)
            .map(|&i| &self.start_locations[i])
    }

    /// The slice-7 construction table, in source order
    /// (stage order within a group preserved).
    pub fn constructions(&self) -> &[ConstructionDef] {
        &self.constructions
    }

    /// One construction def by id, if known.
    pub fn construction(&self, id: &str) -> Option<&ConstructionDef> {
        self.constructions_by_id
            .get(id)
            .map(|&i| &self.constructions[i])
    }

    /// Every stage construction of one group, in source
    /// (stage) order.
    pub fn construction_stages(&self, group: &str) -> Vec<&ConstructionDef> {
        self.constructions
            .iter()
            .filter(|c| c.group == group)
            .collect()
    }

    /// The construction-group name table.
    pub fn construction_groups(&self) -> &[ConstructionGroupDef] {
        &self.construction_groups
    }

    /// One construction group by id, if known.
    pub fn construction_group(
        &self,
        id: &str,
    ) -> Option<&ConstructionGroupDef> {
        self.construction_groups_by_id
            .get(id)
            .map(|&i| &self.construction_groups[i])
    }

    /// The construction-category table in tab order
    /// (ALL first, FILTER last).
    pub fn construction_categories(&self) -> &[ConstructionCategoryDef] {
        &self.construction_categories
    }

    /// The slice-7 zone-type table, in id order (the
    /// picker sorts by display name).
    pub fn zone_types(&self) -> &[ZoneTypeDef] {
        &self.zone_types
    }

    /// One zone type by id, if known.
    pub fn zone_type(&self, id: &str) -> Option<&ZoneTypeDef> {
        self.zone_types_by_id.get(id).map(|&i| &self.zone_types[i])
    }

    /// CDDA's damage level for a raw damage value
    /// (itype.cpp `itype::damage_level`): 0 undamaged,
    /// else `clamp(1 + 4*damage/4000, 0, 5)` — damage_max
    /// is 4000 for every non-count-by-charges item
    /// (itype.h `damage_max_`).
    pub fn damage_level(damage: i32) -> i32 {
        if damage <= 0 {
            0
        } else {
            (1 + 4 * damage / ITEM_DAMAGE_MAX).clamp(0, 5)
        }
    }

    /// The two-character condition indicator CDDA prints
    /// before an item name (data/core/damage_indicators
    /// .json defaults, colour tags dropped for the grid).
    pub fn damage_indicator(damage: i32) -> &'static str {
        match Self::damage_level(damage) {
            0 => "++",
            1 => "||",
            2 => "|\\",
            3 => "|.",
            4 => "\\.",
            _ => "XX",
        }
    }

    /// The condition adjective for an item at `damage`:
    /// its base (first) material's `dmg_adj` word
    /// (material.cpp: level <= 1 is unnamed, levels 2..=5
    /// index the four adjectives). Empty when undamaged,
    /// lightly damaged, or the material table has no word.
    pub fn condition_adjective(&self, def: &Def, damage: i32) -> String {
        let level = Self::damage_level(damage);
        if level <= 1 {
            return String::new();
        }
        let Some(info) = def.item.as_ref() else {
            return String::new();
        };
        let Some(base) = info.materials.first() else {
            return String::new();
        };
        self.material(base)
            .and_then(|m| m.dmg_adj.get((level - 2) as usize))
            .cloned()
            .unwrap_or_default()
    }

    /// Best-case protection of one armor portion against
    /// `damage_type`, before the damage reduction:
    /// CDDA's `_resist` (item.cpp) — portion materials at
    /// their own thickness, else the item's materials
    /// averaged (equal shares; per-material portion
    /// weights are not imported — declared) times the
    /// portion thickness. None when no material/resist
    /// data can answer (never invented).
    pub fn portion_protection(
        &self,
        info: &ItemInfo,
        portion: &ArmorPortion,
        damage_type: &str,
    ) -> Option<f32> {
        if !portion.materials.is_empty() {
            let mut sum = 0.0f32;
            let mut any = false;
            for (mat, _cover, thick) in &portion.materials {
                if let (Some(m), Some(t)) = (self.material(mat), thick) {
                    if let Some(r) = m.resist.get(damage_type) {
                        sum += r * t;
                        any = true;
                    }
                }
            }
            return any.then_some(sum);
        }
        let thick = portion.material_thickness?;
        if info.materials.is_empty() {
            return None;
        }
        let mut sum = 0.0f32;
        let mut any = false;
        for mat in &info.materials {
            if let Some(r) = self
                .material(mat)
                .and_then(|m| m.resist.get(damage_type))
            {
                sum += r;
                any = true;
            }
        }
        any.then_some(sum / info.materials.len() as f32 * thick)
    }

    /// The Classic item-property lines for a def at raw
    /// `damage` (slice 2b): condition, material, warmth,
    /// layer, and per-portion coverage/encumbrance/
    /// protection (bash/cut/acid/heat/bullet — the types
    /// the material table carries), protection reduced by
    /// damage exactly as CDDA's
    /// `damage_adjusted_armor_resist` (item.cpp: x(1 -
    /// (level-1)*0.125)). Fields the corpus cannot supply
    /// are named, not invented. Weight/volume/length stay
    /// with the callers that already print them.
    pub fn item_property_lines(&self, def: &Def, damage: i32) -> Vec<String> {
        let mut out = Vec::new();
        let level = Self::damage_level(damage);
        let adj = self.condition_adjective(def, damage);
        let condition = match (level, adj.is_empty()) {
            (0, _) => "fully intact".to_string(),
            (1, _) => "lightly damaged".to_string(),
            (_, false) => adj,
            _ => "damaged".to_string(),
        };
        out.push(format!(
            "Condition: {} {} (damage {damage}/{ITEM_DAMAGE_MAX})",
            Self::damage_indicator(damage),
            condition
        ));
        let Some(info) = def.item.as_ref() else {
            out.push("Properties: (not in defs)".to_string());
            return out;
        };
        if info.materials.is_empty() {
            out.push("Material: (not in defs)".to_string());
        } else {
            let names: Vec<String> = info
                .materials
                .iter()
                .map(|m| {
                    self.material(m)
                        .and_then(|md| md.name.clone())
                        .unwrap_or_else(|| m.clone())
                })
                .collect();
            out.push(format!("Material: {}", names.join(", ")));
        }
        if info.is_container() {
            out.push(format!(
                "Container capacity: {:.2} L",
                info.container_capacity_ml() as f64 / 1000.0
            ));
        }
        if !info.armor.is_empty() {
            match info.warmth {
                Some(w) => out.push(format!("Warmth: {w}")),
                None => out.push("Warmth: (not in defs)".to_string()),
            }
            if info.layers.is_empty() {
                out.push("Layer: (not in defs)".to_string());
            } else {
                let layers: Vec<&str> = info
                    .layers
                    .iter()
                    .map(|l| layer_display_name(l))
                    .collect();
                out.push(format!("Layer: {}", layers.join(", ")));
            }
            let scale = 1.0f32 - (level - 1).max(0) as f32 * 0.125;
            for portion in &info.armor {
                let covers = if portion.covers.is_empty() {
                    "(not in defs)".to_string()
                } else {
                    portion.covers.join(", ")
                };
                let cov = portion
                    .coverage
                    .map(|c| format!("{c}%"))
                    .unwrap_or_else(|| "(not in defs)".to_string());
                let enc = match (portion.encumbrance_min, portion.encumbrance_max) {
                    (Some(lo), Some(hi)) if lo != hi => format!("{lo}-{hi}"),
                    (Some(v), _) | (_, Some(v)) => format!("{v}"),
                    (None, None) => "(not in defs)".to_string(),
                };
                out.push(format!(
                    "Covers {covers}: coverage {cov}, encumbrance {enc}"
                ));
                let mut prot: Vec<String> = Vec::new();
                for dt in ["bash", "cut", "acid", "heat", "bullet"] {
                    match self.portion_protection(info, portion, dt) {
                        Some(v) => {
                            let v = (v * scale).max(0.0);
                            if v >= 0.05 {
                                prot.push(format!("{dt} {v:.1}"));
                            }
                        }
                        None => prot.push(format!("{dt} (not in defs)")),
                    }
                }
                if prot.is_empty() {
                    out.push("  Protection: negligible".to_string());
                } else {
                    out.push(format!("  Protection: {}", prot.join(", ")));
                }
            }
            if level > 1 {
                out.push(
                    "Protection values are reduced by damage; repair to improve them."
                        .to_string(),
                );
            }
        }
        out
    }

    /// The MOTD text from the defs `meta` section, if imported.
    pub fn motd(&self) -> Option<&str> {
        self.meta.motd.as_deref()
    }

    /// The tip-of-the-day corpus from the `meta` section.
    pub fn tips(&self) -> &[String] {
        &self.meta.tips
    }

    /// The main menu's ASCII title art (Lane P6): the lines
    /// of `data/title/en.title`, colour tags kept for the
    /// renderer. Empty when the defs predate the import.
    pub fn title_art(&self) -> &[String] {
        &self.meta.title
    }

    /// The credits text from the `meta` section (Lane P6),
    /// if imported.
    pub fn credits(&self) -> Option<&str> {
        self.meta.credits.as_deref()
    }
}

/// CDDA's raw item damage ceiling (itype.h
/// `damage_max_ = 4000`); one repair success / one damage
/// step is `damage_scale = 1000` of it.
pub const ITEM_DAMAGE_MAX: i32 = 4000;
pub const ITEM_DAMAGE_STEP: i32 = 1000;

/// CDDA's layer display names (item.cpp `layer_to_string`).
pub fn layer_display_name(layer: &str) -> &str {
    match layer {
        "PERSONAL" => "Personal aura",
        "SKINTIGHT" => "Close to skin",
        "NORMAL" => "Normal",
        "WAIST" => "Waist",
        "OUTER" => "Outer",
        "BELTED" => "Strapped",
        "AURA" => "Outer aura",
        other => other,
    }
}

/// CDDA's armor layer order (item.h `layer_level`:
/// PERSONAL < SKINTIGHT < NORMAL < WAIST < OUTER <
/// BELTED < AURA) as a sort rank; unknown/absent layers
/// rank with NORMAL (declared bounded default — the
/// slice-2b importer derives layers for every armor
/// item, so this only fires on def-less fixtures).
pub fn layer_rank(layer: &str) -> i32 {
    match layer {
        "PERSONAL" => 0,
        "SKINTIGHT" => 1,
        "NORMAL" => 2,
        "WAIST" => 3,
        "OUTER" => 4,
        "BELTED" => 5,
        "AURA" => 6,
        _ => 2,
    }
}

/// The CWD-relative default location of the generated table.
pub const DEFAULT_DEFS_REL: &str = "tools/sim-defs/generated/defs.json";
/// Environment variable consulted between the explicit path and
/// the CWD-relative default.
pub const DEFS_ENV_VAR: &str = "CDDA_SIM_DEFS";

pub fn resolve_defs_path(explicit: Option<&Path>) -> Result<PathBuf, String> {
    let mut tried: Vec<String> = Vec::new();
    if let Some(p) = explicit {
        tried.push(format!("explicit path {}", p.display()));
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
    }
    if let Ok(env) = std::env::var(DEFS_ENV_VAR) {
        tried.push(format!("${DEFS_ENV_VAR}={env}"));
        let p = PathBuf::from(&env);
        if p.is_file() {
            return Ok(p);
        }
    } else {
        tried.push(format!("${DEFS_ENV_VAR} (unset)"));
    }
    let rel = PathBuf::from(DEFAULT_DEFS_REL);
    tried.push(format!("CWD-relative {}", rel.display()));
    if rel.is_file() {
        return Ok(rel);
    }
    Err(format!("defs file not found; tried: {}", tried.join("; ")))
}
