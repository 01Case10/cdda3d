//! Character creation + worldgen options (Classic-menus
//! slice 10): the bounded real state behind CDDA 0.I-1's
//! `show_worldgen_basic` (src/worldfactory.cpp) and
//! `avatar::create` (src/newcharacter.cpp), entered from the
//! MainMenu New Game / World tabs (src/main_menu.cpp
//! `new_character_tab` / `world_tab`).
//!
//! Worldgen basic is CDDA's exact shape: world name plus the
//! three `WORLDGEN` option sliders (data/core/
//! world_option_sliders.json -- Cities / Difficulty / Random
//! NPCs, levels and option values verbatim below), [m] mod
//! manager, [s] advanced settings, [f] finish, [a] randomize,
//! [r] reset, [*] random name (WORLDGEN_CONFIRM_DIALOG
//! keybindings). Advanced settings are CDDA's world_default
//! options (src/options.cpp `add_options_world_default`):
//! the visible rows (WORLD_END, WANDER_SPAWNS, BLACK_ROAD,
//! CHARACTER_POINT_POOLS, META_PROGRESS) plus -- declared
//! deviation -- the slider-driven numeric rows CDDA hides
//! (COPT_ALWAYS_HIDE) and a world seed row (CDDA has no user
//! seed; the sim's scene seed is the equivalent state, and
//! the task requires seed -> world RNG). Changing a hidden
//! row marks the sliders Custom, exactly as CDDA's
//! `custom_opts` does when advanced options diverge.
//!
//! Honored at game start (rules.rs `apply_new_game`): seed
//! reseeds the world RNG, SPAWN_DENSITY scales the scene
//! monster population, ITEM_SPAWNRATE scales ground stack
//! counts, MONSTER_SPEED drives the creature-tick cadence,
//! MONSTER_RESILIENCE scales monster HP, BLACK_ROAD spawns
//! zombies around the start, CHARACTER_POINT_POOLS gates the
//! chargen POINTS tab, META_PROGRESS hides requirement-gated
//! professions/scenarios. State-only named remainder:
//! CITY_SIZE/CITY_SPACING (scene map is fixed),
//! NPC_SPAWNTIME (no NPC spawn system), EVOLUTION (no
//! evolution), SEASON_LENGTH/CONSTRUCTION_SCALING/
//! ETERNAL_SEASON/WANDER_SPAWNS/WORLD_END (no consuming
//! system yet). The scene map stands in for the generated
//! world (declared): finishing chargen applies the created
//! character onto it.
//!
//! Chargen is CDDA's eight tabs (POINTS, SCENARIO,
//! PROFESSION, BACKGROUND, STATS, TRAITS, SKILLS,
//! DESCRIPTION) with NEW_CHAR_* keys: Tab/Shift+Tab
//! (NEXT_TAB/PREV_TAB), Enter CONFIRM, Esc QUIT (query_yn
//! "Return to main menu?"), FILTER f / RESET_FILTER r /
//! SORT s / RANDOMIZE * on list tabs, CHANGE_GENDER @,
//! CHANGE_OUTFIT $, and on DESCRIPTION SAVE_TEMPLATE !,
//! RANDOMIZE_CHAR_NAME n, RANDOMIZE_CHAR_DESCRIPTION *,
//! REROLL_CHARACTER % / REROLL_CHARACTER_WITH_SCENARIO ^
//! (random entry only), CHANGE_START_OF_CATACLYSM #,
//! CHANGE_START_OF_GAME &, RESET_CALENDAR ~,
//! CHOOSE_LOCATION /. CHOOSE_CITY C is registered upstream
//! only under SELECT_STARTING_CITY (default off), so C is
//! unbound here, as upstream. Finish is Tab on DESCRIPTION
//! (not the older S key): point-pool validation popups,
//! unspent-points and empty-name queries, then
//! "Are you SURE you're finished?" -- all CDDA's texts.
//!
//! Point pools (newcharacter.cpp): stat pool
//! 4*8 + INITIAL_STAT_POINTS, trait/skill pools
//! INITIAL_TRAIT_POINTS / INITIAL_SKILL_POINTS -- those
//! options were removed in 0.I-1 (options.cpp
//! removed_options), so they read 0: pools are 32/0/0 and
//! the legacy multipool borrowing formulas below are
//! CDDA's `multi_pool` verbatim. Stat cost is
//! stat + max(0, stat - HIGH_STAT=12); skill cost table
//! {0,1,1,2,4,6,9,12,16,20,25}; scenario/profession/hobby
//! point costs count against the skill pool; locked traits
//! (scenario/profession/hobby) cost nothing. The default
//! CHARACTER_POINT_POOLS is "story_teller" (Survivor,
//! freeform, no limits); "any" offers all three pools on
//! the POINTS tab, "multi_pool" only Legacy Multipool
//! (set_points).
//!
//! Templates are in-memory session state (save system
//! excluded): SAVE_TEMPLATE ! stores, finishing stores
//! "Last Character" (CDDA does), Preset Character lists
//! them. Random names/world names come from small declared
//! seeded lists below (CDDA's snippet/name corpus is not
//! imported). Mods: only the core mod exists in the sim's
//! def corpus, so the manager lists Dark Days Ahead (dda,
//! core, cannot be disabled) and declares the rest absent.

use std::collections::HashMap;

use crate::defs::DefRegistry;
use crate::world::Rng;

/// CDDA pool_type (player_difficulty.h).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoolType {
    #[default]
    Freeform,
    OnePool,
    MultiPool,
}

impl PoolType {
    pub fn label(self) -> &'static str {
        match self {
            PoolType::Freeform => "Survivor",
            PoolType::MultiPool => "Legacy: Multiple pools",
            PoolType::OnePool => "Legacy: Single pool",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            PoolType::Freeform => {
                "No point limits are enforced, create a character with the intention of telling a story or challenging yourself."
            }
            PoolType::MultiPool => {
                "Stats, traits and skills have separate point pools. Putting stat points into traits and skills is allowed and putting trait points into skills is allowed. Scenarios and professions affect skill points. This is a legacy mode. Point totals are no longer balanced."
            }
            PoolType::OnePool => {
                "Stats, traits and skills share a single point pool. This is a legacy mode. Point totals are no longer balanced."
            }
        }
    }
}

/// One WORLDGEN slider level: name + the option values it
/// applies (world_option_sliders.json verbatim).
pub struct SliderLevel {
    pub name: &'static str,
    pub description: &'static str,
}
pub struct Slider {
    pub name: &'static str,
    pub default: usize,
    pub levels: &'static [SliderLevel],
}

/// The three WORLDGEN sliders, in file order.
pub const SLIDERS: &[Slider] = &[
    Slider {
        name: "Cities",
        default: 0,
        levels: &[
            SliderLevel { name: "Suburbia", description: "Cities use default size and distances, with small to large cities separated by large rural areas." },
            SliderLevel { name: "Cityscape", description: "Cities are 50% larger and 25% closer to each other." },
            SliderLevel { name: "Megacity", description: "Cities are nearly continuous, with minimal distance between them." },
        ],
    },
    Slider {
        name: "Difficulty",
        default: 2,
        levels: &[
            SliderLevel { name: "Cakewalk?", description: "Monsters are much easier to deal with, and plenty of items can be found." },
            SliderLevel { name: "Be nice to me", description: "Monsters are weaker, appear in smaller numbers, and evolve at a slower rate." },
            SliderLevel { name: "Cataclysm", description: "The default monster hunting and item collecting experience." },
            SliderLevel { name: "Hurt me", description: "Monsters are stronger, appear 50% more often, and evolve faster." },
            SliderLevel { name: "Punish me", description: "Monsters are significantly tougher and faster, spawn more, and evolve faster. Items are a bit rarer too." },
            SliderLevel { name: "Punish me more!", description: "Monsters are much tougher, extremely fast, and spawn 3x more. Items are half as likely to spawn." },
        ],
    },
    Slider {
        name: "Random NPCs",
        default: 1,
        levels: &[
            SliderLevel { name: "Where is everyone?", description: "You are very unlikely to encounter random NPCs." },
            SliderLevel { name: "Lonely", description: "The default: NPCs are rare, but as expected in this ruined world." },
            SliderLevel { name: "Party time", description: "You are twice as likely to encounter random NPCs." },
            SliderLevel { name: "Crowded", description: "Random NPCs are fairly common. Go meet some friends!" },
        ],
    },
];

/// Bounded world options state (CDDA WORLD_OPTIONS +
/// sliders + sim seed). Defaults are options.cpp's.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldOptions {
    pub name: String,
    /// Sim-only (declared): CDDA has no user world seed.
    pub seed: i64,
    pub sliders: [usize; 3],
    /// Advanced options diverged from slider values
    /// (CDDA custom_opts): sliders display "Custom".
    pub custom: bool,
    pub city_size: i32,
    pub city_spacing: i32,
    pub spawn_density: f32,
    pub item_spawnrate: f32,
    pub npc_spawntime: f32,
    pub monster_speed: i32,
    pub monster_resilience: i32,
    pub evolution_inverse_multiplier: f32,
    pub season_length: i32,
    pub construction_scaling: i32,
    pub eternal_season: bool,
    pub world_end: String,
    pub wander_spawns: bool,
    pub black_road: bool,
    /// "story_teller" (default) / "multi_pool" / "any".
    pub point_pools: String,
    pub meta_progress: bool,
    /// Active mod ids; core only in the sim corpus.
    pub mods_active: Vec<String>,
    pub mods_default_saved: bool,
    pub compression: bool,
}

impl WorldOptions {
    pub fn new(name: String, seed: i64) -> Self {
        let mut opts = WorldOptions {
            name,
            seed,
            sliders: [SLIDERS[0].default, SLIDERS[1].default, SLIDERS[2].default],
            custom: false,
            city_size: 8,
            city_spacing: 4,
            spawn_density: 1.0,
            item_spawnrate: 1.0,
            npc_spawntime: 4.0,
            monster_speed: 100,
            monster_resilience: 100,
            evolution_inverse_multiplier: 1.0,
            season_length: 91,
            construction_scaling: 100,
            eternal_season: false,
            world_end: "reset".to_string(),
            wander_spawns: false,
            black_road: false,
            point_pools: "story_teller".to_string(),
            meta_progress: true,
            mods_active: vec!["dda".to_string()],
            mods_default_saved: false,
            compression: false,
        };
        for i in 0..3 {
            let level = opts.sliders[i];
            opts.apply_slider(i, level);
        }
        opts.custom = false;
        opts
    }

    /// Apply one slider level's option values
    /// (world_option_sliders.json, verbatim).
    pub fn apply_slider(&mut self, slider: usize, level: usize) {
        let level = level.min(SLIDERS[slider].levels.len() - 1);
        self.sliders[slider] = level;
        match (slider, level) {
            (0, 0) => { self.city_size = 8; self.city_spacing = 4; }
            (0, 1) => { self.city_size = 12; self.city_spacing = 3; }
            (0, _) => { self.city_size = 16; self.city_spacing = 1; }
            (1, 0) => {
                self.monster_speed = 90; self.monster_resilience = 75;
                self.spawn_density = 0.8; self.evolution_inverse_multiplier = 2.0;
                self.item_spawnrate = 1.5;
            }
            (1, 1) => {
                self.monster_speed = 100; self.monster_resilience = 85;
                self.spawn_density = 0.9; self.evolution_inverse_multiplier = 1.5;
                self.item_spawnrate = 1.0;
            }
            (1, 2) => {
                self.monster_speed = 100; self.monster_resilience = 100;
                self.spawn_density = 1.0; self.evolution_inverse_multiplier = 1.0;
                self.item_spawnrate = 1.0;
            }
            (1, 3) => {
                self.monster_speed = 100; self.monster_resilience = 120;
                self.spawn_density = 1.5; self.evolution_inverse_multiplier = 0.91;
                self.item_spawnrate = 1.0;
            }
            (1, 4) => {
                self.monster_speed = 110; self.monster_resilience = 150;
                self.spawn_density = 2.0; self.evolution_inverse_multiplier = 0.88;
                self.item_spawnrate = 0.8;
            }
            (1, _) => {
                self.monster_speed = 120; self.monster_resilience = 200;
                self.spawn_density = 3.0; self.evolution_inverse_multiplier = 0.75;
                self.item_spawnrate = 0.5;
            }
            (2, 0) => self.npc_spawntime = 10.0,
            (2, 1) => self.npc_spawntime = 4.0,
            (2, 2) => self.npc_spawntime = 2.0,
            (2, _) => self.npc_spawntime = 1.0,
            _ => {}
        }
    }

    pub fn slider_level_name(&self, slider: usize) -> &'static str {
        if self.custom {
            "Custom"
        } else {
            SLIDERS[slider].levels[self.sliders[slider]].name
        }
    }

    /// Reset to defaults (CDDA RESET: world options +
    /// mods + slider levels; name/seed kept).
    pub fn reset(&mut self) {
        let name = std::mem::take(&mut self.name);
        let seed = self.seed;
        *self = WorldOptions::new(name, seed);
    }

    /// The pool the POINTS tab starts on for this world's
    /// CHARACTER_POINT_POOLS setting.
    pub fn initial_pool(&self) -> PoolType {
        match self.point_pools.as_str() {
            "multi_pool" => PoolType::MultiPool,
            _ => PoolType::Freeform,
        }
    }
    /// Pools the POINTS tab offers (set_points).
    pub fn offered_pools(&self) -> Vec<PoolType> {
        match self.point_pools.as_str() {
            "multi_pool" => vec![PoolType::MultiPool],
            "any" => vec![PoolType::Freeform, PoolType::MultiPool, PoolType::OnePool],
            _ => vec![PoolType::Freeform],
        }
    }
}

/// Advanced-settings rows: (label, value text). Rows 0..5
/// are CDDA's visible world_default options; 5.. are the
/// declared slider-driven + seed rows.
pub const ADVANCED_ROWS: usize = 17;
pub fn fmt_f32(v: f32) -> String {
    if v == v.trunc() {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}
impl WorldOptions {
    pub fn advanced_rows(&self) -> Vec<(String, String)> {
        let onoff = |b: bool| if b { "On" } else { "Off" }.to_string();
        let pools = match self.point_pools.as_str() {
            "any" => "Any",
            "multi_pool" => "Legacy Multipool",
            _ => "Survivor",
        };
        let world_end = match self.world_end.as_str() {
            "delete" => "Delete",
            "query" => "Query",
            "keep" => "Keep",
            _ => "Reset",
        };
        vec![
            ("World end handling".into(), world_end.into()),
            ("Wandering hordes".into(), onoff(self.wander_spawns)),
            ("Surrounded start".into(), onoff(self.black_road)),
            ("Character point pools".into(), pools.into()),
            ("Meta Progression".into(), onoff(self.meta_progress)),
            ("City size".into(), self.city_size.to_string()),
            ("City spacing".into(), self.city_spacing.to_string()),
            ("Spawn density".into(), fmt_f32(self.spawn_density)),
            ("Item spawn rate".into(), fmt_f32(self.item_spawnrate)),
            ("NPC spawn time".into(), fmt_f32(self.npc_spawntime)),
            ("Monster speed".into(), format!("{}%", self.monster_speed)),
            ("Monster resilience".into(), format!("{}%", self.monster_resilience)),
            ("Evolution inverse multiplier".into(), fmt_f32(self.evolution_inverse_multiplier)),
            ("Season length".into(), self.season_length.to_string()),
            ("Construction scaling".into(), format!("{}%", self.construction_scaling)),
            ("Eternal season".into(), onoff(self.eternal_season)),
            ("World seed".into(), self.seed.to_string()),
        ]
    }

    /// Left/Right adjustment of an advanced row by CDDA's
    /// option step (options.cpp ranges/steps). Returns
    /// true when the value changed. Slider-driven rows
    /// mark Custom.
    pub fn advanced_adjust(&mut self, row: usize, dir: i32) -> bool {
        let before = self.clone();
        match row {
            0 => {
                let order = ["reset", "delete", "query", "keep"];
                let at = order.iter().position(|o| *o == self.world_end).unwrap_or(0);
                let next = (at as i32 + dir).rem_euclid(4) as usize;
                self.world_end = order[next].to_string();
            }
            1 => self.wander_spawns = !self.wander_spawns,
            2 => self.black_road = !self.black_road,
            3 => {
                // Cycle order chosen so Right from the
                // default Survivor reaches Legacy Multipool.
                let order = ["story_teller", "multi_pool", "any"];
                let at = order.iter().position(|o| *o == self.point_pools).unwrap_or(0);
                let next = (at as i32 + dir).rem_euclid(3) as usize;
                self.point_pools = order[next].to_string();
            }
            4 => self.meta_progress = !self.meta_progress,
            5 => self.city_size = (self.city_size + dir).clamp(0, 16),
            6 => self.city_spacing = (self.city_spacing + dir).clamp(0, 8),
            7 => self.spawn_density = (self.spawn_density + 0.1 * dir as f32).clamp(0.0, 50.0),
            8 => self.item_spawnrate = (self.item_spawnrate + 0.05 * dir as f32).clamp(0.01, 10.0),
            9 => self.npc_spawntime = (self.npc_spawntime + 0.5 * dir as f32).clamp(0.0, 100.0),
            10 => self.monster_speed = (self.monster_speed + 5 * dir).clamp(1, 1000),
            11 => self.monster_resilience = (self.monster_resilience + 5 * dir).clamp(1, 1000),
            12 => {
                self.evolution_inverse_multiplier =
                    (self.evolution_inverse_multiplier + 0.05 * dir as f32).clamp(0.0, 100.0)
            }
            13 => self.season_length = (self.season_length + dir).clamp(14, 127),
            14 => self.construction_scaling = (self.construction_scaling + 5 * dir).clamp(0, 1000),
            15 => self.eternal_season = !self.eternal_season,
            16 => self.seed += dir as i64,
            _ => return false,
        }
        if row >= 5 && row < 16 {
            self.custom = true;
        }
        *self != before
    }

    /// Numeric text entry for an advanced row (Enter).
    pub fn advanced_set_text(&mut self, row: usize, text: &str) -> bool {
        let Ok(v) = text.trim().parse::<f64>() else {
            return false;
        };
        match row {
            5 => self.city_size = (v as i32).clamp(0, 16),
            6 => self.city_spacing = (v as i32).clamp(0, 8),
            7 => self.spawn_density = (v as f32).clamp(0.0, 50.0),
            8 => self.item_spawnrate = (v as f32).clamp(0.01, 10.0),
            9 => self.npc_spawntime = (v as f32).clamp(0.0, 100.0),
            10 => self.monster_speed = (v as i32).clamp(1, 1000),
            11 => self.monster_resilience = (v as i32).clamp(1, 1000),
            12 => self.evolution_inverse_multiplier = (v as f32).clamp(0.0, 100.0),
            13 => self.season_length = (v as i32).clamp(14, 127),
            14 => self.construction_scaling = (v as i32).clamp(0, 1000),
            16 => self.seed = v as i64,
            _ => return false,
        }
        if row >= 5 && row < 16 {
            self.custom = true;
        }
        true
    }
    pub fn advanced_is_numeric(row: usize) -> bool {
        matches!(row, 5..=14 | 16)
    }
}


/// Modern worldgen (M8, mockup 21): one advanced row's
/// category tab, description, allowed range/step, and
/// whether game start honors it (module docs' split).
/// Ranges/steps are `advanced_adjust`'s clamps verbatim;
/// CDDA's options.cpp help texts are not imported in
/// the def corpus, so descriptions state the sim's real
/// semantics instead of inventing CDDA prose (declared).
pub struct AdvancedInfo {
    pub category: &'static str,
    pub description: &'static str,
    pub range: &'static str,
    pub honored: bool,
}
pub const ADVANCED_INFO: &[AdvancedInfo] = &[
    AdvancedInfo { category: "World", description: "What happens to the world when the character dies (WORLD_END).", range: "Reset / Delete / Query / Keep", honored: false },
    AdvancedInfo { category: "Monsters", description: "Zombie hordes wander the overmap toward noise (WANDER_SPAWNS).", range: "On / Off", honored: false },
    AdvancedInfo { category: "World", description: "Start surrounded by zombies (BLACK_ROAD): honored, zombies spawn around the start.", range: "On / Off", honored: true },
    AdvancedInfo { category: "World", description: "Character point pools offered on the chargen POINTS tab (CHARACTER_POINT_POOLS): honored.", range: "Survivor / Legacy Multipool / Any", honored: true },
    AdvancedInfo { category: "World", description: "Requirement-gated professions/scenarios stay hidden until unlocked (META_PROGRESS): honored as hiding.", range: "On / Off", honored: true },
    AdvancedInfo { category: "Cities", description: "City size (CITY_SIZE). The scene map is fixed, so this is state only.", range: "0 to 16, step 1", honored: false },
    AdvancedInfo { category: "Cities", description: "Distance between cities (CITY_SPACING). The scene map is fixed, so this is state only.", range: "0 to 8, step 1", honored: false },
    AdvancedInfo { category: "Monsters", description: "Monster spawn density (SPAWN_DENSITY): honored, scales the scene monster population.", range: "0 to 50, step 0.1", honored: true },
    AdvancedInfo { category: "Items", description: "Item spawn rate (ITEM_SPAWNRATE): honored, scales ground stack counts.", range: "0.01 to 10, step 0.05", honored: true },
    AdvancedInfo { category: "World", description: "Random NPC spawn interval (NPC_SPAWNTIME). No NPC spawn system yet, so this is state only.", range: "0 to 100, step 0.5", honored: false },
    AdvancedInfo { category: "Monsters", description: "Monster speed (MONSTER_SPEED): honored, drives the creature-tick cadence.", range: "1% to 1000%, step 5%", honored: true },
    AdvancedInfo { category: "Monsters", description: "Monster resilience (MONSTER_RESILIENCE): honored, scales monster HP.", range: "1% to 1000%, step 5%", honored: true },
    AdvancedInfo { category: "Monsters", description: "Evolution inverse multiplier. No evolution system yet, so this is state only.", range: "0 to 100, step 0.05", honored: false },
    AdvancedInfo { category: "World", description: "Season length in days (SEASON_LENGTH). State only for now.", range: "14 to 127, step 1", honored: false },
    AdvancedInfo { category: "World", description: "Construction time scaling (CONSTRUCTION_SCALING). State only for now.", range: "0% to 1000%, step 5%", honored: false },
    AdvancedInfo { category: "World", description: "Eternal season (ETERNAL_SEASON). State only for now.", range: "On / Off", honored: false },
    AdvancedInfo { category: "World", description: "World seed (sim-only; CDDA has no user seed): honored, reseeds the world RNG at game start.", range: "any integer, step 1", honored: true },
];

/// A calendar date (scenario start_of_* shape).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalDate {
    pub hour: i32,
    pub day: i32,
    /// 0 spring .. 3 winter.
    pub season: usize,
    pub year: i32,
}
pub const SEASONS: [&str; 4] = ["Spring", "Summer", "Autumn", "Winter"];
impl CalDate {
    /// CDDA defaults (scenario.cpp load, SEASON_LENGTH 91):
    /// cataclysm spring day 56 00:00, game spring day 61 08:00.
    pub fn default_cataclysm() -> Self {
        CalDate { hour: 0, day: 56, season: 0, year: 1 }
    }
    pub fn default_game() -> Self {
        CalDate { hour: 8, day: 61, season: 0, year: 1 }
    }
    pub fn from_def(def: Option<&crate::defs::ScenarioDate>, fallback: CalDate) -> Self {
        let Some(def) = def else { return fallback };
        CalDate {
            hour: def.hour.unwrap_or(fallback.hour),
            day: def.day.unwrap_or(fallback.day),
            season: def
                .season
                .as_deref()
                .and_then(|s| SEASONS.iter().position(|n| n.eq_ignore_ascii_case(s)))
                .unwrap_or(fallback.season),
            year: def.year.unwrap_or(fallback.year),
        }
    }
    pub fn label(&self) -> String {
        format!(
            "{}, day {}, year {}, {:02}:00",
            SEASONS[self.season.min(3)],
            self.day,
            self.year,
            self.hour
        )
    }
    /// Sim calendar turn (turn_zero = spring day 1,
    /// 91-day seasons -- environment.rs).
    pub fn to_turn(&self) -> i64 {
        let days = ((self.year as i64 - 1) * 4 + self.season as i64) * 91
            + (self.day as i64 - 1);
        days * 86_400 + self.hour as i64 * 3600
    }
    pub fn add_days(&mut self, delta: i32) {
        // Bounded date editing: day within the 91-day
        // season, rolling season/year.
        let mut total = (self.year - 1) * 364 + self.season as i32 * 91 + (self.day - 1) + delta;
        if total < 0 {
            total = 0;
        }
        self.year = total / 364 + 1;
        let rem = total % 364;
        self.season = (rem / 91) as usize;
        self.day = rem % 91 + 1;
    }
}

/// The character being built (chargen session state).
#[derive(Debug, Clone, PartialEq)]
pub struct CharBuild {
    pub name: String,
    pub male: bool,
    pub outfit_male: bool,
    pub age: i32,
    pub height_cm: i32,
    /// "O-", "O+", "A-", ... (blood_type + Rh).
    pub blood: String,
    /// STR, DEX, INT, PER.
    pub stats: [i32; 4],
    /// Chosen traits (locked traits are derived, not here).
    pub traits: Vec<String>,
    pub profession: String,
    pub hobbies: Vec<String>,
    /// Allocated skill levels (profession/hobby bonuses
    /// are added at apply time, as CDDA does).
    pub skills: HashMap<String, i32>,
    pub scenario: String,
    /// Start location id; None = random (CDDA default).
    pub location: Option<String>,
    pub start_cataclysm: CalDate,
    pub start_game: CalDate,
}

/// CDDA add_default_background: profession_group
/// adult_basic_background (profession_groups.json).
pub const DEFAULT_BACKGROUNDS: &[&str] = &[
    "driving_license",
    "simple_home_cooking",
    "computer_literate",
    "social_skills",
    "high_school_graduate",
    "mundane_survival",
];

impl CharBuild {
    pub fn default_build() -> Self {
        CharBuild {
            name: String::new(),
            male: true,
            outfit_male: true,
            age: 25,
            height_cm: 175,
            blood: "O+".to_string(),
            stats: [8, 8, 8, 8],
            traits: Vec::new(),
            profession: "unemployed".to_string(),
            hobbies: DEFAULT_BACKGROUNDS.iter().map(|s| s.to_string()).collect(),
            skills: HashMap::new(),
            scenario: "evacuee".to_string(),
            location: None,
            start_cataclysm: CalDate::default_cataclysm(),
            start_game: CalDate::default_game(),
        }
    }

    /// Locked traits: scenario forced + profession +
    /// hobby traits (cost nothing, cannot toggle off).
    pub fn locked_traits(&self, reg: &DefRegistry) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |id: &str| {
            if !out.iter().any(|t| t == id) {
                out.push(id.to_string());
            }
        };
        if let Some(scen) = reg.scenario(&self.scenario) {
            for t in scen.forced_traits.iter().chain(scen.traits.iter()) {
                push(t);
            }
        }
        if let Some(prof) = reg.profession(&self.profession) {
            for t in &prof.traits {
                push(t);
            }
        }
        for hobby in &self.hobbies {
            if let Some(prof) = reg.profession(hobby) {
                for t in &prof.traits {
                    push(t);
                }
            }
        }
        out
    }

    /// (stat, trait, skill) points used -- newcharacter.cpp
    /// stat_points_used / trait_points_used /
    /// skill_points_used verbatim.
    pub fn points_used(&self, reg: &DefRegistry) -> (i32, i32, i32) {
        let stat_used: i32 = self
            .stats
            .iter()
            .map(|s| s + (s - 12).max(0))
            .sum();
        let locked = self.locked_traits(reg);
        let trait_used: i32 = self
            .traits
            .iter()
            .filter(|t| !locked.contains(t))
            .map(|t| reg.mutation(t).and_then(|m| m.points).unwrap_or(0))
            .sum();
        const COSTS: [i32; 11] = [0, 1, 1, 2, 4, 6, 9, 12, 16, 20, 25];
        let mut skill_used = reg.scenario(&self.scenario).map_or(0, |s| s.point_cost())
            + reg.profession(&self.profession).map_or(0, |p| p.point_cost());
        for hobby in &self.hobbies {
            skill_used += reg.profession(hobby).map_or(0, |p| p.point_cost());
        }
        for level in self.skills.values() {
            skill_used += COSTS[(*level).clamp(0, 10) as usize];
        }
        (stat_used, trait_used, skill_used)
    }
}

/// Pool sizes: 32 / 0 / 0 (removed INITIAL_* options read
/// 0 in 0.I-1).
pub const STAT_POOL: i32 = 32;
pub const TRAIT_POOL: i32 = 0;
pub const SKILL_POOL: i32 = 0;

/// CDDA multi_pool borrowing formulas.
pub fn multi_pool_left(used: (i32, i32, i32)) -> (i32, i32, i32) {
    let pure_stat = STAT_POOL - used.0;
    let pure_trait = TRAIT_POOL - used.1;
    let pure_skill = SKILL_POOL - used.2;
    (
        pure_stat + (pure_trait + pure_skill.min(0)).min(0),
        pure_stat + pure_trait + pure_skill.min(0),
        pure_stat + pure_trait + pure_skill,
    )
}

/// CDDA pools_to_string.
pub fn points_line(pool: PoolType, reg: &DefRegistry, build: &CharBuild) -> String {
    let used = build.points_used(reg);
    match pool {
        PoolType::Freeform => "Survivor".to_string(),
        PoolType::OnePool => format!(
            "Points left: {:4}",
            STAT_POOL + TRAIT_POOL + SKILL_POOL - (used.0 + used.1 + used.2)
        ),
        PoolType::MultiPool => {
            let pure_stat = STAT_POOL - used.0;
            let pure_trait = TRAIT_POOL - used.1;
            let pure_skill = SKILL_POOL - used.2;
            let total = pure_stat + pure_trait + pure_skill;
            format!(
                "Points left: {}{}{}{}{}={}",
                pure_stat,
                if pure_trait >= 0 { "+" } else { "-" },
                pure_trait.abs(),
                if pure_skill >= 0 { "+" } else { "-" },
                pure_skill.abs(),
                total
            )
        }
    }
}

/// Finish validation (set_description NEXT_TAB): the CDDA
/// popup text when the build overspends, else None.
pub fn overspend_popup(pool: PoolType, reg: &DefRegistry, build: &CharBuild) -> Option<&'static str> {
    let used = build.points_used(reg);
    match pool {
        PoolType::Freeform => None,
        PoolType::OnePool => {
            if used.0 + used.1 + used.2 > STAT_POOL + TRAIT_POOL + SKILL_POOL {
                Some("Too many points allocated, change some features and try again.")
            } else {
                None
            }
        }
        PoolType::MultiPool => {
            let (stat_left, trait_left, skill_left) = multi_pool_left(used);
            if skill_left < 0 {
                Some("Too many points allocated, change some features and try again.")
            } else if trait_left < 0 {
                Some("Too many trait points allocated, change some traits or lower some stats and try again.")
            } else if stat_left < 0 {
                Some("Too many stat points allocated, lower some stats and try again.")
            } else {
                None
            }
        }
    }
}

pub fn has_unspent(pool: PoolType, reg: &DefRegistry, build: &CharBuild) -> bool {
    if pool == PoolType::Freeform {
        return false;
    }
    let used = build.points_used(reg);
    used.0 + used.1 + used.2 < STAT_POOL + TRAIT_POOL + SKILL_POOL
}

/// Where a worldgen/chargen session came from; decides
/// what finishing does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionOrigin {
    /// New Game > Custom Character.
    Custom,
    /// New Game > Random Character (reroll allowed).
    Random,
    /// New Game > Preset Character (template loaded).
    Template,
    /// World tab > Create World (no chargen after).
    CreateWorld,
    /// World tab > Copy World Settings (advanced only).
    CopySettings,
    /// World tab > Show World Mods (mods only).
    ShowMods,
}

/// One new-game session: world options + character build.
#[derive(Debug, Clone, PartialEq)]
pub struct NewGameSession {
    pub origin: SessionOrigin,
    pub world: WorldOptions,
    pub build: CharBuild,
    pub pool: PoolType,
    pub allow_reroll: bool,
}

/// A saved character template (in-memory; save excluded).
#[derive(Debug, Clone, PartialEq)]
pub struct CharTemplate {
    pub name: String,
    pub build: CharBuild,
    pub pool: PoolType,
}

// ---- Catalog rows for the Ui view -------------------------------

#[derive(Debug, Clone, Default)]
pub struct ProfRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub points: i32,
    pub skills: Vec<(String, i32)>,
    pub traits: Vec<String>,
    pub items: Vec<String>,
}
#[derive(Debug, Clone, Default)]
pub struct ScenRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub points: i32,
    pub start_name: String,
}
#[derive(Debug, Clone, Default)]
pub struct TraitRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub points: i32,
}
#[derive(Debug, Clone, Default)]
pub struct SkillRow {
    pub id: String,
    pub name: String,
    pub description: String,
}

/// Everything the worldgen/chargen screens render from,
/// built by the world per publish while a session state is
/// up (the managers-view shape).
#[derive(Debug, Clone, Default)]
pub struct ChargenView {
    pub session: Option<NewGameSession>,
    pub professions: Vec<ProfRow>,
    pub hobbies: Vec<ProfRow>,
    pub scenarios: Vec<ScenRow>,
    pub traits: Vec<TraitRow>,
    pub skills: Vec<SkillRow>,
    pub templates: Vec<String>,
    /// (id, name) start locations for the scenario.
    pub locations: Vec<(String, String)>,
    pub locked_traits: Vec<String>,
    /// CDDA pools_to_string for the session pool/build.
    pub points_line: String,
    /// Finish-validation popup text, when overspent.
    pub overspend: Option<String>,
    pub unspent: bool,
}

/// Permitted professions for a scenario (scenario.cpp):
/// an explicit list restricts (plus add_professions);
/// otherwise every non-hobby, non-SCEN_ONLY profession.
/// Requirement-gated entries hide under META_PROGRESS.
pub fn permitted_professions<'a>(
    reg: &'a DefRegistry,
    scenario_id: &str,
    meta_progress: bool,
) -> Vec<&'a crate::defs::ProfessionDef> {
    let scen = reg.scenario(scenario_id);
    let restricted = scen.is_some_and(|s| !s.professions.is_empty());
    reg.professions()
        .iter()
        .filter(|p| !p.hobby)
        .filter(|p| {
            if restricted {
                let s = scen.unwrap();
                s.professions.contains(&p.id) || s.add_professions.contains(&p.id)
            } else {
                !p.has_flag("SCEN_ONLY")
            }
        })
        .filter(|p| !(meta_progress && p.requirement.is_some()))
        .collect()
}

pub fn prof_row(p: &crate::defs::ProfessionDef, male: bool, outfit_male: bool) -> ProfRow {
    ProfRow {
        id: p.id.clone(),
        name: p.display_name(male).to_string(),
        description: p.description.clone().unwrap_or_default(),
        points: p.point_cost(),
        skills: p.skills.clone(),
        traits: p.traits.clone(),
        items: p.items_for(outfit_male).iter().map(|i| i.item.clone()).collect(),
    }
}

// ---- Declared seeded name lists ---------------------------------
// CDDA picks names from data/names + snippets and world
// names from its name generator; neither corpus is
// imported, so these small lists are the declared bounded
// source. Selection is seeded (world seed / session RNG),
// never invented per-call.

const MALE_NAMES: &[&str] = &[
    "James Carter", "Robert Hayes", "John Mercer", "Michael Doyle",
    "William Frost", "David Larkin", "Richard Vance", "Joseph Marek",
    "Thomas Reid", "Charles Boone", "Daniel Kessler", "Matthew Rowan",
];
const FEMALE_NAMES: &[&str] = &[
    "Mary Sullivan", "Patricia Wren", "Jennifer Cole", "Linda Marsh",
    "Elizabeth Hart", "Barbara Quinn", "Susan Delaney", "Jessica Ford",
    "Sarah Lindqvist", "Karen Doyle", "Nancy Mercer", "Lisa Hartman",
];
const WORLD_NAMES: &[&str] = &[
    "Ashfall", "Briarwood", "Cinder Falls", "Dunmore", "Emberton",
    "Fallow Creek", "Grimhaven", "Holloway", "Ironbridge", "Juniper",
    "Kestrel", "Larkspur", "Millbrook", "Nightvale", "Oakhurst",
    "Pinehollow", "Quarrytown", "Ravenwood", "Stonebridge", "Thornbury",
];

pub fn random_char_name(rng: &mut Rng, male: bool) -> String {
    let list = if male { MALE_NAMES } else { FEMALE_NAMES };
    list[rng.below(list.len() as u64) as usize].to_string()
}
pub fn random_world_name(rng: &mut Rng) -> String {
    WORLD_NAMES[rng.below(WORLD_NAMES.len() as u64) as usize].to_string()
}

/// Bounded random character (CDDA Character::randomize
/// shape): stats in the human band, a permitted
/// profession, a few starting traits, some allocated
/// skills, random cosmetics + name. `fixed_scenario`
/// keeps the scenario (Play Now! default / reroll %).
pub fn randomize_build(
    reg: &DefRegistry,
    rng: &mut Rng,
    meta_progress: bool,
    fixed_scenario: Option<&str>,
    base: &CharBuild,
) -> CharBuild {
    let mut build = base.clone();
    if fixed_scenario.is_none() {
        let scenarios: Vec<&crate::defs::ScenarioDef> = reg
            .scenarios()
            .iter()
            .filter(|s| !(meta_progress && s.requirement.is_some()))
            .collect();
        if !scenarios.is_empty() {
            let scen = scenarios[rng.below(scenarios.len() as u64) as usize];
            build.scenario = scen.id.clone();
            build.start_cataclysm =
                CalDate::from_def(scen.start_of_cataclysm.as_ref(), CalDate::default_cataclysm());
            build.start_game =
                CalDate::from_def(scen.start_of_game.as_ref(), CalDate::default_game());
            build.location = None;
        }
    } else if let Some(id) = fixed_scenario {
        build.scenario = id.to_string();
    }
    let profs = permitted_professions(reg, &build.scenario, meta_progress);
    if !profs.is_empty() {
        build.profession = profs[rng.below(profs.len() as u64) as usize].id.clone();
    }
    build.stats = [
        6 + rng.below(7) as i32,
        6 + rng.below(7) as i32,
        6 + rng.below(7) as i32,
        6 + rng.below(7) as i32,
    ];
    let starting: Vec<&crate::defs::MutationDef> = reg
        .mutations()
        .iter()
        .filter(|m| m.starting_trait && m.valid && m.player_display)
        .collect();
    build.traits.clear();
    let want = rng.below(4) as usize;
    for _ in 0..want {
        if starting.is_empty() {
            break;
        }
        let t = starting[rng.below(starting.len() as u64) as usize];
        if !build.traits.contains(&t.id) {
            build.traits.push(t.id.clone());
        }
    }
    build.skills.clear();
    let skills: Vec<&crate::defs::SkillDef> = reg
        .skills()
        .iter()
        .filter(|s| s.display_category.as_deref() != Some("none"))
        .collect();
    for _ in 0..3 {
        if skills.is_empty() {
            break;
        }
        let sk = skills[rng.below(skills.len() as u64) as usize];
        build.skills.insert(sk.id.clone(), 1 + rng.below(3) as i32);
    }
    build.male = rng.below(2) == 0;
    build.outfit_male = build.male;
    build.age = 16 + rng.below(40) as i32;
    build.height_cm = 150 + rng.below(50) as i32;
    build.name = random_char_name(rng, build.male);
    build
}

/// World-mutating new-game actions. The Ui returns these;
/// rules.rs `execute_new_game_action` is the one
/// dispatcher (the managers/zones shape).
#[derive(Debug, Clone, PartialEq)]
pub enum NewGameAction {
    /// MainMenu Enter/click on a New Game (tab 1) or World
    /// (tab 3) sub-item.
    MenuEnter { tab: usize, sub: usize },
    SliderAdjust { slider: usize, dir: i32 },
    SetWorldName(String),
    RandomWorldName,
    RandomizeSliders,
    ResetWorld,
    FinishWorld,
    AbortWorld,
    ToggleMod,
    SaveDefaultMods,
    AdvancedAdjust { row: usize, dir: i32 },
    AdvancedSetText { row: usize, text: String },
    /// Leave advanced/mods back to their origin screen.
    BackToWorldGen,
    SetPool(PoolType),
    RandomizeScenario,
    RandomizeProfession,
    RandomizeHobby,
    RandomizeTraits,
    SetScenario(String),
    SetProfession(String),
    ToggleHobby(String),
    StatAdjust { index: usize, dir: i32 },
    ToggleTrait(String),
    SkillAdjust { id: String, dir: i32 },
    SetName(String),
    RandomName,
    RandomDescription,
    ToggleGender,
    ToggleOutfit,
    AgeAdjust(i32),
    HeightAdjust(i32),
    SetAge(i32),
    SetHeight(i32),
    BloodCycle(i32),
    SetLocation(Option<String>),
    SetDate { game: bool, date: CalDate },
    ResetCalendar,
    SaveTemplate(String),
    Reroll { with_scenario: bool },
    FinishChar,
    QuitChar,
    LoadTemplate(String),
    DeleteTemplate(String),
    /// World-manage uilist entry (hotkeys m/s/t/c/d/r).
    ManageWorld(usize),
    /// M8 Modern step reset (mockup 20 detail button):
    /// reset one Classic chargen tab's choices to the
    /// default build's (tab index 0..=7). Mouse-only
    /// convenience over the same build state; Classic
    /// keys are unchanged.
    ResetChargenStep(usize),
    /// M8 Modern randomize for the STATS / SKILLS steps
    /// (list tabs randomize with Classic `*`).
    RandomizeStats,
    RandomizeSkills,
}
