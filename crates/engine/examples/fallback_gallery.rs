//! Fallback-asset gallery (ASCII-fallback programme, plan
//! 2026-12-01): stamp generated models from the generated
//! asset set (`assets/ultica_run1_generated`) into the sample
//! scene, one per capture, and render each from 4 diagonal
//! angles for the QA inspection step (the plan's two-pass
//! rule: inspect for quality + readability BEFORE the sheet
//! is presented for sign-off).
//!
//! Usage: `cargo run -p engine --example fallback_gallery -- [id ...]`
//! Default ids: the batch-1 chairs. PNGs land in
//! `target/fallback_gallery/<id>_yaw<deg>.png`; montage them
//! into the review sheet externally.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::frame::PropScene;
use engine::materials::MaterialTable;
use engine::snapshot_world::FurniturePlacement;

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let assets = root.join("assets/ultica_run1_generated");
    let table = MaterialTable::load(&assets).expect("generated table loads");

    let mut ids: Vec<String> = std::env::args().skip(1).collect();
    if ids.is_empty() {
        ids = vec!["f_barber_chair".into(), "f_exam_chair".into()];
    }
    let out_dir = root.join("target/fallback_gallery");
    std::fs::create_dir_all(&out_dir).unwrap();

    // One grass slot per chair, clear of the sample house
    // (house footprint x 2..=11, y 2..=10) and of the pond
    // (the pond covers the yard's east side around x 16..22,
    // y 12..18 — the first sheet's exam chair stood in it).
    let slots = [(14, 14), (10, 16), (14, 20), (6, 16)];
    for (i, id) in ids.iter().enumerate() {
        let mat = table
            .get(id)
            .unwrap_or_else(|| panic!("{id} in the generated table"));
        let model = mat
            .model
            .clone()
            .unwrap_or_else(|| panic!("{id} carries a model"));
        let (sx, sy) = slots[i % slots.len()];
        let props = PropScene {
            models: vec![(1000, model)],
            placements: vec![FurniturePlacement {
                x: sx,
                y: sy,
                level: 0,
                furn_id: 1000,
                quarter_turns: 0,
            }],
        };
        for yaw in [45.0, 135.0, 225.0, 315.0] {
            let out = out_dir.join(format!("{id}_yaw{}.png", yaw as u32));
            let args = CaptureArgs {
                snapshot: "sample-scene".to_string(),
                textures: Some(assets.clone()),
                renderer: RendererKind::Rt,
                props: Some(props.clone()),
                camera_target: (sx as f32 + 0.5, sy as f32 + 0.5),
                yaw_deg: yaw,
                pitch_deg: 32.0,
                distance: 3.4,
                size: (768, 768),
                out: out.clone(),
                ..Default::default()
            };
            match run_capture(&args) {
                Ok(o) => println!(
                    "wrote {} ({} quads, {} colors)",
                    o.out.display(),
                    o.quads,
                    o.distinct_colors
                ),
                Err(e) => {
                    eprintln!("capture failed for {id} yaw {yaw}: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}
