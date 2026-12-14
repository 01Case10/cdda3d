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
    #[serde(default)]
    pub armor: Vec<ArmorPortion>,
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
        Ok(DefRegistry {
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
