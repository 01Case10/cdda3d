//! B8 LIXA/exotic (2026-12-26, Joey Q1-Q8): shape/state
//! gate. Assertions fail on shell-box/silhouette models:
//! chamber run-axis half-cylinder + red state read +
//! true emissive, laser end-piece capsule+panel,
//! compressor sphere-vs-diamond + chosen gadgets,
//! resin lobes/triangle/hole, brain relief block,
//! ichor routed to liquid/ground kind (Q6).

use std::path::PathBuf;
use voxelizer::*;

fn ultica_dir() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest.join("../../../cdda-voxel/fork-src/tilesets/gfx/UltimateCataclysm"),
        manifest.join("../../fork-src/tilesets/gfx/UltimateCataclysm"),
    ];
    for c in &candidates {
        if c.join("tile_info.json").exists() {
            return c.clone();
        }
    }
    panic!("UltiCa tileset not found; tried {candidates:?}");
}

fn model(id: &str) -> (props::PropModel, props::TerrainModelKind, Option<props::TerrainSurface>) {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts.entries.get(id).unwrap_or_else(|| panic!("tileset has {id}"));
    let sprite = terrain_fg_image(&ts, entry)
        .or_else(|| composite_entry(&ts, entry))
        .expect("sprite");
    props::terrain_model_for(id, &sprite, None).expect("terrain model")
}

fn standing(id: &str) -> (props::PropModel, Option<props::TerrainSurface>) {
    let (m, kind, surface) = model(id);
    assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: kind");
    (m, surface)
}

fn count_color(m: &props::PropModel, pred: impl Fn([u8; 4]) -> bool) -> usize {
    m.voxels
        .iter()
        .flatten()
        .filter(|c| pred(c.0))
        .count()
}

fn emissive_count(m: &props::PropModel) -> usize {
    m.emissive.iter().filter(|&&c| c != 0).count()
}

fn is_red(c: [u8; 4]) -> bool {
    c[0] > 180 && c[1] < 70 && c[2] < 70
}

#[test]
fn b8_chamber_half_cylinder_state_and_emissive() {
    let (folded, fs) = standing("t_LIXA_tube");
    let (unfolded, us) = standing("t_LIXA_unfolded_tube");
    let (broken, bs) = standing("t_LIXA_unfolded_tube_broken");
    // Low wide tube, not a tall shell box: full tile
    // width (run axis), height well under a storey.
    for (id, m) in [
        ("tube", &folded),
        ("unfolded", &unfolded),
        ("broken", &broken),
    ] {
        assert_eq!(m.size[0], 32, "{id} spans run axis");
        assert!(
            (18..=34).contains(&m.size[1]),
            "{id} tube height {:?}",
            m.size
        );
        // Rounded top: centre column taller than edges.
        let top = |x: u32, z: u32| {
            (0..m.size[1])
                .rev()
                .find(|&y| m.get(x, y, z).is_some())
                .map_or(0, |y| y + 1)
        };
        assert!(
            top(16, 16) > top(16, 2) + 4,
            "{id} half-cylinder crown {} vs edge {}",
            top(16, 16),
            top(16, 2)
        );
        // Dark flange band at back, rivets lighter.
        assert!(
            count_color(m, |c| c[0] < 90 && c[1] < 100 && c[2] < 110) > 100,
            "{id} dark flange/strut"
        );
    }
    // State read: folded has NO red and NO emissive;
    // unfolded red band glows (Q2 true emissive);
    // broken has strictly more red (gash+splatter).
    assert_eq!(count_color(&folded, is_red), 0, "folded no red");
    assert_eq!(emissive_count(&folded), 0, "folded no glow");
    assert!(fs.is_none(), "folded surface plain");
    let ur = count_color(&unfolded, is_red);
    let br = count_color(&broken, is_red);
    assert!(ur > 200, "unfolded red band {ur}");
    assert!(br > ur + 100, "broken gash adds red {br} vs {ur}");
    assert!(emissive_count(&unfolded) > 200, "unfolded band emissive");
    assert!(emissive_count(&broken) > emissive_count(&unfolded));
    assert_eq!(us, Some(props::TerrainSurface::Emissive));
    assert_eq!(bs, Some(props::TerrainSurface::Emissive));
}

#[test]
fn b8_laser_end_piece_capsule_and_panel() {
    let (m, surface) = standing("t_LIXA_laser");
    // Low casing, not a full-height slab.
    assert!(m.size[1] <= 30, "laser low casing {:?}", m.size);
    // Pale capsule body.
    assert!(
        count_color(&m, |c| c[0] > 190 && c[1] > 190 && c[2] > 190) > 300,
        "white capsule"
    );
    // Red panel indicators, emissive (depicted lit).
    assert!(count_color(&m, is_red) >= 4, "red indicators");
    assert!(emissive_count(&m) >= 4, "indicators glow");
    assert_eq!(surface, Some(props::TerrainSurface::Emissive));
    // Dark checker base / panel frame identity.
    assert!(
        count_color(&m, |c| c[0] < 80 && c[1] < 80 && c[2] < 80) > 50,
        "dark base/panel"
    );
}

#[test]
fn b8_compressors_sphere_vs_diamond_gadgets() {
    let (sph, ss) = standing("t_LIXA_portal_pulse");
    let (dia, ds) = standing("t_LIXA_unfolded_portal_pulse");
    for (id, m) in [("spatial", &sph), ("fractal", &dia)] {
        // Tall 32x64 sprite: tall narrow machine.
        assert!(m.size[1] >= 50, "{id} tall {:?}", m.size);
        // Frame + red displays both crossbars.
        assert!(count_color(m, is_red) > 30, "{id} red displays");
        assert!(emissive_count(m) > 30, "{id} displays glow");
        // Chosen gadget variant 1: red/blue boxes +
        // black box + antenna above top crossbar.
        let top_red = (0..32)
            .flat_map(|x| (44..m.size[1]).flat_map(move |y| (0..32).map(move |z| (x, y, z))))
            .filter(|&(x, y, z)| m.get(x, y, z).map_or(false, |c| is_red(c.0)))
            .count();
        assert!(top_red > 10, "{id} variant-1 gadgets {top_red}");
        assert_eq!(
            if id == "spatial" { ss } else { ds },
            Some(props::TerrainSurface::Emissive)
        );
    }
    // Sphere: pale ball with black aperture front-centre.
    assert!(
        count_color(&sph, |c| c[0] > 200 && c[1] > 200 && c[2] > 200) > 400,
        "white sphere"
    );
    let aperture = (12..20)
        .flat_map(|x| (20..36).flat_map(move |y| (24..32).map(move |z| (x, y, z))))
        .filter(|&(x, y, z)| {
            sph.get(x, y, z)
                .map_or(false, |c| c[0] < 40 && c[1] < 40 && c[2] < 40)
        })
        .count();
    assert!(aperture > 30, "black aperture {aperture}");
    // Diamond: grey octahedron, no big white ball;
    // red core + red base stripe.
    assert!(
        count_color(&dia, |c| c[0] > 200 && c[1] > 200 && c[2] > 200) < 200,
        "diamond not sphere"
    );
    assert!(
        count_color(&dia, |c| (90..190).contains(&c[0])
            && (c[0] as i32 - c[1] as i32).abs() < 25)
            > 300,
        "grey diamond"
    );
}

#[test]
fn b8_resin_portals_state_read() {
    let (closed, _) = standing("t_resin_hole_c");
    let (open, _) = standing("t_resin_hole_o");
    let (hole, _) = standing("t_resin_hole");
    for (id, m) in [("closed", &closed), ("open", &open), ("hole", &hole)] {
        // Wall slab: tall, thin in z at mid height.
        assert!(m.size[1] >= 56, "{id} wall height {:?}", m.size);
        let zext: Vec<u32> = (0..32)
            .filter(|&z| (0..32).any(|x| m.get(x, 32, z).is_some()))
            .collect();
        assert!(
            zext.len() <= 16,
            "{id} thin wall slab depth {}",
            zext.len()
        );
        // Pink-grey resin palette.
        assert!(
            count_color(m, |c| c[0] > 120 && c[0] > c[2] && c[2] > 80) > 300,
            "{id} resin pink-grey"
        );
        assert_eq!(emissive_count(m), 0, "{id} no glow");
    }
    // State: closed centre is solid flesh; open centre
    // is black void; hole void smaller than open.
    let centre_black = |m: &props::PropModel| {
        (11..21)
            .flat_map(|x| (24..44).flat_map(move |y| (0..32).map(move |z| (x, y, z))))
            .filter(|&(x, y, z)| {
                m.get(x, y, z)
                    .map_or(false, |c| c[0] < 45 && c[1] < 45 && c[2] < 45)
            })
            .count()
    };
    assert!(centre_black(&closed) < 20, "closed lobes solid");
    assert!(centre_black(&open) > 150, "open black triangle");
    let hb = centre_black(&hole);
    assert!(hb > 20 && hb < centre_black(&open), "hole smaller void {hb}");
}

#[test]
fn b8_brain_relief_block_teal() {
    let (m, surface) = standing("t_nm_brain");
    assert!(m.size[1] >= 56, "brain block tall {:?}", m.size);
    // Teal flesh dominant, no purple (Q7 ignore purple).
    assert!(
        count_color(&m, |c| c[1] > 90 && c[2] > 80 && c[0] < c[1]) > 1000,
        "teal brain"
    );
    assert_eq!(
        count_color(&m, |c| c[2] > 120 && c[0] > 80 && c[1] < 80),
        0,
        "no purple"
    );
    // Relief: front face depth varies (wrinkles), not
    // a flat slab face.
    let front_z: Vec<i32> = (0..32)
        .map(|x| {
            (0..32)
                .rev()
                .find(|&z| m.get(x, 32, z).is_some())
                .map_or(-1, |z| z as i32)
        })
        .collect();
    let (lo, hi) = (
        *front_z.iter().min().unwrap(),
        *front_z.iter().max().unwrap(),
    );
    assert!(hi - lo >= 3, "wrinkle relief depth {lo}..{hi}");
    assert!(surface.is_none());
    assert_eq!(emissive_count(&m), 0);
}

#[test]
fn b8_ichor_is_liquid_ground_not_standing() {
    let (m, kind, surface) = model("t_nm_ichor_sh");
    assert_eq!(kind, props::TerrainModelKind::Ground, "ichor ground kind");
    // Flat liquid surface, yellow.
    assert!(m.size[1] <= 10, "ichor flat {:?}", m.size);
    assert!(
        count_color(&m, |c| c[0] > 180 && c[1] > 150 && c[2] < 110) > 100,
        "yellow ichor"
    );
    // Emissive proposal only: NOT shipped (Q6).
    assert_eq!(emissive_count(&m), 0, "ichor no shipped glow");
    assert!(surface.is_none());
}
