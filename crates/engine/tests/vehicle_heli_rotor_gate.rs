//! Helicopter rotor placement (Joey 2026-12-08): the
//! synthesized rotor's blades overhang tiles the rotor
//! part does not mount on. `vehicle_fine_scene` used to
//! drop every composed model with no mount at its tile
//! (only the bus height-overflow, one level above a
//! mount, was placed), so the blades would have been
//! truncated to the fuselage footprint in-game even
//! though the composer built them. Overhang models now
//! place by the vehicle transform (reference mount +
//! quarter-turn rotation of the tile delta); only exact
//! mounts count as covered, so an overhang never
//! suppresses a coarse stamp.
//!
//! Failing-first: on the pre-fix placement every
//! placement sits inside the footprint rows.

use std::collections::HashMap;
use std::path::PathBuf;

use engine::frame::VehicleScene;
use engine::scene_prep::vehicle_fine_scene;

fn ultica_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}

/// The real 2seater2 layout (voxelizer representative
/// fixture) as a wire-shaped scene: abs = mount rotated
/// by `turns` quarter turns, offset to (30, 30, 0).
fn heli_scene(turns: u8) -> VehicleScene {
    let mut names: HashMap<String, u32> = HashMap::new();
    let mut vpart_names: HashMap<u32, String> = HashMap::new();
    let mut parts = Vec::new();
    for line in include_str!("../../voxelizer/tests/fixtures/vehicle_height_representatives.txt")
        .lines()
    {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f[0] != "2seater2" {
            continue;
        }
        let (x, y) = (f[1].parse::<i32>().unwrap(), f[2].parse::<i32>().unwrap());
        let base = f[3].to_string();
        let id = *names.entry(base.clone()).or_insert_with(|| {
            let id = vpart_names.len() as u32 + 1;
            vpart_names.insert(id, base);
            id
        });
        let (mut ax, mut ay) = (x, y);
        for _ in 0..turns {
            (ax, ay) = (-ay, ax);
        }
        parts.push(vehicles::PartModel {
            key: vehicles::PartKey { vpart: id, mount: [x, y, 0] },
            abs_pos: [ax + 30, ay + 30, 0],
            hp_frac: 255,
            open: false,
            broken: false,
            roof: f[4] == "1",
            variant: String::new(),
        });
    }
    VehicleScene {
        models: vec![vehicles::VehicleModel {
            id: 1,
            name: "2seater2".to_string(),
            face_deg: turns as f32 * 90.0,
            parts,
        }],
        vpart_names,
    }
}

#[test]
fn rotor_overhang_places_outside_the_footprint() {
    if !ultica_dir().join("materials.json").exists() {
        eprintln!("SKIP: no ultica pack (assets/ultica_run1)");
        return;
    }
    for turns in [0u8, 1] {
        let scene = heli_scene(turns);
        // Footprint bounds from the mounts themselves.
        let xs: Vec<i32> = scene.models[0].parts.iter().map(|p| p.abs_pos[0]).collect();
        let ys: Vec<i32> = scene.models[0].parts.iter().map(|p| p.abs_pos[1]).collect();
        let (fx0, fx1) = (*xs.iter().min().unwrap(), *xs.iter().max().unwrap());
        let (fy0, fy1) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
        let (prop, covered) = vehicle_fine_scene(&scene, &ultica_dir())
            .expect("fine scene builds")
            .expect("heli composes");
        assert!(
            prop.placements.iter().all(|p| p.quarter_turns == turns),
            "turns={turns}: placements carry the vehicle rotation"
        );
        let overhang: Vec<_> = prop
            .placements
            .iter()
            .filter(|p| p.x < fx0 || p.x > fx1 || p.y < fy0 || p.y > fy1)
            .collect();
        assert!(
            overhang.len() >= 4,
            "turns={turns}: rotor blade overhang placements {}, want >= 4 \
             (footprint x {fx0}..={fx1} y {fy0}..={fy1})",
            overhang.len()
        );
        // Overhang never suppresses a coarse stamp:
        // covered stays inside the footprint.
        assert!(
            covered
                .iter()
                .all(|c| (fx0..=fx1).contains(&c[0]) && (fy0..=fy1).contains(&c[1])),
            "turns={turns}: covered tiles stay in the footprint"
        );
    }
}
