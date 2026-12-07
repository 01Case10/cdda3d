#!/usr/bin/env python3
"""
Draw the missing feral-human / zed-cluster sprites from their descriptions.

Sources (fork-src/cdda/data/json/monsters/, CDDA 6a3e59e0):
  feral_humans.json (14) -- living humans gone feral: sailors with wrench /
    crash axe / mop / lug wrench, a Marine with rifle+bayonet, an officer
    with a service pistol, a fungus-infected cop in overgrown body armor,
    a shiv-wielding prisoner, and six serum test subjects in orange
    jumpsuit remnants (glowing-healthy, pipe-swinging, unscratched,
    sped-up/jerky, spear+ cobbled armor, darkness-blending). All carry
    looks_like "chud" (a dead-end string, not a monster id) so they need
    real sprites. Shared feral tells: bulging blackened veins, bloodshot
    wide eyes, twitching hunched posture.
  zed_misc.json (7) -- upright summoner (black_red), two regenerating
    quadrupeds (exposed churning muscle; the final is a dismantled-and-
    reassembled skeleton shape), an ocular zombie whose head is filled
    with eyes, a fursuited zombie caked in black goo, a crawling decayed
    grasper, and a glistening plaguebearer.
  zed_amphibian.json (12) -- zombie frogs/toads: colossal bullfrog,
    bioelectric frog (arcs across skin), bloated toad (sludge), treefrog
    (pale swivelling eyes), shadow leaper (flat, wreathed in darkness),
    warted monstrosity (sludge-bursting warts), death-mask toad (ossified
    face plate + beak), leaping husk (desiccated, cracked), batrachian
    mummy and smoker hulk (papery / smoke-fuming), gastro bufo (acid
    leaking from skin).
  zed_amalgamation.json (7) -- the amalgamations are NOT single fused
    humanoids in the data; each is its own creature plan, drawn as
    described: breather (featureless pink breathing flesh sac) and its
    hub, spotter (inflated white body on five dainty legs, two limbs
    tipped with head-sized compound eyes), corroder (gangly six-legger,
    green pustules feeding veins to blackened claws, jagged proboscis
    dripping caustic), jumper (feline-gait quadruped holding an almost-
    translucent membrane, raven beak with jagged black teeth), zapper
    (crablike, white armor plates, glowing organ, spark-tipped raised
    appendage), soldier (bear-like armored bulk, clubbed tail, talon
    limbs framing a vertical mouth on a smooth featureless head).

Design: one parameterized front-facing humanoid renderer (living-skin
and zombie-skin palettes, uniform/clothing colors, weapon props, feral
vein/eye tells), a crawler and two quadruped variants, a fursuit figure,
a parameterized front-facing frog/toad renderer, and dedicated
amalgamation renderers. Sheet placement by resolved volume (copy-from
chain): <100 L -> 32, 100-400 L -> 64, >400 L -> 96. Translucent
effects (speed-blur ghosts, shadow wreath, smoke haze, jumper membrane)
are painted on overlays and composited with Image.alpha_composite --
never semi-transparent body pixels. Dark outline, flat fills + one
highlight pass -- UltiCa monster style. Output is UltiCa decomposed
layout (png + tile-entry json per folder). This script only ever
creates/overwrites its own 40 folders.

DERIVATION (2026-12-01, Joey's standing rule: derive where possible):
nine of the feral/ocular sprites are no longer drawn from scratch --
each is a shipped UltiCa sprite (zombie cop / marine / soldier /
zombie_2) with only the alteration its def states applied: living
skin for the ferals (they are alive), blood, uniform recolour,
prison stripes, fungal overgrowth, and the def's weapon drawn at the
source's hand. Canvas = the base sprite's native 32x48. Alpha is
preserved from the source everywhere; all randomness seeds from the
variant id via rng_for, so re-runs are byte-identical.

The twelve zombie frogs/toads also derive, from the overlay's OWN
signed-off reptile-batch sprites (same tree, drawn by
draw_reptiles.py): each loads its base frog (foul megafrog / bigfrog
/ giganfrog, strange / odd giganfrog, foul toad, gray treefrog) and
applies only its def's alteration -- zombify, desiccate, bandages,
shadow aura, electric arcs, smoke, acid, bloat, the bone death mask,
bursting warts, pale empty eyes. The bases are front-facing: the
head is the TOP of the sprite (eye bumps at the top corners, mouth
line below them). Toad/treefrog bases upscale 2x NEAREST to the
64 tier; the husk keeps its base's native 32.
"""
from PIL import Image, ImageDraw
import json, math, os, random, zlib

BASE = os.path.dirname(os.path.abspath(__file__))

def rng_for(name):
    return random.Random(zlib.crc32(name.encode()))

OUTLINE = (24, 26, 22, 255)
# living human skin (ferals are alive, not corpses)
HSKIN = (198, 152, 116, 255); HSKIN_HI = (228, 184, 144, 255); HSKIN_DK = (164, 118, 84, 255)
HEALTHY = (214, 168, 128, 255); HEALTHY_HI = (240, 202, 160, 255)  # serum glow
# zombie skin
ZSKIN = (118, 132, 98, 255); ZSKIN_HI = (148, 162, 124, 255); ZSKIN_DK = (88, 102, 72, 255)
GORE = (122, 42, 37, 255); GORE_DK = (82, 28, 26, 255)
BONE = (216, 208, 188, 255); BONE_HI = (236, 230, 212, 255); BONE_DK = (166, 156, 136, 255)
VEIN = (38, 34, 40, 255)          # blackened bulging veins
STEEL = (150, 154, 160, 255); STEEL_DK = (96, 100, 108, 255)
NAVY = (40, 54, 100, 255); NAVY_DK = (27, 38, 72, 255)
ORANGE = (216, 110, 32, 255); ORANGE_DK = (178, 84, 22, 255)

class Ctx:
    def __init__(self, size):
        self.size = size
        self.img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        self.d = ImageDraw.Draw(self.img)
    def w(self, frac=1.0 / 32):
        return max(1, round(self.size * frac))
    def E(self, box, **kw):
        s = self.size
        self.d.ellipse([box[0] * s, box[1] * s, box[2] * s, box[3] * s], **kw)
    def P(self, pts, **kw):
        s = self.size
        self.d.polygon([(x * s, y * s) for x, y in pts], **kw)
    def L(self, pts, fill, width=None):
        s = self.size
        self.d.line([(x * s, y * s) for x, y in pts], fill=fill,
                    width=width if width else self.w())
    def R(self, box, **kw):
        s = self.size
        self.d.rectangle([box[0] * s, box[1] * s, box[2] * s, box[3] * s], **kw)

def stalk(ctx, x, y, h=0.11, lean=0.0, cap_r=0.030):
    """Short gray fungal stalk with cap, rooted at (x, y), growing up."""
    top_x, top_y = x + lean, y - h
    ctx.L([(x, y), ((x + top_x) / 2 + lean * 0.3, (y + top_y) / 2), (top_x, top_y)],
          OUTLINE, ctx.w(0.030))
    ctx.L([(x, y), ((x + top_x) / 2 + lean * 0.3, (y + top_y) / 2), (top_x, top_y)],
          (188, 188, 178, 255), ctx.w(0.016))
    ctx.E([top_x - cap_r, top_y - cap_r * 0.75, top_x + cap_r, top_y + cap_r * 0.75],
          fill=(148, 146, 136, 255), outline=OUTLINE, width=ctx.w(0.012))
    ctx.E([top_x - cap_r * 0.5, top_y - cap_r * 0.55, top_x + cap_r * 0.1, top_y],
          fill=(208, 206, 194, 255))

def sprout_cluster(ctx, cx, cy, r, rng, n=7):
    for _ in range(n):
        x = cx + rng.uniform(-r, r); y = cy + rng.uniform(-r * 0.7, r * 0.7)
        rr = rng.uniform(0.006, 0.016)
        ctx.E([x - rr, y - rr, x + rr, y + rr], fill=(172, 174, 160, 255),
              outline=OUTLINE, width=ctx.w(0.008))

def overlay_ellipse(ctx, box, fill):
    """Paint one translucent ellipse via a composited overlay."""
    ov = Image.new("RGBA", ctx.img.size, (0, 0, 0, 0))
    od = ImageDraw.Draw(ov)
    s = ctx.size
    od.ellipse([box[0] * s, box[1] * s, box[2] * s, box[3] * s], fill=fill)
    ctx.img.alpha_composite(ov)
    ctx.d = ImageDraw.Draw(ctx.img)

# ---------------------------------------------------------------- weapons
def draw_weapon(ctx, kind, hx, hy):
    """Prop in the right hand at (hx, hy), unit coords."""
    if kind == "wrench":  # massive wrench, jaw up
        ctx.L([(hx, hy + 0.10), (hx + 0.015, hy - 0.06)], OUTLINE, ctx.w(0.052))
        ctx.L([(hx, hy + 0.10), (hx + 0.015, hy - 0.06)], STEEL, ctx.w(0.034))
        ctx.E([hx - 0.005, hy - 0.115, hx + 0.055, hy - 0.045], fill=STEEL, outline=OUTLINE,
              width=ctx.w(0.01))
        ctx.E([hx + 0.018, hy - 0.125, hx + 0.052, hy - 0.088], fill=(0, 0, 0, 0))
        ctx.P([(hx + 0.030, hy - 0.118), (hx + 0.058, hy - 0.100), (hx + 0.030, hy - 0.078)],
              fill=STEEL)
    elif kind == "lug":  # four-way lug wrench
        ctx.L([(hx - 0.045, hy - 0.01), (hx + 0.055, hy - 0.01)], OUTLINE, ctx.w(0.040))
        ctx.L([(hx - 0.045, hy - 0.01), (hx + 0.055, hy - 0.01)], STEEL_DK, ctx.w(0.024))
        ctx.L([(hx + 0.005, hy - 0.075), (hx + 0.005, hy + 0.055)], OUTLINE, ctx.w(0.040))
        ctx.L([(hx + 0.005, hy - 0.075), (hx + 0.005, hy + 0.055)], STEEL_DK, ctx.w(0.024))
        for ex, ey in ((-0.045, -0.01), (0.055, -0.01), (0.005, -0.075), (0.005, 0.055)):
            ctx.E([hx + ex - 0.016, hy + ey - 0.016, hx + ex + 0.016, hy + ey + 0.016],
                  fill=STEEL, outline=OUTLINE, width=ctx.w(0.008))
    elif kind == "axe":  # crash axe, red head
        ctx.L([(hx - 0.03, hy + 0.13), (hx + 0.035, hy - 0.09)], OUTLINE, ctx.w(0.036))
        ctx.L([(hx - 0.03, hy + 0.13), (hx + 0.035, hy - 0.09)], (120, 84, 52, 255), ctx.w(0.020))
        ctx.P([(hx + 0.005, hy - 0.115), (hx + 0.085, hy - 0.095), (hx + 0.088, hy - 0.045),
               (hx + 0.02, hy - 0.055)], fill=(178, 44, 36, 255), outline=OUTLINE)
        ctx.P([(hx + 0.005, hy - 0.115), (hx - 0.028, hy - 0.085), (hx + 0.012, hy - 0.062)],
              fill=STEEL_DK, outline=OUTLINE)
    elif kind == "mop":  # stout mop, head down at the floor
        ctx.L([(hx - 0.075, hy - 0.16), (hx + 0.045, hy + 0.10)], OUTLINE, ctx.w(0.034))
        ctx.L([(hx - 0.075, hy - 0.16), (hx + 0.045, hy + 0.10)], (128, 96, 60, 255), ctx.w(0.018))
        for i in range(5):
            ox = (i - 2) * 0.016
            ctx.L([(hx + 0.045 + ox * 0.4, hy + 0.09), (hx + 0.055 + ox, hy + 0.185)],
                  (196, 190, 168, 255), ctx.w(0.013))
    elif kind == "rifle":  # rifle with gleaming bayonet, diagonal two-hand
        ctx.L([(0.30, 0.78), (0.76, 0.34)], OUTLINE, ctx.w(0.046))
        ctx.L([(0.30, 0.78), (0.76, 0.34)], (66, 52, 38, 255), ctx.w(0.028))
        ctx.L([(0.72, 0.375), (0.80, 0.295)], (30, 30, 32, 255), ctx.w(0.020))  # barrel
        ctx.P([(0.80, 0.295), (0.885, 0.225), (0.845, 0.285)], fill=(226, 230, 234, 255),
              outline=OUTLINE)  # bayonet
        ctx.R([0.44, 0.545, 0.52, 0.615], fill=(40, 40, 44, 255), outline=OUTLINE)  # magazine
    elif kind == "pistol":
        ctx.P([(hx, hy - 0.01), (hx + 0.075, hy - 0.01), (hx + 0.075, hy + 0.018),
               (hx + 0.022, hy + 0.018), (hx + 0.016, hy + 0.055), (hx, hy + 0.05)],
              fill=(36, 36, 40, 255), outline=OUTLINE)
    elif kind == "baton":
        ctx.L([(hx - 0.01, hy + 0.09), (hx + 0.045, hy - 0.075)], OUTLINE, ctx.w(0.042))
        ctx.L([(hx - 0.01, hy + 0.09), (hx + 0.045, hy - 0.075)], (44, 44, 50, 255), ctx.w(0.026))
        ctx.L([(hx + 0.005, hy + 0.028), (hx + 0.045, hy + 0.045)], (44, 44, 50, 255), ctx.w(0.016))
    elif kind == "shiv":
        ctx.L([(hx, hy + 0.03), (hx + 0.02, hy + 0.065)], (90, 70, 50, 255), ctx.w(0.018))
        ctx.P([(hx + 0.012, hy - 0.055), (hx + 0.036, hy + 0.032), (hx + 0.002, hy + 0.032)],
              fill=(214, 218, 222, 255), outline=OUTLINE)
    elif kind == "pipe":
        ctx.L([(hx - 0.02, hy + 0.12), (hx + 0.03, hy - 0.10)], OUTLINE, ctx.w(0.044))
        ctx.L([(hx - 0.02, hy + 0.12), (hx + 0.03, hy - 0.10)], STEEL_DK, ctx.w(0.027))
        ctx.E([hx + 0.012, hy - 0.128, hx + 0.052, hy - 0.088], fill=STEEL, outline=OUTLINE,
              width=ctx.w(0.008))  # fitting
    elif kind == "spear":  # homemade spear, long haft + pale blade
        ctx.L([(hx - 0.05, hy + 0.24), (hx + 0.045, hy - 0.20)], OUTLINE, ctx.w(0.032))
        ctx.L([(hx - 0.05, hy + 0.24), (hx + 0.045, hy - 0.20)], (122, 92, 56, 255), ctx.w(0.017))
        ctx.P([(hx + 0.045, hy - 0.20), (hx + 0.075, hy - 0.145), (hx + 0.028, hy - 0.115)],
              fill=(206, 210, 214, 255), outline=OUTLINE)

# ------------------------------------------------------------- humanoids
def humanoid(size, cfg, mid):
    """Front-facing figure. cfg keys: skin/hi/dk, shirt/shirt_dk, pants,
    weapon, hunch (0 upright .. 1 deep), plus boolean tells: veins,
    bloodshot, healthy, stains (rust/blood), oil, hair_wild, vest,
    fungal, cobbled (armor patches), blur (speed ghosts), dark (shadow
    blend), goo (black caking), sheen (wet glisten), mouth_open."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    skin = cfg.get("skin", ZSKIN); skin_hi = cfg.get("skin_hi", ZSKIN_HI)
    skin_dk = cfg.get("skin_dk", ZSKIN_DK)
    shirt = cfg.get("shirt", (88, 79, 66, 255)); shirt_dk = cfg.get("shirt_dk", (64, 57, 47, 255))
    pants = cfg.get("pants", (56, 57, 66, 255))
    hunch = cfg.get("hunch", 0.55)
    cx = 0.5
    hr = 0.082
    hy = 0.175 + hunch * 0.055
    sh_y = hy + hr + 0.045
    hip_y = 0.615
    sh, wa = 0.180, 0.112
    foot_y = 0.955
    # speed-blur ghosts first (landru): offset echoes of the whole figure
    ghost_boxes = None
    if cfg.get("blur"):
        ghost_boxes = []
        for gx in (-0.055, 0.055):
            ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
            od = ImageDraw.Draw(ov)
            s = size
            od.ellipse([(cx + gx - 0.115) * s, (hip_y - 0.02) * s, (cx + gx + 0.115) * s, (foot_y - 0.30) * s],
                       fill=(*ORANGE[:3], 52))
            od.ellipse([(cx + gx - hr) * s, (hy - hr) * s, (cx + gx + hr) * s, (hy + hr) * s],
                       fill=(*HSKIN[:3], 52))
            ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
    # legs
    for sgn, fwd in ((-1, 0.0), (1, 0.030)):
        lx = cx + sgn * wa * 0.52
        ctx.P([(lx - 0.045, hip_y), (lx + 0.045, hip_y),
               (lx + 0.052 + fwd * sgn, foot_y - 0.03), (lx - 0.030 + fwd * sgn, foot_y - 0.03)],
              fill=pants, outline=OUTLINE)
        ctx.E([lx - 0.052 + fwd * sgn, foot_y - 0.045, lx + 0.062 + fwd * sgn, foot_y - 0.005],
              fill=(40, 36, 32, 255), outline=OUTLINE, width=ctx.w(0.01))
    # torso
    ctx.P([(cx - sh, sh_y), (cx + sh, sh_y), (cx + wa, hip_y + 0.03), (cx - wa, hip_y + 0.03)],
          fill=shirt, outline=OUTLINE)
    ctx.P([(cx - sh * 0.82, sh_y + 0.02), (cx - sh * 0.2, sh_y + 0.02),
           (cx - wa * 0.3, hip_y * 0.86), (cx - wa * 0.82, hip_y * 0.86)], fill=shirt_dk)
    if cfg.get("oil"):  # grease/oil blotches
        for _ in range(6):
            x = rng.uniform(cx - sh * 0.9, cx + sh * 0.9); y = rng.uniform(sh_y + 0.02, hip_y)
            r = rng.uniform(0.014, 0.032)
            ctx.E([x - r, y - r * 0.7, x + r, y + r * 0.7], fill=(30, 28, 26, 255))
    if cfg.get("stains"):  # dried viscera / blood swaths
        for _ in range(7):
            x = rng.uniform(cx - sh, cx + sh); y = rng.uniform(sh_y, hip_y + 0.02)
            r = rng.uniform(0.016, 0.038)
            ctx.E([x - r, y - r * 0.75, x + r, y + r * 0.75],
                  fill=(112, 52, 38, 255) if rng.random() < 0.6 else (94, 44, 34, 255))
    if cfg.get("vest"):  # cop body armor over the shirt
        ctx.P([(cx - sh * 0.78, sh_y + 0.03), (cx + sh * 0.78, sh_y + 0.03),
               (cx + wa * 0.82, hip_y - 0.01), (cx - wa * 0.82, hip_y - 0.01)],
              fill=(38, 40, 46, 255), outline=OUTLINE)
        ctx.L([(cx - sh * 0.5, sh_y + 0.10), (cx + sh * 0.5, sh_y + 0.10)],
              (58, 60, 68, 255), ctx.w(0.014))
    if cfg.get("cobbled"):  # riot-armor/lab-supply patches over the jumpsuit
        for bx, by, bw, bh, col in ((-0.115, 0.05, 0.105, 0.13, (52, 56, 64, 255)),
                                   (0.012, 0.045, 0.10, 0.15, (168, 172, 176, 255)),
                                   (-0.055, 0.21, 0.115, 0.10, (44, 48, 56, 255))):
            ctx.R([cx + bx, sh_y + by, cx + bx + bw, sh_y + by + bh], fill=col, outline=OUTLINE)
        ctx.L([(cx - 0.13, sh_y + 0.30), (cx - 0.10, hip_y - 0.02)], (52, 56, 64, 255),
              ctx.w(0.030))  # shin guard hint
    # arms (weapon arm reaches lower)
    weapon = cfg.get("weapon")
    for sgn in (-1, 1):
        sx = cx + sgn * sh
        ex = cx + sgn * (sh + 0.055)
        ey = hip_y + 0.10 + (0.02 if sgn > 0 else 0.0)
        if weapon in ("rifle", "mop", "spear") and sgn < 0:
            ex, ey = cx - 0.10, 0.60  # off hand up the haft
        ctx.P([(sx - 0.026, sh_y), (sx + 0.026, sh_y), (ex + 0.026, ey), (ex - 0.026, ey)],
              fill=shirt if sgn < 0 else shirt_dk, outline=OUTLINE)
        ctx.E([ex - 0.030, ey - 0.012, ex + 0.030, ey + 0.038], fill=skin,
              outline=OUTLINE, width=ctx.w(0.01))
        if cfg.get("veins"):  # bulging veins down the forearm
            ctx.L([(sx + sgn * 0.01, sh_y + 0.07), (ex - sgn * 0.008, ey - 0.03)],
                  VEIN, ctx.w(0.011))
    # weapon behind the hand line for two-handers, else in right hand
    hx, hy2 = cx + sh + 0.055, hip_y + 0.10 + 0.02
    if weapon:
        draw_weapon(ctx, weapon, hx, hy2)
        # redraw the gripping hand over the haft
        ctx.E([hx - 0.028, hy2 - 0.010, hx + 0.028, hy2 + 0.034], fill=skin,
              outline=OUTLINE, width=ctx.w(0.01))
    # head
    ctx.E([cx - hr, hy - hr, cx + hr, hy + hr], fill=skin, outline=OUTLINE)
    ctx.E([cx - hr * 0.62, hy - hr * 0.78, cx + hr * 0.05, hy - hr * 0.05], fill=skin_hi)
    if cfg.get("hair_wild"):  # tangled hair spikes
        for i in range(6):
            a = math.pi * (0.08 + 0.84 * i / 5)
            x0 = cx + math.cos(a) * hr * 0.85; y0 = hy - math.sin(a) * hr * 0.8
            x1 = cx + math.cos(a) * hr * 1.35; y1 = hy - math.sin(a) * hr * 1.25
            ctx.L([(x0, y0), (x1, y1)], (52, 42, 32, 255), ctx.w(0.016))
    else:  # hair cap
        ctx.P([(cx - hr, hy - hr * 0.35), (cx - hr * 0.9, hy - hr * 0.95),
               (cx, hy - hr * 1.02), (cx + hr * 0.9, hy - hr * 0.95), (cx + hr, hy - hr * 0.35),
               (cx + hr * 0.55, hy - hr * 0.55), (cx - hr * 0.55, hy - hr * 0.55)],
              fill=cfg.get("hair", (58, 48, 38, 255)))
    # eyes: wide and staring; bloodshot = pale sclera + red flecks
    for sgn in (-1, 1):
        exx = cx + sgn * hr * 0.37
        if cfg.get("bloodshot") or cfg.get("living"):
            ctx.E([exx - 0.016, hy - 0.014, exx + 0.016, hy + 0.014], fill=(232, 226, 214, 255),
                  outline=OUTLINE, width=ctx.w(0.007))
            ctx.E([exx - 0.006, hy - 0.005, exx + 0.006, hy + 0.007], fill=(26, 24, 22, 255))
            if cfg.get("bloodshot"):
                ctx.L([(exx - 0.014, hy + 0.008), (exx - 0.004, hy + 0.003)], (178, 52, 44, 255),
                      ctx.w(0.008))
                ctx.L([(exx + 0.013, hy - 0.010), (exx + 0.004, hy - 0.002)], (178, 52, 44, 255),
                      ctx.w(0.008))
        else:  # sunken zombie eyes
            ctx.E([exx - 0.011, hy - 0.008, exx + 0.011, hy + 0.012], fill=(30, 28, 24, 255))
    # mouth: ragged panting (feral) or slack (zed)
    if cfg.get("living"):
        ctx.E([cx - 0.020, hy + hr * 0.52, cx + 0.016, hy + hr * 0.80], fill=(74, 40, 34, 255),
              outline=OUTLINE, width=ctx.w(0.008))
    else:
        ctx.L([(cx - hr * 0.3, hy + hr * 0.55), (cx + hr * 0.22, hy + hr * 0.62)],
              skin_dk, ctx.w(0.012))
    if cfg.get("veins"):  # blackened vein web on neck and face
        for pts in ([(cx - 0.03, hy + hr * 0.9), (cx - 0.045, hy + hr * 1.25), (cx - 0.03, sh_y)],
                    [(cx + 0.035, hy + hr * 0.9), (cx + 0.05, hy + hr * 1.2), (cx + 0.045, sh_y)],
                    [(cx - hr * 0.55, hy - 0.01), (cx - hr * 0.30, hy + 0.015), (cx - hr * 0.42, hy + 0.05)],
                    [(cx + hr * 0.5, hy + 0.02), (cx + hr * 0.28, hy - 0.01)]):
            ctx.L(pts, VEIN, ctx.w(0.010))
    if cfg.get("tattoo"):  # Marine forearm tattoo
        ctx.L([(cx - sh - 0.045, sh_y + 0.16), (cx - sh - 0.028, sh_y + 0.24)],
              (70, 84, 120, 255), ctx.w(0.014))
    if cfg.get("sheen"):  # plaguebearer: glistening fluids
        for _ in range(7):
            x = rng.uniform(cx - sh, cx + sh); y = rng.uniform(sh_y, hip_y + 0.05)
            r = rng.uniform(0.010, 0.022)
            ctx.E([x - r, y - r * 0.6, x + r, y + r * 0.6], fill=(226, 232, 190, 255))
        for _ in range(3):  # drips
            x = rng.uniform(cx - wa * 0.8, cx + wa * 0.8)
            ctx.L([(x, hip_y + 0.02), (x, hip_y + 0.075)], (196, 204, 140, 255), ctx.w(0.011))
    if cfg.get("fungal"):  # cop: armor overgrown with fungal matter
        sprout_cluster(ctx, cx - sh * 0.45, sh_y + 0.10, 0.045, rng, n=10)
        sprout_cluster(ctx, cx + sh * 0.40, sh_y + 0.20, 0.040, rng, n=9)
        sprout_cluster(ctx, cx + 0.01, hip_y - 0.08, 0.035, rng, n=7)
        stalk(ctx, cx - sh * 0.62, sh_y + 0.03, h=0.075, lean=-0.02, cap_r=0.024)
        stalk(ctx, cx + sh * 0.58, sh_y + 0.06, h=0.06, lean=0.025, cap_r=0.020)
    if cfg.get("dark"):  # anaximander: melts into shadow
        ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        od = ImageDraw.Draw(ov)
        s = size
        for box, a in (((0.06, 0.55, 0.94, 1.0), 120), ((0.16, 0.30, 0.84, 0.75), 70)):
            od.ellipse([box[0] * s, box[1] * s, box[2] * s, box[3] * s], fill=(8, 8, 14, a))
        ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
        for sgn in (-1, 1):  # eyes still catch the light
            exx = cx + sgn * hr * 0.37
            ctx.E([exx - 0.007, hy - 0.006, exx + 0.007, hy + 0.008], fill=(214, 220, 200, 255))
    return ctx.img

def ocular(size, mid):
    """Regular zombie whose head is filled to the brim with eyes."""
    cfg = dict(skin=(150, 148, 138, 255), skin_hi=(178, 176, 164, 255),
               skin_dk=(112, 110, 100, 255), shirt=(70, 66, 74, 255),
               shirt_dk=(50, 47, 54, 255), pants=(50, 52, 58, 255), hunch=0.5)
    img = humanoid(size, {**cfg, "living": False}, mid)
    ctx = Ctx(size)
    ctx.img = img
    rng = rng_for(mid + "eyes")
    cx, hy, hr = 0.5, 0.175 + 0.5 * 0.055, 0.082
    eyes = [(-0.45, -0.45, 0.020), (0.05, -0.62, 0.024), (0.52, -0.40, 0.018),
            (-0.62, 0.02, 0.022), (-0.10, -0.10, 0.028), (0.38, 0.08, 0.026),
            (0.68, 0.28, 0.016), (-0.30, 0.38, 0.024), (0.12, 0.45, 0.020),
            (-0.58, -0.62, 0.014), (0.55, 0.55, 0.015), (0.0, 0.68, 0.013)]
    for i, (fx, fy, r) in enumerate(eyes):
        ex, ey = cx + fx * hr, hy + fy * hr
        ctx.E([ex - r, ey - r * 0.85, ex + r, ey + r * 0.85], fill=(228, 224, 210, 255),
              outline=OUTLINE, width=ctx.w(0.007))
        if i % 2 == 0:  # half swivel frantically: pupils off-center
            px, py = ex + rng.uniform(-0.4, 0.4) * r, ey + rng.uniform(-0.3, 0.3) * r
        else:           # the other half stare directly at you
            px, py = ex, ey
        pr = r * 0.42
        ctx.E([px - pr, py - pr, px + pr, py + pr], fill=(22, 20, 20, 255))
    return ctx.img

def crawler(size, mid):
    """Decayed grasper: ruined body crawling with eerily fluid reach."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    cx = 0.5
    skin, skin_dk = (156, 166, 104, 255), (116, 126, 76, 255)
    shirt, shirt_dk = (104, 110, 74, 255), (78, 84, 54, 255)
    pants = (66, 68, 60, 255)
    # trailing decayed legs, one partly dissolved
    for sgn in (-1, 1):
        ctx.P([(cx + sgn * 0.10, 0.66), (cx + sgn * 0.20, 0.66),
               (cx + sgn * 0.31, 0.90), (cx + sgn * 0.17, 0.94)],
              fill=pants, outline=OUTLINE)
        ctx.E([cx + sgn * 0.235 - 0.03, 0.885, cx + sgn * 0.235 + 0.045, 0.945],
              fill=GORE_DK, outline=OUTLINE, width=ctx.w(0.01))
    # leaning torso, torn and stained
    ctx.P([(cx - 0.20, 0.30), (cx + 0.20, 0.30), (cx + 0.13, 0.68), (cx - 0.13, 0.68)],
          fill=shirt, outline=OUTLINE)
    ctx.P([(cx - 0.16, 0.32), (cx - 0.04, 0.32), (cx - 0.05, 0.62), (cx - 0.11, 0.62)],
          fill=shirt_dk)
    for _ in range(5):  # putrescent patches
        x = rng.uniform(cx - 0.16, cx + 0.16); y = rng.uniform(0.34, 0.62)
        r = rng.uniform(0.013, 0.026)
        ctx.E([x - r, y - r, x + r, y + r], fill=GORE_DK)
    # long reaching arms planted far forward
    for sgn in (-1, 1):
        ctx.P([(cx + sgn * 0.17, 0.32), (cx + sgn * 0.245, 0.32),
               (cx + sgn * 0.335, 0.82), (cx + sgn * 0.255, 0.85)],
              fill=shirt_dk if sgn > 0 else shirt, outline=OUTLINE)
        # grasping hand, fingers spread
        hx, hyy = cx + sgn * 0.295, 0.845
        ctx.E([hx - 0.030, hyy - 0.014, hx + 0.030, hyy + 0.026], fill=skin,
              outline=OUTLINE, width=ctx.w(0.01))
        for f in (-1, 0, 1):
            ctx.L([(hx + f * 0.016, hyy + 0.018), (hx + f * 0.026, hyy + 0.062)],
                  skin_dk, ctx.w(0.011))
    # low head
    ctx.E([cx - 0.085, 0.115, cx + 0.085, 0.285], fill=skin, outline=OUTLINE)
    ctx.E([cx - 0.05, 0.13, cx + 0.01, 0.20], fill=(182, 192, 128, 255))
    for sgn in (-1, 1):
        ctx.E([cx + sgn * 0.031 - 0.011, 0.185, cx + sgn * 0.031 + 0.011, 0.205],
              fill=(30, 28, 24, 255))
    ctx.L([(cx - 0.024, 0.245), (cx + 0.020, 0.252)], skin_dk, ctx.w(0.011))
    return ctx.img

def quadruped_red(size, final, mid):
    """Regenerating hunter (final=False) / abomination (final=True):
    all-fours figure of exposed, restitching red muscle."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    muscle = (158, 62, 52, 255); muscle_hi = (188, 92, 78, 255); muscle_dk = (116, 40, 36, 255)
    sinew = (206, 168, 140, 255)
    # legs: front pair planted, rear pair crouched; final gets wrong joints
    legs = [(0.20, 0.52, 0.16, 0.94), (0.34, 0.55, 0.33, 0.95),
            (0.66, 0.55, 0.70, 0.95), (0.80, 0.52, 0.86, 0.94)]
    for i, (x0, y0, x1, y1) in enumerate(legs):
        bend = 0.05 if (final and i in (1, 2)) else 0.018
        mx, my = (x0 + x1) / 2 + (bend if i % 2 else -bend), (y0 + y1) / 2
        ctx.L([(x0, y0), (mx, my), (x1, y1)], OUTLINE, ctx.w(0.062))
        ctx.L([(x0, y0), (mx, my), (x1, y1)], muscle_dk if i % 2 else muscle, ctx.w(0.042))
        ctx.E([x1 - 0.030, y1 - 0.016, x1 + 0.036, y1 + 0.012], fill=muscle_dk, outline=OUTLINE,
              width=ctx.w(0.008))
        if final:  # exposed bone segment mid-limb
            ctx.L([(mx, my), (mx + 0.012, my + 0.07)], BONE, ctx.w(0.020))
    # long low body
    ctx.E([0.13, 0.28, 0.87, 0.58], fill=muscle, outline=OUTLINE)
    ctx.E([0.20, 0.31, 0.62, 0.46], fill=muscle_hi)
    # churning muscle striations + restitch seams
    for _ in range(9):
        x = rng.uniform(0.20, 0.78); y = rng.uniform(0.33, 0.52)
        ctx.L([(x, y), (x + rng.uniform(0.04, 0.09), y + rng.uniform(-0.02, 0.03))],
              muscle_dk, ctx.w(0.013))
    for _ in range(4):  # seam stitches
        x = rng.uniform(0.24, 0.72); y = rng.uniform(0.34, 0.50)
        for k in range(3):
            ctx.L([(x + k * 0.018, y - 0.010), (x + k * 0.018 + 0.008, y + 0.012)],
                  sinew, ctx.w(0.008))
    if final:  # dismantled skeleton showing through: rib arcs + spine knobs
        for i in range(4):
            x = 0.34 + i * 0.10
            ctx.P([(x, 0.30), (x + 0.035, 0.30), (x + 0.022, 0.52), (x - 0.006, 0.52)],
                  fill=BONE_DK)
        for i in range(5):
            x = 0.26 + i * 0.115
            ctx.E([x - 0.016, 0.265, x + 0.016, 0.295], fill=BONE, outline=OUTLINE,
                  width=ctx.w(0.007))
    # head low at front, jaw slack
    ctx.E([0.76, 0.34, 0.985, 0.58], fill=muscle, outline=OUTLINE)
    ctx.E([0.80, 0.37, 0.92, 0.46], fill=muscle_hi)
    ctx.P([(0.90, 0.52), (0.985, 0.545), (0.90, 0.60)], fill=muscle_dk, outline=OUTLINE)
    for k in range(3):  # teeth
        x = 0.915 + k * 0.020
        ctx.P([(x, 0.545), (x + 0.008, 0.545), (x + 0.004, 0.575)], fill=BONE_HI)
    ctx.E([0.845, 0.415, 0.872, 0.442], fill=(26, 22, 20, 255))  # eye
    if final:  # a second, wrongly-placed eye on the shoulder
        ctx.E([0.235, 0.335, 0.262, 0.362], fill=(232, 226, 210, 255), outline=OUTLINE,
              width=ctx.w(0.007))
        ctx.E([0.243, 0.343, 0.254, 0.354], fill=(22, 20, 20, 255))
    return ctx.img

def fursuit(size, mid):
    """Zombie in a torn anthropomorphic-animal cloth suit, caked in goo."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    suit = (198, 206, 182, 255); suit_dk = (158, 168, 140, 255); suit_hi = (226, 232, 210, 255)
    cx = 0.5
    # legs + feet (padded suit feet)
    for sgn in (-1, 1):
        lx = cx + sgn * 0.065
        ctx.P([(lx - 0.048, 0.60), (lx + 0.048, 0.60), (lx + 0.05, 0.90), (lx - 0.05, 0.90)],
              fill=suit_dk, outline=OUTLINE)
        ctx.E([lx - 0.062, 0.885, lx + 0.068, 0.945], fill=suit, outline=OUTLINE,
              width=ctx.w(0.01))
    # chubby suit torso with pale belly patch
    ctx.E([cx - 0.185, 0.30, cx + 0.185, 0.66], fill=suit, outline=OUTLINE)
    ctx.E([cx - 0.105, 0.40, cx + 0.105, 0.635], fill=suit_hi)
    # arms, one hanging paw
    for sgn in (-1, 1):
        sx = cx + sgn * 0.165
        ctx.P([(sx - 0.030, 0.33), (sx + 0.030, 0.33), (sx + sgn * 0.045 + 0.026, 0.66),
               (sx + sgn * 0.045 - 0.026, 0.66)], fill=suit_dk if sgn > 0 else suit,
              outline=OUTLINE)
        ctx.E([sx + sgn * 0.045 - 0.034, 0.645, sx + sgn * 0.045 + 0.034, 0.705],
              fill=suit, outline=OUTLINE, width=ctx.w(0.01))  # paw
    # mascot head: round, ears, snout
    for sgn in (-1, 1):  # ears, one flopped
        if sgn < 0:
            ctx.E([cx - 0.135, 0.045, cx - 0.055, 0.125], fill=suit_dk, outline=OUTLINE)
            ctx.E([cx - 0.118, 0.062, cx - 0.072, 0.108], fill=(188, 148, 148, 255))
        else:
            ctx.P([(cx + 0.075, 0.115), (cx + 0.145, 0.085), (cx + 0.135, 0.165)],
                  fill=suit_dk, outline=OUTLINE)
    ctx.E([cx - 0.115, 0.09, cx + 0.115, 0.32], fill=suit, outline=OUTLINE)
    ctx.E([cx - 0.075, 0.105, cx + 0.01, 0.19], fill=suit_hi)
    ctx.E([cx - 0.048, 0.225, cx + 0.048, 0.295], fill=suit_hi, outline=OUTLINE,
          width=ctx.w(0.009))  # snout
    ctx.E([cx - 0.016, 0.232, cx + 0.016, 0.256], fill=(52, 44, 44, 255))  # nose
    ctx.L([(cx, 0.256), (cx, 0.272)], suit_dk, ctx.w(0.010))
    for sgn in (-1, 1):  # dead eyes behind the head's eye holes
        exx = cx + sgn * 0.052
        ctx.E([exx - 0.017, 0.155, exx + 0.017, 0.185], fill=(30, 28, 26, 255), outline=OUTLINE,
              width=ctx.w(0.007))
        ctx.E([exx - 0.005, 0.163, exx + 0.005, 0.176], fill=(120, 128, 104, 255))
    # torn patch: zombie skin and gore through the rip
    ctx.P([(cx + 0.055, 0.44), (cx + 0.125, 0.475), (cx + 0.10, 0.55), (cx + 0.045, 0.52)],
          fill=ZSKIN_DK, outline=OUTLINE)
    ctx.E([cx + 0.062, 0.475, cx + 0.105, 0.515], fill=GORE)
    # black goo and blood caking
    for _ in range(8):
        x = rng.uniform(cx - 0.17, cx + 0.17); y = rng.uniform(0.14, 0.90)
        r = rng.uniform(0.012, 0.030)
        ctx.E([x - r, y - r * 0.8, x + r, y + r * 0.8],
              fill=(26, 24, 22, 255) if rng.random() < 0.65 else GORE_DK)
    ctx.L([(cx - 0.03, 0.295), (cx - 0.022, 0.36)], (26, 24, 22, 255), ctx.w(0.014))  # goo drip from snout
    return ctx.img

# ------------------------------------------------------------------ frogs
def frog(size, cfg, mid):
    """Front-facing squat frog/toad. cfg: body/hi/dk, belly, warts (0..2),
    wart_sludge, eyes ('normal'|'pale'|'dead'|'mask'), mouth ('line'|'wail'),
    sludge (mouth drips), cracks, wraps, folds, smoke, acid, shadow,
    flat (shadow leaper profile), lean (treefrog)."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    body = cfg["body"]; body_hi = cfg["hi"]; body_dk = cfg["dk"]
    belly = cfg.get("belly", body_hi)
    flat = cfg.get("flat")
    top = 0.30 if flat else 0.20
    bot = 0.92
    # hind legs: folded thighs at the sides + feet
    for sgn in (-1, 1):
        ctx.E([0.5 + sgn * 0.30 - 0.155, 0.52, 0.5 + sgn * 0.30 + 0.155, 0.94],
              fill=body_dk, outline=OUTLINE)
        ctx.E([0.5 + sgn * 0.30 - 0.10, 0.56, 0.5 + sgn * 0.30 + 0.06, 0.78], fill=body)
        fx = 0.5 + sgn * 0.335
        for t in (-1, 0, 1):  # toes
            ctx.L([(fx, 0.915), (fx + sgn * 0.045 + t * 0.012, 0.955)], body_dk, ctx.w(0.016))
    # main body mass
    ctx.E([0.13, top, 0.87, bot], fill=body, outline=OUTLINE)
    ctx.E([0.20, top + 0.05, 0.62, top + 0.42], fill=body_hi)  # back highlight
    ctx.E([0.30, 0.55, 0.70, 0.90], fill=belly)                # throat/belly
    if cfg.get("lean"):  # treefrog: toe pads on front feet, slimmer arms
        pass
    # front arms
    for sgn in (-1, 1):
        ax = 0.5 + sgn * 0.235
        ctx.P([(ax - 0.030, 0.55), (ax + 0.030, 0.55), (ax + sgn * 0.02 + 0.026, 0.90),
               (ax + sgn * 0.02 - 0.026, 0.90)], fill=body_dk, outline=OUTLINE)
        if cfg.get("lean"):  # round toe pads
            for t in (-1, 0, 1):
                tx = ax + sgn * 0.02 + t * 0.030
                ctx.E([tx - 0.013, 0.885, tx + 0.013, 0.912], fill=body_hi, outline=OUTLINE,
                      width=ctx.w(0.007))
    # warts over the back
    warts = cfg.get("warts", 0)
    if warts:
        n = 14 if warts == 2 else 8
        for _ in range(n):
            x = rng.uniform(0.22, 0.78); y = rng.uniform(top + 0.06, 0.55)
            r = rng.uniform(0.016, 0.034) * (1.25 if warts == 2 else 1.0)
            ctx.E([x - r, y - r * 0.8, x + r, y + r * 0.8], fill=body_dk, outline=OUTLINE,
                  width=ctx.w(0.008))
            ctx.E([x - r * 0.45, y - r * 0.5, x + r * 0.1, y], fill=body_hi)
            if cfg.get("wart_sludge") and rng.random() < 0.55:  # sludge-filled, fit to burst
                ctx.E([x - r * 0.4, y - r * 0.35, x + r * 0.4, y + r * 0.3],
                      fill=(196, 168, 74, 255))
    if cfg.get("osteo"):  # bone toad: warts stiffened into pale osteoderms
        for _ in range(9):
            x = rng.uniform(0.24, 0.76); y = rng.uniform(top + 0.05, 0.50)
            r = rng.uniform(0.016, 0.028)
            ctx.E([x - r, y - r * 0.8, x + r, y + r * 0.8], fill=BONE_DK, outline=OUTLINE,
                  width=ctx.w(0.008))
            ctx.E([x - r * 0.4, y - r * 0.45, x + r * 0.1, y], fill=BONE_HI)
    # eye bumps + eyes
    eyes = cfg.get("eyes", "normal")
    for sgn in (-1, 1):
        ex = 0.5 + sgn * 0.185
        ey = top + 0.045
        ctx.E([ex - 0.062, ey - 0.052, ex + 0.062, ey + 0.052], fill=body, outline=OUTLINE)
        if eyes == "pale":  # empty milky eyes, swivelled outward
            ctx.E([ex - 0.034, ey - 0.030, ex + 0.034, ey + 0.030], fill=(216, 218, 200, 255),
                  outline=OUTLINE, width=ctx.w(0.008))
            ctx.E([ex + sgn * 0.012 - 0.008, ey - 0.008, ex + sgn * 0.012 + 0.008, ey + 0.008],
                  fill=(120, 124, 110, 255))
        elif eyes == "dead":
            ctx.E([ex - 0.032, ey - 0.028, ex + 0.032, ey + 0.028], fill=(148, 146, 134, 255),
                  outline=OUTLINE, width=ctx.w(0.008))
            ctx.E([ex - 0.007, ey - 0.007, ex + 0.007, ey + 0.007], fill=(70, 68, 60, 255))
        elif eyes != "mask":
            ctx.E([ex - 0.034, ey - 0.030, ex + 0.034, ey + 0.030], fill=(206, 178, 84, 255),
                  outline=OUTLINE, width=ctx.w(0.008))
            ctx.E([ex - 0.009, ey - 0.026, ex + 0.009, ey + 0.026], fill=(24, 22, 18, 255))
    if eyes == "mask":  # death mask: ossified plate over the face + jagged beak
        ctx.P([(0.28, top + 0.16), (0.34, top - 0.015), (0.66, top - 0.015), (0.72, top + 0.16),
               (0.60, top + 0.30), (0.40, top + 0.30)], fill=BONE, outline=OUTLINE)
        ctx.P([(0.36, top + 0.03), (0.50, top - 0.005), (0.44, top + 0.10)], fill=BONE_HI)
        for sgn in (-1, 1):  # dead eyes in the mask's sockets
            ex = 0.5 + sgn * 0.115
            ctx.E([ex - 0.030, top + 0.045, ex + 0.030, top + 0.105], fill=(40, 38, 34, 255),
                  outline=OUTLINE, width=ctx.w(0.007))
            ctx.E([ex - 0.007, top + 0.068, ex + 0.007, top + 0.082], fill=(150, 148, 136, 255))
        # beak: upper plate points down over the mouth, jagged lower edge
        ctx.P([(0.40, top + 0.28), (0.60, top + 0.28), (0.565, top + 0.375), (0.52, top + 0.325),
               (0.485, top + 0.385), (0.45, top + 0.33), (0.425, top + 0.375)],
              fill=BONE_DK, outline=OUTLINE)
    # mouth
    my = top + 0.30
    if cfg.get("mouth") == "wail":  # frog dad: open unholy wail
        ctx.E([0.36, my - 0.015, 0.64, my + 0.115], fill=(52, 26, 24, 255), outline=OUTLINE)
        ctx.E([0.42, my + 0.045, 0.58, my + 0.105], fill=(128, 58, 52, 255))
        ctx.L([(0.30, my + 0.01), (0.36, my + 0.035)], body_dk, ctx.w(0.014))
        ctx.L([(0.70, my + 0.01), (0.64, my + 0.035)], body_dk, ctx.w(0.014))
    elif eyes != "mask":
        ctx.L([(0.31, my), (0.42, my + 0.028), (0.58, my + 0.028), (0.69, my)],
              body_dk, ctx.w(0.016))
    if cfg.get("sludge"):  # yellow-brown sludge dribbling from the mouth
        for x, ln in ((0.44, 0.10), (0.52, 0.16), (0.585, 0.08)):
            ctx.L([(x, my + 0.03), (x + 0.006, my + 0.03 + ln)], (172, 142, 62, 255), ctx.w(0.020))
            ctx.E([x - 0.012, my + 0.03 + ln - 0.012, x + 0.018, my + 0.03 + ln + 0.014],
                  fill=(196, 168, 74, 255))
        ctx.E([0.40, 0.90, 0.62, 0.955], fill=(160, 130, 58, 255))  # seeped pool
    if cfg.get("acid"):  # gastro bufo: acid leaking from the skin
        for _ in range(6):
            x = rng.uniform(0.24, 0.76); y = rng.uniform(top + 0.10, 0.62)
            ctx.L([(x, y), (x + 0.004, y + rng.uniform(0.05, 0.11))], (140, 196, 62, 255),
                  ctx.w(0.013))
        ctx.E([0.30, 0.905, 0.48, 0.955], fill=(140, 196, 62, 255))
        ctx.E([0.56, 0.91, 0.70, 0.952], fill=(140, 196, 62, 255))
        for _ in range(4):  # wet sheen
            x = rng.uniform(0.26, 0.70); y = rng.uniform(top + 0.06, 0.40)
            r = rng.uniform(0.010, 0.02)
            ctx.E([x - r, y - r * 0.6, x + r, y + r * 0.6], fill=(210, 232, 170, 255))
    if cfg.get("arcs"):  # shocker: bolts skipping across skin, arcing at the lips
        ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        od = ImageDraw.Draw(ov)
        s = size
        pts_list = [[(0.24, 0.30), (0.33, 0.38), (0.30, 0.44), (0.40, 0.50)],
                    [(0.72, 0.26), (0.64, 0.35), (0.69, 0.42), (0.60, 0.47)],
                    [(0.40, my + 0.02), (0.46, my - 0.03), (0.52, my + 0.03), (0.58, my - 0.02)],
                    [(0.30, 0.62), (0.38, 0.68), (0.35, 0.74)]]
        for pts in pts_list:
            od.line([(x * s, y * s) for x, y in pts], fill=(240, 252, 255, 190),
                    width=max(1, round(s / 32)))
            od.line([(x * s, y * s) for x, y in pts], fill=(170, 230, 240, 110),
                    width=max(1, round(s / 16)))
        ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
    if cfg.get("cracks"):  # husk: dry cracked skin + tainted dust wisps
        for _ in range(9):
            x = rng.uniform(0.24, 0.74); y = rng.uniform(top + 0.08, 0.66)
            ctx.L([(x, y), (x + rng.uniform(-0.05, 0.05), y + rng.uniform(0.02, 0.06)),
                   (x + rng.uniform(-0.08, 0.08), y + rng.uniform(0.07, 0.11))],
                  body_dk, ctx.w(0.009))
        ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        od = ImageDraw.Draw(ov)
        s = size
        for _ in range(10):
            x = rng.uniform(0.15, 0.85); y = rng.uniform(0.15, 0.85)
            r = rng.uniform(0.008, 0.02)
            od.ellipse([(x - r) * s, (y - r) * s, (x + r) * s, (y + r) * s],
                       fill=(206, 192, 160, 110))
        ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
    if cfg.get("wraps"):  # mummy: papery skin hugging bone, wrap bands
        for y in (0.38, 0.52, 0.66):
            ctx.L([(0.20, y), (0.80, y - 0.03)], (196, 182, 152, 255), ctx.w(0.020))
            ctx.L([(0.20, y + 0.022), (0.80, y - 0.008)], body_dk, ctx.w(0.008))
        ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))  # shed ash at the base
        od = ImageDraw.Draw(ov)
        s = size
        for _ in range(8):
            x = rng.uniform(0.12, 0.88); y = rng.uniform(0.86, 0.97)
            r = rng.uniform(0.012, 0.03)
            od.ellipse([(x - r) * s, (y - r * 0.5) * s, (x + r) * s, (y + r * 0.5) * s],
                       fill=(168, 164, 156, 120))
        ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
    if cfg.get("folds"):  # smoker hulk: crinkled dry folds
        for _ in range(8):
            x = rng.uniform(0.22, 0.72); y = rng.uniform(top + 0.10, 0.70)
            ctx.L([(x, y), (x + rng.uniform(0.03, 0.08), y + rng.uniform(0.01, 0.04)),
                   (x + rng.uniform(0.0, 0.04), y + rng.uniform(0.05, 0.09))],
                  body_dk, ctx.w(0.011))
    if cfg.get("smoke"):  # smoker hulk: constant haze fuming off the body
        ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        od = ImageDraw.Draw(ov)
        s = size
        for _ in range(9):
            x = rng.uniform(0.16, 0.84); y = rng.uniform(0.06, 0.60)
            r = rng.uniform(0.05, 0.11)
            od.ellipse([(x - r) * s, (y - r * 0.7) * s, (x + r) * s, (y + r * 0.7) * s],
                       fill=(148, 148, 146, 84))
        ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
    if cfg.get("shadow"):  # shadow leaper: darkness wreathes the ground around it
        ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        od = ImageDraw.Draw(ov)
        s = size
        for box, a in (((0.02, 0.62, 0.98, 1.0), 130), ((0.10, 0.45, 0.90, 0.85), 70),
                       ((0.30, 0.10, 0.70, 0.35), 55)):
            od.ellipse([box[0] * s, box[1] * s, box[2] * s, box[3] * s], fill=(6, 8, 8, a))
        ctx.img.alpha_composite(ov)
        ctx.d = ImageDraw.Draw(ctx.img)
        for sgn in (-1, 1):  # eyes gleam out of the dark
            ex = 0.5 + sgn * 0.185
            ctx.E([ex - 0.010, top + 0.032, ex + 0.010, top + 0.058], fill=(208, 224, 190, 255))
    return ctx.img

# ---------------------------------------------------------- amalgamations
def breather(size, hub, mid):
    """Featureless pink flesh sac, swelling as it breathes; hub is the
    larger origin mass with breather buds growing off it."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    pink = (216, 148, 152, 255); pink_hi = (238, 182, 182, 255); pink_dk = (182, 108, 116, 255)
    vein = (168, 84, 96, 255)
    if hub:  # main mass + satellite buds
        ctx.E([0.16, 0.30, 0.84, 0.92], fill=pink, outline=OUTLINE)
        ctx.E([0.24, 0.36, 0.58, 0.62], fill=pink_hi)
        for bx, by, br in ((0.13, 0.62, 0.115), (0.80, 0.58, 0.10), (0.66, 0.80, 0.09),
                           (0.28, 0.82, 0.075)):
            ctx.E([bx - br, by - br * 0.85, bx + br, by + br * 0.85], fill=pink_dk if bx < 0.2 else pink,
                  outline=OUTLINE)
            ctx.E([bx - br * 0.5, by - br * 0.5, bx + br * 0.05, by], fill=pink_hi)
    else:
        ctx.E([0.20, 0.26, 0.80, 0.92], fill=pink, outline=OUTLINE)
        ctx.E([0.28, 0.33, 0.58, 0.58], fill=pink_hi)
        ctx.E([0.30, 0.66, 0.72, 0.90], fill=pink_dk)  # collapsed lower fold
    # ridges: concentric breathing folds
    for i in range(3):
        y = 0.44 + i * 0.13
        ctx.L([(0.26, y), (0.40, y + 0.025), (0.60, y + 0.025), (0.74, y)], pink_dk, ctx.w(0.013))
    # veined, moist
    for _ in range(6):
        x = rng.uniform(0.28, 0.68); y = rng.uniform(0.32, 0.70)
        ctx.L([(x, y), (x + rng.uniform(-0.06, 0.06), y + rng.uniform(0.04, 0.09))],
              vein, ctx.w(0.010))
    for _ in range(5):  # moist speculars
        x = rng.uniform(0.28, 0.66); y = rng.uniform(0.30, 0.55)
        r = rng.uniform(0.008, 0.016)
        ctx.E([x - r, y - r * 0.6, x + r, y + r * 0.6], fill=(250, 226, 224, 255))
    return ctx.img

def spotter(size, mid):
    """Inflated white body on five dainty legs; two limbs end in
    head-sized compound eyes."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    white = (232, 230, 222, 255); white_dk = (192, 190, 180, 255)
    # five dainty legs
    for lx in (0.24, 0.38, 0.50, 0.62, 0.76):
        ctx.L([(lx, 0.62), (lx - 0.012, 0.80), (lx + 0.006, 0.94)], OUTLINE, ctx.w(0.026))
        ctx.L([(lx, 0.62), (lx - 0.012, 0.80), (lx + 0.006, 0.94)], white_dk, ctx.w(0.013))
    # eye limbs raised, waving
    for sgn, bend in ((-1, -0.05), (1, 0.07)):
        ex = 0.5 + sgn * 0.33; ey = 0.155
        ctx.L([(0.5 + sgn * 0.10, 0.36), (0.5 + sgn * 0.24, 0.26), (ex + bend * 0.3, ey + 0.07)],
              OUTLINE, ctx.w(0.034))
        ctx.L([(0.5 + sgn * 0.10, 0.36), (0.5 + sgn * 0.24, 0.26), (ex + bend * 0.3, ey + 0.07)],
              white_dk, ctx.w(0.018))
        # head-sized compound eye
        r = 0.105
        exx = ex + bend * 0.3
        ctx.E([exx - r, ey - r, exx + r, ey + r], fill=(196, 84, 60, 255), outline=OUTLINE)
        for _ in range(14):  # facets
            fx = rng.uniform(exx - r * 0.75, exx + r * 0.75); fy = rng.uniform(ey - r * 0.75, ey + r * 0.75)
            if (fx - exx) ** 2 + (fy - ey) ** 2 < (r * 0.8) ** 2:
                fr = rng.uniform(0.010, 0.020)
                ctx.E([fx - fr, fy - fr, fx + fr, fy + fr],
                      fill=(222, 120, 92, 255) if rng.random() < 0.5 else (168, 64, 48, 255))
        ctx.E([exx - r * 0.45, ey - r * 0.62, exx - r * 0.05, ey - r * 0.22],
              fill=(246, 190, 170, 255))
    # inflated body
    ctx.E([0.24, 0.30, 0.76, 0.70], fill=white, outline=OUTLINE)
    ctx.E([0.31, 0.35, 0.58, 0.52], fill=(246, 244, 238, 255))
    ctx.L([(0.34, 0.60), (0.66, 0.60)], white_dk, ctx.w(0.010))  # seam under the sac
    return ctx.img

def corroder(size, mid):
    """Gangly six-legger; green pustules at the limb bases feed veins to
    two blackened claws; a fused seventh leg forms a jagged proboscis."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    hide = (188, 176, 96, 255); hide_dk = (152, 140, 66, 255); hide_hi = (216, 206, 128, 255)
    pust = (104, 168, 62, 255); pust_hi = (150, 204, 96, 255)
    # six gangly legs
    for i, lx in enumerate((0.14, 0.28, 0.42, 0.58, 0.72, 0.86)):
        top_y = 0.52
        knee = (lx + (0.03 if i % 2 else -0.03), 0.68)
        foot = (lx + (0.05 if i % 2 else -0.05), 0.95)
        ctx.L([(lx, top_y), knee, foot], OUTLINE, ctx.w(0.030))
        ctx.L([(lx, top_y), knee, foot], hide_dk, ctx.w(0.015))
        ctx.E([lx - 0.030, top_y - 0.028, lx + 0.030, top_y + 0.028], fill=pust,
              outline=OUTLINE, width=ctx.w(0.008))  # pustule at the base
        ctx.E([lx - 0.012, top_y - 0.014, lx + 0.008, top_y + 0.004], fill=pust_hi)
    # irregular body
    ctx.E([0.16, 0.30, 0.84, 0.58], fill=hide, outline=OUTLINE)
    ctx.E([0.24, 0.34, 0.56, 0.47], fill=hide_hi)
    for _ in range(4):  # more pustules along the back
        x = rng.uniform(0.26, 0.74); y = rng.uniform(0.33, 0.44)
        r = rng.uniform(0.016, 0.026)
        ctx.E([x - r, y - r, x + r, y + r], fill=pust, outline=OUTLINE, width=ctx.w(0.007))
    # big veins running to the two blackened claws (front, viewer-left/right)
    for sgn in (-1, 1):
        vx = 0.5 + sgn * 0.30
        ctx.L([(0.5 + sgn * 0.08, 0.44), (vx - sgn * 0.05, 0.52), (vx, 0.66)],
              pust, ctx.w(0.016))
        # claw arm + blackened claw
        ctx.L([(vx, 0.55), (vx + sgn * 0.03, 0.72)], OUTLINE, ctx.w(0.034))
        ctx.L([(vx, 0.55), (vx + sgn * 0.03, 0.72)], hide_dk, ctx.w(0.018))
        cxp, cyp = vx + sgn * 0.03, 0.74
        for f in (-1, 1):
            ctx.P([(cxp, cyp), (cxp + sgn * 0.012 + f * 0.020, cyp + 0.085),
                   (cxp + sgn * 0.030, cyp + 0.012)], fill=(30, 28, 26, 255), outline=OUTLINE)
    # head front-center: eyes over the fused proboscis
    ctx.E([0.40, 0.40, 0.60, 0.56], fill=hide_dk, outline=OUTLINE)
    for sgn in (-1, 1):
        ctx.E([0.5 + sgn * 0.045 - 0.011, 0.435, 0.5 + sgn * 0.045 + 0.011, 0.457],
              fill=(26, 24, 20, 255))
    # jagged proboscis below the eyes, dripping caustic
    pts = [(0.465, 0.545), (0.535, 0.545), (0.520, 0.60), (0.545, 0.615), (0.508, 0.635),
           (0.492, 0.60), (0.472, 0.625), (0.478, 0.585)]
    ctx.P(pts, fill=(52, 48, 40, 255), outline=OUTLINE)
    ctx.L([(0.50, 0.635), (0.50, 0.685)], (140, 196, 62, 255), ctx.w(0.013))
    ctx.E([0.488, 0.678, 0.512, 0.700], fill=(150, 204, 96, 255))
    return ctx.img

def jumper(size, mid):
    """Feline-gait quadruped; three limbs hold an almost-translucent
    membrane on its side/rear; raven beak with jagged black teeth."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    hide = (226, 224, 216, 255); hide_dk = (186, 184, 174, 255)
    # membrane held out on the rear/side (translucent -> overlay)
    ov = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    od = ImageDraw.Draw(ov)
    s = size
    od.polygon([(0.16 * s, 0.30 * s), (0.05 * s, 0.52 * s), (0.13 * s, 0.74 * s),
                (0.34 * s, 0.66 * s), (0.36 * s, 0.38 * s)], fill=(214, 226, 230, 105))
    od.line([(0.34 * s, 0.40 * s), (0.07 * s, 0.52 * s)], fill=(190, 200, 204, 160),
            width=max(1, round(s / 32)))
    od.line([(0.35 * s, 0.55 * s), (0.13 * s, 0.72 * s)], fill=(190, 200, 204, 160),
            width=max(1, round(s / 32)))
    ctx.img.alpha_composite(ov)
    ctx.d = ImageDraw.Draw(ctx.img)
    # four legs, feline
    for lx, back in ((0.30, True), (0.42, True), (0.66, False), (0.78, False)):
        ctx.L([(lx, 0.55), (lx - 0.01, 0.76), (lx + 0.015, 0.93)], OUTLINE, ctx.w(0.040))
        ctx.L([(lx, 0.55), (lx - 0.01, 0.76), (lx + 0.015, 0.93)], hide_dk, ctx.w(0.022))
        ctx.E([lx - 0.005, 0.915, lx + 0.045, 0.945], fill=hide_dk, outline=OUTLINE,
              width=ctx.w(0.007))
    # body
    ctx.E([0.24, 0.30, 0.84, 0.60], fill=hide, outline=OUTLINE)
    ctx.E([0.32, 0.34, 0.64, 0.47], fill=(242, 240, 234, 255))
    # membrane strut limbs along the top edge
    for px, py in ((0.30, 0.33), (0.20, 0.50), (0.30, 0.62)):
        ctx.L([(0.38, 0.42), (px, py)], hide_dk, ctx.w(0.013))
        ctx.E([px - 0.011, py - 0.011, px + 0.011, py + 0.011], fill=hide_dk, outline=OUTLINE,
              width=ctx.w(0.006))
    # head: mostly raven beak
    ctx.E([0.76, 0.28, 0.94, 0.50], fill=hide, outline=OUTLINE)
    ctx.E([0.815, 0.335, 0.845, 0.365], fill=(26, 24, 20, 255))  # eye
    ctx.P([(0.90, 0.36), (0.995, 0.415), (0.90, 0.44)], fill=(40, 38, 44, 255), outline=OUTLINE)
    ctx.P([(0.90, 0.44), (0.975, 0.435), (0.905, 0.50)], fill=(58, 56, 64, 255), outline=OUTLINE)
    for k in range(3):  # jagged black teeth in the opened beak
        x = 0.915 + k * 0.020
        ctx.P([(x, 0.442), (x + 0.009, 0.442), (x + 0.004, 0.472)], fill=(18, 16, 16, 255))
    return ctx.img

def zapper(size, mid):
    """Crablike: six multi-jointed legs, white armor plates, a large
    glowing organ bulging between them, one spark-tipped raised limb."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    plate = (228, 226, 218, 255); plate_dk = (188, 186, 176, 255)
    # six multi-jointed legs
    for sgn in (-1, 1):
        for i, off in enumerate((0.16, 0.24, 0.30)):
            hx = 0.5 + sgn * off * 0.55
            hy = 0.52 + i * 0.10
            knee = (0.5 + sgn * (off + 0.13), hy - 0.06)
            foot = (0.5 + sgn * (off + 0.20), 0.95)
            ctx.L([(hx, hy), knee, foot], OUTLINE, ctx.w(0.034))
            ctx.L([(hx, hy), knee, foot], plate_dk, ctx.w(0.018))
            ctx.E([knee[0] - 0.014, knee[1] - 0.014, knee[0] + 0.014, knee[1] + 0.014],
                  fill=plate, outline=OUTLINE, width=ctx.w(0.007))
    # armored shell: overlapping plates
    ctx.E([0.20, 0.34, 0.80, 0.72], fill=plate, outline=OUTLINE)
    for i, (x0, x1) in enumerate(((0.24, 0.44), (0.40, 0.62), (0.58, 0.78))):
        ctx.P([(x0, 0.40 + i * 0.02), (x1, 0.40 + i * 0.02), (x1 - 0.03, 0.68),
               (x0 + 0.03, 0.68)], fill=plate_dk if i == 1 else plate, outline=OUTLINE)
    ctx.E([0.27, 0.38, 0.52, 0.50], fill=(244, 242, 236, 255))
    # the glowing organ bulging between the plates
    ctx.E([0.385, 0.44, 0.615, 0.68], fill=(96, 216, 226, 255), outline=OUTLINE)
    ctx.E([0.42, 0.475, 0.58, 0.645], fill=(168, 240, 246, 255))
    ctx.E([0.455, 0.51, 0.545, 0.60], fill=(232, 252, 253, 255))
    for _ in range(5):  # charge motes in the organ
        x = rng.uniform(0.42, 0.58); y = rng.uniform(0.48, 0.63)
        r = rng.uniform(0.006, 0.012)
        ctx.E([x - r, y - r, x + r, y + r], fill=(240, 254, 255, 255))
    # raised appendage from the organ, tip ringed with sparks
    ctx.L([(0.56, 0.46), (0.66, 0.30), (0.70, 0.17)], OUTLINE, ctx.w(0.036))
    ctx.L([(0.56, 0.46), (0.66, 0.30), (0.70, 0.17)], plate_dk, ctx.w(0.019))
    tx, ty = 0.70, 0.155
    ctx.E([tx - 0.020, ty - 0.020, tx + 0.020, ty + 0.020], fill=(240, 252, 255, 255),
          outline=OUTLINE, width=ctx.w(0.007))
    for a in range(8):  # brilliant white sparks
        ang = a * math.pi / 4 + 0.3
        r0, r1 = 0.030, rng.uniform(0.048, 0.068)
        ctx.L([(tx + math.cos(ang) * r0, ty + math.sin(ang) * r0),
               (tx + math.cos(ang) * r1, ty + math.sin(ang) * r1)],
              (250, 253, 255, 255), ctx.w(0.010))
    # small eyes under the shell rim
    for sgn in (-1, 1):
        ctx.E([0.5 + sgn * 0.07 - 0.010, 0.665, 0.5 + sgn * 0.07 + 0.010, 0.685],
              fill=(26, 24, 20, 255))
    return ctx.img

def soldier(size, mid):
    """Bear-like armored bulk; clubbed tail; two talon limbs framing a
    vertical mouth on a smooth, featureless head."""
    rng = rng_for(mid)
    ctx = Ctx(size)
    armor = (92, 94, 100, 255); armor_dk = (62, 64, 70, 255); armor_hi = (124, 126, 134, 255)
    # clubbed tail sweeping from the rear
    ctx.L([(0.22, 0.55), (0.10, 0.66), (0.09, 0.82)], OUTLINE, ctx.w(0.075))
    ctx.L([(0.22, 0.55), (0.10, 0.66), (0.09, 0.82)], armor_dk, ctx.w(0.048))
    ctx.E([0.035, 0.78, 0.145, 0.90], fill=armor_dk, outline=OUTLINE)  # club
    ctx.E([0.055, 0.80, 0.10, 0.85], fill=armor)
    # four stout legs
    for lx in (0.26, 0.40, 0.62, 0.76):
        ctx.P([(lx - 0.045, 0.58), (lx + 0.045, 0.58), (lx + 0.04, 0.90), (lx - 0.04, 0.90)],
              fill=armor_dk, outline=OUTLINE)
        ctx.E([lx - 0.052, 0.885, lx + 0.058, 0.93], fill=(44, 45, 50, 255), outline=OUTLINE,
              width=ctx.w(0.008))
    # massive plated body
    ctx.E([0.14, 0.24, 0.88, 0.66], fill=armor, outline=OUTLINE)
    ctx.E([0.22, 0.28, 0.58, 0.44], fill=armor_hi)
    for i in range(3):  # plate seams
        x = 0.34 + i * 0.15
        ctx.L([(x, 0.27), (x - 0.02, 0.62)], armor_dk, ctx.w(0.013))
    for _ in range(5):  # dents and scoring
        x = rng.uniform(0.24, 0.80); y = rng.uniform(0.30, 0.55)
        ctx.L([(x, y), (x + rng.uniform(0.02, 0.05), y + rng.uniform(-0.01, 0.02))],
              armor_dk, ctx.w(0.010))
    # smooth featureless head with the vertical mouth
    ctx.E([0.70, 0.26, 0.965, 0.56], fill=armor, outline=OUTLINE)
    ctx.E([0.75, 0.30, 0.88, 0.40], fill=armor_hi)
    mx = 0.845
    ctx.L([(mx, 0.345), (mx, 0.50)], (16, 15, 16, 255), ctx.w(0.020))
    for k in range(3):  # teeth along the vertical mouth
        y = 0.375 + k * 0.045
        for sgn in (-1, 1):
            ctx.P([(mx + sgn * 0.012, y), (mx + sgn * 0.030, y + 0.010), (mx + sgn * 0.012, y + 0.020)],
                  fill=BONE_HI)
    # two short talon limbs framing the head
    for sgn, ax in ((-1, 0.665), (1, 0.975)):
        ctx.L([(ax - sgn * 0.03, 0.50), (ax, 0.62)], OUTLINE, ctx.w(0.042))
        ctx.L([(ax - sgn * 0.03, 0.50), (ax, 0.62)], armor_dk, ctx.w(0.024))
        for f in (-1, 0, 1):
            ctx.P([(ax, 0.615), (ax + f * 0.022 + sgn * 0.008, 0.685), (ax + sgn * 0.018, 0.63)],
                  fill=(22, 21, 22, 255), outline=OUTLINE)
    return ctx.img

# =====================================================================
# DERIVATION -- load the base monster's shipped UltiCa sprite and
# apply only the alteration the variant's def states. Mirrors the
# DERIVE machinery of draw_fungus_zombies.py.
# =====================================================================
import glob as _glob
ULTICA = os.path.normpath(os.path.join(
    BASE, "..", "..", "fork-src", "tilesets", "gfx", "UltimateCataclysm"))
_HB = "pngs_human_body_plus_32x48/monsters/"
SRC_COP = _HB + "mon_zombie_variants/mon_zombie_cop.png"
SRC_MARINE = _HB + "mon_zombie_soldier_variants/mon_zombie_marine.png"
SRC_SOLDIER = _HB + "mon_zombie_soldier_variants/mon_zombie_soldier_1.png"
SRC_ZOMBIE2 = _HB + "mon_zombie_variants/mon_zombie_2.png"

# variant -> base sprite file under UltiCa
DERIVE = {
    "mon_feral_cop_fungal_infected": SRC_COP,
    "mon_feral_marine_bayonet": SRC_MARINE,
    "mon_feral_officer": SRC_SOLDIER,
    "mon_feral_prisoner": SRC_ZOMBIE2,
    "mon_feral_sailor_axe": SRC_MARINE,
    "mon_feral_sailor_lug_wrench": SRC_MARINE,
    "mon_feral_sailor_mop": SRC_MARINE,
    "mon_feral_sailor_wrench": SRC_MARINE,
    "mon_zombie_ocular": SRC_ZOMBIE2,
}

def _bbox(img):
    return img.getchannel("A").point(lambda a: 255 if a >= 128 else 0).getbbox()

def _sat_val(r, g, b):
    mx, mn = max(r, g, b), min(r, g, b)
    sat = 0 if mx == 0 else (mx - mn) * 255 // mx
    return sat, mx

def _skin_interp(lum):
    """Living-skin palette by luminance: dark -> mid -> light."""
    dark, mid, light = (146, 102, 74), (205, 164, 128), (238, 205, 170)
    t = lum / 255.0
    if t < 0.5:
        a, b, f = dark, mid, t * 2
    else:
        a, b, f = mid, light, (t - 0.5) * 2
    return tuple(int(a[i] + (b[i] - a[i]) * f) for i in range(3))

def living_skin(img):
    """Ferals are ALIVE: remap zombie skin to living skin tones.

    A pixel counts as skin when it is desaturated gray-green -- the
    shipped zombies' skin (sat < 90, value 60..230, green the max
    channel and strictly above blue). The green-max test is what
    keeps the khaki/olive uniforms (red-dominant, hue ~45) and the
    cop's neutral-gray visor (g == b) from being remapped; very dark
    or saturated pixels (eyes, helmet, visor glass) are untouched.
    Luminance is preserved via the skin palette interpolation,
    blended 65% toward the living tone. Alpha preserved."""
    px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            sat, val = _sat_val(r, g, b)
            if sat >= 90 or not (60 <= val <= 230):
                continue
            if not (g >= r - 10 and g >= b - 10 and g >= r and g > b):
                continue
            lum = int(0.299 * r + 0.587 * g + 0.114 * b)
            tint = _skin_interp(lum)
            px[x, y] = (int(r + (tint[0] - r) * 0.65),
                        int(g + (tint[1] - g) * 0.65),
                        int(b + (tint[2] - b) * 0.65), a)
    return img

def _region_pixels(img, y_lo, y_hi, alpha_min=128):
    px = img.load()
    return [(x, y) for y in range(max(0, y_lo), min(img.height, y_hi))
            for x in range(img.width) if px[x, y][3] >= alpha_min]

def _flecks(img, rng, n, region, palette):
    """Seeded 1-2 px flecks of `palette` colours on opaque pixels."""
    if not region:
        return img
    px = img.load()
    for _ in range(n):
        x, y = region[rng.randrange(len(region))]
        col = palette[rng.randrange(len(palette))]
        px[x, y] = (col[0], col[1], col[2], px[x, y][3])
        if rng.random() < 0.5:  # grow to 2 px
            dx, dy = rng.choice(((1, 0), (0, 1)))
            nx, ny = x + dx, y + dy
            if 0 <= nx < img.width and 0 <= ny < img.height and px[nx, ny][3] >= 128:
                px[nx, ny] = (col[0], col[1], col[2], px[nx, ny][3])
    return img

BLOOD = [(122, 24, 20), (96, 16, 14), (140, 40, 30)]
BLOOD_BROWN = [(110, 44, 30), (88, 32, 22), (122, 24, 20)]

def blood(img, rng, n, face=0, palette=BLOOD):
    """Dark-red flecks on torso/legs; `face` of them land on the head."""
    x0, y0, x1, y1 = _bbox(img)
    head_bot = y0 + int(0.30 * (y1 - y0))
    torso = _region_pixels(img, head_bot, y1)
    img = _flecks(img, rng, n, torso, palette)
    if face:
        head = _region_pixels(img, y0, head_bot)
        img = _flecks(img, rng, face, head, palette)
    return img

def _hand(img, row_lo, row_hi):
    """Rightmost opaque pixel in rows row_lo..row_hi (the extended hand)."""
    px = img.load()
    best = None
    for y in range(row_lo, row_hi + 1):
        for x in range(img.width):
            if px[x, y][3] >= 128 and (best is None or x > best[0]):
                best = (x, y)
    return best

def _prop_line(img, pts, col, width=2, under=(38, 36, 34, 255)):
    d = ImageDraw.Draw(img)
    d.line(pts, fill=under, width=width + 1)
    d.line(pts, fill=col, width=width)
    return img

# --- individual treatments -------------------------------------------
def _cop_fungal(img, rng):
    """Fungal overgrowth on the armor: gray-green bulbs clustered on
    torso/shoulders + a few spore motes just off the shoulders."""
    x0, y0, x1, y1 = _bbox(img)
    region = _region_pixels(img, y0 + int(0.20 * (y1 - y0)),
                            y0 + int(0.62 * (y1 - y0)))
    d = ImageDraw.Draw(img)
    palette = [(96, 104, 76), (110, 116, 88), (84, 94, 66)]
    # patches, not a carpet: 4 cluster centres on the armor, 2-3
    # small bulbs each (~10 blobs, ~30% of the torso) so the armor
    # still reads underneath the overgrowth
    for _ in range(4):
        cx, cy = region[rng.randrange(len(region))]
        for _ in range(rng.choice((2, 3))):
            x = min(31, max(0, cx + rng.choice((-2, -1, 0, 1, 2))))
            y = min(47, max(0, cy + rng.choice((-1, 0, 1))))
            col = palette[rng.randrange(len(palette))]
            d.ellipse([x - 1, y - 1, x + 1, y + 1], fill=col + (255,))
            d.point((x, y - 1), fill=(140, 144, 110, 255))
    px = img.load()
    placed, tries = 0, 0
    while placed < 5 and tries < 60:
        tries += 1
        side = rng.choice((x0 - 1, x0 - 2, x1, x1 + 1))
        y = rng.randrange(y0, y0 + int(0.34 * (y1 - y0)))
        if 0 <= side < img.width and px[side, y][3] < 128:
            px[side, y] = (228, 230, 216, 190)
            placed += 1
    return img

def _marine_rifle(img, rng):
    """Rifle with bayonet at the extended hand. The hand sits at the
    canvas's right edge, so the rifle is drawn at low ready: stock at
    the hand, barrel angled steeply right-down, bayonet triangle at
    the muzzle pointing down -- a shallow right-down line would clip
    to a 3 px stub and read as nothing."""
    hx, hy = _hand(img, 16, 24)
    d = ImageDraw.Draw(img)
    # stock back over the forearm, then barrel right-down
    d.line([(hx - 6, hy - 2), (hx, hy)], fill=(74, 58, 44, 255), width=3)
    d.line([(hx, hy), (hx + 2, hy + 7)], fill=(40, 40, 44, 255), width=2)
    # bayonet: pale steel triangle beyond the muzzle, pointing down
    d.polygon([(hx + 1, hy + 7), (hx + 3, hy + 7), (hx + 2, hy + 11)],
              fill=(150, 152, 158, 255))
    return img

def _officer_navy(img, rng):
    """Uniform recolour to navy (luminance preserved); blood flecks."""
    x0, y0, x1, y1 = _bbox(img)
    head_bot = y0 + int(0.30 * (y1 - y0))
    px = img.load()
    dark, mid, light = (26, 32, 54), (44, 56, 92), (74, 90, 128)
    for y in range(head_bot, img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            sat, val = _sat_val(r, g, b)
            if sat < 130 and r > b + 15 and g > b:
                lum = int(0.299 * r + 0.587 * g + 0.114 * b)
                t = lum / 255.0
                if t < 0.5:
                    c0, c1, f = dark, mid, t * 2
                else:
                    c0, c1, f = mid, light, (t - 0.5) * 2
                px[x, y] = tuple(int(c0[i] + (c1[i] - c0[i]) * f)
                                 for i in range(3)) + (a,)
    return blood(img, rng, 6)

def _prisoner(img, rng):
    """Prison stripes over the torso + heavy blood + shiv glint."""
    x0, y0, x1, y1 = _bbox(img)
    h = y1 - y0
    top = y0 + int(0.26 * h)
    bot = y0 + int(0.75 * h)
    px = img.load()
    for y in range(top, bot):
        if (y - top) % 4 >= 2:
            continue
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            px[x, y] = (int(r + (196 - r) * 0.55), int(g + (192 - g) * 0.55),
                        int(b + (184 - b) * 0.55), a)
    img = blood(img, rng, 16)
    hx, hy = _hand(img, int(0.35 * img.height), int(0.55 * img.height))
    d = ImageDraw.Draw(img)
    for dx, dy in ((1, -1), (1, 0), (2, 0)):
        if hx + dx < img.width:
            d.point((hx + dx, hy + dy), fill=(200, 204, 210, 255))
    return img

def _sailor_axe(img, rng):
    img = blood(img, rng, 26, palette=BLOOD_BROWN)
    hx, hy = _hand(img, 16, 24)
    img = _prop_line(img, [(hx, hy), (hx - 7, hy + 7)], (104, 74, 48, 255), width=2)
    d = ImageDraw.Draw(img)
    # fire-axe head at the hand: red body, pale steel blade at the edge
    d.polygon([(hx - 3, hy - 5), (hx + 2, hy - 3), (hx + 2, hy + 1), (hx - 2, hy + 1)],
              fill=(140, 60, 50, 255))
    d.polygon([(hx + 1, hy - 3), (hx + 2, hy - 3), (hx + 2, hy + 1), (hx + 1, hy + 1)],
              fill=(170, 172, 178, 255))
    return img

def _sailor_lug(img, rng):
    x0, y0, x1, y1 = _bbox(img)
    torso = _region_pixels(img, y0 + int(0.30 * (y1 - y0)), y1)
    img = _flecks(img, rng, 18, torso, [(30, 28, 26), (44, 40, 36)])
    hx, hy = _hand(img, 16, 24)
    d = ImageDraw.Draw(img)
    # four-way lug wrench: fat 5x5 cross, dark rim then gray core
    for dx in (-1, 0, 1):
        for dy in (-2, -1, 0, 1, 2):
            d.point((hx + dx, hy + dy), fill=(40, 40, 44, 255))
            d.point((hx + dy, hy + dx), fill=(40, 40, 44, 255))
    for dx, dy in ((0, -2), (0, -1), (0, 0), (0, 1), (0, 2),
                   (-2, 0), (-1, 0), (1, 0), (2, 0)):
        d.point((hx + dx, hy + dy), fill=(128, 130, 136, 255))
    return img

def _sailor_mop(img, rng):
    img = blood(img, rng, 4)
    hx, hy = _hand(img, 16, 24)
    img = _prop_line(img, [(hx - 1, hy), (hx + 2, hy + 17)], (150, 124, 90, 255), width=2)
    d = ImageDraw.Draw(img)
    for off in (-2, -1, 0, 1, 2):  # mop head: pale strands hanging down
        x_end = hx + 2 + off
        if 0 <= x_end < img.width:
            d.line([(hx + 2 + off // 2, hy + 17), (x_end, hy + 21)],
                   fill=(206, 198, 178, 255), width=1)
    return img

def _sailor_wrench(img, rng):
    x0, y0, x1, y1 = _bbox(img)
    torso = _region_pixels(img, y0 + int(0.30 * (y1 - y0)), y1)
    img = _flecks(img, rng, 12, torso, [(88, 76, 64), (104, 92, 76), (70, 62, 52)])
    hx, hy = _hand(img, 16, 24)
    # massive wrench held along the arm: from the hand back over the
    # forearm (forward would clip off-canvas), open jaw at the far end
    img = _prop_line(img, [(hx, hy), (hx - 8, hy + 2)], (130, 132, 138, 255), width=2)
    d = ImageDraw.Draw(img)
    jx, jy = hx - 8, hy + 2
    d.point((jx - 1, jy - 1), fill=(130, 132, 138, 255))
    d.point((jx - 1, jy + 1), fill=(130, 132, 138, 255))
    d.point((jx - 1, jy), fill=(40, 40, 44, 255))  # the jaw notch
    return img

def _ocular_eyes(img, rng):
    """Pack ~11 eyes across the head: white + pupil, 1/3 bloodshot."""
    x0, y0, x1, y1 = _bbox(img)
    band_bot = y0 + int(0.26 * (y1 - y0))
    px = img.load()
    cand = [(x, y) for y in range(y0, band_bot - 1)
            for x in range(x0, x1 - 2) if px[x, y][3] >= 128]
    rng.shuffle(cand)
    d = ImageDraw.Draw(img)
    placed = []
    for (x, y) in cand:
        if len(placed) >= 11:
            break
        if any(abs(x - ex) < 3 and abs(y - ey) < 3 for ex, ey in placed):
            continue
        w, h = (3, 2) if len(placed) < 3 else (2, 2)
        if x + w > x1 or y + h > band_bot:
            w, h = 2, 2
        d.rectangle([x, y, x + w - 1, y + h - 1], fill=(232, 230, 224, 255))
        d.point((x + w // 2, y + h // 2), fill=(24, 20, 28, 255))
        if rng.random() < 1.0 / 3:  # bloodshot rim pixel
            d.point((x, y), fill=(168, 60, 54, 255))
        placed.append((x, y))
    return img

def derive(mid):
    img = Image.open(os.path.join(ULTICA, DERIVE[mid])).convert("RGBA")
    rng = rng_for(mid)
    if mid == "mon_feral_cop_fungal_infected":
        img = living_skin(img)
        return _cop_fungal(img, rng)
    if mid == "mon_feral_marine_bayonet":
        img = living_skin(img)
        img = blood(img, rng, 14, face=4)
        return _marine_rifle(img, rng)
    if mid == "mon_feral_officer":
        img = living_skin(img)
        return _officer_navy(img, rng)
    if mid == "mon_feral_prisoner":
        img = living_skin(img)
        return _prisoner(img, rng)
    if mid == "mon_feral_sailor_axe":
        img = living_skin(img)
        return _sailor_axe(img, rng)
    if mid == "mon_feral_sailor_lug_wrench":
        img = living_skin(img)
        return _sailor_lug(img, rng)
    if mid == "mon_feral_sailor_mop":
        img = living_skin(img)
        return _sailor_mop(img, rng)
    if mid == "mon_feral_sailor_wrench":
        img = living_skin(img)
        return _sailor_wrench(img, rng)
    if mid == "mon_zombie_ocular":
        return _ocular_eyes(img, rng)  # a zombie: NO living_skin
    raise ValueError(mid)

# --- frog/toad derivations -------------------------------------------
# Bases are the overlay's own reptile-batch sprites in this same
# tree; they are loaded into memory NOW, before any job writes, so
# no derivation ever reads a half-written tree (the bases are not
# targets of this script, but the load-at-start pattern is kept).
FROG_DERIVE = {
    "mon_frog_dad": "mon_foul_megafrog",
    "mon_frog_husk": "mon_foul_bigfrog",
    "mon_frog_mummy": "mon_foul_giganfrog",
    "mon_frog_shadow": "mon_strange_giganfrog",
    "mon_frog_shocker": "mon_odd_giganfrog",
    "mon_frog_smoker_hulk": "mon_foul_megafrog",
    "mon_gastro_bufo": "mon_foul_toad",
    "mon_toad_bloat": "mon_foul_toad",
    "mon_toad_bone": "mon_foul_toad",
    "mon_toad_wart": "mon_foul_toad",
    "mon_toad_zombie": "mon_foul_toad",
    "mon_zombtreefrog": "mon_gray_frog",
}
# 32px bases that upscale 2x NEAREST to the 64 tier (the husk's base
# stays at its native 32)
FROG_UPSCALE = {"mon_gastro_bufo", "mon_toad_bloat", "mon_toad_bone",
                "mon_toad_wart", "mon_toad_zombie", "mon_zombtreefrog"}

def _load_overlay_sprite(mid):
    hits = sorted(_glob.glob(os.path.join(
        BASE, "pngs_*", "monsters", mid, mid + ".png")))
    assert len(hits) == 1, (mid, hits)
    return Image.open(hits[0]).convert("RGBA")

FROG_BASES = {b: _load_overlay_sprite(b)
              for b in sorted(set(FROG_DERIVE.values()))}

CREDITS_DERIVED_FROG = ("Derived from the overlay's own {base} sprite "
                        "(drawn from its description for the CDDA Voxel "
                        "coverage audit, reptile batch) with the "
                        "alteration its def states applied by "
                        "draw_ferals_zeds.py (2026-12-01). License: "
                        "CC BY-SA 3.0, as the tileset.\n")

def _lum(r, g, b):
    return 0.299 * r + 0.587 * g + 0.114 * b

def _mix(c, target, f):
    return tuple(int(c[i] + (target[i] - c[i]) * f) for i in range(3))

def _clusters(cells):
    """Group (x, y) cells into 8-connected clusters (sorted lists)."""
    cells = set(cells)
    out = []
    while cells:
        seed = cells.pop()
        comp = [seed]
        stack = [seed]
        while stack:
            x, y = stack.pop()
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    n = (x + dx, y + dy)
                    if n in cells:
                        cells.discard(n)
                        comp.append(n)
                        stack.append(n)
        out.append(sorted(comp))
    return out

def _eye_clusters(img, max_sum=70):
    """The eyes of these front-facing bases are the near-black blobs
    (24,18,10)/(12,10,6) in the head third; returns their clusters."""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    head_bot = y0 + (y1 - y0) // 3
    cells = [(x, y) for y in range(y0, head_bot) for x in range(x0, x1)
             if px[x, y][3] >= 128 and sum(px[x, y][:3]) < max_sum]
    return [c for c in _clusters(cells) if len(c) >= 3]

def _zombify(img, rng, blend=0.45, flecks=10):
    """Desaturate toward dull gray-green: each pixel blended toward
    its own luminance tinted (0.92, 1.0, 0.88). Then ~10 seeded dark
    wound flecks, and bright/saturated eye spots in the head third
    (amber eyes, white eye rings) clouded pale."""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    head_bot = y0 + (y1 - y0) // 3
    eye_cells = []
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            lum = _lum(r, g, b)
            tint = (lum * 0.92, lum, lum * 0.88)
            px[x, y] = (int(r + (tint[0] - r) * blend),
                        int(g + (tint[1] - g) * blend),
                        int(b + (tint[2] - b) * blend), a)
            if y < head_bot:
                sat, val = _sat_val(r, g, b)
                if sat > 110 or val > 205:
                    eye_cells.append((x, y))
    region = _region_pixels(img, y0, y1)
    img = _flecks(img, rng, flecks, region, [(58, 52, 44), (74, 44, 40)])
    for comp in _clusters(eye_cells):
        if 2 <= len(comp) <= 40:
            for (x, y) in comp:
                r, g, b, a = px[x, y]
                px[x, y] = _mix((r, g, b), (196, 200, 178), 0.6) + (a,)
    return img

def _crack_lines(img, rng, n, col=(88, 72, 52)):
    """Short 2-3 px dark crack lines over opaque pixels."""
    px = img.load()
    region = _region_pixels(img, 0, img.height)
    if not region:
        return img
    for _ in range(n):
        x, y = region[rng.randrange(len(region))]
        dx, dy = rng.choice(((1, 0), (0, 1), (1, 1), (-1, 1)))
        for k in range(rng.choice((2, 3))):
            nx, ny = x + dx * k, y + dy * k
            if (0 <= nx < img.width and 0 <= ny < img.height
                    and px[nx, ny][3] >= 128):
                px[nx, ny] = col + (px[nx, ny][3],)
    return img

def _desiccate(img, rng, strength, cracks=0, patchy=False):
    """Desaturate 30%, then blend toward dry tan (176,152,116) by
    strength. Patchy (smoker hulk, dried unevenly): full strength on
    a seeded 60% of body pixels, 0.15 on the rest."""
    px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            lum = _lum(r, g, b)
            c = _mix((r, g, b), (lum, lum, lum), 0.30)
            s = strength
            if patchy:
                s = strength if rng.random() < 0.6 else 0.15
            px[x, y] = _mix(c, (176, 152, 116), s) + (a,)
    if cracks:
        img = _crack_lines(img, rng, cracks)
    return img

def _bandages(img):
    """Three pale wrap bands (206,196,168) with a darker lower edge
    (150,138,112) across the body at 35/55/75% of its height, 3 px
    tall, slightly diagonal, only over opaque pixels."""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    h = y1 - y0
    cx = (x0 + x1) / 2.0
    slope = 2.0 / max(1, x1 - x0)
    for frac in (0.35, 0.55, 0.75):
        ybase = y0 + frac * h
        for y in range(img.height):
            for x in range(img.width):
                if px[x, y][3] < 128:
                    continue
                dd = y - (ybase + slope * (x - cx))
                if -1.5 <= dd <= 1.5:
                    col = (150, 138, 112) if dd > 0.5 else (206, 196, 168)
                    px[x, y] = col + (px[x, y][3],)
    return img

def _drips(img, rng, starts, palette):
    """Vertical drip trails from (x, y, len) starts, over body
    pixels only (a trail stops where the body ends)."""
    px = img.load()
    for (x, y, ln) in starts:
        col = palette[rng.randrange(len(palette))]
        for k in range(ln):
            ny = y + k
            if ny >= img.height or px[x, ny][3] < 128:
                break
            px[x, ny] = col + (px[x, ny][3],)
    return img

def _mouth_starts(img, rng, n, len_lo, len_hi):
    """Seeded drip starts on the mouth line: the dark-line pixels in
    the band below the eyes of a front-facing base."""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    eyes = _eye_clusters(img)
    if not eyes:
        return []
    ecy = (sum(y for c in eyes for (_, y) in c)
           / sum(len(c) for c in eyes))
    cand = [(x, y) for y in range(int(ecy) + 12, int(ecy) + 26)
            for x in range(x0, x1)
            if y < img.height and px[x, y][3] >= 128
            and sum(px[x, y][:3]) < 170]
    rng.shuffle(cand)
    starts, used_x = [], []
    for (x, y) in cand:
        if len(starts) >= n:
            break
        if any(abs(x - ux) < 4 for ux in used_x):
            continue
        used_x.append(x)
        starts.append((x, y, rng.randint(len_lo, len_hi)))
    return starts

def _notch_beads(img, rng, n, col):
    """Droplet beads on the transparent cells in the notch between
    the feet, under the body's centre -- where drips off the chin
    land. (The bases are front-facing: below the mouth is body, so
    the beads sit where the drips leave it.)"""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    cx = (x0 + x1) // 2
    cand = [(x, y) for y in range(max(y0, y1 - 10), min(img.height, y1 + 2))
            for x in range(max(0, cx - 7), min(img.width, cx + 7))
            if px[x, y][3] < 128]
    cand.sort(key=lambda p: (-p[1], abs(p[0] - cx)))
    placed = []
    for (x, y) in cand:
        if len(placed) >= n:
            break
        if any(abs(x - bx) < 3 and abs(y - by) < 2 for bx, by in placed):
            continue
        px[x, y] = col + (255,)
        placed.append((x, y))
    return img

def _frog_dad(img, rng):
    """Colossal zombie bullfrog: full zombify + slight darkening."""
    img = _zombify(img, rng)
    px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a >= 128:
                px[x, y] = (int(r * 0.92), int(g * 0.92), int(b * 0.92), a)
    return img

def _shadow_form(img, rng):
    """Wreathed in darkness: darken hard (x0.34, shifted toward
    (52,62,54)); a semi-transparent shadow pool (alpha 125) pooled
    under and around the body, extending ~30% beyond its width so a
    dark halo rings the form; ~14 wispy semi pixels (alpha 90)
    rising at the top edge."""
    px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            c = (r * 0.34, g * 0.34, b * 0.34)
            px[x, y] = tuple(int(c[i] + ((52, 62, 54)[i] - c[i]) * 0.35)
                             for i in range(3)) + (a,)
    x0, y0, x1, y1 = _bbox(img)
    cx = (x0 + x1) / 2.0
    half = (x1 - x0) / 2.0 * 1.30
    out = Image.new("RGBA", img.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(out)
    d.ellipse([cx - half, y1 - 14, cx + half, min(img.height, y1 + 4)],
              fill=(10, 12, 10, 125))
    out.alpha_composite(img)
    px = out.load()
    cand = [(x, y) for y in range(max(0, y0 - 4), y0 + 1)
            for x in range(x0, x1) if px[x, y][3] < 128]
    rng.shuffle(cand)
    for (x, y) in cand[:14]:
        px[x, y] = (10, 12, 10, 90)
    return out

def _shocker(img, rng):
    """Blend toward cyan (150,220,228) 35%, shading kept; ~14 opaque
    white-cyan arc pixels in 2-3 px zigzags on and just above the
    skin, concentrated near the head/mouth (top) end."""
    px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            px[x, y] = _mix((r, g, b), (150, 220, 228), 0.35) + (a,)
    x0, y0, x1, y1 = _bbox(img)
    head = [(x, y) for y in range(y0, y0 + (y1 - y0) // 2)
            for x in range(x0, x1) if px[x, y][3] >= 128]
    cols = [(225, 252, 255), (160, 235, 245)]
    drawn, tries = 0, 0
    while drawn < 14 and tries < 40 and head:
        tries += 1
        x, y = head[rng.randrange(len(head))]
        col = cols[rng.randrange(len(cols))]
        dx = rng.choice((1, -1))
        for k in range(3):
            nx, ny = x + dx * k, y + (k % 2)
            if 0 <= nx < img.width and 0 <= ny < img.height and drawn < 14:
                px[nx, ny] = col + (255,)
                drawn += 1
    return img

def _smoker_hulk(img, rng):
    """Dried out unevenly (patchy desiccate 0.35); a thin smoke haze
    blended over the top body rows; ~120 semi-transparent smoke
    pixels (alpha 110-140) in plumes above/behind the body."""
    img = _desiccate(img, rng, 0.35, patchy=True)
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    for y in range(y0, min(img.height, y0 + 5)):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a >= 128:
                px[x, y] = _mix((r, g, b), (150, 148, 140), 0.55) + (a,)
    cand = [(x, y) for y in range(max(0, y0 - 6), y0 + int(0.45 * (y1 - y0)))
            for x in range(max(0, x0 - 5), min(img.width, x1 + 5))
            if px[x, y][3] < 128]
    top_cand = [c for c in cand if c[1] < y0 + 6]
    rng.shuffle(top_cand)
    seeds = top_cand[:6]
    plume = [c for c in cand
             if any((c[0] - sx) ** 2 + (c[1] - sy) ** 2 <= 20
                    for sx, sy in seeds)]
    rng.shuffle(plume)
    for (x, y) in plume[:120]:
        px[x, y] = (150, 148, 140, rng.choice((110, 120, 130, 140)))
    return img

def _gastro(img, rng):
    """Massive toad leaking acid: light zombify (30% blend); five
    yellow-green drip trails from the back running down the skin;
    three acid beads dripped below the mouth end."""
    img = _zombify(img, rng, blend=0.30)
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    region = [(x, y) for y in range(y0, y0 + int(0.4 * (y1 - y0)))
              for x in range(x0, x1) if px[x, y][3] >= 128]
    rng.shuffle(region)
    starts = []
    for (x, y) in region:
        if len(starts) >= 5:
            break
        if any(abs(x - sx) < 5 for (sx, _, _) in starts):
            continue
        starts.append((x, y, rng.randint(3, 6)))
    img = _drips(img, rng, starts, [(168, 196, 64), (140, 172, 52)])
    img = _notch_beads(img, rng, 3, (168, 196, 64))
    return img

def _bloat(img, rng):
    """Immense inflated form: scale the body 1.12x about its
    centroid if it has room; the foul toad already touches the
    canvas edges, so instead its belly/lower half is lightened
    toward pale swollen (188,186,150). Then yellow-brown sludge
    dribbling from the mouth + two beads below."""
    x0, y0, x1, y1 = _bbox(img)
    touches = x0 <= 0 or y0 <= 0 or x1 >= img.width or y1 >= img.height
    if not touches:
        body = img.crop((x0, y0, x1, y1))
        nw, nh = int((x1 - x0) * 1.12), int((y1 - y0) * 1.12)
        body = body.resize((nw, nh), Image.NEAREST)
        out = Image.new("RGBA", img.size, (0, 0, 0, 0))
        cx, cy = (x0 + x1) / 2.0, (y0 + y1) / 2.0
        out.alpha_composite(body, (int(cx - nw / 2), int(cy - nh / 2)))
        img = out
    else:
        px = img.load()
        mid = (y0 + y1) / 2.0
        for y in range(img.height):
            for x in range(img.width):
                r, g, b, a = px[x, y]
                if a >= 128 and y > mid:
                    px[x, y] = _mix((r, g, b), (188, 186, 150), 0.30) + (a,)
    starts = _mouth_starts(img, rng, 3, 4, 5)
    img = _drips(img, rng, starts, [(150, 128, 62), (128, 108, 52)])
    img = _notch_beads(img, rng, 2, (150, 128, 62))
    return img

def _bone_mask(img, rng):
    """Death mask: the face and head encased in ossified tissue.
    The base faces front, so the plate covers the face region (an
    ellipse spanning both eyes and the mouth at the top-centre of
    the body), painted in bone shades by luminance at 88% so a hint
    of the form shows. One dark socket per eye (two: front-facing)
    with a pale dead-eye dot; the mouth line darkened under the
    plate; three downward bone triangles jag the plate's lower rim
    into a beak; warts on the back stiffened into osteoderms."""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    w, h = x1 - x0, y1 - y0
    cx = (x0 + x1) / 2.0
    eyes = _eye_clusters(img)
    ecy = (sum(y for c in eyes for (_, y) in c)
           / sum(len(c) for c in eyes)) if eyes else y0 + h * 0.2
    mouth = [(x, y) for y in range(int(ecy) + 8, int(ecy) + 26)
             for x in range(x0, x1)
             if y < img.height and px[x, y][3] >= 128
             and sum(px[x, y][:3]) < 130]
    fcy = y0 + h * 0.30
    rx, ry = w * 0.30, h * 0.27
    bone_lo, bone_hi = (172, 164, 146), (224, 218, 200)
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 128:
                continue
            if ((x - cx) / rx) ** 2 + ((y - fcy) / ry) ** 2 <= 1.0:
                t = _lum(r, g, b) / 255.0
                bone = tuple(int(bone_lo[i] + (bone_hi[i] - bone_lo[i]) * t)
                             for i in range(3))
                px[x, y] = _mix((r, g, b), bone, 0.88) + (a,)
    for (x, y) in mouth:
        if px[x, y][3] >= 128:
            px[x, y] = (56, 48, 40, px[x, y][3])
    d = ImageDraw.Draw(img)
    for comp in eyes:
        exi = int(round(sum(x for (x, _) in comp) / len(comp)))
        eyi = int(round(sum(y for (_, y) in comp) / len(comp)))
        d.rectangle([exi - 1, eyi - 1, exi + 1, eyi + 1],
                    fill=(30, 26, 22, 255))
        d.point((exi, eyi), fill=(200, 204, 190, 255))
    by = int(fcy + ry) - 2
    for bx in (int(cx) - 6, int(cx), int(cx) + 6):
        d.polygon([(bx - 2, by), (bx + 2, by), (bx, by + 4)],
                  fill=(172, 164, 146, 255))
    region = [(x, y) for y in range(y0, y0 + h // 2)
              for x in range(x0, x1)
              if px[x, y][3] >= 128
              and ((x - cx) / rx) ** 2 + ((y - fcy) / ry) ** 2 > 1.2]
    rng.shuffle(region)
    placed = []
    for (x, y) in region:
        if len(placed) >= 5:
            break
        if any(abs(x - qx) < 5 and abs(y - qy) < 5 for qx, qy in placed):
            continue
        px[x, y] = (224, 218, 200, px[x, y][3])
        if x + 1 < img.width and px[x + 1, y][3] >= 128:
            px[x + 1, y] = (172, 164, 146, px[x + 1, y][3])
        placed.append((x, y))
    return img

def _wart(img, rng):
    """Warts fit to burst: nine seeded clusters on the back (upper
    half) -- base colour lightened 25%, a yellow sludge head
    (196,172,84) on the largest dot of each; sludge flows from the
    mouth and from the rear (bottom edge) too."""
    px = img.load()
    x0, y0, x1, y1 = _bbox(img)
    region = [(x, y) for y in range(y0, y0 + (y1 - y0) // 2)
              for x in range(x0, x1) if px[x, y][3] >= 128]
    rng.shuffle(region)
    placed = []
    for (x, y) in region:
        if len(placed) >= 9:
            break
        if any(abs(x - qx) < 5 and abs(y - qy) < 4 for qx, qy in placed):
            continue
        cells = [(x, y)]
        for dx, dy in ((1, 0), (0, 1), (-1, 0), (0, -1), (1, 1)):
            nx, ny = x + dx, y + dy
            if (0 <= nx < img.width and 0 <= ny < img.height
                    and px[nx, ny][3] >= 128 and rng.random() < 0.7):
                cells.append((nx, ny))
        for (nx, ny) in cells:
            r, g, b, a = px[nx, ny]
            px[nx, ny] = tuple(int(c + (255 - c) * 0.25)
                               for c in (r, g, b)) + (a,)
        px[x, y] = (196, 172, 84, px[x, y][3])
        placed.append((x, y))
    starts = _mouth_starts(img, rng, 2, 3, 4)
    img = _drips(img, rng, starts, [(150, 128, 62)])
    rear = [(x, y) for y in range(y1 - 6, y1) for x in range(x0, x1)
            if px[x, y][3] >= 128]
    rng.shuffle(rear)
    img = _drips(img, rng, [(x, y, 3) for (x, y) in rear[:2]],
                 [(150, 128, 62)])
    return img

def _treefrog(img, rng):
    """Light zombify, then the pale empty eyes: each eye cluster
    repainted (216,220,204) with its dark pupil kept at the centre
    -- they still swivel in their sockets."""
    img = _zombify(img, rng, blend=0.30)
    px = img.load()
    for comp in _eye_clusters(img):
        for (x, y) in comp:
            px[x, y] = (216, 220, 204, px[x, y][3])
        ex = int(round(sum(x for (x, _) in comp) / len(comp)))
        ey = int(round(sum(y for (_, y) in comp) / len(comp)))
        for dx in (0, 1):
            for dy in (0, 1):
                nx, ny = ex + dx, ey + dy
                if (0 <= nx < img.width and 0 <= ny < img.height
                        and px[nx, ny][3] >= 128):
                    px[nx, ny] = (38, 36, 32, px[nx, ny][3])
    return img

def derive_frog(mid):
    img = FROG_BASES[FROG_DERIVE[mid]].copy()
    if mid in FROG_UPSCALE and img.width == 32:
        img = img.resize((64, 64), Image.NEAREST)
    rng = rng_for(mid)
    if mid == "mon_frog_dad":
        return _frog_dad(img, rng)
    if mid == "mon_frog_husk":
        return _desiccate(img, rng, 0.45, cracks=14)
    if mid == "mon_frog_mummy":
        return _bandages(_desiccate(img, rng, 0.50, cracks=8))
    if mid == "mon_frog_shadow":
        return _shadow_form(img, rng)
    if mid == "mon_frog_shocker":
        return _shocker(img, rng)
    if mid == "mon_frog_smoker_hulk":
        return _smoker_hulk(img, rng)
    if mid == "mon_gastro_bufo":
        return _gastro(img, rng)
    if mid == "mon_toad_bloat":
        return _bloat(img, rng)
    if mid == "mon_toad_bone":
        return _bone_mask(img, rng)
    if mid == "mon_toad_wart":
        return _wart(img, rng)
    if mid == "mon_toad_zombie":
        return _zombify(img, rng)
    if mid == "mon_zombtreefrog":
        return _treefrog(img, rng)
    raise ValueError(mid)

# ------------------------------------------------------------------- jobs
FERAL_SKIN = dict(skin=HSKIN, skin_hi=HSKIN_HI, skin_dk=HSKIN_DK, living=True)
NAVY_U = dict(shirt=NAVY, shirt_dk=NAVY_DK, pants=(44, 48, 60, 255))

def HF(cfg):
    return lambda size, mid: humanoid(size, cfg, mid)

JOBS = [
    # --- feral humans (all 62.5 L -> 32) ---
    ("mon_feral_sailor_wrench", 0, lambda s, m: derive(m)),
    ("mon_feral_sailor_axe", 0, lambda s, m: derive(m)),
    ("mon_feral_sailor_mop", 0, lambda s, m: derive(m)),
    ("mon_feral_sailor_lug_wrench", 0, lambda s, m: derive(m)),
    ("mon_feral_marine_bayonet", 0, lambda s, m: derive(m)),
    ("mon_feral_officer", 0, lambda s, m: derive(m)),
    ("mon_feral_cop_fungal_infected", 0, lambda s, m: derive(m)),
    ("mon_feral_prisoner", 0, lambda s, m: derive(m)),
    ("mon_feral_serum_user_locutus", 32, HF({"skin": HEALTHY, "skin_hi": HEALTHY_HI,
                                             "skin_dk": (182, 134, 96, 255), "living": True,
                                             "shirt": ORANGE, "shirt_dk": ORANGE_DK,
                                             "pants": ORANGE_DK, "weapon": "pipe", "hunch": 0.45})),
    ("mon_feral_serum_user_noonien", 32, HF({**FERAL_SKIN, "shirt": ORANGE, "shirt_dk": ORANGE_DK,
                                             "pants": ORANGE_DK, "weapon": "pipe",
                                             "bloodshot": True, "hunch": 0.55})),
    ("mon_feral_serum_user_armus", 32, HF({"skin": HEALTHY, "skin_hi": HEALTHY_HI,
                                           "skin_dk": (182, 134, 96, 255), "living": True,
                                           "shirt": ORANGE, "shirt_dk": ORANGE_DK,
                                           "pants": ORANGE_DK, "bloodshot": True, "hunch": 0.5})),
    ("mon_feral_serum_user_landru", 32, HF({**FERAL_SKIN, "shirt": ORANGE, "shirt_dk": ORANGE_DK,
                                            "pants": ORANGE_DK, "bloodshot": True, "blur": True,
                                            "hunch": 0.55})),
    ("mon_feral_serum_user_lore", 32, HF({**FERAL_SKIN, "shirt": ORANGE, "shirt_dk": ORANGE_DK,
                                          "pants": ORANGE_DK, "weapon": "spear", "cobbled": True,
                                          "bloodshot": True, "hunch": 0.4})),
    ("mon_feral_serum_user_anaximander", 32, HF({**FERAL_SKIN, "shirt": (150, 76, 24, 255),
                                                 "shirt_dk": (110, 54, 18, 255), "pants": (110, 54, 18, 255),
                                                 "bloodshot": True, "dark": True, "hunch": 0.6})),
    # --- zed_misc (all 62.5 L -> 32) ---
    ("mon_zombie_summoner", 32, HF(dict(skin=(168, 160, 148, 255), skin_hi=(196, 188, 172, 255),
                                        skin_dk=(128, 120, 108, 255), shirt=(40, 32, 36, 255),
                                        shirt_dk=(26, 20, 24, 255), pants=(34, 30, 34, 255),
                                        hunch=0.08))),
    ("mon_zombie_regenerating_hunter", 32, lambda s, m: quadruped_red(s, False, m)),
    ("mon_zombie_regenerating_final", 32, lambda s, m: quadruped_red(s, True, m)),
    ("mon_zombie_ocular", 0, lambda s, m: derive(m)),
    ("mon_zombie_fursuit", 32, fursuit),
    ("mon_zombie_rot_grabber", 32, crawler),
    ("mon_zombie_rot_diseased", 32, HF(dict(skin=(168, 178, 110, 255), skin_hi=(196, 204, 140, 255),
                                            skin_dk=(128, 138, 80, 255), shirt=(96, 100, 66, 255),
                                            shirt_dk=(70, 74, 46, 255), pants=(58, 60, 48, 255),
                                            sheen=True, hunch=0.65))),
    # --- zed_amalgamation ---
    ("mon_amalgamation_breather", 32, lambda s, m: breather(s, False, m)),       # 62.5 L
    ("mon_amalgamation_breather_hub", 32, lambda s, m: breather(s, True, m)),    # 62.5 L
    ("mon_amalgamation_spotter", 32, spotter),                                    # 37 L
    ("mon_amalgamation_corroder", 32, corroder),                                  # 37 L
    ("mon_amalgamation_jumper", 32, jumper),                                      # 90 L
    ("mon_amalgamation_zapper", 64, zapper),                                      # 120 L
    ("mon_amalgamation_soldier", 64, soldier),                                    # 200 L
    # --- zed_amphibian: all twelve DERIVE from the overlay's own
    # reptile-batch frog sprites (see FROG_DERIVE above) ---
    ("mon_frog_husk", 0, lambda s, m: derive_frog(m)),          # 80 L
    ("mon_frog_dad", 0, lambda s, m: derive_frog(m)),           # 200 L
    ("mon_toad_zombie", 0, lambda s, m: derive_frog(m)),        # 120 L
    ("mon_frog_shocker", 0, lambda s, m: derive_frog(m)),       # 120 L
    ("mon_toad_bloat", 0, lambda s, m: derive_frog(m)),         # 120 L
    ("mon_zombtreefrog", 0, lambda s, m: derive_frog(m)),       # 108.5 L
    ("mon_frog_shadow", 0, lambda s, m: derive_frog(m)),        # 108.5 L
    ("mon_toad_wart", 0, lambda s, m: derive_frog(m)),          # 300 L
    ("mon_toad_bone", 0, lambda s, m: derive_frog(m)),          # 240 L
    ("mon_frog_mummy", 0, lambda s, m: derive_frog(m)),         # 120 L
    ("mon_frog_smoker_hulk", 0, lambda s, m: derive_frog(m)),   # 200 L
    ("mon_gastro_bufo", 0, lambda s, m: derive_frog(m)),        # 200 L
]

DIR_BY_SIZE = {(32, 32): "pngs_normal_32x32", (64, 64): "pngs_large_64x64",
               (96, 96): "pngs_giant_96x96", (32, 48): "pngs_human_body_plus_32x48",
               (64, 96): "pngs_huge_64x96"}
BG_BY_SIZE = {(32, 32): "shadow_32x32_normal", (64, 64): "shadow_64x64_normal",
              (96, 96): "", (32, 48): "shadow_32x48_normal",
              (64, 96): "shadow_64x96_large"}
CREDITS = ("Drawn from the monster's in-game description for the CDDA Voxel\n"
           "coverage audit (2026-11-15). License: CC BY-SA 3.0, as the tileset.\n")
CREDITS_DERIVED = ("Derived from the base monster's UltiCa sprite (UltiCa "
                   "tileset, CC BY-SA 3.0) with the alteration its def "
                   "states applied by draw_ferals_zeds.py for the CDDA "
                   "Voxel coverage audit (2026-12-01). License: CC BY-SA "
                   "3.0, as the tileset.\n")

for mid, size, draw in JOBS:
    img = draw(size, mid)
    sheet = DIR_BY_SIZE[(img.width, img.height)]
    if mid in DERIVE or mid in FROG_DERIVE:
        # remove any stale copy of this sprite in another size dir
        for other in set(DIR_BY_SIZE.values()):
            stale = os.path.join(BASE, other, "monsters", mid)
            if other != sheet and os.path.isdir(stale):
                import shutil; shutil.rmtree(stale)
    folder = os.path.join(BASE, sheet, "monsters", mid)
    os.makedirs(folder, exist_ok=True)
    img.save(os.path.join(folder, mid + ".png"))
    with open(os.path.join(folder, mid + ".json"), "w") as f:
        json.dump([{"id": mid, "fg": mid, "bg": BG_BY_SIZE[(img.width, img.height)]}], f, indent=2)
        f.write("\n")
    with open(os.path.join(folder, "credits.txt"), "w") as f:
        if mid in FROG_DERIVE:
            f.write(CREDITS_DERIVED_FROG.format(base=FROG_DERIVE[mid]))
        elif mid in DERIVE:
            f.write(CREDITS_DERIVED)
        else:
            f.write(CREDITS)
    print("wrote", mid, img.size, sheet)

# shared credits for the derived sprites' size dir (UltiCa base art)
_hb_credits = os.path.join(BASE, "pngs_human_body_plus_32x48", "monsters", "credits.txt")
if not os.path.exists(_hb_credits):
    with open(_hb_credits, "w") as f:
        f.write(CREDITS_DERIVED)

# contact sheet: every sprite over a neutral backdrop, 8 per row
cols = 8
rows = (len(JOBS) + cols - 1) // cols
cell = 64
sheet = Image.new("RGBA", (cols * cell, rows * cell), (58, 62, 54, 255))
for i, (mid, size, _draw) in enumerate(JOBS):
    hits = _glob.glob(os.path.join(BASE, "pngs_*", "monsters", mid, mid + ".png"))
    im = Image.open(hits[0])
    if im.width != cell or im.height != cell:
        im = im.resize((cell, cell), Image.NEAREST)
    sheet.alpha_composite(im, ((i % cols) * cell, (i // cols) * cell))
sheet.save(os.path.join(BASE, "preview_ferals_zeds.png"))
print("wrote preview_ferals_zeds.png", sheet.size, "jobs:", len(JOBS))
