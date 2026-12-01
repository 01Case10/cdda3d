#!/usr/bin/env python3
"""Software voxel renderer for QA inspection of generated models.

Reads model data (palette + voxel grid) straight from the
generated set's materials.json — the exact data the engine
stamps — and renders exposed faces with a painter's algorithm
at the gallery's 4 diagonal yaws, 32 deg pitch, directional
shading. Used because the wgpu adapter vanished after a
runtime restart (RT gallery captures unavailable).

Usage: voxrender.py <materials.json> <outdir> <id> [id ...]
Writes <outdir>/<id>_sw_yaw<deg>.png (384x384).
"""
import json
import math
import sys

from PIL import Image, ImageDraw

EMPTY = 0xFFFF
LIGHT = (-0.42, 0.83, 0.37)  # normalised-ish light dir
_ll = math.sqrt(sum(c * c for c in LIGHT))
LIGHT = tuple(c / _ll for c in LIGHT)

FACES = [
    # (normal, corner offsets of the face quad)
    ((1, 0, 0), [(1, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 1)]),
    ((-1, 0, 0), [(0, 0, 1), (0, 1, 1), (0, 1, 0), (0, 0, 0)]),
    ((0, 1, 0), [(0, 1, 1), (1, 1, 1), (1, 1, 0), (0, 1, 0)]),
    ((0, -1, 0), [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)]),
    ((0, 0, 1), [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]),
    ((0, 0, -1), [(1, 0, 0), (0, 0, 0), (0, 1, 0), (1, 1, 0)]),
]


def load_models(path):
    with open(path) as f:
        mats = json.load(f)
    by_index = {m["material_index"]: m for m in mats.get("models", [])}
    out = {}
    for mat in mats["materials"]:
        mod = by_index.get(mat["material_index"])
        if mod is None:
            continue
        w, h, d = mod["size"]
        vox = [int(mod["voxels"][i:i + 4], 16)
               for i in range(0, len(mod["voxels"]), 4)]
        out[mat["id"]] = (w, h, d, mod["palette"], vox)
    return out


def render(model, yaw_deg, pitch_deg=32.0, size=384):
    w, h, d, pal, vox = model

    def get(x, y, z):
        if 0 <= x < w and 0 <= y < h and 0 <= z < d:
            return vox[(y * d + z) * w + x]
        return EMPTY

    yaw = math.radians(yaw_deg)
    pitch = math.radians(pitch_deg)
    # Camera sits at target + eye*dist and looks along fwd=-eye.
    eye = (math.sin(yaw) * math.cos(pitch), math.sin(pitch),
           math.cos(yaw) * math.cos(pitch))
    fwd = (-eye[0], -eye[1], -eye[2])
    # right = normalize(cross(fwd, world_up)); up = cross(right, fwd)
    rx, ry, rz = (fwd[1] * 0.0 - fwd[2] * 1.0,
                  fwd[2] * 0.0 - fwd[0] * 0.0,
                  fwd[0] * 1.0 - fwd[1] * 0.0)
    rl = math.sqrt(rx * rx + ry * ry + rz * rz)
    right = (rx / rl, ry / rl, rz / rl)
    up = (right[1] * fwd[2] - right[2] * fwd[1],
          right[2] * fwd[0] - right[0] * fwd[2],
          right[0] * fwd[1] - right[1] * fwd[0])
    cx, cz = w / 2.0, d / 2.0

    faces = []
    for y in range(h):
        for z in range(d):
            for x in range(w):
                v = vox[(y * d + z) * w + x]
                if v == EMPTY:
                    continue
                col = pal[v]
                for n, corners in FACES:
                    if get(x + n[0], y + n[1], z + n[2]) != EMPTY:
                        continue
                    ndotl = n[0] * LIGHT[0] + n[1] * LIGHT[1] + n[2] * LIGHT[2]
                    shade = 0.42 + 0.58 * max(0.0, ndotl)
                    pts = []
                    depth = 0.0
                    for (ox, oy, oz) in corners:
                        px, py, pz = x + ox - cx, y + oy, z + oz - cz
                        sx = px * right[0] + py * right[1] + pz * right[2]
                        sy = px * up[0] + py * up[1] + pz * up[2]
                        dep = px * fwd[0] + py * fwd[1] + pz * fwd[2]
                        pts.append((sx, sy))
                        depth += dep
                    faces.append((depth / 4.0, pts,
                                  (int(col[0] * shade), int(col[1] * shade),
                                   int(col[2] * shade))))
    faces.sort(key=lambda t: -t[0])  # farthest first
    # Fit: project all corners' extents.
    maxs = max(max(abs(p[0]), abs(p[1])) for _, pts, _ in faces for p in pts)
    scale = (size / 2.0 - 6) / maxs
    img = Image.new("RGB", (size, size), (24, 26, 30))
    dr = ImageDraw.Draw(img)
    for _, pts, col in faces:
        dr.polygon([(size / 2 + sx * scale, size / 2 - sy * scale)
                    for (sx, sy) in pts], fill=col)
    return img


def main():
    mats_path, outdir = sys.argv[1], sys.argv[2]
    ids = sys.argv[3:]
    models = load_models(mats_path)
    import os
    os.makedirs(outdir, exist_ok=True)
    for sid in ids:
        for yaw in (45, 135, 225, 315):
            img = render(models[sid], yaw)
            img.save(os.path.join(outdir, f"{sid}_sw_yaw{yaw}.png"))
        print(f"rendered {sid}")


if __name__ == "__main__":
    main()
