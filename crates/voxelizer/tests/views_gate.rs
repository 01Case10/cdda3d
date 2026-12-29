//! Stage G.3 rework gate: view-faithful prop models (pipeline
//! §24). The sprite's VIEW decides the construction:
//!
//! * view pins are the ground truth (the heuristic alone gets
//!   every pinned case wrong — that is why the pins exist);
//! * f_standing_tank (EndOn): a horizontal cylinder — disc
//!   cross-section at every depth step, the sprite's cap region
//!   mapped verbatim onto the front disc, the hatch fitting on
//!   top at the front end, saddle stands at both ends;
//! * the bed chain (TopDown, framed): back plane 100% frame
//!   material (the headboard slab occludes the mattress), top
//!   face verbatim, headboard above the mattress; round 2: a
//!   real footboard panel at the foot end (full width, ground
//!   to ~mattress top) and gapless long side walls built from
//!   the silhouette perimeter, not color classification;
//! * f_slab (TopDown, terrace): column heights are a function
//!   of chamfer distance only (the sprite is NOT 90°-rotationally
//!   symmetric, so the ring-function assertion replaces the
//!   rotation invariant), top face verbatim;
//! * every builder byte-identical across two runs.

use image::{Rgba, RgbaImage};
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

fn load(sprite_id: &str) -> RgbaImage {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts
        .entries
        .get(sprite_id)
        .unwrap_or_else(|| panic!("tileset has {sprite_id}"));
    composite_entry(&ts, entry).expect("sprite composites")
}

fn structure(px: Rgba<u8>) -> bool {
    px[3] >= 8 && !(px[0] == 0 && px[1] == 0 && px[2] == 0 && px[3] < 254)
}

fn assert_same_model(a: &PropModel, b: &PropModel) {
    assert_eq!(a.size, b.size);
    assert_eq!(a.solid_count(), b.solid_count());
    let [w, h, d] = a.size;
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                assert_eq!(a.get(x, y, z), b.get(x, y, z), "cell {x},{y},{z}");
            }
        }
    }
}

/// Independent chamfer distance (BFS) over the sprite's
/// structure mask, for the terrace assertions.
fn chamfer(sprite: &RgbaImage) -> Vec<u32> {
    let (w, h) = (sprite.width(), sprite.height());
    let sil: Vec<bool> = sprite.pixels().map(|p| structure(*p)).collect();
    let idx = |x: u32, y: u32| (y * w + x) as usize;
    let mut dist = vec![0u32; (w * h) as usize];
    let mut q: std::collections::VecDeque<(u32, u32)> = Default::default();
    for y in 0..h {
        for x in 0..w {
            if !sil[idx(x, y)] {
                q.push_back((x, y));
            }
        }
    }
    while let Some((x, y)) = q.pop_front() {
        let d = dist[idx(x, y)];
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx >= w || ny >= h {
                continue;
            }
            let i = idx(nx, ny);
            if sil[i] && dist[i] == 0 {
                dist[i] = d + 1;
                q.push_back((nx, ny));
            }
        }
    }
    dist
}

#[test]
fn view_pins_are_the_ground_truth() {
    let tank = load("f_standing_tank");
    let bed = load("f_bed");
    let slab = load("f_slab");
    let counter = load("f_counter");
    // Pins.
    assert_eq!(view_for(Some("f_standing_tank"), &tank), SpriteView::EndOn);
    assert_eq!(view_for(Some("f_storage_tank"), &tank), SpriteView::EndOn);
    for id in ["f_bed", "f_bunkbed", "f_bunkbed_down", "f_triple_bunkbed"] {
        assert_eq!(view_for(Some(id), &bed), SpriteView::TopDown, "{id}");
    }
    assert_eq!(view_for(Some("f_slab"), &slab), SpriteView::TopDown);
    // Heuristic alone: the tank and the bed both segment with
    // shallow top regions, so it proposes Front for both — the
    // documented reason the pins exist.
    assert_eq!(view_for(None, &tank), SpriteView::Front);
    assert_eq!(view_for(None, &bed), SpriteView::Front);
    // Ordinary furniture stays Front, pinned or not.
    assert_eq!(view_for(Some("f_counter"), &counter), SpriteView::Front);
    assert_eq!(view_for(None, &counter), SpriteView::Front);
    // The router still serves the Front path.
    assert!(model_for("f_counter", &counter).is_some());
    assert!(model_for("f_table", &load("f_table")).is_some());
}

#[test]
fn tank_is_a_horizontal_cylinder() {
    let sprite = load("f_standing_tank");
    let fit = endon_tank_fit("f_standing_tank", &sprite).expect("tank fits");
    // Cap diameter = the silhouette width under the pipeline's
    // structure test (recomputed here): 30 for this sprite.
    let (mut ex0, mut ex1) = (sprite.width() - 1, 0u32);
    for (x, _y, px) in sprite.enumerate_pixels() {
        if structure(*px) {
            ex0 = ex0.min(x);
            ex1 = ex1.max(x);
        }
    }
    assert_eq!(fit.diameter, ex1 - ex0 + 1, "cap diameter = silhouette width");
    assert_eq!(fit.length, fit.diameter, "unpinned length = diameter");
    let m = model_for("f_standing_tank", &sprite).expect("tank model");
    assert_same_model(&m, &model_for("f_standing_tank", &sprite).unwrap());
    let (mw, mh, ml) = (m.size[0], m.size[1], m.size[2]);
    assert_eq!(ml, fit.length);
    assert_eq!(mh, fit.neck[3] + 1, "model height reaches the neck top");
    // Geometry recomputed from the fit: disc predicate, neck
    // box, saddle stands (fill below the disc's underside).
    let cy = fit.leg_h as f32 + (fit.diameter - 1) as f32 / 2.0;
    let r = fit.diameter as f32 / 2.0;
    let in_disc = |x: u32, y: u32| {
        let dx = x as f32 - fit.center_x;
        let dy = y as f32 - cy;
        dx * dx + dy * dy <= r * r
    };
    let disc_bottom = |x: u32| (0..mh).find(|&y| in_disc(x, y));
    // Strap bands (Stage H, Joey's 8a-A, 2026-11-23),
    // recomputed from the documented spec: bands at
    // {c-1, c} for c in {l/3, 2l/3}, never the cap plane;
    // a band cell is in the raised shell (r < dist <=
    // r+1.3, y >= leg_h) or in an anchor leg (the shell's
    // extreme columns, ground to the lowest shell cell).
    let strap_z: Vec<u32> = {
        let mut v = Vec::new();
        for c in [ml / 3, 2 * ml / 3] {
            for z in [c.saturating_sub(1), c] {
                if z < ml - 1 && !v.contains(&z) {
                    v.push(z);
                }
            }
        }
        v
    };
    let in_shell = |x: u32, y: u32| -> bool {
        if y < fit.leg_h {
            return false;
        }
        let dx = x as f32 - fit.center_x;
        let dy = y as f32 - cy;
        let dist2 = dx * dx + dy * dy;
        dist2 > r * r && dist2 <= (r + 1.3) * (r + 1.3)
    };
    let shell_xs: Vec<u32> = (0..mw)
        .filter(|&x| (fit.leg_h..mh).any(|y| in_shell(x, y)))
        .collect();
    let (leg_xl, leg_xr) = (
        *shell_xs.iter().min().expect("shell has cells"),
        *shell_xs.iter().max().expect("shell has cells"),
    );
    let in_strap = |x: u32, y: u32, z: u32| -> bool {
        if !strap_z.contains(&z) {
            return false;
        }
        if in_shell(x, y) {
            return true;
        }
        if x == leg_xl || x == leg_xr {
            let lowest = (fit.leg_h..mh).find(|&yy| in_shell(x, yy));
            return lowest.map_or(false, |yl| y < yl);
        }
        false
    };
    for z in 0..ml {
        for y in 0..mh {
            for x in 0..mw {
                let in_neck = fit.neck_z.contains(&z)
                    && x >= fit.neck[0]
                    && x <= fit.neck[1]
                    && y >= fit.neck[2]
                    && y <= fit.neck[3];
                let in_stand = fit.stand_z.iter().any(|zr| zr.contains(&z))
                    && fit.stand_x.contains(&x)
                    && disc_bottom(x).map_or(false, |yb| y < yb);
                let expect = in_disc(x, y) || in_neck || in_stand || in_strap(x, y, z);
                assert_eq!(
                    m.get(x, y, z).is_some(),
                    expect,
                    "tank shape at {x},{y},{z} (disc {} neck {} stand {} strap {})",
                    in_disc(x, y),
                    in_neck,
                    in_stand,
                    in_strap(x, y, z)
                );
            }
        }
    }
    // The hatch fitting crowns the neck at the front end.
    for x in fit.fitting_x.clone() {
        assert_eq!(
            m.get(x, fit.neck[3], ml - 1),
            Some(fit.fitting),
            "fitting color at neck top x={x}"
        );
    }
    // Stands touch the ground at both ends.
    let mid_x = fit.center_x as u32;
    assert_eq!(m.get(mid_x, 0, 0), Some(fit.base), "back stand");
    assert_eq!(m.get(mid_x, 0, ml - 1), Some(fit.base), "front stand");
    // Front disc == the sprite's cap region mapped onto the
    // disc (exhaustive over disc cells).
    let cap_h = fit.cap_rows.end - fit.cap_rows.start;
    let cap_bot = fit.cap_rows.end - 1;
    for y in 0..mh {
        for x in 0..mw {
            if !in_disc(x, y) {
                continue;
            }
            let sy = cap_bot
                - (((y - fit.leg_h) as f32 * (cap_h - 1) as f32
                    / (fit.diameter - 1) as f32)
                    .round() as u32)
                    .min(cap_h - 1);
            let px = *sprite.get_pixel(x, sy);
            let expect = if structure(px) { px } else { fit.barrel };
            assert_eq!(m.get(x, y, ml - 1), Some(expect), "front disc {x},{y}");
        }
    }
    // Barrel interior is the cap material; the back face too.
    assert_eq!(m.get(mid_x, cy as u32, ml / 2), Some(fit.barrel));
    assert_eq!(m.get(mid_x, cy as u32, 0), Some(fit.barrel));
    // Strap bands (8a-A): the barrel's top at a band plane
    // is strap material, raised one cell proud of the disc;
    // at a non-band plane the top is the smooth barrel.
    let top_at = |z: u32| (0..mh).rev().find(|&y| m.get(mid_x, y, z).is_some());
    for &z in strap_z.iter().filter(|z| !fit.neck_z.contains(z)) {
        let y = top_at(z).expect("band column filled");
        assert_eq!(m.get(mid_x, y, z), Some(fit.strap), "band top at z={z}");
        assert!(
            !in_disc(mid_x, y),
            "band top at z={z} is proud of the disc (y={y})"
        );
    }
    let plain_z = (0..ml - 1)
        .find(|z| !strap_z.contains(z) && !fit.neck_z.contains(z))
        .expect("a plain barrel plane exists");
    let y = top_at(plain_z).expect("barrel column filled");
    assert_eq!(m.get(mid_x, y, plain_z), Some(fit.barrel), "smooth barrel top");
    assert!(in_disc(mid_x, y), "plain top is the disc itself");
    // The cap face is byte-identical to the pre-strap
    // model (FNV-1a over the cap plane, measured on the
    // pre-fix tree 2026-11-23).
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut feed = |bs: &[u8]| {
        for &b in bs {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    for y in 0..mh {
        for x in 0..mw {
            match m.get(x, y, ml - 1) {
                Some(c) => {
                    feed(&[1]);
                    feed(&c.0);
                }
                None => feed(&[0]),
            }
        }
    }
    assert_eq!(hash, 0xb01988571e19d8cf, "cap face unchanged by the straps");
}

#[test]
fn bed_back_is_all_frame_and_top_is_verbatim() {
    let sprite = load("f_bed");
    // f_bed is the sprite the whole bed chain resolves to.
    let fit = bed_fit("f_bunkbed", &sprite).expect("bed fits");
    assert!(
        fit.headboard_top > fit.mattress_top,
        "headboard rises above the mattress"
    );
    let m = model_for("f_bunkbed", &sprite).expect("bed model");
    assert_same_model(&m, &model_for("f_bunkbed", &sprite).unwrap());
    let (mw, mh, md) = (m.size[0], m.size[1], m.size[2]);
    assert_eq!(mh, fit.headboard_top + 1);
    // The headboard slab is solid frame material over its whole
    // extent — in particular the BACK plane (z = 0) shows zero
    // mattress: every solid cell on it is the frame color.
    for y in 0..mh {
        for x in 0..mw {
            if let Some(c) = m.get(x, y, 0) {
                assert_eq!(c, fit.frame, "back plane cell {x},{y} is frame");
            }
        }
    }
    for z in fit.head_rows.clone() {
        for x in fit.head_x.0..=fit.head_x.1 {
            for y in 0..=fit.headboard_top {
                assert_eq!(m.get(x, y, z), Some(fit.frame), "slab {x},{y},{z}");
            }
        }
    }
    assert_ne!(fit.frame, fit.mattress, "frame and mattress differ");
    // Top face == the sprite verbatim, exhaustive over the
    // silhouette outside the headboard strip: the topmost solid
    // cell of every plan column carries the sprite's pixel.
    for z in 0..md {
        if fit.head_rows.contains(&z) {
            continue;
        }
        for x in 0..mw {
            let px = *sprite.get_pixel(x, z);
            if !structure(px) {
                continue;
            }
            let top = (0..mh).rev().find(|&y| m.get(x, y, z).is_some());
            let top = top.unwrap_or_else(|| panic!("column {x},{z} is filled"));
            assert_eq!(m.get(x, top, z), Some(px), "top verbatim {x},{z}");
        }
    }
    // The mattress top sits one cell proud of the frame rails.
    assert_eq!(fit.mattress_top, fit.frame_top + 1);
    // Round 2 — the footboard: its top is within 2 cells of
    // the mattress top (the spec band), and the foot-end plane
    // (z = md - 1) is frame material across the FULL width
    // from the ground to at least mattress_top - 2.
    assert!(
        fit.footboard_top.abs_diff(fit.mattress_top) <= 2,
        "footboard top {} within 2 of mattress top {}",
        fit.footboard_top,
        fit.mattress_top
    );
    for x in fit.foot_x.0..=fit.foot_x.1 {
        for y in 0..=(fit.mattress_top - 2) {
            assert_eq!(
                m.get(x, y, md - 1),
                Some(fit.frame),
                "footboard plane {x},{y}"
            );
        }
    }
    // The panel body: frame below its top face over its whole
    // plan extent.
    for z in fit.foot_rows.clone() {
        for x in fit.foot_x.0..=fit.foot_x.1 {
            for y in 0..fit.footboard_top {
                assert_eq!(m.get(x, y, z), Some(fit.frame), "footboard {x},{y},{z}");
            }
        }
    }
    // Round 2 — the long side walls never gap: every plan row
    // outside the end panels, on BOTH side planes (the row's
    // silhouette extent columns), is frame material at every
    // height from the ground to the mattress underside —
    // exhaustive, whatever the sprite's edge color reads as.
    for z in 0..md {
        if fit.head_rows.contains(&z) || fit.foot_rows.contains(&z) {
            continue;
        }
        let (mut lx, mut rx) = (mw - 1, 0u32);
        let mut any = false;
        for x in 0..mw {
            if structure(*sprite.get_pixel(x, z)) {
                lx = lx.min(x);
                rx = rx.max(x);
                any = true;
            }
        }
        if !any {
            continue;
        }
        for x in [lx, rx] {
            for y in 0..(fit.mattress_top - 2) {
                assert_eq!(m.get(x, y, z), Some(fit.frame), "side wall {x},{y},{z}");
            }
        }
    }
}

#[test]
fn slab_heights_follow_chamfer_rings() {
    let sprite = load("f_slab");
    let fit = terrace_fit(&sprite).expect("slab fits");
    assert!(fit.levels >= 2 && fit.levels <= 4, "levels {:?}", fit.levels);
    let m = model_for("f_slab", &sprite).expect("slab model");
    assert_same_model(&m, &model_for("f_slab", &sprite).unwrap());
    let (mw, mh, md) = (m.size[0], m.size[1], m.size[2]);
    assert_eq!(mh, fit.levels * fit.step, "max height = levels x step");
    assert!(
        mh <= mw / 4 + fit.step,
        "terrace height ~1/4 width: {mh} vs width {mw}"
    );
    // Heights are a function of chamfer distance only; the top
    // cell is the sprite pixel verbatim, step sides the edge
    // material. (The f_slab sprite is not 90°-rotationally
    // symmetric, so this replaces the rotation invariant.)
    let dist = chamfer(&sprite);
    for z in 0..md {
        for x in 0..mw {
            let px = *sprite.get_pixel(x, z);
            if !structure(px) {
                for y in 0..mh {
                    assert_eq!(m.get(x, y, z), None, "empty column {x},{z}");
                }
                continue;
            }
            let col_h = dist[(z * mw + x) as usize].min(fit.levels) * fit.step;
            assert!(col_h >= 1);
            for y in 0..mh {
                let expect = if y < col_h - 1 {
                    Some(fit.edge)
                } else if y == col_h - 1 {
                    Some(px)
                } else {
                    None
                };
                assert_eq!(m.get(x, y, z), expect, "terrace cell {x},{y},{z}");
            }
        }
    }
    // Monotonic non-decreasing toward the center: adjacent
    // columns differ by at most one step.
    for z in 0..md {
        for x in 0..mw {
            let h_here = (0..mh).filter(|&y| m.get(x, y, z).is_some()).count() as u32;
            for (nx, nz) in [(x + 1, z), (x, z + 1)] {
                if nx >= mw || nz >= md {
                    continue;
                }
                let h_there =
                    (0..mh).filter(|&y| m.get(nx, y, nz).is_some()).count() as i32;
                assert!(
                    (h_there - h_here as i32).abs() <= fit.step as i32,
                    "step between {x},{z} and {nx},{nz}"
                );
            }
        }
    }
}

#[test]
fn stand_models_carry_no_painted_shadow() {
    // Joey, 2026-11-30: get rid of the black shadow, do not
    // touch the model otherwise. UltiCa stand sprites paint
    // a translucent black cast shadow (alpha 128, RGB
    // (0,0,0)/(1,1,1)) running diagonally off the pole;
    // stand_model keyed its geometry on `opaque`
    // (alpha >= 128), so the shadow extruded into a black
    // fin sticking out of the street light's base. No voxel
    // of a stand model may carry shadow paint (translucent
    // near-black at or above the old opaque threshold), and
    // no voxel may be fully transparent either: the IV
    // pole's base discs sampled the transparent gaps
    // between its caster feet and stamped them as black
    // cells, a black blob under the pole.
    for id in [
        "f_street_light",
        "f_floor_lamp",
        "f_IV_pole",
        "f_dancing_pole",
    ] {
        let sprite = load(id);
        let m = model_for(id, &sprite).unwrap_or_else(|| panic!("{id} model"));
        let [w, h, d] = m.size;
        for y in 0..h {
            for z in 0..d {
                for x in 0..w {
                    if let Some(px) = m.get(x, y, z) {
                        assert!(
                            px[3] > 0,
                            "{id}: transparent cell {px:?} at {x},{y},{z} \
                             -- paint-less cell stamped into the model"
                        );
                        assert!(
                            !(px[3] >= 100
                                && px[3] < 254
                                && px[0] <= 1
                                && px[1] <= 1
                                && px[2] <= 1),
                            "{id}: shadow paint {px:?} at {x},{y},{z} \
                             -- painted shadow baked into the model"
                        );
                    }
                }
            }
        }
    }
    // The street light's painted shadow crosses sprite rows
    // 35..=44 (model y 13..=22), running from the pole
    // (solid x 14..=17) out to x 31. No voxel may sit
    // outboard of x 19 on those rows.
    let sprite = load("f_street_light");
    let m = model_for("f_street_light", &sprite).expect("street light model");
    for y in 13..=22 {
        for z in 0..m.size[2] {
            for x in 20..m.size[0] {
                assert!(
                    m.get(x, y, z).is_none(),
                    "street light: shadow-fin voxel at {x},{y},{z}"
                );
            }
        }
    }
    // The flattened base patch (Joey, 2026-11-30: strip it
    // too): where the streak lands on the base, the sprite's
    // paint is opaque (47,47,47)/(48,48,48) -- sprite rows
    // 45..=50, x 18..=22, model rows y 7..=12. None of that
    // darkened paint may survive in the model.
    for y in 7..=12 {
        for z in 0..m.size[2] {
            for x in 18..=22 {
                if let Some(px) = m.get(x, y, z) {
                    assert!(
                        !(px[3] == 255 && px[0] <= 48 && px[0] == px[1] && px[1] == px[2]),
                        "street light: flattened shadow paint {px:?} at \
                         {x},{y},{z} -- the base patch is still in the model"
                    );
                }
            }
        }
    }
}

#[test]
fn stand_disc_bases_sit_flush() {
    // Joey, 2026-12-29: "the street lamp base is not flush
    // to the ground". Root cause: stand_model treated the
    // sprite's base ELLIPSE (the top face of a round
    // plinth, seen at an angle) as a stack of horizontal
    // layers -- the bottom <=6 rows became discs whose
    // radius followed the ellipse (a bowl underside: only
    // the centre touched the ground, the wider rim above
    // floated), and the remaining ellipse rows became a
    // thin post plate (a fin) rising from the discs.
    // A disc base must instead sit flush: the bottom
    // layer carries the base's FULL footprint (flat
    // bottom, no curved-under rim), every base layer is
    // round (depth extent matches width extent, no fin),
    // and the pole rises from the plinth's centre.
    fn footprint(m: &PropModel, y: u32) -> Vec<(u32, u32)> {
        let mut cells = Vec::new();
        for z in 0..m.size[2] {
            for x in 0..m.size[0] {
                if m.get(x, y, z).is_some() {
                    cells.push((x, z));
                }
            }
        }
        cells
    }
    fn extent(cells: &[(u32, u32)], axis: usize) -> u32 {
        let vals: Vec<u32> = cells
            .iter()
            .map(|c| if axis == 0 { c.0 } else { c.1 })
            .collect();
        vals.iter().max().unwrap() - vals.iter().min().unwrap() + 1
    }
    // (id, plinth layers, ellipse band layers, model
    // height): plinth layers run to the ellipse's
    // widest row (its side wall); the band rows above
    // are the top face, where only the pole may stand.
    // Total height does not move.
    for (id, base_layers, band_layers, height) in [
        ("f_street_light", 7u32, 13u32, 49u32),
        ("f_dancing_pole", 3, 6, 40),
    ] {
        let sprite = load(id);
        let m = model_for(id, &sprite).unwrap_or_else(|| panic!("{id} model"));
        assert_eq!(m.size[1], height, "{id}: total height preserved");
        let bottom = footprint(&m, 0);
        assert!(!bottom.is_empty(), "{id}: bottom layer occupied");
        let max_cells = (0..base_layers)
            .map(|y| footprint(&m, y).len())
            .max()
            .unwrap();
        assert_eq!(
            bottom.len(),
            max_cells,
            "{id}: bottom footprint {} is the base's full footprint {max_cells} \
             (flat bottom, no bowl underside)",
            bottom.len()
        );
        // No layer of the base may overhang the bottom
        // footprint: contact patch does not shrink under
        // a floating rim.
        for y in 0..base_layers {
            for cell in footprint(&m, y) {
                assert!(
                    bottom.contains(&cell),
                    "{id}: base cell {cell:?} at y {y} overhangs the \
                     ground-contact footprint"
                );
            }
            // Round, not a fin: depth extent tracks width.
            let cells = footprint(&m, y);
            let (w, d) = (extent(&cells, 0), extent(&cells, 1));
            assert!(
                w.abs_diff(d) <= 1,
                "{id}: base layer y {y} is {w} wide x {d} deep -- \
                 a plate/fin, not a round plinth"
            );
        }
        // No fin above the plinth: band layers over the
        // plinth top carry only the pole (<= 4 wide).
        for y in base_layers..band_layers {
            let cells = footprint(&m, y);
            assert!(
                extent(&cells, 0) <= 4 && extent(&cells, 1) <= 3,
                "{id}: layer y {y} above the plinth is {}x{} --                  ellipse plate still standing",
                extent(&cells, 0),
                extent(&cells, 1)
            );
        }
        // The pole connects: centre column solid from the
        // plinth top into the first post layer above it.
        for y in [base_layers - 1, base_layers] {
            assert!(
                m.get(15, y, 16).is_some() && m.get(16, y, 16).is_some(),
                "{id}: pole centre occupied at y {y}"
            );
        }
    }
    // Street light specifics: green pole paint at the
    // plinth top centre, and the dormant source marking
    // (code 3) still lands on the head discs only.
    let sprite = load("f_street_light");
    let m = model_for("f_street_light", &sprite).expect("street light model");
    let px = m.get(15, 12, 16).expect("pole at plinth top");
    assert!(
        px[1] > px[0] + 20 && px[1] > px[2] + 10,
        "street light: pole paint at plinth top is green, got {px:?}"
    );
    for y in 0..m.size[1] {
        for z in 0..m.size[2] {
            for x in 0..m.size[0] {
                if m.emissive_at(x, y, z) == 3 {
                    assert!(y >= 43, "code 3 below the head discs at y {y}");
                }
            }
        }
    }
    // The other STAND_PINS, audited 2026-12-29:
    // f_floor_lamp is a manual model (manual_model runs
    // before STAND_PINS) whose base is already a flat
    // cylinder -- bottom footprint equals the layer above.
    let sprite = load("f_floor_lamp");
    let m = model_for("f_floor_lamp", &sprite).expect("floor lamp model");
    assert_eq!(
        footprint(&m, 0),
        footprint(&m, 1),
        "floor lamp: flat cylinder base"
    );
    // f_IV_pole's caster-star base is NOT a disc base
    // (sparse feet + painted shadow between them); the
    // plinth mechanism must not touch it. Scope pin:
    // its model is byte-for-byte the pre-fix build.
    let sprite = load("f_IV_pole");
    let m = model_for("f_IV_pole", &sprite).expect("IV pole model");
    assert_eq!(m.size, [32, 45, 32], "IV pole size unchanged");
    assert_eq!(m.solid_count(), 636, "IV pole model unchanged");
}
