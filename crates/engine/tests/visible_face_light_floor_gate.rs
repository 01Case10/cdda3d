//! Visible-face light floor gate (2026-12-24, Joey: "Merge it
//! and fix the black diorama sides next" + "follow the game's
//! tile light values; cutaway/viewing must not invent or
//! destroy light").
//!
//! The bug: a visible wall tile's exterior side face rendered
//! pure black (near-black 10.2% of the multistorey noon frame)
//! because the raster bake's air-side sampling read the
//! BLANK/unseen neighbour tile (exterior grass never seen from
//! inside, basement rock) as multiplier 0, even though the
//! wall tile itself is Visible (lit=BRIGHT/outside=false at
//! noon — the game's best-lit-face value for the opaque tile,
//! i.e. its sunlit exterior face). The diorama camera sees
//! that face; the visibility ceiling destroyed its light.
//!
//! The fix (lighting::smoothing): when the air-side tile is
//! Hidden but the face's own tile is Visible, the face falls
//! back to its own tile's sample — except a sheltered
//! occluding tile facing a sheltered hidden tile (basement
//! wall against rock, divider against a hidden interior),
//! which takes the enclosed ambient (the rim rule's sample),
//! so a hidden interior face never reads sunlit. A Visible
//! DARK tile stays in the DARK band; BLANK own tiles stay
//! Hidden/black (and unmeshed, gate 7.2); Memorized
//! presentation is untouched in both directions.
//!
//! This gate pins the bake multiplier (env-applied, the
//! quantity the shader multiplies diffuse by) on the real
//! scenes plus synthetic controls for the classes the scenes
//! do not contain (DARK own tile, hidden-interior divider,
//! memorized boundary).

use std::path::PathBuf;

use engine::frame::LightingScene;
use lighting::{LightGrid, LightSampler, TileLight, Visibility};
use sim::{DefRegistry, Scene, World};

fn lighting_for(scene_name: &str, time: Option<&str>) -> LightingScene {
    let reg = DefRegistry::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json"),
    )
    .expect("sim registry loads");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../crates/sim/scenes/{scene_name}.toml"));
    let text = std::fs::read_to_string(&path).expect("scene text");
    let text = match time {
        Some(t) => text.replace("time = \"noon\"", &format!("time = \"{t}\"")),
        None => text,
    };
    let scene = Scene::parse(&text).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let min_z = snap
        .blocks
        .as_ref()
        .and_then(|b| b.iter().filter_map(|b| b.origin.as_ref().map(|o| o.z)).min())
        .unwrap_or(0);
    // The live path's grid: real TileDefs occlusion, so the
    // shell/floor distinction the fallback keys on is the
    // game's own transparency rule.
    LightingScene::from_snapshot_with_defs(&snap, min_z, reg.tiledefs())
}

/// Env-applied bake multiplier + visibility for the side face
/// of `solid` in direction `di` (FACE_DIRS order), sampled at
/// both horizontal corners; returns the mean multiplier.
fn side_face(lit: &LightingScene, solid: [i32; 3], di: usize) -> (f32, Visibility) {
    let d = lighting::FACE_DIRS[di];
    let air = [solid[0] + d[0], solid[1] + d[1], solid[2] + d[2]];
    let axis = (0..3).find(|&a| d[a] != 0).unwrap();
    let in_plane = (0..3).find(|&a| a != axis && a != 2).unwrap();
    let mut sum = 0.0;
    let mut vis = Visibility::Hidden;
    for corner in [0, 1] {
        let mut grid_corner = air;
        grid_corner[in_plane] = solid[in_plane] + corner;
        let (sample, v) =
            lighting::vertex_light_at_grid_corner(&lit.grid, air, di, grid_corner);
        sum += lit.env.apply(sample).multiplier()[0];
        vis = v;
    }
    (sum / 2.0, vis)
}

#[test]
fn visible_wall_side_with_blank_air_takes_own_tile_band() {
    // --- multistorey noon: exterior wall side vs interior ---
    let lit = lighting_for("multistorey", None);
    // South wall (4,9,0) lit=BRIGHT/outside=false; grass
    // (4,10,0) BLANK/outside=true (never seen from inside).
    let (ext, ext_vis) = side_face(&lit, [4, 9, 0], 2);
    // Same wall's interior face: air (4,8,0) is the room's
    // LOW floor tile, Visible — air-side rule unchanged.
    let (int, int_vis) = side_face(&lit, [4, 9, 0], 3);
    // Basement south wall (4,9,-1) lit=LOW; rock (4,10,-1)
    // BLANK/outside=false/occluding.
    let (base, base_vis) = side_face(&lit, [4, 9, -1], 2);
    // Roof slab edge (1,5,2) lit=BRIGHT/outside=true; open
    // air (0,5,2) BLANK/outside=true.
    let (roof_edge, roof_vis) = side_face(&lit, [1, 5, 2], 1);
    println!(
        "multistorey noon exterior side {ext:.3} {ext_vis:?}, interior side {int:.3} {int_vis:?}, \
         basement side {base:.3} {base_vis:?}, roof edge {roof_edge:.3} {roof_vis:?}"
    );
    assert_eq!(ext_vis, Visibility::Visible, "exterior side is a visible face");
    assert!(
        ext >= 0.80,
        "exterior wall side must take the wall tile's BRIGHT band, got {ext} (0 = black diorama side)"
    );
    assert_eq!(int_vis, Visibility::Visible);
    assert!(int <= 0.30, "interior side stays the room's LOW, got {int}");
    assert_eq!(base_vis, Visibility::Visible);
    assert!(
        (0.18..=0.30).contains(&base),
        "basement side takes the enclosed LOW band, not black and not sunlit, got {base}"
    );
    assert_eq!(roof_vis, Visibility::Visible);
    assert!(roof_edge >= 0.80, "roof slab edge stays BRIGHT, got {roof_edge}");

    // Rim control: the enclosed wall top stays 0.28 (the
    // 2026-12-24 rim fix must not regress).
    let (rim_sample, _) = lighting::top_face_vertex_light(&lit.grid, [4, 9, 0], [4, 9]);
    let rim = lit.env.apply(rim_sample).multiplier()[0];
    println!("multistorey noon rim {rim:.3}");
    assert!(rim <= 0.30, "enclosed rim stays LOW, got {rim}");

    // --- multistorey midnight: dim, not black void ---
    let lit = lighting_for("multistorey", Some("midnight"));
    let (ext_night, night_vis) = side_face(&lit, [4, 9, 0], 2);
    let (int_night, _) = side_face(&lit, [4, 9, 0], 3);
    println!(
        "multistorey midnight exterior side {ext_night:.4} {night_vis:?}, interior side {int_night:.4}"
    );
    assert_eq!(night_vis, Visibility::Visible);
    assert!(
        ext_night > 0.0 && ext_night < 0.30,
        "midnight exterior side is dim (own LOW x night env), not black void, got {ext_night}"
    );
    assert!(int_night > 0.0 && int_night < 0.30, "midnight interior unchanged LOW, got {int_night}");

    // --- street_block noon: scene-edge grass slab side ---
    let lit = lighting_for("street_block", None);
    let (edge, edge_vis) = side_face(&lit, [0, 0, 0], 1);
    println!("street_block noon scene-edge grass side {edge:.3} {edge_vis:?}");
    assert_eq!(edge_vis, Visibility::Visible);
    assert!(edge >= 0.80, "scene-edge slab side takes own BRIGHT, got {edge}");
}

#[test]
fn fallback_controls_dark_blank_memorized_divider() {
    // Synthetic grid: classes the real scenes do not contain.
    let mut g = LightGrid::new([0, 0, 0], [12, 12, 1]);
    // DARK visible wall (2,2) sheltered occluding, unseen
    // exterior air (3,2) BLANK/outside=true.
    g.set(
        2,
        2,
        0,
        TileLight::new(proto::LitLevel::DARK, 255).occluding(true),
    );
    g.set(3, 2, 0, TileLight::BLANK.outside(true));
    // Divider wall (5,5) BRIGHT sheltered occluding (player
    // outside in sun), hidden interior floor (6,5)
    // BLANK/outside=false, visible grass (4,5) BRIGHT outside.
    g.set(
        5,
        5,
        0,
        TileLight::new(proto::LitLevel::BRIGHT, 255).occluding(true),
    );
    g.set(6, 5, 0, TileLight::BLANK);
    g.set(
        4,
        5,
        0,
        TileLight::new(proto::LitLevel::BRIGHT, 255).outside(true),
    );
    // Memorized wall (8,8), unseen air (9,8).
    g.set(
        8,
        8,
        0,
        TileLight::new(proto::LitLevel::MEMORIZED, 128).occluding(true),
    );
    g.set(9, 8, 0, TileLight::BLANK.outside(true));
    // Visible wall (2,8) BRIGHT, memorized air (3,8).
    g.set(
        2,
        8,
        0,
        TileLight::new(proto::LitLevel::BRIGHT, 255).occluding(true),
    );
    g.set(3, 8, 0, TileLight::new(proto::LitLevel::MEMORIZED, 128));

    let face = |solid: [i32; 3], di: usize| {
        let d = lighting::FACE_DIRS[di];
        let air = [solid[0] + d[0], solid[1] + d[1], solid[2]];
        lighting::vertex_light_at_grid_corner(&g, air, di, air)
    };

    let (dark, dark_vis) = face([2, 2, 0], 0);
    let (divider, divider_vis) = face([5, 5, 0], 0);
    let (memo_own, memo_own_vis) = face([8, 8, 0], 0);
    let (memo_air, memo_air_vis) = face([2, 8, 0], 0);
    let (blank_own, blank_own_vis) = face([6, 5, 0], 0);
    println!(
        "controls dark {:.3} {dark_vis:?}, divider {:.3} {divider_vis:?}, \
         memorized-own {:.3} {memo_own_vis:?}, memorized-air {:.3} {memo_air_vis:?}, \
         blank-own {:.3} {blank_own_vis:?}",
        dark.intensity, divider.intensity, memo_own.intensity, memo_air.intensity,
        blank_own.intensity
    );

    // A Visible DARK tile stays dark (its own band), just not
    // destroyed to 0.
    assert_eq!(dark_vis, Visibility::Visible);
    assert!(
        dark.intensity > 0.0 && dark.intensity <= 0.14,
        "DARK own tile stays in the DARK band, got {}",
        dark.intensity
    );
    // Hidden-interior divider face: enclosed ambient / LOW
    // cap, never the shell's sunlit BRIGHT.
    assert_eq!(divider_vis, Visibility::Visible);
    assert!(
        divider.intensity > 0.0 && divider.intensity <= 0.30,
        "hidden interior face must not read sunlit, got {}",
        divider.intensity
    );
    // Memorized presentation unchanged both ways.
    assert_eq!(memo_own_vis, Visibility::Hidden);
    assert_eq!(memo_own.intensity, 0.0, "memorized own / hidden air stays black");
    assert_eq!(memo_air_vis, Visibility::Memorized);
    // BLANK own tile: still Hidden/black (unmeshed by mask).
    assert_eq!(blank_own_vis, Visibility::Hidden);
    assert_eq!(blank_own.intensity, 0.0);
    assert_eq!(g.visibility_at(6, 5, 0), Visibility::Hidden);
}
