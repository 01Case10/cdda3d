#!/usr/bin/env python3
"""Flat-terrain donor pack generator (Joey "All A", 2026-12-28).

The 64 flat terrain ids in donors.json have no UltiCa sprite and
no pack material, so they render as flat game-colour blocks.
Joey approved borrowing census donor art per group, tinted for
the black-glass / warped / earth-ramp / sunken-helicopter
groups. This generator clones each donor's material (and fine
model, where the donor's seating kind fits the target) under
the flat id in a NEW materials.json, appending recoloured
layer PNGs for tinted groups. It never modifies the input
pack: --out receives materials.json, blocks.json, the new
blocks/layer_*.png files only, and manifest.json. Install =
copy those files over a backed-up pack (see lane report);
tile_sprites.json is untouched.

Why pack-side clones, not engine aliases: resolve_material_sid
(crates/engine/src/wire.rs) can alias texture only, and the
engine Material has no tint field; a multiplicative tint
cannot desaturate/darken to black glass anyway. A cloned
material is an own pack entry, so the resolver order (own >
looks_like > seasonal > sibling alias) is preserved and the
donor's fine model seats through the existing terrain path.
Recolouring the donor's own sprite layers + model palette
mirrors the coloured-wall precedent (voxelizer sprite-entry
recolour, merged 4af4e25e): faces, subtiles and model palette
agree, and no art is invented — every pixel derives from the
donor's UltiCa sprite.

Shape correction: six FLAT floor ids borrow standing wall
donors (nether glass floors, bark floors, brick floor).
Cloning the donor's standing model would seat a wall on a
floor tile, so those get a material-only clone: height 1,
non-multitile, top = donor sprite layer, no model. The coarse
floor slab then carries the donor texture as a floor.

Tint parameters below are ASSISTANT DEFAULTS for Joey's call,
shown on the mockup sheet before any install.

D3 machinery (2026-12-28 quality rework): the five D3 ids
get shaped fine models from d3_models.py (built from their
CDDA defs, donor-palette tones) instead of a donor model
clone -- a cloned furniture model seated as terrain read
as a machinery-textured pillar. Their material still
clones the donor (fallback coarse texture), with
height_voxels 1 / non-multitile / no sub_model like the
B4 machine materials. Non-D3 output is unchanged.
"""
import argparse
import colorsys
import copy
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from d3_models import build_model_entry  # noqa: E402

# --- tint transforms (assistant defaults, Joey to ratify) ---
# black_glass: HSV saturation x0.20, value x0.45 (x0.32
# crushed dark donors to near-black on the mockup sheet).
# magenta_warped / earth_brown / cyan_waterlogged: mix the
# colour toward (luminance x target hue) so donor shading and
# texture survive under the family colour.
TINTS = {
    "black_glass": {"kind": "hsv", "saturation_scale": 0.20, "value_scale": 0.45},
    "magenta_warped": {"kind": "lum_mix", "mix": 0.65, "hue_rgb": [1.0, 0.15, 1.0]},
    "earth_brown": {"kind": "lum_mix", "mix": 0.65, "hue_rgb": [0.55, 0.35, 0.18], "pre_desaturate": 0.10},
    "cyan_waterlogged": {"kind": "lum_mix", "mix": 0.55, "hue_rgb": [0.10, 0.75, 0.85]},
    # Windshield donor (t_window_frame) is mostly white; the
    # standard cyan mix leaves it blown white in capture.
    "cyan_waterlogged_strong": {"kind": "lum_mix", "mix": 0.80, "hue_rgb": [0.10, 0.75, 0.85]},
}


def tint_rgb(rgb, tint_name):
    if tint_name is None:
        return list(rgb)
    t = TINTS[tint_name]
    r, g, b = (c / 255.0 for c in rgb)
    if t["kind"] == "hsv":
        h, s, v = colorsys.rgb_to_hsv(r, g, b)
        r, g, b = colorsys.hsv_to_rgb(
            h, s * t["saturation_scale"], v * t["value_scale"])
    else:
        if t.get("pre_desaturate") is not None:
            h, s, v = colorsys.rgb_to_hsv(r, g, b)
            r, g, b = colorsys.hsv_to_rgb(h, s * t["pre_desaturate"], v)
        lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
        m = t["mix"]
        r = (1 - m) * r + m * lum * t["hue_rgb"][0]
        g = (1 - m) * g + m * lum * t["hue_rgb"][1]
        b = (1 - m) * b + m * lum * t["hue_rgb"][2]
    return [max(0, min(255, round(c * 255))) for c in (r, g, b)]


def tint_image(img, tint_name):
    from PIL import Image

    img = img.convert("RGBA")
    lut_cache = {}
    px = []
    for r, g, b, a in img.getdata():
        key = (r, g, b)
        if key not in lut_cache:
            lut_cache[key] = tuple(tint_rgb([r, g, b], tint_name))
        nr, ng, nb = lut_cache[key]
        px.append((nr, ng, nb, a))
    out = Image.new("RGBA", img.size)
    out.putdata(px)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pack", required=True, help="input pack dir (read-only)")
    ap.add_argument("--out", required=True, help="output dir for generated files")
    ap.add_argument("--donors", default=os.path.join(HERE, "donors.json"))
    args = ap.parse_args()

    donors = json.load(open(args.donors))
    mats_doc = json.load(open(os.path.join(args.pack, "materials.json")))
    blocks_doc = json.load(open(os.path.join(args.pack, "blocks.json")))
    materials = mats_doc["materials"]
    models = mats_doc.get("models", [])
    by_id = {m["id"]: m for m in materials}
    model_by_idx = {m["material_index"]: m for m in models}

    already = [d["id"] for d in donors if d["id"] in by_id]
    if already:
        print(f"refusing: {len(already)} target ids already in pack "
              f"(already installed?): {already[:5]}", file=sys.stderr)
        return 2
    missing = [d["donor"] for d in donors if d["donor"] not in by_id]
    if missing:
        print(f"refusing: donor ids missing from pack: {sorted(set(missing))}",
              file=sys.stderr)
        return 2

    os.makedirs(os.path.join(args.out, "blocks"), exist_ok=True)
    next_mi = max(m["material_index"] for m in materials) + 1
    next_layer = blocks_doc["layer_count"]
    # (donor layer, tint) -> new layer index; dedupe shared donors.
    layer_map = {}
    manifest = []

    def remap_layer(layer, tint):
        nonlocal next_layer
        if tint is None:
            return layer
        key = (layer, tint)
        if key in layer_map:
            return layer_map[key]
        from PIL import Image

        src = os.path.join(args.pack, "blocks", f"layer_{layer:04d}.png")
        img = tint_image(Image.open(src), tint)
        dst = os.path.join(args.out, "blocks", f"layer_{next_layer:04d}.png")
        img.save(dst)
        layer_map[key] = next_layer
        next_layer += 1
        return layer_map[key]

    filled_map = {}

    def filled_layer(donor, tint):
        """Solid version of a cutout furniture donor's sprite:
        composited over its median opaque colour. Terrain
        standing seating keeps the coarse column behind the
        fine model (furniture seating suppresses it), and a
        cutout donor's side/bottom layers are fully
        transparent, which renders as blown-white columns in
        capture. The filled sprite gives the coarse column the
        donor's own texture instead."""
        nonlocal next_layer
        key = (donor["id"], tint)
        if key in filled_map:
            return filled_map[key]
        from PIL import Image

        src = os.path.join(args.pack, "blocks",
                           f"layer_{donor['sprite_layer']:04d}.png")
        sprite = Image.open(src).convert("RGBA")
        opaque = sorted(p for p in sprite.getdata() if p[3] > 200)
        median = opaque[len(opaque) // 2][:3] if opaque else (96, 96, 96)
        base = Image.new("RGBA", sprite.size, median + (255,))
        base.alpha_composite(sprite)
        if tint is not None:
            base = tint_image(base, tint)
        dst = os.path.join(args.out, "blocks", f"layer_{next_layer:04d}.png")
        base.save(dst)
        filled_map[key] = next_layer
        next_layer += 1
        return filled_map[key]

    new_materials, new_models = [], []
    for d in donors:
        donor = by_id[d["donor"]]
        mat = copy.deepcopy(donor)
        mat["id"] = d["id"]
        mat["resolved_id"] = d["id"]
        mat["resolution"] = "exact"
        mat["material_index"] = next_mi
        tint = d["tint"]
        for field in ("top_layer", "side_layer", "bottom_layer", "sprite_layer"):
            if field in mat:
                mat[field] = remap_layer(mat[field], tint)
        if donor["id"].startswith("f_") and donor.get("transparency") == "cutout":
            filled = filled_layer(donor, tint)
            mat["top_layer"] = mat["side_layer"] = mat["bottom_layer"] = filled
            mat["transparency"] = "opaque"
            mat["transparent"] = False
            mat["cutout"] = False
        mat["subtile_layers"] = {
            k: [remap_layer(l, tint) for l in v]
            for k, v in donor.get("subtile_layers", {}).items()
        }
        entry = {"id": d["id"], "donor": d["donor"], "group": d["group"],
                  "tint": tint, "shape": d["shape"], "material_index": next_mi}
        if d["shape"] == "floor_material_only":
            # Standing wall donor on a FLAT floor tile: no model
            # clone, donor sprite becomes the floor top.
            mat["height_voxels"] = 1
            mat["multitile"] = False
            mat["subtile_layers"] = {}
            mat["top_layer"] = mat["sprite_layer"]
            mat["transparency"] = "opaque"
            mat["transparent"] = False
            mat["cutout"] = False
            entry["model"] = None
        else:
            shaped = build_model_entry(d["id"], next_mi)
            if shaped is not None:
                # D3 shaped fine model (d3_models.py); the
                # material clone above is only the fallback
                # coarse texture. Match B4 machine material
                # shape: height 1, non-multitile, no
                # furniture sub_model.
                mat["height_voxels"] = 1
                mat["multitile"] = False
                mat["subtile_layers"] = {}
                mat["sub_model"] = None
                model = shaped
            else:
                donor_model = model_by_idx.get(donor["material_index"])
                if donor_model is None:
                    print(f"refusing: donor {d['donor']} has no model for {d['id']}",
                          file=sys.stderr)
                    return 2
                model = copy.deepcopy(donor_model)
                model["material_index"] = next_mi
                if tint is not None:
                    model["palette"] = [tint_rgb(c, tint) for c in model["palette"]]
            new_models.append(model)
            entry["model"] = {"kind": model.get("kind", "standing"),
                              "size": model["size"]}
        new_materials.append(mat)
        manifest.append(entry)
        next_mi += 1

    mats_doc["materials"] = materials + new_materials
    mats_doc["models"] = models + new_models
    with open(os.path.join(args.out, "materials.json"), "w") as f:
        json.dump(mats_doc, f, indent=2, sort_keys=True)
        f.write("\n")
    blocks_doc["layer_count"] = next_layer
    with open(os.path.join(args.out, "blocks.json"), "w") as f:
        json.dump(blocks_doc, f, indent=2, sort_keys=True)
        f.write("\n")
    with open(os.path.join(args.out, "manifest.json"), "w") as f:
        json.dump({"tints": TINTS, "entries": manifest,
                   "new_layer_count": len(layer_map) + len(filled_map),
                   "layer_count_before": blocks_doc["layer_count"] - len(layer_map) - len(filled_map),
                   "layer_count_after": next_layer}, f, indent=1)
        f.write("\n")
    print(f"generated {len(new_materials)} materials, {len(new_models)} models, "
          f"{len(layer_map) + len(filled_map)} new layers "
          f"({blocks_doc['layer_count'] - len(layer_map) - len(filled_map)} -> {next_layer})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
