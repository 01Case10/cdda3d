//! Stage-G vehicle composition (docs/vehicle-stage-g.md).
//!
//! The closed catalog is the parts, not the vehicles: per-role
//! constructors turn a part's sprite into fine geometry, and a
//! vehicle-level analysis over the part layout supplies the
//! zones the constructors need (cabin, deck line, front/rear).
//! The composition is a port of the 2026-11-24 Python
//! prototype (`mockup3.py` + `export_models.py`, out of repo);
//! its profile was z-level scale (roof 2.81 m), so on
//! 2026-12-08 Joey picked mockup variant B, real-car scale
//! (roof 1.44 m, beltline 0.94 m, wheel 0.69 m — diagnosis
//! car-diagnosis-iso-measurements-2026-12-07.md, mockups
//! car-mockups-2026-12-08/). The constructors and colouring
//! still follow the prototype; the profile constants below
//! are variant B, and the S1 occupancy fixture is
//! re-baselined to them (vehicle_real_scale_gate pins the
//! heights in metres so the scale cannot drift silently).
//!
//! Coordinates: vehicle frame, x = forward (+x is the front,
//! where the headlights are), y = south, z = up. Models are
//! per tile, size [32, 96, 32] — the prototype worked in
//! "mockup units" (48 per z-level); engine fine rows are
//! units × 2. Python semantics are mirrored exactly where they
//! differ from Rust's defaults: `round()` is round-half-even
//! ([`py_round`]), `int()` truncates, division is float.
//!
//! Part state: `open` is carried but not acted on. Damage
//! (Joey 2026-12-08: "When a part is fully damaged you
//! should be able to see the frame below it. This is how
//! it works in the 2d version."): a fully damaged part
//! (broken / hp 0) does not render at all — the
//! frame/structure below it shows through, and where no
//! frame sits at the mount the interior/ground shows.
//! Fork check: `vehicle::part_displayed_at`
//! (fork-src/cdda/src/vehicle.cpp) picks the topmost part
//! by z-order and `vehicle::get_display_of_tile`
//! (vehicle_display.cpp) marks it `is_broken`
//! (`vehicle_part::is_broken` = damage >= max_damage),
//! swapping in the broken symbol/colour/subtile — the 2D
//! broken presentation replaces the part's own sprite
//! rather than darkening it in place; Joey's rule takes
//! that to its 3D conclusion, absence with the frame
//! revealed. Partial damage (hp below full, not broken)
//! darkens the part's voxels toward black-red, stronger
//! as hp falls. Undamaged composition is unchanged.
//!
//! Colouring ([`Colorizer`]) ports the prototype's tex6 rules
//! plus one fix the prototype computed but never applied: its
//! `repaint()` vehicle-paint unification now covers panel
//! TOPS, not just sides (the hood squiggle root cause,
//! docs/vehicle-stage-g.md §4).

use crate::props::PropModel;
use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;

/// Fine cells per tile edge.
pub const FINE: i32 = 32;
/// Fine rows per z-level in a vehicle model.
pub const LEVEL_ROWS: u32 = 96;

// Profile constants, variant B real-car scale, in mockup
// units (48 per z-level, 1 unit = 6.25 cm; fine rows are
// units × 2). Heights: floor 0.34 m, beltline 0.94 m,
// glass top 1.38 m, roof top 1.44 m.
const CLEAR: f64 = 5.5;
const FRAME_Z: (f64, f64) = (4.0, 8.0);
const DECK: f64 = 15.0;
const GLASS_TOP: f64 = 22.0;
const ROOF_Z: (f64, f64) = (22.0, 23.0);
const SEAT_Z: (f64, f64) = (7.0, 17.0);
/// Wheel radius in FINE cells (3.125 cm each), both axes:
/// 11 fine = 0.34 m radius, 0.69 m diameter, centre at fine
/// row 11. The old constructor used this number as fine
/// columns horizontally but mockup units vertically, which
/// drew a 1 m wide × 2 m tall ellipse; the vertical extent
/// is converted to mockup units (÷2) at the `put` site.
const WHEEL_R: i32 = 11;
/// Stage-G S4: pickup bed floor height (mockup units).
/// Was 14 at deck 26; scaled by the deck ratio (15/26) so
/// the bed keeps its depth under the new beltline.
const BED_FLOOR: f64 = 8.0;
/// Glass sheet thickness along its slope (mockup units).
/// Was 3 under a 14-unit glass band; the band is now 7
/// units (GLASS_TOP − DECK), so the sheet scales with it.
const GLASS_THICK: f64 = 1.5;
/// The glass colour (prototype GLASS).
pub const GLASS: [u8; 3] = [70, 92, 110];
const PILLAR: [u8; 3] = [24, 26, 30];

/// Base ids with no sprite and no constructor (internal parts).
const INTERNAL_PREFIXES: [&str; 7] = [
    "engine_",
    "tank",
    "dashboard",
    "horn_",
    "wheel_mount_",
    "vehicle_alarm",
    "integrated_heater_small",
];

/// Sprite fallback materials for base ids whose plain material
/// is a variant (the tileset lookup the prototype used).
fn fallback_material(base: &str) -> Option<&'static str> {
    match base {
        "halfboard" => Some("vp_halfboard_horizontal"),
        "door_trunk" => Some("vp_door_trunk_front"),
        "reclining_seat" => Some("vp_reclining_seat_front"),
        "seat_back" => Some("vp_seat_back_front"),
        // hd* heavy-duty parts: the tileset has real hd art,
        // but only under variant names (vp_hdboard_horizontal,
        // vp_hddoor_left, ...) — the bare vp_hdboard lookup
        // misses, so armored sides used to compose nothing
        // and interiors sat exposed (2026-12-08 test). These
        // are the parts' own hd sprites, not invented art
        // and not the lighter base part.
        "hdboard" => Some("vp_hdboard_horizontal"),
        "hddoor" => Some("vp_hddoor_left"),
        "hddoor_opaque" => Some("vp_hddoor_opaque_left"),
        "hddoor_trunk" => Some("vp_hddoor_trunk_front"),
        "hdframe" => Some("vp_hdframe_horizontal"),
        "hdhalfboard" => Some("vp_hdhalfboard_horizontal"),
        "hdhatch" | "hdhatch_opaque" => Some("vp_hdhatch_opaque"),
        "hdstowboard" => Some("vp_hdstowboard_horizontal"),
        "xlhalfboard" => Some("vp_halfboard_horizontal"),
        _ => None,
    }
}

/// One part on a tile, in vehicle frame. `base` is the vpart
/// base id (no `#variant` — the wire carries base ids only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSpot {
    pub base: String,
    /// The wire's ROOF flag for this part instance.
    pub roof: bool,
    pub open: bool,
    pub broken: bool,
    /// Hit points as a 0-255 fraction of max (wire
    /// `hp_frac`); 255 = undamaged.
    pub hp_frac: u8,
}

/// A vehicle's part layout in its own frame: tile (x, y, z) →
/// the parts mounted there, in definition order. x/y are the
/// parts' mounts; the engine stamps the composed models at
/// the parts' exported absolute positions, never at positions
/// recomputed from this layout.
#[derive(Debug, Clone, Default)]
pub struct VehicleLayout {
    pub tiles: BTreeMap<(i32, i32, i32), Vec<PartSpot>>,
}

/// Python `round()`: round half to even.
fn py_round(x: f64) -> i32 {
    x.round_ties_even() as i32
}

fn lerp(a: f64, b: f64, f: f64) -> f64 {
    a + (b - a) * f
}

/// Resolve a part's sprite through the prototype's lookup
/// order: `vp_<base>`, `<base>`, the variant fallback.
fn sprite_for(base: &str, sprites: &dyn Fn(&str) -> Option<RgbaImage>) -> Option<RgbaImage> {
    resolve_part_sprite(base, sprites).map(|(_, img)| img)
}

/// Resolve a part's sprite, returning the winning
/// material name with the image. Order: the part's own
/// vp_ entry; for wheels the multitile front/rear entries
/// (the bicycle wheel exists only as
/// vp_wheel_bicycle_front/_rear — the bare name is an
/// unrelated item icon, which this ordering must never
/// reach first); the hand-pinned fallback map; and only
/// then the bare part name.
pub fn resolve_part_sprite(
    base: &str,
    sprites: &dyn Fn(&str) -> Option<RgbaImage>,
) -> Option<(String, RgbaImage)> {
    if INTERNAL_PREFIXES.iter().any(|p| base.starts_with(p)) {
        return None;
    }
    let mut candidates = vec![format!("vp_{base}")];
    if base.starts_with("wheel") {
        candidates.push(format!("vp_{base}_front"));
        candidates.push(format!("vp_{base}_rear"));
    }
    if let Some(fb) = fallback_material(base) {
        candidates.push(fb.to_string());
    }
    // The bare name comes LAST: some tileset entries are
    // genuinely keyed bare (frame, seat), but others
    // collide with item icons (wheel_bicycle is a 20x20
    // small.png item sprite) — the vp_ and suffixed
    // candidates above must win first.
    candidates.push(base.to_string());
    for name in candidates {
        if let Some(s) = sprites(&name) {
            return Some((name, s));
        }
    }
    None
}

/// One vertical run of one part in one fine column.
#[derive(Debug, Clone)]
struct Seg {
    z0: f64,
    z1: f64,
    color: [u8; 3],
    part: String,
    /// Partial-damage severity 0..1 (0 = undamaged; a fully
    /// damaged part emits no segments at all).
    dmg: f64,
}

/// A part's damage severity, or `None` when fully damaged
/// (broken / hp 0): the part is absent and whatever is
/// below it (frame, interior, ground) shows through.
fn damage_severity(spot: &PartSpot) -> Option<f64> {
    if spot.broken || spot.hp_frac == 0 {
        None
    } else if spot.hp_frac >= 255 {
        Some(0.0)
    } else {
        // Partial: darken toward black-red, up to 0.75 at
        // near-zero hp (full damage is absence, not black).
        Some((255.0 - spot.hp_frac as f64) / 255.0 * 0.75)
    }
}

/// Is this base id a wheel (gets the disc constructor)?
/// Mounts are structure, not wheels.
fn is_wheel_part(base: &str) -> bool {
    (base == "wheel" || base.starts_with("wheel_")) && !base.starts_with("wheel_mount_")
}

/// Wheel radius in fine cells per variant (assistant-chosen
/// 2026-12-08, from real sizes: sedan 0.69 m diameter is
/// the variant-B baseline; truck/armored ~0.81 m; wood
/// wagon wheels ~0.88 m; small/caster/skateboard scale
/// down). Thin-vehicle wheels (bicycle/motorbike) are
/// profile art and never reach the disc constructor on a
/// thin vehicle; their radii cover a non-thin mount.
fn wheel_radius(base: &str) -> i32 {
    match base {
        "wheel_wide" | "wheel_wide_or" | "wheel_armor" | "wheel_armor_steerable" => 13,
        "wheel_wood" | "wheel_wood_b" => 14,
        "wheel_motorbike" | "wheel_motorbike_or" => 12,
        "wheel_bicycle" | "wheel_bicycle_or" => 11,
        "wheel_tricycle" | "wheel_unicycle" | "wheel_wheelchair" => 9,
        "wheel_barrow" => 8,
        "wheel_small" | "wheel_small_steerable" => 7,
        "wheel_10" | "wheel_caster_large" => 6,
        "wheel_caster" => 4,
        "wheel_skateboard" => 3,
        _ => WHEEL_R,
    }
}

/// Disc thickness across the vehicle width, fine rows.
fn wheel_thickness(base: &str) -> i32 {
    match base {
        "wheel_wide" | "wheel_wide_or" | "wheel_armor" | "wheel_armor_steerable" => 5,
        "wheel_small" | "wheel_small_steerable" | "wheel_10" | "wheel_caster"
        | "wheel_caster_large" | "wheel_skateboard" | "wheel_bicycle" | "wheel_bicycle_or" => 2,
        _ => 3,
    }
}

/// Column grid in vehicle fine coordinates.
type Grid = std::collections::HashMap<(i32, i32), Vec<Seg>>;

fn put(grid: &mut Grid, gx: i32, gy: i32, z0: f64, z1: f64, color: [u8; 3], part: &str, dmg: f64) {
    if z1 > z0 {
        grid.entry((gx, gy)).or_default().push(Seg {
            z0,
            z1,
            color,
            part: part.to_string(),
            dmg,
        });
    }
}

/// Extrude a sprite's alpha mask from `z0` to a per-column top.
fn extrude(
    grid: &mut Grid,
    tx: i32,
    ty: i32,
    spr: &RgbaImage,
    z0: f64,
    top: &dyn Fn(i32, i32, i32) -> f64,
    keep: Option<&dyn Fn(i32, i32) -> bool>,
    part: &str,
    dmg: f64,
) {
    let (w, h) = (spr.width() as i32, spr.height() as i32);
    for sy in 0..h {
        for sx in 0..w {
            let px = spr.get_pixel(sx as u32, sy as u32);
            if px[3] < 128 {
                continue;
            }
            let (lx, ly) = (sx * FINE / w, sy * FINE / h);
            if let Some(k) = keep {
                if !k(lx, ly) {
                    continue;
                }
            }
            let (gx, gy) = (tx * FINE + lx, ty * FINE + ly);
            put(grid, gx, gy, z0, top(gx, lx, ly), [px[0], px[1], px[2]], part, dmg);
        }
    }
}

/// Thin-profile heights in mockup units (assistant-chosen
/// 2026-12-08): bicycle 17.6 units = 1.10 m, motorcycle
/// 19.2 units = 1.20 m. The old profile mapped every
/// sprite over 30 units (1.88 m — taller than the car).
const THIN_BICYCLE_H: f64 = 17.6;
const THIN_MOTORCYCLE_H: f64 = 19.2;

/// Draw a sprite as a side elevation in the tile's centre
/// plane (rows 15..18): sprite columns map to tile x,
/// sprite rows map to height (`height` units over the
/// tile). Thin vehicles' tileset art is drawn this way —
/// the bicycle's wheel, saddle, pedals and rear basket are
/// all side elevations, unlike the cars' top-down sprites.
fn draw_profile(grid: &mut Grid, tx: i32, ty: i32, spr: &RgbaImage, part: &str, height: f64, dmg: f64) {
    let (w, h) = (spr.width() as i32, spr.height() as i32);
    for sy in 0..h {
        for sx in 0..w {
            let px = spr.get_pixel(sx as u32, sy as u32);
            if px[3] < 128 {
                continue;
            }
            let lx = sx * FINE / w;
            let zt = (h - 1 - sy) as f64 * height / h as f64;
            for ly in 15..18 {
                put(grid, tx * FINE + lx, ty * FINE + ly,
                    zt, zt + height / h as f64,
                    [px[0], px[1], px[2]], part, dmg);
            }
        }
    }
}

/// Zones derived from one z-level's tile map.
struct Zones {
    roof_tiles: std::collections::HashSet<(i32, i32)>,
    glass_tiles: std::collections::HashSet<(i32, i32)>,
    cabin_x0: i32,
    cabin_x1: i32,
    roof_x0: i32,
    roof_x1: i32,
    front_x: i32,
    rear_x: i32,
    row_lo: i32,
    row_hi: i32,
    /// Stage-G S4: the pickup bed — cargo_space tiles with
    /// no roof part, flooded over adjacent trunk tiles.
    bed_tiles: std::collections::HashSet<(i32, i32)>,
    /// Stage-G S4: a single-row vehicle (a bicycle) is a
    /// thin profile object, not a footprint extrusion.
    thin: bool,
    /// Thin profile height in mockup units (bicycle vs
    /// motorcycle, by part set).
    thin_h: f64,
}

fn zones(tiles: &BTreeMap<(i32, i32), Vec<PartSpot>>) -> Option<Zones> {
    if tiles.is_empty() {
        return None;
    }
    let roof_tiles: std::collections::HashSet<(i32, i32)> = tiles
        .iter()
        .filter(|(_, ps)| ps.iter().any(|p| p.roof))
        .map(|(t, _)| *t)
        .collect();
    let glass_tiles: std::collections::HashSet<(i32, i32)> = tiles
        .iter()
        .filter(|(_, ps)| ps.iter().any(|p| p.base == "windshield"))
        .map(|(t, _)| *t)
        .collect();
    let cabin: Vec<i32> = roof_tiles
        .iter()
        .chain(glass_tiles.iter())
        .map(|t| t.0)
        .collect();
    let (cabin_x0, cabin_x1) = if cabin.is_empty() {
        (0, -1) // no cabin: the range checks below never fire
    } else {
        (*cabin.iter().min().unwrap(), *cabin.iter().max().unwrap())
    };
    let roof_x0 = roof_tiles.iter().map(|t| t.0).min().unwrap_or(0);
    let roof_x1 = roof_tiles.iter().map(|t| t.0).max().unwrap_or(-1);
    // Bed: seed on cargo tiles with no roof part, then
    // flood over 4-connected trunk tiles (the bed floor
    // continues under the tailgate in the pickup layout).
    let mut bed_tiles: std::collections::HashSet<(i32, i32)> = tiles
        .iter()
        .filter(|(t, ps)| {
            !roof_tiles.contains(t)
                && ps.iter().any(|p| p.base == "cargo_space")
        })
        .map(|(t, _)| *t)
        .collect();
    loop {
        let grown: Vec<(i32, i32)> = tiles
            .keys()
            .filter(|t| {
                !bed_tiles.contains(t)
                    && tiles[*t].iter().any(|p| p.base == "trunk")
                    && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .any(|(dx, dy)| bed_tiles.contains(&(t.0 + dx, t.1 + dy)))
            })
            .copied()
            .collect();
        if grown.is_empty() {
            break;
        }
        bed_tiles.extend(grown);
    }
    let row_lo = tiles.keys().map(|t| t.1).min().unwrap();
    let row_hi = tiles.keys().map(|t| t.1).max().unwrap();
    // Thin means a profile-art vehicle (the bicycle): a
    // single row AND no bed — a one-row cargo cart or
    // trailer keeps the footprint treatment, its sprites
    // are top-down like the cars'.
    let thin = row_lo == row_hi && bed_tiles.is_empty();
    let thin_h = if tiles.values().flatten().any(|p| {
        p.base.contains("motorbike") || p.base.starts_with("motorcycle_")
    }) {
        THIN_MOTORCYCLE_H
    } else {
        THIN_BICYCLE_H
    };
    Some(Zones {
        roof_tiles,
        glass_tiles,
        cabin_x0,
        cabin_x1,
        roof_x0,
        roof_x1,
        front_x: tiles.keys().map(|t| t.0).max().unwrap(),
        rear_x: tiles.keys().map(|t| t.0).min().unwrap(),
        row_lo,
        row_hi,
        bed_tiles,
        thin,
        thin_h,
    })
}

/// The deck heightfield (prototype `deck_top_at`).
fn deck_top_at(z: &Zones, gx: i32, tx: i32) -> f64 {
    let lx = gx - tx * FINE;
    let f = lx as f64 / FINE as f64;
    if tx == z.front_x {
        lerp(DECK, 13.0, f) // hood leading edge slopes down (mockup B nose 13)
    } else if tx == z.rear_x {
        lerp(13.0, 19.0, f) // trunk rear edge 13, rising to the rear-glass base 19
    } else if tx == z.roof_x0 - 1 {
        lerp(DECK, 20.0, f) // rear-glass ramp zone, approaching GLASS_TOP 22
    } else {
        DECK
    }
}

/// Compose one z-level's tiles into the segment grid
/// (prototype mockup3's build, before the exporter's passes).
fn build_level(
    tiles: &BTreeMap<(i32, i32), Vec<PartSpot>>,
    sprites: &dyn Fn(&str) -> Option<RgbaImage>,
) -> (Grid, Zones) {
    let z = zones(tiles).expect("non-empty level");
    let mut grid: Grid = Grid::new();
    for ((tx, ty), spots) in tiles {
        let (tx, ty) = (*tx, *ty);
        // Thin-vehicle profile wheels are drawn after the
        // tile's other parts: in the shared profile plane
        // the wheel must win over the parts behind it (a
        // rear basket otherwise swallows the rear wheel).
        let mut thin_wheels: Vec<(RgbaImage, f64)> = Vec::new();
        for spot in spots {
            let base = spot.base.as_str();
            // Fully damaged: the part is absent, the frame
            // below shows through (module doc).
            let Some(dmg) = damage_severity(spot) else {
                continue;
            };
            if z.thin {
                // Thin vehicle: every part is a side
                // elevation in the centre plane. The
                // tileset's bike-specific variant of a
                // part (vp_<base>_bike_rear) wins over the
                // generic sprite when it exists. Wheels
                // defer so they draw over the parts behind
                // them in the plane.
                let Some(generic) = sprite_for(base, sprites) else {
                    continue;
                };
                let spr = sprites(&format!("vp_{base}_bike_rear")).unwrap_or(generic);
                if is_wheel_part(base) {
                    thin_wheels.push((spr, dmg));
                } else {
                    draw_profile(&mut grid, tx, ty, &spr, base, z.thin_h, dmg);
                }
                continue;
            }
            if is_wheel_part(base) {
                continue; // the tile-level constructor below
            }
            let Some(spr) = sprite_for(base, sprites) else {
                continue;
            };
            // Thin vehicles: footprint parts extrude only
            // in the centre band (the object's profile
            // plane); the band keep composes with each
            // branch's own keep.
            let band = |_lx: i32, ly: i32| !z.thin || (13..19).contains(&ly);
            if spot.roof {
                let keep = |lx: i32, ly: i32| {
                    !(lx < 4 && !z.roof_tiles.contains(&(tx - 1, ty)))
                        && !(lx >= FINE - 4 && !z.roof_tiles.contains(&(tx + 1, ty)))
                        && !(ly < 4 && !z.roof_tiles.contains(&(tx, ty - 1)))
                        && !(ly >= FINE - 4 && !z.roof_tiles.contains(&(tx, ty + 1)))
                };
                let top = |_gx: i32, lx: i32, _ly: i32| {
                    if tx == z.roof_x0 && lx < 8 {
                        // Rear edge slopes down across the
                        // roof slab's own thickness.
                        lerp(ROOF_Z.0, ROOF_Z.1, lx as f64 / 8.0)
                    } else {
                        ROOF_Z.1
                    }
                };
                let keep2 = |lx: i32, ly: i32| keep(lx, ly) && band(lx, ly);
                extrude(&mut grid, tx, ty, &spr, ROOF_Z.0, &top, Some(&keep2), "roof", dmg);
            } else if base == "windshield" {
                // Sloped glass sheet: GLASS_TOP at the cabin
                // edge down to DECK at the front edge, over a
                // body-coloured panel in the sprite's colours.
                let (w, h) = (spr.width() as i32, spr.height() as i32);
                for sy in 0..h {
                    for sx in 0..w {
                        let px = spr.get_pixel(sx as u32, sy as u32);
                        if px[3] < 128 {
                            continue;
                        }
                        let (lx, ly) = (sx * FINE / w, sy * FINE / h);
                        let (gx, gy) = (tx * FINE + lx, ty * FINE + ly);
                        let z1 = lerp(GLASS_TOP, DECK, lx as f64 / FINE as f64);
                        put(&mut grid, gx, gy, CLEAR, z1 - GLASS_THICK, [px[0], px[1], px[2]], "windshield", dmg);
                        put(&mut grid, gx, gy, z1 - GLASS_THICK, z1, GLASS, "glass", dmg);
                    }
                }
            } else if matches!(base, "frame" | "xlframe" | "hdframe") {
                extrude(&mut grid, tx, ty, &spr, FRAME_Z.0, &|_, _, _| FRAME_Z.1, Some(&band), "frame", dmg);
            } else if matches!(base, "seat" | "reclining_seat" | "seat_back" | "saddle") {
                extrude(&mut grid, tx, ty, &spr, SEAT_Z.0, &|_, _, _| SEAT_Z.1, Some(&band), base, dmg);
            } else if matches!(base, "cargo_space" | "trunk") && z.bed_tiles.contains(&(tx, ty)) {
                // The bed: interior columns stop at the
                // floor; a 4-wide rim on any edge facing a
                // non-bed tile keeps the panel height (bed
                // walls and tailgate).
                let bed = &z.bed_tiles;
                let top = |gx: i32, lx: i32, ly: i32| {
                    let rim = (lx < 4 && !bed.contains(&(tx - 1, ty)))
                        || (lx >= FINE - 4 && !bed.contains(&(tx + 1, ty)))
                        || (ly < 4 && !bed.contains(&(tx, ty - 1)))
                        || (ly >= FINE - 4 && !bed.contains(&(tx, ty + 1)));
                    if rim {
                        deck_top_at(&z, gx, tx)
                    } else {
                        BED_FLOOR
                    }
                };
                extrude(&mut grid, tx, ty, &spr, CLEAR, &top, Some(&band), base, dmg);
            } else {
                let top = |gx: i32, _lx: i32, _ly: i32| deck_top_at(&z, gx, tx);
                extrude(&mut grid, tx, ty, &spr, CLEAR, &top, Some(&band), base, dmg);
            }
        }
        // Rear glass: a sloped sheet over the rear tile's
        // front half, from the deck rise up to the roof's
        // rear edge.
        let any_live_roof = tiles.values().flatten().any(|p| p.roof && damage_severity(p).is_some());
        if tx == z.rear_x && !z.roof_tiles.is_empty() && z.rear_x >= z.roof_x0 - 1 && any_live_roof {
            for lx in FINE / 2..FINE {
                for ly in 0..FINE {
                    // From the trunk deck's cabin-edge height
                    // (19, deck_top_at's rear lerp end) up to
                    // the roof slab's underside.
                    let z1 = lerp(19.0, ROOF_Z.0, (lx - FINE / 2) as f64 / (FINE / 2) as f64);
                    put(&mut grid, tx * FINE + lx, ty * FINE + ly, z1 - GLASS_THICK, z1, GLASS, "glass", 0.0);
                }
            }
        }
        // Side glass with tumblehome on the cabin's edge
        // rows, solid pillars at the cabin's rear end.
        // Side glass belongs to the tile's door: a fully
        // damaged door takes its glass with it (frame shows
        // through); partial door damage darkens the glass.
        let door_dmg = spots
            .iter()
            .filter(|p| matches!(p.base.as_str(), "door" | "hddoor" | "hddoor_opaque"))
            .map(damage_severity)
            .next();
        if z.cabin_x0 <= tx && tx <= z.cabin_x1 && !z.glass_tiles.contains(&(tx, ty))
            && (ty == z.row_lo || ty == z.row_hi)
            && door_dmg != Some(None)
        {
            let glass_dmg = door_dmg.flatten().unwrap_or(0.0);
            for lx in 0..FINE {
                for ly in 0..FINE {
                    let edge = if ty == z.row_lo { ly } else { FINE - 1 - ly };
                    if lx < 4 && tx != z.cabin_x1 {
                        if edge < 3 {
                            put(&mut grid, tx * FINE + lx, ty * FINE + ly,
                                DECK, GLASS_TOP, PILLAR, "pillar", glass_dmg);
                        }
                        continue;
                    }
                    if edge < 1 {
                        // Tumblehome step: the outer row stops
                        // partway up the glass band (was 32,
                        // 6/14 of the way from deck to glass
                        // top; same fraction of the new band).
                        let step = DECK + (GLASS_TOP - DECK) * 6.0 / 14.0;
                        put(&mut grid, tx * FINE + lx, ty * FINE + ly, DECK, step, GLASS, "glass", glass_dmg);
                    } else if edge < 3 {
                        put(&mut grid, tx * FINE + lx, ty * FINE + ly,
                            DECK, GLASS_TOP, GLASS, "glass", glass_dmg);
                    }
                }
            }
        }
        for (spr, dmg) in &thin_wheels {
            draw_profile(&mut grid, tx, ty, spr, "wheel", z.thin_h, *dmg);
        }
        // Wheel constructor: a disc at the tile's centre
        // column, on the vehicle's outer side, plane along
        // the vehicle length (x/z), thickness across the
        // width (y). Every wheel variant gets it — the old
        // exact-match `wheel` left wheel_wide/wheel_armor/...
        // as square plan-view blocks floating at CLEAR,
        // which is the "sideways armored wheels" Joey saw:
        // the top-down sprite extruded as a slab. A fully
        // damaged wheel is absent (frame/mount shows).
        for spot in spots.iter().filter(|p| is_wheel_part(&p.base)) {
            let Some(dmg) = damage_severity(spot) else {
                continue;
            };
            let base = spot.base.as_str();
            let Some(spr) = sprite_for(base, sprites).or_else(|| sprite_for("wheel", sprites))
            else {
                continue;
            };
            let (w, h) = (spr.width() as i32, spr.height() as i32);
            // Tyre/hub from the variant's own sprite. The
            // sedan wheel keeps its exact historical sampling
            // (undamaged car byte-identical); variants take
            // the sprite's most common dark colour as tyre
            // (their top-centre pixel is often rim-grey).
            let (tyre, hub) = if base == "wheel" {
                (
                    *spr.get_pixel((w / 2) as u32, 2),
                    *spr.get_pixel((w / 2) as u32, (h / 2) as u32),
                )
            } else {
                let hub = *spr.get_pixel((w / 2) as u32, (h / 2) as u32);
                let tyre = dark_colour(&spr)
                    .map(|c| image::Rgba([c[0], c[1], c[2], 255]))
                    .unwrap_or_else(|| *spr.get_pixel((w / 2) as u32, 2));
                (tyre, hub)
            };
            let r = wheel_radius(base);
            let thick = wheel_thickness(base);
            let rows: Vec<i32> = if ty == z.row_lo && ty != z.row_hi {
                (0..thick).collect()
            } else if ty == z.row_hi && ty != z.row_lo {
                (FINE - thick..FINE).collect()
            } else {
                // Centreline wheel (single-row or middle
                // mount): disc in the centre plane.
                (FINE / 2 - thick / 2..FINE / 2 - thick / 2 + thick).collect()
            };
            let cx = tx * FINE + FINE / 2;
            for dx in -r..=r {
                // Fine cells on both axes (see WHEEL_R);
                // segment heights are mockup units, so the
                // vertical extent halves on the way in.
                // Centre at fine row r, bottom at the
                // ground, top at 2r rows.
                let half = ((r * r - dx * dx) as f64).sqrt() as i32;
                let col = if dx.abs() <= 3 { hub } else { tyre };
                for ly in &rows {
                    put(
                        &mut grid,
                        cx + dx,
                        ty * FINE + ly,
                        (r - half) as f64 / 2.0,
                        (r + half) as f64 / 2.0,
                        [col[0], col[1], col[2]],
                        "wheel",
                        dmg,
                    );
                }
            }
        }
    }
    (grid, z)
}

/// The exporter's crown + cabin-enclosure passes, with
/// variant-B fixes: the enclosure roof takes the vehicle
/// paint (not the prototype's fixed blue), and it does not
/// extend over tiles carrying no parts — the city stub's
/// (0,±1) tiles were a roof slab floating at 2.5 m with
/// air underneath. A tile with parts (the gallery car's
/// door rows, a stub given doors) still gets its enclosure.
fn crown_and_enclosure(
    grid: &mut Grid,
    z: &Zones,
    tiles: &BTreeMap<(i32, i32), Vec<PartSpot>>,
    roof_colour: [u8; 3],
) {
    // Lateral extent from the vehicle's own footprint (the
    // prototype's grid extent, made deterministic).
    let gy_lo = z.row_lo * FINE;
    let gy_hi = z.row_hi * FINE + (FINE - 1);
    let centre = (gy_lo + gy_hi) as f64 / 2.0;
    let half_width = (gy_hi - gy_lo + 1) as f64 / 2.0;
    let crown_top = |gy: i32| -> f64 {
        let d = ((gy as f64 - centre).abs()) / half_width;
        // Crown drop was 3 units inside a 5-unit roof slab;
        // the B slab is 1 unit thick, so the drop scales to
        // half of it (edge top 22.5, centre 23 — one fine
        // row of crown, never below the slab's underside).
        ROOF_Z.1 - 0.5 * d * d
    };
    for ((_, gy), segs) in grid.iter_mut() {
        for s in segs.iter_mut() {
            if s.z0 == ROOF_Z.0 && s.z1 > ROOF_Z.1 - 0.5 {
                s.z1 = crown_top(*gy);
            }
        }
    }
    // Roof across the cabin's two outer rows (the prototype
    // iterates exactly the row_lo/row_hi pair) at every roof
    // tile's x, plus a 4-column strip past the front roof
    // edge on the roof tiles' own rows.
    let mut roof_xs: Vec<i32> = z.roof_tiles.iter().map(|t| t.0).collect();
    roof_xs.sort_unstable();
    roof_xs.dedup();
    let roof_rows: Vec<i32> = {
        let mut r: Vec<i32> = z.roof_tiles.iter().map(|t| t.1).collect();
        r.sort_unstable();
        r.dedup();
        r
    };
    // A fully damaged roof part takes its enclosure slab
    // with it: the cabin interior/frame shows through.
    // Partial roof damage darkens the slab like the part.
    let roof_dmg_at = |tx: i32, ty: i32| -> Option<f64> {
        tiles
            .get(&(tx, ty))
            .and_then(|ps| ps.iter().find(|p| p.roof))
            .map(damage_severity)
            .unwrap_or(Some(0.0))
    };
    for tx in &roof_xs {
        for ty in [z.row_lo, z.row_hi] {
            // No floating roof: a part-less tile gets no
            // enclosure slab (see the fn doc).
            if tiles.get(&(*tx, ty)).is_none_or(|ps| ps.is_empty()) {
                continue;
            }
            let Some(slab_dmg) = roof_dmg_at(*tx, ty) else {
                continue;
            };
            for lx in 0..FINE {
                for ly in 0..FINE {
                    let gy = ty * FINE + ly;
                    put(grid, tx * FINE + lx, gy, ROOF_Z.0, crown_top(gy), roof_colour, "roof", slab_dmg);
                }
            }
        }
        if *tx == z.roof_x1 {
            for ty in &roof_rows {
                let Some(slab_dmg) = roof_dmg_at(*tx, *ty) else {
                    continue;
                };
                for lx in FINE - 4..FINE {
                    for ly in 0..FINE {
                        let (gx, gy) = (tx * FINE + lx, ty * FINE + ly);
                        let has_roof = grid
                            .get(&(gx, gy))
                            .is_some_and(|segs| segs.iter().any(|s| s.z0 == ROOF_Z.0));
                        if !has_roof {
                            put(grid, gx, gy, ROOF_Z.0, crown_top(gy), roof_colour, "roof", slab_dmg);
                        }
                    }
                }
            }
        }
    }
}

/// Fill the segment grid into per-tile dense models
/// (prototype exporter's fill: rows `round(z0*2)..round(z1*2)`,
/// later segments win a shared voxel; each row's colour is
/// the Colorizer's, from the segment's part and depth).
fn fill(grid: &Grid, colorizer: &Colorizer) -> Vec<((i32, i32), PropModel)> {
    let mut models: BTreeMap<(i32, i32), PropModel> = BTreeMap::new();
    for ((gx, gy), segs) in grid {
        let (tx, ty) = (gx.div_euclid(FINE), gy.div_euclid(FINE));
        let (lx, ly) = ((gx - tx * FINE) as u32, (gy - ty * FINE) as u32);
        let model = models
            .entry((tx, ty))
            .or_insert_with(|| PropModel::new([FINE as u32, LEVEL_ROWS, FINE as u32]));
        for s in segs {
            for y in py_round(s.z0 * 2.0)..py_round(s.z1 * 2.0) {
                if (0..LEVEL_ROWS as i32).contains(&y) {
                    let mut c = colorizer.voxel_color(s.z0, s.z1, s.color, &s.part, y);
                    if s.dmg > 0.0 {
                        // Partial damage: toward black-red
                        // (the coarse stamp's broken tint,
                        // scaled by severity).
                        let t = [46.0, 10.0, 10.0];
                        for i in 0..3 {
                            c[i] = py_round(c[i] as f64 * (1.0 - 0.65 * s.dmg) + t[i] * s.dmg)
                                .clamp(0, 255) as u8;
                        }
                    }
                    model.set(lx, y as u32, ly, Some(Rgba([c[0], c[1], c[2], 255])));
                }
            }
        }
    }
    models.into_iter().collect()
}


/// Stage-G S7: synthesized frame tubes for thin vehicles
/// (Joey approved the invention 2026-11-24 — the
/// bicycle's xlframe art exists only as connection
/// sprites no entry reaches, so without tubes the wheels
/// and saddle stay disconnected slices). A diamond frame
/// in the centre plane: both hubs tie to the bottom
/// bracket and to two high points over it (seat top,
/// head), which a top tube joins. Anchors come from the
/// resolved sprites' alpha bboxes — hub = wheel bbox
/// centre, bracket = pedals bbox centre — so the tubes
/// plug into the art as drawn, not into tile centres.
/// Tube top at the old 30-unit profile; scaled by
/// thin_h/30 at the use site.
const TUBE_TOP_Z: f64 = 25.0;
const TUBE_HALF: f64 = 1.25;
const TUBE_SEAT_DX: f64 = -7.0;
const TUBE_HEAD_DX: f64 = 9.0;

/// A sprite's anchor in tile fine units: alpha-bbox
/// centre as (lx, height in mockup units).
fn sprite_anchor(spr: &RgbaImage, height: f64) -> Option<(f64, f64)> {
    let (w, h) = (spr.width(), spr.height());
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut any = false;
    for yy in 0..h {
        for xx in 0..w {
            if spr.get_pixel(xx, yy)[3] >= 128 {
                any = true;
                x0 = x0.min(xx);
                y0 = y0.min(yy);
                x1 = x1.max(xx);
                y1 = y1.max(yy);
            }
        }
    }
    if !any {
        return None;
    }
    let cx = (x0 + x1) as f64 / 2.0 * 32.0 / w as f64;
    let cz = (h as f64 - 1.0 - (y0 + y1) as f64 / 2.0) * height / h as f64;
    Some((cx, cz))
}

/// The sprite's most common dark opaque colour (the
/// frame's paint, read off the saddle/pedals art).
fn dark_colour(spr: &RgbaImage) -> Option<[u8; 3]> {
    let mut counts: std::collections::HashMap<[u8; 3], u32> = std::collections::HashMap::new();
    for yy in 0..spr.height() {
        for xx in 0..spr.width() {
            let px = spr.get_pixel(xx, yy);
            if px[3] < 128 {
                continue;
            }
            let lum = 0.3 * px[0] as f64 + 0.5 * px[1] as f64 + 0.2 * px[2] as f64;
            if lum < 90.0 {
                *counts.entry([px[0], px[1], px[2]]).or_default() += 1;
            }
        }
    }
    counts.into_iter().max_by_key(|(_, c)| *c).map(|(c, _)| c)
}

fn tube(grid: &mut Grid, ty: i32, a: (f64, f64), b: (f64, f64), colour: [u8; 3]) {
    // Paint every integer column in the run — a diagonal
    // stepped by parameter can skip a column when the
    // endpoints are fractional, leaving a visible gap.
    let (gx0, gx1) = (
        (a.0.min(b.0)).round() as i32,
        (a.0.max(b.0)).round() as i32,
    );
    for gx in gx0..=gx1 {
        let (zc, half) = if (b.0 - a.0).abs() < 0.5 {
            ((a.1 + b.1) / 2.0, (a.1 - b.1).abs() / 2.0 + TUBE_HALF)
        } else {
            let f = (gx as f64 - a.0) / (b.0 - a.0);
            (a.1 + (b.1 - a.1) * f, TUBE_HALF)
        };
        for ly in 15..18 {
            put(grid, gx, ty * FINE + ly, zc - half, zc + half, colour, "pillar", 0.0);
        }
    }
}

fn frame_tubes(
    grid: &mut Grid,
    z: &Zones,
    tiles: &BTreeMap<(i32, i32), Vec<PartSpot>>,
    sprites: &dyn Fn(&str) -> Option<RgbaImage>,
) {
    if !z.thin {
        return;
    }
    // A fully damaged frame: no synthesized tubes either —
    // what is below (ground) shows.
    if tiles.values().flatten().any(|p| {
        matches!(p.base.as_str(), "xlframe" | "frame") && damage_severity(p).is_none()
    }) {
        return;
    }
    let mut hubs: Vec<(f64, f64)> = Vec::new();
    let mut bracket: Option<(f64, f64)> = None;
    let mut colour: Option<[u8; 3]> = None;
    for ((tx, _), spots) in tiles {
        for spot in spots {
            if damage_severity(spot).is_none() {
                continue;
            }
            let Some((_, spr)) = resolve_part_sprite(&spot.base, sprites) else {
                continue;
            };
            let Some((lx, cz)) = sprite_anchor(&spr, z.thin_h) else {
                continue;
            };
            let gx = *tx as f64 * 32.0 + lx;
            if spot.base.starts_with("wheel") {
                hubs.push((gx, cz));
            } else if spot.base == "foot_pedals" {
                bracket = Some((gx, cz));
                if colour.is_none() {
                    colour = dark_colour(&spr);
                }
            } else if spot.base == "saddle" && colour.is_none() {
                colour = dark_colour(&spr);
            }
        }
    }
    if hubs.len() < 2 {
        return;
    }
    hubs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let rear = hubs[0];
    let front = hubs[hubs.len() - 1];
    if front.0 - rear.0 < 32.0 {
        return;
    }
    let bb = bracket.unwrap_or((
        (rear.0 + front.0) / 2.0,
        (rear.1 + front.1) / 2.0,
    ));
    let colour = colour.unwrap_or([30, 30, 33]);
    let tube_top = TUBE_TOP_Z * z.thin_h / 30.0;
    let seat_top = (bb.0 + TUBE_SEAT_DX, tube_top);
    let head = (bb.0 + TUBE_HEAD_DX, tube_top);
    let ty = z.row_lo;
    tube(grid, ty, rear, seat_top, colour);
    tube(grid, ty, rear, bb, colour);
    tube(grid, ty, bb, seat_top, colour);
    tube(grid, ty, bb, head, colour);
    tube(grid, ty, seat_top, head, colour);
    tube(grid, ty, head, front, colour);
}

/// Compose a vehicle's fine models, one per occupied tile,
/// keyed by vehicle-frame tile (x, y, z-level).
pub fn compose_vehicle(
    layout: &VehicleLayout,
    sprites: &dyn Fn(&str) -> Option<RgbaImage>,
) -> Vec<((i32, i32, i32), PropModel)> {
    let mut levels: BTreeMap<i32, BTreeMap<(i32, i32), Vec<PartSpot>>> = BTreeMap::new();
    for ((x, y, zl), spots) in &layout.tiles {
        levels.entry(*zl).or_default().insert((*x, *y), spots.clone());
    }
    let bases: Vec<&str> = layout
        .tiles
        .values()
        .flatten()
        .map(|p| p.base.as_str())
        .collect();
    let colorizer = Colorizer::for_bases(sprites, &bases);
    let mut out = Vec::new();
    for (zl, tiles) in levels {
        let (mut grid, z) = build_level(&tiles, sprites);
        crown_and_enclosure(&mut grid, &z, &tiles, colorizer.roof_colour());
        frame_tubes(&mut grid, &z, &tiles, sprites);
        for ((tx, ty), model) in fill(&grid, &colorizer) {
            out.push(((tx, ty, zl), model));
        }
    }
    out
}

// ----------------------------------------------------------------
// Colouring: the prototype's tex6 rules (export_models.py),
// plus the repaint() top unification it computed but never
// applied. All float/int semantics mirror the Python: round()
// is half-even, int() truncates, // floors.
// ----------------------------------------------------------------

/// Parts whose sprites are separate icons of one painted
/// surface: their colours unify onto the vehicle paint.
const PAINT_PARTS: [&str; 15] = [
    "door", "door_trunk", "halfboard", "trunk", "cargo_space", "windshield", "board",
    "stowboard", "xlhalfboard", "hdboard", "hddoor", "hddoor_opaque", "hddoor_trunk",
    "hdhalfboard", "hdstowboard",
];
/// Parts that carry a trim row under their top.
const PANELS: [&str; 18] = [
    "halfboard", "door", "door_trunk", "trunk", "cargo_space", "roof", "frame", "windshield",
    "xlframe", "board", "stowboard", "xlhalfboard", "hdboard", "hddoor", "hddoor_opaque",
    "hddoor_trunk", "hdhalfboard", "hdstowboard",
];

fn lum(c: [u8; 3]) -> f64 {
    0.3 * c[0] as f64 + 0.5 * c[1] as f64 + 0.2 * c[2] as f64
}

fn shade(c: [u8; 3], f: f64) -> [u8; 3] {
    let m = |v: u8| py_round(v as f64 * f).clamp(0, 255) as u8;
    [m(c[0]), m(c[1]), m(c[2])]
}

/// One part's colour table from its sprite.
#[derive(Debug, Clone)]
struct PartTable {
    /// The 12 most frequent opaque colours (count order,
    /// first-seen wins ties — Python `Counter.most_common`).
    common: Vec<[u8; 3]>,
    dominant: [u8; 3],
    trim: [u8; 3],
}

fn part_table(spr: &RgbaImage) -> Option<PartTable> {
    let mut counts: Vec<([u8; 3], u32)> = Vec::new();
    for sy in 0..spr.height() {
        for sx in 0..spr.width() {
            let px = spr.get_pixel(sx, sy);
            if px[3] < 128 {
                continue;
            }
            let c = [px[0], px[1], px[2]];
            match counts.iter_mut().find(|(k, _)| *k == c) {
                Some((_, n)) => *n += 1,
                None => counts.push((c, 1)),
            }
        }
    }
    if counts.is_empty() {
        return None;
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1)); // stable: first-seen wins ties
    let common: Vec<[u8; 3]> = counts.iter().take(12).map(|(c, _)| *c).collect();
    let dominant = common[0];
    let trim = counts
        .iter()
        .take(40)
        .map(|(c, _)| *c)
        .find(|c| lum(*c) < 95.0)
        .unwrap_or_else(|| {
            let t = |v: u8| (v as f64 * 0.55) as u8; // int() truncates
            [t(dominant[0]), t(dominant[1]), t(dominant[2])]
        });
    Some(PartTable { common, dominant, trim })
}

/// The tex6 colorizer: per-part tables, the unified side
/// paint, and the vehicle paint for top unification.
pub struct Colorizer<'a> {
    sprites: &'a dyn Fn(&str) -> Option<RgbaImage>,
    cache: std::cell::RefCell<std::collections::HashMap<String, Option<PartTable>>>,
    /// Median achromatic dominant among PAINT_PARTS.
    paint: Option<[u8; 3]>,
    side_paint: [u8; 3],
    side_trim: [u8; 3],
}

impl<'a> Colorizer<'a> {
    pub fn new(sprites: &'a dyn Fn(&str) -> Option<RgbaImage>) -> Self {
        Self::for_bases(sprites, &[])
    }

    /// Like [`Colorizer::new`], but the side paint comes
    /// from the vehicle's own door/halfboard family: an
    /// armored vehicle (hddoor/hdhalfboard, tan art) takes
    /// its side paint — and therefore its roof colour —
    /// from the hd sprites, not the sedan door's grey.
    /// That is also what keeps the hdroof's mustard sprite
    /// colour off the composed roof.
    pub fn for_bases(sprites: &'a dyn Fn(&str) -> Option<RgbaImage>, bases: &[&str]) -> Self {
        let mut cz = Colorizer {
            sprites,
            cache: Default::default(),
            paint: None,
            side_paint: [115, 115, 115],
            side_trim: [38, 38, 38],
        };
        // Vehicle paint: median of the achromatic PAINT_PARTS
        // dominants, by luminance (prototype's selection).
        // Paint from the vehicle's own parts when the layout
        // is known: an armored vehicle must not take the
        // sedan door's paint just because that sprite exists.
        // Non-hd vehicles keep the prototype's exact paint
        // selection (the original six parts) so undamaged
        // composition is byte-identical; an hd vehicle takes
        // paint only from its own hd parts.
        let hd_vehicle = bases.iter().any(|b| b.starts_with("hd"));
        const PAINT_CORE: [&str; 6] =
            ["door", "door_trunk", "halfboard", "trunk", "cargo_space", "windshield"];
        let mut doms: Vec<[u8; 3]> = PAINT_PARTS
            .iter()
            .filter(|p| {
                if hd_vehicle {
                    bases.contains(p)
                } else {
                    PAINT_CORE.contains(p)
                }
            })
            .filter_map(|p| cz.table_for(p))
            .map(|t| t.dominant)
            .filter(|d| d.iter().max().unwrap() - d.iter().min().unwrap() <= 12)
            .collect();
        doms.sort_by(|a, b| lum(*a).partial_cmp(&lum(*b)).unwrap());
        cz.paint = doms.get(doms.len() / 2).copied();
        // Side paint: mean of the door and halfboard
        // dominants; side trim: the door's most common
        // non-dominant colour.
        let hd = bases.iter().any(|b| b.starts_with("hd"));
        let (door_id, half_id) = if hd {
            ("hddoor", "hdhalfboard")
        } else {
            ("door", "halfboard")
        };
        if let (Some(door), Some(half)) = (cz.table_for(door_id), cz.table_for(half_id)) {
            cz.side_paint = [
                ((door.dominant[0] as u16 + half.dominant[0] as u16) / 2) as u8,
                ((door.dominant[1] as u16 + half.dominant[1] as u16) / 2) as u8,
                ((door.dominant[2] as u16 + half.dominant[2] as u16) / 2) as u8,
            ];
            cz.side_trim = door
                .common
                .iter()
                .find(|c| **c != door.dominant)
                .copied()
                .unwrap_or([38, 38, 38]);
        }
        cz
    }

    fn table_for(&self, part: &str) -> Option<PartTable> {
        if let Some(hit) = self.cache.borrow().get(part) {
            return hit.clone();
        }
        let tab = sprite_for(part, self.sprites).and_then(|spr| part_table(&spr));
        self.cache.borrow_mut().insert(part.to_string(), tab.clone());
        tab
    }

    /// The vehicle paint (None when no PAINT_PART is
    /// achromatic).
    pub fn paint(&self) -> Option<[u8; 3]> {
        self.paint
    }

    /// The roof's colour: the vehicle paint. The vp_roof
    /// plan-view sprite is blue for every car in the
    /// tileset, so its dominant is a tileset convention,
    /// not this vehicle's colour — variant B roofs are
    /// painted like the body (mockup B, diagnosis #6).
    /// With no achromatic paint part to take a paint from,
    /// fall back to the unified side paint, never the blue.
    pub fn roof_colour(&self) -> [u8; 3] {
        self.paint.unwrap_or(self.side_paint)
    }

    /// Shift an achromatic paint part's colour onto the
    /// vehicle paint, preserving its delta from the part's
    /// own dominant (the prototype's `repaint()`).
    fn repaint(&self, part: &str, c: [u8; 3]) -> [u8; 3] {
        let Some(paint) = self.paint else { return c };
        if !PAINT_PARTS.contains(&part) {
            return c;
        }
        let Some(tab) = self.table_for(part) else { return c };
        let dom = tab.dominant;
        if dom.iter().max().unwrap() - dom.iter().min().unwrap() > 12 {
            return c; // chromatic part: keeps its own colour
        }
        let f = |ch: usize| (paint[ch] as i32 + c[ch] as i32 - dom[ch] as i32).clamp(0, 255) as u8;
        [f(0), f(1), f(2)]
    }

    /// Colour of fine row `y` of one segment (prototype
    /// `voxel_color`): depth is in mockup units below the
    /// segment's top.
    pub fn voxel_color(&self, z0: f64, z1: f64, top_color: [u8; 3], part: &str, y: i32) -> [u8; 3] {
        let depth = z1 - (y + 1) as f64 / 2.0;
        let mut col;
        if part == "glass" {
            return GLASS;
        } else if part == "wheel" || part == "pillar" {
            return top_color;
        } else if part == "roof" {
            // Roof segments carry either the blue vp_roof
            // sprite colour or the enclosure's paint; both
            // resolve to the vehicle paint (see
            // roof_colour), shaded down the slab like a
            // panel side.
            let base = self.roof_colour();
            if depth < 1.0 {
                return base;
            } else if depth < 2.0 {
                return self.side_trim;
            }
            let span = ((z1 - z0) - 2.0).max(1.0);
            let f = 1.0 - 0.3 * ((depth - 2.0) / span).clamp(0.0, 1.0);
            return shade(base, f);
        }
        let tab = self.table_for(part);
        if depth < 1.0 {
            col = match &tab {
                // Nearest table colour; first wins ties
                // (Python `min` semantics — Rust's
                // `min_by_key` would take the last).
                Some(t) => {
                    let mut best = t.common[0];
                    let mut best_d = i32::MAX;
                    for k in &t.common {
                        let d = (k[0] as i32 - top_color[0] as i32).pow(2)
                            + (k[1] as i32 - top_color[1] as i32).pow(2)
                            + (k[2] as i32 - top_color[2] as i32).pow(2);
                        if d < best_d {
                            best_d = d;
                            best = *k;
                        }
                    }
                    best
                }
                None => top_color,
            };
            // THE FIX: panel tops unify onto the vehicle
            // paint too, not just the sides.
            col = self.repaint(part, col);
        } else if tab.is_none() {
            col = shade(top_color, 0.8);
        } else {
            let t = tab.unwrap();
            let (mut dominant, mut trim) = (t.dominant, t.trim);
            if PAINT_PARTS.contains(&part) {
                dominant = self.side_paint;
                trim = self.side_trim;
            }
            if depth < 2.0 && PANELS.contains(&part) {
                col = trim;
            } else {
                let span = ((z1 - z0) - 2.0).max(1.0);
                let mut f = 1.0 - 0.3 * ((depth - 2.0) / span).clamp(0.0, 1.0);
                if depth >= (z1 - z0) - 1.0 {
                    f *= 0.85;
                }
                col = shade(dominant, f);
            }
        }
        // Underbody: below the body floor, non-wheel mass
        // reads as shadow, not grey boxes. The threshold
        // tracks CLEAR (was 8.5 under a floor at 9); leaving
        // it would shade the lower half of the new body side.
        if part != "wheel" && (y as f64) / 2.0 < CLEAR - 0.5 {
            col = shade(col, 0.3);
        }
        col
    }
}
