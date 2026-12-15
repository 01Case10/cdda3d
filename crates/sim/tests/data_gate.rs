//! Parity P1 data gate (divergence map §4.2): the extended
//! importer output loads into the registry, and the values
//! match the pinned CDDA 0.I-1 JSON exactly — quantities are
//! the game's own (unit strings in the JSON, base units in
//! the table), the recipe corpus is whole, and a pre-P1
//! defs file still loads (additive-only change).
//!
//! Every expected value below was read from
//! `~/workspace/cdda-stable/cdda-0.I-1/data/json/` directly.

use std::path::PathBuf;

use sim::defs::DefRegistry;
use sim::Kind;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn registry() -> DefRegistry {
    DefRegistry::load(&defs_path()).expect("defs.json must load")
}

fn item_info<'a>(reg: &'a DefRegistry, string_id: &str) -> &'a sim::defs::ItemInfo {
    reg.def_by_string(Kind::Item, string_id)
        .unwrap_or_else(|| panic!("item {string_id} exists"))
        .item
        .as_ref()
        .unwrap_or_else(|| panic!("item {string_id} carries a P1 item summary"))
}

#[test]
fn p1_defs_table_unchanged_in_size() {
    let reg = registry();
    assert_eq!(reg.len(), 13_769, "13,532 JSON defs + 237 synthesized turret defs (2026-12-08)");
}

#[test]
fn p1_rock_values_match_json() {
    // items/ammo.json: weight "657 g", volume "250 ml",
    // category "spare_parts", material ["stone"],
    // ammo_type "rock".
    let reg = registry();
    let rock = reg.def_by_string(Kind::Item, "rock").expect("rock exists");
    assert_eq!(
        rock.description.as_deref(),
        Some(
            "A rock the size of a baseball.  Makes a decent melee weapon, \
             and is also good for throwing at enemies."
        )
    );
    let info = item_info(&reg, "rock");
    assert_eq!(info.weight_g, Some(657));
    assert_eq!(info.volume_ml, Some(250));
    assert_eq!(info.category.as_deref(), Some("spare_parts"));
    assert_eq!(info.materials, vec!["stone".to_string()]);
    assert_eq!(info.ammo_type.as_deref(), Some("rock"));
}

#[test]
fn p1_book_values_match_json() {
    // items/book/fabrication.json 101_carpentry: read_skill
    // fabrication, max_level 2, time "16 m", intelligence 5,
    // category "manuals", weight "454 g", price "18 USD".
    let reg = registry();
    let info = item_info(&reg, "101_carpentry");
    assert_eq!(info.category.as_deref(), Some("manuals"));
    assert_eq!(info.weight_g, Some(454));
    assert_eq!(info.volume_ml, Some(500));
    assert_eq!(info.price_cents, Some(1800));
    let book = info.book.as_ref().expect("book summary present");
    assert_eq!(book.skill.as_deref(), Some("fabrication"));
    assert_eq!(book.max_level, Some(2));
    assert_eq!(book.intelligence, Some(5));
    assert_eq!(book.time_seconds, Some(960));
}

#[test]
fn p1_armor_values_match_json() {
    // items/armor/torso_clothes.json hoodie: armor portions
    // [{covers [torso], coverage 95, encumbrance [6, 12]},
    //  {covers [arm_l, arm_r], coverage 95, encumbrance [6, 6]}],
    // volume "3 L", price "38 USD".
    let reg = registry();
    let info = item_info(&reg, "hoodie");
    assert_eq!(info.volume_ml, Some(3000));
    assert_eq!(info.price_cents, Some(3800));
    assert_eq!(info.armor.len(), 2, "both armor portions imported");
    let torso = &info.armor[0];
    assert_eq!(torso.covers, vec!["torso".to_string()]);
    assert_eq!(torso.coverage, Some(95));
    assert_eq!(torso.encumbrance_min, Some(6));
    assert_eq!(torso.encumbrance_max, Some(12));
    assert_eq!(info.armor[1].covers, vec!["arm_l".to_string(), "arm_r".to_string()]);
}

#[test]
fn p1_comestible_values_match_json() {
    // items/comestibles/other.json can_beans: calories 203,
    // quench -1, comestible_type FOOD, spoils_in "2 days",
    // price "75 cent".
    let reg = registry();
    let info = item_info(&reg, "can_beans");
    assert_eq!(info.price_cents, Some(75));
    let food = info.comestible.as_ref().expect("comestible summary present");
    assert_eq!(food.calories, Some(203));
    assert_eq!(food.quench, Some(-1));
    assert_eq!(food.comestible_type.as_deref(), Some("FOOD"));
    assert_eq!(food.spoils_in_seconds, Some(172_800));
}

#[test]
fn p1_gun_and_ammo_values_match_json() {
    // items/gun/9mm.json glock_19 (via gun_base_9mm_semi_pistol):
    // ammo ["9mm"], skill "pistol", longest_side "211 mm".
    // items/ammo/shot.json shot_00 (via shotshell_abstract):
    // ammo_type "shot", count 20, price "5 USD".
    let reg = registry();
    let glock = item_info(&reg, "glock_19");
    assert_eq!(glock.length_mm, Some(211));
    let gun = glock.gun.as_ref().expect("gun summary present");
    assert_eq!(gun.ammo, vec!["9mm".to_string()]);
    assert_eq!(gun.skill.as_deref(), Some("pistol"));

    let shot = item_info(&reg, "shot_00");
    assert_eq!(shot.ammo_type.as_deref(), Some("shot"));
    assert_eq!(shot.count, Some(20));
    assert_eq!(shot.price_cents, Some(500));
    let ammo = shot.ammo.as_ref().expect("ammo summary present");
    assert_eq!(ammo.ammo_type.as_deref(), Some("shot"));
    assert_eq!(ammo.count, Some(20));
}

#[test]
fn p1_tool_qualities_and_use_actions_match_json() {
    // items/tool/workshop.json hammer: qualities HAMMER 3 /
    // PRY 1 / HAMMER_FINE 1 / PRYING_NAIL 1, use_action
    // ["CROWBAR"], longest_side "25 cm".
    let reg = registry();
    let info = item_info(&reg, "hammer");
    assert_eq!(info.length_mm, Some(250));
    assert!(info.qualities.contains(&("HAMMER".to_string(), 3)));
    assert!(info.qualities.contains(&("PRY".to_string(), 1)));
    assert_eq!(info.use_actions, vec!["CROWBAR".to_string()]);
    assert!(info.tool.is_some(), "tool summary present");
}

#[test]
fn p1_descriptions_present_and_exact() {
    let reg = registry();
    let floor = reg
        .def_by_string(Kind::Terrain, "t_floor")
        .expect("t_floor exists");
    assert_eq!(
        floor.description.as_deref(),
        Some(
            "Interlocking wooden tiles that are more than likely treated \
             against fire, with wooden posts and beams that can support a roof."
        )
    );
    let zombie = reg
        .def_by_string(Kind::Monster, "mon_zombie")
        .expect("mon_zombie exists");
    assert_eq!(
        zombie.description.as_deref(),
        Some(
            "A human body, swaying as it moves, an unstoppable rage \
             visible in its oily black eyes."
        )
    );
    let locker = reg
        .def_by_string(Kind::Furniture, "f_locker")
        .expect("f_locker exists");
    assert!(
        locker.description.as_deref().is_some_and(|d| d.len() > 20),
        "f_locker carries its prose description"
    );
}

#[test]
fn p1_place_extras_match_json() {
    // furniture_and_terrain: f_locker coverage 90, deconstruct
    // yields sheet_metal/pipe/..., bash yields scrap/...,
    // and NO examine_action (map E2). f_sink_gravity has
    // examine_action "water_source"; t_card_LIXA's is the
    // object form, reduced to its type "cardreader".
    let reg = registry();
    let locker = reg
        .def_by_string(Kind::Furniture, "f_locker")
        .expect("f_locker exists");
    assert_eq!(locker.coverage, Some(90));
    assert!(locker.deconstruct_items.contains(&"sheet_metal".to_string()));
    assert!(locker.deconstruct_items.contains(&"pipe".to_string()));
    assert!(locker.bash_items.contains(&"scrap".to_string()));
    assert_eq!(locker.examine_action, None, "a plain locker is not examinable in CDDA");

    let sink = reg
        .def_by_string(Kind::Furniture, "f_sink_gravity")
        .expect("f_sink_gravity exists");
    assert_eq!(sink.examine_action.as_deref(), Some("water_source"));

    let card = reg
        .def_by_string(Kind::Terrain, "t_card_LIXA")
        .expect("t_card_LIXA exists");
    assert_eq!(card.examine_action.as_deref(), Some("cardreader"));
}

#[test]
fn p1_recipe_corpus_is_whole() {
    let reg = registry();
    // The source corpus (data/json, type "recipe") is 5,632
    // raw rows; 3 are abstracts, so the emitted store holds
    // just under that. The floor guards gross loss; the
    // importer's own validate recomputes the exact count
    // from source.
    assert!(
        reg.recipe_count() >= 5_000,
        "recipe store holds the corpus, got {}",
        reg.recipe_count()
    );
    let armor = reg.recipes_in_category("CC_ARMOR");
    assert!(armor.len() > 100, "CC_ARMOR is a real category, got {}", armor.len());
    assert!(armor.iter().all(|r| r.category.as_deref() == Some("CC_ARMOR")));
}

#[test]
fn p1_recipe_spot_values_match_json() {
    // recipes/weapon/makeshift.json-area pebble recipe:
    // result pebble, category CC_*, skill fabrication,
    // time "1 m", qualities HAMMER 1, components include rock.
    let reg = registry();
    let pebble = reg.recipe_by_id("pebble").expect("pebble recipe exists");
    assert_eq!(pebble.result, "pebble");
    assert_eq!(pebble.category.as_deref(), Some("CC_*"));
    assert_eq!(pebble.skill_used.as_deref(), Some("fabrication"));
    assert_eq!(pebble.time_seconds, Some(60));
    assert!(pebble.qualities.contains(&("HAMMER".to_string(), 1)));
    assert!(
        pebble
            .components
            .iter()
            .flatten()
            .any(|(id, _)| id == "rock"),
        "pebble components include rock: {:?}",
        pebble.components
    );
    assert!(
        reg.recipes_for_result("pebble").iter().any(|r| r.id == "pebble"),
        "result lookup finds the pebble recipe"
    );

    // A suffix variant: helmet_scavenger + id_suffix "debug",
    // CC_ARMOR, difficulty 8, time "3 h".
    let debug = reg
        .recipe_by_id("helmet_scavenger_debug")
        .expect("suffix-variant recipe exists");
    assert_eq!(debug.result, "helmet_scavenger");
    assert_eq!(debug.id_suffix.as_deref(), Some("debug"));
    assert_eq!(debug.category.as_deref(), Some("CC_ARMOR"));
    assert_eq!(debug.difficulty, Some(8));
    assert_eq!(debug.time_seconds, Some(3 * 3600));
}

#[test]
fn p1_item_category_table_matches_json() {
    // data/json/item_category.json: 36 ITEM_CATEGORY rows.
    let reg = registry();
    let cats = reg.item_categories();
    assert_eq!(cats.len(), 36, "whole category table imported");
    assert_eq!(reg.item_category_name("guns"), Some("Guns"));
    assert!(
        cats.windows(2).all(|w| w[0].sort_rank <= w[1].sort_rank),
        "categories are in sort_rank order"
    );
    // Items reference the table: rock's category resolves.
    let rock = item_info(&reg, "rock");
    assert_eq!(
        reg.item_category_name(rock.category.as_deref().unwrap()),
        Some("Spare parts")
    );
}

#[test]
fn p4_recipe_category_table_matches_json() {
    // data/json/recipes/recipes.json: 14 recipe_category rows;
    // the crafting GUI's tab order comes from this table.
    let reg = registry();
    let cats = reg.recipe_categories();
    assert_eq!(cats.len(), 14, "whole recipe-category table imported");
    assert_eq!(cats[0].id, "CC_*", "the wildcard category leads");
    assert_eq!(
        cats[0].subcategories,
        ["CSC_*_FAVORITE", "CSC_*_RECENT", "CSC_*_HIDDEN", "CSC_*_NESTED"],
        "wildcard subcategories in file order"
    );
    let weapon = cats.iter().find(|c| c.id == "CC_WEAPON").expect("CC_WEAPON row");
    assert_eq!(weapon.subcategories[0], "CSC_ALL", "real categories lead with ALL");
    assert!(weapon.subcategories.contains(&"CSC_WEAPON_BASHING".to_string()));
}

#[test]
fn p4_tool_quality_names_match_json() {
    // data/json/tool_qualities.json: 87 tool_quality rows.
    let reg = registry();
    assert_eq!(reg.quality_name("HAMMER"), Some("hammering"));
    assert_eq!(reg.quality_name("CUT"), Some("cutting"));
    assert_eq!(reg.quality_name("SAW_M"), Some("metal sawing"));
    assert_eq!(reg.quality_name("NO_SUCH_QUALITY"), None);
}

#[test]
fn p1_meta_motd_and_tips_present() {
    let reg = registry();
    let motd = reg.motd().expect("MOTD imported from data/motd/en.motd");
    assert!(motd.len() > 100, "MOTD is the real text, got {} chars", motd.len());
    assert!(
        !motd.lines().any(|l| l.starts_with('#')),
        "MOTD comment lines are stripped"
    );
    assert!(
        reg.tips().len() >= 10,
        "tip corpus imported, got {}",
        reg.tips().len()
    );
}

#[test]
fn p1_old_format_defs_still_load() {
    // A pre-P1 defs file: no P1 def keys, no sections at all.
    // Additive-only means this loads with empty P1 data.
    let text = r#"{
        "protocol_version": 1,
        "source": "fixture",
        "connect_groups": ["WALL"],
        "defs": [
            {"id": 1, "string_id": "t_fixture", "name": "fixture",
             "kind": 0, "flags": [], "hot_flags": 0,
             "connect_groups": [], "connects_to_groups": [],
             "rotate_to_groups": [], "open_result": null,
             "close_result": null, "bash_result": null,
             "looks_like": null, "roof_result": null,
             "fg_ref": -1, "bg_ref": -1},
            {"id": 1, "string_id": "old_item", "name": "old item",
             "kind": 5, "flags": [], "hot_flags": 0,
             "connect_groups": [], "connects_to_groups": [],
             "rotate_to_groups": [], "open_result": null,
             "close_result": null, "bash_result": null,
             "looks_like": null, "roof_result": null,
             "fg_ref": -1, "bg_ref": -1}
        ]
    }"#;
    let reg = DefRegistry::from_json(text).expect("old-format defs must load");
    assert_eq!(reg.len(), 2);
    let item = reg.def_by_string(Kind::Item, "old_item").expect("item loads");
    assert!(item.item.is_none(), "no P1 summary in an old file");
    assert!(item.description.is_none());
    assert_eq!(reg.recipe_count(), 0);
    assert!(reg.item_categories().is_empty());
    assert!(reg.recipe_categories().is_empty(), "no P4 sections in an old file");
    assert_eq!(reg.quality_name("HAMMER"), None);
    assert_eq!(reg.motd(), None);
    assert!(reg.tips().is_empty());
}

/// Slice 6: bionic/mutation/heal import — counts and
/// spot values from the 0.I-1 corpus, plus old-format
/// tolerance (sections absent -> empty tables).
#[test]
fn slice6_bionic_mutation_heal_import() {
    let reg = registry();
    assert_eq!(reg.bionics().len(), 128, "bionic table");
    assert_eq!(reg.mutations().len(), 959, "mutation table");
    let ads = reg.bionic("bio_ads").expect("bio_ads");
    assert_eq!(ads.act_cost_j, Some(1000));
    assert!(ads.toggled() && ads.activatable());
    let batteries = reg.bionic("bio_batteries").expect("bio_batteries");
    assert_eq!(batteries.fuel_options, vec!["battery".to_string()]);
    assert!(batteries.fueled());
    assert!(reg.bionic("bio_power_storage").is_some_and(|b| !b.activatable()));
    let biolum = reg.mutation("BIOLUM1").expect("BIOLUM1");
    assert!(biolum.active && biolum.kcal);
    assert_eq!(biolum.cost, Some(9));
    assert!(reg.mutation("TOUGH").is_some_and(|m| !m.active && m.starting_trait));
    assert!(reg.mutation("NIGHTVISION").is_some_and(|m| m.starts_active));
    let bandages = reg
        .def_by_string(Kind::Item, "bandages")
        .and_then(|d| d.item.as_ref())
        .and_then(|i| i.heal.as_ref())
        .expect("bandages heal params");
    assert_eq!(bandages.bandages_power, Some(4.0));
    assert_eq!(bandages.bleed, Some(15));
    assert_eq!(bandages.move_cost, Some(6000));
}

/// Slice 7: construction/group/category/zone-type import —
/// counts and spot values from the 0.I-1 corpus.
#[test]
fn slice7_construction_zone_import() {
    let reg = registry();
    assert_eq!(reg.constructions().len(), 756, "construction table");
    assert_eq!(reg.construction_groups().len(), 422, "group table");
    assert_eq!(reg.construction_categories().len(), 15, "category table");
    assert_eq!(reg.construction_categories()[0].id, "ALL");
    assert_eq!(reg.construction_categories()[14].id, "FILTER");
    assert_eq!(reg.zone_types().len(), 64, "zone type table");
    let fence = reg.construction("constr_fence").expect("constr_fence");
    assert_eq!(fence.group, "build_fence");
    assert_eq!(fence.pre_terrain, vec!["t_fence_post".to_string()]);
    assert_eq!(fence.post_terrain.as_deref(), Some("t_fence"));
    assert_eq!(fence.time_seconds, Some(900));
    let pit = reg.construction("constr_pit_shallow").expect("constr_pit_shallow");
    assert_eq!(pit.required_skills, vec![("survival".to_string(), 0)]);
    assert_eq!(pit.qualities, vec![vec![("DIG".to_string(), 1)]]);
    let chair = reg.construction("constr_chair").expect("constr_chair");
    assert_eq!(chair.components, vec![vec![("chair_wood".to_string(), 1)]]);
    assert_eq!(chair.post_terrain.as_deref(), Some("f_chair"));
    assert!(chair.post_is_furniture());
    let nap = reg.zone_type("NO_AUTO_PICKUP").expect("NO_AUTO_PICKUP");
    assert_eq!(nap.name, "No Auto Pickup");
    assert!(!nap.hidden);
    let lig = reg.zone_type("LOOT_ITEM_GROUP").expect("LOOT_ITEM_GROUP");
    assert!(lig.hidden && !lig.can_be_personal);
}

/// Slice 10: profession/skill/scenario/start-location
/// import — counts and spot values from the 0.I-1 corpus.
#[test]
fn slice10_chargen_import() {
    let reg = registry();
    assert_eq!(reg.professions().len(), 320, "profession table");
    assert_eq!(
        reg.professions().iter().filter(|p| p.hobby).count(),
        121,
        "hobbies are the BACKGROUND tab"
    );
    assert_eq!(reg.skills().len(), 28, "skill table");
    assert_eq!(reg.skills()[0].id, "melee", "sort_rank order");
    assert_eq!(reg.scenarios().len(), 60, "scenario table");
    assert_eq!(reg.start_locations().len(), 110, "start locations");
    let survivor = reg.profession("unemployed").expect("unemployed");
    assert_eq!(survivor.name, "Survivor");
    assert_eq!(survivor.point_cost(), 0);
    let gear: Vec<&str> = survivor
        .items_both
        .iter()
        .map(|i| i.item.as_str())
        .collect();
    for item in ["jeans", "longshirt", "sneakers", "pockknife"] {
        assert!(gear.contains(&item), "survivor gear {item}: {gear:?}");
    }
    let driving = reg.profession("driving_license").expect("hobby");
    assert!(driving.hobby);
    assert!(driving.skills.contains(&("driving".to_string(), 2)));
    let fabrication = reg.skill("fabrication").expect("fabrication");
    assert_eq!(fabrication.sort_rank, Some(17000));
    let evacuee = reg.scenario("evacuee").expect("evacuee");
    assert_eq!(evacuee.point_cost(), 0);
    assert!(evacuee.allowed_locs.contains(&"sloc_shelter_a".to_string()));
}
