//! Helicopter rotor assets (Joey 2026-12-08: "In a
//! separate work tree, create assets for the
//! helicopter"). No rotor sprite exists in Ultica
//! (`small_civilian_rotors` and kin have no tileset
//! entry), so the rotor is a synthesized composer asset
//! like the bicycle frame tubes (Joey-approved
//! invention, colours sampled from related real art —
//! see vehicle.rs `rotor_assets`). Diameters are the
//! fork's own `rotor_diameter` values (small civilian
//! 8 m, military/apache 15 m, Blackhawk 16 m, Osprey
//! 11 m twin); the fork descriptions say four blades,
//! composed static in an X (45 degrees to the axes, so
//! iso/side/front/top all read). No tail-rotor or skid
//! part exists in any heli prototype, so none is
//! invented.
//!
//! Failing-first: on the pre-rotor composer the 2seater2
//! top row is the cabin roof (79) and no blade voxels
//! exist at all.

use std::collections::BTreeMap;
use voxelizer::vehicle::{classify_vehicle, compose_vehicle, HeightClass, PartSpot, VehicleLayout};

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

type Models = Vec<((i32, i32, i32), voxelizer::PropModel)>;

/// Every occupied voxel as (gx, gy, row, colour) in
/// vehicle fine coordinates; row counts overflow models
/// one z-level up at +96.
fn voxels(models: &Models) -> Vec<(i32, i32, i32, [u8; 3])> {
    let mut out = Vec::new();
    for ((tx, ty, zl), m) in models {
        for lx in 0..32u32 {
            for ly in 0..32u32 {
                for y in 0..96u32 {
                    if let Some(c) = m.get(lx, y, ly) {
                        out.push((
                            tx * 32 + lx as i32,
                            ty * 32 + ly as i32,
                            zl * 96 + y as i32,
                            [c[0], c[1], c[2]],
                        ));
                    }
                }
            }
        }
    }
    out
}

/// Blade colours, sampled from vp_blade_horizontal:
/// main / tip band / leading edge.
const BLADE_COLOURS: [[u8; 3]; 3] = [[71, 71, 71], [196, 196, 196], [135, 135, 135]];

fn blade_voxels(models: &Models) -> Vec<(i32, i32, i32, [u8; 3])> {
    voxels(models).into_iter().filter(|v| BLADE_COLOURS.contains(&v.3)).collect()
}

#[test]
fn small_civilian_rotor_above_cabin_at_fork_diameter() {
    let reps = representatives();
    let layout = &reps["2seater2"];
    assert_eq!(classify_vehicle(layout), HeightClass::Helicopter);
    let models = compose_vehicle(layout, &sprites);
    let all = voxels(&models);
    let top = all.iter().map(|v| v.2).max().unwrap();
    // Cabin roof top row is 79 (2.50 m); the hub tops
    // the rotor at ~2.84 m (row 90).
    assert!((88..=92).contains(&top), "2seater2 top row {top}, want hub ~90");
    let blades = blade_voxels(&models);
    assert!(!blades.is_empty(), "rotor blades compose");
    assert!(
        blades.iter().all(|v| v.2 > 79),
        "every blade voxel sits above the cabin roof row 79"
    );
    // Rotor centre: mount tile x=-1 centre gx=-16, on
    // the fuselage centreline gy=31.5 (body rows -1..2).
    let (cx, cy) = (-16.0f64, 31.5f64);
    let max_r = blades
        .iter()
        .map(|v| ((v.0 as f64 - cx).powi(2) + (v.1 as f64 - cy).powi(2)).sqrt())
        .fold(0.0f64, f64::max);
    // Fork rotor_diameter 8 m = 256 fine cells across,
    // radius 128 cells (3.125 cm each).
    assert!(
        (120.0..=134.0).contains(&max_r),
        "blade tip radius {max_r:.1} fine cells, want ~128 (8 m diameter)"
    );
    // X configuration: blades reach all four quadrants,
    // none along the axes at full radius.
    for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
        assert!(
            blades.iter().any(|v| {
                (v.0 as f64 - cx) * sx as f64 > 60.0 && (v.1 as f64 - cy) * sy as f64 > 60.0
            }),
            "blade reaches quadrant ({sx},{sy})"
        );
    }
    let span_x = blades.iter().map(|v| v.0).max().unwrap() - blades.iter().map(|v| v.0).min().unwrap();
    let span_y = blades.iter().map(|v| v.1).max().unwrap() - blades.iter().map(|v| v.1).min().unwrap();
    // Diagonal tips: projected span ~2*128*cos45 = 181.
    assert!((165..=200).contains(&span_x), "blade span x {span_x} cells");
    assert!((165..=200).contains(&span_y), "blade span y {span_y} cells");
}

#[test]
fn broken_rotor_absent_partial_darkens() {
    let reps = representatives();
    let mut broken = reps["2seater2"].clone();
    for spots in broken.tiles.values_mut() {
        for p in spots.iter_mut() {
            if p.base.contains("rotor") {
                p.broken = true;
                p.hp_frac = 0;
            }
        }
    }
    let models = compose_vehicle(&broken, &sprites);
    let all = voxels(&models);
    assert!(blade_voxels(&models).is_empty(), "broken rotor emits no blades");
    assert_eq!(
        all.iter().map(|v| v.2).max().unwrap(),
        79,
        "broken rotor: cabin roof (2.50 m) is the top again, frame/roof shows through"
    );
    // Partial damage: blades still compose, darkened
    // toward black-red (no voxel keeps the clean blade
    // colour at low hp).
    let mut hurt = reps["2seater2"].clone();
    for spots in hurt.tiles.values_mut() {
        for p in spots.iter_mut() {
            if p.base.contains("rotor") {
                p.hp_frac = 40;
            }
        }
    }
    let models = compose_vehicle(&hurt, &sprites);
    let all = voxels(&models);
    assert!(all.iter().any(|v| v.2 > 79), "partial rotor still composes above cabin");
    assert!(
        blade_voxels(&models).is_empty(),
        "partial damage darkens every blade voxel off the clean colour"
    );
}

fn spot(base: &str) -> PartSpot {
    PartSpot { base: base.to_string(), roof: false, open: false, broken: false, hp_frac: 255 }
}
fn roof_spot(base: &str) -> PartSpot {
    PartSpot { roof: true, ..spot(base) }
}

/// A minimal cabin with one rotor part at (-1, 0).
fn cabin_with_rotor(rotor: &str) -> VehicleLayout {
    let mut layout = VehicleLayout::default();
    for tx in -2..=0 {
        for ty in -1..=1 {
            let mut spots = vec![spot("frame"), spot("board"), roof_spot("roof")];
            if tx == 0 {
                spots.push(spot("windshield"));
            }
            if tx == -1 && ty == 0 {
                spots.push(spot(rotor));
            }
            layout.tiles.insert((tx, ty, 0), spots);
        }
    }
    layout
}

#[test]
fn military_rotor_diameter_and_overflow_level() {
    // Apache part: fork rotor_diameter 15 m; the hub
    // crosses the 3.0 m z-level, so blade rows past 96
    // must arrive as an overflow model one level up
    // (the bus split), never capped.
    let layout = cabin_with_rotor("heavy_duty_military_rotor");
    let models = compose_vehicle(&layout, &sprites);
    assert!(
        models.iter().any(|((_, _, zl), _)| *zl == 1),
        "military rotor overflows one z-level up"
    );
    assert!(models.iter().all(|(_, m)| m.size[1] <= 96), "models fit one level");
    let blades = blade_voxels(&models);
    assert!(!blades.is_empty(), "military blades compose");
    assert!(blades.iter().all(|v| v.2 > 79), "blades above cabin roof");
    let (cx, cy) = (-16.0f64, 15.5f64);
    let max_r = blades
        .iter()
        .map(|v| ((v.0 as f64 - cx).powi(2) + (v.1 as f64 - cy).powi(2)).sqrt())
        .fold(0.0f64, f64::max);
    // 15 m diameter = 480 cells, radius 240.
    assert!(
        (228.0..=252.0).contains(&max_r),
        "military tip radius {max_r:.1} cells, want ~240 (15 m)"
    );
}

#[test]
fn osprey_twin_rotors_at_their_mounts() {
    // Two Osprey rotors (11 m each) at wingtip mounts:
    // each hub stays at its mount, not the centreline.
    let mut layout = VehicleLayout::default();
    for tx in -2..=0 {
        for ty in -8..=8 {
            let mut spots = vec![spot("frame"), spot("halfboard")];
            if (-1..=1).contains(&ty) {
                spots.push(roof_spot("roof"));
                spots.push(spot("board"));
            }
            if tx == -1 && (ty == -8 || ty == 8) {
                spots.push(spot("heavy_duty_military_osprey_rotors"));
            }
            layout.tiles.insert((tx, ty, 0), spots);
        }
    }
    let models = compose_vehicle(&layout, &sprites);
    let blades = blade_voxels(&models);
    assert!(!blades.is_empty(), "osprey blades compose");
    // Mount centres gy = -8*32+16 = -240 and 8*32+16 = 272.
    for cy in [-240.0f64, 272.0] {
        let near = blades
            .iter()
            .filter(|v| (v.1 as f64 - cy).abs() < 40.0)
            .count();
        assert!(near > 100, "blade mass around mount gy={cy}: {near} voxels");
    }
    let max_r = blades
        .iter()
        .map(|v| {
            let cy = if v.1 < 16 { -240.0 } else { 272.0 };
            ((v.0 as f64 + 16.0).powi(2) + (v.1 as f64 - cy).powi(2)).sqrt()
        })
        .fold(0.0f64, f64::max);
    // 11 m diameter = 352 cells, radius 176.
    assert!(
        (166.0..=186.0).contains(&max_r),
        "osprey tip radius {max_r:.1} cells, want ~176 (11 m)"
    );
}

#[test]
fn sedan_composition_unchanged() {
    // No rotor on a non-heli, byte-identical sedan:
    // FNV-1a over the car representative, pinned from
    // the pre-rotor composer (same hash fn as
    // vehicle_wheels_damage_gate).
    let reps = representatives();
    assert_eq!(classify_vehicle(&reps["car"]), HeightClass::Sedan);
    let models = compose_vehicle(&reps["car"], &sprites);
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    };
    let mut sorted: Vec<_> = models.iter().collect();
    sorted.sort_by_key(|(k, _)| *k);
    for ((tx, ty, tz), m) in sorted {
        for v in [tx, ty, tz] {
            for b in v.to_le_bytes() {
                mix(b);
            }
        }
        for lx in 0..32u32 {
            for ly in 0..32u32 {
                for y in 0..96u32 {
                    match m.get(lx, y, ly) {
                        Some(c) => {
                            mix(1);
                            mix(c[0]);
                            mix(c[1]);
                            mix(c[2]);
                        }
                        None => mix(0),
                    }
                }
            }
        }
    }
    assert_eq!(h, SEDAN_HASH, "sedan hash drifted: {h:#018x}");
}

/// Pinned pre-rotor (see test doc).
const SEDAN_HASH: u64 = 0x467e_0f31_53fd_476b;
