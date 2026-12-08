//! City scene generator (city-scene plan 2026-11-30, D1-A).
//!
//! A seeded procedural generator that mirrors CDDA's overmap city
//! algorithm at tile level and emits a scene in the existing TOML
//! scene format, so the loader / snapshot / scenario machinery and
//! `Launch-Sim -Scene city` all consume it unchanged.
//!
//! How it mirrors `overmap::generate` / `place_cities` /
//! `build_city_street` / `place_building` (0.I-1 src/overmap.cpp):
//! - A city is a seed centre + radius on a grid of 24-tile lots
//!   (one lot = one overmap-terrain tile at tile scale).
//! - Streets are laid first, on the lot boundaries, running the
//!   full extent (the recursive `build_city_street` growth,
//!   unrolled to the regular neighbourhood grid this scene's size
//!   supports; block pitch is the plan's 24 tiles).
//! - Each lot then gets a building on the street-facing side via a
//!   centre-distance-weighted archetype pick
//!   (`pick_random_building_to_place`'s town_dist weighting), with
//!   a skip chance (the game's `BUILDINGCHANCE` roll) leaving
//!   vacant lots.
//! - Buildings are parameterised footprint shells (D3-A) built
//!   only from real def ids in the generated 0.I-1 registry.
//!
//! Determinism: one SplitMix64 stream, fixed iteration order
//! everywhere (no HashMap iteration), sorted legend assignment.
//! Same seed -> byte-identical TOML.

/// Scene edge length in tiles (D2-A: 144 = 12x12 submaps).
pub const CITY_SIZE: usize = 144;
/// Lot pitch in tiles (one lot = one OMT at tile scale).
pub const LOT: usize = 24;
/// Street band width in tiles at each lot's west/north edge.
pub const STREET_W: usize = 4;

// ---------------------------------------------------------------------
// RNG: SplitMix64 — small, deterministic, no dependencies.
// ---------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `0..n` (n > 0).
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }
    /// True with probability `num/den`.
    fn chance(&mut self, num: usize, den: usize) -> bool {
        self.below(den) < num
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

// ---------------------------------------------------------------------
// Id pools — every id verified present in the generated 0.I-1
// defs.json (the city gate re-checks them against the registry).
// ---------------------------------------------------------------------

const TREES: &[&str] = &[
    "t_tree",
    "t_tree_apple",
    "t_tree_pine",
    "t_tree_birch",
    "t_tree_cherry",
    "t_tree_maple",
    "t_tree_willow",
    "t_tree_hickory",
];

const FLOORS: &[&str] = &[
    "t_floor",
    "t_carpet_red",
    "t_carpet_green",
    "t_carpet_yellow",
    "t_floor_red",
    "t_floor_blue",
    "t_linoleum_white",
    "t_linoleum_gray",
    "t_concrete",
    "t_brick_floor",
    "t_marble_floor",
    "t_metal_floor",
];

const HOUSE_FURN: &[&str] = &[
    "f_bed",
    "f_dresser",
    "f_wardrobe",
    "f_table",
    "f_chair",
    "f_sofa",
    "f_armchair",
    "f_coffee_table",
    "f_bookcase",
    "f_fridge",
    "f_oven",
    "f_sink",
    "f_toilet",
    "f_bathtub",
    "f_counter",
    "f_cupboard",
    "f_floor_lamp",
    "f_indoor_plant",
    "f_bunkbed",
    "f_makeshift_bed",
    "f_stool",
    "f_crate_c",
    "f_foot_locker",
    "f_gas_oven",
    "f_minifridge",
    "f_down_mattress",
];

const SHOP_FURN: &[&str] = &[
    "f_rack",
    "f_rack_wood",
    "f_rack_l",
    "f_displaycase",
    "f_displaycase_b",
    "f_counter",
    "f_atm",
    "f_vending_c",
    "f_vending_o",
    "f_warehouse_shelf",
    "f_display_fridge",
    "f_display_freezer",
    "f_glass_fridge",
    "f_glass_fridge_double",
    "f_heavy_duty_fridge",
    "f_fridge",
    "f_crate_c",
    "f_crate_o",
    "f_metal_crate_c",
    "f_table",
    "f_stool",
    "f_barstool",
    "f_locker",
    "f_trashcan",
];

const OFFICE_FURN: &[&str] = &[
    "f_desk",
    "f_chair",
    "f_chair_black",
    "f_chair_white",
    "f_filing_cabinet",
    "f_bookcase",
    "f_locker",
    "f_counter",
    "f_indoor_plant",
    "f_floor_lamp",
    "f_table",
    "f_table_fancy",
    "f_metal_table",
    "f_sofa",
    "f_armchair",
    "f_crate_c",
    "f_foot_locker",
    "f_glass_cabinet",
    "f_workbench",
    "f_lab_bench",
];

/// Global furniture pool for variety slots: the union of the
/// archetype pools plus street/park furniture. Buildings draw two
/// slots from here so the scene-wide distinct count climbs the way
/// a real city's does.
const GLOBAL_FURN: &[&str] = &[
    "f_bed", "f_dresser", "f_wardrobe", "f_table", "f_chair", "f_sofa",
    "f_armchair", "f_coffee_table", "f_bookcase", "f_fridge", "f_oven",
    "f_sink", "f_toilet", "f_bathtub", "f_counter", "f_cupboard",
    "f_floor_lamp", "f_indoor_plant", "f_bunkbed", "f_triple_bunkbed",
    "f_makeshift_bed", "f_stool", "f_crate_c", "f_crate_o",
    "f_foot_locker", "f_gas_oven", "f_minifridge", "f_down_mattress",
    "f_floor_mattress", "f_camp_chair", "f_chair_folding",
    "f_chair_plywood", "f_rack", "f_rack_wood", "f_rack_l",
    "f_rack_coat", "f_displaycase", "f_displaycase_b", "f_atm",
    "f_vending_c", "f_vending_o", "f_warehouse_shelf",
    "f_display_fridge", "f_display_freezer", "f_glass_fridge",
    "f_glass_fridge_double", "f_heavy_duty_fridge", "f_metal_crate_c",
    "f_barstool", "f_locker", "f_trashcan", "f_metal_trashcan",
    "f_desk", "f_chair_black", "f_chair_white", "f_filing_cabinet",
    "f_table_fancy", "f_metal_table", "f_glass_cabinet", "f_workbench",
    "f_lab_bench", "f_bench", "f_bench_wooden", "f_bench_park",
    "f_metal_bench", "f_mailbox", "f_dumpster", "f_bike_rack",
    "f_sign", "f_sign_stop", "f_sign_warning", "f_planter",
    "f_flagpole", "f_utility_shelf", "f_exodii_lamp",
    "f_pool_table", "f_barber_chair", "f_exam_chair", "f_ergometer",
    "f_hammock", "f_deckchair", "f_logstool", "f_straw_bed",
];

const ITEMS_FOOD: &[&str] = &[
    "can_beans", "can_spam", "can_tuna", "can_chicken", "water_clean",
    "bottle_plastic", "cola", "beer", "whiskey", "chips", "chips2",
    "candy", "candy2", "apple", "banana", "bread", "milk", "cheese",
    "bacon", "coffee_raw", "tea_raw", "energy_drink", "cereal",
    "cereal2", "spaghetti_raw", "flour", "sugar", "salt", "pepper",
];

const ITEMS_HOUSE: &[&str] = &[
    "rock", "stick", "flashlight", "lighter", "screwdriver", "hammer",
    "wrench", "crowbar", "2x4", "brick", "bottle_glass", "duct_tape",
    "aspirin", "bandages", "cig", "joint", "money", "wallet", "purse",
    "umbrella", "hoodie", "pants", "shorts", "dress", "suit",
    "tie_necktie", "boots", "scarf", "hat_knit",
    "headphones_circumaural", "laptop", "camera", "teddy_bear",
    "frisbee", "novel_adventure", "mag_animecon", "sunglasses",
    "jeans", "tshirt", "sneakers", "backpack",
];

const ZOMBIES: &[&str] = &[
    "mon_zombie",
    "mon_zombie_tough",
    "mon_zombie_brute",
    "mon_zombie_child",
    "mon_zombie_cop",
    "mon_zombie_biter",
    "mon_zombie_brainless",
    "mon_zombie_scientist",
    "mon_zombie_soldier",
    "mon_zombie_fireman",
];

// ---------------------------------------------------------------------
// Grids
// ---------------------------------------------------------------------

struct Grids {
    /// Terrain per z level (0, 1, 2).
    ter: [Vec<Vec<&'static str>>; 3],
    /// Furniture per z level (0, 1); "" = none.
    furn: [Vec<Vec<&'static str>>; 2],
}

fn blank(fill: &'static str) -> Vec<Vec<&'static str>> {
    vec![vec![fill; CITY_SIZE]; CITY_SIZE]
}

impl Grids {
    fn new() -> Self {
        Self {
            ter: [blank("t_grass"), blank("t_open_air"), blank("t_open_air")],
            furn: [blank(""), blank("")],
        }
    }
    fn t(&mut self, z: usize, x: usize, y: usize, id: &'static str) {
        self.ter[z][y][x] = id;
    }
    fn f(&mut self, z: usize, x: usize, y: usize, id: &'static str) {
        self.furn[z][y][x] = id;
    }
    fn ter_at(&self, z: usize, x: usize, y: usize) -> &'static str {
        self.ter[z][y][x]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Archetype {
    House,
    RowHouse,
    Shop,
    Apartment,
    Office,
    Park,
    Parking,
    Burnt,
    Vacant,
}

struct Scatter {
    spawns: Vec<(String, [i32; 3])>,
    fields: Vec<(String, [i32; 3], u8)>,
    items: Vec<(String, [i32; 3], u16)>,
    vehicles: Vec<VehicleOut>,
    lights: Vec<[i32; 3]>,
}

struct VehicleOut {
    id: u64,
    origin: [i32; 3],
    face_deg: f32,
}

// ---------------------------------------------------------------------
// The generator
// ---------------------------------------------------------------------

/// Generate the city scene TOML for `seed`.
pub fn generate_city_toml(seed: u64) -> String {
    let mut rng = Rng(seed ^ 0xC17C_17C1_7C17_C17C);
    let mut g = Grids::new();
    let mut sc = Scatter {
        spawns: Vec::new(),
        fields: Vec::new(),
        items: Vec::new(),
        vehicles: Vec::new(),
        lights: Vec::new(),
    };

    lay_streets(&mut g, &mut sc);
    let lots = assign_lots(&mut rng);
    for (lc, lr, arch) in &lots {
        stamp_lot(&mut g, &mut rng, &mut sc, *lc, *lr, *arch);
    }
    scatter_street_life(&mut g, &mut rng, &mut sc);
    scatter_creatures(&mut rng, &mut sc);
    emit(seed, &g, &sc)
}

/// Street bands on every lot boundary (west/north edge of each
/// lot), intersections paved, manholes at intersection centres,
/// sidewalks flanking. The westmost vertical street (x 0..4) is
/// the long vista street: it runs the full 144 tiles unbroken.
fn lay_streets(g: &mut Grids, sc: &mut Scatter) {
    for b in (0..CITY_SIZE).step_by(LOT) {
        for i in 0..CITY_SIZE {
            // Vertical street at x in [b, b+4).
            g.t(0, b, i, "t_sidewalk");
            g.t(0, b + 1, i, "t_pavement");
            g.t(0, b + 2, i, "t_pavement");
            g.t(0, b + 3, i, "t_sidewalk");
            // Horizontal street at y in [b, b+4).
            g.t(0, i, b, "t_sidewalk");
            g.t(0, i, b + 1, "t_pavement");
            g.t(0, i, b + 2, "t_pavement");
            g.t(0, i, b + 3, "t_sidewalk");
        }
    }
    // Intersections: full pavement + a manhole at the centre.
    for bx in (0..CITY_SIZE).step_by(LOT) {
        for by in (0..CITY_SIZE).step_by(LOT) {
            for dx in 0..STREET_W {
                for dy in 0..STREET_W {
                    g.t(0, bx + dx, by + dy, "t_pavement");
                }
            }
            g.t(0, bx + 1, by + 1, "t_manhole");
        }
    }
    // Streetlights + light specs along the vista street and the
    // central horizontal street, every 12 tiles.
    for i in (6..CITY_SIZE).step_by(12) {
        for (x, y) in [(3, i), (i, 75)] {
            if g.ter_at(0, x, y) == "t_sidewalk" {
                g.f(0, x, y, "f_street_light");
                sc.lights.push([x as i32, y as i32, 0]);
            }
        }
    }
    // Utility poles along two streets.
    for i in (10..CITY_SIZE).step_by(24) {
        for (x, y) in [(51, i), (i, 27)] {
            if g.ter_at(0, x, y) == "t_sidewalk" {
                g.f(0, x, y, "f_utility_pole");
            }
        }
    }
}

/// Centre-distance-weighted archetype assignment (D3/D4), with
/// fixed lots so every archetype is present exactly where the
/// gates and captures expect it.
fn assign_lots(rng: &mut Rng) -> Vec<(usize, usize, Archetype)> {
    let mut out = Vec::new();
    for lr in 0..CITY_SIZE / LOT {
        for lc in 0..CITY_SIZE / LOT {
            let arch = match (lc, lr) {
                (5, 0) => Archetype::Burnt,
                (0, 2) => Archetype::Park,
                (5, 3) => Archetype::Parking,
                (2, 2) => Archetype::Office,
                (3, 2) => Archetype::Apartment,
                (2, 3) => Archetype::Shop,
                _ => {
                    // Distance of the lot centre from the city
                    // centre, as a fraction of the max (the game's
                    // town_dist percentage).
                    let cx = (lc * LOT + LOT / 2) as f32 - CITY_SIZE as f32 / 2.0;
                    let cy = (lr * LOT + LOT / 2) as f32 - CITY_SIZE as f32 / 2.0;
                    let d = (cx * cx + cy * cy).sqrt() / (CITY_SIZE as f32 / 2.0);
                    if rng.chance(1, 12) {
                        Archetype::Vacant
                    } else if d < 0.35 {
                        *[
                            Archetype::Office,
                            Archetype::Apartment,
                            Archetype::Shop,
                            Archetype::Shop,
                        ]
                        .get(rng.below(4))
                        .unwrap()
                    } else if d < 0.7 {
                        *[
                            Archetype::Shop,
                            Archetype::Apartment,
                            Archetype::House,
                            Archetype::RowHouse,
                        ]
                        .get(rng.below(4))
                        .unwrap()
                    } else {
                        *[
                            Archetype::House,
                            Archetype::House,
                            Archetype::RowHouse,
                            Archetype::Park,
                            Archetype::Parking,
                        ]
                        .get(rng.below(5))
                        .unwrap()
                    }
                }
            };
            out.push((lc, lr, arch));
        }
    }
    out
}

/// Lot interior origin: the 20x20 area east/south of the street
/// bands.
fn lot_origin(lc: usize, lr: usize) -> (usize, usize) {
    (lc * LOT + STREET_W, lr * LOT + STREET_W)
}

fn stamp_lot(
    g: &mut Grids,
    rng: &mut Rng,
    sc: &mut Scatter,
    lc: usize,
    lr: usize,
    arch: Archetype,
) {
    let (ox, oy) = lot_origin(lc, lr);
    match arch {
        Archetype::Park => stamp_park(g, rng, ox, oy),
        Archetype::Parking => stamp_parking(g, rng, sc, ox, oy),
        Archetype::Vacant => {
            // Vacant lot: dirt patch, shrubs, a couple of trees.
            for y in oy + 4..oy + 16 {
                for x in ox + 4..ox + 16 {
                    if rng.chance(1, 3) {
                        g.t(0, x, y, "t_dirt");
                    }
                }
            }
            scatter_trees(g, rng, ox, oy, 3);
        }
        Archetype::Burnt => stamp_burnt(g, rng, sc, ox, oy),
        _ => stamp_building(g, rng, sc, ox, oy, arch),
    }
}

fn scatter_trees(g: &mut Grids, rng: &mut Rng, ox: usize, oy: usize, n: usize) {
    let mut placed = 0;
    let mut tries = 0;
    while placed < n && tries < 40 {
        tries += 1;
        let x = ox + rng.below(20);
        let y = oy + rng.below(20);
        if g.ter_at(0, x, y) == "t_grass" && g.furn[0][y][x].is_empty() {
            let id = rng.pick(TREES);
            g.t(0, x, y, id);
            placed += 1;
        }
    }
}

fn stamp_park(g: &mut Grids, rng: &mut Rng, ox: usize, oy: usize) {
    // Dirt paths crossing at the centre.
    for i in 0..20 {
        g.t(0, ox + i, oy + 10, "t_dirt");
        g.t(0, ox + 10, oy + i, "t_dirt");
    }
    // A small pond in one quadrant.
    for y in oy + 13..oy + 18 {
        for x in ox + 13..ox + 18 {
            g.t(0, x, y, "t_water_sh");
        }
    }
    for (dx, dy) in [(2, 2), (17, 2), (2, 17), (9, 9), (11, 11)] {
        g.f(0, ox + dx, oy + dy, "f_bench_park");
    }
    g.f(0, ox + 10, oy + 2, "f_flagpole");
    g.f(0, ox + 3, oy + 10, "f_trashcan");
    g.f(0, ox + 16, oy + 10, "f_planter");
    scatter_trees(g, rng, ox, oy, 10);
    // Shrubs/underbrush around the edges.
    for _ in 0..10 {
        let x = ox + rng.below(20);
        let y = oy + rng.below(20);
        if g.ter_at(0, x, y) == "t_grass" {
            g.t(0, x, y, rng.pick(&["t_shrub", "t_underbrush", "t_grass_tall"]));
        }
    }
    // Sand patch (a play area) in the remaining quadrant.
    for y in oy + 2..oy + 7 {
        for x in ox + 13..ox + 18 {
            if g.ter_at(0, x, y) == "t_grass" {
                g.t(0, x, y, "t_sand");
            }
        }
    }
}

fn stamp_parking(g: &mut Grids, rng: &mut Rng, sc: &mut Scatter, ox: usize, oy: usize) {
    for y in oy..oy + 20 {
        for x in ox..ox + 20 {
            g.t(0, x, y, "t_pavement");
        }
    }
    // Stall lines.
    for x in (ox + 2..ox + 20).step_by(4) {
        for y in oy + 2..oy + 8 {
            g.t(0, x, y, "t_pavement_y");
        }
    }
    g.f(0, ox + 18, oy + 1, "f_dumpster");
    g.f(0, ox + 1, oy + 18, "f_sign");
    // Parked cars in two rows.
    for i in 0..5 {
        push_vehicle(sc, ox + 3 + i * 4, oy + 4, 90.0);
        if i < 4 {
            push_vehicle(sc, ox + 4 + i * 4, oy + 14, 270.0);
        }
    }
    let _ = rng;
}

fn stamp_burnt(g: &mut Grids, rng: &mut Rng, sc: &mut Scatter, ox: usize, oy: usize) {
    // Scorched ground over the whole lot.
    for y in oy..oy + 20 {
        for x in ox..ox + 20 {
            g.t(0, x, y, "t_dirt");
        }
    }
    // A burnt-out house shell: partial walls, burnt floor.
    let (bx, by, w, h) = (ox + 3, oy + 3, 13, 12);
    for y in by..by + h {
        for x in bx..bx + w {
            g.t(0, x, y, "t_floor_burnt");
        }
    }
    for i in 0..w {
        for (x, y) in [(bx + i, by), (bx + i, by + h - 1)] {
            if !rng.chance(1, 4) {
                g.t(0, x, y, "t_wall");
            }
        }
    }
    for i in 0..h {
        for (x, y) in [(bx, by + i), (bx + w - 1, by + i)] {
            if !rng.chance(1, 4) {
                g.t(0, x, y, "t_wall");
            }
        }
    }
    g.t(0, bx + 6, by + h - 1, "t_door_o");
    g.t(0, bx + 3, by, "t_window_boarded");
    // Fire + smoke fields still burning.
    for _ in 0..8 {
        let x = bx + 1 + rng.below(w - 2);
        let y = by + 1 + rng.below(h - 2);
        sc.fields.push(("fd_fire".into(), [x as i32, y as i32, 0], 2));
    }
    for _ in 0..10 {
        let x = bx + rng.below(w);
        let y = by + rng.below(h);
        sc.fields.push(("fd_smoke".into(), [x as i32, y as i32, 0], 2));
    }
    // Rubble items.
    for _ in 0..12 {
        let x = bx + rng.below(w);
        let y = by + rng.below(h);
        sc.items.push((
            rng.pick(&["rock", "brick", "2x4", "stick"]).into(),
            [x as i32, y as i32, 0],
            rng.range(1, 4) as u16,
        ));
    }
    // Roof is gone: z1 over the burnt lot stays t_open_air.
}

/// One building (house / row house / shop / apartment / office).
/// Footprint inside the 20x20 lot, door on the west wall facing
/// the street band, driveway from the street to the door.
#[allow(clippy::too_many_arguments)]
fn stamp_building(
    g: &mut Grids,
    rng: &mut Rng,
    sc: &mut Scatter,
    ox: usize,
    oy: usize,
    arch: Archetype,
) {
    let (wall, roof, two_storey) = match arch {
        Archetype::House => ("t_wall", "t_wood_roof", false),
        Archetype::RowHouse => ("t_brick_wall", "t_brick_roof", false),
        Archetype::Shop => ("t_brick_wall", "t_flat_roof", false),
        Archetype::Apartment => ("t_brick_wall", "t_flat_roof", true),
        Archetype::Office => ("t_concrete_wall", "t_concrete_roof", false),
        _ => unreachable!(),
    };
    let floor = rng.pick(FLOORS);
    let mx = rng.range(2, 4);
    let my = rng.range(2, 4);
    let bx = ox + mx;
    let by = oy + my;
    let w = 20 - mx - rng.range(2, 3);
    let h = 20 - my - rng.range(2, 3);

    // Yard: a tree or two, fence for houses.
    scatter_trees(g, rng, ox, oy, 2);
    if matches!(arch, Archetype::House | Archetype::RowHouse) && rng.chance(1, 2) {
        for i in 0..20 {
            for (x, y) in [(ox + i, oy), (ox + i, oy + 19), (ox, oy + i), (ox + 19, oy + i)] {
                if g.ter_at(0, x, y) == "t_grass" {
                    g.t(0, x, y, "t_fence");
                }
            }
        }
        // Gate gap on the west side.
        g.t(0, ox, oy + 10, "t_grass");
    }

    // Floors + walls on z0.
    for y in by..by + h {
        for x in bx..bx + w {
            g.t(0, x, y, floor);
        }
    }
    for i in 0..w {
        g.t(0, bx + i, by, wall);
        g.t(0, bx + i, by + h - 1, wall);
    }
    for i in 0..h {
        g.t(0, bx, by + i, wall);
        g.t(0, bx + w - 1, by + i, wall);
    }
    // Windows on north/south walls (shop fronts get glass).
    let win = if arch == Archetype::Shop { "t_wall_glass" } else { "t_window" };
    for i in (2..w - 1).step_by(3) {
        g.t(0, bx + i, by, win);
        g.t(0, bx + i, by + h - 1, win);
    }
    // Door on the west wall, centred; driveway to the street.
    let door_y = by + h / 2;
    g.t(0, bx, door_y, "t_door_c");
    for x in ox - STREET_W..bx {
        g.t(0, x, door_y, "t_pavement");
        g.t(0, x, door_y + 1, "t_pavement");
    }
    // Interior partition (houses / apartments) with a gap.
    if matches!(arch, Archetype::House | Archetype::RowHouse | Archetype::Apartment) && w >= 12 {
        let px = bx + w / 2;
        for y in by + 1..by + h - 1 {
            if y != door_y {
                g.t(0, px, y, wall);
            }
        }
    }
    // Stairs + second floor for the apartment.
    if two_storey {
        g.t(0, bx + 1, by + 1, "t_stairs_up");
        for y in by..by + h {
            for x in bx..bx + w {
                g.t(1, x, y, floor);
            }
        }
        for i in 0..w {
            g.t(1, bx + i, by, wall);
            g.t(1, bx + i, by + h - 1, wall);
        }
        for i in 0..h {
            g.t(1, bx, by + i, wall);
            g.t(1, bx + w - 1, by + i, wall);
        }
        g.t(1, bx + 1, by + 1, "t_stairs_down");
        furnish(g, rng, sc, 1, bx, by, w, h, HOUSE_FURN);
    }
    // Roof: z1 for one-storey, z2 for the apartment.
    let rz = if two_storey { 2 } else { 1 };
    for y in by..by + h {
        for x in bx..bx + w {
            g.t(rz, x, y, roof);
        }
    }
    furnish(g, rng, sc, 0, bx, by, w, h, match arch {
        Archetype::Shop => SHOP_FURN,
        Archetype::Office => OFFICE_FURN,
        _ => HOUSE_FURN,
    });
    // Item stock: shops are dense, houses modest, offices sparse.
    let (n_items, pool): (usize, &[&str]) = match arch {
        Archetype::Shop => (rng.range(70, 100), ITEMS_FOOD),
        Archetype::Office => (rng.range(8, 14), ITEMS_HOUSE),
        _ => (rng.range(14, 22), ITEMS_HOUSE),
    };
    for _ in 0..n_items {
        let x = bx + 1 + rng.below(w - 2);
        let y = by + 1 + rng.below(h - 2);
        sc.items.push((
            rng.pick(pool).into(),
            [x as i32, y as i32, 0],
            rng.range(1, 6) as u16,
        ));
    }
    // A driveway car for some houses.
    if matches!(arch, Archetype::House | Archetype::RowHouse) && rng.chance(1, 3) {
        push_vehicle(sc, ox - 2, door_y, 0.0);
    }
}

/// Place furniture along the interior walls of a footprint.
#[allow(clippy::too_many_arguments)]
fn furnish(
    g: &mut Grids,
    rng: &mut Rng,
    sc: &Scatter,
    z: usize,
    bx: usize,
    by: usize,
    w: usize,
    h: usize,
    pool: &'static [&'static str],
) {
    let _ = sc;
    // Candidate slots: interior floor tiles adjacent to a wall.
    // Only actual floor tiles qualify (never the partition column
    // or a wall), and the tile just inside the door stays clear —
    // furniture there would seal the building.
    let door_y = by + h / 2;
    let mut slots: Vec<(usize, usize)> = Vec::new();
    for y in by + 1..by + h - 1 {
        for x in bx + 1..bx + w - 1 {
            if !(x == bx + 1 || x == bx + w - 2 || y == by + 1 || y == by + h - 2) {
                continue;
            }
            if (x, y) == (bx + 1, door_y) {
                continue; // doorway swing tile
            }
            let t = g.ter_at(z, x, y);
            if !FLOORS.contains(&t) && t != "t_floor_burnt" {
                continue;
            }
            slots.push((x, y));
        }
    }
    // Deterministic shuffle from the scene RNG stream.
    for i in (1..slots.len()).rev() {
        let j = rng.below(i + 1);
        slots.swap(i, j);
    }
    let n = rng.range(9, 13).min(slots.len());
    for (i, (x, y)) in slots.iter().take(n).enumerate() {
        // Every second slot draws from the global pool (variety).
        let id = if i % 2 == 1 {
            rng.pick(GLOBAL_FURN)
        } else {
            rng.pick(pool)
        };
        g.f(z, *x, *y, id);
    }
}

fn push_vehicle(sc: &mut Scatter, x: usize, y: usize, face_deg: f32) {
    let id = 100 + sc.vehicles.len() as u64;
    sc.vehicles.push(VehicleOut {
        id,
        origin: [x as i32, y as i32, 0],
        face_deg,
    });
}

/// Cars parked along street edges, mailboxes / bins / signs on
/// sidewalks, benches at corners.
fn scatter_street_life(g: &mut Grids, rng: &mut Rng, sc: &mut Scatter) {
    // Street-parked cars: along the inner pavement lane of the
    // horizontal streets, spaced out, plus a few on the vista
    // street's far half (never blocking the spawn corner).
    let mut cars = 0;
    for by in (0..CITY_SIZE).step_by(LOT) {
        let mut x = by + 8 + rng.below(6);
        while x + 3 < CITY_SIZE && cars < 40 {
            if rng.chance(2, 3) {
                push_vehicle(sc, x, by + 1, 0.0);
                cars += 1;
            }
            x += rng.range(9, 15);
        }
    }
    // Sidewalk furniture on the vista street + central cross street.
    for i in (8..CITY_SIZE).step_by(16) {
        for (x, y, id) in [
            (0usize, i, "f_mailbox"),
            (i, 72, "f_trashcan"),
            (i, 3, "f_sign_stop"),
            (3, i, "f_bench"),
        ] {
            if x < CITY_SIZE && y < CITY_SIZE && g.ter_at(0, x, y) == "t_sidewalk" && g.furn[0][y][x].is_empty() {
                g.f(0, x, y, id);
            }
        }
    }
    let _ = rng;
}

fn scatter_creatures(rng: &mut Rng, sc: &mut Scatter) {
    // Zombies on streets and in lots; a couple of animals.
    for _ in 0..34 {
        let x = rng.below(CITY_SIZE) as i32;
        let y = rng.below(CITY_SIZE) as i32;
        // Keep the spawn corner clear.
        if (x - 2).abs() < 6 && (y - 141).abs() < 6 {
            continue;
        }
        sc.spawns.push((rng.pick(ZOMBIES).into(), [x, y, 0]));
    }
    sc.spawns.push(("mon_dog".into(), [10, 130, 0]));
    sc.spawns.push(("mon_cat".into(), [30, 60, 0]));
}

// ---------------------------------------------------------------------
// TOML emission
// ---------------------------------------------------------------------

const CHAR_POOL: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!%&*+-:;<=>?@^_~αβγδεζηθικλμνξπρστυφχψωΓΔΘΛΞΠΣΦΨΩАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЭЮЯабвгдежзийклмнопрстуфхцчшщэюя";

struct Legend {
    chars: Vec<char>,
    ids: Vec<&'static str>,
}

impl Legend {
    fn new() -> Self {
        Self { chars: Vec::new(), ids: Vec::new() }
    }
    fn ch(&mut self, id: &'static str) -> char {
        if let Some(i) = self.ids.iter().position(|&x| x == id) {
            return self.chars[i];
        }
        let c = CHAR_POOL
            .chars()
            .nth(self.ids.len())
            .expect("legend char pool exhausted");
        self.chars.push(c);
        self.ids.push(id);
        c
    }
    fn line(&self) -> String {
        let parts: Vec<String> = self
            .chars
            .iter()
            .zip(&self.ids)
            .map(|(c, id)| format!("\"{c}\" = \"{id}\""))
            .collect();
        format!("legend = {{ {} }}", parts.join(", "))
    }
}

fn emit(seed: u64, g: &Grids, sc: &Scatter) -> String {
    let mut out = String::new();
    out.push_str(
        "# city — generated by sim::citygen (city-scene plan 2026-11-30, D1-A).\n\
         # DO NOT EDIT BY HAND: regenerate with\n\
         #   cargo run -p sim --example gen_city\n\
         # 144x144 tiles = 12x12 submaps = 6x6 lots of 24 tiles.\n\
         # Streets on every lot boundary; buildings both sides via the\n\
         # centre-distance-weighted archetype pick; seed 1.\n",
    );
    out.push_str(&format!("name = \"city\"\nseed = {seed}\n"));
    out.push_str("time = \"noon\"\nweather = \"clear\"\n");
    out.push_str("player = [2, 141, 0]\nview_origin = [2, 141, 0]\nview_radius = 60\nenvironment = true\nemit_outside = true\n");

    for z in 0..3usize {
        out.push_str(&format!("\n[z{z}]\n"));
        // Legend: terrain ids of this section + furniture ids of
        // the matching furn layer (z2 has no furniture layer).
        let mut legend = Legend::new();
        // Pre-assign the conventional chars for readability.
        legend.ch("t_grass");
        for y in 0..CITY_SIZE {
            for x in 0..CITY_SIZE {
                legend.ch(g.ter[z][y][x]);
            }
        }
        if z < 2 {
            for y in 0..CITY_SIZE {
                for x in 0..CITY_SIZE {
                    let f = g.furn[z][y][x];
                    if !f.is_empty() {
                        legend.ch(f);
                    }
                }
            }
        }
        out.push_str(&legend.line());
        out.push('\n');
        out.push_str("map = [\n");
        for y in 0..CITY_SIZE {
            let row: String = (0..CITY_SIZE).map(|x| legend.ch(g.ter[z][y][x])).collect();
            out.push_str(&format!("  \"{row}\",\n"));
        }
        out.push_str("]\n");
        if z < 2 {
            out.push_str("furn = [\n");
            for y in 0..CITY_SIZE {
                let row: String = (0..CITY_SIZE)
                    .map(|x| {
                        let f = g.furn[z][y][x];
                        if f.is_empty() {
                            '.'
                        } else {
                            legend.ch(f)
                        }
                    })
                    .collect();
                out.push_str(&format!("  \"{row}\",\n"));
            }
            out.push_str("]\n");
        }
    }

    // Spawns: player first (entity ids are assigned in file order).
    out.push_str("\n[[spawn]]\ntype = \"player\"\npos = [2, 141, 0]\nhp_frac = 255\nfacing = \"NONE\"\n");
    for (type_id, pos) in &sc.spawns {
        out.push_str(&format!(
            "\n[[spawn]]\ntype = \"{type_id}\"\npos = [{}, {}, {}]\nhp_frac = 255\nfacing = \"NONE\"\n",
            pos[0], pos[1], pos[2]
        ));
    }
    for (type_id, pos, intensity) in &sc.fields {
        out.push_str(&format!(
            "\n[[field]]\npos = [{}, {}, {}]\ntype = \"{type_id}\"\nintensity = {intensity}\n",
            pos[0], pos[1], pos[2]
        ));
    }
    for (type_id, pos, count) in &sc.items {
        out.push_str(&format!(
            "\n[[items]]\npos = [{}, {}, {}]\ntop = \"{type_id}\"\ncount = {count}\n",
            pos[0], pos[1], pos[2]
        ));
    }
    for v in &sc.vehicles {
        out.push_str(&format!(
            "\n[[vehicle]]\nid = {}\nname = \"car\"\norigin = [{}, {}, {}]\nface_deg = {}\n",
            v.id, v.origin[0], v.origin[1], v.origin[2], v.face_deg
        ));
        // The destructible_street car part pattern: 4 wheels,
        // 3 frame, seat, controls, roof (flags 4 = FLAG_ROOF),
        // tank, engine, windshield, trunk — plus, since the
        // real-car scale tuning (variant B, 2026-12-08),
        // doors on the cabin sides and halfboards over the
        // wheels, as the real `car` def mounts them. Without
        // them the stub had no body panels at all and its
        // (0,±1) tiles were part-less under the roof.
        let parts: &[(&str, [i32; 3], u32)] = &[
            ("wheel", [1, -1, 0], 0),
            ("wheel", [1, 1, 0], 0),
            ("wheel", [-1, -1, 0], 0),
            ("wheel", [-1, 1, 0], 0),
            ("frame", [1, 0, 0], 0),
            ("frame", [-1, 0, 0], 0),
            ("frame", [0, 0, 0], 0),
            ("seat", [0, 0, 0], 0),
            ("controls", [1, 0, 0], 0),
            ("roof", [0, 0, 0], 4),
            ("tank", [-1, 0, 0], 0),
            ("engine_v8", [1, 0, 0], 0),
            ("windshield", [1, 0, 0], 0),
            ("trunk", [-1, 0, 0], 0),
            ("door", [0, -1, 0], 0),
            ("door", [0, 1, 0], 0),
            ("halfboard", [1, -1, 0], 0),
            ("halfboard", [1, 1, 0], 0),
            ("halfboard", [-1, -1, 0], 0),
            ("halfboard", [-1, 1, 0], 0),
        ];
        for (type_id, mount, flags) in parts {
            out.push_str(&format!(
                "\n[[vpart]]\nvehicle = {}\ntype = \"{type_id}\"\nmount = [{}, {}, {}]\nhp_frac = 255\nflags = {flags}\n",
                v.id, mount[0], mount[1], mount[2]
            ));
        }
    }
    for pos in &sc.lights {
        out.push_str(&format!(
            "\n[[light]]\npos = [{}, {}, {}]\ncolor = [1.0, 0.6, 0.2]\nintensity = 6.0\n",
            pos[0], pos[1], pos[2]
        ));
    }
    out.push_str("\n[[carried]]\ntype = \"rock\"\ncount = 3\n");
    out
}
