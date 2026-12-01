#!/usr/bin/env python3
"""P4 seam audit: for every multitile wall-like terrain entry in the
Ultica decomposed tileset, measure the wrap-seam discontinuity of
the dedicated edge_ew / edge_ns variant sprites (the drawings a
flat wall actually repeats): mean abs diff across the left/right
wrap edge vs mean abs diff between adjacent interior columns
(the generate.rs seam-ratio idea). Ratio >> 1 = visible seam."""
import json, os
from PIL import Image

ROOT = "/home/hatch/workspace/cdda-voxel/fork-src/tilesets/gfx/UltimateCataclysm/pngs_normal_32x32/terrain"

def seam_ratio(path):
    im = Image.open(path).convert("RGB")
    w, h = im.size
    px = im.load()
    def col_diff(x1, x2):
        s = 0
        for y in range(h):
            a, b = px[x1, y], px[x2, y]
            s += sum(abs(a[c]-b[c]) for c in range(3))
        return s / (h*3)
    wrap = col_diff(w-1, 0)
    interior = sum(col_diff(x, x+1) for x in range(w-1)) / (w-1)
    vwrap = None
    def row_diff(y1, y2):
        s = 0
        for x in range(w):
            a, b = px[x, y1], px[x, y2]
            s += sum(abs(a[c]-b[c]) for c in range(3))
        return s / (w*3)
    vinterior = sum(row_diff(y, y+1) for y in range(h-1)) / (h-1)
    vwrap = row_diff(h-1, 0)
    return (wrap / interior if interior else 0.0, vwrap / vinterior if vinterior else 0.0)

rows = []
for name in sorted(os.listdir(ROOT)):
    d = os.path.join(ROOT, name)
    jf = os.path.join(d, name + ".json")
    if not os.path.isdir(d) or not os.path.exists(jf):
        continue
    try:
        entry = json.load(open(jf))
        if isinstance(entry, list):
            entry = next((e for e in entry if isinstance(e, dict) and e.get("id") == name), {})
    except Exception:
        continue
    if not entry.get("multitile"):
        continue
    if not ("wall" in name or "fence" in name):
        continue
    edge = None
    for sub in entry.get("additional_tiles", []):
        if sub.get("id") == "edge":
            edge = sub.get("fg")
    if not isinstance(edge, list) or len(edge) < 2:
        continue
    ew = os.path.join(d, edge[1] + ".png")
    ns = os.path.join(d, edge[0] + ".png")
    if not os.path.exists(ew):
        continue
    hr, vr = seam_ratio(ew)
    rows.append((name, hr, vr))

rows.sort(key=lambda r: -r[1])
print(f"{'family':34s} {'H seam ratio (edge_ew)':>22s} {'V seam ratio':>13s}  verdict")
for name, hr, vr in rows:
    verdict = "SEAM" if hr > 2.0 else ("watch" if hr > 1.4 else "ok")
    print(f"{name:34s} {hr:22.2f} {vr:13.2f}  {verdict}")
print(f"\n{len(rows)} multitile wall/fence families with dedicated edge variants")
