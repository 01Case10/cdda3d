//! Composer render for the synthesized helicopter rotor
//! (Joey 2026-12-08): real fork prototype layouts
//! composed through `compose_vehicle` with real Ultica
//! sprite colours, rendered iso/side/front/top panels.
//! NOT an engine capture. Usage:
//!   cargo run -p voxelizer --example heli_rotor_render -- \
//!     <prototype-id> <out-prefix>
//! Reads fork-src/ (vehicle + vehiclepart JSON) and
//! assets/ultica_run1/ (materials.json + sprite layers)
//! relative to the repo root; writes
//! <out-prefix>-{iso,side,front,top}.png. A 1.75 m
//! scale figure stands beside the nose.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use voxelizer::vehicle::{compose_vehicle, PartSpot, VehicleLayout};

fn read_json_dir(dir: &Path) -> Vec<serde_json::Value> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            out.extend(items);
        }
    }
    out
}

fn layout_for(root: &Path, vid: &str) -> VehicleLayout {
    let json = root.join("fork-src/cdda/data/json");
    let mut defs: HashMap<String, serde_json::Value> = HashMap::new();
    for v in read_json_dir(&json.join("vehicles")) {
        if let Some(k) = v.get("id").or_else(|| v.get("abstract")).and_then(|k| k.as_str()) {
            defs.insert(k.to_string(), v);
        }
    }
    fn resolve(
        defs: &HashMap<String, serde_json::Value>,
        vid: &str,
        out: &mut Vec<serde_json::Value>,
    ) {
        let v = &defs[vid];
        if let Some(parent) = v.get("copy-from").and_then(|c| c.as_str()) {
            resolve(defs, parent, out);
        }
        if let Some(parts) = v.get("parts").and_then(|p| p.as_array()) {
            out.extend(parts.iter().cloned());
        }
    }
    let mut entries = Vec::new();
    resolve(&defs, vid, &mut entries);
    let mut roof_ids: HashSet<String> = HashSet::new();
    for v in read_json_dir(&json.join("vehicleparts")) {
        if v.get("type").and_then(|t| t.as_str()) == Some("vehicle_part")
            && v.get("flags")
                .and_then(|f| f.as_array())
                .is_some_and(|f| f.iter().any(|x| x.as_str() == Some("ROOF")))
        {
            if let Some(id) = v.get("id").and_then(|i| i.as_str()) {
                roof_ids.insert(id.to_string());
            }
        }
    }
    let mut layout = VehicleLayout::default();
    for e in &entries {
        let (x, y) = (
            e.get("x").and_then(|v| v.as_i64()).unwrap() as i32,
            e.get("y").and_then(|v| v.as_i64()).unwrap() as i32,
        );
        let spots = layout.tiles.entry((x, y, 0)).or_default();
        for p in e.get("parts").and_then(|p| p.as_array()).unwrap() {
            let name = match p {
                serde_json::Value::String(s) => s.clone(),
                other => other.get("part").and_then(|s| s.as_str()).unwrap().to_string(),
            };
            let base = name.split('#').next().unwrap().to_string();
            spots.push(PartSpot {
                roof: roof_ids.contains(&base),
                base,
                open: false,
                broken: false,
                hp_frac: 255,
            });
        }
    }
    layout
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (vid, prefix) = (&args[1], &args[2]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let layout = layout_for(&root, vid);
    // Sprite resolver over the ultica pack, like the
    // engine's: material id -> top sprite layer image.
    let pack = root.join("assets/ultica_run1");
    let mats: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(pack.join("materials.json")).unwrap())
            .unwrap();
    let mut layer_of: HashMap<String, u64> = HashMap::new();
    for m in mats["materials"].as_array().unwrap() {
        if let (Some(id), Some(layer)) = (m["id"].as_str(), m["sprite_layer"].as_u64()) {
            layer_of.insert(id.to_string(), layer);
        }
    }
    let cache: std::cell::RefCell<HashMap<String, Option<image::RgbaImage>>> = Default::default();
    let resolver = |id: &str| -> Option<image::RgbaImage> {
        if let Some(hit) = cache.borrow().get(id) {
            return hit.clone();
        }
        let img = layer_of.get(id).and_then(|layer| {
            image::open(pack.join(format!("blocks/layer_{layer:04}.png")))
                .ok()
                .map(|i| i.to_rgba8())
        });
        cache.borrow_mut().insert(id.to_string(), img.clone());
        img
    };
    let models = compose_vehicle(&layout, &resolver);
    // Voxel map in vehicle fine coordinates.
    let mut vox: BTreeMap<(i32, i32, i32), [u8; 3]> = BTreeMap::new();
    for ((tx, ty, zl), m) in &models {
        for lx in 0..32u32 {
            for ly in 0..32u32 {
                for y in 0..96u32 {
                    if let Some(c) = m.get(lx, y, ly) {
                        vox.insert(
                            (tx * 32 + lx as i32, ty * 32 + ly as i32, zl * 96 + y as i32),
                            [c[0], c[1], c[2]],
                        );
                    }
                }
            }
        }
    }
    // 1.75 m scale figure (56 fine rows) beside the nose,
    // south side: legs/torso/head blocks.
    let gx_max = vox.keys().map(|k| k.0).max().unwrap();
    let gy_max = vox.keys().map(|k| k.1).max().unwrap();
    let (hx, hy) = (gx_max - 40, gy_max + 24);
    for row in 0..56 {
        let half = if row < 28 { 3 } else if row < 48 { 5 } else { 3 };
        for dx in -half..=half {
            for dy in -2..=2 {
                vox.insert((hx + dx, hy + dy, row), [200, 90, 70]);
            }
        }
    }
    println!("{vid}: {} voxels, {} models", vox.len(), models.len());

    // Panels: (name, project(gx,gy,row)->(sx,sy), depth, shade)
    type Proj = fn(i32, i32, i32) -> (f64, f64);
    let panels: [(&str, Proj, fn(i32, i32, i32) -> i32); 4] = [
        // Iso from front-south-above.
        ("iso", |gx, gy, r| ((gx - gy) as f64 * 0.866, (gx + gy) as f64 * 0.5 - r as f64), |gx, gy, r| gx + gy + r * 2),
        // Side: nose (+x) to the right, south face.
        ("side", |gx, _gy, r| (gx as f64, -(r as f64)), |_gx, gy, _r| gy),
        // Front: looking back along -x, south to the left.
        ("front", |_gx, gy, r| (-(gy as f64), -(r as f64)), |gx, _gy, _r| gx),
        // Top: nose right, south down.
        ("top", |gx, gy, _r| (gx as f64, gy as f64), |_gx, _gy, r| r),
    ];
    for (name, proj, depth) in panels {
        let mut cells: Vec<(i32, f64, f64, [u8; 3])> = vox
            .iter()
            .map(|(&(gx, gy, r), &c)| {
                let (sx, sy) = proj(gx, gy, r);
                (depth(gx, gy, r), sx, sy, c)
            })
            .collect();
        cells.sort_by_key(|c| c.0);
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for c in &cells {
            x0 = x0.min(c.1);
            y0 = y0.min(c.2);
            x1 = x1.max(c.1);
            y1 = y1.max(c.2);
        }
        let scale = 2.0f64;
        let w = ((x1 - x0 + 4.0) * scale) as u32;
        let h = ((y1 - y0 + 4.0) * scale) as u32;
        let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([24, 28, 36, 255]));
        for (_, sx, sy, c) in &cells {
            let px = ((sx - x0 + 2.0) * scale) as i32;
            let py = ((sy - y0 + 2.0) * scale) as i32;
            for dy in 0..2 {
                for dx in 0..3 {
                    let (x, y) = (px + dx, py + dy);
                    if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                        img.put_pixel(x as u32, y as u32, image::Rgba([c[0], c[1], c[2], 255]));
                    }
                }
            }
        }
        let out = format!("{prefix}-{name}.png");
        img.save(&out).unwrap();
        println!("wrote {out} {w}x{h}");
    }
}
