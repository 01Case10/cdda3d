//! NPCs + dialogue (Classic-menus slice 11): bounded NPC
//! state behind CDDA's `C` chat (DEFAULTMODE `chat` ->
//! `game::chat`, src/npctalk.cpp) and the dialogue window
//! (DIALOGUE_CHOOSE_RESPONSE context, src/dialogue_win.cpp +
//! `dialogue::opt` in npctalk.cpp).
//!
//! DECLARED MODEL: CDDA NPCs are full Characters with classes,
//! chatbins, needs, rules, activities and a JSON talk-topic
//! corpus (data/json/npcs/**). The sim has none of that
//! machinery, so an NPC here is the bounded record the menus
//! and rules need, seeded by scene `[[npc]]` tables:
//! name, faction id (factions.rs seed ids), the CDDA opinion
//! axes (`npc_opinion`, src/npc_opinion.h: trust / fear /
//! value / anger / owed / sold), the personality axes the
//! greeting + trial formulas read (bravery / altruism /
//! aggression, `npc_personality`), intelligence + speech
//! (trial / barter inputs), attitude (bounded subset of
//! `npc_attitude`, src/npc.h: Null / Follow / Guard / Flee /
//! Hostile), an inventory of item stacks, and one bounded
//! mission offer (fetch item -> reward item). An NPC is a
//! real entity on the map (type_def 0, a character sprite —
//! the billboard/glyph path every creature uses), distinct
//! from monsters: it never chase-attacks. Bounded AI
//! (tick in rules.rs): Follow closes to adjacency, Guard /
//! Null stay, Flee steps away, Hostile chases and melee
//! attacks like a monster (the only hostile path, reached
//! through dialogue failure effects / being attacked).
//!
//! Dialogue is the bounded generic topic set transcribed
//! from 0.I-1's common_chat JSON (TALK_COMMON_GREET /
//! TALK_COMMON_OTHER / TALK_COMMON_ALLY /
//! TALK_COMMON_MISSION): greeting by `npc::pick_talk_topic`,
//! follow suggestion with its PERSUADE trials, mission
//! list/offer/accept/inquire/success, trade (`start_trade`
//! -> the trade selector, npctrade.cpp / trade_ui.cpp),
//! ally orders (guard / come-with-me / leave), and the
//! DIALOGUE_CHOOSE_RESPONSE side actions L/S/A/Y/O
//! (TALK_LOOK_AT / TALK_SIZE_UP / TALK_ASSESS_PERSON /
//! TALK_SHOUT / TALK_OPINION). NPC-class-specific topics,
//! training, camps, activities, radio and companion
//! missions are named gaps — no response is listed for a
//! system the sim does not have.
//!
//! Trials use CDDA's formula shape (`talk_trial::calc_chance`
//! + `talker_avatar`/`talker_npc` `trial_chance_mod` +
//! `Character::persuade_skill`): chance = difficulty +
//! (player int + per + speech*3) + (-(npc persuade)/2 +
//! trust*2 + value) + response modifiers, clamped 0..=100,
//! rolled `rng(0,99) < chance` on the world RNG (seeded, so
//! gates are deterministic). The NPC's own persuade skill
//! uses its seeded intelligence/perception/speech the same
//! way. Speech practice on trials is not modelled (no XP
//! system — the skill model's named follow-up).

/// CDDA `npc_opinion` (src/npc_opinion.h), verbatim axes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NpcOpinion {
    pub trust: i32,
    pub fear: i32,
    pub value: i32,
    pub anger: i32,
    /// Positive when the NPC owes the player (trade credit).
    pub owed: i32,
    /// Total value of goods sold/donated by the player.
    pub sold: i32,
}

impl NpcOpinion {
    pub fn add(&mut self, delta: NpcOpinion) {
        self.trust += delta.trust;
        self.fear += delta.fear;
        self.value += delta.value;
        self.anger += delta.anger;
        self.owed += delta.owed;
        self.sold += delta.sold;
    }

    /// CDDA `npc::opinion_text` (src/npc.cpp), verbatim
    /// thresholds and wording — the TALK_OPINION topic and
    /// the examine-status pane read this.
    pub fn opinion_text(&self) -> String {
        let trust = if self.trust <= -10 {
            "Completely untrusting"
        } else if self.trust <= -6 {
            "Very untrusting"
        } else if self.trust <= -3 {
            "Untrusting"
        } else if self.trust <= 2 {
            "Uneasy"
        } else if self.trust <= 4 {
            "Trusting"
        } else if self.trust < 10 {
            "Very trusting"
        } else {
            "Completely trusting"
        };
        let fear = if self.fear <= -10 {
            "Thinks you're laughably harmless"
        } else if self.fear <= -6 {
            "Thinks you're harmless"
        } else if self.fear <= -3 {
            "Unafraid"
        } else if self.fear <= 2 {
            "Wary"
        } else if self.fear <= 5 {
            "Afraid"
        } else if self.fear < 10 {
            "Very afraid"
        } else {
            "Terrified"
        };
        let value = if self.value <= -10 {
            "Considers you a major liability"
        } else if self.value <= -6 {
            "Considers you a burden"
        } else if self.value <= -3 {
            "Considers you an annoyance"
        } else if self.value <= 2 {
            "Doesn't care about you"
        } else if self.value <= 5 {
            "Values your presence"
        } else if self.value < 10 {
            "Treasures you"
        } else {
            "Best Friends Forever!"
        };
        let anger = if self.anger <= -10 {
            "You can do no wrong!"
        } else if self.anger <= -6 {
            "You're good people"
        } else if self.anger <= -3 {
            "Thinks well of you"
        } else if self.anger <= 2 {
            "Ambivalent"
        } else if self.anger <= 5 {
            "Pissed off"
        } else if self.anger < 10 {
            "Angry"
        } else {
            "About to kill you"
        };
        format!(
            "Trust: {} ({});\nFear: {} ({});\nValue: {} ({});\nAnger: {} ({}).",
            self.trust, trust, self.fear, fear, self.value, value, self.anger, anger
        )
    }
}

/// Bounded subset of CDDA `npc_attitude` (src/npc.h).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NpcAttitude {
    /// NPCATT_NULL: ignoring the player / staying put.
    #[default]
    Null,
    /// NPCATT_FOLLOW.
    Follow,
    /// Mission GUARD_ALLY + NPCATT_NULL (`assign_guard`):
    /// stays at the guarded position; `is_following` false.
    Guard,
    /// NPCATT_FLEE_TEMP.
    Flee,
    /// NPCATT_KILL.
    Hostile,
}

impl NpcAttitude {
    pub fn parse(s: &str) -> Option<NpcAttitude> {
        match s {
            "null" | "stay" => Some(NpcAttitude::Null),
            "follow" => Some(NpcAttitude::Follow),
            "guard" => Some(NpcAttitude::Guard),
            "flee" => Some(NpcAttitude::Flee),
            "hostile" => Some(NpcAttitude::Hostile),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NpcAttitude::Null => "staying put",
            NpcAttitude::Follow => "following you",
            NpcAttitude::Guard => "guarding this position",
            NpcAttitude::Flee => "fleeing",
            NpcAttitude::Hostile => "hostile",
        }
    }
}

/// One bounded mission offer an NPC can make (the fetch-item
/// shape of CDDA's MGOAL_FIND_ITEM missions; other goal
/// kinds are a named gap).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcMissionOffer {
    pub name: String,
    pub description: String,
    /// Item string id the player must bring.
    pub item: String,
    pub count: u16,
    /// Reward item string id ("" = no item reward).
    pub reward_item: String,
    pub reward_count: u16,
}

/// Scene `[[npc]]` seed (string ids; the world resolves
/// item ids at build, like `[[carried]]`).
#[derive(Debug, Clone, Default)]
pub struct NpcSpec {
    pub name: String,
    pub pos: [i32; 3],
    pub faction: String,
    pub sprite: Option<String>,
    pub opinion: NpcOpinion,
    pub bravery: i32,
    pub altruism: i32,
    pub aggression: i32,
    pub intelligence: i32,
    pub perception: i32,
    pub speech: i32,
    pub attitude: NpcAttitude,
    /// Item string ids, one unit each (repeats stack).
    pub items: Vec<String>,
    pub mission: Option<NpcMissionOffer>,
}

/// One live NPC. Position/HP live on its entity (the wire
/// shape); this record is the sim-side state the entity
/// cannot carry.
#[derive(Debug, Clone)]
pub struct Npc {
    pub entity_id: u64,
    pub name: String,
    pub faction: String,
    /// Faction before joining your_followers (leave
    /// restores it; CDDA creates a solo faction — bounded).
    pub original_faction: String,
    pub opinion: NpcOpinion,
    pub bravery: i32,
    pub altruism: i32,
    pub aggression: i32,
    pub intelligence: i32,
    pub perception: i32,
    pub speech: i32,
    pub attitude: NpcAttitude,
    /// Inventory stacks (item wire id, count), list order.
    pub items: Vec<(u32, u16)>,
    pub mission_offer: Option<NpcMissionOffer>,
    /// Mission id (missions.rs) this NPC assigned and has
    /// not yet seen turned in.
    pub assigned_mission: Option<u32>,
    /// `asked_to_follow` effect expiry (game turn); while
    /// active, TALK_SUGGEST_FOLLOW refuses with CDDA's line.
    pub asked_to_follow_until: i64,
    /// Where the NPC was seeded / told to guard.
    pub home_pos: [i32; 3],
}

impl Npc {
    /// CDDA `npc::is_following` (FOLLOW or WAIT; the sim
    /// has no WAIT attitude — guard is its stay shape).
    pub fn is_following(&self) -> bool {
        self.attitude == NpcAttitude::Follow
    }

    /// CDDA `is_player_ally`: your_followers faction.
    pub fn is_ally(&self) -> bool {
        self.faction == "your_followers"
    }

    /// CDDA `will_exchange_items_freely` = is_player_ally.
    pub fn exchanges_freely(&self) -> bool {
        self.is_ally()
    }

    /// `Character::persuade_skill` over the seeded stats:
    /// int + per + speech*3.
    pub fn persuade_skill(&self) -> i32 {
        self.intelligence + self.perception + self.speech * 3
    }

    /// CDDA `npc::max_credit_extended` (src/npc.cpp),
    /// verbatim coefficients. Allies: unbounded.
    pub fn max_credit_extended(&self) -> i64 {
        if self.is_ally() {
            return i64::MAX / 4;
        }
        (self.opinion.trust as i64 * 50
            + self.opinion.value as i64 * 50
            + self.opinion.fear as i64 * 50
            + self.altruism as i64 * 100
            + self.opinion.anger as i64 * -200)
            .max(0)
    }

    /// CDDA `npc::max_willing_to_owe` (src/npc.cpp),
    /// verbatim coefficients. Allies: unbounded.
    pub fn max_willing_to_owe(&self) -> i64 {
        if self.is_ally() {
            return i64::MAX / 4;
        }
        (10_000
            + self.opinion.trust.max(0) as i64 * 10_000
            + self.opinion.value.max(0) as i64 * 10_000
            + self.opinion.fear.max(0) as i64 * 10_000
            + self.altruism.max(0) as i64 * 10_000
            + self.opinion.anger as i64 * -10_000)
            .max(0)
    }

    pub fn item_count(&self, id: u32) -> u16 {
        self.items
            .iter()
            .find(|&&(i, _)| i == id)
            .map_or(0, |&(_, n)| n)
    }

    pub fn add_item(&mut self, id: u32, count: u16) {
        if let Some(stack) = self.items.iter_mut().find(|(i, _)| *i == id) {
            stack.1 = stack.1.saturating_add(count);
        } else if count > 0 {
            self.items.push((id, count));
        }
    }

    pub fn remove_item(&mut self, id: u32, count: u16) -> bool {
        let Some(i) = self.items.iter().position(|&(s, n)| s == id && n >= count) else {
            return false;
        };
        self.items[i].1 -= count;
        if self.items[i].1 == 0 {
            self.items.remove(i);
        }
        true
    }
}

/// World-side NPC state.
#[derive(Debug, Clone, Default)]
pub struct NpcState {
    pub npcs: Vec<Npc>,
}

impl NpcState {
    pub fn get(&self, entity_id: u64) -> Option<&Npc> {
        self.npcs.iter().find(|n| n.entity_id == entity_id)
    }

    pub fn get_mut(&mut self, entity_id: u64) -> Option<&mut Npc> {
        self.npcs.iter_mut().find(|n| n.entity_id == entity_id)
    }

    pub fn is_npc(&self, entity_id: u64) -> bool {
        self.get(entity_id).is_some()
    }
}

/// The greeting topic `npc::pick_talk_topic` (npctalk.cpp)
/// chooses, over the bounded personality/opinion axes.
/// Allies greet as TALK_FRIEND (TALK_FRIEND_GUARD while
/// guarding). Returns (topic id, dynamic line) with the
/// common_chat lines verbatim.
pub fn greeting(npc: &Npc) -> (&'static str, &'static str) {
    if npc.is_ally() {
        if npc.attitude == NpcAttitude::Guard {
            return ("TALK_FRIEND_GUARD", "I'm on watch.");
        }
        return ("TALK_FRIEND", "What is it, friend?");
    }
    let op = &npc.opinion;
    if npc.aggression > 0 && npc.aggression + npc.bravery - op.fear > 0 {
        return ("TALK_STRANGER_AGGRESSIVE", "This is my territory.");
    }
    if op.fear * 2 > npc.altruism + npc.bravery {
        return ("TALK_STRANGER_SCARED", "Keep your distance!");
    }
    if op.fear * 2 > npc.bravery + op.trust {
        return ("TALK_STRANGER_WARY", "Okay, no sudden movements…");
    }
    if op.trust - op.fear + (npc.bravery + npc.altruism) / 2 > 0 {
        return ("TALK_STRANGER_FRIENDLY", "Hey there.");
    }
    ("TALK_STRANGER_NEUTRAL", "Hello there.")
}

/// A dialogue trial (CDDA `talk_trial`): PERSUADE /
/// INTIMIDATE / LIE with difficulty + named modifiers
/// (BRAVERY / FEAR / TRUST / VALUE / ANGER / ALTRUISM /
/// AGGRESSION / POS_FEAR — `parse_mod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrialKind {
    Persuade,
    Intimidate,
    Lie,
}

#[derive(Debug, Clone)]
pub struct Trial {
    pub kind: TrialKind,
    pub difficulty: i32,
    pub mods: &'static [(&'static str, i32)],
    pub fail_topic: &'static str,
    pub fail_line: &'static str,
    pub fail_effect: DialogueEffect,
    pub fail_opinion: NpcOpinion,
}

impl Trial {
    /// CDDA `talk_trial::calc_chance`: difficulty + avatar
    /// mod + npc mod + response modifiers, clamped 0..=100.
    /// Avatar persuade/lie = int + per + speech*3
    /// (`Character::persuade_skill`); intimidate = str*2
    /// (+weapon bonuses the sim does not model — declared).
    /// NPC persuade mod = -(persuade/2) + trust*2 + value;
    /// intimidate = -intimidation + fear*2 - bravery*2
    /// (npc intimidation = its strength, unseeded = 8, so
    /// str*2 = 16 — declared); lie = -lie + trust*3.
    pub fn chance(
        &self,
        npc: &Npc,
        player_str: i32,
        player_int: i32,
        player_per: i32,
        player_speech: i32,
    ) -> i32 {
        let avatar = match self.kind {
            TrialKind::Persuade | TrialKind::Lie => {
                player_int + player_per + player_speech * 3
            }
            TrialKind::Intimidate => player_str * 2,
        };
        let npc_mod = match self.kind {
            TrialKind::Persuade => {
                -(npc.persuade_skill() / 2) + npc.opinion.trust * 2 + npc.opinion.value
            }
            TrialKind::Intimidate => -16 + npc.opinion.fear * 2 - npc.bravery * 2,
            TrialKind::Lie => -npc.persuade_skill() + npc.opinion.trust * 3,
        };
        let mut chance = self.difficulty + avatar + npc_mod;
        for (name, mult) in self.mods {
            let base = match *name {
                "BRAVERY" => npc.bravery,
                "ALTRUISM" => npc.altruism,
                "AGGRESSION" => npc.aggression,
                "FEAR" => npc.opinion.fear,
                "POS_FEAR" => npc.opinion.fear.max(0),
                "TRUST" => npc.opinion.trust,
                "VALUE" => npc.opinion.value,
                "ANGER" => npc.opinion.anger,
                _ => 0,
            };
            chance += base * mult;
        }
        chance.clamp(0, 100)
    }

    pub fn name(&self) -> &'static str {
        match self.kind {
            TrialKind::Persuade => "PERSUADE",
            TrialKind::Intimidate => "INTIMIDATE",
            TrialKind::Lie => "LIE",
        }
    }
}

/// What choosing a response does (the bounded talk_effect
/// subset; rules.rs `execute_dialogue_action` is the one
/// dispatcher).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogueEffect {
    #[default]
    None,
    /// `start_trade`: dialogue ends, trade selector opens.
    StartTrade,
    /// `follow`: attitude FOLLOW + faction your_followers.
    Follow,
    /// `deny_follow`: asked_to_follow for 6 hours.
    DenyFollow,
    /// `assign_guard`: stay/guard here.
    AssignGuard,
    /// `stop_guard`: follow again.
    StopGuard,
    /// `leave`: leaves your faction (solo, stays put).
    Leave,
    /// `assign_mission`: add via slice-5 add_mission.
    AssignMission,
    /// `mission_success`: turn-in (item/reward/opinion).
    MissionSuccess,
    /// `flee`.
    Flee,
    /// `hostile`.
    Hostile,
    /// `stranger_neutral`: attitude back to Null.
    StrangerNeutral,
}

/// One dialogue response (CDDA `talk_response` bounded).
#[derive(Debug, Clone)]
pub struct DialogueResponse {
    pub text: String,
    /// Next topic id; "TALK_NONE" pops to the previous
    /// topic, "TALK_DONE" ends the conversation.
    pub next_topic: &'static str,
    pub effect: DialogueEffect,
    pub opinion: NpcOpinion,
    pub trial: Option<Trial>,
}

impl DialogueResponse {
    pub fn new(text: impl Into<String>, next_topic: &'static str) -> DialogueResponse {
        DialogueResponse {
            text: text.into(),
            next_topic,
            effect: DialogueEffect::None,
            opinion: NpcOpinion::default(),
            trial: None,
        }
    }

    pub fn effect(mut self, effect: DialogueEffect) -> DialogueResponse {
        self.effect = effect;
        self
    }

    pub fn opinion(mut self, opinion: NpcOpinion) -> DialogueResponse {
        self.opinion = opinion;
        self
    }

    pub fn trial(mut self, trial: Trial) -> DialogueResponse {
        self.trial = Some(trial);
        self
    }
}

/// Response hotkeys (dialogue::opt): the alphabets queue
/// a..z, A..Z skipping keys already assigned in the
/// DIALOGUE_CHOOSE_RESPONSE context — j/k (UP/DOWN), q
/// (QUIT) among lowercase; L/S/A/Y/O are the side actions.
pub fn response_hotkeys(count: usize) -> Vec<char> {
    let mut out = Vec::new();
    for c in ('a'..='z').chain('A'..='Z') {
        if matches!(c, 'j' | 'k' | 'q' | 'L' | 'S' | 'A' | 'Y' | 'O') {
            continue;
        }
        out.push(c);
        if out.len() == count {
            break;
        }
    }
    out
}

/// A live dialogue session (world-owned; the Ui renders
/// its view and tracks only the response cursor/history).
#[derive(Debug, Clone)]
pub struct DialogueSession {
    pub npc_id: u64,
    /// Topic stack (CDDA `dialogue::topic_stack`): TALK_NONE
    /// pops, TALK_DONE ends.
    pub stack: Vec<String>,
    /// The current topic's NPC line.
    pub line: String,
    pub responses: Vec<DialogueResponse>,
}

impl DialogueSession {
    pub fn topic(&self) -> &str {
        self.stack.last().map_or("", |s| s.as_str())
    }
}

/// What a chat-menu entry does (game::chat bounded set).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Talk,
    Yell,
    YellSentence,
    Emote,
    /// Follower orders (guard/follow/wake/danger/relax).
    Order(OrderKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderKind {
    Guard,
    Follow,
    Wake,
    Danger,
    Relax,
}

/// One chat-menu entry (uilist shape: hotkey + label).
#[derive(Debug, Clone)]
pub struct ChatEntry {
    pub key: char,
    pub label: String,
    pub kind: ChatKind,
}
