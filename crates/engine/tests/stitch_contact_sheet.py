#!/usr/bin/env python3
"""Stitch the slice-6 combat-effects contact sheet from the panel
PNGs + manifest fragments the Rust harness writes.

Usage:
    python3 stitch_contact_sheet.py [out-dir]

Out dir defaults to
~/workspace/your_files/combat-effects-contact-sheet-2026-12-07.

Layout: one row per panel (fixed shot order), label bar above each
row, RASTER left / RT right, 640x360 panels. Output is
contact-sheet.png — or contact-sheet-v<N>.png when one already
exists, so a delivered sheet is never overwritten.

Requires Pillow + a DejaVu font (both present on this VM).
"""

import json
import os
import sys

from PIL import Image, ImageDraw, ImageFont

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
LABEL_H = 34
TAG_H = 26
MARGIN = 16
BG = (18, 18, 20)
LABEL_BG = (38, 38, 44)
LABEL_FG = (235, 235, 235)
TAG_FG = (200, 200, 200)
TITLE_FG = (255, 255, 255)
SUB_FG = (170, 170, 170)


def font(size, bold=False):
    name = "DejaVuSans-Bold.ttf" if bold else "DejaVuSans.ttf"
    for base in ("/usr/share/fonts/truetype/dejavu",):
        path = os.path.join(base, name)
        if os.path.exists(path):
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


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

    title_h = 64
    row_h = LABEL_H + TAG_H + PANEL_H + MARGIN
    sheet_w = MARGIN * 2 + PANEL_W * 2 + MARGIN
    sheet_h = title_h + row_h * len(panels) + MARGIN
    sheet = Image.new("RGB", (sheet_w, sheet_h), BG)
    draw = ImageDraw.Draw(sheet)
    f_title = font(26, bold=True)
    f_sub = font(15)
    f_label = font(17, bold=True)
    f_tag = font(14, bold=True)

    draw.text((MARGIN, 10), "CDDA Voxel — combat effects contact sheet",
              fill=TITLE_FG, font=f_title)
    draw.text((MARGIN, 40),
              "Textured, both renderers. Every effect is real sim emission "
              "(real from/to tiles, real D7 durations).",
              fill=SUB_FG, font=f_sub)

    y = title_h
    for p in panels:
        # Label bar.
        draw.rectangle([MARGIN, y, sheet_w - MARGIN, y + LABEL_H], fill=LABEL_BG)
        draw.text((MARGIN + 10, y + 8), p["label"], fill=LABEL_FG, font=f_label)
        y += LABEL_H
        # Renderer tags.
        draw.text((MARGIN + 10, y + 5), "RASTER", fill=TAG_FG, font=f_tag)
        draw.text((MARGIN + PANEL_W + MARGIN + 10, y + 5), "RT",
                  fill=TAG_FG, font=f_tag)
        y += TAG_H
        # Panels.
        for i, key in enumerate(("raster", "rt")):
            path = os.path.join(out_dir, p[key])
            if not os.path.exists(path):
                print(f"missing panel image: {path}")
                continue
            img = Image.open(path).convert("RGB")
            if img.size != (PANEL_W, PANEL_H):
                img = img.resize((PANEL_W, PANEL_H))
            x = MARGIN + i * (PANEL_W + MARGIN)
            sheet.paste(img, (x, y))
        y += PANEL_H + MARGIN

    # Fresh filename: never overwrite a delivered sheet.
    target = os.path.join(out_dir, "contact-sheet.png")
    if os.path.exists(target):
        n = 2
        while os.path.exists(os.path.join(out_dir, f"contact-sheet-v{n}.png")):
            n += 1
        target = os.path.join(out_dir, f"contact-sheet-v{n}.png")
    sheet.save(target)
    print(f"wrote {target} ({sheet_w}x{sheet_h}, {len(panels)} panels)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
