//! B10 (terrain fine programme, 2026-12-24): 27 ground ids
//! (FLAT/ROAD/LIQUID in game data) carried Standing models
//! because `terrain_model_for` routes by id substring and its
//! ground family list missed concrete/thconc/elevator/zebra/
//! mud/ramps/... Failing-first: every B10 id must classify
//! Ground; controls pin that true standing objects, walls,
//! fences and clay mounds (B6) do not move.

use image::{Rgba, RgbaImage};
use voxelizer::props::{terrain_model_for, TerrainModelKind};

fn sprite() -> RgbaImage {
    RgbaImage::from_pixel(32, 32, Rgba([120, 120, 120, 255]))
}

fn kind(id: &str) -> TerrainModelKind {
    terrain_model_for(id, &sprite(), None)
        .unwrap_or_else(|| panic!("{id}: model"))
        .1
}

#[test]
fn b10_ground_ids_classify_ground() {
    for id in [
        "t_concrete",
        "t_thconc_r",
        "t_elevator",
        "t_ramp_down_low",
        "t_ramp_up_high",
        "t_thconc_y",
        "t_zebra",
        "t_ramp_down_high",
        "t_ramp_up_low",
        "t_mud",
        "t_rubber_mulch",
        "t_utility_light",
        "t_bullettrailer_brownfloor",
        "t_m_frame",
        "t_woodchips",
        "t_concrete_dock_deep_pile",
        "t_lake_bed",
        "t_concrete_ramp_down_high",
        "t_concrete_ramp_down_low",
        "t_concrete_ramp_up_high",
        "t_concrete_ramp_up_low",
        "t_mud_underground",
        "t_riverbridge_dp",
        "t_pontoon_dp",
        "t_thconc_warning",
        "t_thconc_y_olight",
        "t_clay_underground",
    ] {
        assert_eq!(kind(id), TerrainModelKind::Ground, "{id}: kind");
    }
}

#[test]
fn b10_same_class_family_ids_classify_ground() {
    // Season variants / sibling floors / liquid lake-bed
    // concrete: same
    // class as the 27, routed by the same family tokens.
    for id in [
        "t_concrete_season_winter",
        "t_zebra_season_winter",
        "t_woodchips_season_winter",
        "t_clay_season_winter",
        "t_bullettrailer_nw_brownfloor",
        "t_lake_bed_concrete",
        "t_metal_pontoon_dp",
    ] {
        assert_eq!(kind(id), TerrainModelKind::Ground, "{id}: kind");
    }
}

#[test]
fn b10_controls_do_not_move() {
    // True standing object, wall, door frame, elevator panel:
    // unchanged.
    for id in [
        "t_elevator_control",
        "t_concrete_wall",
        "t_door_frame",
        "t_window_frame",
        "t_machinery_light",
        "t_stairs_up",
        // B11 (2026-12-26): railroad ramps left the B10
        // ground class for shaped Standing wedges seated
        // by allowlist (b11_singles_gate pins the shape).
        "t_railroad_ramp_up_low",
        "t_railroad_ramp_down_high",
    ] {
        assert_eq!(kind(id), TerrainModelKind::Standing, "{id}: kind");
    }
    // Fence family still composes as fence.
    assert_eq!(kind("t_concrete_railing"), TerrainModelKind::Fence);
    // Clay mounds are B6 organic objects, not B10 ground:
    // the clay_ prefix must not sweep claymound.
    assert_eq!(kind("t_claymound"), TerrainModelKind::Standing);
    assert_eq!(kind("t_claymound_underground"), TerrainModelKind::Standing);
}
