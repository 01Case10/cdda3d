//! Willow gate (2026-11-30): `t_tree_willow` and
//! `t_tree_willow_harvested` have NO entry in UltiCa (or
//! in this fixture tileset). Run through the real
//! pipeline (`run`, v2, both ids as extra_ids, no
//! looks_like), they must materialize as real
//! sprite-independent materials with Standing models
//! that have willow curtain properties — pendant foliage
//! reaching low near the perimeter, a central trunk, and
//! bounded occupancy (not the solid column/blob the
//! missing path used to leave behind).
//!
//! Failing-first: on the pre-fix code both ids resolve
//! "missing" (placeholder checker, no model entry), so
//! every assertion below fails.

use std::path::{Path, PathBuf};
use voxelizer::*;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture")
}

fn tmpdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vox_willow_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Decoded {
    size: [u32; 3],
    palette: Vec<[u8; 3]>,
    voxels: Vec<u16>,
}

impl Decoded {
    fn get(&self, x: u32, y: u32, z: u32) -> Option<[u8; 3]> {
        let [w, _h, d] = self.size;
        let i = ((y * d + z) * w + x) as usize;
        let idx = self.voxels[i];
        if idx == u16::MAX {
            None
        } else {
            Some(self.palette[idx as usize])
        }
    }
    fn solid(&self) -> usize {
        self.voxels.iter().filter(|&&v| v != u16::MAX).count()
    }
}

fn is_foliage(c: [u8; 3]) -> bool {
    (c[1] as i32) > (c[0] as i32) && (c[1] as i32) >= (c[2] as i32)
}
fn is_bark(c: [u8; 3]) -> bool {
    (c[0] as i32) > (c[1] as i32) && (c[1] as i32) >= (c[2] as i32) && c[0] < 175
}
fn is_pale_bark(c: [u8; 3]) -> bool {
    c[0] >= 150 && (c[0] as i32) > (c[1] as i32) && (c[1] as i32) >= (c[2] as i32)
}

fn run_willow() -> (serde_json::Value, Vec<MaterialOut>) {
    let ts = tileset::load_decomposed(&fixture_dir()).expect("fixture loads");
    assert!(
        !ts.entries.contains_key("t_tree_willow"),
        "fixture must have no willow entry (the UltiCa condition)"
    );
    assert!(!ts.entries.contains_key("t_tree_willow_harvested"));
    let cfg = VoxelizerConfig {
        season: "spring".into(),
        tile_size: 32,
        extra_ids: vec!["t_tree_willow".into(), "t_tree_willow_harvested".into()],
        emit_v2: true,
        ..Default::default()
    };
    let out = tmpdir("run");
    let report = run(&ts, &cfg, &out).expect("voxelizer run");
    assert!(
        report.missing.iter().all(|(id, _)| !id.contains("willow")),
        "willows must not be reported missing: {:?}",
        report.missing
    );
    let v2: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("materials.json")).unwrap())
            .unwrap();
    let mats: Vec<MaterialOut> =
        serde_json::from_value(v2["materials"].clone()).unwrap();
    (v2, mats)
}

fn model_for(v2: &serde_json::Value, mats: &[MaterialOut], id: &str) -> (Decoded, String) {
    let mat = mats.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("material {id}"));
    let models = v2["models"].as_array().expect("v2 models table");
    let entry = models
        .iter()
        .find(|e| e["material_index"].as_u64() == Some(mat.material_index as u64))
        .unwrap_or_else(|| panic!("model entry for {id}"));
    let kind = entry["kind"].as_str().unwrap_or("").to_string();
    let size: [u32; 3] = serde_json::from_value(entry["size"].clone()).unwrap();
    let palette: Vec<[u8; 3]> = serde_json::from_value(entry["palette"].clone()).unwrap();
    let hex = entry["voxels"].as_str().unwrap();
    assert_eq!(hex.len(), (size[0] * size[1] * size[2]) as usize * 4);
    let voxels: Vec<u16> = (0..hex.len() / 4)
        .map(|i| u16::from_str_radix(&hex[i * 4..i * 4 + 4], 16).unwrap())
        .collect();
    (Decoded { size, palette, voxels }, kind)
}

fn assert_curtain(m: &Decoded, id: &str) {
    let [w, h, d] = m.size;
    assert_eq!((w, d), (32, 32), "{id}: footprint must be the tile grid");
    assert!((60..=84).contains(&h), "{id}: height {h} in the tree scale class");
    // Not a solid block/column: occupancy bounded.
    let total = (w * h * d) as usize;
    let frac = m.solid() as f32 / total as f32;
    assert!(frac > 0.02 && frac < 0.25, "{id}: occupancy {frac:.3} (solid blob = failure)");
    // Curtain: foliage cells at LOW heights near the
    // PERIMETER (strands hanging most of the way down).
    let mut low_perim = 0usize;
    // Trunk: bark cells low and central.
    let mut trunk = 0usize;
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                let Some(c) = m.get(x, y, z) else { continue };
                let r = (((x as i32 - 16).pow(2) + (z as i32 - 16).pow(2)) as f32).sqrt();
                if y <= 18 && r >= 9.0 && is_foliage(c) {
                    low_perim += 1;
                }
                if y < 10 && r <= 3.5 && is_bark(c) {
                    trunk += 1;
                }
            }
        }
    }
    assert!(low_perim >= 40, "{id}: only {low_perim} low perimeter foliage cells — no curtain");
    assert!(trunk >= 50, "{id}: only {trunk} low central bark cells — no trunk");
    // Airy: at curtain heights the perimeter ring must
    // have gaps (a solid cone/cylinder fails this).
    let mut ring_filled = 0usize;
    let mut ring_total = 0usize;
    for z in 0..d {
        for x in 0..w {
            let r = (((x as i32 - 16).pow(2) + (z as i32 - 16).pow(2)) as f32).sqrt();
            if (11.0..=14.0).contains(&r) {
                ring_total += 1;
                if m.get(x, 30, z).is_some() {
                    ring_filled += 1;
                }
            }
        }
    }
    assert!(ring_total > 0);
    let ring_frac = ring_filled as f32 / ring_total as f32;
    assert!(ring_frac < 0.85, "{id}: mid-height perimeter ring {ring_frac:.2} filled — solid shell, not a curtain");
}

#[test]
fn willow_missing_path_builds_curtain_model() {
    let (v2, mats) = run_willow();
    for id in ["t_tree_willow", "t_tree_willow_harvested"] {
        let mat = mats.iter().find(|m| m.id == id).unwrap();
        assert_eq!(mat.resolution, "sprite_independent", "{id} resolution");
        let (model, kind) = model_for(&v2, &mats, id);
        assert_eq!(kind, "standing", "{id} kind");
        assert_curtain(&model, id);
    }
    // Harvested variant: same curtain, but its palette
    // carries the paler stripped-bark colours and the
    // model differs from the unharvested one.
    let (willow, _) = model_for(&v2, &mats, "t_tree_willow");
    let (harv, _) = model_for(&v2, &mats, "t_tree_willow_harvested");
    assert!(
        harv.palette.iter().any(|&c| is_pale_bark(c)),
        "harvested palette must carry stripped pale bark: {:?}",
        harv.palette
    );
    assert_ne!(willow.voxels, harv.voxels, "harvested must differ from willow");
    // And the unharvested willow keeps its foliage curtain
    // (the harvested assertion above must not be able to
    // pass on a leafless build — assert_curtain already
    // ran on the harvested model too).
}

#[test]
fn willow_builder_direct_curtain_properties() {
    for harvested in [false, true] {
        let m = weeping_willow_model(harvested);
        assert_eq!(m.size, [32, 76, 32]);
        let frac = m.solid_count() as f32 / (32 * 76 * 32) as f32;
        assert!(frac > 0.02 && frac < 0.25, "occupancy {frac:.3}");
        // Deterministic: rebuilding gives the same model.
        assert_eq!(m, weeping_willow_model(harvested));
    }
    assert_ne!(weeping_willow_model(false), weeping_willow_model(true));
    // Registry serves exactly the two ids.
    assert!(sprite_independent_terrain("t_tree_willow").is_some());
    assert!(sprite_independent_terrain("t_tree_willow_harvested").is_some());
    assert!(sprite_independent_terrain("t_tree").is_none());
    assert!(sprite_independent_terrain("t_totally_unknown").is_none());
}
