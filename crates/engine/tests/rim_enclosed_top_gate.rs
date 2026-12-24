//! Enclosed top-face rim gate (2026-12-24, Joey's call: "A room
//! that is enclosed should not be getting lit from the sun. We
//! should follow the game's tile light values" + "the walls even
//! without stories above them will have a roof. We are just
//! cutting that roof away so you can see inside").
//!
//! The bug: in the raster lighting-fix captures the cream
//! wall-top rim around the cutaway building rendered far
//! brighter than the dim interior (rim luminance ~168 vs
//! interior floor ~40 at noon). Mechanism: the sim stamps shell
//! wall tiles lit=BRIGHT, outside=false (the opaque tile takes
//! its best lit face's light — the sunlit exterior face — and a
//! horizontal sun cast exits the scene from the shell), and the
//! raster bake's top-face rule samples the tile's OWN light, so
//! the wall top took a bake multiplier of 1.0 against the
//! interior floor's LOW 0.28. The roof that covers the wall
//! columns in the game (explicit level above in multistorey,
//! implicit roof_result roof in street_block) is removed by
//! cutaway for viewing only; it must not create sunlight.
//!
//! The fix: a sheltered (outside=false) occluding tile's top
//! face takes the enclosed ambient — the game's tile light of
//! the sheltered, non-occluding tiles around it (the room's
//! LOW), never its own shell BRIGHT and never the exterior
//! neighbours' BRIGHT. Genuinely open tops (grass, roof surface
//! when not cut: outside=true) keep their BRIGHT sample.
//!
//! This gate pins the bake multiplier itself (the quantity the
//! shader multiplies diffuse by) on the real scenes, all four
//! wall-top corners, both scenes, plus open controls.

use std::path::PathBuf;

use engine::frame::LightingScene;
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../crates/sim/scenes/{name}.toml"))
}

fn lighting_for(scene_name: &str) -> LightingScene {
    let reg = DefRegistry::load(&defs_path()).expect("sim registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let min_z = snap
        .blocks
        .as_ref()
        .and_then(|b| b.iter().filter_map(|b| b.origin.as_ref().map(|o| o.z)).min())
        .unwrap_or(0);
    LightingScene::from_snapshot(&snap, min_z)
}

/// Top-face bake intensity at all four corners of `tile`.
fn top_corners(lit: &LightingScene, tile: [i32; 3]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for (i, (cx, cy)) in [
        (tile[0], tile[1]),
        (tile[0] + 1, tile[1]),
        (tile[0], tile[1] + 1),
        (tile[0] + 1, tile[1] + 1),
    ]
    .iter()
    .enumerate()
    {
        let (sample, _vis) = lighting::top_face_vertex_light(&lit.grid, tile, [*cx, *cy]);
        out[i] = lit.env.apply(sample).multiplier()[0];
    }
    out
}

#[test]
fn enclosed_wall_top_follows_room_light_not_sun() {
    // multistorey: explicit levels above the z0 wall (z1 walls,
    // z2 roof). Wall tile (4,9,0) is lit=BRIGHT outside=false;
    // interior floor (5,5,0) LOW; roof (5,5,2) BRIGHT outside.
    let lit = lighting_for("multistorey");
    let rim = top_corners(&lit, [4, 9, 0]);
    let floor = top_corners(&lit, [5, 5, 0]);
    let roof = top_corners(&lit, [5, 5, 2]);
    println!("multistorey rim {rim:?} floor {floor:?} roof {roof:?}");
    for v in rim {
        assert!(
            v <= 0.30,
            "enclosed wall top must follow the room's LOW band, got {v}"
        );
    }
    for v in floor {
        assert!(v <= 0.30, "interior floor stays LOW, got {v}");
    }
    for v in roof {
        assert!(v >= 0.80, "genuinely open roof top stays BRIGHT, got {v}");
    }

    // street_block: no level above; the roof is implicit
    // (t_wall roof_result = t_flat_roof over the footprint).
    // Wall (4,8,0) BRIGHT outside=false, floor (5,5,0) LOW,
    // grass (5,9,0) BRIGHT outside=true.
    let lit = lighting_for("street_block");
    let rim = top_corners(&lit, [4, 8, 0]);
    let floor = top_corners(&lit, [5, 5, 0]);
    let grass = top_corners(&lit, [5, 9, 0]);
    println!("street rim {rim:?} floor {floor:?} grass {grass:?}");
    for v in rim {
        assert!(
            v <= 0.30,
            "implicit-roof wall top must follow the room's LOW band, got {v}"
        );
    }
    for v in floor {
        assert!(v <= 0.30, "interior floor stays LOW, got {v}");
    }
    for v in grass {
        assert!(v >= 0.80, "open grass top stays BRIGHT, got {v}");
    }
}
