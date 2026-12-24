#!/usr/bin/env python3
"""Tier-3 HEAD/FACE worn overlays (147 items, batch B).

Derivation rule: existing UltiCa worn-overlay sprite first, recolored by
luminance-ramp palette remap (shading + dark outlines preserved), altered
only as the def states (color/material/name/description); drawn accents
(beaks, tubes, fangs, grills...) only where no template carries the feature.

Canvas 32x36, existing worn-overlay placement space (head x13-18, eyes y5,
mouth y7-8, neck y9-11 in male coords; female templates sit +1y, matching
skin_brown_f). Preview composite: skin 32x48 at (0,0), overlay at (0,8) --
verified against hat_cotton_m / mask_gas_m on skin_brown_m.

Deterministic: no randomness, sorted output; byte-identical re-runs.
Inputs are read from the pristine base tileset (never written).
"""
import json
import os
import re
import sys

from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE = os.path.join(ROOT, "fork-src/tilesets/gfx/UltimateCataclysm")
OUT = os.path.join(
    ROOT,
    "tileset-additions/UltimateCataclysm/pngs_human_body_32x36"
    "/overlay/worn/tier3_head",
)
ITEMS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "inputs/wear_head-face.json")

# stem -> path index over the base tileset (read-only)
INDEX = {}
for dirpath, _dirs, files in os.walk(BASE):
    for fn in sorted(files):
        if fn.endswith(".png"):
            INDEX.setdefault(fn[:-4], os.path.join(dirpath, fn))


def load(stem):
    return Image.open(INDEX[stem]).convert("RGBA")


def blank():
    return Image.new("RGBA", (32, 36), (0, 0, 0, 0))


def ramp_px(lum, target):
    """Luminance -> shaded target color; near-black stays outline-dark."""
    t = lum / 255.0
    if t < 0.12:
        return tuple(int(c * 0.18) for c in target)
    if t < 0.55:
        k = 0.38 + (t / 0.55) * 0.62
        return tuple(min(255, int(c * k)) for c in target)
    k = (t - 0.55) / 0.45 * 0.26
    return tuple(min(255, int(c + (255 - c) * k)) for c in target)


def recolor(im, target):
    out = blank()
    src, dst = im.load(), out.load()
    for y in range(36):
        for x in range(32):
            r, g, b, a = src[x, y]
            if a:
                lum = 0.299 * r + 0.587 * g + 0.114 * b
                dst[x, y] = ramp_px(lum, target) + (a,)
    return out


def patchwork(im, palette):
    out = blank()
    src, dst = im.load(), out.load()
    for y in range(36):
        for x in range(32):
            r, g, b, a = src[x, y]
            if a:
                lum = 0.299 * r + 0.587 * g + 0.114 * b
                dst[x, y] = ramp_px(lum, palette[(x // 3 + y // 3) % len(palette)]) + (a,)
    return out


def keep_rows(im, y0, y1=36):
    out = blank()
    out.alpha_composite(im.crop((0, y0, 32, y1)), (0, y0))
    return out


def clear_rect(im, x0, y0, x1, y1):
    d = ImageDraw.Draw(im)
    d.rectangle([x0, y0, x1, y1], fill=(0, 0, 0, 0))
    return im


def shifted(im, dy):
    out = blank()
    out.alpha_composite(im, (0, dy))
    return out


def fuzzy(im, color, seed=0):
    """Add deterministic fur fringe pixels around the silhouette."""
    src = im.load()
    add = []
    for y in range(36):
        for x in range(32):
            if src[x, y][3] == 0 and (x * 7 + y * 13 + seed) % 3 == 0:
                if any(
                    0 <= x + dx < 32 and 0 <= y + dy < 36 and src[x + dx, y + dy][3]
                    for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))
                ):
                    add.append((x, y))
    d = ImageDraw.Draw(im)
    for x, y in add:
        d.point((x, y), fill=color + (255,))
    return im


class Pen:
    """Draw accents in male coords; dy shifts for the female placement."""

    def __init__(self, im, dy=0):
        self.im = im
        self.dy = dy
        self.d = ImageDraw.Draw(im)

    def px(self, pts, color):
        for x, y in pts:
            self.d.point((x, y + self.dy), fill=color + (255,))

    def rect(self, x0, y0, x1, y1, color, outline=None):
        self.d.rectangle([x0, y0 + self.dy, x1, y1 + self.dy],
                         fill=color + (255,),
                         outline=(outline + (255,)) if outline else None)

    def poly(self, pts, color, outline=None):
        pts = [(x, y + self.dy) for x, y in pts]
        self.d.polygon(pts, fill=color + (255,),
                       outline=(outline + (255,)) if outline else None)

    def line(self, pts, color):
        self.d.line([(x, y + self.dy) for x, y in pts], fill=color + (255,))

    def translucent(self, pts, color, alpha, outline):
        layer = blank()
        ld = ImageDraw.Draw(layer)
        pts = [(x, y + self.dy) for x, y in pts]
        ld.polygon(pts, fill=color + (alpha,), outline=outline + (230,))
        self.im.alpha_composite(layer)


DARK = (28, 28, 32)
STEEL = {
    "lc": (172, 176, 182),   # mild steel
    "mc": (144, 150, 158),   # medium steel
    "hc": (116, 122, 132),   # high steel
    "ch": (88, 94, 106),     # hardened steel (+ gold inlay per def)
    "qt": (98, 118, 142),    # tempered steel, blue-grey (+ gold + gem)
}
GOLD = (212, 164, 44)
GEM = {
    "alexandrite": (64, 168, 96), "amethyst": (148, 92, 200),
    "aquamarine": (96, 200, 208), "blue_topaz": (84, 156, 232),
    "citrine": (232, 184, 48), "diamond": (240, 248, 255),
    "emerald": (36, 176, 88), "garnet": (188, 36, 48),
    "peridot": (156, 212, 72), "ruby": (216, 32, 56),
    "sapphire": (44, 84, 216), "tourmaline": (232, 116, 148),
}


def grill(sid):
    im = blank()
    p = Pen(im)
    if sid == "platinum_dental_grill":
        band, gem = (216, 220, 226), None
    elif sid == "gold_dental_grill":
        band, gem = GOLD, None
    elif sid == "diamond_dental_grill":
        band, gem = GOLD, GEM["diamond"]
    else:
        band, gem = GOLD, GEM[sid.replace("_dental_grill", "")]
    p.rect(15, 7, 18, 7, band)
    p.px([(15, 8), (17, 8)], tuple(int(c * 0.7) for c in band))
    if gem:
        p.px([(16, 7), (18, 7)], gem)
        p.px([(18, 6)], (255, 255, 255))  # sparkle
    else:
        p.px([(16, 7)], (255, 240, 180) if band == GOLD else (255, 255, 255))
        p.px([(18, 6)], (255, 255, 255))
    return im


def nvg(sid):
    """Helmet-mounted NVG: raised (off) vs down over eyes (on)."""
    on = sid.endswith("_on")
    base = sid[:-3] if on else sid
    tubes = {"military_nvg": 2, "enhanced_nvg": 2, "advanced_gpnvg": 4}[base]
    im = blank()
    p = Pen(im)
    housing = (52, 54, 58)
    if on:
        p.rect(13, 3, 17, 3, DARK)                    # mount arm
        x1 = 20 if tubes == 2 else 21
        p.rect(16, 4, x1, 6, housing, outline=DARK)   # housing over eyes
        p.rect(13, 4, 15, 4, DARK)                    # strap
        lens = (96, 220, 120) if base != "enhanced_nvg" else (255, 120, 64)
        p.px([(x1, 5), (x1 - 1, 5)], lens)            # objective lenses
        if tubes == 4:
            p.px([(17, 3), (19, 3), (21, 3)], housing)  # extra tube bumps
        if base == "enhanced_nvg":
            p.px([(17, 4)], (255, 64, 64))            # thermal sensor
    else:
        p.rect(13, 3, 18, 3, DARK)                    # strap / mount
        x1 = 19 if tubes == 2 else 20
        p.rect(15, 1, x1, 2, housing, outline=DARK)   # raised housing
        p.px([(x1, 1), (x1, 2)], (40, 64, 52))        # dark lenses, off
        if tubes == 4:
            p.px([(15, 0), (17, 0), (19, 0)], housing)
        if base == "enhanced_nvg":
            p.px([(16, 1)], (120, 48, 48))
    return im


def scarf(sid, g):
    dy = 1 if g == "f" else 0
    headwrap = sid.endswith("_headwrap")
    long_ = "long" in sid
    if "patchwork" in sid:
        style, color = "patch", None
    elif "faux_fur" in sid:
        style, color = "fur", (124, 88, 54)
    elif sid.startswith("scarf_fur"):
        style, color = "fur", (98, 66, 40)
    elif sid.startswith("scarf_"):
        style, color = "wool", (112, 80, 50)      # wool scarf, brown
    else:
        style, color = "knit", (72, 74, 80)       # knit scarf, dark_gray
    palette = [(168, 84, 72), (84, 104, 152), (104, 140, 88), (176, 152, 104)]

    def paint(im):
        return patchwork(im, palette) if style == "patch" else recolor(im, color)

    if headwrap:
        im = paint(load(f"balaclava_{g}"))
        neck = keep_rows(paint(load(f"scarf_{g}")), 9 + dy)
        im.alpha_composite(neck)
    else:
        tpl = "knit_scarf" if style in ("knit", "patch") else "scarf"
        im = paint(load(f"{tpl}_{g}"))
    if style == "fur":
        im = fuzzy(im, tuple(int(c * 0.75) for c in color), seed=len(sid))
    if long_:
        p = Pen(im, dy)
        tail = palette[1] if style == "patch" else color
        p.rect(17, 14, 19, 18, tail)
        p.line([(17, 14), (17, 18)], tuple(int(c * 0.65) for c in tail))
        p.px([(17, 19), (18, 19), (19, 19)], tuple(int(c * 0.75) for c in tail))  # fringe
    return im


def steel_face(sid, g):
    dy = 1 if g == "f" else 0
    m = re.match(r"(?:xl_|xs_)?(lc|mc|hc|ch|qt)_(steel_facemask|chainmail_face)$", sid)
    tier, kind = m.group(1), m.group(2)
    if kind == "steel_facemask":
        # lower-half plate of the great helm (attaches to a cap helmet)
        im = keep_rows(recolor(load(f"great_helm_{g}"), STEEL[tier]), 6 + dy)
        p = Pen(im, dy)
        p.rect(13, 6, 18, 6, tuple(int(c * 0.8) for c in STEEL[tier]))  # top rim
        if tier in ("ch", "qt"):  # gold inlays per def
            p.line([(14, 8), (18, 8)], GOLD)
        if tier == "qt":          # gemstone setting per def
            p.px([(17, 7)], GEM["ruby"])
        p.px([(18, 7), (18, 9)], DARK)  # breath holes
    else:
        # chainmail aventail: coif's hanging lower ring, chain texture kept
        im = keep_rows(recolor(load(f"chainmail_coif_{g}"), STEEL[tier]), 6 + dy)
        p = Pen(im, dy)
        p.rect(13, 6, 18, 6, tuple(int(c * 0.75) for c in STEEL[tier]))
        for x in range(13, 19):   # hanging bottom edge
            p.px([(x, 10 + (x % 2))], tuple(int(c * 0.85) for c in STEEL[tier]))
    return im


def build(sid, g):
    dy = 1 if g == "f" else 0

    def tpl(name, color=None):
        im = load(f"{name}_{g}")
        return recolor(im, color) if color else im

    def drawn(fn):
        im = fn()
        return shifted(im, dy) if dy else im

    # --- dental grills (14) ---
    if sid.endswith("_dental_grill"):
        return drawn(lambda: grill(sid))

    # --- NVG / goggles / lenses ---
    if re.match(r"(military_nvg|enhanced_nvg|advanced_gpnvg)(_on)?$", sid):
        return drawn(lambda: nvg(sid))
    if sid in ("goggles_ir", "goggles_ir_on", "goggles_nv", "goggles_nv_on"):
        im = tpl("welding_goggles", (44, 46, 52))
        p = Pen(im, dy)
        on = sid.endswith("_on")
        lens = (255, 72, 48) if "ir" in sid else (96, 230, 130)
        p.px([(17, 5), (18, 5)], lens if on else (52, 72, 84))
        return im
    if sid == "armor_bio_eyes":
        im = tpl("glasses_safety", (56, 58, 64))
        Pen(im, dy).rect(13, 5, 14, 5, DARK)  # sealing strap
        return im
    if sid == "insert_vision_correction":
        return tpl("glasses_eye", (188, 192, 198))
    if sid.startswith("outsert_"):
        tint = {"outsert_clear": (200, 216, 224), "outsert_sunlight": (52, 56, 64),
                "outsert_breach": (120, 92, 52)}[sid]
        im = tpl("glasses_safety", tint)
        if sid == "outsert_clear":  # transparent lens
            px = im.load()
            for y in range(36):
                for x in range(32):
                    if px[x, y][3]:
                        px[x, y] = px[x, y][:3] + (150,)
        return im
    if sid == "shield_visor":
        def f():
            im = blank(); p = Pen(im)
            p.rect(13, 3, 19, 3, (70, 76, 84), outline=DARK)  # brow bracket
            p.translucent([(15, 4), (20, 4), (20, 6), (15, 6)],
                          (150, 200, 232), 120, (90, 130, 160))
            return im
        return drawn(f)
    if sid in ("face_shield", "face_shield_plastic", "face_shield_eod"):
        def f():
            im = blank(); p = Pen(im)
            eod = sid == "face_shield_eod"
            x1, y1 = (21, 11) if eod else (20, 10)
            tint = (168, 176, 184) if eod else (150, 200, 232)
            p.rect(13, 2, 19, 3, (64, 68, 74), outline=DARK)  # mounting bracket
            p.translucent([(15, 3), (x1, 3), (x1, y1), (16, y1), (15, 8)],
                          tint, 150 if eod else 110, (90, 110, 130))
            if eod:
                p.line([(x1, 4), (x1, y1 - 1)], (220, 226, 232))  # thick edge
            return im
        return drawn(f)

    # --- full / half masks ---
    if sid == "armor_star_samurai_mask":
        im = tpl("mask_gas", (54, 56, 62))
        p = Pen(im, dy)
        p.px([(19, 4), (19, 3), (20, 2), (20, 1)], (40, 42, 48))  # horn filter
        p.px([(18, 3), (18, 2)], (40, 42, 48))                    # second horn
        p.px([(20, 1)], (150, 156, 166))
        p.rect(18, 6, 20, 9, (64, 66, 72), outline=DARK)  # dark filter canister
        p.px([(19, 7)], (150, 156, 166))
        p.px([(16, 5), (17, 4)], (170, 190, 200))                 # spiral lens glints
        return im
    if sid == "art_mask":
        im = tpl("balaclava", (76, 112, 80))  # smooth green stone
        p = Pen(im, dy)
        p.rect(15, 4, 18, 4, (30, 44, 34))    # eye slit shadow
        p.line([(16, 8), (18, 8)], (30, 44, 34))  # mouth slit
        p.px([(14, 6), (17, 3), (15, 9)], (140, 180, 140))  # carved glints
        return im
    if sid == "mask_plague":
        im = tpl("mask_gas", (112, 78, 48))   # brown leather
        p = Pen(im, dy)
        p.poly([(17, 6), (24, 8), (17, 9)], (100, 68, 40), outline=(56, 38, 22))
        p.px([(16, 4), (17, 4), (16, 5), (17, 5)], (36, 28, 20))  # round lens
        p.px([(16, 4)], (200, 210, 210))
        return im
    if sid == "pumpkin_mask":
        im = tpl("balaclava", (218, 118, 28))
        p = Pen(im, dy)
        for x in (14, 16, 18):                # pumpkin ribs
            p.line([(x, 3), (x, 9)], (176, 88, 20))
        p.rect(15, 1, 16, 1, (72, 110, 52))   # stem
        p.px([(15, 4), (16, 5), (17, 4)], (32, 20, 10))       # carved eyes
        p.px([(15, 7), (16, 8), (17, 7), (18, 8)], (32, 20, 10))  # jagged mouth
        return im
    if sid == "zombie_mask":
        im = tpl("balaclava", (166, 174, 148))  # flimsy pale leather
        p = Pen(im, dy)
        p.rect(15, 4, 18, 5, (40, 44, 36))      # hollow eyes
        p.line([(15, 8), (18, 8)], (70, 40, 36))
        p.px([(15, 7), (16, 9), (17, 7), (18, 9)], (70, 40, 36))  # stitches
        p.line([(14, 3), (15, 6)], (140, 72, 60))                 # scar
        return im
    if sid in ("thermal_mask", "thermal_mask_on"):
        im = tpl("balaclava", (178, 182, 188))
        p = Pen(im, dy)
        wire = (255, 140, 40) if sid.endswith("_on") else (110, 114, 120)
        p.px([(14, 6), (15, 7), (16, 6), (17, 7), (18, 6)], wire)  # heating wire
        p.px([(14, 9), (16, 9), (18, 9)], wire)
        return im
    if sid.startswith(("divemask_full", "mask_h20survivor")):
        on = sid.endswith("_on")
        if sid == "divemask_full_scuba_notready":
            color = (54, 94, 162)       # blue
        elif sid == "divemask_full_modular":
            color = (52, 56, 62)
        else:
            color = (58, 62, 68)        # survivor divemask, dark_gray
        im = tpl("survivor_mask", color)
        p = Pen(im, dy)
        p.rect(15, 4, 19, 5, (120, 170, 196))       # panoramic lens band
        p.px([(15, 4)], (220, 240, 250))
        if sid == "divemask_full_modular":
            p.line([(14, 3), (18, 3)], (64, 180, 180))  # modular accent stripe
        p.rect(18, 7, 20, 9, (40, 42, 46), outline=DARK)  # regulator
        p.px([(19, 8)], (170, 176, 182))
        p.px([(19, 10), (20, 11), (20, 12)], (40, 42, 46))  # hose
        if on:
            p.px([(13, 3)], (96, 230, 130))
        return im
    if sid.startswith("rebreather"):
        on = sid.endswith("_on")
        im = tpl("mask_dust", (62, 66, 72))
        p = Pen(im, dy)
        p.rect(17, 7, 20, 10, (150, 156, 164), outline=DARK)  # aluminum canister
        p.px([(18, 8)], (210, 216, 224))
        p.px([(16, 10), (16, 11)], (40, 42, 46))              # hose stub
        if on:
            p.px([(13, 6)], (96, 230, 130))
        return im

    # --- steel facemasks / chainmail aventails (30) ---
    if re.match(r"(?:xl_|xs_)?(lc|mc|hc|ch|qt)_(steel_facemask|chainmail_face)$", sid):
        return steel_face(sid, g)

    # --- scarves (21) ---
    if "scarf" in sid:
        return scarf(sid, g)

    # --- helmets ---
    if sid.startswith("combat_exoskeleton_armor_head_"):
        kind = sid.replace("combat_exoskeleton_armor_head_", "")
        reinforced = kind.endswith("_reinforced")
        size = kind.replace("_reinforced", "")
        # base has light/basic/heavy power-armor helmets; medium -> basic
        tpl_size = {"light": "light", "medium": "basic", "heavy": "heavy"}[size]
        tplname = f"overlay_{'male' if g == 'm' else 'female'}_worn_power_armor_helmet_{tpl_size}"
        shade = {"light": (124, 130, 138), "medium": (98, 104, 114),
                 "heavy": (90, 96, 106)}[size]
        if reinforced:
            shade = tuple(int(c * 0.85) for c in shade)
        im = recolor(load(tplname), shade)
        if reinforced:
            p = Pen(im, dy)
            p.line([(13, 3), (18, 3)], (200, 170, 80))  # reinforcement band
        return im
    if sid.startswith("robofac_") and sid.endswith("_helmet"):
        kind = sid[len("robofac_"):-len("_helmet")]
        color = {"basic": (130, 134, 140), "kevlar": (94, 100, 80),
                 "military": (62, 70, 62), "nomex": (152, 118, 86),
                 "rubber": (50, 50, 54)}[kind]
        im = tpl("tactical_helmet", color)
        p = Pen(im, dy)
        if kind == "kevlar":
            p.line([(13, 5), (18, 5)], (64, 68, 52))       # kevlar layer band
        elif kind == "nomex":
            p.line([(13, 4), (18, 4)], (224, 120, 48))     # heat layer stripe
        elif kind == "rubber":
            for x in range(13, 19):                        # rubber hexagons
                for y in range(2, 7):
                    if x % 2 == 0 and y % 2 == 0:
                        p.px([(x, y)], (96, 96, 104))
        elif kind == "military":
            p.px([(17, 3)], (200, 204, 200))               # professional finish glint
        else:
            p.px([(14, 3), (16, 4)], (170, 174, 180))      # rough 3D-print finish
        return im
    if sid == "helmet_skull":
        im = tpl("leather_armor_helmet", (208, 200, 180))  # wolf skull bone
        p = Pen(im, dy)
        p.px([(13, 1), (17, 1)], (208, 200, 180))          # ear points
        p.rect(15, 4, 18, 5, (44, 38, 30))                 # eye sockets
        p.poly([(18, 6), (21, 7), (21, 8), (18, 9)], (198, 188, 166),
               outline=(120, 110, 92))                     # snout
        p.px([(21, 7)], (44, 38, 30))                      # nose
        p.px([(18, 9), (20, 9)], (120, 110, 92))           # teeth ticks
        p.line([(13, 9), (17, 9)], (96, 66, 40))           # leather strap
        return im

    # --- hats / head misc ---
    if sid == "combo_cover":
        im = tpl("hat_ball", (234, 234, 230))               # white peaked cap
        p = Pen(im, dy)
        p.line([(13, 5), (18, 5)], (36, 42, 72))           # navy band
        p.rect(18, 5, 21, 6, (28, 30, 40))                 # black peak
        p.px([(17, 4)], GOLD)                              # badge
        return im
    if sid == "counterweight_pouch":
        def f():
            im = blank(); p = Pen(im)
            p.rect(13, 3, 18, 3, (70, 80, 52))             # helmet strap
            p.rect(10, 3, 13, 7, (94, 106, 66), outline=(52, 60, 36))
            p.line([(10, 5), (13, 5)], (52, 60, 36))       # flap
            return im
        return drawn(f)
    if sid == "drinking_hat":
        def f():
            im = blank(); p = Pen(im)
            p.rect(13, 3, 18, 3, (52, 84, 160))            # harness strap
            p.rect(11, 1, 13, 5, (64, 110, 196), outline=DARK)   # can, back side
            p.rect(18, 2, 19, 5, (64, 110, 196), outline=DARK)   # can, front edge
            p.px([(12, 1), (18, 2)], (210, 216, 224))      # can tops
            p.line([(13, 1), (16, 0), (18, 2)], (200, 80, 64))   # hose over top
            p.line([(18, 5), (18, 7)], (200, 80, 64))      # straw to mouth
            return im
        return drawn(f)
    if sid == "pointed_hat":
        def f():
            im = blank(); p = Pen(im)
            p.poly([(12, 5), (19, 5), (16, 1), (18, 0), (15, 0), (13, 2)],
                   (88, 90, 100), outline=DARK)            # witch cone, bent tip
            p.rect(11, 5, 20, 5, (62, 64, 72), outline=DARK)     # brim
            p.px([(16, 5)], GOLD)                          # buckle
            return im
        return drawn(f)
    if sid == "nun_wimple":
        im = tpl("balaclava", (238, 238, 234))
        clear_rect(im, 15, 4 + dy, 17, 8 + dy)             # face opening
        p = Pen(im, dy)
        p.rect(12, 5, 13, 12, (238, 238, 234), outline=(170, 170, 164))  # veil, back
        p.rect(18, 5, 18, 11, (238, 238, 234), outline=(170, 170, 164))  # veil, front
        return im
    if sid == "tefillin_head":
        def f():
            im = blank(); p = Pen(im)
            p.rect(13, 3, 18, 3, (40, 32, 28))             # leather strap
            p.rect(15, 1, 17, 3, (24, 22, 24), outline=(90, 84, 80))  # box
            p.px([(13, 4), (13, 5), (13, 6)], (40, 32, 28))  # strap tail
            return im
        return drawn(f)
    if sid == "bostonchan_wig":
        # existing long blue hair overlay, gender-matched
        return load(f"overlay_{'male' if g == 'm' else 'female'}"
                    "_mutation_hair_long_var_blue")
    if sid in ("attachable_ear_muffs", "attachable_ear_muffs_on",
               "powered_earmuffs", "powered_earmuffs_on"):
        color = (226, 184, 48) if sid.startswith("attachable") else (58, 96, 178)
        if sid == "attachable_ear_muffs":
            def f():  # raised, not yet in working position
                im = blank(); p = Pen(im)
                p.line([(13, 2), (18, 2)], DARK)
                p.rect(13, 1, 15, 3, color, outline=DARK)
                return im
            return drawn(f)
        im = tpl("hat_noise_cancelling", color)
        if sid == "powered_earmuffs_on":
            Pen(im, dy).px([(14, 6)], (96, 230, 130))      # power LED
        return im
    if sid in ("nape_protector", "mesh_nape_protector", "kevlar_nape_protector"):
        color = {"nape_protector": (66, 162, 182),
                 "mesh_nape_protector": (226, 196, 64),
                 "kevlar_nape_protector": (66, 68, 74)}[sid]
        def f():
            im = blank(); p = Pen(im)
            p.rect(13, 3, 16, 3, DARK)                     # helmet strap
            p.poly([(12, 4), (14, 4), (13, 11), (11, 11)], color,
                   outline=tuple(int(c * 0.6) for c in color))  # nape flap
            if sid == "mesh_nape_protector":
                for y in range(5, 11, 2):
                    p.px([(12, y)], (120, 100, 32))        # mesh holes
            if sid == "kevlar_nape_protector":
                p.line([(12, 7), (13, 7)], (110, 114, 122))  # quilt seam
            return im
        return drawn(f)
    if sid == "iotv_neck_plate" or sid.startswith("throat_guard_"):
        color = {"iotv_neck_plate": (66, 68, 74),
                 "throat_guard_canvas": (196, 198, 200),
                 "throat_guard_cut_resistant": (58, 60, 66),
                 "throat_guard_mercenary": (74, 82, 66),
                 "throat_guard_nylon": (110, 168, 216),
                 "throat_guard_plastic": (62, 64, 70)}[sid]
        im = keep_rows(tpl("scarf", color), 8 + dy)        # collar around neck
        p = Pen(im, dy)
        p.rect(15, 9, 19, 12, tuple(int(c * 0.9) for c in color),
               outline=tuple(int(c * 0.55) for c in color))  # front plate
        if sid == "throat_guard_plastic":
            p.px([(16, 10), (17, 10)], (200, 206, 214))    # glossy highlight
        return im
    if sid == "integrated_lynx_fur":
        im = keep_rows(tpl("scarf", (168, 132, 92)), 8 + dy)  # fur ruff at neck
        p = Pen(im, dy)
        p.px([(14, 10), (17, 11), (15, 12), (18, 10)], (90, 64, 40))  # lynx spots
        return fuzzy(im, (128, 98, 66), seed=5)

    # --- jaw / mouth ---
    if sid in ("ballistic_mandible_guard", "plastic_mandible_guard",
               "plastic_chin_guard"):
        color = {"ballistic_mandible_guard": (62, 64, 70),
                 "plastic_mandible_guard": (120, 178, 224),
                 "plastic_chin_guard": (198, 200, 204)}[sid]
        def f():
            im = blank(); p = Pen(im)
            if sid == "plastic_chin_guard":
                p.poly([(16, 8), (19, 8), (19, 9), (17, 10)], color,
                       outline=tuple(int(c * 0.6) for c in color))
                p.px([(14, 7), (14, 8)], DARK)             # strap
            else:
                p.poly([(13, 7), (19, 6), (20, 8), (19, 10), (14, 10)], color,
                       outline=tuple(int(c * 0.55) for c in color))
                p.px([(17, 8), (18, 9)], tuple(int(c * 0.6) for c in color))  # vents
                p.px([(13, 5), (13, 6)], DARK)             # helmet strap
            return im
        return drawn(f)
    if sid == "mouthpiece":
        def f():
            im = blank(); p = Pen(im)
            p.rect(15, 7, 18, 7, (232, 196, 48))           # yellow mouthguard
            p.px([(16, 7)], (255, 240, 170))
            return im
        return drawn(f)
    if sid in ("vampire_fangs", "integrated_vampire_fangs", "integrated_fangs"):
        def f():
            im = blank(); p = Pen(im)
            p.line([(15, 7), (18, 7)], (90, 40, 40))       # mouth line
            p.px([(15, 8), (18, 8)], (246, 246, 240))      # fangs
            if sid != "vampire_fangs":
                p.px([(18, 9)], (246, 246, 240))           # longer integrated fang
            return im
        return drawn(f)
    if sid == "integrated_fangs_spider":
        def f():
            im = blank(); p = Pen(im)
            p.line([(15, 7), (18, 7)], (70, 44, 30))
            p.px([(15, 7), (15, 8), (16, 9)], (110, 76, 48))   # curved fang
            p.px([(18, 7), (19, 8), (19, 9)], (110, 76, 48))
            return im
        return drawn(f)
    if sid == "integrated_mandibles":
        def f():
            im = blank(); p = Pen(im)
            p.px([(14, 6), (13, 7), (13, 8), (14, 9), (14, 8)], (104, 98, 108))  # pincer
            p.px([(19, 6), (20, 7), (20, 8), (19, 9), (19, 8)], (104, 98, 108))
            p.px([(14, 7), (19, 7)], (150, 146, 140))      # teeth glints
            return im
        return drawn(f)

    raise KeyError(f"unclassified item: {sid}")


def main():
    rows = json.load(open(ITEMS))
    sids = sorted(r["sid"] for r in rows)
    os.makedirs(OUT, exist_ok=True)
    entries = []
    for sid in sids:
        for g, gender in (("m", "male"), ("f", "female")):
            im = build(sid, g)
            assert im.size == (32, 36), (sid, im.size)
            assert im.getbbox(), f"empty sprite: {sid}_{g}"
            im.save(os.path.join(OUT, f"{sid}_worn_{g}.png"))
            entries.append({"id": f"overlay_{gender}_worn_{sid}",
                            "fg": f"{sid}_worn_{g}", "bg": ""})
    entries.sort(key=lambda e: e["id"])
    with open(os.path.join(OUT, "tier3_head.json"), "w") as fh:
        json.dump(entries, fh, indent=2)
        fh.write("\n")
    print(f"{len(sids)} items, {len(entries)} sprites+entries -> {OUT}")


if __name__ == "__main__":
    sys.exit(main())
