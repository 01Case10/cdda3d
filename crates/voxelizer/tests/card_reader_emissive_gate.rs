//! Card-reader true emissive (Joey 2026-12-25: B medium
//! window glow + true emissive lane). Failing-first:
//! pre-fix there is no emissive tagging at all.
//!
//! - Reader models carry per-voxel emissive codes: window
//!   (1) on badge-window background voxels, slot (2) on the
//!   red slot-light voxels, emblem voxels protected (0).
//! - Broken reader: no emissive anywhere (semantically
//!   wrong to glow). Artisans: slot only (blank window
//!   glowing grey is worse). Intercom: out of scope, none.
//! - Surface records Emissive for glowing readers only.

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

fn model(id: &str) -> (props::PropModel, Option<props::TerrainSurface>) {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts.entries.get(id).unwrap_or_else(|| panic!("tileset has {id}"));
    let sprite = terrain_fg_image(&ts, entry)
        .or_else(|| composite_entry(&ts, entry))
        .expect("sprite");
    let underlay = if id.starts_with("t_card_") {
        entry
            .bg
            .as_ref()
            .and_then(|r| load_sprite_image(&ts, entry, r))
    } else {
        None
    };
    let (m, kind, surface) =
        props::terrain_model_for(id, &sprite, underlay.as_ref()).expect("terrain model");
    assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: kind");
    (m, surface)
}

fn counts(m: &props::PropModel) -> (usize, usize) {
    (
        m.emissive.iter().filter(|&&e| e == 1).count(),
        m.emissive.iter().filter(|&&e| e == 2).count(),
    )
}

#[test]
fn readers_glow_window_and_slot_emblem_protected() {
    for id in [
        "t_card_science_medical_red",
        "t_card_science",
        "t_card_science_security_black",
        "t_card_science_mutagen_cyan",
        "t_card_military",
        "t_card_robofac",
    ] {
        let (m, surface) = model(id);
        assert_eq!(
            surface,
            Some(props::TerrainSurface::Emissive),
            "{id}: surface"
        );
        let (window, slot) = counts(&m);
        assert!(window > 50, "{id}: window emissive voxels {window} slot {slot} size {:?}", m.size);
        assert!(slot > 0, "{id}: slot emissive voxels {slot}");
        // Emblem protection: not every front-face voxel in
        // the window region glows (emblem voxels stay 0), and
        // emissive never appears off the front face (z=9) or
        // on the identity back.
        let [w, h, d] = m.size;
        let mut front_window_plain = 0usize;
        for y in 0..h {
            for z in 0..d {
                for x in 0..w {
                    let e = m.emissive_at(x, y, z);
                    if e != 0 {
                        assert_eq!(z, 9, "{id}: emissive off front face at {x},{y},{z}");
                    }
                    if z == 9 && (10..29).contains(&x) && (26..44).contains(&y) && e == 0 {
                        front_window_plain += 1;
                    }
                }
            }
        }
        assert!(
            front_window_plain > 0,
            "{id}: emblem/housing voxels in window region must stay non-emissive"
        );
    }
}

#[test]
fn broken_artisans_intercom_scope() {
    let (m, surface) = model("t_card_reader_broken");
    assert_eq!(counts(&m), (0, 0), "broken reader must not glow");
    assert_eq!(surface, None, "broken reader surface");

    let (m, surface) = model("t_card_artisans");
    let (window, slot) = counts(&m);
    assert_eq!(window, 0, "artisans blank window must not glow");
    assert!(slot > 0, "artisans slot light glows");
    assert_eq!(surface, Some(props::TerrainSurface::Emissive));

    let (m, surface) = model("t_intercom");
    assert_eq!(counts(&m), (0, 0), "intercom out of scope");
    assert_eq!(surface, None, "intercom surface");
}
