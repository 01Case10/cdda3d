//! Zones (Classic-menus slice 7): real zone state behind
//! CDDA's `Y` (DEFAULTMODE `zones` -> `game::zones_manager`,
//! src/game.cpp; zone model src/clzones.cpp `zone_data` /
//! `zone_manager`, types data/json/loot_zones.json +
//! zones.json imported as the defs `zone_types` table).
//!
//! DECLARED MODEL: a zone is the bounded record CDDA's
//! manager manipulates — stable id, type id, name, rect
//! start/end, enabled, personal (rect stored RELATIVE to
//! the player, so the zone moves with them —
//! query_personal_position), displayed (is_displayed, the
//! map-overlay toggle), faction id (always
//! `your_followers` in normal play: CHANGE_FACTION is
//! registered only in debug_mode, game.cpp), vehicle flag
//! (always false: vehicle zones come from vehicle design
//! the sim does not have — declared, never faked), and an
//! options payload for the option-bearing types
//! (clzones.cpp zone_options::create): loot filter mark
//! (LOOT_CUSTOM / LOOT_ITEM_GROUP), farm seed mark
//! (FARM_PLOT), blueprint construction-group mark
//! (CONSTRUCTION_BLUEPRINT), unload mark (UNLOAD_ALL),
//! ignore-contents (AUTO_EAT / AUTO_DRINK / DISASSEMBLE /
//! SOURCE_FIREWOOD — ignorable_zone_types).
//!
//! HONORED vs STATE-ONLY (never faked): every visible
//! type can be created / edited / reordered / enabled /
//! display-toggled as real state, shown on the overmap
//! (displayed zones publish a marker cell; SHOW_ZONE_ON_MAP
//! centers the overmap on the zone), and queried by
//! containment ([`ZoneState::contains_enabled`] — the
//! NO_AUTO_PICKUP predicate). Behavioral effects are
//! STATE-ONLY with named remainders: the sim has no
//! loot-sorting / basecamp / farming / mining / NPC /
//! vehicle-patrol activities and no auto-pickup behavior
//! yet (slice 3's toggle state is the seam), so no zone
//! type drives world behavior in this slice. The
//! containment query is the seam those systems will read.

/// CDDA MAX_VIEW_DISTANCE (map_scale_constants.h:
/// SEEX * HALF_MAPSIZE = 12 * 5): the zones manager hides
/// zones whose center is farther than this (rl_dist)
/// unless SHOW_ALL_ZONES is on.
pub const MAX_VIEW_DISTANCE: i32 = 60;

/// The faction whose zones the manager shows in normal
/// play (game.cpp: `faction_id zones_faction( your_fac )`;
/// CHANGE_FACTION is debug-only).
pub const ZONES_FACTION: &str = "your_followers";

/// Option payload for the option-bearing zone types
/// (clzones.cpp zone_options subclasses), bounded to the
/// fields the creation/edit query collects here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZoneOptions {
    /// loot_options / unload_options mark: the custom
    /// filter text. plot_options seed item id.
    /// blueprint_options construction group id.
    pub mark: String,
    /// ignorable_options ignore_contents.
    pub ignore_contents: bool,
}

impl ZoneOptions {
    /// CDDA `has_options()` (zone_options::create): which
    /// types carry an options query at all.
    pub fn has_options(type_id: &str) -> bool {
        matches!(
            type_id,
            "FARM_PLOT"
                | "CONSTRUCTION_BLUEPRINT"
                | "LOOT_CUSTOM"
                | "LOOT_ITEM_GROUP"
                | "UNLOAD_ALL"
                | "AUTO_EAT"
                | "AUTO_DRINK"
                | "DISASSEMBLE"
                | "SOURCE_FIREWOOD"
        )
    }

    /// The creation/edit prompt for this type's options,
    /// or None when the type has no options query. The
    /// ignorable types ask a yes/no (query_ignorable);
    /// the mark types ask one text line (bounded reading
    /// of query_loot / query_seed / query_con /
    /// query_unload — declared in the slice report).
    pub fn prompt(type_id: &str) -> Option<(&'static str, bool)> {
        // (title, is_yes_no)
        Some(match type_id {
            "LOOT_CUSTOM" | "LOOT_ITEM_GROUP" => ("Loot filter:", false),
            "FARM_PLOT" => ("Seed item id:", false),
            "CONSTRUCTION_BLUEPRINT" => ("Construction group id:", false),
            "UNLOAD_ALL" => ("Unload filter:", false),
            "AUTO_EAT" | "AUTO_DRINK" | "DISASSEMBLE" | "SOURCE_FIREWOOD" => {
                ("Ignore contents?", true)
            }
            _ => return None,
        })
    }

    /// CDDA `get_descriptions()` rows for the manager's
    /// options pane, bounded to the stored fields.
    pub fn descriptions(&self, type_id: &str) -> Vec<(String, String)> {
        match type_id {
            "LOOT_CUSTOM" | "LOOT_ITEM_GROUP" => {
                vec![("Filter".to_string(), self.mark.clone())]
            }
            "FARM_PLOT" => vec![("Seed".to_string(), self.mark.clone())],
            "CONSTRUCTION_BLUEPRINT" => {
                vec![("Construction".to_string(), self.mark.clone())]
            }
            "UNLOAD_ALL" => vec![("Unload".to_string(), self.mark.clone())],
            "AUTO_EAT" | "AUTO_DRINK" | "DISASSEMBLE" | "SOURCE_FIREWOOD" => {
                vec![(
                    "Ignore contents".to_string(),
                    if self.ignore_contents { "yes" } else { "no" }.to_string(),
                )]
            }
            _ => Vec::new(),
        }
    }
}

/// One bounded zone record (clzones.cpp zone_data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// Stable id, never reused in the session.
    pub id: u32,
    pub type_id: String,
    pub name: String,
    /// Rect corners, min/max normalized per axis.
    /// Absolute for normal zones; RELATIVE to the player
    /// for personal zones (CDDA stores them so).
    pub start: [i32; 3],
    pub end: [i32; 3],
    pub enabled: bool,
    pub personal: bool,
    /// is_displayed: the map-overlay marker toggle
    /// (TOGGLE_ZONE_DISPLAY).
    pub displayed: bool,
    pub faction: String,
    /// Always false in this slice (declared above).
    pub is_vehicle: bool,
    pub options: ZoneOptions,
}

impl Zone {
    /// Absolute rect corners: personal zones resolve
    /// against the player's current position.
    pub fn abs_rect(&self, player: [i32; 3]) -> ([i32; 3], [i32; 3]) {
        if self.personal {
            (
                [
                    player[0] + self.start[0],
                    player[1] + self.start[1],
                    player[2] + self.start[2],
                ],
                [
                    player[0] + self.end[0],
                    player[1] + self.end[1],
                    player[2] + self.end[2],
                ],
            )
        } else {
            (self.start, self.end)
        }
    }

    /// CDDA get_center_point: rect midpoint.
    pub fn center(&self, player: [i32; 3]) -> [i32; 3] {
        let (s, e) = self.abs_rect(player);
        [
            (s[0] + e[0]) / 2,
            (s[1] + e[1]) / 2,
            (s[2] + e[2]) / 2,
        ]
    }

    pub fn contains(&self, player: [i32; 3], pos: [i32; 3]) -> bool {
        let (s, e) = self.abs_rect(player);
        (s[0]..=e[0]).contains(&pos[0])
            && (s[1]..=e[1]).contains(&pos[1])
            && (s[2]..=e[2]).contains(&pos[2])
    }
}

/// World-side zone state: zones in manager order (the
/// list order MOVE_ZONE_UP/DOWN swaps within).
#[derive(Debug, Clone, Default)]
pub struct ZoneState {
    pub zones: Vec<Zone>,
    next_id: u32,
}

impl ZoneState {
    /// Add a zone (mgr.add): enabled, displayed, the
    /// player's faction. Returns its id.
    pub fn add(
        &mut self,
        name: String,
        type_id: String,
        personal: bool,
        start: [i32; 3],
        end: [i32; 3],
        options: ZoneOptions,
    ) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.zones.push(Zone {
            id,
            type_id,
            name,
            start,
            end,
            enabled: true,
            personal,
            displayed: true,
            faction: ZONES_FACTION.to_string(),
            is_vehicle: false,
            options,
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Zone> {
        self.zones.iter_mut().find(|z| z.id == id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.zones.len();
        self.zones.retain(|z| z.id != id);
        self.zones.len() != before
    }

    /// Swap a zone with its neighbour in manager order
    /// (mgr.swap); false at the ends (no wrap, CDDA).
    pub fn swap(&mut self, id: u32, dir: i32) -> bool {
        let Some(i) = self.zones.iter().position(|z| z.id == id) else {
            return false;
        };
        let j = i as i32 + dir;
        if j < 0 || j as usize >= self.zones.len() {
            return false;
        }
        self.zones.swap(i, j as usize);
        true
    }

    /// The manager's shown list (game.cpp get_zones):
    /// shown faction only, hidden types filtered (normal
    /// mode), and — unless show_all — center within
    /// MAX_VIEW_DISTANCE rl_dist of the player. Ids in
    /// manager order.
    pub fn shown_ids(
        &self,
        reg: &crate::defs::DefRegistry,
        player: [i32; 3],
        show_all: bool,
    ) -> Vec<u32> {
        self.zones
            .iter()
            .filter(|z| z.faction == ZONES_FACTION)
            .filter(|z| {
                !reg.zone_type(&z.type_id).is_some_and(|t| t.hidden)
            })
            .filter(|z| {
                if show_all {
                    return true;
                }
                let c = z.center(player);
                rl_dist(player, c) <= MAX_VIEW_DISTANCE
            })
            .map(|z| z.id)
            .collect()
    }

    /// Containment query for zone effects: is `pos`
    /// inside any ENABLED zone of `type_id`? The seam
    /// NO_AUTO_PICKUP and friends will read when their
    /// behaviors land (declared state-only until then).
    pub fn contains_enabled(
        &self,
        type_id: &str,
        player: [i32; 3],
        pos: [i32; 3],
    ) -> bool {
        self.zones.iter().any(|z| {
            z.enabled && z.type_id == type_id && z.contains(player, pos)
        })
    }
}

/// CDDA rl_dist: Chebyshev distance in 3D.
pub fn rl_dist(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0])
        .abs()
        .max((a[1] - b[1]).abs())
        .max((a[2] - b[2]).abs())
}

/// CDDA direction_name_short(direction_from(a, b)): the
/// 8-way compass label the manager prints beside the
/// distance. Same tile reads "--" upstream's NONE case
/// bounded here as "here" is NOT invented: CDDA prints
/// the direction of a zero vector as north-east-ish via
/// atan2(0,0)=0; the bounded reading prints "--".
pub fn direction_short(from: [i32; 3], to: [i32; 3]) -> &'static str {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    if dx == 0 && dy == 0 {
        return "--";
    }
    // Octant by dominant axis ratio (CDDA direction_from
    // uses atan2 sectors of 45 degrees).
    let ax = dx.abs();
    let ay = dy.abs();
    if ax > ay * 2 {
        if dx > 0 { "E" } else { "W" }
    } else if ay > ax * 2 {
        if dy > 0 { "S" } else { "N" }
    } else {
        match (dx > 0, dy > 0) {
            (true, true) => "SE",
            (true, false) => "NE",
            (false, true) => "SW",
            (false, false) => "NW",
        }
    }
}
