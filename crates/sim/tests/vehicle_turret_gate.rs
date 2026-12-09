//! Turret-wire gate (sim half, Joey 2026-12-08 "fix the
//! coarse wire issue"): `turret_<gun>` parts have no static
//! vpart def in the CDDA data — the game synthesizes them at
//! runtime from `turret_generic` for every mountable gun
//! (0.I-1 src/veh_type.cpp:568-632, `vehicles::parts::
//! finalize`; mountable filter :473-491, looks_like :536-562,
//! name "mounted %s" :986-996). The sim-defs importer must
//! reproduce that synthesis, or armored_car/apc/humvee (and
//! every other turret prototype) cannot spawn in the sim at
//! all ("vpart type 'turret_m249' is not a VehiclePart def")
//! and fall back to the coarse stamp on the wire.
//!
//! Failing-first: on the pre-fix tree every turret_<gun>
//! lookup below misses and the armored_car scene fails to
//! build with exactly that error.

use std::path::PathBuf;

use sim::{DefRegistry, Kind, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn registry() -> DefRegistry {
    DefRegistry::load(&defs_path()).expect("defs.json must load")
}

#[test]
fn turret_defs_synthesized_from_generic() {
    let reg = registry();
    // The three named in Joey's order, plus the other
    // prototype turrets and one of each looks_like class.
    for sid in [
        "turret_m249",
        "turret_m2browning",
        "turret_m240",
        "turret_m60",
        "turret_m134",
        "turret_mark19",
        "turret_watercannon",
        "turret_atgm_launcher",
        "turret_cannon_3in_ordnance",
        "turret_hk_g80",
        "turret_laser_rifle",
    ] {
        let d = reg
            .def_by_string(Kind::VehiclePart, sid)
            .unwrap_or_else(|| panic!("{sid} is a VehiclePart def"));
        assert!(
            d.flags.iter().any(|f| f == "TURRET"),
            "{sid} carries the generic's TURRET flag (got {:?})",
            d.flags
        );
    }
    // Synthesis is for every mountable gun, not just the
    // prototype-referenced nine (veh_type.cpp:568 loops the
    // mountable-gun filter over all items).
    let turrets = reg
        .tiledefs()
        .defs
        .as_ref()
        .map(|defs| {
            defs.iter()
                .filter(|d| {
                    d.kind == proto::TileKind::VehiclePart
                        && d.string_id.as_deref().is_some_and(|s| {
                            s.starts_with("turret_") && s != "turret_generic" && s != "turret_mount"
                        })
                })
                .count()
        })
        .unwrap_or(0);
    assert!(
        turrets >= 200,
        "synthesized turret defs for the mountable guns (got {turrets})"
    );

    // Copy-from-generic + gun identity (veh_type.cpp:569-576):
    // name "mounted <gun>" (:986-996), description and colour
    // from the gun item.
    let m249 = reg.def_by_string(Kind::VehiclePart, "turret_m249").unwrap();
    assert_eq!(m249.name, "mounted M249 machine gun");
    assert_eq!(m249.color.as_deref(), Some("light_gray"));
    assert!(
        m249.description.as_deref().is_some_and(|d| d.contains("M249")),
        "turret_m249 description is the gun's (got {:?})",
        m249.description
    );
    // get_looks_like classes (:536-562): machine gun default,
    // liquid sprayer, launcher, railgun, energy weapon.
    for (sid, want) in [
        ("turret_m249", "m249"),
        ("turret_m2browning", "m249"),
        ("turret_watercannon", "watercannon"),
        ("turret_atgm_launcher", "tow_launcher"),
        ("turret_hk_g80", "mounted_hk_g80"),
        ("turret_laser_rifle", "laser_rifle"),
    ] {
        let d = reg.def_by_string(Kind::VehiclePart, sid).unwrap();
        assert_eq!(d.looks_like.as_deref(), Some(want), "{sid} looks_like");
    }
    // Liquid ammo sets USE_TANKS (:586-590 in 0.I-1 numbering
    // the gun_uses_liquid_ammo branch).
    let wc = reg.def_by_string(Kind::VehiclePart, "turret_watercannon").unwrap();
    assert!(
        wc.flags.iter().any(|f| f == "USE_TANKS"),
        "turret_watercannon USE_TANKS (got {:?})",
        wc.flags
    );
    // The generic prototype is hidden after synthesis.
    let generic = reg.def_by_string(Kind::VehiclePart, "turret_generic").unwrap();
    assert!(
        generic.flags.iter().any(|f| f == "NO_INSTALL_HIDDEN"),
        "turret_generic hidden (got {:?})",
        generic.flags
    );
}

#[test]
fn all_prototype_parts_resolve_to_defs() {
    // Sweep: every base part of every concrete prototype in
    // the pinned data (fixtures/vehicle_prototype_parts.txt,
    // 249 prototypes on 0.I-1) resolves to a VehiclePart def.
    // Before the synthesis the nine turret_<gun> ids were the
    // only misses.
    let reg = registry();
    let mut prototypes = 0;
    let mut missing: Vec<String> = Vec::new();
    for line in include_str!("fixtures/vehicle_prototype_parts.txt").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        prototypes += 1;
        let (_proto, parts) = line.split_once('\t').expect("fixture line shape");
        for part in parts.split(',').filter(|p| !p.is_empty()) {
            if reg.def_by_string(Kind::VehiclePart, part).is_none() {
                missing.push(part.to_string());
            }
        }
    }
    assert_eq!(prototypes, 249, "all concrete 0.I-1 prototypes swept");
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "prototype parts without defs: {missing:?}");
}

/// A minimal scene carrying one fixture vehicle
/// (fixtures/armored_vehicles.txt) at origin (12, 12).
fn vehicle_scene(name: &str) -> String {
    let mut text = String::from(
        "name = \"turret_gate\"\nseed = 1\ntime = \"noon\"\nweather = \"clear\"\n\
         player = [2, 2, 0]\n\n[z0]\nlegend = { \",\" = \"t_grass\" }\nmap = [\n",
    );
    for _ in 0..24 {
        text.push_str(&format!("  \"{}\",\n", ",".repeat(24)));
    }
    text.push_str("]\n\n[[vehicle]]\nid = 1\n");
    text.push_str(&format!("name = \"{name}\"\nface_deg = 0.0\norigin = [12, 12, 0]\n"));
    for line in include_str!("fixtures/armored_vehicles.txt").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f[0] != name {
            continue;
        }
        let flags = if f[4] == "1" { 4 } else { 0 };
        text.push_str(&format!(
            "\n[[vpart]]\nvehicle = 1\ntype = \"{}\"\nmount = [{}, {}, 0]\nhp_frac = 255\nflags = {flags}\n",
            f[3], f[1], f[2]
        ));
    }
    text
}

#[test]
fn armored_vehicles_spawn_in_sim() {
    let reg = registry();
    for (name, turret, turret_count) in [
        ("armored_car", "turret_m249", 2),
        ("apc", "turret_m2browning", 1),
        ("humvee", "turret_m240", 1),
    ] {
        let scene = Scene::parse(&vehicle_scene(name)).expect("scene parses");
        let mut world = World::from_scene(&reg, &scene)
            .unwrap_or_else(|e| panic!("{name} spawns in sim: {e}"));
        let snap = world.snapshot(&reg);
        let vehicles = snap.vehicles.as_ref().expect("snapshot carries the vehicle");
        assert_eq!(vehicles.len(), 1, "{name}: one vehicle on the wire");
        let parts = vehicles[0].parts.as_ref().expect("parts on the wire");
        let turret_id = reg.id_of(Kind::VehiclePart, turret);
        assert_ne!(turret_id, 0, "{turret} has a wire id");
        assert_eq!(
            parts.iter().filter(|p| p.vpart == turret_id).count(),
            turret_count,
            "{name}: {turret} parts on the wire"
        );
    }
}
