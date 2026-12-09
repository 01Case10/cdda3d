//! Turret-wire gate (engine half, Joey 2026-12-08 "fix the
//! coarse wire issue"): armored_car / apc / humvee carry
//! `turret_<gun>` parts, which had no sim def — the vehicles
//! could not spawn in the sim, and on the wire one unnamed
//! part made `vehicle_fine_scene` skip the whole vehicle, so
//! the entire armored car fell back to the coarse stamp
//! (mustard roof block, exposed seats). With the synthesized
//! turret defs (sim-defs importer, veh_type.cpp:568-632) the
//! vehicles spawn, derive with vpart names, and compose fine
//! with the turret on the roof.
//!
//! Resilience: one unnamed part no longer nukes the whole
//! vehicle — its tile alone stays coarse (not covered), the
//! rest composes fine.
//!
//! The textured half needs the machine-local model table
//! (assets/ultica_run1, gitignored); without it those
//! assertions loud-skip. The spawn/derivation half needs
//! only the defs.
//!
//! Failing-first: on the pre-fix tree the sim scene fails to
//! build ("vpart type 'turret_m249' is not a VehiclePart
//! def") and the unnamed-part vehicle composes to None.

use std::path::PathBuf;

use engine::scene_prep::vehicle_fine_scene;
use engine::wire::vehicle_scene_for_wire;
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn ultica_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}
fn have_table() -> bool {
    ultica_dir().join("materials.json").exists()
}

/// The fixture layout (crates/sim/tests/fixtures/
/// armored_vehicles.txt) as a sim scene at origin (12, 12).
fn vehicle_scene_text(name: &str) -> String {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../sim/tests/fixtures/armored_vehicles.txt");
    let text = std::fs::read_to_string(&fixture).expect("armored fixture readable");
    let mut out = String::from(
        "name = \"turret_wire_gate\"\nseed = 1\ntime = \"noon\"\nweather = \"clear\"\n\
         player = [2, 2, 0]\n\n[z0]\nlegend = { \",\" = \"t_grass\" }\nmap = [\n",
    );
    for _ in 0..24 {
        out.push_str(&format!("  \"{}\",\n", ",".repeat(24)));
    }
    out.push_str("]\n\n[[vehicle]]\nid = 1\n");
    out.push_str(&format!("name = \"{name}\"\nface_deg = 0.0\norigin = [12, 12, 0]\n"));
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f[0] != name {
            continue;
        }
        let flags = if f[4] == "1" { 4 } else { 0 };
        out.push_str(&format!(
            "\n[[vpart]]\nvehicle = 1\ntype = \"{}\"\nmount = [{}, {}, 0]\nhp_frac = 255\nflags = {flags}\n",
            f[3], f[1], f[2]
        ));
    }
    out
}

/// Spawn the fixture vehicle in the sim and derive its wire
/// vehicle scene — the real path, no hand-seated fixture.
fn wire_vehicle(name: &str) -> engine::frame::VehicleScene {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::parse(&vehicle_scene_text(name)).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene)
        .unwrap_or_else(|e| panic!("{name} spawns in sim: {e}"));
    let snap = world.snapshot(&reg);
    vehicle_scene_for_wire(reg.tiledefs(), &snap).expect("wire vehicle scene derives")
}

#[test]
fn armored_vehicles_compose_fine_on_the_wire_with_turret() {
    if !have_table() {
        eprintln!("SKIP turret wire fine: model table absent (assets/ultica_run1)");
        return;
    }
    for (name, turret) in [
        ("armored_car", "turret_m249"),
        ("apc", "turret_m2browning"),
        ("humvee", "turret_m240"),
    ] {
        let scene = wire_vehicle(name);
        // The turret part is named on the wire (its def
        // exists), so the fine path is not skipped whole.
        let turret_tiles: Vec<[i32; 3]> = scene.models[0]
            .parts
            .iter()
            .filter(|p| scene.vpart_names.get(&p.key.vpart).map(String::as_str) == Some(turret))
            .map(|p| p.abs_pos)
            .collect();
        assert!(!turret_tiles.is_empty(), "{name}: {turret} named on the wire");

        let (fine, covered) = vehicle_fine_scene(&scene, &ultica_dir())
            .expect("fine scene builds")
            .unwrap_or_else(|| panic!("{name} composes fine, not coarse"));
        for tile in &turret_tiles {
            assert!(
                covered.contains(tile),
                "{name}: turret tile {tile:?} is fine-covered (coarse stamp suppressed)"
            );
            // The composed model on the turret tile carries
            // voxels above the hull roofline (armored heavy
            // roof top fine row 85, armored light 59): the
            // turret itself, not just the hull.
            let placement = fine
                .placements
                .iter()
                .find(|p| [p.x, p.y] == [tile[0], tile[1]])
                .unwrap_or_else(|| panic!("{name}: fine model placed on turret tile {tile:?}"));
            let model = fine
                .models
                .iter()
                .find(|(id, _)| *id == placement.furn_id)
                .map(|(_, m)| m)
                .expect("placed model present");
            let (sx, sz) = (model.size[0] as usize, model.size[2] as usize);
            let roof_row = if name == "humvee" { 59 } else { 85 };
            let above = (0..model.voxels.len())
                .filter(|&i| {
                    let y = i / (sx * sz);
                    y > roof_row && model.voxels[i] != engine::materials::PropModelData::EMPTY
                })
                .count();
            assert!(
                above > 100,
                "{name}: turret voxels above roof row {roof_row} on {tile:?} (got {above})"
            );
        }
        // The whole vehicle is covered, not a fragment.
        let occupied: std::collections::HashSet<[i32; 3]> =
            scene.models[0].parts.iter().map(|p| p.abs_pos).collect();
        assert!(
            covered.len() >= occupied.len() - 2,
            "{name}: covered {}/{} occupied tiles",
            covered.len(),
            occupied.len()
        );
    }
}

#[test]
fn one_unnamed_part_leaves_only_its_tile_coarse() {
    if !have_table() {
        eprintln!("SKIP turret wire fallback: model table absent (assets/ultica_run1)");
        return;
    }
    let mut scene = wire_vehicle("armored_car");
    // Make one part unnamed (a fork export whose TileDefs
    // has no name for its vpart id): pick a part on a tile
    // away from the turrets.
    let victim = scene.models[0]
        .parts
        .iter()
        .position(|p| p.key.mount == [2, 1, 0])
        .expect("a part at mount (2,1)");
    let victim_tile = scene.models[0].parts[victim].abs_pos;
    scene.models[0].parts[victim].key.vpart = 9999;
    assert!(!scene.vpart_names.contains_key(&9999));

    let (_fine, covered) = vehicle_fine_scene(&scene, &ultica_dir())
        .expect("fine scene builds")
        .expect("vehicle still composes fine with one unnamed part");
    assert!(
        !covered.contains(&victim_tile),
        "the unnamed part's tile {victim_tile:?} stays coarse (not covered)"
    );
    assert!(
        covered.len() > 20,
        "the rest of the vehicle is fine-covered ({} tiles)",
        covered.len()
    );
}
