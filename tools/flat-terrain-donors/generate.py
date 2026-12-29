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

Quality rework (2026-12-28, sub-lane B; Joey: "All of the new
assets look really bad ... For the others we need to update the
materials"). Root causes found in labelled captures + def flags
(tools/sim-defs/generated/defs.json) + engine seating code:

- Coarse-column faces: a terrain id whose def is not FLAT (and
  not SWIMMABLE/LIQUID) fills its whole z-level
  (hardcases::openair::is_ground_slab; snapshot_world
  build_columns), and only fence-kind models plus an explicit
  standing allowlist seat fine models on the wire path
  (scene_prep extend_prop_scene_with_wire_terrain). Every other
  clone therefore reads through its coarse faces: top_layer on
  top, side_layer (or the multitile subtile layer) on the sides.
  Several donors' side_layer is a plain/dark streak texture
  because the donor itself seats a fine model or is a floor;
  cloned onto a column it reads as a featureless slab. Per-id
  "side_from_sprite" puts the donor's own depiction (sprite
  layer) on the column sides instead. "no_multitile" drops
  subtile side selection where it would override that.
- Sunken-helicopter floor/roof/rotor carry WATER_CUBE, which
  overrides FLAT in is_ground_slab: full-height column by the
  game's own definition (a cube of water over the aisle). An
  opaque metal texture on that column is the "huge teal block".
  Pack-side mitigation: partial-alpha layers + transparent
  material, so the column reads as a water volume with the
  metal floor texture inside it. The seating itself is engine
  territory (not changed here).
- floor_material_only top was always the donor sprite; for
  t_nether_glass_floor_basalt the sprite is plain, the side
  layer is the rock texture, so "floor_top_from": "side".
  Bark floors no longer use a wall donor at all: t_root_floor
  is a real floor depicting roots in dirt.
- Ramp/slope donor sprites carry a bright green direction
  chevron (a UI marker). Tinted earth/root versions strip it
  ("strip_chevron": green-dominant pixels inpainted from their
  non-green neighbours, all donor-derived) so the tile reads as
  earth/root, not as a sign.
- Cutout donor layers (barbed fence side/subtiles, alpha 0
  between wires) render blown white on the coarse column, whose
  faces do not alpha-test like the seated fence model.
  "fill_alpha" composites each layer over its own median opaque
  colour (the D3 filled-layer precedent) before tinting.
- Tint curves: black_glass v1 (value x0.45) crushed already-dark
  donors to near-black featureless slabs. v2 is an affine value
  curve (lift + scale) so dark texture survives while light
  glass still darkens to black glass. Magenta/cyan mixes are
  reduced and deepened with a contrast stretch so donor shading
  survives at 1x beside existing walls/floors.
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
from seat_models import build_seat_entry  # noqa: E402

# --- tint transforms (assistant defaults, Joey to ratify) ---
# Kinds:
# - "hsv": saturation x saturation_scale, then value curve
#   v' = value_lift + v * value_scale (affine, so dark donors
#   keep texture instead of crushing to black).
# - "lum_mix": optional pre_desaturate, mix toward
#   (luminance x hue_rgb), then value x value_scale.
# Both then apply an optional contrast stretch around
# contrast_pivot. Per-id "alpha" (donors.json) sets layer alpha
# for the water-cube ids; palette colours stay opaque RGB.
TINTS = {
    "black_glass": {"kind": "hsv", "saturation_scale": 0.18,
                    "value_lift": 0.04, "value_scale": 0.45},
    # Floor variant: dark floor donors in dim scene light need
    # more lift than walls/glass to keep texture at 1x.
    "black_glass_floor": {"kind": "hsv", "saturation_scale": 0.18,
                          "value_lift": 0.08, "value_scale": 0.52},
    "magenta_warped": {"kind": "lum_mix", "mix": 0.58,
                       "hue_rgb": [0.95, 0.10, 0.95], "lift": 0.22,
                       "contrast": 1.25, "contrast_pivot": 0.32},
    # Quality pass 2: ramp/slope donor palettes are 6
    # near-identical browns; lift + contrast widened so
    # tread bands/strata survive at 1x (earth/root tints
    # are used only by the ramp/slope ids).
    "earth_brown": {"kind": "lum_mix", "mix": 0.58,
                    "hue_rgb": [0.58, 0.38, 0.19], "lift": 0.20,
                    "pre_desaturate": 0.10,
                    "contrast": 1.32, "contrast_pivot": 0.34},
    "root_brown": {"kind": "lum_mix", "mix": 0.52,
                   "hue_rgb": [0.52, 0.34, 0.18], "lift": 0.15,
                   "pre_desaturate": 0.15,
                   "contrast": 1.32, "contrast_pivot": 0.34},
    # Warped floor only: donor swapped pavement ->
    # t_strconc_floor (tile-grid stone pattern; pavement
    # sprite is near-uniform speckle, plain magenta slab).
    # value_scale keeps the light donor at warped-family
    # depth beside the magenta brick walls.
    "magenta_warped_floor": {"kind": "lum_mix", "mix": 0.55,
                             "hue_rgb": [0.95, 0.10, 0.95],
                             "lift": 0.06, "value_scale": 0.62,
                             "contrast": 1.35,
                             "contrast_pivot": 0.28},
    "cyan_waterlogged": {"kind": "lum_mix", "mix": 0.65,
                         "hue_rgb": [0.05, 0.60, 0.68], "lift": 0.03,
                         "value_scale": 0.75,
                         "contrast": 1.15, "contrast_pivot": 0.35},
    # Windshield donor (t_window_frame) is mostly white; a
    # stronger, deeper mix keeps it from blowing white.
    "cyan_waterlogged_strong": {"kind": "lum_mix", "mix": 0.55,
                                "hue_rgb": [0.08, 0.55, 0.62],
                                "value_scale": 0.85,
                                "contrast": 1.15, "contrast_pivot": 0.35},
    "bark_broken": {"kind": "hsv", "saturation_scale": 0.70,
                    "value_lift": 0.0, "value_scale": 0.72},
    "bark_chipped": {"kind": "hsv", "saturation_scale": 0.85,
                     "value_lift": 0.03, "value_scale": 0.90},
    "bramble": {"kind": "hsv", "saturation_scale": 1.15,
                "value_lift": 0.0, "value_scale": 0.82},
    "rust_dark": {"kind": "lum_mix", "mix": 0.45,
                  "hue_rgb": [0.45, 0.26, 0.14], "lift": 0.04,
                  "value_scale": 0.85,
                  "contrast": 1.15, "contrast_pivot": 0.35},
    "fungus": {"kind": "hsv", "saturation_scale": 1.10,
               "value_lift": 0.0, "value_scale": 0.95},
    # Bone floor only: mix lowered + contrast raised so
    # the flesh donor's shading survives as bone plates
    # over dark seams instead of a pale wash.
    "bone": {"kind": "lum_mix", "mix": 0.58,
             "hue_rgb": [0.97, 0.92, 0.82],
             "pre_desaturate": 0.15,
             "contrast": 1.38, "contrast_pivot": 0.38},
    "paper_hard": {"kind": "hsv", "saturation_scale": 0.80,
                   "value_lift": 0.02, "value_scale": 0.88},
    "weathered": {"kind": "hsv", "saturation_scale": 0.85,
                  "value_lift": 0.0, "value_scale": 0.90},
    "rad_yellow": {"kind": "lum_mix", "mix": 0.42,
                   "hue_rgb": [0.90, 0.72, 0.18], "lift": 0.14,
                   "contrast": 1.15, "contrast_pivot": 0.35},
    "grazed": {"kind": "hsv", "saturation_scale": 0.45,
               "value_lift": 0.04, "value_scale": 1.0},
    "iron_dark": {"kind": "hsv", "saturation_scale": 0.60,
                  "value_lift": 0.0, "value_scale": 0.75},
}


def tint_rgb(rgb, tint_name):
    if tint_name is None:
        return list(rgb)
    t = TINTS[tint_name]
    r, g, b = (c / 255.0 for c in rgb)
    if t["kind"] == "hsv":
        h, s, v = colorsys.rgb_to_hsv(r, g, b)
        v = t.get("value_lift", 0.0) + v * t.get("value_scale", 1.0)
        r, g, b = colorsys.hsv_to_rgb(
            h, min(1.0, s * t["saturation_scale"]), v)
    else:
        if t.get("pre_desaturate") is not None:
            h, s, v = colorsys.rgb_to_hsv(r, g, b)
            r, g, b = colorsys.hsv_to_rgb(h, s * t["pre_desaturate"], v)
        lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
        m = t["mix"]
        r = (1 - m) * r + m * lum * t["hue_rgb"][0]
        g = (1 - m) * g + m * lum * t["hue_rgb"][1]
        b = (1 - m) * b + m * lum * t["hue_rgb"][2]
        vs = t.get("value_scale", 1.0)
        r, g, b = r * vs, g * vs, b * vs
        lift = t.get("lift", 0.0)
        if lift:
            # Dark donors (brick, ramp asphalt) would otherwise
            # mix to near-black family colour; lift toward the
            # hue in proportion to darkness, preserving shading.
            k = lift * (1.0 - lum)
            r += k * t["hue_rgb"][0]
            g += k * t["hue_rgb"][1]
            b += k * t["hue_rgb"][2]
    contrast = t.get("contrast")
    if contrast:
        pivot = t.get("contrast_pivot", 0.35)
        r = pivot + (r - pivot) * contrast
        g = pivot + (g - pivot) * contrast
        b = pivot + (b - pivot) * contrast
    return [max(0, min(255, round(c * 255))) for c in (r, g, b)]


def strip_chevron(img):
    """Remove a donor sprite's bright green direction chevron.

    Green-dominant pixels are inpainted by iterative neighbour
    averaging from the surrounding non-green donor pixels, so
    every output pixel still derives from the donor sprite.
    Alpha is preserved."""
    from PIL import Image

    img = img.convert("RGBA")
    w, h = img.size
    px = list(img.getdata())

    def is_chevron(p):
        return p[3] > 0 and p[1] > p[0] + 25 and p[1] > p[2] + 25

    bad = [is_chevron(p) for p in px]
    if not any(bad):
        return img
    out = list(px)
    # Mirror fill first: ramp/slope sprites are roughly
    # left-right symmetric, so the mirrored donor pixel keeps
    # texture and shading where neighbour averaging would leave
    # a flat chevron-shaped ghost.
    for i, b in enumerate(bad):
        if b:
            x, y = i % w, i // w
            # Vertical donor sample first: the chevron is
            # left-right symmetric, so mirroring copies the
            # chevron's own pale anti-alias ring; the same
            # column above/below carries the slope shading.
            for j in (y - 10) * w + x if y >= 10 else -1, \
                    (y + 10) * w + x if y + 10 < h else -1, \
                    y * w + (w - 1 - x):
                if 0 <= j < len(px) and not bad[j]:
                    out[i] = px[j]
                    bad[i] = False
                    break
    remaining = {i for i, b in enumerate(bad) if b}
    while remaining:
        filled = []
        for i in remaining:
            x, y = i % w, i // w
            neigh = []
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                nx, ny = x + dx, y + dy
                if 0 <= nx < w and 0 <= ny < h:
                    j = ny * w + nx
                    if j not in remaining:
                        neigh.append(out[j])
            if neigh:
                filled.append((i, tuple(
                    sum(p[c] for p in neigh) // len(neigh)
                    for c in range(4))))
        if not filled:  # whole image is chevron; leave as-is
            break
        for i, p in filled:
            out[i] = p
            remaining.discard(i)
    # Blend filled pixels toward their local non-chevron mean so
    # the mirror fill does not leave a pale chevron ghost.
    orig_bad = [is_chevron(p) for p in px]
    blended = list(out)
    for i, b in enumerate(orig_bad):
        if not b:
            continue
        x, y = i % w, i // w
        neigh = [px[ny * w + nx]
                 for ny in range(max(0, y - 3), min(h, y + 4))
                 for nx in range(max(0, x - 3), min(w, x + 4))
                 if not orig_bad[ny * w + nx]]
        if neigh:
            mean = [sum(p[c] for p in neigh) / len(neigh) for c in range(3)]
            blended[i] = tuple(
                round(0.45 * out[i][c] + 0.55 * mean[c]) for c in range(3)
            ) + (out[i][3],)
    result = Image.new("RGBA", img.size)
    result.putdata(blended)
    return result


def tint_image(img, tint_name, alpha=None, strip=False, fill=False):
    from PIL import Image

    img = img.convert("RGBA")
    if fill:
        opaque = sorted(p for p in img.getdata() if p[3] > 200)
        median = opaque[len(opaque) // 2][:3] if opaque else (64, 64, 64)
        base = Image.new("RGBA", img.size, median + (255,))
        base.alpha_composite(img)
        img = base
    if strip:
        img = strip_chevron(img)
    lut_cache = {}
    px = []
    for r, g, b, a in img.getdata():
        key = (r, g, b)
        if key not in lut_cache:
            lut_cache[key] = tuple(tint_rgb([r, g, b], tint_name))
        nr, ng, nb = lut_cache[key]
        px.append((nr, ng, nb, a if alpha is None else min(a, alpha)))
    out = Image.new("RGBA", img.size)
    out.putdata(px)
    return out


def palette_tones(palette):
    """Dark/mid/light/accent tones from a (tinted) donor
    model palette, for seat_models builders. Accent =
    most saturated entry; the rest luminance quantiles."""
    def lum(c):
        return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    ordered = sorted(palette, key=lum)
    n = len(ordered)
    accent = max(palette, key=lambda c: max(c) - min(c))
    return {
        "dark": tuple(ordered[max(0, n // 5)]),
        "mid": tuple(ordered[n // 2]),
        "light": tuple(ordered[min(n - 1, (4 * n) // 5)]),
        "accent": tuple(accent),
        # Quality pass 2: 9-step luminance ramp of the
        # tinted donor palette, for per-voxel texture
        # speckle in seat_models (4 flat tones read as
        # featureless wedges/slabs at 1x).
        "ramp": [tuple(ordered[min(n - 1, (i * n) // 9)])
                 for i in range(9)],
    }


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

    def remap_layer(layer, tint, alpha=None, strip=False, fill=False):
        nonlocal next_layer
        if tint is None and alpha is None and not strip and not fill:
            return layer
        key = (layer, tint, alpha, strip, fill)
        if key in layer_map:
            return layer_map[key]
        from PIL import Image

        src = os.path.join(args.pack, "blocks", f"layer_{layer:04d}.png")
        img = tint_image(Image.open(src), tint, alpha=alpha, strip=strip, fill=fill)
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
        alpha = d.get("alpha")
        strip = bool(d.get("strip_chevron"))
        fill = bool(d.get("fill_alpha"))
        for field in ("top_layer", "side_layer", "bottom_layer", "sprite_layer"):
            if field in mat:
                mat[field] = remap_layer(mat[field], tint, alpha, strip, fill)
        if d.get("side_from_sprite"):
            # Coarse-column sides carry the donor's depiction,
            # not its plain/streak side texture (see docstring).
            mat["side_layer"] = mat["sprite_layer"]
        if d.get("no_multitile"):
            mat["multitile"] = False
            mat["subtile_layers"] = {}
        if alpha is not None:
            mat["transparency"] = "transparent"
            mat["transparent"] = True
            mat["cutout"] = False
        if donor["id"].startswith("f_") and donor.get("transparency") == "cutout":
            filled = filled_layer(donor, tint)
            mat["top_layer"] = mat["side_layer"] = mat["bottom_layer"] = filled
            mat["transparency"] = "opaque"
            mat["transparent"] = False
            mat["cutout"] = False
        if not d.get("no_multitile"):
            mat["subtile_layers"] = {
                k: [remap_layer(l, tint, alpha, strip, fill) for l in v]
                for k, v in donor.get("subtile_layers", {}).items()
            }
        entry = {"id": d["id"], "donor": d["donor"], "group": d["group"],
                  "tint": tint, "shape": d["shape"], "material_index": next_mi,
                  "alpha": alpha, "strip_chevron": strip,
                  "fill_alpha": fill,
                  "side_from_sprite": bool(d.get("side_from_sprite"))}
        if d["shape"] == "floor_material_only":
            # Standing wall donor on a FLAT floor tile: no model
            # clone, donor sprite becomes the floor top.
            mat["height_voxels"] = 1
            mat["multitile"] = False
            mat["subtile_layers"] = {}
            mat["top_layer"] = mat[
                "side_layer" if d.get("floor_top_from") == "side"
                else "sprite_layer"]
            mat["transparency"] = "opaque"
            mat["transparent"] = False
            mat["cutout"] = False
            entry["model"] = None
        else:
            seat = None
            if d.get("seat_model"):
                # Shaped seat model (seat_models.py): the
                # donor model is a solid block / shell /
                # ground slab with no object silhouette.
                # Palette = tinted donor-model tones.
                donor_model = model_by_idx.get(donor["material_index"])
                if donor_model is None:
                    print(f"refusing: donor {d['donor']} has no model for {d['id']}",
                          file=sys.stderr)
                    return 2
                pal = donor_model["palette"]
                if tint is not None:
                    pal = [tint_rgb(c, tint) for c in pal]
                seat = build_seat_entry(d["seat_model"],
                                        palette_tones(pal), next_mi)
            shaped = seat if seat is not None else build_model_entry(d["id"], next_mi)
            if shaped is not None:
                # Shaped fine model (d3_models.py /
                # seat_models.py); the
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
