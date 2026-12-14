//! Vehicle-editing slice 0 gate (plan
//! vehicle-editing-menu-plan-2026-12-14.md §2.5): the importer
//! carries the vehicle-part editing data — item, durability,
//! location slot, categories, fuel, size, breaks_into, and
//! install/removal/repair requirements with `using` expanded
//! exactly as recipe requirements are — and the registry
//! parses it into typed structs. Census counts and spot values
//! were read from the pinned CDDA 0.I-1 JSON
//! (`~/workspace/cdda-stable/cdda-0.I-1/data/json/`) directly.
//!
//! Abstract vehicle parts (24 in the raw corpus) are copy-from
//! parents and are never emitted as defs (the importer's
//! standing rule), so every emitted VehiclePart def is
//! non-abstract; the `abstract` flag in the block says so
//! explicitly rather than leaving slice 1 to guess.

use std::path::PathBuf;

use sim::defs::{DefRegistry, VPartInfo};
use sim::Kind;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn registry() -> DefRegistry {
    DefRegistry::load(&defs_path()).expect("defs.json must load")
}

fn vpart<'a>(reg: &'a DefRegistry, string_id: &str) -> &'a VPartInfo {
    reg.def_by_string(Kind::VehiclePart, string_id)
        .unwrap_or_else(|| panic!("vehicle part {string_id} exists"))
        .vpart
        .as_ref()
        .unwrap_or_else(|| panic!("vehicle part {string_id} carries a vpart block"))
}

/// Vpart `item` references that do not resolve to an Item def,
/// explicitly classified (the known_dangling precedent: classify,
/// never silently drop). Empty at the pinned commit — every one
/// of the 699 parts (462 JSON + 237 synthesized turrets) names a
/// real item. A future data bump that breaks one must add it
/// here with its classification, not delete the assertion.
const KNOWN_DANGLING_VPART_ITEMS: &[(&str, &str, &str)] = &[];

#[test]
fn vpart_census_matches_pinned_corpus() {
    let reg = registry();
    let parts: Vec<_> = reg
        .defs()
        .iter()
        .filter(|d| d.kind_enum() == Kind::VehiclePart)
        .collect();
    assert_eq!(parts.len(), 699, "462 JSON vehicle parts + 237 synthesized turrets");
    // No other kind carries the block.
    assert!(
        reg.defs()
            .iter()
            .filter(|d| d.kind_enum() != Kind::VehiclePart)
            .all(|d| d.vpart.is_none()),
        "vpart block is VehiclePart-only"
    );
    let count = |pred: &dyn Fn(&VPartInfo) -> bool| {
        parts
            .iter()
            .filter(|d| d.vpart.as_ref().is_some_and(pred))
            .count()
    };
    assert_eq!(count(&|_| true), 699, "every VehiclePart def carries a vpart block");
    assert_eq!(count(&|v| v.abstract_), 0, "abstract parents are never emitted");
    assert_eq!(count(&|v| v.item.is_some()), 699, "every part names its install item");
    assert_eq!(count(&|v| v.durability.is_some()), 699, "every part has durability");
    assert_eq!(count(&|v| !v.categories.is_empty()), 699);
    assert_eq!(
        count(&|v| v.requirements.is_some()),
        670,
        "433 JSON parts with requirements + 237 turrets inheriting turret_generic's; \
         29 appliance/null parts carry none upstream"
    );
    let req_count = |pick: &dyn Fn(&sim::defs::VPartRequirements) -> bool| {
        count(&|v| v.requirements.as_ref().is_some_and(pick))
    };
    assert_eq!(req_count(&|r| r.install.is_some()), 630, "393 JSON + 237 turrets");
    assert_eq!(req_count(&|r| r.removal.is_some()), 660, "423 JSON + 237 turrets");
    assert_eq!(req_count(&|r| r.repair.is_some()), 363, "JSON only; turret_generic has no repair");
    assert_eq!(
        count(&|v| v.location.is_some()),
        621,
        "384 JSON parts with a non-empty slot + 237 turrets (on_roof)"
    );
    assert_eq!(count(&|v| v.fuel_type.is_some()), 64);
    assert_eq!(count(&|v| !v.fuel_options.is_empty()), 14);
    assert_eq!(
        count(&|v| v.size_ml.is_some()),
        101,
        "cargo capacity (JSON `size`, incl. eight parts at \"0 ml\")"
    );
    assert_eq!(
        count(&|v| !v.breaks_into.is_empty()),
        679,
        "442 JSON parts with a non-empty breaks_into (3 carry an empty \
         list upstream: cargo_space_external, null, tearer) + 237 \
         turrets inheriting turret_generic's scrap list"
    );
    // The core editing triple: non-abstract parts a player could
    // install/remove/repair must resolve item + durability +
    // requirements together.
    assert_eq!(
        count(&|v| !v.abstract_
            && v.item.is_some()
            && v.durability.is_some()
            && v.requirements.is_some()),
        670
    );
}

#[test]
fn vpart_item_references_resolve_or_are_classified() {
    let reg = registry();
    let mut dangling: Vec<(String, String)> = Vec::new();
    for d in reg.defs().iter().filter(|d| d.kind_enum() == Kind::VehiclePart) {
        let item = d
            .vpart
            .as_ref()
            .and_then(|v| v.item.as_deref())
            .expect("every part names its install item");
        if reg.def_by_string(Kind::Item, item).is_none() {
            dangling.push((d.string_id.clone(), item.to_string()));
        }
    }
    let classified: Vec<(String, String)> = KNOWN_DANGLING_VPART_ITEMS
        .iter()
        .map(|(part, item, _why)| (part.to_string(), item.to_string()))
        .collect();
    assert_eq!(
        dangling, classified,
        "unclassified dangling vpart item references (classify in \
         KNOWN_DANGLING_VPART_ITEMS, do not drop)"
    );
}

#[test]
fn vpart_spot_checks_match_json() {
    let reg = registry();

    // vehicleparts/wheel.json: item wheel, durability 200,
    // location under, install mechanics 0 / "15 m" /
    // using vehicle_fasten (tools: lug_wrench / wrench_large /
    // cordless_impact_wrench alternatives).
    let wheel = vpart(&reg, "wheel");
    assert_eq!(wheel.item.as_deref(), Some("wheel"));
    assert_eq!(wheel.durability, Some(200));
    assert_eq!(wheel.location.as_deref(), Some("under"));
    assert_eq!(wheel.categories, vec!["movement".to_string()]);
    let install = wheel
        .requirements
        .as_ref()
        .and_then(|r| r.install.as_ref())
        .expect("wheel install requirement");
    assert_eq!(install.skills, vec![("mechanics".to_string(), 0)]);
    assert_eq!(install.time_seconds, Some(900));
    assert!(
        install
            .tools
            .iter()
            .flatten()
            .any(|(id, _)| id == "lug_wrench"),
        "vehicle_fasten expanded into tool alternatives: {:?}",
        install.tools
    );
    // breaks_into ranges survive: scrap count [1, 2].
    let scrap = wheel
        .breaks_into
        .iter()
        .find(|b| b.item.as_deref() == Some("scrap"))
        .expect("wheel breaks into scrap");
    assert_eq!((scrap.count_min, scrap.count_max), (Some(1), Some(2)));

    // vehicleparts/frames.json frame (via frame_abstract):
    // install mechanics 1 / "60 m", repair "9 m".
    let frame = vpart(&reg, "frame");
    assert_eq!(frame.item.as_deref(), Some("frame"));
    assert_eq!(frame.location.as_deref(), Some("structure"));
    let freq = frame.requirements.as_ref().expect("frame requirements");
    let finstall = freq.install.as_ref().expect("frame install");
    assert_eq!(finstall.skills, vec![("mechanics".to_string(), 1)]);
    assert_eq!(finstall.time_seconds, Some(3600));
    assert_eq!(
        freq.repair.as_ref().and_then(|r| r.time_seconds),
        Some(540),
        "frame repair \"9 m\""
    );

    // vehicleparts/combustion.json engine_v8 (via
    // gasoline_engine): item v8_combustion, durability 400,
    // fuel_type gasoline, install mechanics 3 / "60 m" /
    // using vehicle_wrench_2 (quality WRENCH 2).
    let engine = vpart(&reg, "engine_v8");
    assert_eq!(engine.item.as_deref(), Some("v8_combustion"));
    assert_eq!(engine.durability, Some(400));
    assert_eq!(engine.location.as_deref(), Some("engine_block"));
    assert_eq!(engine.fuel_type.as_deref(), Some("gasoline"));
    let einst = engine
        .requirements
        .as_ref()
        .and_then(|r| r.install.as_ref())
        .expect("engine_v8 install");
    assert_eq!(einst.skills, vec![("mechanics".to_string(), 3)]);
    assert_eq!(einst.time_seconds, Some(3600));
    assert_eq!(einst.qualities, vec![("WRENCH".to_string(), 2)]);

    // battery_car: fuel_type battery, literal install
    // qualities [{WRENCH 1}] and time "50 s" (no `using`).
    let battery = vpart(&reg, "battery_car");
    assert_eq!(battery.fuel_type.as_deref(), Some("battery"));
    assert_eq!(battery.durability, Some(120));
    let binst = battery
        .requirements
        .as_ref()
        .and_then(|r| r.install.as_ref())
        .expect("battery_car install");
    assert_eq!(binst.time_seconds, Some(50));
    assert_eq!(binst.qualities, vec![("WRENCH".to_string(), 1)]);

    // seat: size "25 L" cargo capacity -> 25000 ml.
    assert_eq!(vpart(&reg, "seat").size_ml, Some(25_000));
}

#[test]
fn vpart_synthesized_turrets_inherit_generic_block() {
    let reg = registry();
    // turret_m249 is synthesized from turret_generic
    // (veh_type.cpp:568-632): item is the gun, the rest of the
    // block is the generic's — durability 400, location
    // on_roof, install "100 s" / removal "50 s", no repair.
    let turret = vpart(&reg, "turret_m249");
    assert_eq!(turret.item.as_deref(), Some("m249"));
    assert_eq!(turret.durability, Some(400));
    assert_eq!(turret.location.as_deref(), Some("on_roof"));
    assert_eq!(turret.categories, vec!["warfare".to_string()]);
    let req = turret.requirements.as_ref().expect("turret requirements");
    assert_eq!(req.install.as_ref().and_then(|r| r.time_seconds), Some(100));
    assert_eq!(req.removal.as_ref().and_then(|r| r.time_seconds), Some(50));
    assert!(req.repair.is_none(), "turret_generic carries no repair requirement");
    assert!(
        turret
            .breaks_into
            .iter()
            .any(|b| b.item.as_deref() == Some("scrap") && b.count_min == Some(6)),
        "turret breaks_into inherited from turret_generic: {:?}",
        turret.breaks_into
    );
}

#[test]
fn vpart_block_absent_in_old_defs_json_still_loads() {
    // A pre-slice-0 defs file (no vpart key anywhere) loads
    // with the block defaulted to None — additive-only change,
    // the P1 precedent.
    let text = r#"{
        "connect_groups": [],
        "defs": [{
            "id": 1, "string_id": "wheel", "name": "wheel", "kind": 6,
            "flags": ["WHEEL"], "hot_flags": 0, "move_cost": null,
            "hp": null, "melee_dice": 0, "melee_dice_sides": 0,
            "melee_bonus": 0, "connect_groups": [],
            "connects_to_groups": [], "rotate_to_groups": [],
            "open_result": null, "close_result": null,
            "bash_result": null, "looks_like": null,
            "roof_result": null, "fg_ref": -1, "bg_ref": -1,
            "color": null
        }]
    }"#;
    let reg = DefRegistry::from_json(text).expect("old defs.json loads");
    let wheel = reg.def_by_string(Kind::VehiclePart, "wheel").expect("wheel");
    assert!(wheel.vpart.is_none());
}
