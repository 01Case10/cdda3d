//! Slice 2 gates (frustum plan §3, D2=A — decided 2026-12-07):
//! one-shot RT captures prune the tree to the camera frustum,
//! the live cached path keeps the full tree.
//!
//! The oracle in every GPU test is the cached path
//! (`render_rt_frame_cached`, which passes `None` and builds
//! the full tree): a pruned one-shot frame must be
//! pixel-identical to it, with fewer leaves / nodes and a
//! smaller build time. That comparison is what makes the gates
//! fail on the unpruned stub (culled == 0, leaves equal) and
//! pass only when the prune really runs.
//!
//! Expected culled counts are the Slice 0 audit's
//! (`frustum-slice0-audit-2026-12-07.md` §1, 16:9 aspect):
//! default 138, yaw 0/90 138, yaw 180 111, yaw 270 117,
//! zoomed-out (d160) 78 — over the full 144-chunk city. The
//! audit's counts assume 3-level columns (height 9), so the
//! city tests seat `cutaway_z = 2`, which shows all three city
//! levels; the default cutaway (1) hides the roof level and
//! would give different counts. Untextured throughout: no
//! UltiCa table is needed for the prune (flat resolver
//! colours), and pixel identity does not need textures.
//!
//! Slow on lavapipe (each city tree build is seconds): the yaw
//! test shares one cache across cameras — the cached path
//! never rebuilds on a camera move, which is itself part of
//! the proof — so it pays one unpruned build + one pruned
//! build per camera instead of two builds per camera.

use std::path::PathBuf;
use std::sync::Mutex;

use engine::camera::OrbitCamera;
use engine::capture::{CaptureArgs, RendererKind};
use engine::frustum::{ChunkAabb, Frustum};
use engine::rt::{
    prune_world_to_frustum, render_rt_frame, render_rt_frame_cached, voxel_world_levels,
};
use engine::wire::WireScene;
use glam::Vec3;
use mesher::fine::FINE;
use mesher::scale::WorldScale;
use sim::{DefRegistry, Scene, World};
use treebuild::world::{VoxelCell, VoxelWorld};

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .ok()?;
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("frustum-rt-gate"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()
    })
}

/// The engine camera `render_frame` / `render_rt_frame` will
/// use for these args (mirrors the frame's own construction in
/// `frame::capture_camera`).
fn cam_for(args: &CaptureArgs) -> OrbitCamera {
    let mut camera = OrbitCamera::new(Vec3::new(args.camera_target.0, 1.0, -args.camera_target.1));
    camera.yaw_deg = args.yaw_deg;
    camera.pitch_deg = args.pitch_deg;
    camera.distance = args.distance;
    camera.clamp();
    camera
}

fn frustum_for(args: &CaptureArgs) -> Frustum {
    let aspect = args.size.0 as f32 / args.size.1 as f32;
    Frustum::from_camera(&cam_for(args), aspect)
}

/// The wire city (144 chunks, 3 levels), optionally with the
/// snapshot lighting the live path seats. No textures: the
/// coarse path renders the resolver's flat colours, which is
/// all pixel identity needs.
fn city_args(with_lighting: bool) -> CaptureArgs {
    let root = root();
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene =
        Scene::load_file(&root.join("crates/sim/scenes/city.toml")).expect("city scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let mut wire =
        WireScene::from_wire(&defs, &snap, &engine::wire::palette_resolver(&defs), None);
    if with_lighting {
        let lit = engine::frame::LightingScene::from_snapshot(&snap, wire.min_game_z);
        wire = wire.with_companions(None, Some(lit));
    }
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Rt;
    args.size = (320, 180);
    // 2 shows all three city levels (see the module docs);
    // the default cutaway (1) hides the roof level.
    args.cutaway_z = 2;
    args.textures = None;
    args.lighting = wire.lighting.clone();
    args.wire = Some(wire);
    args.camera_target = (2.0, 141.0);
    args.yaw_deg = 45.0;
    args.pitch_deg = 45.0;
    args.distance = 28.0;
    args
}

fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &engine::rt::RtFrameOut,
) -> Vec<u8> {
    let (img, _) =
        engine::frame::readback_rgba(device, queue, &frame.color, frame.size).expect("readback");
    img.as_raw().clone()
}

fn mismatched_pixels(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "frames must be the same size");
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

fn builds(cache: &Option<engine::rt::RtSceneCache>) -> usize {
    cache.as_ref().map(|c| c.build_count()).unwrap_or(0)
}

/// Chunks the frustum keeps, over the 12x12 city grid at 3
/// levels — the Slice 0 audit's count, recomputed with the
/// shipped `Frustum`/`ChunkAabb` (slice 1's code, already
/// gated there, so this is a precondition check, not a second
/// frustum test).
fn kept_chunks(args: &CaptureArgs) -> Vec<[i32; 2]> {
    let frustum = frustum_for(args);
    let scale = WorldScale::default();
    let mut kept = Vec::new();
    for cx in 0..12 {
        for cy in 0..12 {
            let (min, max) = ChunkAabb::for_chunk([cx, cy], 3, scale);
            if frustum.intersects_aabb(min, max) {
                kept.push([cx, cy]);
            }
        }
    }
    kept
}

// ----------------------------------------------------------------
// The prune helper, no GPU: same chunk set for coarse and fine.

/// The Slice 1 yaw-0 city camera (target = player tile
/// (2,141)): keeps exactly the six south-edge chunks
/// [0..2]x[10..11] (slice 1's `y_z_sign_regression_yaw0`).
fn yaw0_city_frustum() -> Frustum {
    let cam = OrbitCamera::new(Vec3::new(2.0, 1.0, -141.0));
    Frustum::from_camera(&cam, 16.0 / 9.0)
}

fn cell() -> VoxelCell {
    VoxelCell::new([1.0, 0.0, 0.0], 1)
}

#[test]
fn prune_helper_keeps_same_chunk_set_for_coarse_and_fine() {
    let frustum = yaw0_city_frustum();
    let scale = WorldScale::default();
    // Coarse world: cells in kept chunk [1,11], culled chunks
    // [11,11] and [0,0].
    let mut coarse = VoxelWorld::new();
    coarse.set([15, 138, 0], cell());
    coarse.set([15, 138, 8], cell());
    coarse.set([137, 138, 0], cell());
    coarse.set([5, 5, 0], cell());
    assert_eq!(voxel_world_levels(&coarse), 3, "max z 8 is level 3");
    let culled = prune_world_to_frustum(&mut coarse, &frustum, 3, scale, false, false);
    assert_eq!(culled, 2, "chunks [11,11] and [0,0] are culled");
    assert_eq!(coarse.len(), 2, "only the [1,11] cells survive");
    assert!(coarse.get([15, 138, 0]).is_some());
    assert!(coarse.get([15, 138, 8]).is_some());

    // Fine world: cells in the same two chunk kinds — the
    // containing tile's chunk (`pos / FINE / 12`).
    let mut fine = VoxelWorld::new();
    fine.set([15 * FINE + 5, 138 * FINE + 5, 10], cell());
    fine.set([137 * FINE + 5, 138 * FINE + 5, 10], cell());
    let fine_culled = prune_world_to_frustum(&mut fine, &frustum, 3, scale, true, true);
    assert_eq!(
        fine_culled, 1,
        "the fine world loses exactly the culled chunk"
    );
    assert_eq!(fine.len(), 1, "only the [1,11] fine cell survives");
    assert!(
        fine.get([15 * FINE + 5, 138 * FINE + 5, 10]).is_some(),
        "the kept chunk's fine cell survives"
    );

    // Same chunk set, both worlds: the kept chunks agree.
    let kept_coarse: std::collections::HashSet<[i32; 2]> = coarse
        .iter()
        .map(|(p, _)| [p[0].div_euclid(12), p[1].div_euclid(12)])
        .collect();
    let kept_fine: std::collections::HashSet<[i32; 2]> = fine
        .iter()
        .map(|(p, _)| {
            [
                p[0].div_euclid(FINE * 12),
                p[1].div_euclid(FINE * 12),
            ]
        })
        .collect();
    assert_eq!(
        kept_coarse, kept_fine,
        "coarse and fine prunes must keep the same chunk set"
    );
}

#[test]
fn prune_helper_empty_prune_keeps_the_world() {
    let frustum = yaw0_city_frustum();
    let scale = WorldScale::default();
    // Every cell is in a culled chunk: pruning would empty the
    // world, so the helper must keep everything (build_tree
    // errors on an empty flatten — plan §5).
    let mut world = VoxelWorld::new();
    world.set([137, 138, 0], cell());
    world.set([5, 5, 0], cell());
    let culled = prune_world_to_frustum(&mut world, &frustum, 3, scale, false, false);
    assert_eq!(culled, 0, "an emptying prune falls back to the full world");
    assert_eq!(world.len(), 2, "the world is untouched by the fallback");
    assert_eq!(voxel_world_levels(&VoxelWorld::new()), 0, "empty world, 0 levels");
}

#[test]
fn prune_helper_fine_world_may_empty() {
    let frustum = yaw0_city_frustum();
    let scale = WorldScale::default();
    // The fine world's only chunks are both culled: unlike the
    // coarse world, an empty fine world is a valid answer (no
    // fine tree), so the prune empties it instead of falling
    // back — this is the gate-(iv) case, caught by the first
    // version of this helper, whose fallback kept the floating
    // fine tree.
    let mut fine = VoxelWorld::new();
    fine.set([137 * FINE + 5, 138 * FINE + 5, 10], cell());
    fine.set([5 * FINE + 5, 5 * FINE + 5, 10], cell());
    let culled = prune_world_to_frustum(&mut fine, &frustum, 3, scale, true, true);
    assert_eq!(culled, 2, "both fine chunks are culled");
    assert!(fine.is_empty(), "the fine world empties when every prop chunk is culled");
}

// ----------------------------------------------------------------
// Gate (i): city, default camera, unlit.

#[test]
fn city_default_camera_pruned_matches_unpruned() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    let args = city_args(false);
    assert_eq!(
        kept_chunks(&args).len(),
        6,
        "default camera must keep 6/144 chunks (slice 0)"
    );

    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let unpruned = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
        .expect("cached frame");
    assert_eq!(builds(&cache), 1);
    assert_eq!(
        unpruned.culled_chunks, 0,
        "the cached path builds the full tree"
    );

    let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum_for(&args)))
        .expect("pruned frame");
    eprintln!(
        "city default: unpruned leaves={} nodes={} build_ms={:.1}; pruned leaves={} nodes={} build_ms={:.1} culled={}",
        unpruned.leaves,
        unpruned.nodes,
        unpruned.build_ms,
        pruned.leaves,
        pruned.nodes,
        pruned.build_ms,
        pruned.culled_chunks,
    );
    assert_eq!(
        mismatched_pixels(
            &pixels(&device, &queue, &pruned),
            &pixels(&device, &queue, &unpruned)
        ),
        0,
        "pruned vs unpruned must be 0 mismatched pixels"
    );
    assert_eq!(
        pruned.culled_chunks, 138,
        "default camera must cull 138/144 chunks (slice 0)"
    );
    assert!(
        pruned.leaves < unpruned.leaves,
        "pruned leaves ({}) must drop below unpruned ({})",
        pruned.leaves,
        unpruned.leaves
    );
    assert!(
        pruned.nodes < unpruned.nodes,
        "pruned nodes ({}) must drop below unpruned ({})",
        pruned.nodes,
        unpruned.nodes
    );
    // build_ms is reported, not asserted: it covers the world
    // build + variant prep (identical work on both paths) as
    // well as the tree build, and on this VM its run-to-run
    // noise (unpruned observed 214–807 ms, pruned 139–222 ms
    // across runs; debug build, shared vCPU) exceeds the
    // tree-build saving — the hard assertion flipped once in
    // three full runs while pixels / culled / leaves / nodes
    // were stable every time. The deterministic tree-size win
    // is the leaves/nodes drop above (-96.8% / -96.7% here,
    // past the slice-0 95.8% chunk fraction). The plan's
    // gate-(i) wording ("build_ms drops by the slice-0
    // fraction") is unachievable as literally stated for this
    // metric; a hard build_ms gate wants the tree build timed
    // separately from the world build, which is a metric
    // change, not this slice.
}

// ----------------------------------------------------------------
// Gate (ii): four yaws + max zoom-out, unlit.

#[test]
fn city_yaws_and_zoom_out_pruned_match_unpruned() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    let base = city_args(false);
    // (name, yaw, distance, expected culled) — slice 0 §1.
    let cameras: [(&str, f32, f32, usize); 5] = [
        ("yaw 0", 0.0, 28.0, 138),
        ("yaw 90", 90.0, 28.0, 138),
        ("yaw 180", 180.0, 28.0, 111),
        ("yaw 270", 270.0, 28.0, 117),
        ("zoomed out d160", 45.0, 160.0, 78),
    ];
    // One cache for all cameras: the cached path never rebuilds
    // on a camera move (build_count stays 1), so the unpruned
    // reference is one build, not one per camera.
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    for (name, yaw, distance, want_culled) in cameras {
        let mut args = base.clone();
        args.yaw_deg = yaw;
        args.distance = distance;
        assert_eq!(
            144 - kept_chunks(&args).len(),
            want_culled,
            "{name}: kept-chunk precondition (slice 0)"
        );
        let unpruned = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
            .expect("cached frame");
        assert_eq!(builds(&cache), 1, "{name}: a camera move must not rebuild");
        let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum_for(&args)))
            .expect("pruned frame");
        eprintln!(
            "city {name}: unpruned leaves={} nodes={}; pruned leaves={} nodes={} culled={}",
            unpruned.leaves, unpruned.nodes, pruned.leaves, pruned.nodes, pruned.culled_chunks,
        );
        assert_eq!(
            mismatched_pixels(
                &pixels(&device, &queue, &pruned),
                &pixels(&device, &queue, &unpruned)
            ),
            0,
            "{name}: pruned vs unpruned must be 0 mismatched pixels"
        );
        assert_eq!(
            pruned.culled_chunks, want_culled,
            "{name}: culled chunks (slice 0)"
        );
        assert!(
            pruned.leaves < unpruned.leaves,
            "{name}: pruned leaves must drop"
        );
        assert!(
            pruned.nodes < unpruned.nodes,
            "{name}: pruned nodes must drop"
        );
    }
}

// ----------------------------------------------------------------
// Gate (i) on the realistic path: snapshot lighting seated.

#[test]
fn city_lit_capture_pruned_matches_unpruned() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    let args = city_args(true);
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let unpruned = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
        .expect("cached frame");
    let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum_for(&args)))
        .expect("pruned frame");
    eprintln!(
        "city lit default: unpruned leaves={} nodes={} build_ms={:.1}; pruned leaves={} nodes={} build_ms={:.1} culled={}",
        unpruned.leaves,
        unpruned.nodes,
        unpruned.build_ms,
        pruned.leaves,
        pruned.nodes,
        pruned.build_ms,
        pruned.culled_chunks,
    );
    assert_eq!(
        mismatched_pixels(
            &pixels(&device, &queue, &pruned),
            &pixels(&device, &queue, &unpruned)
        ),
        0,
        "lit: pruned vs unpruned must be 0 mismatched pixels"
    );
    // With lighting the BLANK mask already drops unseen chunks
    // before the prune, so the prunable set is smaller than the
    // unlit 138 — the count is reported, not pinned, but the
    // prune must still remove something and shrink the tree.
    assert!(
        pruned.culled_chunks > 0,
        "lit: the prune must still cull chunks"
    );
    assert!(
        pruned.leaves < unpruned.leaves,
        "lit: pruned leaves must drop"
    );
    assert!(
        pruned.nodes < unpruned.nodes,
        "lit: pruned nodes must drop"
    );
}

// ----------------------------------------------------------------
// Gate (iii): the live cached path never prunes — pan after a
// build and the frame still contains geometry that was
// off-screen at build time.

#[test]
fn live_cache_pan_after_build_shows_no_holes() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    let base = city_args(true);
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    // Build at the default camera (yaw 45, facing off-map from
    // the SW corner — only 6 chunks in view).
    let first = render_rt_frame_cached(&device, &queue, &base, None, None, &mut cache)
        .expect("cached build frame");
    assert_eq!(builds(&cache), 1);
    assert_eq!(
        first.culled_chunks, 0,
        "the live build is the full tree, never pruned"
    );
    let first_px = pixels(&device, &queue, &first);

    // Pan into the city: target the centre, yaw 180 (looking
    // north into the city — 33 chunks in view at the SW corner,
    // 55 from the centre, per slice 0). Most of that geometry
    // was off-screen at build time: a stale pruned tree would
    // show holes here.
    let mut panned = base.clone();
    panned.camera_target = (72.0, 72.0);
    panned.yaw_deg = 180.0;
    let cached = render_rt_frame_cached(&device, &queue, &panned, None, None, &mut cache)
        .expect("cached panned frame");
    assert_eq!(
        builds(&cache),
        1,
        "panning must trace from the held scene, not rebuild — a camera in the cache key fails here"
    );
    assert_eq!(
        cached.culled_chunks, 0,
        "the held tree stays whole after the pan"
    );
    let cached_px = pixels(&device, &queue, &cached);
    assert_ne!(
        cached_px, first_px,
        "the pan must actually show new content"
    );
    // The oracle is the one-shot render at the panned camera
    // (pruned with the panned frustum): equality proves the
    // held full tree contains everything the pruned tree does.
    let oneshot = render_rt_frame(&device, &queue, &panned, Some(&frustum_for(&panned)))
        .expect("one-shot panned frame");
    eprintln!(
        "live pan: cached leaves={} nodes={}; one-shot leaves={} nodes={} culled={}",
        cached.leaves, cached.nodes, oneshot.leaves, oneshot.nodes, oneshot.culled_chunks,
    );
    assert_eq!(
        mismatched_pixels(&cached_px, &pixels(&device, &queue, &oneshot)),
        0,
        "a panned cached frame must match the one-shot render — holes from a stale pruned tree fail here"
    );
}

// ----------------------------------------------------------------
// Gate (iv): the fine-props two-tree path.

/// Sample-scene fixture props args. Placements (frame.rs
/// `PropScene::fixture`): bookcase (5,4), counter (7,4),
/// fridge (9,4), table (6,6) in chunk [0,0]; tank (15,5) in
/// chunk [1,0].
fn props_args() -> CaptureArgs {
    let mut args = CaptureArgs::default();
    args.snapshot = "sample-scene".into();
    args.renderer = RendererKind::Rt;
    args.size = (320, 180);
    args.cutaway_z = 1;
    args.fine_props = true;
    args.camera_target = (6.0, 6.0);
    args.yaw_deg = 45.0;
    args.pitch_deg = 45.0;
    args.distance = 28.0;
    args
}

#[test]
fn fine_props_culled_chunk_leaves_no_fine_tree() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    // Zoomed in on the far chunk [1,1], looking south (yaw 0):
    // the prop chunks [0,0] and [1,0] are behind the camera.
    let mut args = props_args();
    args.camera_target = (18.0, 18.0);
    args.yaw_deg = 0.0;
    args.distance = 2.0;
    let frustum = frustum_for(&args);
    let scale = WorldScale::default();
    for prop_chunk in [[0, 0], [1, 0]] {
        let (min, max) = ChunkAabb::for_chunk(prop_chunk, 2, scale);
        assert!(
            !frustum.intersects_aabb(min, max),
            "precondition: prop chunk {prop_chunk:?} must be culled at this camera"
        );
    }
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let unpruned = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
        .expect("cached frame");
    assert!(
        unpruned.fine_leaves > 0,
        "the unpruned scene must carry a fine tree (fine_leaves={})",
        unpruned.fine_leaves
    );
    let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum)).expect("pruned frame");
    eprintln!(
        "props culled: unpruned fine_leaves={} fine_nodes={}; pruned fine_leaves={} fine_nodes={} culled={}",
        unpruned.fine_leaves,
        unpruned.fine_nodes,
        pruned.fine_leaves,
        pruned.fine_nodes,
        pruned.culled_chunks,
    );
    assert_eq!(
        pruned.fine_leaves, 0,
        "a prop whose coarse tile is culled must leave no floating fine tree"
    );
    assert_eq!(
        pruned.fine_nodes, 0,
        "no fine leaves means no fine nodes"
    );
    assert_eq!(
        mismatched_pixels(
            &pixels(&device, &queue, &pruned),
            &pixels(&device, &queue, &unpruned)
        ),
        0,
        "props culled: pruned vs unpruned must be 0 mismatched pixels"
    );
}

#[test]
fn fine_props_default_camera_matches_unpruned() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    // Default camera keeps all 4 sample chunks (slice 0): the
    // prune is a no-op here, so the fine tree must be identical.
    let args = props_args();
    assert_eq!(kept_chunks_sample(&args), 4, "default camera keeps all 4 chunks");
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let unpruned = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
        .expect("cached frame");
    let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum_for(&args)))
        .expect("pruned frame");
    eprintln!(
        "props default: unpruned fine_leaves={}; pruned fine_leaves={} culled={}",
        unpruned.fine_leaves, pruned.fine_leaves, pruned.culled_chunks,
    );
    assert_eq!(
        pruned.culled_chunks, 0,
        "no sample chunk is culled at the default camera"
    );
    assert_eq!(
        pruned.fine_leaves, unpruned.fine_leaves,
        "the fine tree must be identical when nothing is culled"
    );
    assert_eq!(
        mismatched_pixels(
            &pixels(&device, &queue, &pruned),
            &pixels(&device, &queue, &unpruned)
        ),
        0,
        "props default: pruned vs unpruned must be 0 mismatched pixels"
    );
}

/// Kept chunks over the 2x2 sample grid at 2 levels.
fn kept_chunks_sample(args: &CaptureArgs) -> usize {
    let frustum = frustum_for(args);
    let scale = WorldScale::default();
    let mut kept = 0;
    for cx in 0..2 {
        for cy in 0..2 {
            let (min, max) = ChunkAabb::for_chunk([cx, cy], 2, scale);
            if frustum.intersects_aabb(min, max) {
                kept += 1;
            }
        }
    }
    kept
}

// ----------------------------------------------------------------
// Empty-prune edge case (plan §5): a camera that sees no chunk
// at all must still present a sky frame, not panic.

#[test]
fn empty_prune_falls_back_to_sky_frame() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("SKIP frustum_rt_gate: no wgpu adapter available");
        return;
    };
    // Looking straight down at empty ground far outside the
    // map: the frustum's ground disc is ~17 tiles around
    // (200,200), so no city chunk is in view.
    let mut args = city_args(false);
    args.camera_target = (200.0, 200.0);
    args.pitch_deg = 85.0;
    args.distance = 28.0;
    assert_eq!(
        kept_chunks(&args).len(),
        0,
        "precondition: this camera must keep no chunk"
    );
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let unpruned = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
        .expect("cached frame");
    let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum_for(&args)))
        .expect("pruned frame must render, not panic on an empty world");
    assert_eq!(
        pruned.culled_chunks, 0,
        "an emptying prune falls back to the full tree"
    );
    assert_eq!(
        mismatched_pixels(
            &pixels(&device, &queue, &pruned),
            &pixels(&device, &queue, &unpruned)
        ),
        0,
        "the fallback frame must match the unpruned sky frame"
    );
}
