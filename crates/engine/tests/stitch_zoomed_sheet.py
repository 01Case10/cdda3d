#!/usr/bin/env python3
"""Zoomed version of the slice-6 contact sheet: each panel is cropped
to its effect (the pixels that changed vs its no-effects twin),
enlarged 2x, and restitched with the same labels.

Usage:
    python3 stitch_zoomed_sheet.py [out-dir]

Out dir defaults to
~/workspace/your_files/combat-effects-contact-sheet-2026-12-07.

The crop box comes from the RASTER panel vs its raster twin
(threshold >12); the same box is used for the RT panel, since
both renderers share the camera and the effect sits at the same
screen position in both. Labels come from the manifest fragments
the Rust harness writes, so a relabelled panel stays correct.
Output is contact-sheet-zoomed.png — or
contact-sheet-zoomed-v<N>.png when one already exists, so a
delivered sheet is never overwritten.

Requires Pillow + a DejaVu font (both present on this VM).
"""

import json
import os
import sys

from PIL import Image, ImageChops, ImageDraw, ImageFont

ORDER = [
    "melee-n",
    "melee-e",
    "melee-s",
    "melee-w",
    "melee-diag",
    "bullet-short",
    "bullet-long",
    "bullet-miss",
    "throw-rock",
    "muzzle",
    "impact",
]

PANEL_W, PANEL_H = 640, 360
MARGIN = 48
MIN_W, MIN_H = 320, 180
LABEL_H, SUB_H, GAP = 34, 22, 10


def font(size, bold=False):
    name = "DejaVuSans-Bold.ttf" if bold else "DejaVuSans.ttf"
    for base in ("/usr/share/fonts/truetype/dejavu",):
        path = os.path.join(base, name)
        if os.path.exists(path):
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


def effect_box(out_dir, stem):
    """Crop box around the effect, from raster panel vs twin."""
    img = Image.open(os.path.join(out_dir, f"{stem}-raster.png")).convert("RGB")
    twin = Image.open(os.path.join(out_dir, f"{stem}-raster-no-fx.png")).convert("RGB")
    diff = ImageChops.difference(img, twin).convert("L")
    mask = diff.point(lambda v: 255 if v > 12 else 0)
    box = mask.getbbox()
    w, h = img.size
    if box is None:
        return ((w - MIN_W) // 2, (h - MIN_H) // 2, (w + MIN_W) // 2, (h + MIN_H) // 2)
    x0, y0, x1, y1 = box
    x0 = max(0, x0 - MARGIN)
    y0 = max(0, y0 - MARGIN)
    x1 = min(w, x1 + MARGIN)
    y1 = min(h, y1 + MARGIN)
    cx, cy = (x0 + x1) // 2, (y0 + y1) // 2
    cw, ch = max(x1 - x0, MIN_W), max(y1 - y0, MIN_H)
    x0 = max(0, min(cx - cw // 2, w - cw))
    y0 = max(0, min(cy - ch // 2, h - ch))
    return (x0, y0, x0 + cw, y0 + ch)


def zoomed(out_dir, stem, rend, box):
    img = Image.open(os.path.join(out_dir, f"{stem}-{rend}.png")).convert("RGB")
    return img.crop(box).resize((PANEL_W, PANEL_H), Image.LANCZOS)


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser(
        "~/workspace/your_files/combat-effects-contact-sheet-2026-12-07"
    )
    panels = []
    for stem in ORDER:
        frag = os.path.join(out_dir, f"manifest-{stem}.json")
        if not os.path.exists(frag):
            print(f"missing manifest fragment: {frag} (panel {stem} not rendered?)")
            continue
        with open(frag) as f:
            panels.append(json.load(f))
    if not panels:
        print("no panels found; run the contact-sheet gate first")
        return 1

    row_h = LABEL_H + SUB_H + PANEL_H + GAP
    sheet_h = 60 + row_h * len(panels)
    sheet = Image.new("RGB", (PANEL_W * 2 + 24, sheet_h), (16, 16, 20))
    dr = ImageDraw.Draw(sheet)
    f_title = font(20, bold=True)
    f_sub = font(15)
    f_label = font(17, bold=True)
    f_tag = font(14, bold=True)
    dr.text(
        (12, 12),
        "CDDA Voxel - combat effects, ZOOMED (cropped to each effect, enlarged)",
        fill=(255, 255, 255),
        font=f_title,
    )
    dr.text(
        (12, 38),
        "Each panel is cropped to the pixels that changed vs its no-effects twin, then enlarged. Raster left, RT right.",
        fill=(170, 170, 170),
        font=f_sub,
    )
    y = 60
    for p in panels:
        stem = p["stem"]
        box = effect_box(out_dir, stem)
        print(stem, "crop box:", box)
        dr.text((12, y), p["label"], fill=(255, 255, 255), font=f_label)
        dr.text((12, y + LABEL_H), "RASTER", fill=(150, 200, 255), font=f_tag)
        dr.text((PANEL_W + 24, y + LABEL_H), "RT", fill=(150, 200, 255), font=f_tag)
        for i, rend in enumerate(("raster", "rt")):
            sheet.paste(
                zoomed(out_dir, stem, rend, box),
                (12 + i * (PANEL_W + 12), y + LABEL_H + SUB_H),
            )
        y += row_h

    # Fresh filename: never overwrite a delivered sheet.
    target = os.path.join(out_dir, "contact-sheet-zoomed.png")
    if os.path.exists(target):
        n = 2
        while os.path.exists(os.path.join(out_dir, f"contact-sheet-zoomed-v{n}.png")):
            n += 1
        target = os.path.join(out_dir, f"contact-sheet-zoomed-v{n}.png")
    sheet.save(target)
    print(f"wrote {target} ({sheet.width}x{sheet.height}, {len(panels)} panels)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
