//! Classic-menus slice 8: the five manager states —
//! auto-pickup, safemode, auto-notes, distraction, colors.
//!
//! CDDA 0.I-1 sources: `src/auto_pickup.{cpp,h}`,
//! `src/safemode_ui.{cpp,h}`, `src/auto_note.{cpp,h}`,
//! `src/distraction_manager.{cpp,h}`, `src/color.{cpp,h}`,
//! `data/raw/colors.json`, `data/raw/color_templates/`,
//! `data/raw/color_themes/`,
//! `data/json/overmap/map_extras.json`, option defaults in
//! `src/options.cpp`, entry actions in `src/action.cpp`
//! (`handle_main_menu`) and `src/main_menu.cpp` (Settings).
//!
//! Bounded models, declared per manager:
//! - Auto-pickup: global + character rule lists, last
//!   active matching rule wins (global first, then
//!   character), wildcard + `m:`/`M:` material rules.
//!   Behaviour (rules.rs): step-onto-tile pickup with
//!   capacity refusal and NO_AUTO_PICKUP zone suppression.
//!   CDDA's adjacent/owned/container-contents/liquid
//!   selection (pickup.cpp) is the named remainder.
//! - Safemode: global + character rules with attitude /
//!   proximity / category / movement columns. The sim's
//!   monsters are all hostile (no attitude model), so
//!   Neutral/Friendly rules never match and sound-category
//!   rules are stored state with no sound source to judge
//!   (named remainder). Option default OFF here vs CDDA's
//!   SAFEMODE=true default (options.cpp): assistant
//!   default so existing movement gates keep their
//!   meaning; `!` / manager `s` turn it on.
//! - Auto-notes: CDDA keys the manager off worldgen map
//!   extras; the sim has none, so the category list is the
//!   bounded set of real `mx_*` extras whose feature the
//!   sim can detect on visible tiles (declared per
//!   category below). Discovery, enable state, custom
//!   symbol/color and note text follow auto_note.cpp /
//!   overmap.cpp `add_extra_note`.
//! - Distraction: the 15 CDDA toggles + Toggle all, real
//!   state. `hostile_spotted` gates the safemode stop
//!   (game.cpp `mon_info`); the sim has no activity system
//!   for the other fourteen to interrupt — state-only,
//!   named remainder, never faked.
//! - Colors: bounded row set (the 16 `c_*` base colors +
//!   their `i_*` inverts of color.cpp's 154), fg/bg from
//!   the real base palette (colors.json), custom /
//!   invert-custom overrides, the two real templates and
//!   five real base themes embedded verbatim. Overrides
//!   remap the Classic grid's mapped UI colors (ui.rs
//!   `COLOR_GRID_MAP`); unmapped application is the named
//!   remainder.

use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------
// Wildcard matching (string_formatter.cpp wildcard_match /
// wildcard_trim_rule, bounded to the same semantics).
// ---------------------------------------------------------

/// CDDA `wildcard_trim_rule`: trim, and collapse a pattern
/// that is only wildcards/spaces to a single `*`.
pub fn wildcard_trim_rule(pattern: &str) -> String {
    let trimmed = pattern.trim();
    if !trimmed.is_empty() && trimmed.chars().all(|c| c == '*' || c == ' ') {
        return "*".to_string();
    }
    trimmed.to_string()
}

/// CDDA `wildcard_match`: case-insensitive; without `*`
/// the pattern must equal the whole text; `*` matches any
/// run (including empty), multiple wildcards allowed.
pub fn wildcard_match(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let pat: Vec<char> = pattern.to_lowercase().chars().collect();
    fn go(text: &[char], pat: &[char]) -> bool {
        if pat.is_empty() {
            return text.is_empty();
        }
        if pat[0] == '*' {
            // Collapse consecutive wildcards.
            let rest = &pat[pat.iter().take_while(|&&c| c == '*').count()..];
            if rest.is_empty() {
                return true;
            }
            for i in 0..=text.len() {
                if go(&text[i..], rest) {
                    return true;
                }
            }
            return false;
        }
        !text.is_empty() && text[0] == pat[0] && go(&text[1..], &pat[1..])
    }
    go(&text, &pat)
}

/// CDDA `lcmatch` (material filter): case-insensitive
/// substring match.
fn lcmatch(text: &str, filter: &str) -> bool {
    text.to_lowercase().contains(&filter.to_lowercase())
}

// ---------------------------------------------------------
// Auto-pickup (auto_pickup.h auto_pickup_rule /
// auto_pickup_rules).
// ---------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleScope {
    Global,
    Character,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoPickupRule {
    pub pattern: String,
    pub active: bool,
    pub exclude: bool,
}

impl AutoPickupRule {
    pub fn new(pattern: &str) -> Self {
        AutoPickupRule {
            pattern: wildcard_trim_rule(pattern),
            active: true,
            exclude: false,
        }
    }

    /// CDDA `auto_pickup_rule::check_item`: name wildcard,
    /// or material rule — `m:` any material name matches
    /// any comma filter, `M:` every material matches some
    /// filter (auto_pickup.cpp check_item).
    pub fn matches(&self, item_name: &str, material_names: &[String]) -> bool {
        if let Some(rest) = self.pattern.strip_prefix("m:") {
            let filters: Vec<&str> = rest.split(',').map(str::trim).collect();
            return material_names
                .iter()
                .any(|m| filters.iter().any(|f| lcmatch(m, f)));
        }
        if let Some(rest) = self.pattern.strip_prefix("M:") {
            let filters: Vec<&str> = rest.split(',').map(str::trim).collect();
            return !material_names.is_empty()
                && material_names
                    .iter()
                    .all(|m| filters.iter().any(|f| lcmatch(m, f)));
        }
        wildcard_match(item_name, &self.pattern)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoPickupState {
    /// CDDA AUTO_PICKUP option (default false, options.cpp).
    pub enabled: bool,
    pub global: Vec<AutoPickupRule>,
    pub character: Vec<AutoPickupRule>,
}

impl AutoPickupState {
    pub fn rules(&self, scope: RuleScope) -> &Vec<AutoPickupRule> {
        match scope {
            RuleScope::Global => &self.global,
            RuleScope::Character => &self.character,
        }
    }
    pub fn rules_mut(&mut self, scope: RuleScope) -> &mut Vec<AutoPickupRule> {
        match scope {
            RuleScope::Global => &mut self.global,
            RuleScope::Character => &mut self.character,
        }
    }

    /// CDDA `auto_pickup_rules::check_item`: global rules
    /// then character rules; the last active matching rule
    /// decides. `Some(true)` whitelisted, `Some(false)`
    /// blacklisted, `None` no rule matched.
    pub fn check(&self, item_name: &str, material_names: &[String]) -> Option<bool> {
        let mut verdict = None;
        for rule in self.global.iter().chain(self.character.iter()) {
            if rule.active && rule.matches(item_name, material_names) {
                verdict = Some(!rule.exclude);
            }
        }
        verdict
    }

    /// CDDA `has_rule` (advanced_inv.cpp toggle): a
    /// character rule whose pattern equals the item name
    /// exactly (case-insensitive, same length).
    pub fn has_exact_character_rule(&self, item_name: &str) -> bool {
        self.character.iter().any(|r| {
            r.pattern.len() == item_name.len()
                && r.pattern.eq_ignore_ascii_case(item_name)
        })
    }

    /// Advinv `p` on (advanced_inv.cpp
    /// TOGGLE_AUTO_PICKUP): add the exact-name character
    /// include rule.
    pub fn add_exact_character_rule(&mut self, item_name: &str) {
        if !self.has_exact_character_rule(item_name) {
            self.character.push(AutoPickupRule::new(item_name));
        }
    }

    /// Advinv `p` off: remove the exact-name character
    /// rule (CDDA remove_rule by name).
    pub fn remove_exact_character_rule(&mut self, item_name: &str) {
        self.character.retain(|r| {
            !(r.pattern.len() == item_name.len()
                && r.pattern.eq_ignore_ascii_case(item_name))
        });
    }
}

// ---------------------------------------------------------
// Safemode (safemode_ui.h safemode_rule / safemode).
// ---------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attitude {
    Hostile,
    Neutral,
    Friendly,
    Any,
}

impl Attitude {
    pub fn label(self) -> &'static str {
        match self {
            Attitude::Hostile => "Hostile",
            Attitude::Neutral => "Neutral",
            Attitude::Friendly => "Friendly",
            Attitude::Any => "Any",
        }
    }
    /// CDDA safemode_ui.cpp CONFIRM on the attitude column.
    pub fn cycled(self) -> Attitude {
        match self {
            Attitude::Hostile => Attitude::Neutral,
            Attitude::Neutral => Attitude::Friendly,
            Attitude::Friendly => Attitude::Any,
            Attitude::Any => Attitude::Hostile,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeCategory {
    Hostile,
    Sound,
}

impl SafeCategory {
    pub fn label(self) -> &'static str {
        match self {
            SafeCategory::Hostile => "Hostile",
            SafeCategory::Sound => "Sound",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementMode {
    Walking,
    Driving,
    Both,
}

impl MovementMode {
    pub fn label(self) -> &'static str {
        match self {
            MovementMode::Walking => "Walking",
            MovementMode::Driving => "Driving",
            MovementMode::Both => "Both",
        }
    }
    pub fn cycled(self) -> MovementMode {
        match self {
            MovementMode::Walking => MovementMode::Driving,
            MovementMode::Driving => MovementMode::Both,
            MovementMode::Both => MovementMode::Walking,
        }
    }
    pub fn matches(self, driving: bool) -> bool {
        match self {
            MovementMode::Both => true,
            MovementMode::Walking => !driving,
            MovementMode::Driving => driving,
        }
    }
}

/// CDDA SAFEMODEPROXIMITY option default (options.cpp):
/// 0 = max view distance.
pub const SAFEMODE_PROXIMITY_DEFAULT: i32 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafemodeRule {
    pub pattern: String,
    pub active: bool,
    pub whitelist: bool,
    pub attitude: Attitude,
    pub proximity: i32,
    pub category: SafeCategory,
    pub movement: MovementMode,
}

impl SafemodeRule {
    /// CDDA ADD_RULE default: active blacklist Hostile,
    /// proximity from the option, Hostile category, Both.
    pub fn new(pattern: &str) -> Self {
        SafemodeRule {
            pattern: wildcard_trim_rule(pattern),
            active: true,
            whitelist: false,
            attitude: Attitude::Hostile,
            proximity: SAFEMODE_PROXIMITY_DEFAULT,
            category: SafeCategory::Hostile,
            movement: MovementMode::Both,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafemodeState {
    /// CDDA SAFEMODE option. CDDA defaults it true
    /// (options.cpp); the sim defaults it OFF (assistant
    /// default, declared in the module docs) so movement
    /// gates keep their meaning until `!` / `s` turns it on.
    pub enabled: bool,
    pub global: Vec<SafemodeRule>,
    pub character: Vec<SafemodeRule>,
    /// SAFE_MODE_STOP: a blacklisted hostile was spotted;
    /// movement/wait refuse until `!`, `'` or `~`.
    pub stop: bool,
    /// The stop warning prints once per stop episode
    /// (game.cpp warning_logged).
    pub warning_logged: bool,
    /// CDDA mostseen: blacklisted-hostile count at the
    /// last evaluation; the stop fires when it grows.
    pub mostseen: usize,
    /// `'` ignored creatures by entity id (bounded: the
    /// ignore lasts until the creature leaves view;
    /// CDDA's distance-based expiry is the remainder).
    pub ignored: HashSet<u64>,
    /// Name of the creature that triggered the stop (the
    /// `~` whitelist target, game.cpp last_whitelist).
    pub last_whitelist: String,
}

impl Default for SafemodeState {
    fn default() -> Self {
        SafemodeState {
            enabled: false,
            global: Vec::new(),
            character: Vec::new(),
            stop: false,
            warning_logged: false,
            mostseen: 0,
            ignored: HashSet::new(),
            last_whitelist: String::new(),
        }
    }
}

impl SafemodeState {
    pub fn rules(&self, scope: RuleScope) -> &Vec<SafemodeRule> {
        match scope {
            RuleScope::Global => &self.global,
            RuleScope::Character => &self.character,
        }
    }
    pub fn rules_mut(&mut self, scope: RuleScope) -> &mut Vec<SafemodeRule> {
        match scope {
            RuleScope::Global => &mut self.global,
            RuleScope::Character => &mut self.character,
        }
    }

    /// CDDA `safemode::empty`: no rules in either list —
    /// the manager is inactive and default processing
    /// applies (game.cpp mon_info).
    pub fn empty(&self) -> bool {
        self.global.is_empty() && self.character.is_empty()
    }

    /// CDDA ADD_DEFAULT_RULESET (safemode_ui.cpp): `*`
    /// blacklist Hostile at option proximity, then `*`
    /// whitelist Sound at proximity 5, both active/Both.
    pub fn add_default_ruleset(&mut self, scope: RuleScope) {
        let mut hostile = SafemodeRule::new("*");
        hostile.whitelist = false;
        let mut sound = SafemodeRule::new("*");
        sound.whitelist = true;
        sound.proximity = 5;
        sound.category = SafeCategory::Sound;
        let rules = self.rules_mut(scope);
        rules.push(hostile);
        rules.push(sound);
    }

    /// CDDA `safemode::check_monster` (safemode_ui.cpp),
    /// bounded to the sim's attitude model (every monster
    /// hostile; the caller passes the creature's attitude):
    /// global then character, later rules override; a
    /// whitelist rule only un-blacklists an earlier
    /// blacklist match. True = safemode processes this
    /// creature (blacklisted within proximity; proximity
    /// 0 = any distance).
    pub fn check_monster(
        &self,
        name: &str,
        attitude: Attitude,
        distance: i32,
        driving: bool,
    ) -> bool {
        let mut verdict: Option<(bool, i32)> = None;
        for rule in self.global.iter().chain(self.character.iter()) {
            if !rule.active
                || rule.category != SafeCategory::Hostile
                || !rule.movement.matches(driving)
                || !(rule.attitude == Attitude::Any || rule.attitude == attitude)
                || !wildcard_match(name, &rule.pattern)
            {
                continue;
            }
            if rule.whitelist {
                if let Some((true, _)) = verdict {
                    verdict = Some((false, rule.proximity));
                }
            } else {
                verdict = Some((true, rule.proximity));
            }
        }
        match verdict {
            Some((true, proximity)) => proximity == 0 || distance <= proximity,
            _ => false,
        }
    }
}

// ---------------------------------------------------------
// Auto-notes (auto_note.h auto_notes).
// ---------------------------------------------------------

/// One bounded auto-note category: a real CDDA map extra
/// (data/json/overmap/map_extras.json, autonote: true)
/// whose feature the sim can detect on visible tiles.
/// Detection predicates live in rules.rs
/// (`autonote_category_at`); the mapping is declared
/// there and in the manager footer.
#[derive(Debug, Clone, Copy)]
pub struct AutoNoteCategory {
    pub id: &'static str,
    pub name: &'static str,
    pub symbol: &'static str,
    pub color: &'static str,
    pub description: &'static str,
}

pub const AUTONOTE_CATEGORIES: &[AutoNoteCategory] = &[
    AutoNoteCategory {
        id: "mx_pond",
        name: "Pond",
        symbol: "p",
        color: "blue",
        description: "Small pond is here.",
    },
    AutoNoteCategory {
        id: "mx_grove",
        name: "Grove",
        symbol: "F",
        color: "light_green",
        description: "This area is covered with a single type of trees.",
    },
    AutoNoteCategory {
        id: "mx_shrubbery",
        name: "Shrubbery",
        symbol: "s",
        color: "light_green",
        description: "This area is covered with a single type of shrubs.",
    },
    AutoNoteCategory {
        id: "mx_clay_deposit",
        name: "Clay Deposit",
        symbol: "c",
        color: "brown",
        description: "Small clay deposit is here.",
    },
    AutoNoteCategory {
        id: "mx_sand_patch",
        name: "Sand patch",
        symbol: ".",
        color: "yellow",
        description: "Small patch of sand is here.",
    },
    AutoNoteCategory {
        id: "mx_burned_ground",
        name: "Burned Ground",
        symbol: ".",
        color: "light_gray",
        description: "Burned ground is here.",
    },
    AutoNoteCategory {
        id: "mx_casings",
        name: "Casings",
        symbol: "c",
        color: "dark_gray",
        description: "Several spent casings are here.",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoNotesState {
    /// CDDA AUTO_NOTES master option (default false).
    pub master_enabled: bool,
    /// CDDA AUTO_NOTES_MAP_EXTRAS option (default false);
    /// the manager's `s` toggles this one (auto_note.cpp
    /// SWITCH_AUTO_NOTE_OPTION) and closing prompts for
    /// the master when it is off.
    pub map_extras_enabled: bool,
    /// Character enabled set (auto_note.cpp
    /// character_enabled; default_initialize enables every
    /// autonote extra).
    pub character_enabled: HashSet<&'static str>,
    /// Global disabled set (global_enabled = not in here).
    pub global_disabled: HashSet<&'static str>,
    /// Discovered categories (set_discovered on sight);
    /// the manager lists only these.
    pub discovered: HashSet<&'static str>,
    /// Custom symbol+color per category, character scope.
    pub character_custom: HashMap<&'static str, (String, String)>,
    /// Custom symbol+color per category, global scope.
    pub global_custom: HashMap<&'static str, (String, String)>,
    /// Categories already noted per overmap cell, so the
    /// per-flush trigger writes each note once (CDDA
    /// writes when the extra is added/changed).
    pub noted: HashSet<([i32; 3], &'static str)>,
}

impl Default for AutoNotesState {
    fn default() -> Self {
        AutoNotesState {
            master_enabled: false,
            map_extras_enabled: false,
            character_enabled: AUTONOTE_CATEGORIES.iter().map(|c| c.id).collect(),
            global_disabled: HashSet::new(),
            discovered: HashSet::new(),
            character_custom: HashMap::new(),
            global_custom: HashMap::new(),
            noted: HashSet::new(),
        }
    }
}

impl AutoNotesState {
    pub fn enabled(&self, scope: RuleScope, id: &str) -> bool {
        match scope {
            RuleScope::Character => self.character_enabled.contains(id),
            RuleScope::Global => !self.global_disabled.contains(id),
        }
    }
    pub fn set_enabled(&mut self, scope: RuleScope, id: &'static str, on: bool) {
        match scope {
            RuleScope::Character => {
                if on {
                    self.character_enabled.insert(id);
                } else {
                    self.character_enabled.remove(id);
                }
            }
            RuleScope::Global => {
                if on {
                    self.global_disabled.remove(id);
                } else {
                    self.global_disabled.insert(id);
                }
            }
        }
    }
    /// Custom symbol/color for a category in a scope
    /// (character custom wins over global at note time,
    /// auto_note.cpp get_custom_symbol).
    pub fn custom(
        &self,
        scope: RuleScope,
        id: &str,
    ) -> Option<&(String, String)> {
        match scope {
            RuleScope::Character => self.character_custom.get(id),
            RuleScope::Global => self.global_custom.get(id),
        }
    }
    pub fn set_custom(
        &mut self,
        scope: RuleScope,
        id: &'static str,
        custom: Option<(String, String)>,
    ) {
        let map = match scope {
            RuleScope::Character => &mut self.character_custom,
            RuleScope::Global => &mut self.global_custom,
        };
        match custom {
            Some(c) => {
                map.insert(id, c);
            }
            None => {
                map.remove(id);
            }
        }
    }
    /// Note text in CDDA's shape (overmap.cpp
    /// add_extra_note): `{symbol}:{color};<color_yellow>
    /// {name}</color>: <color_white>{description}</color>`.
    pub fn note_text(&self, cat: &AutoNoteCategory) -> String {
        let (symbol, color) = self
            .custom(RuleScope::Character, cat.id)
            .or_else(|| self.custom(RuleScope::Global, cat.id))
            .map(|(s, c)| (s.as_str(), c.as_str()))
            .unwrap_or((cat.symbol, cat.color));
        format!(
            "{symbol}:{color};<color_yellow>{}</color>: <color_white>{}</color>",
            cat.name, cat.description
        )
    }
}

// ---------------------------------------------------------
// Distraction (distraction_manager.cpp / uistate.h).
// ---------------------------------------------------------

/// The 15 CDDA distraction rows in manager order, with
/// their header descriptions (distraction_manager.cpp).
pub const DISTRACTIONS: &[(&str, &str)] = &[
    ("Noise", "Interrupt activity when hearing a noise."),
    ("Pain", "Interrupt activity when feeling pain."),
    ("Attack", "Interrupt activity when attacked."),
    (
        "Hostile is dangerously close",
        "Interrupt activity when a hostile is within 5 tiles.",
    ),
    (
        "Hostile spotted",
        "Interrupt activity when spotting a hostile.",
    ),
    (
        "Conversation",
        "Interrupt activity when someone starts a conversation with you.",
    ),
    ("Asthma", "Interrupt activity during an asthma attack."),
    (
        "Dangerous field",
        "Interrupt activity while standing in a dangerous field.",
    ),
    (
        "Weather change",
        "Interrupt activity when weather changes to dangerous.",
    ),
    (
        "Hunger",
        "Interrupt activity when at risk of starving.",
    ),
    (
        "Thirst",
        "Interrupt activity when dangerously dehydrated.",
    ),
    (
        "Temperature",
        "Interrupt activity when temperature is very high or low.",
    ),
    (
        "Mutation",
        "Interrupt activity when gaining or losing a mutation.",
    ),
    (
        "Asphyxiation",
        "Interrupt activity when unable to breathe.",
    ),
    (
        "Withdrawal",
        "Interrupt activity when suffering from withdrawals.",
    ),
];

/// Index of the hostile-spotted distraction — the one
/// with a sim consumer (the safemode stop, game.cpp
/// mon_info). The rest are declared state-only.
pub const DISTRACTION_HOSTILE_SPOTTED: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistractionState {
    /// Per-row enabled flags; CDDA defaults all on
    /// (uistate.h).
    pub enabled: [bool; 15],
    /// The Toggle-all row's own flag (uistate
    /// distraction_all): toggling it flips this and sets
    /// every row to it (distraction_manager.cpp).
    pub toggle_all: bool,
}

impl Default for DistractionState {
    fn default() -> Self {
        DistractionState { enabled: [true; 15], toggle_all: true }
    }
}

// ---------------------------------------------------------
// Colors (color.cpp load_default / show_gui, colors.json,
// color_templates/, color_themes/).
// ---------------------------------------------------------

/// The 16 base palette slots in colors.json order.
pub const BASE_COLOR_NAMES: &[&str] = &[
    "BLACK", "RED", "GREEN", "BROWN", "BLUE", "MAGENTA", "CYAN", "GRAY",
    "DGRAY", "LRED", "LGREEN", "YELLOW", "LBLUE", "LMAGENTA", "LCYAN",
    "WHITE",
];

/// One bounded color row: a `c_*` name and the base
/// palette slot its foreground resolves through
/// (color.cpp load_default pairs; background is BLACK).
/// The `i_*` invert row swaps fg/bg.
#[derive(Debug, Clone, Copy)]
pub struct ColorDef {
    pub name: &'static str,
    pub base: &'static str,
}

/// The 16 `c_*` rows (alphabetical, CDDA's map order in
/// show_gui). `c_magenta`/`c_pink` follow color.cpp:
/// magenta = MAGENTA, pink = LMAGENTA.
pub const COLOR_DEFS: &[ColorDef] = &[
    ColorDef { name: "c_black", base: "BLACK" },
    ColorDef { name: "c_blue", base: "BLUE" },
    ColorDef { name: "c_brown", base: "BROWN" },
    ColorDef { name: "c_cyan", base: "CYAN" },
    ColorDef { name: "c_dark_gray", base: "DGRAY" },
    ColorDef { name: "c_green", base: "GREEN" },
    ColorDef { name: "c_light_blue", base: "LBLUE" },
    ColorDef { name: "c_light_cyan", base: "LCYAN" },
    ColorDef { name: "c_light_gray", base: "GRAY" },
    ColorDef { name: "c_light_green", base: "LGREEN" },
    ColorDef { name: "c_light_red", base: "LRED" },
    ColorDef { name: "c_magenta", base: "MAGENTA" },
    ColorDef { name: "c_pink", base: "LMAGENTA" },
    ColorDef { name: "c_red", base: "RED" },
    ColorDef { name: "c_white", base: "WHITE" },
    ColorDef { name: "c_yellow", base: "YELLOW" },
];

/// All bounded row names: the `c_*` block then the `i_*`
/// inverts, alphabetical within each (CDDA sorts the
/// whole map; `c_` < `i_` keeps the blocks together).
pub fn color_row_names() -> Vec<String> {
    let mut names: Vec<String> =
        COLOR_DEFS.iter().map(|d| d.name.to_string()).collect();
    names.extend(
        COLOR_DEFS
            .iter()
            .map(|d| format!("i_{}", &d.name[2..])),
    );
    names
}

fn base_slot(name: &str) -> Option<usize> {
    BASE_COLOR_NAMES.iter().position(|&n| n == name)
}

/// One embedded base theme (data/raw/color_themes/*.json,
/// verbatim RGB in BASE_COLOR_NAMES order). Bounded set:
/// default + green + white + dark + high-contrast of the
/// 26 shipped files; the rest are the named remainder.
pub struct BaseTheme {
    pub file: &'static str,
    pub rgb: [[u8; 3]; 16],
}

pub const BASE_THEMES: &[BaseTheme] = &[
    BaseTheme {
        file: "base_colors-default.json",
        rgb: [
            [0, 0, 0], [255, 0, 0], [0, 110, 0], [97, 56, 28],
            [10, 10, 220], [139, 58, 98], [0, 150, 180], [150, 150, 150],
            [99, 99, 99], [255, 150, 150], [0, 255, 0], [255, 255, 0],
            [100, 100, 255], [254, 0, 254], [0, 240, 255], [255, 255, 255],
        ],
    },
    BaseTheme {
        file: "base_colors-dark.json",
        rgb: [
            [56, 59, 65], [206, 66, 83], [48, 136, 83], [183, 93, 24],
            [0, 0, 0], [138, 108, 164], [6, 133, 136], [184, 186, 188],
            [115, 116, 155], [255, 158, 138], [123, 203, 123],
            [212, 182, 52], [74, 115, 221], [247, 156, 188],
            [58, 206, 192], [255, 255, 255],
        ],
    },
    BaseTheme {
        file: "base_colors-green.json",
        rgb: [
            [4, 10, 4], [80, 175, 0], [0, 175, 0], [20, 175, 10],
            [0, 140, 40], [0, 150, 0], [0, 175, 80], [40, 175, 40],
            [20, 80, 20], [150, 255, 0], [0, 200, 0], [40, 255, 20],
            [0, 200, 80], [0, 175, 0], [0, 255, 160], [80, 255, 80],
        ],
    },
    BaseTheme {
        file: "base_colors-high-contrast.json",
        rgb: [
            [0, 0, 0], [255, 38, 38], [30, 179, 30], [191, 97, 34],
            [0, 0, 255], [185, 96, 131], [13, 166, 196], [177, 177, 177],
            [125, 125, 125], [255, 126, 126], [0, 255, 0], [255, 255, 0],
            [137, 172, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255],
        ],
    },
    BaseTheme {
        file: "base_colors-white.json",
        rgb: [
            [255, 255, 255], [245, 0, 0], [90, 200, 90], [180, 180, 0],
            [170, 190, 255], [139, 58, 98], [0, 95, 115], [85, 90, 105],
            [120, 90, 90], [180, 0, 0], [0, 180, 0], [170, 90, 0],
            [0, 0, 180], [180, 0, 180], [0, 90, 180], [30, 30, 30],
        ],
    },
];

/// One embedded template (data/raw/color_templates/*.json,
/// verbatim): (name, custom, invertcustom) triples with
/// empty = unset. Both shipped templates are embedded.
pub struct ColorTemplate {
    pub file: &'static str,
    pub entries: &'static [(&'static str, &'static str, &'static str)],
}

pub const COLOR_TEMPLATES: &[ColorTemplate] = &[
    ColorTemplate {
        file: "default.json",
        entries: &[],
    },
    ColorTemplate {
        file: "no_bright_background.json",
        entries: &[
            ("i_light_gray", "", "c_white"),
            ("c_pink", "", "i_magenta"),
            ("c_light_red", "", "i_red"),
            ("c_light_cyan", "", "i_cyan"),
            ("c_white", "", "i_light_gray"),
            ("c_light_blue", "", "i_blue"),
            ("c_yellow", "", "i_brown"),
            ("c_dark_gray", "", "i_light_gray"),
            ("c_light_green", "", "i_green"),
            ("i_white", "i_light_gray", ""),
            ("i_dark_gray", "i_light_gray", ""),
            ("i_light_red", "i_red", ""),
            ("i_light_green", "i_green", ""),
            ("i_light_blue", "i_blue", ""),
            ("i_light_cyan", "i_cyan", ""),
            ("i_pink", "i_magenta", ""),
            ("i_yellow", "i_brown", ""),
            ("c_light_gray", "c_white", ""),
        ],
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorState {
    /// Loaded base theme file (LOAD_BASE_COLORS); the
    /// default theme is the identity (no grid remap).
    pub base_theme: &'static str,
    /// Custom normal overrides by row name (color.cpp
    /// name_custom).
    pub custom: HashMap<String, String>,
    /// Custom invert overrides by row name
    /// (name_invert_custom).
    pub invert_custom: HashMap<String, String>,
}

impl Default for ColorState {
    fn default() -> Self {
        ColorState {
            base_theme: "base_colors-default.json",
            custom: HashMap::new(),
            invert_custom: HashMap::new(),
        }
    }
}

impl ColorState {
    pub fn theme(&self) -> &'static BaseTheme {
        BASE_THEMES
            .iter()
            .find(|t| t.file == self.base_theme)
            .unwrap_or(&BASE_THEMES[0])
    }

    pub fn is_default(&self) -> bool {
        self.base_theme == "base_colors-default.json"
            && self.custom.is_empty()
            && self.invert_custom.is_empty()
    }

    /// Default fg/bg of a row name under the loaded theme,
    /// before custom overrides: `c_X` = base fg on BLACK,
    /// `i_X` = BLACK on base.
    pub fn default_pair(&self, name: &str) -> Option<([u8; 4], [u8; 4])> {
        let def = COLOR_DEFS.iter().find(|d| {
            d.name == name || format!("i_{}", &d.name[2..]) == name
        })?;
        let theme = self.theme();
        let base = theme.rgb[base_slot(def.base)?];
        let black = theme.rgb[base_slot("BLACK")?];
        let fg = [base[0], base[1], base[2], 255];
        let bg = [black[0], black[1], black[2], 255];
        if name.starts_with("i_") {
            Some((bg, fg))
        } else {
            Some((fg, bg))
        }
    }

    /// Resolved fg/bg of a row: custom override replaces
    /// the whole pair (color.cpp get_custom_color), invert
    /// override replaces the invert pair. One level of
    /// indirection, as CDDA resolves.
    pub fn resolved_pair(&self, name: &str, invert: bool) -> Option<([u8; 4], [u8; 4])> {
        let map = if invert { &self.invert_custom } else { &self.custom };
        if let Some(target) = map.get(name) {
            return self.default_pair(target);
        }
        self.default_pair(name)
    }

    /// LOAD_TEMPLATE (color.cpp): clear overrides, apply
    /// the template's triples (rows outside the bounded
    /// set are kept as state; they resolve only if named
    /// in the bounded rows).
    pub fn load_template(&mut self, template: &ColorTemplate) {
        self.custom.clear();
        self.invert_custom.clear();
        for (name, custom, invert) in template.entries {
            if !custom.is_empty() {
                self.custom.insert(name.to_string(), custom.to_string());
            }
            if !invert.is_empty() {
                self.invert_custom
                    .insert(name.to_string(), invert.to_string());
            }
        }
    }
}
