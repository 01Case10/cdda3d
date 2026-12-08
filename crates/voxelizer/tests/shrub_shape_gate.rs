//! Shrub shape gate (2026-12-08, Joey's sign-off rejection:
//! "a large rectangle with a shrub on top not a shrub").
//!
//! The seated `t_shrub` model was a solid elliptical can:
//! full-width discs stacked from y2 to y29, taper only at the
//! very top, leafy only on the top surface, dark striped
//! sides. A shrub sprite is a top-down leafy mound; the model
//! must read as one from every side:
//! - height fits the SHORT flag (<= 32 fine cells),
//! - footprint inset from the tile edges (adjacent shrubs
//!   must not fuse into a wall),
//! - rounded profile: bottom and top layers well under the
//!   max width, max width not sustained over most of the
//!   height (no can),
//! - side shell predominantly foliage-coloured (leafy all
//!   around, not dark stripes with a green lid).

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

/// Mirror of props::looks_like_foliage (private there).
fn looks_like_foliage(px: image::Rgba<u8>) -> bool {
    if px[3] < 128 {
        return false;
    }
    let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
    (g > r && g >= b)
        || (r - b > 40 && r >= 2 * g)
        || (g - b > 55 && r - b > 60)
        || (r > 150 && b > g && r - b > 30)
}

#[test]
fn shrub_models_are_rounded_leafy_mounds() {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let mut violations: Vec<String> = Vec::new();
    for id in [
        "t_shrub",
        "t_underbrush",
        "t_shrub_blueberry",
        "t_shrub_blackberry",
    ] {
        let entry = ts
            .entries
            .get(id)
            .unwrap_or_else(|| panic!("tileset has {id}"));
        let sprite = terrain_fg_image(&ts, entry)
            .or_else(|| composite_entry(&ts, entry))
            .unwrap_or_else(|| panic!("{id}: sprite"));
        let (m, _kind, _surface) =
            props::terrain_model_for(id, &sprite, None).unwrap_or_else(|| panic!("{id}: model"));
        let (w, h, d) = (m.size[0], m.size[1], m.size[2]);
        // Per-layer x-span width and occupied extent.
        let mut widths: Vec<i32> = Vec::new();
        let (mut min_x, mut max_x, mut min_z, mut max_z) = (i32::MAX, -1, i32::MAX, -1);
        let mut top_y = -1i32;
        for y in 0..h {
            let (mut x0, mut x1) = (i32::MAX, -1i32);
            for z in 0..d {
                for x in 0..w {
                    if m.get(x, y, z).is_some() {
                        x0 = x0.min(x as i32);
                        x1 = x1.max(x as i32);
                        min_x = min_x.min(x as i32);
                        max_x = max_x.max(x as i32);
                        min_z = min_z.min(z as i32);
                        max_z = max_z.max(z as i32);
                        top_y = top_y.max(y as i32);
                    }
                }
            }
            widths.push(if x1 >= 0 { x1 - x0 + 1 } else { 0 });
        }
        let max_w = *widths.iter().max().unwrap_or(&0);
        let bottom_w = widths
            .first()
            .copied()
            .unwrap_or(0)
            .max(widths.get(1).copied().unwrap_or(0));
        let top_w = if top_y >= 0 {
            widths[top_y as usize]
        } else {
            0
        };
        let wide_layers = widths
            .iter()
            .filter(|&&lw| lw as f32 >= 0.9 * max_w as f32)
            .count();
        // Side shell: solid cells with a horizontal empty
        // neighbour; foliage share of their colours.
        let (mut shell, mut shell_leafy) = (0usize, 0usize);
        for y in 0..h {
            for z in 0..d {
                for x in 0..w {
                    let Some(c) = m.get(x, y, z) else { continue };
                    let exposed = (x == 0 || m.get(x - 1, y, z).is_none())
                        || (x + 1 >= w || m.get(x + 1, y, z).is_none())
                        || (z == 0 || m.get(x, y, z - 1).is_none())
                        || (z + 1 >= d || m.get(x, y, z + 1).is_none());
                    if exposed {
                        shell += 1;
                        if looks_like_foliage(c) {
                            shell_leafy += 1;
                        }
                    }
                }
            }
        }
        let leafy_frac = if shell > 0 {
            shell_leafy as f32 / shell as f32
        } else {
            0.0
        };
        eprintln!(
            "{id}: size {:?} widths {widths:?} footprint x {min_x}..{max_x} z {min_z}..{max_z} \
             bottom {bottom_w} top {top_w} max {max_w} wide_layers {wide_layers}/{h} \
             side-shell leafy {shell_leafy}/{shell} = {leafy_frac:.2}",
            m.size
        );
        if h > 32 {
            violations.push(format!("{id}: height {h} > 32 (SHORT flag)"));
        }
        if min_x < 2 || max_x > 29 || min_z < 2 || max_z > 29 {
            violations.push(format!(
                "{id}: footprint x {min_x}..{max_x} z {min_z}..{max_z} not inset from tile edges"
            ));
        }
        if bottom_w as f32 > 0.82 * max_w as f32 {
            violations.push(format!(
                "{id}: bottom width {bottom_w} is {:.2} of max {max_w} (can base)",
                bottom_w as f32 / max_w as f32
            ));
        }
        if top_w as f32 > 0.70 * max_w as f32 {
            violations.push(format!(
                "{id}: top width {top_w} is {:.2} of max {max_w} (flat lid)",
                top_w as f32 / max_w as f32
            ));
        }
        if wide_layers as f32 > 0.40 * h as f32 {
            violations.push(format!(
                "{id}: {wide_layers}/{h} layers at >=90% max width (can profile)"
            ));
        }
        if leafy_frac < 0.72 {
            violations.push(format!(
                "{id}: side shell only {leafy_frac:.2} foliage-coloured (dark sides)"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "shrub shape violations:\n{}",
        violations.join("\n")
    );
}
