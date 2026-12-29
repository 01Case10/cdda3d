//! Live emitters gates (Addendum 11 live wiring, Joey
//! option C 2026-12-26): the sim declares emitters from def
//! light_emitted, scene [[light]] specs, fields, vehicle
//! light-class parts (lights_on), and LIGHT_n items
//! (flashlight transform = on state). Dead lamps declare
//! nothing. Delta carries the full set on change; mirror
//! tracks it.

use std::path::PathBuf;

use proto::{InputKind, InputT, LightEmitterT, MessageT};
use sim::{DefRegistry, Kind, Mirror, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

fn build(scene_name: &str) -> (DefRegistry, World) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let world = World::from_scene(&reg, &scene).expect("world builds");
    (reg, world)
}

fn key(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}

fn at_tile<'a>(emitters: &'a [LightEmitterT], tile: [i32; 3]) -> Vec<&'a LightEmitterT> {
    emitters
        .iter()
        .filter(|e| {
            let p = e.pos.as_ref().expect("pos");
            [p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32] == tile
        })
        .collect()
}

#[test]
fn scene_light_declares_emitter_and_dead_lamp_does_not() {
    let (reg, mut world) = build("street_block");
    let snap = world.snapshot(&reg);
    let emitters = snap.emitters.as_ref().expect("scene light declares");
    // street_block [[light]] at [12, 9, 0], intensity 6.
    let lamp = at_tile(emitters, [12, 9, 0]);
    assert_eq!(lamp.len(), 1, "one emitter at the scene light tile");
    assert_eq!(lamp[0].kind, 0);
    assert!((lamp[0].intensity - 1.35).abs() < 0.01);
    // A real f_street_light (no light_emitted in defs) placed
    // elsewhere declares nothing.
    let street = reg.id_of(Kind::Furniture, "f_street_light");
    assert!(street != 0);
    assert!(world.set_furniture([2, 2, 0], street));
    let emitters = world.emitters_wire(&reg);
    assert!(
        at_tile(&emitters, [2, 2, 0]).is_empty(),
        "dead street light must not emit"
    );
    let lamp_def = reg.id_of(Kind::Furniture, "f_floor_lamp");
    assert!(world.set_furniture([3, 2, 0], lamp_def));
    let emitters = world.emitters_wire(&reg);
    assert!(
        at_tile(&emitters, [3, 2, 0]).is_empty(),
        "dead floor lamp must not emit"
    );
}

#[test]
fn def_light_emitted_declares_emitter() {
    let (reg, mut world) = build("street_block");
    // LIXA floor, light_emitted 120.
    let lixa = reg.id_of(Kind::Terrain, "t_floor_olight");
    assert!(lixa != 0);
    assert!(world.set_terrain([4, 4, 0], lixa));
    // Exodii lamp furniture, light_emitted 90.
    let lamp = reg.id_of(Kind::Furniture, "f_exodii_lamp");
    assert!(world.set_furniture([5, 4, 0], lamp));
    let emitters = world.emitters_wire(&reg);
    let floor = at_tile(&emitters, [4, 4, 0]);
    assert_eq!(floor.len(), 1);
    assert!((floor[0].intensity - 3.2).abs() < 0.01, "120 saturates");
    assert!(floor[0].range > 10.0);
    let furn = at_tile(&emitters, [5, 4, 0]);
    assert_eq!(furn.len(), 1);
    assert!(furn[0].pos.as_ref().unwrap().z > 0.5, "lamp head height");
}

#[test]
fn headlights_follow_lights_on_and_delta_carries_set() {
    let (reg, mut world) = build("street_block");
    let snap = world.snapshot(&reg);
    let mut mirror = Mirror::from_snapshot(&snap);
    let beams = |es: &[LightEmitterT]| es.iter().filter(|e| e.kind == 1).count();
    assert_eq!(beams(snap.emitters.as_deref().unwrap_or(&[])), 0);
    // Turn the car lights on (bounded state; scene car has a
    // CONE_LIGHT headlight part).
    assert!(!world.vehicles.is_empty());
    world.vehicles[0].lights_on = true;
    let emitters = world.emitters_wire(&reg);
    assert_eq!(beams(&emitters), 1, "one headlight beam");
    let beam = emitters.iter().find(|e| e.kind == 1).unwrap();
    assert_eq!(beam.half_angle_deg, 45.0);
    // Beam origin at headlight part height, gentle dip (Joey
    // 2026-12-26: tree crown in the beam got no light).
    assert!((beam.pos.as_ref().unwrap().z - 0.5).abs() < 1e-6);
    let bdir = beam.dir.as_ref().unwrap();
    assert!(bdir.z > -0.03 && bdir.z < -0.01, "tilt {bdir:?}");
    assert_eq!(beam.range, 14.0);
    // A turn flush carries the changed set on the Delta and
    // the mirror converges to a fresh snapshot.
    let msgs = world.apply_input(&reg, &key('.'));
    let mut saw_emitters = false;
    for m in &msgs {
        if let MessageT::Delta(d) = m {
            if d.emitters.is_some() {
                saw_emitters = true;
            }
        }
        mirror.apply(m).expect("mirror applies");
    }
    assert!(saw_emitters, "delta carries emitter set on change");
    let fresh = world.build_snapshot(&reg, 99, 1);
    mirror.assert_matches(&fresh).expect("mirror matches");
    // Off again removes the beam.
    world.vehicles[0].lights_on = false;
    assert_eq!(beams(&world.emitters_wire(&reg)), 0);
}

#[test]
fn flashlight_transform_is_the_on_state() {
    let (reg, mut world) = build("street_block");
    let off = reg.id_of(Kind::Item, "flashlight");
    let on = reg.id_of(Kind::Item, "flashlight_on");
    assert!(off != 0 && on != 0);
    world.carried_add(off);
    world.set_wielded(Some(off));
    let held = |w: &World| {
        w.emitters_wire(&reg)
            .iter()
            .filter(|e| e.kind == 2)
            .count()
    };
    assert_eq!(held(&world), 0, "off flashlight emits nothing");
    // Apply (a -> letter?) is selector-driven; drive the
    // transform through the same carried swap the apply
    // dispatcher performs, via the public state APIs, then
    // assert the declaration. (The dispatcher path itself is
    // covered by execute_transform_action's unit behaviour:
    // carried_remove_one + carried_add + wielded follow.)
    assert!(world.carried_remove_one(off));
    world.carried_add(on);
    world.set_wielded(Some(on));
    let emitters = world.emitters_wire(&reg);
    let cones: Vec<_> = emitters.iter().filter(|e| e.kind == 2).collect();
    assert_eq!(cones.len(), 1, "lit flashlight declares one cone");
    assert_eq!(cones[0].half_angle_deg, 40.0);
    assert_eq!(cones[0].range, 12.0);
    // Cone axis follows player_dir (default east).
    let dir = cones[0].dir.as_ref().unwrap();
    assert!(dir.x > 0.9, "beam east: {dir:?}");
}

#[test]
fn emitter_colours_per_id() {
    // Tier 1 (Joey 2026-12-28): per-id emitter colours so
    // code-3 source voxels recolour to the depicted source
    // colour, not warm white. Colours are ASSISTANT
    // DEFAULTS awaiting Joey's ratification; keep in sync
    // with fork voxel_real_adapter.cpp RealAdapter::emitters.
    let (reg, mut world) = build("street_block");
    let console = reg.id_of(Kind::Furniture, "f_console");
    assert!(console != 0 && world.set_furniture([4, 4, 0], console));
    let exodii = reg.id_of(Kind::Furniture, "f_exodii_lamp");
    assert!(exodii != 0 && world.set_furniture([5, 4, 0], exodii));
    let tendril = reg.id_of(Kind::Furniture, "f_alien_tendril");
    assert!(tendril != 0 && world.set_furniture([6, 4, 0], tendril));
    let ichor = reg.id_of(Kind::Terrain, "t_nm_ichor_sh");
    assert!(ichor != 0 && world.set_terrain([7, 4, 0], ichor));
    // Overhead-light floor: deepened warm panel
    // (ground-stamping quality loop 2026-12-28).
    let olight = reg.id_of(Kind::Terrain, "t_floor_olight");
    assert!(olight != 0 && world.set_terrain([8, 4, 0], olight));
    let emitters = world.emitters_wire(&reg);
    let colour_at = |tile: [i32; 3]| {
        let e = at_tile(&emitters, tile);
        assert_eq!(e.len(), 1, "one emitter at {tile:?}");
        [e[0].color_r, e[0].color_g, e[0].color_b]
    };
    assert_eq!(colour_at([4, 4, 0]), [0.10, 0.85, 0.25], "console green");
    assert_eq!(colour_at([5, 4, 0]), [0.12, 0.40, 0.18], "exodii greenish");
    assert_eq!(colour_at([6, 4, 0]), [0.04, 0.09, 0.32], "tendril blue");
    assert_eq!(colour_at([7, 4, 0]), [0.30, 0.25, 0.04], "ichor yellow");
    assert_eq!(colour_at([8, 4, 0]), [0.38, 0.32, 0.22], "olight warm panel");
}

#[test]
fn emitter_heights_per_source_type() {
    // Joey 2026-12-26: light must originate where the source
    // physically is. Seated game-z fraction per source type.
    let (reg, mut world) = build("street_block");
    let lava = reg.id_of(Kind::Terrain, "t_lava");
    assert!(lava != 0 && world.set_terrain([4, 4, 0], lava));
    let fire = reg.id_of(Kind::Field, "fd_fire");
    assert!(fire != 0 && world.set_field([5, 4, 0], fire, 1));
    let lamp = reg.id_of(Kind::Furniture, "f_exodii_lamp");
    assert!(lamp != 0 && world.set_furniture([6, 4, 0], lamp));
    let emitters = world.emitters_wire(&reg);
    let z_at = |tile: [i32; 3]| {
        at_tile(&emitters, tile)[0].pos.as_ref().unwrap().z
    };
    assert!((z_at([12, 9, 0]) - 0.85).abs() < 1e-6, "scene street light head");
    assert!((z_at([4, 4, 0]) - 0.15).abs() < 1e-6, "lava ground");
    assert!((z_at([5, 4, 0]) - 0.4).abs() < 1e-6, "fire low");
    assert!((z_at([6, 4, 0]) - 0.7).abs() < 1e-6, "furniture lamp head");
}
