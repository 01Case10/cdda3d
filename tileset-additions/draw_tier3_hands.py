#!/usr/bin/env python3
"""Tier-3 worn overlays: HANDS/JEWELRY batch (119 items).

Deterministic PIL generator. Regenerates every PNG + tier3_hands.json
byte-identically on re-run (no randomness).

Derivation sources (base UltimateCataclysm, read-only):
  - Geometry: bead_bracelet_worn (left wrist band, bbox x9-12 y16-19),
    overlay_worn_gold_ring (single finger pixel at 11,18),
    overlay_male_worn_wristwatch (left wrist x9-11 y16-17),
    gloves_leather_m/f + armored_gloves_m/f + gloves_winter_m/f masks
    (left hand x10-13 y16-19; right hand raised, x19-22 y13-16).
    Bracelets/watches are drawn on BOTH wrists per batch spec; the right
    band sits on the raised right wrist (y16), not mirrored down beside
    the torso where it would float.
  - Colors: sampled from each item's ground sprite palette in the base
    pack (metal ramps + gem accent pixels), embedded below as constants
    so re-runs are byte-identical without depending on the symlink.
  - Gloves: existing glove overlay masks recolored by luminance ramp,
    preserving the template shading; outlines stay darkest.
"""
import json
import os

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(
    HERE, "UltimateCataclysm", "pngs_human_body_32x36",
    "overlay", "worn", "tier3_hands",
)
BASE = os.path.join(
    HERE, "..", "fork-src", "tilesets", "gfx", "UltimateCataclysm",
    "pngs_human_body_32x36", "overlay", "worn",
)

SIDS = ['alexandrite_gold_bracelet', 'alexandrite_platinum_bracelet', 'alexandrite_silver_bracelet', 'amethyst_gold_bracelet', 'amethyst_platinum_bracelet', 'amethyst_silver_bracelet', 'aquamarine_gold_bracelet', 'aquamarine_platinum_bracelet', 'aquamarine_silver_bracelet', 'art_bomorrean', 'art_ring', 'blue_topaz_gold_bracelet', 'blue_topaz_platinum_bracelet', 'blue_topaz_silver_bracelet', 'bracelet_friendship', 'candy_bracelet', 'ch_brigandine_hands', 'ch_brigandine_hands_xs', 'citrine_gold_bracelet', 'citrine_platinum_bracelet', 'citrine_silver_bracelet', 'copper_bracelet', 'copper_ring', 'cowrie_bracelet', 'diamond_gold_bracelet', 'diamond_platinum_bracelet', 'diamond_ring', 'diamond_silver_bracelet', 'diving_watch', 'emerald_gold_bracelet', 'emerald_platinum_bracelet', 'emerald_silver_bracelet', 'fitness_band', 'flashlight_mount_wrist', 'game_watch', 'garnet_gold_bracelet', 'garnet_platinum_bracelet', 'garnet_silver_bracelet', 'gauntlet_fencing', 'gauntlet_fencing_l', 'gloves_eod', 'gold_bracelet', 'gold_watch', 'hc_brigandine_hands', 'hc_brigandine_hands_xs', 'integrated_chitin3_claws', 'integrated_claws', 'integrated_claws_rat', 'integrated_claws_st', 'integrated_giant_pincer', 'integrated_talons', 'knuckle_brass', 'knuckle_impact', 'knuckle_nail', 'knuckle_skewer', 'knuckle_steel', 'knuckle_steel_forged', 'lc_brigandine_hands', 'lc_brigandine_hands_xs', 'mc_brigandine_hands', 'mc_brigandine_hands_xs', 'mininuke', 'mininuke_act', 'onyx_gold_bracelet', 'onyx_platinum_bracelet', 'onyx_silver_bracelet', 'opal_gold_bracelet', 'opal_platinum_bracelet', 'opal_silver_bracelet', 'pearl_gold_bracelet', 'pearl_platinum_bracelet', 'pearl_silver_bracelet', 'peridot_gold_bracelet', 'peridot_platinum_bracelet', 'peridot_silver_bracelet', 'platinum_bracelet', 'platinum_watch', 'qt_brigandine_hands', 'qt_brigandine_hands_xs', 'rad_monitor', 'ring_engagement', 'ring_purity', 'ring_signet', 'ring_wedding', 'ruby_gold_bracelet', 'ruby_platinum_bracelet', 'ruby_silver_bracelet', 'sapphire_gold_bracelet', 'sapphire_platinum_bracelet', 'sapphire_silver_bracelet', 'sf_watch', 'silver_bracelet', 'silver_watch', 'smart_watch', 'smart_watch_adv', 'teleumbrella', 'thermal_gloves', 'thermal_gloves_on', 'toolset', 'tourmaline_gold_bracelet', 'tourmaline_platinum_bracelet', 'tourmaline_silver_bracelet', 'xl_ch_brigandine_hands', 'xl_hc_brigandine_hands', 'xl_knuckle_brass', 'xl_knuckle_impact', 'xl_knuckle_nail', 'xl_knuckle_skewer', 'xl_knuckle_steel', 'xl_knuckle_steel_forged', 'xl_lc_brigandine_hands', 'xl_mc_brigandine_hands', 'xl_qt_brigandine_hands', 'xs_knuckle_brass', 'xs_knuckle_impact', 'xs_knuckle_nail', 'xs_knuckle_skewer', 'xs_knuckle_steel', 'xs_knuckle_steel_forged']

# Metal ramps (dark, mid, main, light), sampled from ground sprites.
METALS = {
    "gold":     [(153, 133, 43), (177, 157, 65), (202, 196, 73), (226, 227, 109)],
    "platinum": [(147, 147, 147), (165, 165, 165), (215, 215, 215), (255, 255, 255)],
    "silver":   [(122, 117, 151), (134, 130, 165), (170, 160, 202), (216, 200, 255)],
    "copper":   [(143, 66, 30), (177, 82, 37), (215, 127, 33), (247, 156, 69)],
    "brass":    [(132, 134, 9), (145, 147, 15), (167, 169, 40), (192, 194, 74)],
    "steel":    [(100, 100, 100), (121, 121, 121), (135, 141, 141), (167, 169, 169)],
    "darksteel": [(45, 45, 45), (68, 68, 68), (100, 100, 100), (135, 141, 141)],
    "black":    [(12, 12, 12), (28, 28, 28), (40, 40, 40), (70, 70, 70)],
}

# Gem accent colors, sampled from the gem pixels of the ground sprites
# (dark gems lightened ~1.3x so a 1-2px accent reads on skin).
GEMS = {
    "alexandrite": (79, 171, 47),
    "amethyst": (156, 40, 191),
    "aquamarine": (0, 200, 205),
    "blue_topaz": (30, 155, 235),
    "citrine": (235, 170, 20),
    "diamond": (246, 255, 240),
    "emerald": (30, 215, 40),
    "garnet": (230, 95, 50),
    "onyx": (35, 35, 40),
    "opal": (215, 140, 175),
    "pearl": (235, 228, 220),
    "peridot": (95, 230, 70),
    "ruby": (240, 25, 50),
    "sapphire": (45, 95, 255),
    "tourmaline": (235, 135, 185),
}


def canvas():
    return Image.new("RGBA", (32, 36), (0, 0, 0, 0))


def put(im, pts):
    for (x, y), c in pts:
        im.putpixel((x, y), c + (255,))


def bracelet(metal, gem=None):
    """Band on both wrists; gem pixels centred on each band."""
    d, m, main, light = METALS[metal]
    g = gem if gem is not None else light
    g2 = gem if gem is not None else main
    if gem is not None and sum(gem) < 150:  # onyx: gray facet so it reads
        g2 = (105, 105, 118)
    im = canvas()
    put(im, [
        # left wrist (bead_bracelet_worn geometry)
        ((9, 16), d), ((10, 16), main), ((11, 16), light), ((12, 16), d),
        ((9, 17), m), ((10, 17), g), ((11, 17), g2), ((12, 17), d),
        # right wrist (raised hand, band row under the hand)
        ((19, 16), d), ((20, 16), g), ((21, 16), g2), ((22, 16), d),
        ((19, 17), m),
    ])
    return im


def bead_bracelet(colors):
    """Strung-bead bracelet (friendship / candy / cowrie)."""
    im = canvas()
    left = [(9, 16), (10, 16), (11, 16), (12, 16),
            (9, 17), (10, 17), (11, 17), (12, 17)]
    right = [(19, 16), (20, 16), (21, 16), (22, 16), (19, 17)]
    for i, p in enumerate(left + right):
        put(im, [(p, colors[i % len(colors)])])
    return im


def watch(band, face, accent):
    """Watch/device on both wrists (wristwatch template geometry)."""
    bd, bm, bmain, blight = band
    im = canvas()
    put(im, [
        ((9, 16), bd), ((10, 16), face), ((11, 16), accent), ((12, 16), bd),
        ((10, 17), bm), ((11, 17), bd),
        ((19, 16), bd), ((20, 16), face), ((21, 16), accent), ((22, 16), bd),
        ((20, 17), bm),
    ])
    return im


def ring(metal, gem=None, extra=()):
    """Finger ring at the existing overlay_worn_*_ring pixel (11,18)."""
    d, m, main, light = METALS[metal]
    im = canvas()
    pts = [((11, 18), light), ((12, 18), d)]
    if gem is not None:
        pts.append(((11, 17), gem))
    pts.extend(extra)
    put(im, pts)
    return im


def load_template(rel):
    return Image.open(os.path.join(BASE, rel)).convert("RGBA")


def recolor(template, ramp):
    """Map template pixels onto ramp (dark..light) by luminance rank."""
    px = [(x, y, template.getpixel((x, y)))
          for y in range(36) for x in range(32)
          if template.getpixel((x, y))[3] > 0]
    lums = sorted({round(0.299 * r + 0.587 * g + 0.114 * b)
                   for _, _, (r, g, b, a) in px})
    im = canvas()
    for x, y, (r, g, b, a) in px:
        lum = round(0.299 * r + 0.587 * g + 0.114 * b)
        rank = lums.index(lum)
        idx = round(rank * (len(ramp) - 1) / max(1, len(lums) - 1))
        im.putpixel((x, y), ramp[idx] + (255,))
    return im


def glove_pair(template_rel_m, template_rel_f, ramp, marks=()):
    out = {}
    for gender, rel in (("m", template_rel_m), ("f", template_rel_f)):
        im = recolor(load_template(rel), ramp)
        for (x, y), c in marks:
            if im.getpixel((x, y))[3] > 0:
                im.putpixel((x, y), c + (255,))
        out[gender] = im
    return out


# Brigandine steel tiers (mild -> tempered); xs/xl share the normal art.
BRIGANDINE = {
    "lc": [(52, 54, 58), (84, 88, 94), (118, 124, 132), (155, 163, 172)],
    "mc": [(48, 52, 58), (88, 96, 106), (130, 140, 152), (172, 182, 194)],
    "hc": [(55, 60, 68), (102, 112, 124), (152, 164, 178), (200, 212, 224)],
    "ch": [(40, 44, 54), (76, 84, 100), (116, 128, 148), (162, 176, 196)],
    "qt": [(38, 48, 72), (72, 92, 128), (112, 140, 182), (168, 198, 232)],
}
RIVETS = [((11, 17), (30, 30, 34)), ((12, 18), (30, 30, 34)),
          ((20, 14), (30, 30, 34)), ((21, 15), (30, 30, 34))]


def knuckles(band, bumps, extra=()):
    d, m, main, light = band
    im = canvas()
    pts = [
        ((10, 18), main), ((11, 18), light), ((12, 18), main), ((13, 18), d),
        ((19, 14), d), ((20, 14), light), ((21, 14), main), ((22, 14), main),
    ]
    pts += [((x, 19), bumps) for x in (10, 12)]
    pts += [((x, 13), bumps) for x in (20, 22)]
    pts += list(extra)
    put(im, pts)
    return im


def claws(color, dark, long=False, index_only=False):
    im = canvas()
    if index_only:  # talons: index fingers only
        put(im, [((12, 19), color), ((12, 20), color), ((12, 21), dark),
                 ((22, 13), color), ((22, 12), color), ((22, 11), dark)])
        return im
    pts = [((10, 20), color), ((11, 20), color), ((12, 19), color),
           ((11, 21), dark),
           ((19, 13), color), ((20, 12), color), ((21, 13), color),
           ((22, 13), dark)]
    if long:
        pts += [((10, 21), dark), ((19, 12), dark), ((21, 12), color)]
    put(im, pts)
    return im


def draw(sid):
    """Return {'m': Image, 'f': Image} for one item."""
    same = lambda im: {"m": im, "f": im.copy()}

    # --- gem bracelets: <gem>_<metal>_bracelet -------------------------
    for gem_name, gem_color in GEMS.items():
        for metal in ("gold", "platinum", "silver"):
            if sid == f"{gem_name}_{metal}_bracelet":
                return same(bracelet(metal, gem_color))
    # --- plain / special bracelets -------------------------------------
    if sid in ("gold_bracelet", "platinum_bracelet", "silver_bracelet",
               "copper_bracelet"):
        return same(bracelet(sid.split("_")[0]))
    if sid == "bracelet_friendship":
        return same(bead_bracelet([(215, 40, 40), (240, 180, 40),
                                   (40, 170, 80), (50, 110, 230),
                                   (150, 70, 200)]))
    if sid == "candy_bracelet":  # pastel candy palette from ground sprite
        return same(bead_bracelet([(255, 250, 188), (253, 167, 207),
                                   (182, 234, 255), (249, 183, 125),
                                   (201, 94, 143)]))
    if sid == "cowrie_bracelet":  # white shells, dark slit every 3rd bead
        return same(bead_bracelet([(245, 240, 228), (232, 222, 200),
                                   (70, 58, 48)]))
    # --- rings ----------------------------------------------------------
    if sid == "copper_ring":
        return same(ring("copper"))
    if sid == "ring_wedding":
        return same(ring("gold"))
    if sid == "ring_purity":
        return same(ring("silver"))
    if sid == "ring_signet":
        return same(ring("gold", gem=(120, 95, 35)))
    if sid == "ring_engagement":
        return same(ring("gold", gem=GEMS["diamond"]))
    if sid == "diamond_ring":  # bigger stone than engagement ring
        return same(ring("gold", gem=GEMS["diamond"],
                         extra=[((12, 17), (206, 214, 201))]))
    if sid == "art_ring":  # gold band, amber with dark worm spiral
        return same(ring("gold", gem=(235, 145, 35),
                         extra=[((12, 17), (90, 50, 20))]))
    if sid == "art_bomorrean":  # three interlocked gold rings
        im = canvas()
        d, m, main, light = METALS["gold"]
        put(im, [((10, 17), light), ((11, 17), main), ((12, 17), d),
                 ((10, 18), m), ((11, 18), light), ((12, 18), m),
                 ((11, 19), main), ((12, 19), (255, 240, 160))])
        return same(im)
    # --- watches / wrist devices ---------------------------------------
    if sid == "gold_watch":
        return same(watch(METALS["brass"], (245, 240, 210), (60, 55, 20)))
    if sid == "platinum_watch":
        return same(watch(METALS["platinum"], (240, 244, 248), (90, 100, 115)))
    if sid == "silver_watch":
        return same(watch(METALS["silver"], (235, 242, 248), (70, 85, 110)))
    if sid == "sf_watch":  # fancy: gold band, white face, red accent
        return same(watch(METALS["gold"], (250, 248, 240), (200, 40, 50)))
    if sid == "diving_watch":  # steel band, black face, cyan marker
        return same(watch([(90, 105, 118), (130, 148, 162),
                           (170, 194, 210), (217, 229, 236)],
                          (15, 20, 28), (60, 220, 235)))
    if sid == "game_watch":
        return same(watch(METALS["darksteel"], (90, 200, 90), (220, 50, 50)))
    if sid == "smart_watch":
        return same(watch(METALS["black"], (40, 160, 220), (160, 230, 255)))
    if sid == "smart_watch_adv":
        return same(watch(METALS["black"], (70, 210, 255), (255, 255, 255)))
    if sid == "fitness_band":
        return same(watch(METALS["black"], (30, 200, 170), (30, 200, 170)))
    if sid == "rad_monitor":
        return same(watch(METALS["darksteel"], (60, 220, 60), (240, 220, 40)))
    if sid == "flashlight_mount_wrist":  # strap + empty mount block
        im = watch(METALS["darksteel"], (70, 74, 80), (45, 48, 52))
        put(im, [((10, 15), (90, 96, 104)), ((11, 15), (60, 64, 70)),
                 ((20, 15), (90, 96, 104)), ((21, 15), (60, 64, 70))])
        return same(im)
    # --- brigandine gloves ---------------------------------------------
    for tier, ramp in BRIGANDINE.items():
        if sid in (f"{tier}_brigandine_hands", f"{tier}_brigandine_hands_xs",
                   f"xl_{tier}_brigandine_hands"):
            return glove_pair("armour_antique/armored_gloves_m.png",
                              "armour_antique/armored_gloves_f.png",
                              ramp, marks=RIVETS)
    # --- fencing gauntlet (single hand) / EOD pads / thermal gloves ----
    if sid in ("gauntlet_fencing", "gauntlet_fencing_l"):
        ramp = [(120, 112, 100), (175, 168, 152), (215, 208, 192),
                (245, 240, 228)]
        out = {}
        for gender in ("m", "f"):
            im = recolor(load_template(f"gloves/gloves_leather_{gender}.png"),
                         ramp)
            keep_right = sid == "gauntlet_fencing"  # covers hand_r
            for y in range(36):
                for x in range(32):
                    if (x >= 16) != keep_right:
                        im.putpixel((x, y), (0, 0, 0, 0))
            cuff = [(20, 16), (21, 16)] if keep_right else [(10, 16), (11, 16)]
            put(im, [(p, (150, 155, 165)) for p in cuff])  # cotton wrist
            out[gender] = im
        return out
    if sid == "gloves_eod":  # pads over backs of hands only
        ramp = [(52, 56, 44), (88, 94, 72), (124, 132, 102), (160, 168, 134)]
        out = glove_pair("armour_antique/armored_gloves_m.png",
                         "armour_antique/armored_gloves_f.png", ramp)
        for im in out.values():
            for y in range(36):
                for x in range(32):
                    back = (x < 16 and y <= 17) or (x >= 16 and y <= 15)
                    if not back:
                        im.putpixel((x, y), (0, 0, 0, 0))
        return out
    if sid in ("thermal_gloves", "thermal_gloves_on"):
        ramp = [(70, 72, 78), (118, 122, 130), (165, 170, 178),
                (205, 210, 216)]
        wire = (255, 110, 30) if sid.endswith("_on") else (90, 60, 50)
        marks = [((11, 17), wire), ((12, 18), wire),
                 ((20, 14), wire), ((21, 15), wire),
                 ((10, 16), (40, 42, 48))]
        return glove_pair("gloves/gloves_winter_m.png",
                          "gloves/gloves_winter_f.png", ramp, marks=marks)
    # --- knuckles (xs/xl share normal art) ------------------------------
    base = sid
    for prefix in ("xs_", "xl_"):
        if base.startswith(prefix):
            base = base[len(prefix):]
    if base == "knuckle_brass":
        return same(knuckles(METALS["brass"], METALS["brass"][0]))
    if base == "knuckle_steel_forged":
        return same(knuckles([(110, 118, 128), (150, 160, 172),
                              (190, 200, 212), (228, 236, 244)],
                             (90, 98, 108)))
    if base == "knuckle_steel":  # scrap: rusty dark steel
        return same(knuckles([(58, 48, 42), (92, 78, 66), (128, 108, 88),
                              (160, 138, 112)], (45, 38, 34)))
    if base == "knuckle_impact":  # padded dark band, red strike pads
        return same(knuckles(METALS["black"], (200, 45, 45)))
    if base == "knuckle_nail":  # wood squares, nails through
        wood = [(80, 58, 36), (118, 88, 54), (152, 116, 74), (184, 146, 98)]
        return same(knuckles(wood, (170, 175, 182),
                             extra=[((10, 20), (200, 205, 212)),
                                    ((12, 20), (200, 205, 212)),
                                    ((20, 12), (200, 205, 212)),
                                    ((22, 12), (200, 205, 212))]))
    if base == "knuckle_skewer":  # single long spike per fist
        spike = (205, 212, 220)
        return same(knuckles(METALS["steel"], METALS["steel"][0],
                             extra=[((11, 19), spike), ((11, 20), spike),
                                    ((11, 21), (150, 158, 166)),
                                    ((20, 12), spike), ((20, 11), spike),
                                    ((20, 10), (150, 158, 166))]))
    # --- integrated claws / talons / pincer / toolset -------------------
    if sid == "integrated_claws":
        return same(claws((95, 95, 100), (45, 45, 50)))
    if sid == "integrated_claws_rat":
        return same(claws((120, 105, 88), (70, 58, 46), long=True))
    if sid == "integrated_claws_st":
        return same(claws((205, 215, 225), (140, 152, 164)))
    if sid == "integrated_chitin3_claws":  # sclerotin, chitin palette
        return same(claws((162, 72, 56), (59, 15, 18), long=True))
    if sid == "integrated_talons":
        return same(claws((80, 78, 84), (35, 34, 38), index_only=True))
    if sid == "integrated_giant_pincer":  # right hand only
        im = canvas()
        put(im, [((19, 13), (100, 41, 49)), ((20, 12), (162, 72, 56)),
                 ((21, 11), (191, 122, 85)), ((22, 11), (162, 72, 56)),
                 ((23, 12), (100, 41, 49)),
                 ((19, 15), (59, 15, 18)), ((20, 14), (132, 52, 57)),
                 ((21, 14), (100, 41, 49)), ((22, 15), (162, 72, 56)),
                 ((23, 14), (191, 122, 85)), ((20, 16), (59, 15, 18)),
                 ((21, 16), (100, 41, 49))])
        return same(im)
    if sid == "toolset":  # bionic finger tools, steel tips
        im = canvas()
        put(im, [((10, 19), (170, 178, 188)), ((12, 19), (140, 148, 158)),
                 ((11, 20), (210, 218, 226)), ((13, 18), (110, 118, 128)),
                 ((19, 13), (170, 178, 188)), ((21, 13), (140, 148, 158)),
                 ((20, 12), (210, 218, 226)), ((22, 13), (110, 118, 128))])
        return same(im)
    # --- carried oddities with hand coverage ----------------------------
    if sid in ("mininuke", "mininuke_act"):
        # SADM transit container gripped at the left hand; green palette
        # sampled from the mininuke ground sprite.
        im = canvas()
        dark, mid, main, light = (27, 53, 7), (39, 75, 10), (71, 134, 20), (110, 175, 45)
        for y in range(18, 25):
            for x in range(6, 12):
                c = main if 7 <= x <= 10 and 19 <= y <= 23 else mid
                if x == 6 or y == 24:
                    c = dark
                im.putpixel((x, y), c + (255,))
        put(im, [((8, 17), dark), ((9, 17), dark), ((10, 17), mid),
                 ((7, 19), light), ((8, 20), (180, 174, 0)),
                 ((9, 22), (240, 225, 60)), ((8, 22), (240, 225, 60)),
                 ((10, 22), (240, 225, 60)), ((9, 23), (240, 225, 60))])
        if sid == "mininuke_act":
            put(im, [((10, 19), (255, 40, 40)), ((7, 21), (255, 120, 60))])
        return same(im)
    if sid == "teleumbrella":
        # Collapsed telescoping umbrella held in the raised right hand,
        # shaft angled down-right; dark palette from ground sprite.
        im = canvas()
        put(im, [((20, 14), (64, 65, 70)), ((21, 15), (44, 45, 50)),
                 ((21, 16), (70, 70, 78)), ((22, 17), (44, 45, 50)),
                 ((22, 18), (64, 65, 70)), ((23, 19), (36, 36, 40)),
                 ((24, 21), (28, 28, 32)), ((25, 22), (120, 124, 132)),
                 ((19, 13), (90, 94, 102))])
        return same(im)
    raise ValueError(f"unclassified sid: {sid}")


def main():
    os.makedirs(OUT, exist_ok=True)
    entries = []
    for sid in SIDS:
        imgs = draw(sid)
        for gender, label in (("m", "male"), ("f", "female")):
            name = f"{sid}_worn_{gender}"
            imgs[gender].save(os.path.join(OUT, name + ".png"))
            entries.append({"id": f"overlay_{label}_worn_{sid}",
                            "fg": name, "bg": ""})
    entries.sort(key=lambda e: e["id"])
    with open(os.path.join(OUT, "tier3_hands.json"), "w") as fh:
        json.dump(entries, fh, indent=1)
        fh.write("\n")
    print(f"{len(SIDS)} items, {len(entries)} entries -> {OUT}")


if __name__ == "__main__":
    main()
