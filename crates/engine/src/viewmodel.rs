//! First-person held-item viewmodel.
//!
//! Presentation (Joey 2026-12-30): bottom-right UI-icon
//! look — the wielded overlay sprite, whole canvas,
//! opaque-anchored lower-right. The centred flat
//! side-sprite seating (held-item plan v1,
//! ~/workspace/user/files/cdda3d_first-person_held-item_view_0_9oga.md)
//! was built and REJECTED by Joey the same day: the item
//! sprites were not drawn to sit mid-screen. Centre
//! seating returns ONLY with the plan's redrawn
//! first-person weapon sprites phase ("Redraw the weapon
//! sprites" — sprites meant to sit in the middle of the
//! screen); that is the explicit gate for re-centring.
//!
//! Infrastructure kept for that phase, none of which
//! changes the icon look: this module, the
//! `composite_post_ui` draw stage (menus cover it, no TAA
//! ghosting), the "Show held item" Options row, look-mode
//! hide, tile tint / held_glow, id parsing and the lookup
//! structure. Lookup order for the icon presentation:
//! 1. the wielded overlay (`overlay_<gender>_wielded_<id>`,
//!    the pre-plan sprite — exact previous look),
//! 2. the item's own sprite, only where the overlay is
//!    missing from the pack (previously drew nothing),
//! 3. a first-person sprite (`fp_viewmodel_<id>` [AD
//!    naming; none exist — the redraw phase seats them and
//!    reorders this lookup then]),
//! 4. nothing, with one log line per missing id.
//! Unarmed draws nothing. Per-item overrides
//! (`assets/viewmodel.json`) are inert by default: no file
//! ships, flip defaults OFF (previous look unmirrored),
//! scale 1, offset 0 — the loader stays for the redraw
//! phase's tuning.
//!
//! Later plan phases NOT started: redrawn FP weapon
//! sprites (the re-centring gate), voxel depth, walk bob /
//! swap motion, attack recoil/swing.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, OnceLock};

use billboard::atlas::{SpriteAtlas, SpriteUv};
use billboard::instance::FakeEntity;

use crate::fp_effects::is_own_entity;

/// The wielded overlay id on the player's own entity, if
/// any: the first overlay containing `_wielded_` (the wire
/// shape is `overlay_<gender>_wielded_<item>`, sim
/// `world.rs`). Read from the seated scene's entity list,
/// NOT the FP retain-filtered draw list (the player's own
/// billboard is removed there, plan "What the code already
/// gives us"). `None` = empty hands, or no player entity
/// seated — both draw nothing.
pub fn wielded_overlay_id(entities: &[FakeEntity]) -> Option<&str> {
    entities
        .iter()
        .find(|e| is_own_entity(e))?
        .overlays
        .iter()
        .find(|o| o.contains("_wielded_"))
        .map(|o| o.as_str())
}

/// The item id inside a wielded overlay id:
/// `overlay_male_wielded_glock_19` -> `glock_19`,
/// `overlay_female_wielded_knife_combat_var_x` keeps its
/// variant suffix (atlas resolve strips `_var_`/`_on`).
/// Genderless `overlay_wielded_<id>` (the pack's own form)
/// parses too. Anything else is `None`.
pub fn wielded_item_id(overlay_id: &str) -> Option<&str> {
    for prefix in [
        "overlay_male_wielded_",
        "overlay_female_wielded_",
        "overlay_wielded_",
    ] {
        if let Some(id) = overlay_id.strip_prefix(prefix) {
            return (!id.is_empty()).then_some(id);
        }
    }
    None
}

/// Which lookup step seated the sprite (report/tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewmodelSource {
    /// The wielded overlay — the icon presentation sprite.
    Overlay,
    /// The item's own sprite (overlay missing from pack).
    Item,
    /// `fp_viewmodel_<id>` — none exist yet (redraw phase).
    FirstPerson,
}

/// Resolve the viewmodel sprite for a wielded overlay id,
/// in icon-presentation lookup order (module docs).
/// `None` = nothing to draw; the
/// caller logs once per missing id ([`log_missing_once`]).
pub fn resolve_viewmodel<'a>(
    atlas: &'a SpriteAtlas,
    overlay_id: &str,
) -> Option<(&'a SpriteUv, ViewmodelSource)> {
    let item_id = wielded_item_id(overlay_id)?;
    if let Some(uv) = atlas.get_resolved(overlay_id) {
        return Some((uv, ViewmodelSource::Overlay));
    }
    if let Some(uv) = atlas.get_resolved(item_id) {
        return Some((uv, ViewmodelSource::Item));
    }
    let fp_id = format!("fp_viewmodel_{item_id}");
    atlas
        .get_resolved(&fp_id)
        .map(|uv| (uv, ViewmodelSource::FirstPerson))
}

/// One log line per missing item id per process (plan:
/// "Nothing, with one log line per missing id" — a held
/// unknown item must not spam every frame).
pub fn log_missing_once(item_id: &str) {
    static LOGGED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let logged = LOGGED.get_or_init(|| Mutex::new(HashSet::new()));
    if logged
        .lock()
        .expect("viewmodel log lock")
        .insert(item_id.to_string())
    {
        eprintln!("voxel-engine: no held-item sprite for '{item_id}' (item, overlay and fp_viewmodel all missing)");
    }
}

/// Per-item seating override (`assets/viewmodel.json`):
/// every field optional, absent = the default icon
/// seating (unmirrored, no rotation, no offset, scale 1).
/// Inert by default: no overrides file ships.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewmodelOverride {
    /// Mirror horizontally. Default false: the previous
    /// icon look is unmirrored (mirror-by-default was the
    /// rejected centred seating's rule).
    pub flip: bool,
    /// Rotation in degrees, clockwise on screen, about
    /// the anchor point (frame centre-x, bottom edge —
    /// inert at the default 0).
    pub rotation_deg: f32,
    /// Offset as frame fractions [x right, y down].
    pub offset: [f32; 2],
    /// Size multiplier over the variant fraction.
    pub scale: f32,
}

impl Default for ViewmodelOverride {
    fn default() -> Self {
        ViewmodelOverride {
            flip: false,
            rotation_deg: 0.0,
            offset: [0.0, 0.0],
            scale: 1.0,
        }
    }
}

/// Parse the overrides file: a JSON object keyed by item
/// id, each value an object with any of `flip` (bool),
/// `rotation_deg` (number), `offset` ([x, y] numbers),
/// `scale` (number). Malformed entries are skipped, never
/// fatal — a hand-edited file must not wedge the frame.
pub fn parse_overrides(text: &str) -> BTreeMap<String, ViewmodelOverride> {
    let mut out = BTreeMap::new();
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text)
    else {
        return out;
    };
    for (id, value) in map {
        let Some(obj) = value.as_object() else {
            continue;
        };
        let mut o = ViewmodelOverride::default();
        if let Some(flip) = obj.get("flip").and_then(|v| v.as_bool()) {
            o.flip = flip;
        }
        if let Some(rot) = obj.get("rotation_deg").and_then(|v| v.as_f64()) {
            o.rotation_deg = rot as f32;
        }
        if let Some(off) = obj.get("offset").and_then(|v| v.as_array()) {
            if off.len() == 2 {
                o.offset = [
                    off[0].as_f64().unwrap_or(0.0) as f32,
                    off[1].as_f64().unwrap_or(0.0) as f32,
                ];
            }
        }
        if let Some(scale) = obj.get("scale").and_then(|v| v.as_f64()) {
            if scale > 0.0 {
                o.scale = scale as f32;
            }
        }
        out.insert(id, o);
    }
    out
}

/// The override for one item id, from the process-cached
/// overrides file (`CDDA_VOXEL_VIEWMODEL_JSON`, else
/// `assets/viewmodel.json` relative to the working
/// directory; absent file = all defaults).
pub fn override_for(item_id: &str) -> ViewmodelOverride {
    static OVERRIDES: OnceLock<BTreeMap<String, ViewmodelOverride>> = OnceLock::new();
    let map = OVERRIDES.get_or_init(|| {
        let path = std::env::var("CDDA_VOXEL_VIEWMODEL_JSON")
            .unwrap_or_else(|_| "assets/viewmodel.json".to_string());
        std::fs::read_to_string(&path)
            .map(|text| parse_overrides(&text))
            .unwrap_or_default()
    });
    map.get(item_id).copied().unwrap_or_default()
}

/// Held-item size variants: CANVAS height as a
/// fraction of frame height (whole-canvas scaling, the
/// pre-plan icon look). The wielded canvas is the full
/// body canvas (32x36 in UltiCa) with the item itself
/// occupying roughly a third of it, so even `Large` keeps
/// the depicted item at a hand-held icon scale.
/// `CDDA_VOXEL_FP_HELD_VARIANT=small|medium|large`
/// seats the variant for captures; default `Small`
/// (Joey's pick, 2026-12-30: "Do the small").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldItemVariant {
    Small,
    Medium,
    Large,
}

impl HeldItemVariant {
    pub fn height_frac(self) -> f32 {
        match self {
            HeldItemVariant::Small => 0.28,
            HeldItemVariant::Medium => 0.42,
            HeldItemVariant::Large => 0.58,
        }
    }

    /// Parse a variant name; anything unrecognised
    /// (including unset/empty) is the default, `Small`
    /// (Joey's pick, 2026-12-30).
    pub fn parse(name: &str) -> Self {
        match name {
            "medium" => HeldItemVariant::Medium,
            "large" => HeldItemVariant::Large,
            _ => HeldItemVariant::Small,
        }
    }

    pub fn from_env() -> Self {
        Self::parse(
            &std::env::var("CDDA_VOXEL_FP_HELD_VARIANT").unwrap_or_default(),
        )
    }
}

/// Screen rect `[x, y, w, h]` in pixels for the held-item
/// canvas [AD]: the pre-plan bottom-right UI-icon seating
/// (Joey 2026-12-30, restored after the centred seating
/// was rejected pending redrawn FP sprites). The wielded
/// canvas is mostly transparent (the item occupies
/// roughly a third of it, seated where the hand would
/// be), so the rect anchors the canvas's OPAQUE region —
/// `opaque` is its bbox `[x0, y0, x1, y1]` in canvas
/// pixels — to the lower-right: opaque right edge inset
/// 4% of frame width, opaque bottom inset 2% of frame
/// height. Aspect preserved, canvas width capped at 45%
/// of frame width. A per-item override (inert by
/// default) may scale/shift/mirror; with the default
/// override this is exactly the b9d0de18 formula. When
/// mirrored, the opaque region lands at the mirrored
/// canvas position, so the anchor seats against that.
pub fn held_item_rect(
    size: (u32, u32),
    sprite_px: (u32, u32),
    opaque: [u32; 4],
    variant: HeldItemVariant,
    over: &ViewmodelOverride,
) -> [f32; 4] {
    let (fw, fh) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (sw, sh) = (sprite_px.0.max(1) as f32, sprite_px.1.max(1) as f32);
    let aspect = sw / sh;
    let mut h = fh * variant.height_frac() * over.scale;
    let mut w = h * aspect;
    let max_w = fw * 0.45;
    if w > max_w {
        w = max_w;
        h = w / aspect;
    }
    let scale = w / sw;
    let opaque_right = if over.flip {
        sw - opaque[0] as f32
    } else {
        opaque[2] as f32
    };
    let x = fw * (0.96 + over.offset[0]) - opaque_right * scale;
    let y = fh * (0.98 + over.offset[1]) - opaque[3] as f32 * scale;
    [x, y, w, h]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(id: u64, sprite: &str, overlays: Vec<&str>) -> FakeEntity {
        let mut e = FakeEntity::creature(id, sprite, [5, 5, 0]);
        e.overlays = overlays.into_iter().map(|s| s.to_string()).collect();
        e
    }

    #[test]
    fn wielded_id_parsing() {
        // Male / female / genderless, variant and _on
        // suffixes kept for atlas resolve to strip.
        assert_eq!(wielded_item_id("overlay_male_wielded_glock_19"), Some("glock_19"));
        assert_eq!(
            wielded_item_id("overlay_female_wielded_knife_combat"),
            Some("knife_combat")
        );
        assert_eq!(wielded_item_id("overlay_wielded_crowbar"), Some("crowbar"));
        assert_eq!(
            wielded_item_id("overlay_male_wielded_knife_cleaver_var_knife_meat_cleaver"),
            Some("knife_cleaver_var_knife_meat_cleaver")
        );
        assert_eq!(
            wielded_item_id("overlay_male_wielded_flashlight_on"),
            Some("flashlight_on")
        );
        // Unarmed / worn / empty: no item.
        assert_eq!(wielded_item_id("overlay_male_worn_jacket"), None);
        assert_eq!(wielded_item_id("overlay_male_wielded_"), None);
        assert_eq!(wielded_item_id("glock_19"), None);
    }

    #[test]
    fn wielded_overlay_found_only_on_own_entity() {
        let player = entity(
            1,
            "player_male",
            vec!["overlay_male_worn_jacket", "overlay_male_wielded_crowbar"],
        );
        let zombie = entity(2, "mon_zombie", vec!["overlay_male_wielded_knife_combat"]);
        assert_eq!(
            wielded_overlay_id(&[zombie.clone(), player]),
            Some("overlay_male_wielded_crowbar")
        );
        // Empty hands / no player: nothing drawn.
        let bare = entity(1, "player_female", vec![]);
        assert_eq!(wielded_overlay_id(&[bare]), None);
        assert_eq!(wielded_overlay_id(&[zombie]), None);
        assert_eq!(wielded_overlay_id(&[]), None);
    }

    #[test]
    fn lookup_order_overlay_then_item_then_fp_then_nothing() {
        // Fixture atlas: overlay_knife canvas exists;
        // tile_sprites maps the wielded overlay onto it.
        let mut atlas = billboard::atlas::fixture_atlas();
        atlas.tile_sprites.insert(
            "overlay_male_wielded_knife_combat".to_string(),
            "overlay_knife".to_string(),
        );
        // Icon presentation: the wielded overlay wins,
        // even when an item sprite also exists (exact
        // pre-plan look).
        atlas.tile_sprites.insert(
            "knife_combat".to_string(),
            "overlay_jacket".to_string(),
        );
        let (uv, source) =
            resolve_viewmodel(&atlas, "overlay_male_wielded_knife_combat").expect("overlay");
        assert_eq!(source, ViewmodelSource::Overlay);
        assert_eq!(uv.name, "overlay_knife");
        // Overlay missing from the pack: item sprite is
        // the fallback (previously drew nothing).
        let (uv, source) =
            resolve_viewmodel(&atlas, "overlay_female_wielded_knife_combat").expect("item");
        assert_eq!(source, ViewmodelSource::Item);
        assert_eq!(uv.name, "overlay_jacket");
        // fp_viewmodel_ is last until the redraw phase
        // reorders the lookup (none in the real pack yet).
        atlas.tile_sprites.insert(
            "fp_viewmodel_knife_combat".to_string(),
            "overlay_jeans".to_string(),
        );
        let (_, source) =
            resolve_viewmodel(&atlas, "overlay_female_wielded_knife_combat").expect("item");
        assert_eq!(source, ViewmodelSource::Item, "fp sprite does not pre-empt icon look");
        // Unknown item, no overlay: nothing.
        assert!(resolve_viewmodel(&atlas, "overlay_male_wielded_no_such_item_xyz").is_none());
        // _on fallback rides atlas resolve on the item
        // fallback: flashlight_on with only the base item
        // sprite seated and no overlay in the pack.
        atlas
            .tile_sprites
            .insert("flashlight".to_string(), "overlay_knife".to_string());
        let (_, source) =
            resolve_viewmodel(&atlas, "overlay_female_wielded_flashlight_on").expect("_on");
        assert_eq!(source, ViewmodelSource::Item);
    }

    #[test]
    fn overrides_parse_and_default() {
        let map = parse_overrides(
            r#"{"glock_19":{"flip":true,"rotation_deg":-8,"offset":[0.05,-0.02],"scale":1.2},
                "crowbar":{},
                "broken":"nope",
                "bad_scale":{"scale":-1}}"#,
        );
        let g = map["glock_19"];
        assert!(g.flip);
        assert_eq!(g.rotation_deg, -8.0);
        assert_eq!(g.offset, [0.05, -0.02]);
        assert_eq!(g.scale, 1.2);
        assert_eq!(map["crowbar"], ViewmodelOverride::default());
        assert!(!map["crowbar"].flip, "unmirrored by default (icon look)");
        assert!(!map.contains_key("broken"), "malformed skipped");
        assert_eq!(map["bad_scale"].scale, 1.0, "non-positive scale ignored");
        assert!(parse_overrides("not json").is_empty());
        assert!(parse_overrides("[]").is_empty());
    }

    #[test]
    fn held_variant_default_is_small() {
        // Joey's pick (2026-12-30): small is the default;
        // medium/large remain selectable by name.
        assert_eq!(HeldItemVariant::parse(""), HeldItemVariant::Small);
        assert_eq!(HeldItemVariant::parse("small"), HeldItemVariant::Small);
        assert_eq!(HeldItemVariant::parse("medium"), HeldItemVariant::Medium);
        assert_eq!(HeldItemVariant::parse("large"), HeldItemVariant::Large);
        assert_eq!(HeldItemVariant::parse("bogus"), HeldItemVariant::Small);
        assert_eq!(HeldItemVariant::Small.height_frac(), 0.28);
    }

    #[test]
    fn held_item_rect_bottom_right_icon_seating() {
        // 1280x720, wielded canvas 32x36, opaque bbox
        // [8,14,20,23], medium = canvas height 0.42 of
        // frame height (whole-canvas scaling, pre-plan).
        let over = ViewmodelOverride::default();
        let [x, y, w, h] =
            held_item_rect((1280, 720), (32, 36), [8, 14, 20, 23], HeldItemVariant::Medium, &over);
        assert!((h - 720.0 * 0.42).abs() < 0.01, "canvas height fraction: {h}");
        assert!((w - h * 32.0 / 36.0).abs() < 0.01, "aspect preserved");
        let scale = w / 32.0;
        // Opaque right edge inset 4% of frame width,
        // opaque bottom inset 2% of frame height — the
        // b9d0de18 icon seating, NOT centred.
        assert!((x + 20.0 * scale - 1280.0 * 0.96).abs() < 0.01, "right inset");
        assert!((y + 23.0 * scale - 720.0 * 0.98).abs() < 0.01, "bottom inset");
        assert!(x > 640.0, "seated right of centre, not Doom-centred: x={x}");
        // Variants order by canvas size.
        let small =
            held_item_rect((1280, 720), (32, 36), [8, 14, 20, 23], HeldItemVariant::Small, &over);
        let large =
            held_item_rect((1280, 720), (32, 36), [8, 14, 20, 23], HeldItemVariant::Large, &over);
        assert!((small[3] - 720.0 * 0.28).abs() < 0.01);
        assert!((large[3] - 720.0 * 0.58).abs() < 0.01);
        // Canvas width caps at 45% of frame width.
        let wide =
            held_item_rect((640, 720), (128, 32), [0, 0, 128, 32], HeldItemVariant::Large, &over);
        assert!((wide[2] - 640.0 * 0.45).abs() < 0.01, "canvas width cap");
        // Override scale/offset/flip ride the seating
        // (inert by default; opt-in tuning only).
        let over2 = ViewmodelOverride {
            flip: true,
            scale: 0.5,
            offset: [-0.1, -0.05],
            ..Default::default()
        };
        let [x2, y2, w2, h2] =
            held_item_rect((1280, 720), (32, 36), [8, 14, 20, 23], HeldItemVariant::Medium, &over2);
        assert!((h2 - 720.0 * 0.42 * 0.5).abs() < 0.01, "override scale");
        let scale2 = w2 / 32.0;
        // Mirrored: opaque right lands at canvas x 32-8=24.
        assert!((x2 + 24.0 * scale2 - 1280.0 * 0.86).abs() < 0.01, "override offset x (flipped)");
        assert!((y2 + 23.0 * scale2 - 720.0 * 0.93).abs() < 0.01, "override offset y");
    }
}
