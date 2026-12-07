#!/usr/bin/env python3
"""Generate the ASCII-fallback asset set (generation plan
2026-12-01, D2=A: assets baked offline).

Reads the entity table (`entities.md`, the plan appendix) and
the voxel model builders (`models.py`), and emits a NEW asset
directory next to the base run:

    assets/ultica_run1_generated/

containing the base run's contents (hardlinked, never modified)
with generated material + model entries APPENDED to
materials.json at fresh material indices, plus generated sprite
layers appended to blocks/. A consumer selects the set exactly
like any other run: point MaterialTable / capture --textures at
the directory.

Every generated material entry is marked:

    "generated": true, "generated_batch": <n>

(the engine loader ignores unknown fields; the marker is
programme bookkeeping asserted by
crates/engine/tests/wire_fallback_assets_gate.rs and listed in
the output's GENERATED.md / generated_manifest.json.)

Generated sprites are orthographic projections of the model
itself — front (+z) for side/sprite layers, top-down for the
top layer, darkened top-down for the bottom — so the coarse
path shows the same object the fine path stamps, in flat
form. Nothing is invented beyond the model.

Texture rows (the table's ground-hugging patches) emit
differently — see README "Texture rows": the entry's layers
carry the authored tileable 32x32 texture (top = the texture
itself, bottom = darkened texture, side = substrate strip,
sprite = top), and its models entry is a 2-voxel ground
slab whose top reproduces the texture pixel-for-pixel, so
the fine path seats it like any furniture prop and the
gate's model requirement is met by a model that renders.

Void rows (the four open-air defs) emit as an EMPTY entry —
see README "Void rows": a zero-solid-voxel model plus fully
transparent layers, so the def seats and renders as nothing
on both paths. The void branch takes precedence over the
texture branch; see models.py batch-12 header for the
loader evidence.

Usage:
    python3 generate.py [--base DIR] [--out DIR] [--ids a,b,c]

Default ids: every entity with a builder in models.py (i.e.
every QA batch landed so far). An id is refused unless it is
in the entity table, in the pinned fallback list, has a
builder for its table asset kind ("3D model" in BUILDERS,
"Texture" in TEXTURE_BUILDERS, "void" in VOID_IDS), and has
NO modelled entry in the base run (a modelled base entry
would mean the def was never a fallback def; a model-less
base entry — the three t_open_air* defs — is exactly the
fallback condition, and the generated entry supersedes it).
"""

import argparse
import json
import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import models as model_lib  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))


def load_table():
    """entities.md -> {id: (asset, description)}."""
    rows = {}
    with open(os.path.join(HERE, "entities.md")) as f:
        for line in f:
            line = line.strip()
            if not line.startswith("|") or line.startswith("| ID"):
                continue
            cells = [c.strip() for c in line.strip("|").split("|")]
            if len(cells) != 3 or not cells[0]:
                continue
            rows[cells[0]] = (cells[1], cells[2])
    return rows


def load_pinned():
    with open(os.path.join(HERE, "fallback_ids.txt")) as f:
        return {ln.strip() for ln in f if ln.strip()}


def project(model, view):
    """Orthographic projection of a Model into a 32x32 RGBA
    image (list of rows, top row first). view: 'front' (from
    +z), 'top' (from above), 'bottom' (from below, darkened)."""
    from PIL import Image

    w, h, d = model.size
    vox = model.voxels
    pal = model.palette

    def get(x, y, z):
        v = vox[(y * d + z) * w + x]
        return None if v == model_lib.EMPTY else pal[v]

    img = Image.new("RGBA", (32, 32), (0, 0, 0, 0))
    px = img.load()
    if view == "front":
        for y in range(h):
            for x in range(w):
                c = None
                for z in range(d - 1, -1, -1):  # nearest to +z viewer wins
                    c = get(x, y, z)
                    if c is not None:
                        break
                if c is not None:
                    px[x, 31 - y] = (c[0], c[1], c[2], 255)
    elif view in ("top", "bottom"):
        shade = 1.0 if view == "top" else 0.55
        for z in range(d):
            for x in range(w):
                c = None
                ys = range(h - 1, -1, -1) if view == "top" else range(0, h)
                for y in ys:
                    c = get(x, y, z)
                    if c is not None:
                        break
                if c is not None:
                    px[x, z] = (int(c[0] * shade), int(c[1] * shade),
                                int(c[2] * shade), 255)
    return img


def _shade(c, f):
    return tuple(max(0, min(255, int(round(v * f)))) for v in c)


def _mix(c0, c1, t):
    return tuple(int(round(a + (b - a) * t)) for a, b in zip(c0, c1))


def texture_layers(pixels, base):
    """Layer images for a Texture row, as {view: PIL image}:
    top = the authored tileable texture itself; bottom = the
    texture darkened (the projection convention); side = a
    substrate strip — texture-mean surface tone along the top
    rows shading down into the darkened substrate, the way
    grass-over-dirt reads on a block face; sprite = top."""
    from PIL import Image

    def to_img(rows, shade=1.0):
        img = Image.new("RGBA", (32, 32), (0, 0, 0, 0))
        px = img.load()
        for z in range(32):
            for x in range(32):
                c = _shade(rows[z][x], shade)
                px[x, z] = (c[0], c[1], c[2], 255)
        return img

    mean = tuple(sum(px[i] for row in pixels for px in row) // (32 * 32)
                 for i in range(3))
    side = Image.new("RGBA", (32, 32), (0, 0, 0, 0))
    spx = side.load()
    for r in range(32):
        if r < 3:
            c = _mix(mean, base, r / 6.0)
        else:
            c = _shade(base, 1.0 - 0.5 * (r - 3) / 29.0)
        for x in range(32):
            spx[x, r] = (c[0], c[1], c[2], 255)
    return {"top": to_img(pixels), "bottom": to_img(pixels, 0.55),
            "side": side}


def link_or_copy(src, dst):
    try:
        os.link(src, dst)
    except OSError:
        shutil.copyfile(src, dst)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", default=os.path.join(REPO, "assets", "ultica_run1"))
    ap.add_argument("--out", default=os.path.join(REPO, "assets", "ultica_run1_generated"))
    ap.add_argument("--ids", default=None,
                    help="comma-separated subset; default = all implemented builders")
    args = ap.parse_args()

    base = os.path.abspath(args.base)
    out = os.path.abspath(args.out)
    if base == out:
        sys.exit("refusing to generate in place over the base run")

    table = load_table()
    pinned = load_pinned()
    if args.ids:
        ids = [s.strip() for s in args.ids.split(",") if s.strip()]
    else:
        ids = sorted(set(model_lib.BUILDERS)
                     | set(model_lib.TEXTURE_BUILDERS)
                     | set(model_lib.VOID_IDS))

    print(f"loading base materials.json from {base} ...")
    with open(os.path.join(base, "materials.json")) as f:
        mats = json.load(f)
    # A base entry only disqualifies an id when it already
    # carries a MODEL (then the def resolves and was never a
    # fallback def). A model-less base entry is exactly the
    # fallback condition: the three t_open_air* defs have
    # base entries (transparent, no model) and are pinned
    # fallback ids. The generated entry supersedes the base
    # one by last-wins in the loader's by_id map (see the
    # void branch below).
    base_modelled = {mats["materials"][m["material_index"]]["id"]
                     for m in mats.get("models", [])}
    with open(os.path.join(base, "blocks.json")) as f:
        blocks_meta = json.load(f)
    layer_count = blocks_meta["layer_count"]

    # Validate everything before writing anything.
    jobs = []
    for sid in ids:
        if sid not in table:
            sys.exit(f"{sid}: not in the entity table")
        asset, desc = table[sid]
        if sid not in pinned:
            sys.exit(f"{sid}: not in the pinned fallback list")
        if sid in base_modelled:
            sys.exit(f"{sid}: already has a modelled base-run entry — "
                     "not a fallback def")
        if sid in model_lib.VOID_IDS:
            # A void is neither a model nor a texture: the
            # entry is an empty model + fully transparent
            # layers (see models.py batch-12 header). The
            # table rows are Texture rows; the void branch
            # takes precedence over the texture branch.
            jobs.append((sid, 12, desc, asset, model_lib.build_void_model()))
            continue
        if asset == "3D model":
            if sid not in model_lib.BUILDERS:
                sys.exit(f"{sid}: no builder in models.py (batch not landed)")
            batch, fn = model_lib.BUILDERS[sid]
            jobs.append((sid, batch, desc, asset, fn()))
        elif asset == "Texture":
            if sid not in model_lib.TEXTURE_BUILDERS:
                sys.exit(f"{sid}: no texture builder in models.py "
                         "(batch not landed)")
            batch, fn = model_lib.TEXTURE_BUILDERS[sid]
            jobs.append((sid, batch, desc, asset, fn()))
        else:
            sys.exit(f"{sid}: unknown table asset {asset!r}")

    # Prepare the output directory (ours alone: guarded by the
    # manifest we write into it).
    if os.path.exists(out):
        if not os.path.exists(os.path.join(out, "GENERATED.md")):
            sys.exit(f"{out} exists and is not a generated set; refusing to clear it")
        shutil.rmtree(out)
    os.makedirs(os.path.join(out, "blocks"))

    # Hardlink every base top-level file except the two we rewrite.
    for name in os.listdir(base):
        if name in ("materials.json", "blocks.json", "blocks"):
            continue
        src = os.path.join(base, name)
        if os.path.isfile(src):
            link_or_copy(src, os.path.join(out, name))
    # Hardlink the base block layers.
    base_blocks = os.path.join(base, "blocks")
    for name in os.listdir(base_blocks):
        link_or_copy(os.path.join(base_blocks, name),
                     os.path.join(out, "blocks", name))

    # Append generated entries.
    next_index = len(mats["materials"])
    next_layer = layer_count
    manifest = []
    for sid, batch, desc, asset, payload in jobs:
        if sid in model_lib.VOID_IDS:
            # Void: no model content, no layers — a single
            # fully transparent image serves all three views
            # (and the sprite). The model itself is the
            # empty Model from build_void_model().
            from PIL import Image
            model = payload
            blank = Image.new("RGBA", (32, 32), (0, 0, 0, 0))
            images = {"side": blank, "top": blank, "bottom": blank}
            sprite_view = "top"
        elif asset == "Texture":
            pixels, base_col = payload
            model = model_lib.build_texture_slab(pixels, base_col)
            imgs = texture_layers(pixels, base_col)
            view_keys = (("side", "side"), ("top", "top"),
                         ("bottom", "bottom"))
            images = {key: imgs[key] for _, key in view_keys}
            sprite_view = "top"
        else:
            model = payload
            images = {key: project(model, view)
                      for view, key in (("front", "side"), ("top", "top"),
                                        ("bottom", "bottom"))}
            sprite_view = "side"
        layers = {}
        for key in ("side", "top", "bottom"):
            path = os.path.join(out, "blocks", f"layer_{next_layer:04d}.png")
            images[key].save(path)
            layers[key] = next_layer
            next_layer += 1
        mi = next_index
        next_index += 1
        mat_entry = {
            "bottom_layer": layers["bottom"],
            "cutout": True,
            "generated": True,
            "generated_batch": batch,
            "height_voxels": 1,
            "id": sid,
            "material_index": mi,
            "multitile": False,
            "resolution": "exact",
            "resolved_id": sid,
            "side_layer": layers["side"],
            "sprite_layer": layers[sprite_view],
            "sub_model": None,
            "subtile_layers": {},
            "tint": [255, 255, 255],
            "top_layer": layers["top"],
            "transparency": "cutout",
            "transparent": False,
        }
        if sid in model_lib.VOID_IDS:
            # Mirror the base run's own t_open_air entry:
            # a transparent material, not a cutout one.
            mat_entry["transparency"] = "transparent"
            mat_entry["transparent"] = True
            mat_entry["cutout"] = False
        mats["materials"].append(mat_entry)
        mats.setdefault("models", []).append({
            "material_index": mi,
            "palette": model.palette,
            "size": model.size,
            "voxels": "".join(f"{v:04x}" for v in model.voxels),
        })
        entry = {"id": sid, "batch": batch, "material_index": mi,
                 "asset": asset, "solid_voxels": model.solid_count(),
                 "description": desc}
        if sid in getattr(model_lib, "PLACEHOLDER_IDS", ()):
            entry["placeholder"] = True
            entry["placeholder_note"] = (
                "placeholder-grade: the def carries no visual "
                "data beyond a meta description (region "
                "pseudo-def) or is an internal bug marker; "
                "the asset is a simple representation in the "
                "description's own terms, not finished art")
        if asset == "Texture":
            entry["mechanism"] = ("tileable texture layers + "
                                  "ground-slab model")
        if sid in getattr(model_lib, "VOID_IDS", ()):
            entry["void"] = True
            entry["void_note"] = (
                "void: the def is open air — the entry is an "
                "empty model (0 solid voxels) + fully "
                "transparent layers, so it seats and renders as "
                "nothing on both paths by design")
            entry["mechanism"] = ("empty model + fully transparent "
                                  "layers — renders as nothing")
        manifest.append(entry)
        print(f"generated {sid}: material_index {mi}, layers "
              f"{layers['side']}/{layers['top']}/{layers['bottom']}, "
              f"{model.solid_count()} solid voxels")

    blocks_meta["layer_count"] = next_layer
    with open(os.path.join(out, "blocks.json"), "w") as f:
        json.dump(blocks_meta, f, indent=2)
    print("writing materials.json ...")
    with open(os.path.join(out, "materials.json"), "w") as f:
        json.dump(mats, f, separators=(",", ":"), sort_keys=True)

    with open(os.path.join(out, "generated_manifest.json"), "w") as f:
        json.dump({"base": os.path.basename(base), "entries": manifest},
                  f, indent=2)
    with open(os.path.join(out, "GENERATED.md"), "w") as f:
        f.write("# GENERATED asset set — do not hand-edit\n\n")
        f.write(f"Base run: `{os.path.basename(base)}` (hardlinked, unmodified), "
                "with the entries below appended by "
                "`tools/fallback-assets/generate.py` (ASCII-fallback "
                "programme, plan 2026-12-01, D2=A). Regenerate by "
                "re-running the generator; batches land by adding "
                "builders to `tools/fallback-assets/models.py`.\n\n")
        for e in manifest:
            void = " [VOID — renders as nothing]" if e.get("void") else ""
            f.write(f"- `{e['id']}` (batch {e['batch']}, {e['asset']}, "
                    f"material_index {e['material_index']}, "
                    f"{e['solid_voxels']} solid voxels){void} — "
                    f"{e['description']}\n")
    print(f"done: {len(manifest)} generated entries -> {out}")


if __name__ == "__main__":
    main()
