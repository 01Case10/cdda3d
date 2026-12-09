//! Wheel variants / hd* fallbacks / thin profile / per-part
//! damage / hdroof colour gate (Joey 2026-12-08: orange
//! armored roof, sideways armored wheels, damage invisible
//! on the fine path; test report
//! vehicle-models-test-2026-12-08.md).
//!
//! Synthetic sprites with known colours, like the real-scale
//! gate. Wheel variants must compose as round discs in the
//! vehicle-length plane (x extent ~= z extent, thin across
//! y), bottom on the ground — the old exact-match `wheel`
//! constructor left wheel_wide/wheel_armor/... as square
//! plan-view blocks floating at CLEAR. hd* parts must
//! resolve to their real hd sprites (vp_hdboard_horizontal
//! and kin — the bare vp_hdboard name does not exist).
//! Thin vehicles compose at real height (~1.1 m bicycle,
//! ~1.2 m motorcycle), not 1.88 m. Damage: any part can be
//! damaged — a fully damaged (broken/hp0) part is ABSENT
//! and the frame below it shows through (Joey 2026-12-08,
//! the 2D broken-part rule), partial damage darkens toward
//! black-red, and only the damaged part's voxels change
//! (plus the frame revealed); the undamaged
//! composition is byte-identical to the pre-damage code
//! (hash pinned from the base).

use voxelizer::vehicle::{compose_vehicle, resolve_part_sprite, PartSpot, VehicleLayout};

fn spot(base: &str) -> PartSpot {
    PartSpot { base: base.to_string(), roof: false, open: false, broken: false, hp_frac: 255 }
}
fn broken(base: &str) -> PartSpot {
    PartSpot { broken: true, hp_frac: 0, ..spot(base) }
}
fn roof_spot(base: &str) -> PartSpot {
    PartSpot { roof: true, ..spot(base) }
}

fn solid(c: [u8; 3]) -> image::RgbaImage {
    image::RgbaImage::from_pixel(32, 32, image::Rgba([c[0], c[1], c[2], 255]))
}
fn wheel_sprite() -> image::RgbaImage {
    let mut img = solid([10, 10, 10]);
    for y in 12..20 {
        for x in 12..20 {
            img.put_pixel(x, y, image::Rgba([200, 200, 200, 255]));
        }
    }
    img
}

fn sprites(id: &str) -> Option<image::RgbaImage> {
    match id {
        // The real tileset conventions: vp_roof solid blue,
        // vp_hdroof solid mustard (180,156,24) — neither is
        // the vehicle's paint.
        "vp_roof" => Some(solid([24, 123, 180])),
        "vp_hdroof" => Some(solid([180, 156, 24])),
        "vp_door" | "vp_trunk" => Some(solid([41, 41, 41])),
        "vp_halfboard" | "vp_halfboard_horizontal" => Some(solid([153, 153, 153])),
        // Real hd art colours (armored tan family).
        "vp_hdboard_horizontal" | "vp_hdhalfboard_horizontal" => Some(solid([158, 146, 123])),
        "vp_hddoor_left" | "vp_hddoor_opaque_left" | "vp_hddoor_trunk_front"
        | "vp_hdstowboard_horizontal" | "vp_hdhatch_opaque" => Some(solid([111, 108, 101])),
        "vp_hdframe_horizontal" => Some(solid([119, 119, 119])),
        "vp_frame" | "frame" | "vp_seat" | "seat" | "vp_controls" | "vp_windshield" => {
            Some(solid([100, 100, 100]))
        }
        "vp_saddle" | "vp_basketsm" | "vp_box" | "vp_tank_small" => Some(solid([90, 70, 50])),
        _ if id.starts_with("vp_wheel") => Some(wheel_sprite()),
        _ => None,
    }
}

type Models = Vec<((i32, i32, i32), voxelizer::PropModel)>;

fn model_at<'a>(models: &'a Models, tile: (i32, i32)) -> Option<&'a voxelizer::PropModel> {
    models.iter().find(|(k, _)| *k == (tile.0, tile.1, 0)).map(|(_, m)| m)
}

/// Occupied extent (min, max) per axis over a model, and a
/// simple FNV-1a hash of occupancy + colours.
fn extent(m: &voxelizer::PropModel) -> ([i32; 3], [i32; 3], usize) {
    let (mut lo, mut hi, mut n) = ([i32::MAX; 3], [i32::MIN; 3], 0usize);
    for lx in 0..32u32 {
        for ly in 0..32u32 {
            for y in 0..96u32 {
                if m.get(lx, y, ly).is_some() {
                    n += 1;
                    for (i, v) in [lx as i32, y as i32, ly as i32].iter().enumerate() {
                        lo[i] = lo[i].min(*v);
                        hi[i] = hi[i].max(*v);
                    }
                }
            }
        }
    }
    (lo, hi, n)
}

fn hash(models: &Models) -> u64 {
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
    h
}

/// A two-row vehicle with one wheel variant on the row_lo
/// edge tile (0,0); frame tiles around it.
fn wheel_layout(variant: &str, wheel: PartSpot) -> VehicleLayout {
    let mut layout = VehicleLayout::default();
    layout.tiles.insert((0, 0, 0), vec![spot("frame"), wheel]);
    layout.tiles.insert((0, 1, 0), vec![spot("frame")]);
    layout.tiles.insert((1, 0, 0), vec![spot("frame")]);
    layout.tiles.insert((1, 1, 0), vec![spot("frame")]);
    let _ = variant;
    layout
}

/// Tyre/hub voxels of a wheel tile: (x extent, y extent,
/// ly extent, centre-column top, edge-column top).
fn wheel_measure(m: &voxelizer::PropModel) -> (i32, i32, i32, i32, i32, i32) {
    let (mut x0, mut x1, mut y0, mut y1, mut l0, mut l1) =
        (i32::MAX, i32::MIN, i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    let mut col_top = [i32::MIN; 32];
    for lx in 0..32u32 {
        for ly in 0..32u32 {
            for y in 0..96u32 {
                if let Some(c) = m.get(lx, y, ly) {
                    if [c[0], c[1], c[2]] == [10, 10, 10] || [c[0], c[1], c[2]] == [200, 200, 200] {
                        x0 = x0.min(lx as i32);
                        x1 = x1.max(lx as i32);
                        y0 = y0.min(y as i32);
                        y1 = y1.max(y as i32);
                        l0 = l0.min(ly as i32);
                        l1 = l1.max(ly as i32);
                        col_top[lx as usize] = col_top[lx as usize].max(y as i32);
                    }
                }
            }
        }
    }
    assert!(x1 >= x0, "wheel voxels present");
    let cx = ((x0 + x1) / 2) as usize;
    (x1 - x0 + 1, y1 - y0 + 1, l1 - l0 + 1, y0, col_top[cx], col_top[x0 as usize])
}

#[test]
fn every_wheel_variant_is_a_round_disc_on_the_ground() {
    // (variant, min diameter in fine cells) — radii are
    // assistant-chosen per variant (see vehicle.rs table);
    // the gate pins round / on-ground / correct plane and
    // a sane size band, not the exact radius.
    for (variant, min_d) in [
        ("wheel", 20),
        ("wheel_wide", 22),
        ("wheel_armor", 22),
        ("wheel_slick", 20),
        ("wheel_wood", 24),
        ("wheel_small", 12),
        ("wheel_10", 10),
        ("wheel_caster", 6),
        ("wheel_caster_large", 10),
        ("wheel_barrow", 14),
        ("wheel_tricycle", 16),
        ("wheel_wheelchair", 16),
        ("wheel_skateboard", 4),
    ] {
        let models = compose_vehicle(&wheel_layout(variant, spot(variant)), &sprites);
        let m = model_at(&models, (0, 0)).expect("wheel tile composes");
        let (dx, dy, dly, y0, centre_top, edge_top) = wheel_measure(m);
        assert_eq!(y0, 0, "{variant}: wheel bottom on the ground (min row {y0})");
        assert!(dx >= min_d && dy >= min_d, "{variant}: diameter x{dx} z{dy}, want >= {min_d}");
        assert!(
            (dx - dy).abs() <= 2,
            "{variant}: disc plane along vehicle length — x extent {dx} vs z extent {dy}"
        );
        assert!(dly <= 6, "{variant}: thickness across width {dly} rows, want <= 6 (not sideways)");
        assert!(
            centre_top > edge_top,
            "{variant}: round — centre column top {centre_top}, edge column top {edge_top}"
        );
    }
}

#[test]
fn hd_parts_resolve_to_real_hd_sprites() {
    for (base, want) in [
        ("hdboard", "vp_hdboard_horizontal"),
        ("hddoor", "vp_hddoor_left"),
        ("hddoor_opaque", "vp_hddoor_opaque_left"),
        ("hddoor_trunk", "vp_hddoor_trunk_front"),
        ("hdframe", "vp_hdframe_horizontal"),
        ("hdhalfboard", "vp_hdhalfboard_horizontal"),
        ("hdhatch_opaque", "vp_hdhatch_opaque"),
        ("hdstowboard", "vp_hdstowboard_horizontal"),
        ("hdroof", "vp_hdroof"),
    ] {
        let got = resolve_part_sprite(base, &sprites).map(|(name, _)| name);
        assert_eq!(got.as_deref(), Some(want), "{base} resolves to its hd sprite");
    }
    // And they compose: an hdboard side tile is occupied.
    let mut layout = VehicleLayout::default();
    layout.tiles.insert((0, 0, 0), vec![spot("hdframe"), spot("hdboard")]);
    layout.tiles.insert((0, 1, 0), vec![spot("hdframe"), spot("hddoor")]);
    layout.tiles.insert((1, 0, 0), vec![spot("hdframe")]);
    layout.tiles.insert((1, 1, 0), vec![spot("hdframe")]);
    let models = compose_vehicle(&layout, &sprites);
    let (_, _, n) = extent(model_at(&models, (0, 0)).expect("hdboard tile composes"));
    assert!(n > 1000, "hdboard side composes ({n} voxels)");
}

#[test]
fn hdroof_never_renders_mustard() {
    // Armored cabin: hdroof over hddoor/hdhalfboard sides.
    // The roof takes the hd paint family (tan), never the
    // vp_hdroof sprite's solid mustard (180,156,24).
    let mut layout = VehicleLayout::default();
    for ty in [0, 1] {
        layout.tiles.insert((-1, ty, 0), vec![spot("hdframe"), spot("hdhalfboard")]);
        layout.tiles.insert(
            (0, ty, 0),
            vec![spot("hdframe"), spot("hddoor"), roof_spot("hdroof")],
        );
        layout.tiles.insert((1, ty, 0), vec![spot("hdframe"), spot("hdhalfboard")]);
    }
    let models = compose_vehicle(&layout, &sprites);
    let m = model_at(&models, (0, 0)).expect("cabin tile composes");
    // Height classes (2026-12-08): this hd cabin is
    // armored light, roof top row 59 (1.88 m), not the
    // sedan row 45 this test originally sampled.
    let mut top_colours = std::collections::HashSet::new();
    for lx in 0..32u32 {
        for ly in 0..32u32 {
            if let Some(c) = m.get(lx, 59, ly) {
                top_colours.insert([c[0], c[1], c[2]]);
            }
        }
    }
    assert!(!top_colours.is_empty(), "roof top row occupied");
    for c in &top_colours {
        assert!(
            !(c[0] > 150 && c[1] > 100 && c[2] < 80),
            "roof top colour {c:?} is mustard/orange"
        );
    }
    assert!(
        top_colours.iter().all(|c| c[0] >= c[1] && c[1] >= c[2] && (5..=45).contains(&(c[0] as i32 - c[2] as i32))),
        "roof top takes the hd tan paint family, got {top_colours:?}"
    );
}

#[test]
fn thin_vehicles_are_real_height() {
    // Bicycle: single row, wheel_bicycle + saddle + basket.
    let mut bike = VehicleLayout::default();
    bike.tiles.insert((-1, 0, 0), vec![spot("wheel_bicycle"), spot("basketsm")]);
    bike.tiles.insert((0, 0, 0), vec![spot("saddle")]);
    bike.tiles.insert((1, 0, 0), vec![spot("wheel_bicycle")]);
    let models = compose_vehicle(&bike, &sprites);
    let top = models.iter().map(|(_, m)| extent(m).1[1]).max().unwrap();
    // ~1.1 m = fine row ~35. Old profile: row 59 (1.88 m).
    assert!((28..=37).contains(&top), "bicycle top row {top}, want ~35 (1.1 m)");

    // Motorcycle: single row, wheel_motorbike + saddle + box.
    let mut moto = VehicleLayout::default();
    moto.tiles.insert((-1, 0, 0), vec![spot("wheel_motorbike"), spot("box")]);
    moto.tiles.insert((0, 0, 0), vec![spot("saddle"), spot("tank_small")]);
    moto.tiles.insert((1, 0, 0), vec![spot("wheel_motorbike")]);
    let models = compose_vehicle(&moto, &sprites);
    let top = models.iter().map(|(_, m)| extent(m).1[1]).max().unwrap();
    // ~1.2 m = fine row ~38. Old profile: row 59 (1.88 m).
    assert!((30..=40).contains(&top), "motorcycle top row {top}, want ~38 (1.2 m)");
    // Wheels on the ground.
    let m = model_at(&models, (1, 0)).expect("moto wheel tile");
    assert_eq!(extent(m).0[1], 0, "motorcycle wheel bottom on the ground");
}

/// A small car: door + roof cabin, windshield front, wheel.
fn car_layout(door: PartSpot, roof: PartSpot, wheel: PartSpot, shield: PartSpot) -> VehicleLayout {
    let mut layout = VehicleLayout::default();
    for ty in [0, 1] {
        layout.tiles.insert((-1, ty, 0), vec![spot("frame"), spot("trunk")]);
        layout.tiles.insert((0, ty, 0), vec![spot("frame"), door.clone(), roof.clone()]);
        layout.tiles.insert((1, ty, 0), vec![spot("frame"), shield.clone()]);
    }
    layout.tiles.insert((1, 0, 0), vec![spot("frame"), shield, wheel]);
    layout
}

fn undamaged_car() -> VehicleLayout {
    car_layout(spot("door"), roof_spot("roof"), spot("wheel"), spot("windshield"))
}

#[test]
fn undamaged_composition_is_byte_identical_to_base() {
    // Hash of the undamaged car composed by the pre-damage
    // code (hp_frac threaded, nothing acted on). Damage
    // work must not move a single undamaged voxel.
    let models = compose_vehicle(&undamaged_car(), &sprites);
    assert_eq!(hash(&models), UNDAMAGED_HASH, "undamaged car hash drifted");
}
const UNDAMAGED_HASH: u64 = 7985450569979952340; // composed by the pre-damage base

#[test]
fn broken_door_is_absent_frame_shows_only_its_tile_changes() {
    let base = compose_vehicle(&undamaged_car(), &sprites);
    let mut layout = undamaged_car();
    layout.tiles.insert(
        (0, 0, 0),
        vec![spot("frame"), broken("door"), roof_spot("roof")],
    );
    let dmg = compose_vehicle(&layout, &sprites);
    assert_ne!(hash(&base), hash(&dmg), "broken door changes the model");
    for tile in [(-1, 0), (-1, 1), (0, 1), (1, 0), (1, 1)] {
        let (a, b) = (model_at(&base, tile).unwrap(), model_at(&dmg, tile).unwrap());
        assert_eq!(
            hash(&vec![((tile.0, tile.1, 0), a.clone())]),
            hash(&vec![((tile.0, tile.1, 0), b.clone())]),
            "tile {tile:?} untouched by the door's damage"
        );
    }
    // Fully damaged = absent, frame below shows through
    // (Joey 2026-12-08, the 2D broken-part rule): the
    // door tile loses its door-band voxels, and frame
    // voxels (frame sprite [100,100,100] at FRAME_Z rows)
    // remain visible at the mount.
    let count_band = |m: &voxelizer::PropModel, y0: u32, y1: u32| {
        let mut n = 0usize;
        for lx in 0..32u32 {
            for ly in 0..32u32 {
                for y in y0..y1 {
                    if m.get(lx, y, ly).is_some() {
                        n += 1;
                    }
                }
            }
        }
        n
    };
    let (a, b) = (model_at(&base, (0, 0)).unwrap(), model_at(&dmg, (0, 0)).unwrap());
    assert!(
        count_band(b, 20, 30) < count_band(a, 20, 30) / 2,
        "broken door voxels absent: {} -> {}",
        count_band(a, 20, 30),
        count_band(b, 20, 30)
    );
    assert!(count_band(b, 8, 16) > 0, "frame voxels visible below the broken door");
}

#[test]
fn partial_hp_is_intermediate() {
    let base = compose_vehicle(&undamaged_car(), &sprites);
    let half = compose_vehicle(
        &car_layout(
            PartSpot { hp_frac: 64, ..spot("door") },
            roof_spot("roof"),
            spot("wheel"),
            spot("windshield"),
        ),
        &sprites,
    );
    let full = compose_vehicle(
        &car_layout(broken("door"), roof_spot("roof"), spot("wheel"), spot("windshield")),
        &sprites,
    );
    assert_ne!(hash(&base), hash(&half), "low hp shows");
    assert_ne!(hash(&half), hash(&full), "low hp is not full broken");
}

#[test]
fn broken_roof_and_glass_and_wheel_are_absent() {
    let base = compose_vehicle(&undamaged_car(), &sprites);
    // Broken roof on both cabin tiles: no roof slab rows.
    let mut layout = undamaged_car();
    for ty in [0, 1] {
        layout.tiles.insert(
            (0, ty, 0),
            vec![spot("frame"), spot("door"), PartSpot { roof: true, ..broken("roof") }],
        );
    }
    let dmg = compose_vehicle(&layout, &sprites);
    let top = |models: &Models, tile: (i32, i32)| extent(model_at(models, tile).unwrap()).1[1];
    assert!(top(&base, (0, 0)) >= 44, "undamaged roof present");
    assert!(top(&dmg, (0, 0)) < 44, "broken roof dropped, top {}", top(&dmg, (0, 0)));

    // Broken windshield: glass sheet gone (no GLASS colour
    // on the front tile), body panel remains darkened.
    let dmg = compose_vehicle(
        &car_layout(spot("door"), roof_spot("roof"), spot("wheel"), broken("windshield")),
        &sprites,
    );
    let glass_count = |models: &Models| {
        let m = model_at(models, (1, 1)).unwrap();
        let mut n = 0;
        for lx in 0..32u32 {
            for ly in 0..32u32 {
                for y in 0..96u32 {
                    if let Some(c) = m.get(lx, y, ly) {
                        if [c[0], c[1], c[2]] == voxelizer::vehicle::GLASS {
                            n += 1;
                        }
                    }
                }
            }
        }
        n
    };
    assert!(glass_count(&base) > 0, "undamaged windshield glass present");
    assert_eq!(glass_count(&dmg), 0, "broken windshield glass shattered away");

    // Broken wheel: absent entirely.
    let dmg = compose_vehicle(
        &car_layout(spot("door"), roof_spot("roof"), broken("wheel"), spot("windshield")),
        &sprites,
    );
    let wheel_top = |models: &Models| {
        let m = model_at(models, (1, 0)).unwrap();
        let mut top = 0;
        for lx in 0..32u32 {
            for ly in 0..3u32 {
                for y in 0..96u32 {
                    if let Some(c) = m.get(lx, y, ly) {
                        if [c[0], c[1], c[2]] == [10, 10, 10]
                            || [c[0], c[1], c[2]] == [200, 200, 200]
                        {
                            top = top.max(y as i32);
                        }
                    }
                }
            }
        }
        top
    };
    assert!(wheel_top(&base) >= 20, "undamaged wheel top {}", wheel_top(&base));
    assert_eq!(wheel_top(&dmg), 0, "broken wheel absent, mount/frame shows");
}
