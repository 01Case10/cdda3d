//! Factions (Classic-menus slice 5): bounded faction
//! state behind CDDA's `#` (DEFAULTMODE `factions` ->
//! `faction_manager::display`, src/faction.cpp) and its
//! FACTION_MANAGER input context (navigate_ui_list,
//! leftright, NEXT_TAB/PREV_TAB, CONFIRM, QUIT,
//! HELP_KEYBINDINGS — faction.cpp display()).
//!
//! DECLARED MODEL: the sim has no NPCs, camps, lore
//! snippets or creature-recording yet, so YOUR FACTION /
//! YOUR FOLLOWERS / LORE / CREATURES read CDDA's own
//! empty lines over real empty lists. OTHER FACTIONS is
//! real: the full 0.I-1 faction set seeded from
//! `data/json/npcs/factions.json` (24 factions, fields
//! transcribed verbatim below — the defs importer has no
//! faction kind and adding one is a proto/importer change,
//! so the seed is a declared transcription, not an
//! import). CDDA lists only `known_by_u` factions other
//! than `your_followers`; opinion (`likes_u` /
//! `respects_u` / `trusts_u`, faction.h faction_template)
//! is live mutable state other systems adjust through
//! `World::adjust_faction_opinion` /
//! `World::set_faction_known` (the NPC-dialogue slice's
//! seam). Relations, price rules, food supply, currency
//! and epilogues are not modelled (named gaps; nothing
//! reads them yet).
//!
//! Note (research correction): CHANGE_FACTION (`F`,
//! "Change shown faction") is a ZONES_MANAGER binding in
//! 0.I-1 keybindings.json, not a factions-screen key;
//! the FACTIONS context carries only
//! SCROLL_MISSION_INFO_UP/DOWN (`[`/`]`, camp mission
//! info — no camps, so unbound here, declared).

/// One faction (CDDA `faction`/`faction_template`
/// bounded subset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Faction {
    pub id: String,
    pub name: String,
    pub description: String,
    /// CDDA opinion axes (faction.h): attitude ranking
    /// reads `likes_u` (fac_ranking_text).
    pub likes_u: i32,
    pub respects_u: i32,
    pub trusts_u: i32,
    pub known_by_u: bool,
    pub size: i32,
    pub power: i32,
    pub wealth: i64,
}

/// CDDA `fac_ranking_text` (faction.cpp), verbatim
/// thresholds: the OTHER FACTIONS detail line
/// "Attitude to you: %s".
pub fn fac_ranking_text(val: i32) -> &'static str {
    if val <= -100 {
        "Archenemy"
    } else if val <= -80 {
        "Wanted Dead"
    } else if val <= -60 {
        "Enemy of the People"
    } else if val <= -40 {
        "Wanted Criminal"
    } else if val <= -20 {
        "Not Welcome"
    } else if val <= -10 {
        "Pariah"
    } else if val <= -5 {
        "Disliked"
    } else if val >= 100 {
        "Hero"
    } else if val >= 80 {
        "Idol"
    } else if val >= 60 {
        "Beloved"
    } else if val >= 40 {
        "Highly Valued"
    } else if val >= 20 {
        "Valued"
    } else if val >= 10 {
        "Well-Liked"
    } else if val >= 5 {
        "Liked"
    } else {
        "Neutral"
    }
}

struct FactionSeed {
    id: &'static str,
    name: &'static str,
    likes_u: i32,
    respects_u: i32,
    known_by_u: bool,
    size: i32,
    power: i32,
    wealth: i64,
    description: &'static str,
}

/// The 0.I-1 faction set, transcribed from
/// data/json/npcs/factions.json (file order).
/// `trusts_u` is absent from the JSON for every faction
/// and defaults to 0 (faction_template ctor).
const FACTION_SEEDS: &[FactionSeed] = &[
    FactionSeed { id: "your_followers", name: "Your Followers", likes_u: 60, respects_u: 60, known_by_u: true, size: 1, power: 100, wealth: 0, description: "The survivors who have entrusted you with their well-being.  If morale drops, poor performance and mutiny may become issues." },
    FactionSeed { id: "amf", name: "AMF", likes_u: -60, respects_u: -60, known_by_u: false, size: 1, power: 100, wealth: 0, description: "The survivors who formerly entrusted you with their well-being, but have now mutinied because of your abuse and incompetence.  They will kill you if they can." },
    FactionSeed { id: "robofac", name: "Hub 01", likes_u: -200, respects_u: 0, known_by_u: false, size: 100, power: 100, wealth: 100000000, description: "The surviving staff of Hub 01, a pre-Cataclysm research lab.  They rarely leave their lab, if at all, and rely on their robots and advanced technology to survive." },
    FactionSeed { id: "robofac_auxiliaries", name: "Hub 01 Ancilla", likes_u: 15, respects_u: 15, known_by_u: false, size: 70, power: 100, wealth: 75000, description: "A loose association of skilled wastelanders, traders, mercenaries and scouts.  All working on behalf of Hub 01, for their own reasons." },
    FactionSeed { id: "balthazar_fac", name: "Balthazar", likes_u: 0, respects_u: 0, known_by_u: false, size: 20, power: 10, wealth: 50000, description: "A mysterious figure who operates out of a bunker.  They're trying to restore some semblance of infrastructure." },
    FactionSeed { id: "old_guard", name: "The Old Guard", likes_u: 15, respects_u: 15, known_by_u: false, size: 100, power: 100, wealth: 100000000, description: "The remains of the federal government.  The extent of their strength is unknown but squads of patrolling soldiers have been seen under their banner." },
    FactionSeed { id: "free_merchants", name: "The Free Merchants", likes_u: 30, respects_u: 30, known_by_u: false, size: 100, power: 100, wealth: 75000000, description: "A conglomeration of entrepreneurs and businessmen that stand together to hammer-out an existence through trade and industry." },
    FactionSeed { id: "lobby_beggars", name: "The Beggars in the Lobby", likes_u: 0, respects_u: 0, known_by_u: false, size: 5, power: 0, wealth: 100, description: "A collection of mentally and physically disadvantaged survivors who beg for food in the Evac Center lobby." },
    FactionSeed { id: "tacoma_commune", name: "The Tacoma Commune", likes_u: 30, respects_u: 30, known_by_u: false, size: 100, power: 100, wealth: 10000000, description: "An outpost started by the Free Merchants to provide a source of food and raw materials." },
    FactionSeed { id: "isolated_artisans", name: "Isolated Artisans", likes_u: 10, respects_u: 0, known_by_u: false, size: 2, power: 5, wealth: 100000, description: "A couple of talented artisans in the country." },
    FactionSeed { id: "marloss", name: "Marloss Evangelists", likes_u: 15, respects_u: 0, known_by_u: false, size: 100, power: 100, wealth: 25000, description: "Diverse bands, congregations and organizations with the common goal of preaching human survival through symbiosis with fungaloids." },
    FactionSeed { id: "no_faction", name: "No Faction", likes_u: 0, respects_u: 0, known_by_u: false, size: 1, power: 1, wealth: 1, description: "A lone wolf, not aligned with any faction." },
    FactionSeed { id: "wasteland_scavengers", name: "The Wasteland Scavengers", likes_u: 0, respects_u: 0, known_by_u: false, size: 100, power: 100, wealth: 2500000, description: "Autonomous bands or individuals who make their living raiding the ruins of the old-world for gear and provisions." },
    FactionSeed { id: "hells_raiders", name: "Hell's Raiders", likes_u: -25, respects_u: -25, known_by_u: false, size: 100, power: 100, wealth: 45000000, description: "The largest gang of hooligans and bandits that preys upon other survivors.  Even if you have no gear, there is always a need for slaves and fresh meat." },
    FactionSeed { id: "slaves", name: "Enslaved individuals", likes_u: 0, respects_u: 0, known_by_u: false, size: 1, power: 1, wealth: 1, description: "Individuals who have been enslaved or held prisoner for a long period of time, for various reasons." },
    FactionSeed { id: "apis_hive", name: "Mutants Bees", likes_u: -25, respects_u: -25, known_by_u: false, size: 1, power: 10, wealth: 0, description: "Mutant bees who hate everyone." },
    FactionSeed { id: "isherwood_family", name: "Isherwood family", likes_u: 30, respects_u: 20, known_by_u: false, size: 7, power: 10, wealth: 75000, description: "A small family surviving on their generational land." },
    FactionSeed { id: "gods_community", name: "New England Church Community", likes_u: 30, respects_u: 20, known_by_u: false, size: 25, power: 20, wealth: 82500, description: "A small group of churchgoers that formed a community in the woods.  They welcome anyone in their faction, but hate the unnatural." },
    FactionSeed { id: "lapin", name: "Rabbit Enthusiasts", likes_u: 30, respects_u: 20, known_by_u: false, size: 1, power: 1, wealth: 82500, description: "Mr. Lapin and any acolytes he may have gathered in the apocalypse." },
    FactionSeed { id: "fisherman_family", name: "Fisherman Family", likes_u: 0, respects_u: 0, known_by_u: false, size: 3, power: 3, wealth: 20000, description: "A small family trying to survive in this new world." },
    FactionSeed { id: "prisoners", name: "Prisoners", likes_u: 0, respects_u: 0, known_by_u: true, size: 100, power: 100, wealth: 45000000, description: "Former prisoners who got their freedom during the apocalypse." },
    FactionSeed { id: "exodii", name: "The Exodii", likes_u: 30, respects_u: 30, known_by_u: false, size: 100, power: 100, wealth: 75000000, description: "A tribe of scavengers and survivors that have been through this before, and sacrificed what they must to make it through." },
    FactionSeed { id: "the_great_library", name: "The Great Library", likes_u: 30, respects_u: 30, known_by_u: false, size: 100, power: 100, wealth: 25000000, description: "A group of academics and other survivors that stand together to preserve and spread knowledge of the world." },
    FactionSeed { id: "GM_militia_faction", name: "Grey Moose Militia Community", likes_u: 0, respects_u: 0, known_by_u: false, size: 3, power: 3, wealth: 20000, description: "A small community of survivors who retreated to a remote lodge." },
];

/// World-side faction state.
#[derive(Debug, Clone)]
pub struct FactionState {
    pub factions: Vec<Faction>,
}

impl Default for FactionState {
    fn default() -> Self {
        Self::seeded()
    }
}

impl FactionState {
    pub fn seeded() -> FactionState {
        FactionState {
            factions: FACTION_SEEDS
                .iter()
                .map(|s| Faction {
                    id: s.id.to_string(),
                    name: s.name.to_string(),
                    description: s.description.to_string(),
                    likes_u: s.likes_u,
                    respects_u: s.respects_u,
                    trusts_u: 0,
                    known_by_u: s.known_by_u,
                    size: s.size,
                    power: s.power,
                    wealth: s.wealth,
                })
                .collect(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&Faction> {
        self.factions.iter().find(|f| f.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Faction> {
        self.factions.iter_mut().find(|f| f.id == id)
    }

    /// Display name for a faction id (mission detail's
    /// "Faction: %s"); unknown ids read as themselves —
    /// a mission may name a faction the seed lacks.
    pub fn display_name(&self, id: &str) -> String {
        self.get(id).map_or_else(|| id.to_string(), |f| f.name.clone())
    }

    /// CDDA OTHER FACTIONS list: known factions other
    /// than your_followers, name-sorted for a stable
    /// cursor (CDDA iterates its faction map; the sim's
    /// seed order is file order, so sorting is the
    /// declared deterministic presentation).
    pub fn known_others(&self) -> Vec<&Faction> {
        let mut out: Vec<&Faction> = self
            .factions
            .iter()
            .filter(|f| f.known_by_u && f.id != "your_followers")
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}
