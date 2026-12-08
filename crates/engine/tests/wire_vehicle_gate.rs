//! Wire vehicle gate (Lane V, 2026-11-30): a live (wire-fed)
//! world seats its vehicles — `WireScene::from_wire` derives
//! a `VehicleScene` from the snapshot's vehicle list, so the
//! street_block car renders in the live window instead of
//! being invisible while the sim drives it (the finding that
//! opened this lane). Plus Joey's roof rule: **when the
//! player is in a car, that car's roof is cut away; when
//! they exit, the roof is shown** — derived client-side
//! (D3=A) from the player entity's tile being inside the
//! vehicle's footprint, exact under the sim's boarding rules.
//!
//! All proofs go through the real seating path
//! (`WireScene::from_wire` over a real sim snapshot of
//! street_block, whose driveable car — id 1, origin (20,16),
//! face 90 — parks on the road strip with footprint
//! x 19..=21, y 15..=17 and its seat + roof at (20, 16)) —
//! never a hand-seated fixture scene (the round-1 lesson).
//! Snapshot variants (player moved onto the seat, the car
//! displaced, a second car cloned in) mutate the REAL
//! snapshot's wire data before the same derivation runs.
//!
//! Failing-first: on the pre-fix tree `WireScene` has no
//! `vehicles` field at all, so this file does not compile —
//! that is its failing-first form, verified before the fix.
//!
//! The textured half needs the machine-local model table
//! (`assets/*` is gitignored); without it those assertions
//! loud-skip and the flat/derivation halves still run —
//! vehicle derivation needs only the defs, unlike props and
//! trees, whose models live in the table.

use std::path::PathBuf;

use engine::scene_prep::{prepare_raster_wire, stamp_vehicles, stamp_vehicles_mapped, vehicle_materials};
use engine::wire::{palette_resolver, WireScene, SEATED_PLAYER_LIFT};
use mesher::VoxelSampler as _;
use proto::{SnapshotT, TileDefsT};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}
fn ultica_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}
fn have_table() -> bool {
    ultica_dir().join("materials.json").exists()
}

fn street_block() -> (TileDefsT, SnapshotT) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("street_block")).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    (reg.tiledefs().clone(), snap)
}

fn seat(snap: &SnapshotT, defs: &TileDefsT) -> WireScene {
    WireScene::from_wire(defs, snap, &palette_resolver(defs), None)
}

/// The snapshot with the player entity moved to `pos`
/// (everything else identical).
fn with_player_at(mut snap: SnapshotT, pos: [i32; 3]) -> SnapshotT {
    let entities = snap.entities.as_mut().expect("snapshot has entities");
    let player = entities
        .iter_mut()
        .find(|e| matches!(e.sprite_id.as_deref(), Some("player_male") | Some("player_female")))
        .expect("snapshot has a player entity");
    let p = player.pos.as_mut().expect("player has a pos");
    p.x = pos[0];
    p.y = pos[1];
    p.z = pos[2];
    snap
}

/// The cutaway-filtered wire map with the scene's vehicles
/// stamped flat — the seating surface the assertions read.
fn stamped_flat(wire: &WireScene) -> mesher::chunk::ChunkMap {
    let visible: Vec<i32> = (-10..=0).collect();
    let mut filtered = engine::world::filtered_map(&wire.map, wire.min_game_z, &visible);
    let vehicles = wire.vehicles.as_ref().expect("vehicles seated");
    stamp_vehicles(&mut filtered, vehicles);
    filtered
}

const SEAT_TILE: [i32; 3] = [20, 16, 0];
/// Every tile the street_block car occupies (scene census).
const CAR_TILES: [(i32, i32); 9] = [
    (19, 15), (20, 15), (21, 15),
    (19, 16), (20, 16), (21, 16),
    (19, 17), (20, 17), (21, 17),
];

#[test]
fn seated_street_block_car_derives_with_vpart_names() {
    let (defs, snap) = street_block();
    let wire = seat(&snap, &defs);
    let vehicles = wire
        .vehicles
        .as_ref()
        .expect("from_wire seats the snapshot's vehicles (Lane V)");
    assert_eq!(vehicles.models.len(), 1, "street_block has one vehicle");
    let car = &vehicles.models[0];
    assert_eq!(car.name, "car");
    assert_eq!(car.parts.len(), 15, "the scene car's exported part count");
    // vpart names come from the TileDefs VehiclePart entries,
    // so the textured path can resolve vp_<name> materials.
    let names: Vec<&String> = vehicles.vpart_names.values().collect();
    for want in ["wheel", "frame", "seat", "door", "trunk", "roof", "controls"] {
        assert!(
            names.iter().any(|n| n.as_str() == want),
            "vpart_names carries {want} (got {names:?})"
        );
    }
    // Every part tile stamps body blocks (bz 0 and 1 of the
    // car's level); the seat tile also stamps its roof (bz 2).
    let map = stamped_flat(&wire);
    for (x, y) in CAR_TILES {
        for bz in 0..2 {
            assert_eq!(
                map.block_at(x, y, bz).id,
                vehicles::VEHICLE_BLOCK_ID,
                "car body block at ({x}, {y}, bz{bz})"
            );
        }
    }
    // Behavioural: meshing the wire world WITH its vehicle
    // scene produces more geometry than the same world from
    // a vehicle-less snapshot.
    let mut bare_snap = snap.clone();
    bare_snap.vehicles = None;
    let bare = seat(&bare_snap, &defs);
    assert!(bare.vehicles.is_none(), "no vehicles in, no scene out");
    let visible: Vec<i32> = (-10..=0).collect();
    let (_m, stats_car, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, None).expect("car prep");
    let (_m, stats_bare, _) =
        prepare_raster_wire(&visible, &bare, None, None, None, None).expect("bare prep");
    assert!(
        stats_car.quads > stats_bare.quads,
        "seating the car adds geometry: {} quads vs bare {}",
        stats_car.quads,
        stats_bare.quads
    );
}

#[test]
fn textured_stamp_uses_vpart_material_ids_not_the_flat_id() {
    if !have_table() {
        eprintln!("SKIP wire vehicle textured half: model table absent (assets/ultica_run1)");
        return;
    }
    let (defs, snap) = street_block();
    let wire = seat(&snap, &defs);
    let vehicles = wire.vehicles.as_ref().expect("vehicles seated");
    let table = engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let mats = vehicle_materials(vehicles, &table);
    assert!(
        !mats.is_empty(),
        "the car's vparts resolve to voxelizer materials (vp_* sprites)"
    );
    let visible: Vec<i32> = (-10..=0).collect();
    let mut filtered = engine::world::filtered_map(&wire.map, wire.min_game_z, &visible);
    stamp_vehicles_mapped(&mut filtered, vehicles, Some(&mats));
    // Every tile stamps with its DISPLAYED part's material
    // allocation (the last body part in export order — the
    // stamper's rule). Exactly one part does not resolve:
    // `engine_inline4` has no Ultica sprite (the tileset's
    // engines are vp_engine_v6/v8/...), so its tile (20, 17)
    // takes the documented flat fallback — the pre-existing
    // vehicle_materials contract, not a seating failure.
    let car = &vehicles.models[0];
    let mut flat_tiles = 0;
    for (x, y) in CAR_TILES {
        let displayed = car
            .parts
            .iter()
            .filter(|p| !p.roof && p.abs_pos == [x, y, 0])
            .last()
            .expect("every car tile has a body part");
        let want = mats.block_for(displayed);
        let id = filtered.block_at(x, y, 0).id;
        assert_eq!(
            id, want,
            "car body at ({x}, {y}) stamps with its displayed part's material id"
        );
        if id == vehicles::VEHICLE_BLOCK_ID {
            flat_tiles += 1;
        } else {
            assert!(
                mats.id_map.contains_key(&id),
                "car body id {id} at ({x}, {y}) is an allocated vehicle material"
            );
        }
    }
    assert_eq!(
        flat_tiles, 1,
        "only the engine_inline4 tile falls back flat (no Ultica sprite for it)"
    );
    let roof_id = filtered.block_at(SEAT_TILE[0], SEAT_TILE[1], 2).id;
    assert_ne!(roof_id, vehicles::VEHICLE_BLOCK_ID, "the roof stamps textured too");
    assert!(mats.id_map.contains_key(&roof_id), "roof id is a vehicle material");
}

#[test]
fn roof_shown_when_the_player_is_out() {
    let (defs, snap) = street_block();
    // The player spawns in the house at (5, 5) — out of the car.
    let wire = seat(&snap, &defs);
    let car = &wire.vehicles.as_ref().expect("vehicles seated").models[0];
    assert_eq!(
        car.roof_parts().count(),
        1,
        "the roof part is seated while the player is out"
    );
    let map = stamped_flat(&wire);
    assert_eq!(
        map.block_at(SEAT_TILE[0], SEAT_TILE[1], 2).id,
        vehicles::VEHICLE_BLOCK_ID,
        "the roof block sits over the seat tile"
    );
}

#[test]
fn roof_cut_when_the_player_is_in_and_only_for_that_car() {
    let (defs, snap) = street_block();
    // A second car, cloned from the first and shifted west
    // onto the grass (footprint x 9..=11, y 15..=17): its
    // roof must survive — only the player's car is cut.
    let mut snap2 = snap.clone();
    {
        let vehicles = snap2.vehicles.as_mut().expect("vehicles");
        let mut other = vehicles[0].clone();
        other.id = 2;
        for part in other.parts.as_mut().expect("parts") {
            if let Some(p) = part.abs_pos.as_mut() {
                p.x -= 10;
            }
        }
        vehicles.push(other);
    }
    let snap_in = with_player_at(snap2, SEAT_TILE);
    let wire = seat(&snap_in, &defs);
    let vehicles = wire.vehicles.as_ref().expect("vehicles seated");
    assert_eq!(vehicles.models.len(), 2, "both cars seat");
    let mine = &vehicles.models[0];
    assert_eq!(
        mine.roof_parts().count(),
        0,
        "the player's car's roof parts are dropped at scene build"
    );
    assert_eq!(
        mine.parts.len(),
        14,
        "every non-roof part of the player's car is still seated"
    );
    let other = &vehicles.models[1];
    assert_eq!(
        other.roof_parts().count(),
        1,
        "the other car keeps its roof"
    );
    let map = stamped_flat(&wire);
    // Seat tile: body present, roof block gone.
    for bz in 0..2 {
        assert_eq!(
            map.block_at(SEAT_TILE[0], SEAT_TILE[1], bz).id,
            vehicles::VEHICLE_BLOCK_ID,
            "seat body block bz{bz} remains"
        );
    }
    assert!(
        map.block_at(SEAT_TILE[0], SEAT_TILE[1], 2).is_air(),
        "no roof block over the seat while the player is in"
    );
    // The other car's roof block stands (its seat tile is
    // (10, 16) after the -10 shift).
    assert_eq!(
        map.block_at(10, 16, 2).id,
        vehicles::VEHICLE_BLOCK_ID,
        "the other car's roof block is present"
    );
}

#[test]
fn displaced_car_seats_at_the_new_origin_only() {
    let (defs, snap) = street_block();
    // The car displaced one tile east (as after a driving
    // flush): every part's abs_pos shifts +1 x.
    let mut snap_moved = snap.clone();
    for v in snap_moved.vehicles.as_mut().expect("vehicles") {
        for part in v.parts.as_mut().expect("parts") {
            if let Some(p) = part.abs_pos.as_mut() {
                p.x += 1;
            }
        }
    }
    let wire = seat(&snap_moved, &defs);
    let map = stamped_flat(&wire);
    // The old west column (x=19) is vacated: no vehicle
    // blocks remain there (bz 0 is the tiles' own grass
    // slab, which the car had stamped over).
    for y in 15..=17 {
        for bz in 0..3 {
            assert_ne!(
                map.block_at(19, y, bz).id,
                vehicles::VEHICLE_BLOCK_ID,
                "no car cells left at the old tile (19, {y}, bz{bz})"
            );
        }
        assert!(
            map.block_at(19, y, 1).is_air() && map.block_at(19, y, 2).is_air(),
            "the old tile (19, {y}) is back to its slab only"
        );
    }
    // ...and the new east column (x=22) is occupied.
    for y in 15..=17 {
        assert_eq!(
            map.block_at(22, y, 0).id,
            vehicles::VEHICLE_BLOCK_ID,
            "car body at the new tile (22, {y})"
        );
    }
}

#[test]
fn no_vehicle_snapshot_yields_no_scene_and_the_same_world() {
    let (defs, snap) = street_block();
    let mut bare_snap = snap.clone();
    bare_snap.vehicles = None;
    let bare = seat(&bare_snap, &defs);
    assert!(bare.vehicles.is_none(), "vehicles = None when the snapshot has none");
    // The world without the car is exactly the world the
    // pre-Lane-V build produced: same prepared geometry as a
    // second, independent build of the same snapshot.
    let bare2 = seat(&bare_snap, &defs);
    let visible: Vec<i32> = (-10..=0).collect();
    let (_m, a, _) = prepare_raster_wire(&visible, &bare, None, None, None, None).expect("prep a");
    let (_m, b, _) = prepare_raster_wire(&visible, &bare2, None, None, None, None).expect("prep b");
    assert_eq!(a.quads, b.quads, "vehicle-less prep is deterministic");
    // And the base map itself is untouched by the derivation:
    // a grass tile far from the car reads identically in the
    // car and no-car scenes.
    let with_car = seat(&snap, &defs);
    assert_eq!(
        with_car.map.block_at(0, 0, 0).id,
        bare.map.block_at(0, 0, 0).id,
        "the seated map's terrain is unchanged by vehicle derivation"
    );
}

/// The player entity of a seated wire scene.
fn player_entity(wire: &WireScene) -> &billboard::instance::FakeEntity {
    wire.entities
        .iter()
        .find(|e| matches!(e.sprite_id.as_str(), "player_male" | "player_female"))
        .expect("wire scene has a player entity")
}

#[test]
fn seated_player_billboard_is_lifted_so_head_and_torso_show() {
    let (defs, snap) = street_block();
    // Player in the seat: their billboard anchor is raised
    // by SEATED_PLAYER_LIFT above the on-foot anchor for the
    // same tile, so the sprite clears the car's body blocks.
    let in_car = seat(&with_player_at(snap.clone(), SEAT_TILE), &defs);
    let player = player_entity(&in_car);
    assert_eq!(player.pos, SEAT_TILE, "the entity stays on the seat tile");
    assert_eq!(
        player.lift, SEATED_PLAYER_LIFT,
        "the seated player's billboard is lifted"
    );
    // The drawn instance's anchor rises by exactly the lift
    // (needs the real atlas to compose the player sprite).
    if have_table() {
        let atlas = billboard::atlas::SpriteAtlas::load(&ultica_dir()).expect("atlas loads");
        let mut cache = billboard::composite::CompositeCache::new();
        let (comp, _missing) = cache.get_or_compose(
            &atlas,
            &player.sprite_id,
            &player.overlays,
            player.facing,
        );
        let eye = glam::Vec3::new(20.5, 3.0, -10.0);
        let lifted = billboard::instance::entity_instance(
            player,
            &comp,
            [0.0, 0.0, 1.0, 1.0],
            eye,
            0.0,
            billboard::instance::TILE_PIXEL_SIZE,
        );
        let mut on_foot = player.clone();
        on_foot.lift = 0.0;
        let plain = billboard::instance::entity_instance(
            &on_foot,
            &comp,
            [0.0, 0.0, 1.0, 1.0],
            eye,
            0.0,
            billboard::instance::TILE_PIXEL_SIZE,
        );
        assert!(
            (lifted.anchor.y - plain.anchor.y - SEATED_PLAYER_LIFT).abs() < 1e-6,
            "the instance anchor rises by exactly the lift ({} vs {})",
            lifted.anchor.y,
            plain.anchor.y
        );
    }
    // Any vehicle tile lifts, not just the seat: boarding is
    // standing on any BOARDABLE part.
    let on_door = seat(&with_player_at(snap, [19, 16, 0]), &defs);
    assert_eq!(
        player_entity(&on_door).lift,
        SEATED_PLAYER_LIFT,
        "a player on any part tile of the car is lifted"
    );
}

#[test]
fn player_on_foot_has_no_lift() {
    let (defs, snap) = street_block();
    // Default snapshot: the player spawns in the house, on
    // foot — no lift, and no other entity ever lifts.
    let wire = seat(&snap, &defs);
    assert!(
        wire.entities.iter().all(|e| e.lift == 0.0),
        "no entity is lifted while the player is on foot"
    );
}

#[test]
fn textured_wire_world_seats_fine_vehicle_models() {
    // Variant B (2026-12-08): the wire paths coarse-stamped
    // vehicles with per-vpart materials (blue vp_roof slab,
    // 3-block body) while only fixture/gallery paths seated
    // Stage-G fine models — so city cars never showed the
    // tuned composer. A textured wire prep must seat the
    // fine model: thousands of quads over the bare world,
    // where the coarse stamp adds only a few dozen.
    if !have_table() {
        eprintln!("SKIP wire fine vehicle: model table absent (assets/ultica_run1)");
        return;
    }
    let (defs, snap) = street_block();
    let wire = seat(&snap, &defs);
    let mut bare_snap = snap.clone();
    bare_snap.vehicles = None;
    let bare = seat(&bare_snap, &defs);
    let visible: Vec<i32> = (-10..=0).collect();
    let dir = ultica_dir();
    let (_m, stats_car, _) =
        prepare_raster_wire(&visible, &wire, None, None, Some(&dir), None).expect("car prep");
    let (_m, stats_bare, _) =
        prepare_raster_wire(&visible, &bare, None, None, Some(&dir), None).expect("bare prep");
    let delta = stats_car.quads as i64 - stats_bare.quads as i64;
    assert!(
        delta > 1000,
        "fine vehicle seating adds thousands of quads (delta {delta}, car {} vs bare {})",
        stats_car.quads,
        stats_bare.quads
    );
}
