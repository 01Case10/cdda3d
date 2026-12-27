//! Overlay compositor + cache, facing, and sprite animation.
//!
//! An *overlay composite* is the single RGBA image the engine draws
//! for one creature: its base sprite first, then each overlay id in
//! the exact order the game returns from `get_overlay_ids()` (the
//! protocol's `Entity.overlays` — plan §5 Phase 6 / §6). The engine
//! NEVER re-sorts that list: draw order is the game's semantics
//! (clothing over body, wielded item last), and gate 6.4 compares
//! this compositor against the game's own
//! `cata_tiles::draw_entity_with_overlays`.
//!
//! Each layer is placed by its real geometry: a layer's pixels land
//! at `(offset_x, offset_y)` in *tile-pixel space* (the 32x32 tile
//! cell is `(0,0)..(32,32)`; oversized sprites have negative offsets
//! and extend outside the cell). The composite canvas is the union
//! of all layers' rects in that space, and the composite remembers
//! its origin so world anchoring (see `instance`) stays exact.

use image::RgbaImage;
use std::collections::HashMap;
use std::rc::Rc;

use crate::atlas::SpriteAtlas;

/// Creature facing, mirroring the protocol's `Facing` enum
/// (`schema/cdda_ipc.fbs`): horizontal flip only. There are no other
/// values and no 8-way creature sprites in this system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Facing {
    None,
    Left,
    Right,
}

impl Facing {
    /// Wire value -> facing (0 none, 1 left, 2 right).
    pub fn from_wire(v: u8) -> Facing {
        match v {
            1 => Facing::Left,
            2 => Facing::Right,
            _ => Facing::None,
        }
    }
    pub fn mirrored(self) -> bool {
        self == Facing::Left
    }
}

/// Cache key: the ordered sprite ids (base first, then overlays in
/// game order) plus facing. Order is significant — the same ids in a
/// different order are a different composite.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Signature {
    pub sprite_ids: Vec<String>,
    pub facing: Facing,
    /// Held-item lens glow colour (quantized 0..255), seated
    /// when a live held-item emitter is on at the entity's
    /// tile. `None` = ordinary composite, byte-identical.
    pub glow: Option<[u8; 3]>,
}

/// One composited creature image plus its placement in tile-pixel
/// space: pixel `(0,0)` of the image is tile-pixel
/// `(origin_x, origin_y)`.
///
/// `feet_inset_px` is the transparent margin below the BASE
/// sprite's feet, in canvas pixels: how far the base sprite's
/// last opaque row sits above the canvas bottom. UltiCa's
/// 32x48 humanoids carry 5-7 px of it (the figure's feet end
/// above the cell bottom), so a quad anchored by its canvas
/// bottom leaves the feet floating that far above the floor
/// while the blob shadow sits on it. World anchoring (see
/// `instance::composite_geometry`) subtracts it, standing the
/// feet on the floor and letting the transparent margin sink
/// into the tile. It is measured from the base layer only:
/// overlays may extend below the feet (a long wielded item),
/// and they rest on the floor the same way rather than
/// re-anchoring the body.
#[derive(Debug, Clone)]
pub struct Composite {
    pub image: RgbaImage,
    pub origin_x: i32,
    pub origin_y: i32,
    pub feet_inset_px: i32,
    pub signature: Signature,
}

impl Composite {
    pub fn width(&self) -> u32 {
        self.image.width()
    }
    pub fn height(&self) -> u32 {
        self.image.height()
    }
    /// Alpha at image pixel (x, y); 0 outside the canvas.
    pub fn alpha_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.image.width() as i32 || y >= self.image.height() as i32 {
            0
        } else {
            self.image.get_pixel(x as u32, y as u32).0[3]
        }
    }
}

/// Straight-alpha "source over" blend of one pixel, computed in f32.
/// Working on straight colors with the correct over operator is what
/// keeps soft edges free of dark halos (gate 6.3): the GPU path uses
/// the premultiplied equivalent (see `render`).
fn over(dst: &mut [u8; 4], src: [u8; 4]) {
    let sa = src[3] as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    if sa >= 1.0 {
        *dst = src;
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        *dst = [0, 0, 0, 0];
        return;
    }
    for c in 0..3 {
        let sc = src[c] as f32 / 255.0;
        let dc = dst[c] as f32 / 255.0;
        dst[c] = (((sc * sa + dc * da * (1.0 - sa)) / oa) * 255.0).round() as u8;
    }
    dst[3] = (oa * 255.0).round() as u8;
}

/// Compose `sprite_ids` (base first, overlays in game order) from
/// `atlas` into one image. Missing ids are skipped and reported in
/// the returned list (the caller logs them; a fully missing base
/// yields a 1x1 transparent composite).
pub fn compose(
    atlas: &SpriteAtlas,
    sprite_ids: &[String],
    facing: Facing,
) -> (Composite, Vec<String>) {
    compose_with_glow(atlas, sprite_ids, facing, None)
}

/// [`compose`] with a held-item lens glow: when `glow` is
/// seated, the brightest pixels of the LAST layer (the
/// wielded item, last in game draw order — its depicted lens /
/// flame) recolour to the emitter colour at the source-glow
/// strength (x2.2, clipping toward white), and mid-bright
/// pixels of that layer warm toward it. Only the item's own
/// sprite pixels change — no overlay geometry, no halo square
/// (Joey, 2026-12-26). The caller seats glow only when a live
/// held-item emitter is on AND a wielded overlay is present;
/// `None` is byte-identical to [`compose`].
pub fn compose_with_glow(
    atlas: &SpriteAtlas,
    sprite_ids: &[String],
    facing: Facing,
    glow: Option<[f32; 3]>,
) -> (Composite, Vec<String>) {
    let glow_key = glow.map(|g| {
        [
            (g[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (g[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (g[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    });
    let mut missing = Vec::new();
    let mut layers: Vec<(RgbaImage, i32, i32)> = Vec::new();
    for id in sprite_ids {
        // Game ids resolve to sprite names first (tile-entry
        // table): a creature's base id is an entry id, not a
        // sprite name (`mon_zombie` -> `mon_zombie_2`,
        // `player_male` -> `skin_brown_m`).
        let resolved = atlas.resolve(id);
        match resolved.and_then(|name| atlas.get(name).zip(atlas.sprite_image(name))) {
            Some((uv, img)) => layers.push((img, uv.offset_x, uv.offset_y)),
            None => missing.push(id.clone()),
        }
    }
    if layers.is_empty() {
        return (
            Composite {
                image: RgbaImage::new(1, 1),
                origin_x: 0,
                origin_y: 0,
                feet_inset_px: 0,
                signature: Signature {
                    sprite_ids: sprite_ids.to_vec(),
                    facing,
                    glow: glow_key,
                },
            },
            missing,
        );
    }
    // Feet inset of the BASE layer (layers[0]): transparent
    // canvas rows below the base sprite's last opaque row. The
    // canvas bottom is max_y; the base content bottom is
    // base_oy + last_opaque_row + 1.
    let (base_img, base_ox, base_oy) = &layers[0];
    let _ = base_ox;
    let mut last_opaque: i32 = -1;
    for y in (0..base_img.height() as i32).rev() {
        if (0..base_img.width() as i32)
            .any(|x| base_img.get_pixel(x as u32, y as u32).0[3] > 127)
        {
            last_opaque = y;
            break;
        }
    }
    let min_x = layers.iter().map(|(_, ox, _)| *ox).min().unwrap();
    let min_y = layers.iter().map(|(_, _, oy)| *oy).min().unwrap();
    let max_x = layers
        .iter()
        .map(|(img, ox, _)| *ox + img.width() as i32)
        .max()
        .unwrap();
    let max_y = layers
        .iter()
        .map(|(img, _, oy)| *oy + img.height() as i32)
        .max()
        .unwrap();
    let feet_inset_px = if last_opaque < 0 {
        0
    } else {
        (max_y - (*base_oy + last_opaque + 1)).max(0)
    };
    let mut canvas = RgbaImage::new((max_x - min_x) as u32, (max_y - min_y) as u32);
    for (img, ox, oy) in &layers {
        for y in 0..img.height() {
            for x in 0..img.width() {
                let src = img.get_pixel(x, y).0;
                if src[3] == 0 {
                    continue;
                }
                let cx = (*ox - min_x) as u32 + x;
                let cy = (*oy - min_y) as u32 + y;
                let mut dst = canvas.get_pixel(cx, cy).0;
                over(&mut dst, src);
                canvas.put_pixel(cx, cy, image::Rgba(dst));
            }
        }
    }
    if let Some(glow) = glow {
        apply_held_glow(&mut canvas, &layers, min_x, min_y, glow);
    }
    if facing.mirrored() {
        canvas = image::imageops::flip_horizontal(&canvas);
        // Mirroring flips the canvas in tile-pixel space too: the
        // new origin is the mirror of the old far edge about the
        // tile cell. Tile-pixel x mirrors as x' = 32 - (x + w) for
        // a rect starting at x with width w... applied to the union
        // canvas: origin' = 32 - max_x.
        return (
            Composite {
                image: canvas,
                origin_x: 32 - max_x,
                origin_y: min_y,
                feet_inset_px,
                signature: Signature {
                    sprite_ids: sprite_ids.to_vec(),
                    facing,
                    glow: glow_key,
                },
            },
            missing,
        );
    }
    (
        Composite {
            image: canvas,
            origin_x: min_x,
            origin_y: min_y,
            feet_inset_px,
            signature: Signature {
                sprite_ids: sprite_ids.to_vec(),
                facing,
                glow: glow_key,
            },
        },
        missing,
    )
}

/// Recolour the last layer's brightest pixels (the depicted
/// lens/flame of the wielded item) to `glow` x2.2 and warm
/// its mid-bright pixels toward the glow colour. Thresholds
/// are relative to the layer's own brightest opaque pixel, so
/// a dark item body never recolours wholesale; a layer whose
/// brightest pixel is dim (< 96 luminance) is left alone —
/// nothing depicted there reads as a light source.
fn apply_held_glow(
    canvas: &mut RgbaImage,
    layers: &[(RgbaImage, i32, i32)],
    min_x: i32,
    min_y: i32,
    glow: [f32; 3],
) {
    let Some((img, ox, oy)) = layers.last() else {
        return;
    };
    let lum = |p: [u8; 4]| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
    let mut max_lum = 0.0f32;
    for y in 0..img.height() {
        for x in 0..img.width() {
            let p = img.get_pixel(x, y).0;
            if p[3] > 127 {
                max_lum = max_lum.max(lum(p));
            }
        }
    }
    if max_lum < 96.0 {
        return;
    }
    for y in 0..img.height() {
        for x in 0..img.width() {
            let p = img.get_pixel(x, y).0;
            if p[3] <= 127 {
                continue;
            }
            let l = lum(p);
            let cx = (ox - min_x) as u32 + x;
            let cy = (oy - min_y) as u32 + y;
            if cx >= canvas.width() || cy >= canvas.height() {
                continue;
            }
            let dst = canvas.get_pixel(cx, cy).0;
            if l >= 0.8 * max_lum {
                // Lens/flame pixel: emitter colour at the
                // source-glow strength, alpha kept.
                canvas.put_pixel(
                    cx,
                    cy,
                    image::Rgba([
                        (glow[0] * 2.2 * 255.0).min(255.0) as u8,
                        (glow[1] * 2.2 * 255.0).min(255.0) as u8,
                        (glow[2] * 2.2 * 255.0).min(255.0) as u8,
                        dst[3],
                    ]),
                );
            } else if l >= 0.45 * max_lum {
                // Mid-bright item pixels warm toward the glow.
                let mut out = dst;
                for c in 0..3 {
                    let warmed = (dst[c] as f32 * 0.5 + glow[c] * 255.0 * 0.8).min(255.0);
                    out[c] = warmed as u8;
                }
                canvas.put_pixel(cx, cy, image::Rgba(out));
            }
        }
    }
}

/// Composite sprite names (already resolved, draw
/// order) into one 32x32 tile cell (M5 MenuGrid): each
/// layer lands at its tile_info offset in tile-pixel
/// space, clipped to the cell — oversized sprites
/// (forest_thick 64x64, t_tree 96x96) show their
/// cell window, as CDDA's overmap draw clips them.
pub fn compose_tile_cell(atlas: &SpriteAtlas, sprite_names: &[String]) -> RgbaImage {
    let mut canvas = RgbaImage::new(32, 32);
    for name in sprite_names {
        let Some((uv, img)) = atlas.get(name).zip(atlas.sprite_image(name))
        else {
            continue;
        };
        for y in 0..img.height() {
            for x in 0..img.width() {
                let cx = uv.offset_x + x as i32;
                let cy = uv.offset_y + y as i32;
                if !(0..32).contains(&cx) || !(0..32).contains(&cy) {
                    continue;
                }
                let src = img.get_pixel(x, y).0;
                if src[3] == 0 {
                    continue;
                }
                let mut dst = canvas.get_pixel(cx as u32, cy as u32).0;
                over(&mut dst, src);
                canvas.put_pixel(cx as u32, cy as u32, image::Rgba(dst));
            }
        }
    }
    canvas
}

/// The documented game draw order for one creature, encoded as the
/// gate 6.4 reference fixture: base sprite first, then
/// `get_overlay_ids()` in returned order (`cata_tiles::
/// draw_entity_with_overlays`, plan §5 Phase 6). The game-side half
/// of 6.4 (capturing the tiles build) is blocked on Phase 0 tests
/// 0.1/0.2; this fixture is the contract the engine half is checked
/// against, not a fake of that capture.
pub fn game_draw_order(base: &str, overlay_ids_in_game_order: &[String]) -> Vec<String> {
    let mut v = vec![base.to_string()];
    v.extend(overlay_ids_in_game_order.iter().cloned());
    v
}

/// Composite cache keyed by [`Signature`] (gate 6.5): a repeated
/// signature is a hit and creates nothing; any change — an added,
/// removed, reordered overlay, or a facing flip — creates exactly
/// one new composite.
#[derive(Debug, Default)]
pub struct CompositeCache {
    map: HashMap<Signature, Rc<Composite>>,
    pub hits: usize,
    pub misses: usize,
    pub created: usize,
}

impl CompositeCache {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get_or_compose(
        &mut self,
        atlas: &SpriteAtlas,
        base: &str,
        overlays_in_game_order: &[String],
        facing: Facing,
    ) -> (Rc<Composite>, Vec<String>) {
        self.get_or_compose_with_glow(atlas, base, overlays_in_game_order, facing, None)
    }

    /// [`Self::get_or_compose`] with a held-item lens glow
    /// (see [`compose_with_glow`]); the glow colour is part
    /// of the signature, so on/off are distinct composites.
    pub fn get_or_compose_with_glow(
        &mut self,
        atlas: &SpriteAtlas,
        base: &str,
        overlays_in_game_order: &[String],
        facing: Facing,
        glow: Option<[f32; 3]>,
    ) -> (Rc<Composite>, Vec<String>) {
        let ids = game_draw_order(base, overlays_in_game_order);
        let sig = Signature {
            sprite_ids: ids.clone(),
            facing,
            glow: glow.map(|g| {
                [
                    (g[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            }),
        };
        if let Some(c) = self.map.get(&sig) {
            self.hits += 1;
            return (c.clone(), Vec::new());
        }
        self.misses += 1;
        self.created += 1;
        let (comp, missing) = compose_with_glow(atlas, &ids, facing, glow);
        let rc = Rc::new(comp);
        self.map.insert(sig, rc.clone());
        (rc, missing)
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

// ---------------------------------------------------------------------
// Animation: weighted frame selection + shader effect parameters
// ---------------------------------------------------------------------

/// Weighted/animated sprite entry (the tile config's fg may be a
/// list of `{sprite, weight}` choices — plan §5 Phase 6): frames are
/// selected by weight over a repeating cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightedFrames {
    pub frames: Vec<(String, u32)>,
    /// Milliseconds each weight unit lasts.
    pub unit_ms: u32,
}

impl WeightedFrames {
    pub fn total_weight(&self) -> u32 {
        self.frames.iter().map(|(_, w)| *w).sum()
    }
    /// Pure time -> frame index: the cycle length is
    /// `total_weight * unit_ms`; within a cycle, frame i owns the
    /// span of `weight_i` consecutive units.
    pub fn frame_index_at(&self, time_ms: u64) -> usize {
        let total = self.total_weight();
        if total == 0 || self.frames.is_empty() {
            return 0;
        }
        let unit = (time_ms / self.unit_ms.max(1) as u64) % total as u64;
        let mut acc = 0u64;
        for (i, (_, w)) in self.frames.iter().enumerate() {
            acc += *w as u64;
            if unit < acc {
                return i;
            }
        }
        self.frames.len() - 1
    }
    pub fn frame_at(&self, time_ms: u64) -> Option<&str> {
        self.frames
            .get(self.frame_index_at(time_ms))
            .map(|(n, _)| n.as_str())
    }
}

/// Idle bob offset in world units (fed to the instance as a Y
/// offset / shader parameter): a gentle sine, zero at t=0.
pub fn bob_offset(time_s: f32, phase: f32) -> f32 {
    (time_s * 2.2 + phase).sin() * 0.03
}

/// Hit-flash strength 0..1, decaying exponentially after a hit at
/// `hit_time_s` (the shader mixes the sprite toward white/red by
/// this amount).
pub fn hit_flash(now_s: f32, hit_time_s: f32) -> f32 {
    let dt = now_s - hit_time_s;
    if dt < 0.0 {
        0.0
    } else {
        (-dt * 6.0).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::SpriteUv;

    /// Atlas with a body sprite and a wielded-item overlay whose
    /// brightest pixel is a pale lens at (20, 16), body pixels
    /// red/dark like the real `flashlight_wielded`.
    fn atlas() -> SpriteAtlas {
        let mut img = RgbaImage::new(64, 64);
        // body at (0,0) 32x32 mid grey
        for y in 0..32 {
            for x in 0..32 {
                img.put_pixel(x, y, image::Rgba([120, 120, 120, 255]));
            }
        }
        // wielded overlay at (32,0) 32x32: red body + pale lens
        for (x, y) in [(18u32, 16u32), (19, 16), (19, 17), (18, 17)] {
            img.put_pixel(32 + x, y, image::Rgba([164, 44, 44, 255]));
        }
        img.put_pixel(32 + 20, 16, image::Rgba([182, 208, 234, 255]));
        let uv = |name: &str, x: u32| SpriteUv {
            name: name.into(),
            x,
            y: 0,
            width: 32,
            height: 32,
            offset_x: 0,
            offset_y: 0,
            sheet: "test.png".into(),
        };
        SpriteAtlas::from_parts(img, vec![uv("body", 0), uv("torch_wielded", 32)])
    }

    #[test]
    fn held_glow_recolours_lens_pixels_only() {
        let atlas = atlas();
        // Wielded item last, per game draw order.
        let ids = vec!["body".to_string(), "torch_wielded".to_string()];
        let (off, _) = compose(&atlas, &ids, Facing::None);
        let (on, _) = compose_with_glow(&atlas, &ids, Facing::None, Some([1.0, 0.95, 0.85]));
        // Lens pixel (20,16): pale blue off, white-hot on.
        assert_eq!(off.image.get_pixel(20, 16).0, [182, 208, 234, 255]);
        let lens = on.image.get_pixel(20, 16).0;
        assert!(lens[0] > 240 && lens[1] > 230, "lens glows: {lens:?}");
        // Body pixels of the item and the creature are untouched
        // or only warm-tinted, never recoloured to the glow.
        assert_eq!(on.image.get_pixel(5, 5).0, [120, 120, 120, 255]);
        // No glow seated = byte-identical to compose.
        let (none, _) = compose_with_glow(&atlas, &ids, Facing::None, None);
        assert_eq!(none.image.as_raw(), off.image.as_raw());
        // Glow is part of the cache signature.
        assert_ne!(on.signature, off.signature);
    }
}
