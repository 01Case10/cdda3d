//! Classic-menus slice 12: the debug menu, debug mode,
//! and wish/spawn — CDDA `debug_menu.cpp` / `debug.cpp` /
//! `handle_action.cpp` (`handle_debug_mode`) on the
//! 0.I-1 base, bounded to what the sim really models.
//!
//! Entry (researched, not assumed): the DEFAULTMODE
//! actions `debug` ("Debug menu") and `debug_mode`
//! ("Toggle debug mode") are UNBOUND in
//! `data/raw/keybindings.json`. In CDDA the action menu
//! only registers its Debug category when a hotkey is
//! bound for `ACTION_DEBUG` (action.cpp
//! `handle_action_menu`), and `debug_menu::debug()`
//! shows only the Info category when it is not
//! (`display_all_entries = hotkey.is_valid()`); the Esc
//! main-menu popup registers `ACTION_DEBUG` on `d`
//! (handle_action.cpp `handle_main_menu`). Debug mode
//! does NOT gate the debug menu (`ACTION_DEBUG` calls
//! `debug_menu::debug()` unconditionally).
//!
//! DECLARED DEVIATION (slice-8 managers shape): the sim
//! has no Esc popup and no keybinding editor, so the
//! action menu and the Modern palette list "Debug…" and
//! "Toggle debug mode" with EMPTY key hints. That entry
//! is the sim's equivalent of the user binding the
//! action: it opens the full menu. No key is invented;
//! inside the menu every category/entry hotkey is
//! CDDA's own `debug_menu_uilist` hotkey. There is no
//! MainMenu debug entry (CDDA's main menu has none
//! either; its Info-only form is the unbound case).
//!
//! Every CDDA category and entry is listed below with
//! its CDDA index name, hotkey and label. An entry is
//! either implemented (a bounded real execution in
//! rules.rs `execute_debug_action`) or carries a named
//! unavailable reason rendered in the menu — selecting
//! it shows the reason and executes nothing. Nothing is
//! fake-executed. CDDA's achievement-disabling on debug
//! use is NOT modelled (the sim has no achievement lock
//! state; scores are display-only) — declared here and
//! in the Info/Game reasons where relevant.
//!
//! M9: DebugMenu / DebugMode / DebugPick / EditMap
//! publish the Modern debug document (mockup 23,
//! tabs Debug/Edit map/Wish) with HUD seated; Classic
//! grids unchanged.

/// Debug-mode state (CDDA `debug_mode` global +
/// `debugmode::debug_filter` set, debug.h/debug.cpp).
/// `handle_debug_mode` opens with every filter enabled
/// the first time; quick setup turns the mode on and
/// clears the filters. The sim has no debug-log
/// consumers yet, so the filters are real toggleable
/// state with no log effect — declared, not faked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugState {
    pub mode: bool,
    pub filters: Vec<bool>,
}

impl Default for DebugState {
    fn default() -> Self {
        DebugState { mode: false, filters: vec![true; DEBUG_FILTERS.len()] }
    }
}

/// CDDA `debugmode::debug_filter` names in enum order
/// (debug.h), as `handle_debug_mode` lists them.
pub const DEBUG_FILTERS: &[&str] = &[
    "DF_ACT_BUTCHER", "DF_ACT_EBOOK", "DF_ACT_HARVEST", "DF_ACT_LOCKPICK",
    "DF_ACT_READ", "DF_ACT_SAFECRACKING", "DF_ACT_SHEARING", "DF_ACT_WORKOUT",
    "DF_ACTIVITY", "DF_ANATOMY_BP", "DF_AVATAR", "DF_BALLISTIC", "DF_CAMPS",
    "DF_CHARACTER", "DF_CHAR_CALORIES", "DF_CHAR_HEALTH", "DF_CRAFTING",
    "DF_CREATURE", "DF_EFFECT", "DF_EXPLOSION", "DF_FOOD", "DF_GAME",
    "DF_IEXAMINE", "DF_IUSE", "DF_MAP", "DF_MATTACK", "DF_MELEE",
    "DF_MONMOVE", "DF_MONSTER", "DF_MUTATION", "DF_NPC", "DF_NPC_COMBATAI",
    "DF_NPC_ITEMAI", "DF_NPC_MOVEAI", "DF_OVERMAP", "DF_RADIO", "DF_RANGED",
    "DF_REQUIREMENTS_MAP", "DF_SOUND", "DF_TALKER", "DF_VEHICLE",
    "DF_VEHICLE_DRAG", "DF_VEHICLE_MOVE",
];

/// An implemented debug entry's bounded execution.
/// Dispatched centrally in rules.rs
/// `execute_debug_action` — the only execution path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugAction {
    // Info
    CheckGameState,
    DisplayWeather,
    ShowMutCat,
    PrintFactionInfo,
    // Game
    ShowMsg,
    QuitNoSave,
    // Spawning
    WishItem,
    SpawnNpc,
    SpawnNamedNpc,
    SpawnMon,
    // Player
    Mutate,
    ChangeSkills,
    EditPlayer,
    DamageSelf,
    BleedSelf,
    // Monster
    EditMonster,
    // Faction
    EditFaction,
    // Vehicle
    DeleteVehicle,
    // Teleport
    ShortTeleport,
    LongTeleport,
    OmTeleport,
    OmTeleportCoordinates,
    // Map
    KillArea,
    KillNpcs,
    MapEditor,
    ChangeWeather,
    KillMons,
    ChangeTime,
    OmEditor,
    // Quick setup
    QuickSetup,
    NormalizeBody,
    InstallAllBionics,
}

/// One `debug_menu_uilist` entry: CDDA index name,
/// hotkey, label, and either its bounded execution or
/// the named reason it is unavailable in the sim.
#[derive(Debug, Clone, Copy)]
pub struct DebugEntry {
    pub index: &'static str,
    pub hotkey: char,
    pub label: &'static str,
    pub action: Option<DebugAction>,
    pub unavailable: Option<&'static str>,
}

const fn on(index: &'static str, hotkey: char, label: &'static str, action: DebugAction) -> DebugEntry {
    DebugEntry { index, hotkey, label, action: Some(action), unavailable: None }
}
const fn off(index: &'static str, hotkey: char, label: &'static str, reason: &'static str) -> DebugEntry {
    DebugEntry { index, hotkey, label, action: None, unavailable: Some(reason) }
}

/// One top-level category (CDDA order + hotkeys).
#[derive(Debug, Clone, Copy)]
pub struct DebugCategory {
    pub name: &'static str,
    pub hotkey: char,
    pub entries: &'static [DebugEntry],
}

use DebugAction as A;

// Unavailable-reason shorthands (named, specific).
const NO_FILE: &str = "unavailable: no screenshot/file export pipeline in the sim menu";
const NO_OVERLAY: &str = "unavailable: no such overlay rendering in the sim";
const NO_CORPUS: &str = "unavailable: that corpus is not imported into the sim registry";
const NO_MODEL: &str = "unavailable: the sim does not model that state";

pub const DEBUG_CATEGORIES: &[DebugCategory] = &[
    DebugCategory { name: "Info", hotkey: 'i', entries: &[
        off("SAVE_SCREENSHOT", 'H', "Take screenshot", NO_FILE),
        off("GAME_REPORT", 'r', "Generate game report", NO_FILE),
        off("GAME_MIN_ARCHIVE", '!', "Generate minimized save archive", NO_FILE),
        on("GAME_STATE", 'g', "Check game state", A::CheckGameState),
        off("DISPLAY_HORDES", 'h', "Display hordes", "unavailable: no horde model in the sim"),
        off("TEST_IT_GROUP", 'i', "Test item group", NO_CORPUS),
        off("SHOW_SOUND", 'c', "Show sound clustering", NO_OVERLAY),
        on("DISPLAY_WEATHER", 'w', "Display weather", A::DisplayWeather),
        off("DISPLAY_SCENTS", 'S', "Display overmap scents", "unavailable: no scent model in the sim"),
        off("DISPLAY_SCENTS_LOCAL", 's', "Toggle display local scents", "unavailable: no scent model in the sim"),
        off("DISPLAY_SCENTS_TYPE_LOCAL", 'y', "Toggle display local scents type", "unavailable: no scent model in the sim"),
        off("DISPLAY_TEMP", 'T', "Toggle display temperature", "unavailable: no temperature model in the sim"),
        off("DISPLAY_VEHICLE_AI", 'V', "Toggle display vehicle autopilot overlay", NO_OVERLAY),
        off("DISPLAY_VISIBILITY", 'v', "Toggle display visibility", NO_OVERLAY),
        off("DISPLAY_LIGHTING", 'l', "Toggle display lighting", NO_OVERLAY),
        off("DISPLAY_TRANSPARENCY", 'p', "Toggle display transparency", NO_OVERLAY),
        off("DISPLAY_RADIATION", 'R', "Toggle display radiation", NO_OVERLAY),
        on("SHOW_MUT_CAT", 'm', "Show mutation category levels", A::ShowMutCat),
        off("BENCHMARK", 'b', "Draw benchmark (X seconds)", "unavailable: no draw benchmark in the sim"),
        off("HOUR_TIMER", 'E', "Toggle hour timer", "unavailable: no hour timer in the sim"),
        off("TRAIT_GROUP", 't', "Test trait group", NO_CORPUS),
        off("DISPLAY_NPC_PATH", 'n', "Toggle NPC pathfinding on map", NO_OVERLAY),
        off("DISPLAY_NPC_ATTACK", 'A', "Toggle NPC attack potential values on map", NO_OVERLAY),
        on("PRINT_FACTION_INFO", 'f', "Print factions info to console", A::PrintFactionInfo),
        off("PRINT_NPC_MAGIC", 'M', "Print NPC magic info to console", "unavailable: no magic model in the sim"),
        off("TEST_WEATHER", 'W', "Test weather", "unavailable: no weather test harness in the sim menu"),
        off("WRITE_GLOBAL_EOCS", 'C', "Write global effect_on_condition(s) to eocs.output", NO_CORPUS),
        off("WRITE_GLOBAL_VARS", 'G', "Write global var(s) to var_list.output", "unavailable: no global-vars model in the sim"),
        off("WRITE_TIMED_EVENTS", 'E', "Write Timed (E)vents to timed_event_list.output", NO_MODEL),
        off("EDIT_GLOBAL_VARS", 'a', "Edit global v(a)rs", "unavailable: no global-vars model in the sim"),
        off("TEST_MAP_EXTRA_DISTRIBUTION", 'e', "Test map extra list", NO_CORPUS),
        off("GENERATE_EFFECT_LIST", 'L', "Generate effect list", NO_CORPUS),
        off("WRITE_CITY_LIST", 'C', "Write city list to cities.output", "unavailable: no cities/worldgen in the sim"),
        off("IMGUI_DEMO", 'u', "Open ImGui demo screen", "unavailable: no ImGui in the sim"),
    ]},
    DebugCategory { name: "Game", hotkey: 'g', entries: &[
        off("ENABLE_ACHIEVEMENTS", 'a', "Enable achievements", "unavailable: no achievement lock state in the sim (debug use does not disable achievements here)"),
        off("UNLOCK_ALL", 'u', "Unlock all progression", "unavailable: no meta-progression lock state in the sim"),
        on("SHOW_MSG", 'd', "Show debug message", A::ShowMsg),
        off("CRASH_GAME", 'C', "Crash game (test crash handling)", "unavailable: the sim will not crash itself on request"),
        off("ACTIVATE_EOC", 'E', "Activate EOC", NO_CORPUS),
        on("QUIT_NOSAVE", 'Q', "Quit to main menu", A::QuitNoSave),
        off("QUICKLOAD", 'q', "Quickload", "unavailable: no save/load in the sim"),
    ]},
    DebugCategory { name: "Spawning", hotkey: 's', entries: &[
        on("WISH", 'w', "Spawn an item", A::WishItem),
        off("SPAWN_ITEM_GROUP", 'W', "Spawn an item group", NO_CORPUS),
        on("SPAWN_NPC", 'n', "Spawn NPC", A::SpawnNpc),
        on("SPAWN_NAMED_NPC", 'p', "Spawn named NPC", A::SpawnNamedNpc),
        off("SPAWN_OM_NPC", 'N', "Spawn random NPC on overmap", "unavailable: no overmap population/worldgen in the sim"),
        on("SPAWN_MON", 'm', "Spawn monster", A::SpawnMon),
        off("SPAWN_VEHICLE", 'v', "Spawn a vehicle", "unavailable: no vehicle prototype defs in the sim registry (vehicle-part defs only)"),
        off("SPAWN_ARTIFACT", 'a', "Spawn artifact", "unavailable: no artifact generation in the sim"),
        off("SPAWN_CLAIRVOYANCE", 'c', "Spawn clairvoyance artifact", "unavailable: clairvoyance effect is not modelled in the sim"),
        off("SPAWN_HORDE", 'H', "Spawn a dummy horde twenty submaps(10 OMTs) to the north", "unavailable: no horde/overmap-group model in the sim"),
    ]},
    DebugCategory { name: "Player", hotkey: 'p', entries: &[
        on("MUTATE", 'M', "Mutate", A::Mutate),
        on("CHANGE_SKILLS", 's', "Change all skills", A::ChangeSkills),
        off("CHANGE_THEORY", 'T', "Change all skills theoretical knowledge", "unavailable: no separate theoretical-knowledge state in the sim"),
        off("LEARN_MA", 'l', "Learn all melee styles", "unavailable: no martial-art state in the sim"),
        off("UNLOCK_RECIPES", 'r', "Unlock all recipes", "unavailable: no learned-recipe state in the sim (crafting reads skill/components)"),
        off("FORGET_ALL_RECIPES", 'f', "Forget all recipes", "unavailable: no learned-recipe state in the sim"),
        off("FORGET_ALL_ITEMS", 'F', "Forget all items", "unavailable: no read-items state in the sim"),
        on("EDIT_PLAYER", 'p', "Edit player/NPC", A::EditPlayer),
        on("DAMAGE_SELF", 'd', "Damage self", A::DamageSelf),
        on("BLEED_SELF", 'b', "Bleed self", A::BleedSelf),
        off("SET_AUTOMOVE", 'a', "Set auto move route", "unavailable: no automove model in the sim"),
        off("CONTROL_NPC", 'x', "Control NPC follower", "unavailable: no NPC-control model in the sim"),
        off("IMPORT_FOLLOWER", 'i', "Import follower", NO_FILE),
        off("EXPORT_FOLLOWER", 'e', "Export follower", NO_FILE),
        off("EXPORT_SELF", 'E', "Export self", NO_FILE),
        off("CHANGE_SPELLS", 'S', "Change spells", "unavailable: no spell corpus/state in the sim"),
    ]},
    DebugCategory { name: "Monster", hotkey: 'c', entries: &[
        on("EDIT_MONSTER", 'c', "Edit monster", A::EditMonster),
    ]},
    DebugCategory { name: "Faction", hotkey: 'f', entries: &[
        on("EDIT_FACTION", 'e', "Edit faction", A::EditFaction),
        on("PRINT_FACTION_INFO", 'p', "Print factions info to console", A::PrintFactionInfo),
    ]},
    DebugCategory { name: "Vehicle", hotkey: 'v', entries: &[
        off("VEHICLE_BATTERY_CHARGE", 'b', "Change battery charge", "unavailable: no battery-charge state in the sim vehicle store"),
        off("SPAWN_VEHICLE", 's', "Spawn a vehicle", "unavailable: no vehicle prototype defs in the sim registry (vehicle-part defs only)"),
        on("VEHICLE_DELETE", 'd', "Delete vehicle", A::DeleteVehicle),
        off("VEHICLE_EXPORT", 'e', "Export vehicle as prototype", NO_FILE),
        off("VEHICLE_EFFECTS", 'f', "Export vehicle effects to file", NO_FILE),
    ]},
    DebugCategory { name: "Teleport", hotkey: 't', entries: &[
        on("SHORT_TELEPORT", 's', "Teleport - short range", A::ShortTeleport),
        on("LONG_TELEPORT", 'l', "Teleport - long range", A::LongTeleport),
        on("OM_TELEPORT", 'o', "Teleport - adjacent overmap", A::OmTeleport),
        on("OM_TELEPORT_COORDINATES", 'p', "Teleport - specific overmap coordinates", A::OmTeleportCoordinates),
        off("OM_TELEPORT_CITY", 'c', "Teleport - specific city", "unavailable: no cities/worldgen in the sim (CDDA also disables this unless SELECT_STARTING_CITY)"),
    ]},
    DebugCategory { name: "Map", hotkey: 'm', entries: &[
        on("KILL_AREA", 'a', "Kill in Area", A::KillArea),
        on("KILL_NPCS", 'k', "Kill NPCs", A::KillNpcs),
        on("MAP_EDITOR", 'M', "Map editor", A::MapEditor),
        off("PALETTE_VIEWER", 'P', "Palette viewer", "unavailable: no mapgen palette corpus in the sim"),
        on("CHANGE_WEATHER", 'w', "Change weather", A::ChangeWeather),
        off("WIND_DIRECTION", 'd', "Change wind direction", "unavailable: no wind model in the sim"),
        off("WIND_SPEED", 's', "Change wind speed", "unavailable: no wind model in the sim"),
        off("GEN_SOUND", 'S', "Generate sound", "unavailable: no sound-propagation/hearing model in the sim"),
        on("KILL_MONS", 'K', "Kill all monsters", A::KillMons),
        on("CHANGE_TIME", 't', "Change time", A::ChangeTime),
        off("FORCE_TEMP", 'T', "Force temperature", "unavailable: no temperature model in the sim"),
        on("OM_EDITOR", 'O', "Overmap editor", A::OmEditor),
        off("MAP_EXTRA", 'm', "Spawn map extra", "unavailable: no mapgen in the sim"),
        off("NESTED_MAPGEN", 'n', "Spawn nested mapgen", "unavailable: no mapgen in the sim"),
        off("PRINT_OVERMAPS", 'v', "Print overmaps", NO_FILE),
    ]},
    DebugCategory { name: "Dialogue", hotkey: 'd', entries: &[
        off("TALK_TOPIC", 't', "Display talk topic", "unavailable: no full talk-topic corpus in the sim (bounded slice-11 dialogue only)"),
    ]},
    DebugCategory { name: "Quick setup", hotkey: 'q', entries: &[
        on("QUICK_SETUP", 'Q', "Quick setup\u{2026}", A::QuickSetup),
        off("TOGGLE_SETUP_MUTATION", 't', "Toggle debug mutations", "unavailable: CDDA's setup-mutation set is not imported as a set in the sim (use Mutate)"),
        on("NORMALIZE_BODY_STAT", 'n', "Normalize body stats", A::NormalizeBody),
        on("SIX_MILLION_DOLLAR_SURVIVOR", 'B', "Install ALL bionics", A::InstallAllBionics),
    ]},
];

/// What a DebugPick list is choosing. Rows are built by
/// the world (`World::debug_pick_rows`) from real state;
/// the Ui holds only the purpose + filter. Execution is
/// rules.rs `execute_pick_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickPurpose {
    WishItem,
    SpawnMonster,
    Skill,
    SkillLevel(String),
    Trait,
    Bionic,
    Weather,
    TimeAdvance,
    Direction,
    EditWho,
    EditPlayerMenu(Option<u64>),
    StatPick,
    HpPartPick,
    DamagePartPick,
    BleedPartPick,
    MonsterPick,
    MonsterMenu(u64),
    FactionPick,
    VehiclePick,
    // Editmap feature pickers (return to EditMap).
    EditTerrain,
    EditFurniture,
    EditTrap,
    EditField,
    EditFieldIntensity(String),
    EditItems,
    EditAddItem,
    EditCreature(u64),
    EditSpawnMonster,
    ShapePick,
}

/// One picker row (world-built plain data).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PickRow {
    pub label: String,
    pub detail: String,
    /// Stable id the execution reads (def string id,
    /// entity id, preset name, ...).
    pub id: String,
    /// CDDA submenu hotkey, when the submenu defines one.
    pub hotkey: Option<char>,
    pub enabled: bool,
    pub reason: String,
}

impl PickRow {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, id: impl Into<String>) -> PickRow {
        PickRow { label: label.into(), detail: detail.into(), id: id.into(), hotkey: None, enabled: true, reason: String::new() }
    }
    pub fn hotkey(mut self, key: char) -> PickRow {
        self.hotkey = Some(key);
        self
    }
    pub fn disabled(mut self, reason: impl Into<String>) -> PickRow {
        self.enabled = false;
        self.reason = reason.into();
        self
    }
}

/// What a DebugPick text entry is collecting (CDDA
/// `query_int` / `query_coordinate` / string-input
/// shape). Execution is rules.rs `execute_text_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextPurpose {
    Coordinates,
    NamedNpc,
    /// Amount for a named bounded field:
    /// "hp_all" | "hp_part:<i>" | "stat:<i>" |
    /// "damage:<i>" | "bleed_intensity:<part>" |
    /// "bleed_duration:<part>:<intensity>" |
    /// "faction_opinion:<faction id>" |
    /// "monster_hp:<entity id>" | "npc_hp:<entity id>" |
    /// "rads".
    Amount(String),
    EffectId,
}
