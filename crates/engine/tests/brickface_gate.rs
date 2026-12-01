//! Brick-face gate (plan brick-face-fence-gap P0a/P1, Joey's
//! D1-A/D2-A): a wall face must sample the depiction matching
//! its own orientation to the wall segment — flank faces the
//! frontal facade (edge variant 1, the "ew" sprite), end faces
//! the end-on depiction (edge variant 0 for edge cells; the
//! direction-matched end_piece layer for stub ends).
//!
//! This gate RENDERS through the production wire path (sim
//! scene -> snapshot -> WireScene -> run_capture) in BOTH
//! renderers against a hermetic fixture table whose variant
//! layers are distinct solid colours:
//!
//! - edge[0] "ns"  = orange  (the end-on drawing)
//! - edge[1] "ew"  = green   (the frontal facade)
//! - corner[*]     = magenta
//! - t_connection  = white
//! - end_piece[n,e,s,w] = four distinguishable cyans/blues
//! - unconnected   = blue
//! - center        = yellow
//!
//! On the pre-fix base every face of a cell samples the one
//! per-cell layer, so an N-S run's broad flanks render ORANGE
//! (the end-on drawing) — the failure Joey reported ("the
//! brick is better but still does not look like vertical
//! bricks"). The flank assertions below fail there and pass
//! once per-face depiction selection lands; the end-face and
//! isolated assertions are controls that must pass on both.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use engine::wire::WireScene;
use proto::{SnapshotT, TileDefsT};
use sim::{DefRegistry, Scene, World};

const TILE: u32 = 8;

// Fixture layer colours (see header).
const COL_TOP: [u8; 4] = [90, 90, 90, 255];
const COL_BASE_SIDE: [u8; 4] = [220, 30, 30, 255];
const COL_BOTTOM: [u8; 4] = [40, 40, 40, 255];
const COL_CENTER: [u8; 4] = [230, 210, 30, 255];
const COL_CORNER: [u8; 4] = [210, 30, 200, 255];
const COL_EDGE_NS: [u8; 4] = [240, 140, 20, 255];
const COL_EDGE_EW: [u8; 4] = [30, 200, 30, 255];
const COL_END_N: [u8; 4] = [30, 190, 200, 255];
const COL_END_E: [u8; 4] = [40, 140, 250, 255];
const COL_END_S: [u8; 4] = [200, 190, 120, 255];
const COL_END_W: [u8; 4] = [110, 50, 190, 255];
const COL_TEE: [u8; 4] = [235, 235, 235, 255];
const COL_UNCONN: [u8; 4] = [0, 0, 255, 255];
const COL_PAVE: [u8; 4] = [120, 120, 120, 255];

fn write_fixture(dir: &std::path::Path) {
    let blocks = dir.join("blocks");
    std::fs::create_dir_all(&blocks).unwrap();
    std::fs::write(
        dir.join("blocks.json"),
        format!(r#"{{"format":"png-layers","tile_size":{TILE},"layer_count":22}}"#),
    )
    .unwrap();
    // Layer map: 0 top, 1 base side, 2 bottom, 3 center,
    // 4..7 corner[nw,ne,se,sw], 8 edge ns, 9 edge ew,
    // 10..13 end_piece[n,e,s,w], 14..17 t_connection[n,e,s,w],
    // 18 unconnected, 19..21 pavement top/side/bottom.
    std::fs::write(
        dir.join("materials.json"),
        r#"[
 {"id":"t_brick_wall","resolved_id":"t_brick_wall","resolution":"exact","material_index":0,"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":3,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":true,"subtile_layers":{"center":3,"corner":[4,5,6,7],"edge":[8,9],"end_piece":[10,11,12,13],"t_connection":[14,15,16,17],"unconnected":18}},
 {"id":"t_pavement","resolved_id":"t_pavement","resolution":"exact","material_index":1,"top_layer":19,"side_layer":20,"bottom_layer":21,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{}}
]"#,
    )
    .unwrap();
    let colors: [[u8; 4]; 22] = [
        COL_TOP, COL_BASE_SIDE, COL_BOTTOM, COL_CENTER,
        COL_CORNER, COL_CORNER, COL_CORNER, COL_CORNER,
        COL_EDGE_NS, COL_EDGE_EW,
        COL_END_N, COL_END_E, COL_END_S, COL_END_W,
        COL_TEE, COL_TEE, COL_TEE, COL_TEE,
        COL_UNCONN, COL_PAVE, COL_PAVE, COL_PAVE,
    ];
    for (i, c) in colors.iter().enumerate() {
        image::RgbaImage::from_pixel(TILE, TILE, image::Rgba(*c))
            .save(blocks.join(format!("layer_{i:04}.png")))
            .unwrap();
    }
}

fn fixture_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("engine_brickface_gate_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_fixture(&dir);
    dir
}

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

/// The brick yard: an E-W run, an N-S run, an L corner, a T,
/// a two-cell stub (two end_piece cells) and one isolated
/// wall, on pavement. Coordinates per the test's camera table.
fn yard_scene() -> String {
    let mut grid = vec![vec!['.'; 36]; 36];
    let mut wall = |x: usize, y: usize| grid[y][x] = '#';
    for x in 3..=7 {
        wall(x, 3); // E-W run, row 3
    }
    for y in 2..=6 {
        wall(28, y); // N-S run, column 28
    }
    for (x, y) in [(3, 10), (3, 11), (3, 12), (4, 12), (5, 12)] {
        wall(x, y); // L corner, corner cell (3,12)
    }
    for x in 3..=7 {
        wall(x, 16); // T bar, junction (5,16)
    }
    wall(5, 17);
    wall(5, 18); // T stem (south)
    wall(12, 10);
    wall(13, 10); // stub pair: (12,10) connects E, (13,10) connects W
    wall(20, 16); // isolated
    let rows: Vec<String> = grid
        .iter()
        .map(|r| format!("  \"{}\"", r.iter().collect::<String>()))
        .collect();
    format!(
        "name = \"brickface_yard\"\nseed = 1\ntime = \"noon\"\nweather = \"clear\"\nview_origin = [0, 0, 0]\nview_radius = 60\nenvironment = true\nemit_outside = true\n\n[z0]\nlegend = {{ \"#\" = \"t_brick_wall\", \".\" = \"t_pavement\" }}\nmap = [\n{},\n]\n",
        rows.join(",\n")
    )
}

fn sim_side() -> (TileDefsT, SnapshotT) {
    let reg = DefRegistry::load(&defs_path()).expect("sim registry loads");
    let scene = Scene::parse(&yard_scene()).expect("yard scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("sim world builds");
    let snap = world.snapshot(&reg);
    (reg.tiledefs().clone(), snap)
}

/// Classify a rendered pixel into a fixture-layer signature
/// by dominant channels (invariant to the uniform per-face
/// shading both renderers apply).
fn classify(p: [u8; 3]) -> &'static str {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    if g - r > 45 && g - b > 45 {
        "facade-green"
    } else if r - g > 45 && g - b > 35 {
        "endon-orange"
    } else if mx - mn < 28 && mn > 105 {
        "tee-white"
    } else if r - b > 90 && g - b > 70 && r - g < 45 && b < 95 {
        "center-yellow"
    } else if b >= 80 && r - b > 10 && g - b > 10 && (r - g).abs() < 30 {
        "end-s"
    } else if r - g > 80 && b - g > 60 && r > 100 && b > 100 {
        "corner-magenta"
    } else if b - r > 40 && b - g > 60 && r > 40 {
        "end-w"
    } else if g - r > 60 && b - r > 60 && g > 90 && g - b > -70 {
        "end-n"
    } else if g - b < -70 && b - r > 60 && g > 55 {
        "end-e"
    } else if b - r > 60 && b - g > 60 && g < 45 {
        "unconnected-blue"
    } else if r - g > 45 && r - b > 40 {
        "base-red"
    } else {
        "other"
    }
}

/// Capture one face-on view and return the majority signature
/// of the 5x5 patch at the face-band sample point.
fn face_signature(
    scene: &WireScene,
    renderer: RendererKind,
    textures: &std::path::Path,
    target: (f32, f32),
    yaw: f32,
    tag: &str,
) -> Option<(&'static str, [u8; 3])> {
    let out = std::env::temp_dir().join(format!(
        "brickface_gate_{}_{}_{}.png",
        std::process::id(),
        match renderer {
            RendererKind::Raster => "raster",
            RendererKind::Rt => "rt",
        },
        tag
    ));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".to_string();
    args.wire = Some(scene.clone());
    args.renderer = renderer;
    args.textures = Some(textures.to_path_buf());
    args.size = (320, 180);
    args.cutaway_z = 0;
    // Aim at the tile's centre, not its corner: the raw
    // target is the tile's NW top corner, which leaves a
    // one-tile face off-centre in the frame.
    args.camera_target = (target.0 + 0.5, target.1 + 0.5);
    args.yaw_deg = yaw;
    args.pitch_deg = 25.0;
    args.distance = 8.0;
    args.out = out.clone();
    match run_capture(&args) {
        Ok(_) => {}
        Err(CaptureError::NoAdapter) => return None,
        Err(e) => panic!("capture {tag} failed: {e}"),
    }
    let img = image::open(&out).expect("capture png").to_rgba8();
    // The capture camera aims at the target tile's TOP edge
    // (follow-target height is the level top), so the wall
    // face hangs above the image centre: sample at 40%
    // height, the middle of the face band at this
    // distance/pitch (verified against the base renders).
    let (cx, cy) = (img.width() / 2, (img.height() as f32 * 0.42) as u32);
    let mut counts: Vec<(&'static str, u32)> = Vec::new();
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let p = img.get_pixel(
                (cx as i32 + dx) as u32,
                (cy as i32 + dy) as u32,
            );
            let sig = classify([p[0], p[1], p[2]]);
            match counts.iter_mut().find(|(s, _)| *s == sig) {
                Some((_, n)) => *n += 1,
                None => counts.push((sig, 1)),
            }
        }
    }
    counts.sort_by_key(|(_, n)| *n);
    let c = img.get_pixel(cx, cy);
    Some((counts.last().unwrap().0, [c[0], c[1], c[2]]))
}

#[test]
fn brick_faces_sample_their_own_orientation() {
    let textures = fixture_dir();
    let (defs, snap) = sim_side();
    let scene = WireScene::from_wire(&defs, &snap, &engine::wire::palette_resolver(&defs), None);

    // (tag, target tile, yaw, expected signature, why)
    // Yaw: 0 = eye north looking south, 90 = eye east looking
    // west, 180 = eye south looking north, 270 = eye west.
    let cases: &[(&str, (f32, f32), f32, &str, &str)] = &[
        // N-S run flanks: the broad faces of the city street
        // walls. Pre-fix these render endon-orange.
        ("ns_flank_e", (28.0, 4.0), 90.0, "facade-green", "N-S run east flank is a broad face"),
        ("ns_flank_w", (28.0, 4.0), 270.0, "facade-green", "N-S run west flank is a broad face"),
        // E-W run flanks (controls: facade on both code paths).
        ("ew_flank_s", (5.0, 3.0), 180.0, "facade-green", "E-W run south flank"),
        ("ew_flank_n", (5.0, 3.0), 0.0, "facade-green", "E-W run north flank"),
        // Run END faces: a finite run's end cell is an
        // end_piece (one connection); its end face keeps the
        // direction-matched end_piece layer (D2-A controls).
        ("run_end_e", (7.0, 3.0), 90.0, "end-w", "E-W run east end (cell connects W)"),
        ("run_end_n", (28.0, 2.0), 0.0, "end-s", "N-S run north end (cell connects S)"),
        ("stem_end_s", (5.0, 18.0), 180.0, "end-n", "T stem end (cell connects N)"),
        // Corner cell (3,12), connects N+E: exposed S and W
        // faces are flanks (D1-A: facade, not the corner art).
        ("corner_s", (3.0, 12.0), 180.0, "facade-green", "corner south face is a flank"),
        ("corner_w", (3.0, 12.0), 270.0, "facade-green", "corner west face is a flank"),
        // T junction (5,16), connects E+W+S: exposed N face.
        ("tee_n", (5.0, 16.0), 0.0, "facade-green", "T junction north face is a flank"),
        // Stub ends keep their direction-matched end_piece
        // layer (D2-A controls).
        ("stub_end_e", (13.0, 10.0), 90.0, "end-w", "stub (13,10) connects W; its east end face"),
        ("stub_end_w", (12.0, 10.0), 270.0, "end-e", "stub (12,10) connects E; its west end face"),
        // Stub FLANKS take the facade (D1-A).
        ("stub_flank_s", (13.0, 10.0), 180.0, "facade-green", "stub south flank"),
        // Isolated wall keeps unconnected on every face.
        ("isolated_s", (20.0, 16.0), 180.0, "unconnected-blue", "isolated wall face"),
    ];

    // Collect every mismatch before asserting, so one run
    // shows the full failure surface (both renderers, all
    // faces) instead of stopping at the first bad face.
    let mut failures: Vec<String> = Vec::new();
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let mut ran = false;
        for (tag, target, yaw, want, why) in cases {
            let Some((got, px)) =
                face_signature(&scene, renderer, &textures, *target, *yaw, tag)
            else {
                continue;
            };
            ran = true;
            if got != *want {
                failures.push(format!(
                    "{renderer:?} {tag}: {why} — expected {want}, centre patch classified {got} (centre pixel {px:?})"
                ));
            }
        }
        if !ran {
            eprintln!("SKIP brick_faces on {renderer:?}: no GPU adapter");
        }
    }
    assert!(
        failures.is_empty(),
        "brick face orientation failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
