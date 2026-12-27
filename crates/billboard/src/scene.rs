//! Fake-data scenes for the gates, mirroring the protocol shapes
//! (`Entity` / `SubmapBlock` top-item data) the way Phase 2's fake
//! house mirrored snapshots. Real entities arrive with Phase 3/4
//! wiring; the shapes here are field-for-field the wire shapes.

use std::rc::Rc;

use glam::Vec3;

use crate::atlas::SpriteAtlas;
use crate::composite::{game_draw_order, CompositeCache, Facing, Signature};
use crate::instance::{
    entity_instance, item_instances, shadow_for, sort_back_to_front, FakeEntity, FakeItemTiles,
    ShadowInstance, TILE_PIXEL_SIZE,
};
use crate::render::Camera;

/// A fully built frame's billboard data: the packed composite
/// texture image, the instances into it, and the shadows.
///
/// `packed` is reference-counted: the cached build returns the
/// same image the pack holds, so the engine can skip the GPU
/// re-upload while the signatures are unchanged (E1, slice 4).
pub struct BuiltFrame {
    pub packed: Rc<image::RgbaImage>,
    pub instances: Vec<crate::instance::BillboardInstance>,
    pub shadows: Vec<ShadowInstance>,
}

/// Compose every entity (through the cache), pack the composites,
/// and generate sorted instances + shadows for `camera`.
pub fn build_frame(
    atlas: &SpriteAtlas,
    entities: &[FakeEntity],
    camera: &Camera,
    time_s: f32,
) -> BuiltFrame {
    let eye = camera.eye();
    let mut cache = CompositeCache::new();
    build_frame_with_cache(&mut cache, atlas, entities, camera, time_s).0
}

/// The cache-hoisted core of [`build_frame`]: composes through
/// the caller's cache (hits for repeated signatures) and packs
/// fresh every call. Returns the built frame plus the pack
/// rects, so [`build_frame_cached`] can store them without
/// re-packing. [`build_frame_cached`] adds the packed-image
/// reuse on top of this.
fn build_frame_with_cache(
    cache: &mut CompositeCache,
    atlas: &SpriteAtlas,
    entities: &[FakeEntity],
    camera: &Camera,
    time_s: f32,
) -> (BuiltFrame, Vec<[f32; 4]>) {
    let eye = camera.eye();
    let mut composites = Vec::new();
    let mut per_entity = Vec::new();
    for e in entities {
        let (comp, _missing) = cache.get_or_compose_with_glow(atlas, &e.sprite_id, &e.overlays, e.facing, e.held_glow);
        per_entity.push(comp.clone());
    }
    for c in &per_entity {
        composites.push(c.as_ref());
    }
    let (packed, rects) = crate::render::pack_composites(&composites);
    let mut instances = Vec::new();
    let mut shadows = Vec::new();
    for (e, (comp, rect)) in entities.iter().zip(per_entity.iter().zip(&rects)) {
        instances.push(entity_instance(e, comp, *rect, eye, time_s, TILE_PIXEL_SIZE));
        if let Some(s) = shadow_for(e, comp, TILE_PIXEL_SIZE) {
            shadows.push(s);
        }
    }
    sort_back_to_front(&mut instances);
    (
        BuiltFrame {
            packed: Rc::new(packed),
            instances,
            shadows,
        },
        rects,
    )
}

/// Session-scoped billboard state (E1, slice 4): the composite
/// cache plus the last packed atlas, keyed by the entity
/// signature list. A still frame reuses both — no re-compose,
/// no re-pack, no GPU re-upload — and a changed frame
/// re-composes only the signatures that changed (the cache
/// still serves the rest).
#[derive(Default)]
pub struct BillboardPack {
    /// The composite cache, hoisted out of per-frame
    /// `build_frame` (it used to be created fresh every call,
    /// so caching only helped within one frame).
    pub cache: CompositeCache,
    packed: Option<(Rc<image::RgbaImage>, Vec<[f32; 4]>, Vec<Signature>)>,
}

impl BillboardPack {
    pub fn new() -> Self {
        Self::default()
    }
}

/// The cached build: like [`build_frame`], but the composite
/// cache and the packed atlas live in `pack` across frames.
/// When the entity signature list (sprite + overlays + facing,
/// in order) is unchanged, the packed image is the same `Rc`
/// as last frame — the engine skips the GPU re-upload on that
/// signal. Instances + shadows still rebuild per frame (they
/// carry the camera-relative sort, the walk bob, and the time);
/// that work is small next to a compose + pack + upload.
pub fn build_frame_cached(
    pack: &mut BillboardPack,
    atlas: &SpriteAtlas,
    entities: &[FakeEntity],
    camera: &Camera,
    time_s: f32,
) -> BuiltFrame {
    let sigs: Vec<Signature> = entities
        .iter()
        .map(|e| Signature {
            sprite_ids: game_draw_order(&e.sprite_id, &e.overlays),
            facing: e.facing,
            glow: e.held_glow.map(|g| {
                [
                    (g[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            }),
        })
        .collect();
    if let Some((packed, rects, cached_sigs)) = &pack.packed {
        if *cached_sigs == sigs {
            let eye = camera.eye();
            let mut instances = Vec::new();
            let mut shadows = Vec::new();
            // Re-resolve the composites for the instance build:
            // the cache holds them by signature, so this is all
            // hits and creates nothing.
            for (e, rect) in entities.iter().zip(rects.iter()) {
                let (comp, _missing) =
                    pack.cache
                        .get_or_compose_with_glow(
                            atlas,
                            &e.sprite_id,
                            &e.overlays,
                            e.facing,
                            e.held_glow,
                        );
                instances.push(entity_instance(e, &comp, *rect, eye, time_s, TILE_PIXEL_SIZE));
                if let Some(s) = shadow_for(e, &comp, TILE_PIXEL_SIZE) {
                    shadows.push(s);
                }
            }
            sort_back_to_front(&mut instances);
            return BuiltFrame {
                packed: packed.clone(),
                instances,
                shadows,
            };
        }
    }
    let (built, rects) = build_frame_with_cache(&mut pack.cache, atlas, entities, camera, time_s);
    pack.packed = Some((built.packed.clone(), rects, sigs));
    built
}

/// The gate 6.11 zombie crowd: zombies (some with equipment
/// overlays, one facing LEFT) in front of the wall, one behind the
/// wall visible only through the window, a hulk beside the wall,
/// a ghost (soft edges), skeletons, and an item pile.
pub fn crowd_entities() -> Vec<FakeEntity> {
    let mut v = Vec::new();
    let mut z1 = FakeEntity::creature(1, "mon_zombie", [3, 4, 0]);
    z1.overlays = vec!["overlay_jacket".into(), "overlay_jeans".into()];
    v.push(z1);
    v.push(FakeEntity::creature(2, "mon_zombie", [4, 4, 0]));
    let mut z3 = FakeEntity::creature(3, "mon_zombie", [5, 5, 0]);
    z3.overlays = vec!["overlay_jacket".into(), "overlay_knife".into()];
    z3.facing = Facing::Left;
    v.push(z3);
    v.push(FakeEntity::creature(4, "mon_skeleton", [7, 4, 0]));
    v.push(FakeEntity::creature(5, "mon_skeleton", [8, 5, 0]));
    // Behind the back wall (game y = -1 row is north of the wall at
    // y=0): world z = +0.5, visible only through the window hole.
    v.push(FakeEntity::creature(6, "mon_zombie", [6, -1, 0]));
    // Fully hidden behind the wall — must NOT appear in the render.
    v.push(FakeEntity::creature(7, "mon_skeleton", [2, -1, 0]));
    v.push(FakeEntity::creature(8, "mon_hulk", [9, 4, 0]));
    v.push(FakeEntity::creature(9, "mon_ghost", [2, 5, 0]));
    let mut under = FakeEntity::creature(10, "mon_zombie", [10, 4, 0]);
    under.under_roof = true; // shadow suppressed (gate 6.8)
    v.push(under);
    v
}

/// Item piles for the crowd scene (uppermost item per tile).
pub fn crowd_items() -> FakeItemTiles {
    let mut t = FakeItemTiles::empty([2, 3, 0]);
    t.set(1, 1, "item_rock", 3);
    t.set(2, 1, "item_crowbar", 1);
    t.set(6, 2, "item_rock", 7);
    t
}

/// Item instances for the crowd scene, addressed into the raw
/// fixture atlas (items have no overlays, so no packing needed).
pub fn crowd_item_instances(atlas: &SpriteAtlas, camera: &Camera) -> Vec<crate::instance::BillboardInstance> {
    item_instances(&crowd_items(), atlas, camera.eye())
}

/// `n` zombies on a grid — the gate 6.10 stress crowd.
pub fn stress_entities(n: usize) -> Vec<FakeEntity> {
    let mut v = Vec::with_capacity(n);
    for i in 0..n {
        let x = (i % 50) as i32;
        let y = 3 + (i / 50) as i32 % 40;
        let sprite = if i % 7 == 0 { "mon_skeleton" } else { "mon_zombie" };
        v.push(FakeEntity::creature(i as u64, sprite, [x, y, 0]));
    }
    v
}

/// A camera that sees the whole stress grid.
pub fn stress_camera() -> Camera {
    Camera { target: Vec3::new(25.0, 0.0, -22.0), yaw_deg: 180.0, pitch_deg: 50.0, distance: 60.0 }
}
