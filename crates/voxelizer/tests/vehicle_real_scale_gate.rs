//! Real-car scale gate (variant B, Joey's call 2026-12-08
//! after the A/B/C mockups; diagnosis
//! ~/workspace/your_files/car-diagnosis-iso-measurements-2026-12-07.md
//! §3/§5, mockups ~/workspace/your_files/car-mockups-2026-12-08/).
//!
//! The Stage-G profile was z-level scale: roof 2.50–2.81 m,
//! beltline 1.63 m, wheel disc 1 m wide × 2 m tall (the
//! constructor mixed fine columns with mockup-unit heights),
//! a fixed blue roof, and a roof slab floating over the city
//! stub's part-less (0,±1) tiles. Variant B is real-car
//! scale: roof top 1.44 m (fine row 45), beltline 0.94 m
//! (row 29 top), wheel 0.69 m diameter (22 fine rows/cols,
//! bottom at the ground), roof in the vehicle paint, and no
//! roof over tiles with no parts.
//!
//! Synthetic sprites with known colours: roof/windshield
//! chromatic blue (the real vp_roof/vp_windshield plan
//! views), door/trunk dominant [41,41,41] and halfboard
//! [153,153,153], so the vehicle paint (median achromatic
//! dominant) is [41,41,41] — the paint Joey saw in mockup B.

use voxelizer::vehicle::{compose_vehicle, PartSpot, VehicleLayout};

fn spot(base: &str) -> PartSpot {
    PartSpot { base: base.to_string(), roof: false, open: false, broken: false, hp_frac: 255 }
}

fn roof_spot() -> PartSpot {
    PartSpot { base: "roof".to_string(), roof: true, open: false, broken: false, hp_frac: 255 }
}

fn solid(c: [u8; 3]) -> image::RgbaImage {
    image::RgbaImage::from_pixel(32, 32, image::Rgba([c[0], c[1], c[2], 255]))
}

fn sprites(id: &str) -> Option<image::RgbaImage> {
    match id {
        "vp_roof" | "vp_windshield" => Some(solid([24, 123, 180])),
        "vp_door" | "vp_trunk" => Some(solid([41, 41, 41])),
        "vp_halfboard" | "vp_halfboard_horizontal" => Some(solid([153, 153, 153])),
        "vp_wheel" => {
            let mut img = solid([0, 0, 0]);
            img.put_pixel(16, 16, image::Rgba([128, 128, 128, 255]));
            Some(img)
        }
        "vp_frame" | "frame" | "vp_seat" | "seat" | "vp_controls" => Some(solid([100, 100, 100])),
        _ => None,
    }
}

/// The city stub exactly as citygen spawns it (14 parts,
/// 3×3 footprint, (0,±1) part-less).
fn city_stub() -> VehicleLayout {
    let mut layout = VehicleLayout::default();
    for t in [(1, -1), (1, 1), (-1, -1), (-1, 1)] {
        layout.tiles.insert((t.0, t.1, 0), vec![spot("wheel")]);
    }
    layout.tiles.insert(
        (1, 0, 0),
        vec![spot("frame"), spot("controls"), spot("engine_v8"), spot("windshield")],
    );
    layout.tiles.insert((-1, 0, 0), vec![spot("frame"), spot("tank"), spot("trunk")]);
    layout.tiles.insert((0, 0, 0), vec![spot("frame"), spot("seat"), roof_spot()]);
    layout
}

fn model_at<'a>(
    models: &'a [((i32, i32, i32), voxelizer::PropModel)],
    tile: (i32, i32),
) -> Option<&'a voxelizer::PropModel> {
    models.iter().find(|(k, _)| *k == (tile.0, tile.1, 0)).map(|(_, m)| m)
}

fn top_at(models: &[((i32, i32, i32), voxelizer::PropModel)], tile: (i32, i32), lx: u32, ly: u32) -> i32 {
    let Some(m) = model_at(models, tile) else { return -1 };
    (0..96i32).rev().find(|&y| m.get(lx, y as u32, ly).is_some()).unwrap_or(-1)
}

#[test]
fn roof_top_is_real_car_height() {
    let models = compose_vehicle(&city_stub(), &sprites);
    let max_y = models
        .iter()
        .flat_map(|(_, m)| {
            (0..32u32).flat_map(move |lx| {
                (0..32u32).filter_map(move |ly| {
                    (0..96i32).rev().find(|&y| m.get(lx, y as u32, ly).is_some())
                })
            })
        })
        .max()
        .expect("stub composes");
    // Roof top 1.44 m = fine row 45 (23 mockup units × 2,
    // top row 45). The old profile topped out at row 89.
    assert!((43..=45).contains(&max_y), "roof top fine row {max_y}, want 43..=45 (1.44 m)");
}

#[test]
fn deck_is_real_car_beltline() {
    // A halfboard tile that is neither front, rear, nor the
    // rear-glass ramp: its top is the plain deck height.
    let mut layout = VehicleLayout::default();
    for ty in [0, 1] {
        layout.tiles.insert((-1, ty, 0), vec![spot("frame")]);
        layout.tiles.insert((0, ty, 0), vec![spot("halfboard")]);
        layout.tiles.insert((1, ty, 0), vec![spot("frame")]);
    }
    let models = compose_vehicle(&layout, &sprites);
    let top = top_at(&models, (0, 0), 16, 16);
    // Beltline 0.94 m = DECK 15 mockup = fine rows ..30.
    assert!((28..=30).contains(&top), "deck top fine row {top}, want 28..=30 (0.94 m)");
}

#[test]
fn wheel_is_a_round_real_car_wheel_on_the_ground() {
    let models = compose_vehicle(&city_stub(), &sprites);
    let m = model_at(&models, (1, -1)).expect("wheel tile composes");
    // Tyre voxels on the outer rows (ly 0..3 for row_lo).
    let mut ys: Vec<i32> = Vec::new();
    let mut xs: Vec<i32> = Vec::new();
    for lx in 0..32u32 {
        for ly in 0..3u32 {
            for y in 0..96u32 {
                if let Some(c) = m.get(lx, y, ly) {
                    // Tyre black or hub grey — the wheel
                    // constructor's two colours.
                    if [c[0], c[1], c[2]] == [0, 0, 0] || [c[0], c[1], c[2]] == [128, 128, 128] {
                        xs.push(lx as i32);
                        ys.push(y as i32);
                    }
                }
            }
        }
    }
    assert!(!ys.is_empty(), "wheel tyre voxels present");
    let (y0, y1) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
    let (x0, x1) = (*xs.iter().min().unwrap(), *xs.iter().max().unwrap());
    // 0.69 m diameter = 22 fine rows and 22 fine columns,
    // bottom at the ground. The old disc was 33 cols ×
    // 64 rows — a 2 m tall ellipse.
    assert_eq!(y0, 0, "wheel bottom fine row");
    assert!((20..=24).contains(&(y1 - y0 + 1)), "wheel height {} fine rows, want ~22", y1 - y0 + 1);
    assert!((20..=24).contains(&(x1 - x0 + 1)), "wheel width {} fine cols, want ~22", x1 - x0 + 1);
}

#[test]
fn no_roof_over_part_less_tiles() {
    let models = compose_vehicle(&city_stub(), &sprites);
    for tile in [(0, -1), (0, 1)] {
        let top = top_at(&models, tile, 16, 16);
        assert!(
            top < 40,
            "part-less stub tile {tile:?} has voxels up to fine row {top} (floating roof)"
        );
    }
}

#[test]
fn roof_takes_vehicle_paint_not_fixed_blue() {
    let models = compose_vehicle(&city_stub(), &sprites);
    let m = model_at(&models, (0, 0)).expect("cabin tile composes");
    let top = (0..96u32).rev().find_map(|y| m.get(16, y, 16)).expect("roof voxel");
    assert_eq!(
        [top[0], top[1], top[2]],
        [41, 41, 41],
        "roof top colour is the vehicle paint, not fixed blue [24,123,180]"
    );
}
