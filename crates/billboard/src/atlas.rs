//! Sprite atlas model: consumes exactly the voxelizer's billboard
//! output format (plan §8) — `sprites.png` (one packed RGBA image)
//! plus `sprites.json` (a list of [`SpriteUv`]: name, atlas position,
//! real width/height, and the per-sprite offset from `tile_info.json`).
//!
//! A *sprite* here is one named tileset image at its real pixel size.
//! Creature sprites are NOT all 32x32 (plan §8): `tall` is 32x64,
//! `large`/`centered` are 64x64, `giant` is 96x96, each with its own
//! offset. Every consumer in this crate works in real pixels and
//! converts through [`SpriteUv`] — nothing assumes 32x32.

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// One atlas entry — field-for-field the voxelizer's `SpriteUv`
/// (`crates/voxelizer/src/lib.rs`), so `sprites.json` deserializes
/// directly with no translation layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpriteUv {
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub sheet: String,
}

impl SpriteUv {
    /// Normalized UV rect (u0, v0, u1, v1) in an atlas of `aw x ah`.
    pub fn uv_rect(&self, aw: u32, ah: u32) -> [f32; 4] {
        [
            self.x as f32 / aw as f32,
            self.y as f32 / ah as f32,
            (self.x + self.width) as f32 / aw as f32,
            (self.y + self.height) as f32 / ah as f32,
        ]
    }
}

/// One tile entry's draw layers (M5 MenuGrid): the
/// voxelizer's `tile_layers.json` — bg sprite name,
/// fg sprite names (rotation variants in CDDA order
/// when `rotates`/multitile subtile, else the single
/// primary), and multitile additional_tiles by subtile
/// id. This is what lets the engine composite a map
/// cell exactly as CDDA draws it with a tileset
/// (bg + fg variant + overlays); `tile_sprites.json`
/// alone carries only the fg primary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileLayers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default)]
    pub fg: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multitile: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotates: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub additional: BTreeMap<String, TileLayers>,
}

/// A loaded sprite atlas: the packed image plus its UV table.
#[derive(Debug, Clone)]
pub struct SpriteAtlas {
    pub image: RgbaImage,
    pub uvs: BTreeMap<String, SpriteUv>,
    /// Tile-entry id -> sprite name, from the voxelizer's
    /// `tile_sprites.json` (absent = empty). Creatures and items
    /// are named by tile-entry ID on the wire — a monster type
    /// id, the avatar's `player_male` — but the atlas is keyed
    /// by sprite name, and an entry's fg is often a different
    /// name (`player_male` -> `skin_brown_m`) or a weighted
    /// variant list (`mon_zombie` -> `mon_zombie_2`, the
    /// primary). `resolve` bridges the two; without it those
    /// ids composite to nothing.
    pub tile_sprites: BTreeMap<String, String>,
    /// Tile-entry id -> draw layers (`tile_layers.json`,
    /// absent = empty; M5 MenuGrid compositing). Older
    /// packs without it resolve fg-primary only.
    pub tile_layers: BTreeMap<String, TileLayers>,
}

impl SpriteAtlas {
    /// Load the voxelizer output pair from a directory containing
    /// `sprites.json` + `sprites.png` (plus the optional
    /// `tile_sprites.json` entry table).
    pub fn load(dir: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dir.join("sprites.json"))
            .map_err(|e| format!("sprites.json: {e}"))?;
        let list: Vec<SpriteUv> =
            serde_json::from_str(&text).map_err(|e| format!("sprites.json parse: {e}"))?;
        let image = image::open(dir.join("sprites.png"))
            .map_err(|e| format!("sprites.png: {e}"))?
            .to_rgba8();
        let mut atlas = Self::from_parts(image, list);
        let table_path = dir.join("tile_sprites.json");
        if table_path.exists() {
            let text = std::fs::read_to_string(&table_path)
                .map_err(|e| format!("tile_sprites.json: {e}"))?;
            atlas.tile_sprites = serde_json::from_str(&text)
                .map_err(|e| format!("tile_sprites.json parse: {e}"))?;
        }
        let layers_path = dir.join("tile_layers.json");
        if layers_path.exists() {
            let text = std::fs::read_to_string(&layers_path)
                .map_err(|e| format!("tile_layers.json: {e}"))?;
            atlas.tile_layers = serde_json::from_str(&text)
                .map_err(|e| format!("tile_layers.json parse: {e}"))?;
        }
        Ok(atlas)
    }

    pub fn from_parts(image: RgbaImage, list: Vec<SpriteUv>) -> Self {
        let uvs = list.into_iter().map(|u| (u.name.clone(), u)).collect();
        SpriteAtlas {
            image,
            uvs,
            tile_sprites: BTreeMap::new(),
            tile_layers: BTreeMap::new(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&SpriteUv> {
        self.uvs.get(name)
    }

    /// The sprite name a game id draws as: the id itself when
    /// it names a sprite, else its tile entry's fg sprite via
    /// `tile_sprites` (when that sprite is in this atlas).
    ///
    /// Overlay ids (`overlay_male_…` / `overlay_female_…`,
    /// optionally `…_var_<variant>`) fall back in the game's
    /// own `cata_tiles::find_overlay_looks_like` order —
    /// gendered variant, genderless variant, gendered base,
    /// genderless base — because senders publish the first
    /// candidate form and the pack may carry only a later one
    /// (2026-12-24 lab capture: worn layers dropped whole).
    pub fn resolve<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        if let Some(found) = self.resolve_exact(id) {
            return Some(found);
        }
        // Candidate entry ids in game fallback order.
        let mut candidates: Vec<String> = Vec::new();
        let genderless = id
            .strip_prefix("overlay_male_")
            .or_else(|| id.strip_prefix("overlay_female_"))
            .map(|rest| format!("overlay_{rest}"));
        if let Some(g) = &genderless {
            candidates.push(g.clone());
        }
        if let Some((base, _variant)) = id.rsplit_once("_var_") {
            candidates.push(base.to_string());
            if let Some(g) = &genderless {
                if let Some((gbase, _)) = g.rsplit_once("_var_") {
                    candidates.push(gbase.to_string());
                }
            }
        }
        // Active-form fallback (live emitters, 2026-12-26):
        // transform-pair items (`flashlight_on`) may carry no
        // overlay entry and no `looks_like` in the game data,
        // while the base form's overlay exists
        // (`overlay_wielded_flashlight`). Strip the `_on`
        // suffix from every candidate form, last in order.
        let forms: Vec<String> = std::iter::once(id.to_string())
            .chain(genderless.iter().cloned())
            .chain(candidates.iter().cloned())
            .collect();
        for form in forms {
            if let Some(base) = form.strip_suffix("_on") {
                candidates.push(base.to_string());
            }
        }
        for cand in &candidates {
            if let Some(found) = self.resolve_exact(cand) {
                // The returned name borrows the atlas (uv key or
                // tile_sprites value), never the candidate.
                return Some(found);
            }
        }
        None
    }

    fn resolve_exact<'a>(&'a self, id: &str) -> Option<&'a str> {
        if let Some((name, _)) = self.uvs.get_key_value(id) {
            return Some(name.as_str());
        }
        let target = self.tile_sprites.get(id)?;
        if self.uvs.contains_key(target) {
            Some(target.as_str())
        } else {
            None
        }
    }

    /// `get` for a game id (see `resolve`).
    pub fn get_resolved(&self, id: &str) -> Option<&SpriteUv> {
        self.resolve(id).and_then(|name| self.get(name))
    }

    /// Multitile subtile + rotation index for a
    /// same-id neighbour mask (N=1, E=2, S=4, W=8),
    /// CDDA's additional_tiles shape. Variant order
    /// grounded in the UltiCa road sprites' lane
    /// geometry: corner [nw=E+S, ne=S+W, se=N+W,
    /// sw=N+E], t_connection named by its missing side
    /// [n=E+S+W, e=N+S+W, s=N+E+W, w=N+E+S], edge
    /// [ns, ew], end_piece named by its dead-end side
    /// [n=connects S, e=W, s=N, w=E].
    pub fn multitile_pick(mask: i32) -> (&'static str, usize) {
        match mask & 15 {
            0 => ("unconnected", 0),
            1 => ("end_piece", 2),
            2 => ("end_piece", 3),
            4 => ("end_piece", 0),
            8 => ("end_piece", 1),
            3 => ("corner", 3),
            6 => ("corner", 0),
            9 => ("corner", 2),
            12 => ("corner", 1),
            5 => ("edge", 0),
            10 => ("edge", 1),
            7 => ("t_connection", 3),
            11 => ("t_connection", 2),
            13 => ("t_connection", 1),
            14 => ("t_connection", 0),
            _ => ("center", 0),
        }
    }

    /// Resolve one layer name to a sprite in this
    /// atlas: the name itself, else its tile entry's
    /// fg primary (bg names are entry ids, e.g.
    /// `field`), else the entry's layers fg primary.
    fn resolve_layer_name<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        if self.uvs.contains_key(name) {
            return Some(name);
        }
        if let Some(target) = self.tile_sprites.get(name) {
            if self.uvs.contains_key(target) {
                return Some(target.as_str());
            }
        }
        let fg = self.tile_layers.get(name)?.fg.first()?;
        if self.uvs.contains_key(fg) {
            Some(fg.as_str())
        } else {
            None
        }
    }

    /// Draw-order sprite names for one tile id (M5
    /// MenuGrid cell): bg first, then the fg variant
    /// the neighbour mask selects (multitile subtile /
    /// rotates list; east-west flow picks the E
    /// rotation, otherwise the primary/N rotation —
    /// the sim publishes no oter rotation, declared).
    /// `fallback_id` is tried when `tile_id` has no
    /// entry/sprite (the declared fallback chain;
    /// looks_like is baked into the pack tables by the
    /// voxelizer). None = no sprite: glyph fallback.
    pub fn resolve_cell_layers(
        &self,
        tile_id: &str,
        fallback_id: Option<&str>,
        neighbors: i32,
    ) -> Option<Vec<String>> {
        for id in [Some(tile_id), fallback_id].into_iter().flatten() {
            if id.is_empty() {
                continue;
            }
            if let Some(entry) = self.tile_layers.get(id) {
                let mut out: Vec<String> = Vec::new();
                let (sub, fg_names) = if entry.multitile && neighbors >= 0 {
                    let (sub_id, idx) = Self::multitile_pick(neighbors);
                    match entry.additional.get(sub_id) {
                        Some(sub) => {
                            let fg = sub
                                .fg
                                .get(idx)
                                .or_else(|| sub.fg.first())
                                .cloned()
                                .into_iter()
                                .collect::<Vec<_>>();
                            (Some(sub), fg)
                        }
                        None => (None, entry.fg.clone()),
                    }
                } else if entry.rotates && entry.fg.len() >= 2 {
                    // E-W flow (river) / E-facing: index
                    // 1; otherwise primary (faceN/north).
                    let ew = neighbors >= 0
                        && neighbors & 0b1010 != 0
                        && neighbors & 0b0101 == 0;
                    let idx = if ew { 1 } else { 0 };
                    (
                        None,
                        entry
                            .fg
                            .get(idx)
                            .cloned()
                            .into_iter()
                            .collect::<Vec<_>>(),
                    )
                } else {
                    (None, entry.fg.iter().take(1).cloned().collect())
                };
                let bg = sub
                    .and_then(|s| s.bg.as_deref())
                    .or(entry.bg.as_deref());
                if let Some(bg) = bg {
                    if let Some(name) = self.resolve_layer_name(bg) {
                        out.push(name.to_string());
                    }
                }
                for fg in &fg_names {
                    if let Some(name) = self.resolve_layer_name(fg) {
                        out.push(name.to_string());
                    }
                }
                if !out.is_empty() {
                    return Some(out);
                }
                continue;
            }
            if let Some(name) = self.resolve(id) {
                return Some(vec![name.to_string()]);
            }
        }
        None
    }

    /// Crop one sprite's pixels out of the packed atlas image.
    pub fn sprite_image(&self, name: &str) -> Option<RgbaImage> {
        let uv = self.uvs.get(name)?;
        if uv.x + uv.width > self.image.width() || uv.y + uv.height > self.image.height() {
            return None;
        }
        Some(
            image::imageops::crop_imm(&self.image, uv.x, uv.y, uv.width, uv.height).to_image(),
        )
    }

    /// Write this atlas back out in the voxelizer's format
    /// (`sprites.json` + `sprites.png`) — used by the fixture so the
    /// load path is exercised against real files, not just memory.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let list: Vec<&SpriteUv> = self.uvs.values().collect();
        std::fs::write(
            dir.join("sprites.json"),
            serde_json::to_string_pretty(&list).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        self.image
            .save(dir.join("sprites.png"))
            .map_err(|e| e.to_string())?;
        if !self.tile_layers.is_empty() {
            std::fs::write(
                dir.join("tile_layers.json"),
                serde_json::to_string_pretty(&self.tile_layers).unwrap(),
            )
            .map_err(|e| e.to_string())?;
        }
        if !self.tile_sprites.is_empty() {
            std::fs::write(
                dir.join("tile_sprites.json"),
                serde_json::to_string_pretty(&self.tile_sprites).unwrap(),
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------
// Fixture atlas (tests + headless captures)
// ---------------------------------------------------------------------

fn put(img: &mut RgbaImage, x: u32, y: u32, c: [u8; 4]) {
    if x < img.width() && y < img.height() {
        img.put_pixel(x, y, image::Rgba(c));
    }
}

fn fill_rect(img: &mut RgbaImage, x0: u32, y0: u32, w: u32, h: u32, c: [u8; 4]) {
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            put(img, x, y, c);
        }
    }
}

/// Deterministic in-crate fixture atlas. Deliberately includes:
/// * a standard 32x32 creature (`mon_zombie`) with transparent corners,
/// * overlay layers (`overlay_jacket`, `overlay_jeans`,
///   `overlay_knife`) that only cover part of the base,
/// * an oversized sprite (`mon_hulk`, 64x64, offset (-16,-32) — the
///   UltiCa `large` geometry from plan §8),
/// * a soft-edged sprite (`mon_ghost`) whose border pixels are
///   semi-transparent over a bright color — the dark-halo probe,
/// * item sprites (`item_rock`, `item_crowbar`) and a second creature
///   (`mon_skeleton`) for the variety pass.
///
/// There is deliberately NO player sprite here (Joey's call,
/// 2026-11-24: do not invent sprites). The avatar's art is the
/// tileset's own — the `player_male` entry's fg (`skin_brown_m`
/// in UltiCa) plus its gear overlays — and it resolves through
/// `tile_sprites` in the real atlas. A fixture stand-in would
/// only ever prove the fixture.
pub fn fixture_atlas() -> SpriteAtlas {
    // Shelf-pack by hand at fixed positions (deterministic).
    // Layout (atlas 256 wide): zombie 0,0 32x32; jacket 32,0; jeans
    // 64,0; knife 96,0; skeleton 128,0; rock 160,0; crowbar 192,0;
    // ghost 224,0; hulk 0,32 64x64.
    let mut img = RgbaImage::new(256, 128);
    let mut uvs = Vec::new();
    let mut add = |uv: SpriteUv| uvs.push(uv);

    // mon_zombie: green humanoid block, transparent corners.
    fill_rect(&mut img, 4, 2, 24, 28, [70, 140, 60, 255]);
    fill_rect(&mut img, 10, 2, 12, 10, [90, 160, 80, 255]); // head
    add(SpriteUv { name: "mon_zombie".into(), x: 0, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // overlay_jacket: torso only.
    fill_rect(&mut img, 32 + 6, 12, 20, 12, [40, 60, 160, 255]);
    add(SpriteUv { name: "overlay_jacket".into(), x: 32, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // overlay_jeans: legs only.
    fill_rect(&mut img, 64 + 8, 24, 16, 8, [30, 30, 90, 255]);
    add(SpriteUv { name: "overlay_jeans".into(), x: 64, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // overlay_knife: small held item at the right side.
    fill_rect(&mut img, 96 + 26, 14, 4, 10, [200, 200, 210, 255]);
    add(SpriteUv { name: "overlay_knife".into(), x: 96, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // mon_skeleton: pale, thinner.
    fill_rect(&mut img, 128 + 8, 2, 16, 28, [220, 215, 200, 255]);
    add(SpriteUv { name: "mon_skeleton".into(), x: 128, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // item_rock / item_crowbar: small ground items.
    fill_rect(&mut img, 160 + 10, 20, 12, 8, [120, 115, 110, 255]);
    add(SpriteUv { name: "item_rock".into(), x: 160, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    fill_rect(&mut img, 192 + 4, 22, 24, 4, [150, 60, 40, 255]);
    add(SpriteUv { name: "item_crowbar".into(), x: 192, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // mon_ghost: bright white core, semi-transparent bright border.
    // If sampling/blending were done on straight (non-premultiplied)
    // colors against a dark clear, the border would fringe dark.
    fill_rect(&mut img, 224, 0, 32, 32, [255, 255, 255, 110]);
    fill_rect(&mut img, 224 + 6, 6, 20, 20, [250, 250, 255, 255]);
    add(SpriteUv { name: "mon_ghost".into(), x: 224, y: 0, width: 32, height: 32, offset_x: 0, offset_y: 0, sheet: "normal.png".into() });
    // mon_hulk: oversized 64x64, offset (-16,-32) (UltiCa `large`).
    fill_rect(&mut img, 8, 32 + 6, 48, 58, [100, 60, 140, 255]);
    fill_rect(&mut img, 20, 32, 24, 16, [120, 80, 160, 255]);
    add(SpriteUv { name: "mon_hulk".into(), x: 0, y: 32, width: 64, height: 64, offset_x: -16, offset_y: -32, sheet: "large.png".into() });
    SpriteAtlas::from_parts(img, uvs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atlas_with(entries: &[(&str, &str)]) -> SpriteAtlas {
        // entries: tile-entry id -> sprite name; sprites are
        // 1x1 uvs named by the sprite name.
        let mut uvs = Vec::new();
        let mut tile_sprites = BTreeMap::new();
        for (i, (entry, sprite)) in entries.iter().enumerate() {
            tile_sprites.insert(entry.to_string(), sprite.to_string());
            if !uvs.iter().any(|u: &SpriteUv| u.name == *sprite) {
                uvs.push(SpriteUv {
                    name: sprite.to_string(),
                    x: i as u32,
                    y: 0,
                    width: 1,
                    height: 1,
                    offset_x: 0,
                    offset_y: 0,
                    sheet: "test.png".into(),
                });
            }
        }
        let mut atlas = SpriteAtlas::from_parts(RgbaImage::new(16, 16), uvs);
        atlas.tile_sprites = tile_sprites;
        atlas
    }

    /// Lab-capture regression (2026-12-24): overlay ids arrive
    /// in the game's first-candidate form
    /// (`overlay_male_worn_<item>_var_<variant>`, as
    /// `cata_tiles::find_overlay_looks_like` constructs them).
    /// When the pack carries only the genderless entry, or
    /// only the base (no variant) entry, resolution must fall
    /// back in the game's order — gendered variant, genderless
    /// variant, gendered base, genderless base — instead of
    /// dropping the layer (the pink/naked player).
    #[test]
    fn resolve_overlay_gender_and_variant_fallback() {
        let atlas = atlas_with(&[
            ("overlay_worn_socks", "socks_sprite"),
            ("overlay_male_worn_pants", "pants_m_sprite"),
            ("overlay_worn_pants_var_black", "pants_black_sprite"),
        ]);
        // Genderless-only entry serves a gendered request.
        assert_eq!(
            atlas.resolve("overlay_male_worn_socks"),
            Some("socks_sprite")
        );
        // Variant present only genderless: beats gendered base
        // (the game tries both variant forms before base).
        assert_eq!(
            atlas.resolve("overlay_male_worn_pants_var_black"),
            Some("pants_black_sprite")
        );
        // Variant absent everywhere: gendered base.
        assert_eq!(
            atlas.resolve("overlay_male_worn_pants_var_blue"),
            Some("pants_m_sprite")
        );
        // Nothing anywhere: still missing, never invented.
        assert_eq!(atlas.resolve("overlay_male_worn_nope"), None);
    }

    /// Live-emitters regression (2026-12-26): an active-form
    /// item (`flashlight_on`, `heavy_flashlight_on`) has no
    /// overlay entry of its own in UltiCa and no `looks_like`
    /// in the game data, so the wielded layer dropped whole
    /// and the player held nothing. The pack carries the
    /// base form's overlay (`overlay_wielded_flashlight`);
    /// resolution falls back to it by stripping the active
    /// `_on` suffix — the transform-pair convention — after
    /// the gender/variant candidates.
    #[test]
    fn resolve_overlay_active_form_falls_back_to_base() {
        let atlas = atlas_with(&[("overlay_wielded_flashlight", "flashlight_wielded")]);
        assert_eq!(
            atlas.resolve("overlay_male_wielded_flashlight_on"),
            Some("flashlight_wielded")
        );
        assert_eq!(
            atlas.resolve("overlay_female_wielded_flashlight_on"),
            Some("flashlight_wielded")
        );
        // The off form still resolves to itself, and an active
        // form with no base overlay anywhere stays missing.
        assert_eq!(
            atlas.resolve("overlay_male_wielded_flashlight"),
            Some("flashlight_wielded")
        );
        assert_eq!(atlas.resolve("overlay_male_wielded_nope_on"), None);
    }
}
