//! Vehicle height classes (Joey approved the mockups
//! 2026-12-08, "build height classes as mocked";
//! ~/workspace/your_files/vehicle-height-classes-2026-12-08/).
//! One sedan profile composed every vehicle at 1.44 m:
//! armored cars, buses, cube vans and semi cabs all wore
//! the sedan roofline with air between the 0.94 m beltline
//! and the roof slab. Each class now carries its own
//! profile (clearance, deck/sill, glass band, roof) and
//! body sides extend to the class roof — no floating slab.
//!
//! Heights are asserted in fine rows (1 row = 3.125 cm;
//! top row N means the roof surface sits at (N+1) rows):
//! sedan 45 (1.44 m), SUV/pickup 57 (1.81 m), van box 93
//! (2.94 m), bus 101 (3.19 m — crosses the 3.0 m z-level,
//! so the overflow rows compose into a model one level
//! up), truck cab 89 (2.81 m), armored light 59 (1.88 m),
//! armored heavy 85 (2.69 m), heli cabin 79 (2.50 m)
//! under the synthesized rotor's hub cap at 91 (2.88 m;
//! Joey 2026-12-08, vehicle_heli_rotor_gate).
//!
//! Representative layouts are the real fork prototypes
//! (fixtures/vehicle_height_representatives.txt, resolved
//! 2026-12-08); sprites are synthetic opaque so the gate
//! pins geometry, not art. The assignment rule is also
//! validated over all 253 concrete prototypes
//! (fixtures/vehicle_prototype_classes.txt).

use std::collections::BTreeMap;
use voxelizer::vehicle::{
    classify_features, classify_vehicle, compose_vehicle, ClassFeatures, HeightClass, PartSpot,
    VehicleLayout,
};

fn sprites(_: &str) -> Option<image::RgbaImage> {
    Some(image::RgbaImage::from_pixel(
        32,
        32,
        image::Rgba([120, 120, 120, 255]),
    ))
}

fn representatives() -> BTreeMap<String, VehicleLayout> {
    let mut out: BTreeMap<String, VehicleLayout> = BTreeMap::new();
    for line in include_str!("fixtures/vehicle_height_representatives.txt").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let (x, y) = (f[1].parse().unwrap(), f[2].parse().unwrap());
        out.entry(f[0].to_string()).or_default().tiles.entry((x, y, 0)).or_default().push(PartSpot {
            base: f[3].to_string(),
            roof: f[4] == "1",
            open: false,
            broken: false,
            hp_frac: 255,
        });
    }
    out
}

/// Highest composed fine row, counting a model composed
/// one z-level up (bus overflow) at +96 rows.
fn top_row(layout: &VehicleLayout) -> i32 {
    compose_vehicle(layout, &sprites)
        .iter()
        .flat_map(|((_, _, zl), m)| {
            m.voxels.iter().enumerate().filter_map(move |(i, v)| {
                v.map(|_| zl * 96 + (i / (32 * 32)) as i32)
            })
        })
        .max()
        .expect("vehicle composes")
}

#[test]
fn representative_heights_match_mocked_classes() {
    let reps = representatives();
    let want: [(&str, i32); 13] = [
        ("car", 45),          // sedan 1.44 m, unchanged
        ("suv", 57),          // SUV 1.81 m
        ("pickup", 57),       // pickup rides in SUV class, as mocked
        ("cube_van", 93),     // van box 2.94 m
        ("schoolbus", 101),   // bus 3.19 m, overflow level included
        ("semi_truck", 89),   // truck cab 2.81 m
        ("flatbed_truck", 89),
        ("humvee", 59),       // armored light 1.88 m
        ("armored_car", 85),  // armored heavy 2.69 m
        ("apc", 85),
        ("2seater2", 91),     // heli: cabin 2.50 m (row 79), synthesized rotor hub cap 2.88 m (Joey 2026-12-08, vehicle_heli_rotor_gate)
        ("bicycle", 35),      // thin, landed 1.10 m
        ("motorcycle", 38),   // thin, landed 1.20 m
    ];
    for (id, rows) in want {
        let got = top_row(&reps[id]);
        assert!(
            (rows - 2..=rows).contains(&got),
            "{id} top fine row {got}, want ~{rows} ({} m)",
            (rows + 1) as f64 * 0.03125
        );
    }
}

#[test]
fn bus_overflow_composes_one_level_up() {
    // The fine stamper caps a model at the layer depth
    // (96 rows, one z-level); the bus roof at 3.19 m must
    // arrive as an overflow model keyed one level up, not
    // be silently capped at 3.00 m.
    let reps = representatives();
    let models = compose_vehicle(&reps["schoolbus"], &sprites);
    assert!(
        models.iter().any(|((_, _, zl), _)| *zl == 1),
        "bus has an overflow model at z-level +1"
    );
    assert!(
        models.iter().all(|(_, m)| m.size[1] <= 96),
        "every model fits one z-level for the stamper"
    );
}

#[test]
fn walls_reach_the_roof_no_floating_slab() {
    // Cube van box side: a board tile on the box edge row
    // must be solid from the deck to the box roof
    // underside (row 92), not stop at a beltline with air
    // above. Same for the armored car's hdboard side.
    let reps = representatives();
    for (id, want_top) in [("cube_van", 90), ("armored_car", 82), ("schoolbus", 98)] {
        let models = compose_vehicle(&reps[id], &sprites);
        // Join base and overflow models per tile column.
        let mut col_top: BTreeMap<(i32, i32, u32, u32), i32> = BTreeMap::new();
        let mut col_mid: std::collections::HashSet<(i32, i32, u32, u32)> = Default::default();
        for ((tx, ty, zl), m) in &models {
            for lx in 0..32u32 {
                for ly in [0u32, 1, 30, 31] {
                    for y in 0..96i32 {
                        if m.get(lx, y as u32, ly).is_some() {
                            let key = (*tx, *ty, lx, ly);
                            let top = col_top.entry(key).or_insert(-1);
                            *top = (*top).max(zl * 96 + y);
                            if *zl == 0 && y == 40 {
                                col_mid.insert(key);
                            }
                        }
                    }
                }
            }
        }
        let best = col_top
            .iter()
            .filter(|(k, _)| col_mid.contains(k))
            .map(|(_, v)| *v)
            .max()
            .unwrap_or(-1);
        assert!(best >= want_top, "{id} outer wall top row {best}, want >= {want_top}");
    }
}

#[test]
fn truck_cab_inset_steep_windshield_sleeper_step() {
    // Joey 2026-12-08: the semi cab read as one cargo box
    // (full-width walls/roof at 2.81 m, full-tile
    // windshield ramp). Truck-cab tweak, same footprint
    // and height: upper cab inset 12 fine cells a side
    // above the deck, windshield slope run shortened to
    // 18 fine cells, sleeper roof stepped 2 units below
    // the cab roof. Flatbed (cab only, no sleeper) gets
    // the inset + steep windshield, no step.
    let reps = representatives();
    for id in ["semi_truck", "flatbed_truck"] {
        let models = compose_vehicle(&reps[id], &sprites);
        assert_eq!(top_row(&reps[id]), 89, "{id} still 2.81 m");
        // Upper cab (row 70, in the glass band) at the cab
        // column tx=0 spans at most the 5-tile body
        // (160 fine cells) minus the 12-cell inset a side.
        let mut gy: Vec<i32> = Vec::new();
        // Windshield glass in the front glass column tx=1
        // must end by lx=18 (steep slope), not ramp the
        // whole tile to the hood.
        let mut glass_lx_max = -1i32;
        for ((tx, ty, _), m) in &models {
            for lx in 0..32u32 {
                for ly in 0..32u32 {
                    if *tx == 0 && m.get(lx, 70, ly).is_some() {
                        gy.push(ty * 32 + ly as i32);
                    }
                    if *tx == 1 {
                        if let Some(px) = m.get(lx, 60, ly) {
                            if [px[0], px[1], px[2]] == [70, 92, 110] {
                                glass_lx_max = glass_lx_max.max(lx as i32);
                            }
                        }
                    }
                }
            }
        }
        let span = gy.iter().max().unwrap() - gy.iter().min().unwrap() + 1;
        assert!(span <= 136, "{id} upper cab span {span} fine cells, want <= 136 (inset)");
        assert!(
            (0..=18).contains(&glass_lx_max),
            "{id} windshield glass reaches lx={glass_lx_max}, want <= 18 (steep)"
        );
    }
    // Sleeper step: semi roof columns behind the cab
    // (tx=-1,-2) top out at row 85 (43 units), cab at 89.
    let models = compose_vehicle(&reps["semi_truck"], &sprites);
    for want_tx in [-1, -2] {
        let top = models
            .iter()
            .filter(|((tx, _, _), _)| *tx == want_tx)
            .flat_map(|(_, m)| {
                m.voxels.iter().enumerate().filter_map(|(i, v)| {
                    v.map(|_| (i / (32 * 32)) as i32)
                })
            })
            .max()
            .expect("sleeper column composes");
        assert_eq!(top, 85, "semi sleeper tx={want_tx} top row {top}, want 85 (stepped)");
    }
}

#[test]
fn assignment_rule_on_representatives() {
    let reps = representatives();
    let want: [(&str, HeightClass); 13] = [
        ("car", HeightClass::Sedan),
        ("suv", HeightClass::Suv),
        ("pickup", HeightClass::Suv),
        ("cube_van", HeightClass::Van),
        ("schoolbus", HeightClass::Bus),
        ("semi_truck", HeightClass::Truck),
        ("flatbed_truck", HeightClass::Truck),
        ("humvee", HeightClass::ArmoredLight),
        ("armored_car", HeightClass::ArmoredHeavy),
        ("apc", HeightClass::ArmoredHeavy),
        ("2seater2", HeightClass::Helicopter),
        ("bicycle", HeightClass::Thin),
        ("motorcycle", HeightClass::Thin),
    ];
    for (id, class) in want {
        assert_eq!(classify_vehicle(&reps[id]), class, "{id} class");
    }
}

#[test]
fn assignment_validated_over_all_253_prototypes() {
    // Every concrete prototype in the fork data, features
    // resolved 2026-12-08. The expected class column is
    // the validated assignment; the distribution assert
    // keeps a rule edit from silently reclassifying the
    // fleet.
    let mut dist: BTreeMap<HeightClass, usize> = BTreeMap::new();
    let mut n = 0;
    for line in include_str!("fixtures/vehicle_prototype_classes.txt").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| f[i].parse::<i32>().unwrap();
        let feats = ClassFeatures {
            length: num(1),
            width: num(2),
            occupied_tiles: num(3),
            roof_tiles: num(4),
            rotor: num(5),
            hdroof: num(6),
            hdboard: num(7),
            wheel_armor: num(8),
            aisle: num(9),
            seat: num(10),
            board: num(11),
            wheel_wide: num(12),
            windshield: num(13) + num(14),
        };
        let got = classify_features(&feats);
        assert_eq!(got.name(), f[15], "prototype {} class", f[0]);
        *dist.entry(got).or_default() += 1;
        n += 1;
    }
    assert_eq!(n, 253, "all concrete prototypes covered");
    let want: [(HeightClass, usize); 9] = [
        (HeightClass::Sedan, 106),
        (HeightClass::Thin, 46),
        (HeightClass::Suv, 36),
        (HeightClass::Van, 20),
        (HeightClass::Helicopter, 16),
        (HeightClass::Truck, 11),
        (HeightClass::ArmoredHeavy, 8),
        (HeightClass::Bus, 6),
        (HeightClass::ArmoredLight, 4),
    ];
    for (class, count) in want {
        assert_eq!(dist.get(&class), Some(&count), "{class:?} distribution");
    }
}
