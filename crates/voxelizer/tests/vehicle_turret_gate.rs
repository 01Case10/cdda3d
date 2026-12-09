//! Turret composer gate (Joey 2026-12-08 "fix the coarse
//! wire issue", composer half): a `turret_<gun>` part must
//! compose a roof-mounted turret in the fine model from its
//! real Ultica sprite. The tileset art (pngs_incomplete_32x32
//! /vehicle/turrets/turrets.json): vp_m249 / vp_mounted_m240 /
//! vp_mounted_m60 / vp_mounted_m134 / vp_watercannon /
//! vp_tow_launcher / vp_laser_rifle / vp_mounted_hk_g80 and
//! turret_generic all draw the CROWS mount + gun
//! (bg_crows_rotS + vp_machinegun_mounted_rotS family) over a
//! solid tan surround; turret_mount draws the mount alone.
//! The game reaches that art through the synthesized def's
//! looks_like (veh_type.cpp get_looks_like); the composer
//! only sees the base id, so it resolves vp_<gun> /
//! vp_mounted_<gun> / turret_generic in that order.
//!
//! Frame-through damage applies: a broken turret (and mount)
//! emits nothing above the roof.
//!
//! Failing-first: on the pre-fix tree turret_m249 resolves
//! no sprite (vp_turret_m249 / turret_m249 do not exist) and
//! composes nothing; turret_mount extrudes its whole tan
//! tile as a deck slab.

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

const TAN: [u8; 3] = [158, 146, 123]; // CROWS sprite surround
const OLIVE: [u8; 3] = [119, 121, 99]; // mount housing
const GUN: [u8; 3] = [29, 30, 20]; // barrel/receiver dark

/// A CROWS-like sprite: tan surround, olive housing block,
/// dark gun strip across the middle.
fn turret_sprite() -> image::RgbaImage {
    let mut img = image::RgbaImage::from_pixel(32, 32, image::Rgba([TAN[0], TAN[1], TAN[2], 255]));
    for y in 8..24 {
        for x in 6..26 {
            img.put_pixel(x, y, image::Rgba([OLIVE[0], OLIVE[1], OLIVE[2], 255]));
        }
    }
    for y in 14..18 {
        for x in 2..30 {
            img.put_pixel(x, y, image::Rgba([GUN[0], GUN[1], GUN[2], 255]));
        }
    }
    img
}

fn solid(c: [u8; 3]) -> image::RgbaImage {
    image::RgbaImage::from_pixel(32, 32, image::Rgba([c[0], c[1], c[2], 255]))
}

fn sprites(id: &str) -> Option<image::RgbaImage> {
    match id {
        "vp_m249" | "vp_mounted_m240" | "vp_mounted_m60" | "vp_mounted_m134"
        | "vp_watercannon" | "vp_tow_launcher" | "vp_laser_rifle" | "vp_mounted_hk_g80"
        | "turret_generic" | "turret_mount" => Some(turret_sprite()),
        "vp_hdroof" => Some(solid([180, 156, 24])),
        "vp_hdboard_horizontal" | "vp_hdhalfboard_horizontal" => Some(solid(TAN)),
        "vp_hddoor_left" | "vp_hddoor_opaque_left" => Some(solid([111, 108, 101])),
        "vp_hdframe_horizontal" => Some(solid([119, 119, 119])),
        _ => None,
    }
}

#[test]
fn turret_parts_resolve_to_real_turret_sprites() {
    for (base, want) in [
        ("turret_m249", "vp_m249"),
        ("turret_m240", "vp_mounted_m240"),
        ("turret_m60", "vp_mounted_m60"),
        ("turret_m134", "vp_mounted_m134"),
        ("turret_watercannon", "vp_watercannon"),
        // No vp_mounted_browning-shaped id for the gun id
        // m2browning and no mark19/cannon turret art: the
        // generic CROWS art, which is also what the fork's
        // looks_like (m249) draws for them.
        ("turret_m2browning", "turret_generic"),
        ("turret_mark19", "turret_generic"),
        ("turret_cannon_3in_ordnance", "turret_generic"),
        ("turret_mount", "turret_mount"),
        ("turret_generic", "turret_generic"),
    ] {
        let got = resolve_part_sprite(base, &sprites).map(|(name, _)| name);
        assert_eq!(got.as_deref(), Some(want), "{base} resolves to its turret sprite");
    }
}

/// An armored cabin tile row: hdframe/hddoor/hdroof with a
/// turret mount + gun on the centre tile. Armored-light
/// profile (hd parts, no armored wheels): roof rows 58-59.
fn cabin(turret: PartSpot, mount: PartSpot) -> VehicleLayout {
    let mut layout = VehicleLayout::default();
    for ty in [0, 1, 2] {
        layout.tiles.insert((-1, ty, 0), vec![spot("hdframe"), spot("hdhalfboard")]);
        layout.tiles.insert(
            (0, ty, 0),
            vec![spot("hdframe"), spot("hddoor"), roof_spot("hdroof")],
        );
        layout.tiles.insert((1, ty, 0), vec![spot("hdframe"), spot("hdhalfboard")]);
    }
    layout
        .tiles
        .get_mut(&(0, 1, 0))
        .unwrap()
        .extend([mount, turret]);
    layout
}

fn above_roof(models: &[((i32, i32, i32), voxelizer::PropModel)]) -> (usize, i32, usize) {
    // (voxel count above the roof slab, top row, tan count)
    let (mut n, mut top, mut tan) = (0usize, -1i32, 0usize);
    for ((tx, ty, _), m) in models {
        if (*tx, *ty) != (0, 1) {
            continue;
        }
        for lx in 0..32u32 {
            for ly in 0..32u32 {
                for y in 60..96u32 {
                    if let Some(c) = m.get(lx, y, ly) {
                        n += 1;
                        top = top.max(y as i32);
                        if [c[0], c[1], c[2]] == TAN {
                            tan += 1;
                        }
                    }
                }
            }
        }
    }
    (n, top, tan)
}

#[test]
fn turret_composes_on_the_roof() {
    let models = compose_vehicle(&cabin(spot("turret_m249"), spot("turret_mount")), &sprites);
    let (n, top, tan) = above_roof(&models);
    assert!(n > 500, "turret voxels above the roof (got {n})");
    // Roof top row 59 (1.88 m armored light); the turret
    // stands roughly 0.3-0.6 m proud of it, not a slab at
    // deck height and not a tower.
    assert!((66..=80).contains(&top), "turret top row {top}, want roof+~0.45 m");
    assert_eq!(tan, 0, "the sprite's tan surround never extrudes");
}

#[test]
fn broken_turret_is_absent_frame_through() {
    // Broken gun + mount: nothing above the roof, the roof
    // slab itself still there (frame-through damage).
    let models = compose_vehicle(&cabin(broken("turret_m249"), broken("turret_mount")), &sprites);
    let (n, _, _) = above_roof(&models);
    assert_eq!(n, 0, "broken turret emits nothing above the roof");
    let roof_voxels = models
        .iter()
        .filter(|((tx, ty, _), _)| (*tx, *ty) == (0, 1))
        .flat_map(|(_, m)| {
            (0..32u32).flat_map(move |lx| {
                (0..32u32).filter(move |&ly| m.get(lx, 59, ly).is_some())
            })
        })
        .count();
    assert!(roof_voxels > 500, "roof slab shows through ({roof_voxels} voxels)");
}
