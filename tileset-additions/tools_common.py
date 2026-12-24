#!/usr/bin/env python3
"""Shared helpers for tools wielded-overlay drive (2026-12-24).

Templates derive from existing UltiCa conventions: 32x36 human-body
overlay canvas, item held in front of torso, skin grip blobs.
Deterministic PIL only. CC BY-SA, as the base tileset additions.
"""
import hashlib, json, os, random
from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE = os.path.join(ROOT, "fork-src/tilesets/gfx/UltimateCataclysm")
ADD = os.path.join(ROOT, "tileset-additions/UltimateCataclysm")
SKIN = (166, 112, 84, 255); SKIN_D = (110, 70, 50, 255)
OUTLINE = (24, 24, 28, 255)

_STEMS = None; _ENTRIES = None
def index():
    global _STEMS, _ENTRIES
    if _STEMS is not None: return _STEMS, _ENTRIES
    stems, entries = {}, {}
    for root in (BASE, ADD):
        for dp, _, fs in os.walk(root):
            for f in fs:
                if f.endswith(".png"):
                    stems.setdefault(f[:-4], os.path.join(dp, f))
                elif f.endswith(".json"):
                    try: data = json.load(open(os.path.join(dp, f)))
                    except Exception: continue
                    if isinstance(data, list):
                        for e in data:
                            if isinstance(e, dict) and isinstance(e.get("fg"), str):
                                ids = e.get("id")
                                if isinstance(ids, str): entries.setdefault(ids, e["fg"])
                                elif isinstance(ids, list):
                                    for i in ids:
                                        if isinstance(i, str): entries.setdefault(i, e["fg"])
    _STEMS, _ENTRIES = stems, entries
    return stems, entries

def sprite_img(name):
    stems, entries = index()
    if name in stems: return Image.open(stems[name]).convert("RGBA")
    fg = entries.get(name)
    if fg in stems: return Image.open(stems[fg]).convert("RGBA")
    return None

def entry_img(name):
    """Resolve a tile-entry id via its fg (player_male -> skin_brown_m)."""
    stems, entries = index()
    fg = entries.get(name)
    if fg in stems: return Image.open(stems[fg]).convert("RGBA")
    return sprite_img(name)

def blank(): return Image.new("RGBA", (32, 36), (0, 0, 0, 0))
def rng(sid): return random.Random(int(hashlib.md5(sid.encode()).hexdigest()[:8], 16))

COLORS = {
    "black": (45,45,52), "white": (225,228,232), "gray": (140,145,155),
    "dark_gray": (80,85,95), "light_gray": (190,195,205), "red": (180,50,45),
    "dark_red": (120,35,35), "light_red": (220,110,100), "green": (70,150,70),
    "dark_green": (45,95,50), "light_green": (140,210,120), "blue": (60,100,190),
    "dark_blue": (40,60,130), "light_blue": (130,180,230), "cyan": (70,190,200),
    "yellow": (225,190,60), "brown": (130,90,55), "dark_brown": (90,60,38),
    "orange": (220,130,45), "pink": (225,150,180), "purple": (140,80,180),
    "magenta": (200,70,170), "blue_white": (200,220,245),
    "light_cyan": (170,235,240), "brown_yellow": (180,150,80),
    "yellow_red": (230,160,60), "dark_gray_white": (170,175,185),
    "white_yellow": (245,240,200), "white_green": (220,245,220),
}
MATERIAL_COLORS = {
    "steel": (150,158,168), "iron": (120,125,135), "aluminum": (190,195,205),
    "copper": (180,105,65), "bronze": (165,120,70), "brass": (190,155,80),
    "gold": (220,180,70), "silver": (210,215,225), "wood": (150,110,65),
    "plastic": (90,130,190), "glass": (170,215,225), "leather": (120,80,50),
    "cotton": (210,205,190), "wool": (170,160,150), "kevlar": (90,95,70),
    "ceramic": (215,210,200), "stone": (140,140,145), "bone": (225,218,195),
    "rubber": (55,55,60), "paper": (230,225,210), "flesh": (190,120,110),
    "lead": (105,110,125), "tin": (180,185,195), "chitin": (110,90,60),
    "superalloy": (160,170,190), "diamond": (200,235,245),
    "paraffin_wax": (240,235,220), "clay": (175,130,100),
    "soil": (110,85,60), "sand": (220,200,150), "wax": (240,235,220),
}
def palette(rec):
    c = None
    sid = rec["sid"]
    if sid.startswith("id_"):
        for word in ("red","cyan","pink","black","green","blue","yellow","purple","orange","white"):
            if word in sid: c = COLORS[word]; break
    if c is None and (sid.startswith("fake_") or "_pseudo" in sid) and rec.get("color") == "red":
        c = (140,145,155)  # debug red is not the item's color
    if c is None:
        c = COLORS.get(rec.get("color") or "")
    if c is None:
        for m in rec.get("materials") or []:
            if m in MATERIAL_COLORS: c = MATERIAL_COLORS[m]; break
    if c is None:
        r = rng(rec["sid"]); c = r.choice(list(COLORS.values()))
    # slight per-item variation so family members are not identical
    r = rng(rec["sid"] + "pal")
    f = r.uniform(0.85, 1.12)
    c = tuple(max(0, min(255, int(v * f))) for v in c)
    dark = tuple(int(v * 0.55) for v in c)
    light = tuple(min(255, int(v + (255 - v) * 0.45)) for v in c)
    return c, dark, light

def tint(img, color, strength=1.0, neutral_only=False):
    img = img.copy(); px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 10: continue
            if neutral_only and max(r, g, b) - min(r, g, b) > 45: continue
            lum = (0.299*r + 0.587*g + 0.114*b) / 255.0
            if lum < 0.5:
                t = lum * 2; nr, ng, nb = [v * t for v in color]
            else:
                t = (lum - 0.5) * 2; nr, ng, nb = [v + (255 - v) * t * 0.85 for v in color]
            px[x, y] = (int(r + (nr-r)*strength), int(g + (ng-g)*strength),
                        int(b + (nb-b)*strength), a)
    return img

def hands(img, x0, x1, y):
    d = ImageDraw.Draw(img)
    for cx in {x0, x1}:
        d.rounded_rectangle([cx-2, y-2, cx+2, y+2], 2, fill=SKIN, outline=SKIN_D)
    return img

def place(img, target_h=15, cx=15, cy=18, max_w=24, grip=True, grip_frac=0.85):
    bb = img.getbbox()
    if not bb: return blank()
    im = img.crop(bb)
    s = target_h / im.height
    if im.width * s > max_w: s = max_w / im.width
    im = im.resize((max(1, round(im.width*s)), max(1, round(im.height*s))), Image.NEAREST)
    out = blank()
    x, y = round(cx - im.width/2), round(cy - im.height/2)
    out.alpha_composite(im, (max(0, x), max(0, y)))
    if grip: hands(out, x+1, x+im.width-2, y+round(im.height*grip_frac))
    return out

def ground_place(fg, vol=1000):
    im = sprite_img(fg)
    if im is None: return None
    h = 13 if vol <= 1000 else 15 if vol <= 2500 else 17
    return place(im, target_h=h, max_w=22)

def worn_bundle(sid):
    """Folded garment derived from the item's own worn overlay art."""
    im = entry_img(f"overlay_male_worn_{sid}")
    if im is None: return None
    bb = im.getbbox()
    if not bb: return None
    if bb[3]-bb[1] < 6 or bb[2]-bb[0] < 4: return None
    crop = im.crop(bb)
    # torso band reads as folded cloth; keep full silhouette if small
    if crop.height > 20:
        crop = crop.crop((0, crop.height//4, crop.width, crop.height//4 + 16))
    return place(crop, target_h=14, max_w=20, grip_frac=0.9)

# ---------- icon accents ----------
def icon(d, kind, cx, cy, color):
    c = color + (255,)
    if kind == "cross":
        d.rectangle([cx-1, cy-3, cx+1, cy+3], fill=c); d.rectangle([cx-3, cy-1, cx+3, cy+1], fill=c)
    elif kind == "bolt":
        d.polygon([(cx+1,cy-4),(cx-2,cy+1),(cx,cy+1),(cx-1,cy+4),(cx+2,cy-1),(cx,cy-1)], fill=c)
    elif kind == "flame":
        d.polygon([(cx,cy-4),(cx+2,cy),(cx+1,cy+3),(cx-1,cy+3),(cx-2,cy)], fill=c)
        d.point((cx,cy+1), fill=(255,240,170,255))
    elif kind == "drop":
        d.polygon([(cx,cy-4),(cx+2,cy+1),(cx+1,cy+3),(cx-1,cy+3),(cx-2,cy+1)], fill=c)
    elif kind == "gear":
        d.ellipse([cx-3,cy-3,cx+3,cy+3], outline=c, width=2); d.point((cx,cy), fill=c)
    elif kind == "eye":
        d.ellipse([cx-4,cy-2,cx+4,cy+2], outline=c); d.ellipse([cx-1,cy-1,cx+1,cy+1], fill=c)
    elif kind == "note":
        d.ellipse([cx-3,cy+1,cx,cy+4], fill=c); d.line([cx,cy+2,cx,cy-4], fill=c, width=2)
        d.line([cx,cy-4,cx+3,cy-3], fill=c, width=2)
    elif kind == "star":
        for dx,dy in [(0,-3),(0,3),(-3,0),(3,0),(-2,-2),(2,-2),(-2,2),(2,2)]:
            d.point((cx+dx,cy+dy), fill=c)
        d.point((cx,cy), fill=c)
    elif kind == "rad":
        d.ellipse([cx-1,cy-1,cx+1,cy+1], fill=c)
        for dx,dy in [(-3,-2),(3,-2),(0,3)]:
            d.line([cx,cy,cx+dx,cy+dy], fill=c, width=2)
    elif kind == "skull":
        d.ellipse([cx-3,cy-3,cx+3,cy+2], fill=c)
        d.point((cx-1,cy-1), fill=OUTLINE); d.point((cx+1,cy-1), fill=OUTLINE)
    elif kind == "wrench":
        d.line([cx-3,cy+3,cx+2,cy-2], fill=c, width=2)
        d.ellipse([cx,cx-4,cx+4,cy] if False else [cx,cy-4,cx+4,cy], outline=c, width=2)

def icon_for(rec):
    s = (rec["sid"] + " " + (rec.get("name") or "")).lower()
    for keys, kind in [
        (("medic","bandage","first aid","syringe","anesthetic","surgery","scalpel","health"), "cross"),
        (("lighter","flare","fire","flame","match","candle","torch","burn","welder","welding","cooker","stove"), "flame"),
        (("electric","battery","charger","ups","generator","solar","power","cable","wire"), "bolt"),
        (("water","liquid","oil","fuel","gas","chemical","acid","filter","purifier","bottle","canister"), "drop"),
        (("radio","camera","scope","binocular","lens","glasses","goggle","vision","sensor","detector"), "eye"),
        (("music","guitar","harp","flute","drum","violin","bagpipe","whistle","radio"), "note"),
        (("radioactive","radiation","nuclear","atomic","rtg","betavoltaic","plutonium"), "rad"),
        (("trap","poison","toxic","skull","death"), "skull"),
        (("repair","tool","wrench","mechanic","maintenance","kit"), "gear"),
    ]:
        if any(k in s for k in keys): return kind
    return None

# ---------- family templates ----------
def _box(d, x0,y0,x1,y1,c,dark,light):
    d.rounded_rectangle([x0,y0,x1,y1], 2, fill=c+(255,), outline=OUTLINE)
    d.line([x0+1,y0+2,x1-1,y0+2], fill=light+(255,))
    d.line([x0+1,y1-2,x1-1,y1-2], fill=dark+(255,))

def t_kit(rec):
    c,dark,light = palette(rec)
    g = sum(c)//3; c = tuple(int(v*0.62+g*0.38) for v in c)
    dark = tuple(int(v*0.55) for v in c); light = tuple(min(255,int(v+(255-v)*0.45)) for v in c)
    img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    _box(d,8,13,23,24,c,dark,light)
    d.rectangle([13,11,18,14], outline=dark+(255,), width=2)  # handle
    d.line([8,18,23,18], fill=dark+(255,))
    d.rectangle([14,17,17,20], fill=light+(255,), outline=OUTLINE)  # latch
    ic=icon_for(rec)
    if ic: icon(d,ic,15,21,(245,245,245))
    hands(img,9,22,23); return img

def t_device(rec, screen=True):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    _box(d,9,11,22,25,c,dark,light)
    if screen:
        d.rectangle([11,13,20,19], fill=(35,60,70,255), outline=OUTLINE)
        d.line([12,17,14,15], fill=(120,230,200,255)); d.line([14,15,16,16], fill=(120,230,200,255))
        d.line([16,16,19,14], fill=(120,230,200,255))
    for i in range(3):
        d.ellipse([11+i*4,21,13+i*4,23], fill=light+(255,), outline=OUTLINE)
    if "radio" in rec["sid"] or "antenna" in rec["sid"] or "phone" in rec["sid"]:
        d.line([20,11,25,4], fill=dark+(255,), width=2); d.point((25,4), fill=(230,60,60,255))
    hands(img,10,21,24); return img

def t_bottle(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.rounded_rectangle([12,13,19,25], 3, fill=c+(255,), outline=OUTLINE)
    d.rectangle([14,9,17,13], fill=dark+(255,), outline=OUTLINE)
    d.rectangle([14,7,17,9], fill=light+(255,), outline=OUTLINE)
    d.rectangle([13,17,18,21], fill=(240,240,235,255))
    ic=icon_for(rec)
    if ic: icon(d,ic,15,19,dark)
    d.line([13,14,13,23], fill=light+(255,))
    hands(img,12,19,24); return img

def t_canister(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.rounded_rectangle([11,12,20,25], 3, fill=c+(255,), outline=OUTLINE)
    d.rectangle([13,9,18,12], fill=(95,100,110,255), outline=OUTLINE)
    d.ellipse([14,7,17,10], outline=dark+(255,), width=2)
    d.line([11,17,20,17], fill=dark+(255,)); d.line([11,21,20,21], fill=light+(255,))
    ic=icon_for(rec)
    if ic: icon(d,ic,15,19,(245,245,245))
    hands(img,11,20,24); return img

def t_book(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.polygon([(10,11),(21,13),(21,25),(10,23)], fill=c+(255,), outline=OUTLINE)
    d.polygon([(21,13),(23,12),(23,24),(21,25)], fill=light+(255,), outline=OUTLINE)
    d.rectangle([12,14,19,17], fill=(240,238,230,255))
    for i in range(3): d.line([12,19+i*2,19,20+i*2], fill=dark+(255,))
    hands(img,11,21,24); return img

def t_card(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.rounded_rectangle([8,14,23,22], 2, fill=c+(255,), outline=OUTLINE)
    d.rectangle([8,16,23,18], fill=dark+(255,))
    d.rectangle([10,19,14,21], fill=(235,220,150,255), outline=OUTLINE)
    hands(img,10,21,22); return img

def t_garment(rec):
    im = worn_bundle(rec["sid"])
    if im is not None: return im
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    for i,(y0,y1) in enumerate([(13,18),(17,22),(21,26)]):
        cc=[c,light,dark][i]
        d.rounded_rectangle([9+i,y0,22-i,y1],2,fill=cc+(255,),outline=OUTLINE)
    d.line([11,15,20,15], fill=dark+(255,))
    hands(img,10,21,25); return img

def t_mask(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.ellipse([9,10,22,24], fill=c+(255,), outline=OUTLINE)
    d.ellipse([11,14,14,17], fill=(30,35,45,255)); d.ellipse([17,14,20,17], fill=(30,35,45,255))
    d.polygon([(13,19),(18,19),(16,24),(14,24)], fill=dark+(255,), outline=OUTLINE)
    d.line([9,13,6,11], fill=dark+(255,), width=2); d.line([22,13,25,11], fill=dark+(255,), width=2)
    hands(img,11,20,24); return img

def t_glasses(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    on = rec["sid"].endswith("_on") or "on" in rec["sid"].split("_")[-1:]
    d.rounded_rectangle([7,14,24,20],3,fill=dark+(255,),outline=OUTLINE)
    d.rectangle([9,15,14,19], fill=(60,200,120,255) if on else (45,70,80,255))
    d.rectangle([17,15,22,19], fill=(60,200,120,255) if on else (45,70,80,255))
    d.line([7,15,4,13], fill=dark+(255,),width=2); d.line([24,15,27,13], fill=dark+(255,),width=2)
    hands(img,10,21,21); return img

def t_lamp(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    on = "_on" in rec["sid"] or "lit" in rec["sid"]
    d.polygon([(12,12),(19,12),(21,20),(10,20)], fill=c+(255,), outline=OUTLINE)
    d.rectangle([13,20,18,25], fill=dark+(255,), outline=OUTLINE)
    d.ellipse([13,14,18,19], fill=(255,240,170,255) if on else (200,205,210,255), outline=OUTLINE)
    if on:
        for x,y in [(8,12),(23,12),(15,8)]: d.point((x,y), fill=(255,220,120,255))
    hands(img,12,19,24); return img

def t_blade(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.polygon([(14,20),(24,8),(27,10),(18,22)], fill=(205,212,220,255), outline=OUTLINE)
    d.line([16,20,25,10], fill=(245,248,252,255))
    d.line([14,21,9,26], fill=(110,75,45,255), width=3)
    hands(img,11,11,24); return img

def t_long(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    d.line([8,28,24,7], fill=c+(255,), width=3)
    d.line([8,28,24,7], fill=dark+(255,), width=1)
    # head variant by hash: hook / fork / knob / blade
    v=r.randrange(4)
    if v==0: d.arc([20,3,29,12],0,270,fill=light+(255,),width=2)
    elif v==1:
        d.line([24,7,21,3],fill=light+(255,),width=2); d.line([24,7,27,3],fill=light+(255,),width=2)
    elif v==2: d.ellipse([21,4,27,10],fill=light+(255,),outline=OUTLINE)
    else: d.polygon([(23,8),(29,4),(28,10)],fill=(205,212,220,255),outline=OUTLINE)
    hands(img,11,18,23); return img

def t_handtool(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    d.line([10,26,20,14], fill=(120,85,50,255), width=4)  # handle
    v=r.randrange(4)
    if v==0: d.ellipse([17,8,25,16], outline=(190,196,205,255), width=3)  # wrench jaw
    elif v==1: d.rectangle([16,9,26,14], fill=(170,176,186,255), outline=OUTLINE)  # hammer head
    elif v==2: d.polygon([(19,14),(28,10),(28,16),(20,17)], fill=(205,212,220,255), outline=OUTLINE)
    else:
        d.line([20,14,26,9], fill=(190,196,205,255), width=3)
        d.line([20,14,25,17], fill=(190,196,205,255), width=3)
    ic=icon_for(rec)
    hands(img,11,14,23); return img

def t_saw_drill(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    _box(d,8,14,20,21,c,dark,light)
    d.polygon([(20,15),(29,17),(20,19)], fill=(195,200,208,255), outline=OUTLINE)
    for x in range(21,28,2): d.point((x,19), fill=OUTLINE)
    d.rectangle([10,21,13,26], fill=dark+(255,), outline=OUTLINE)
    hands(img,11,17,24); return img

def t_machine(rec):
    c,dark,light = palette(rec)
    g = sum(c)//3; c = tuple(int(v*0.62+g*0.38) for v in c)
    dark = tuple(int(v*0.55) for v in c); light = tuple(min(255,int(v+(255-v)*0.45)) for v in c)
    img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    _box(d,7,12,24,26,c,dark,light)
    d.rectangle([9,14,15,19], fill=(40,55,65,255), outline=OUTLINE)
    d.line([10,17,14,15], fill=(120,230,200,255))
    for i in range(3): d.line([17,15+i*3,22,15+i*3], fill=dark+(255,))
    d.ellipse([18,21,22,25], outline=light+(255,), width=2)
    d.line([20,12,20,8], fill=dark+(255,), width=2); d.point((20,7), fill=(230,60,60,255))
    hands(img,9,22,25); return img

def t_bot(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    d.rounded_rectangle([10,10,21,22],3,fill=c+(255,),outline=OUTLINE)
    d.ellipse([12,13,14,15],fill=(255,70,60,255)); d.ellipse([17,13,19,15],fill=(255,70,60,255))
    d.line([15,10,15,6],fill=dark+(255,),width=2); d.point((15,5),fill=(255,220,80,255))
    d.line([10,16,6,20],fill=dark+(255,),width=2); d.line([21,16,25,20],fill=dark+(255,),width=2)
    d.rectangle([12,22,19,25],fill=dark+(255,),outline=OUTLINE)
    for x in (12,15,18): d.ellipse([x,25,x+2,27],fill=(40,40,45,255))
    hands(img,10,21,24); return img

def t_barrel(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.rounded_rectangle([10,9,21,26],3,fill=c+(255,),outline=OUTLINE)
    d.ellipse([10,8,21,12],fill=light+(255,),outline=OUTLINE)
    for y in (15,20): d.line([10,y,21,y],fill=dark+(255,),width=2)
    ic=icon_for(rec)
    if ic: icon(d,ic,15,17,(245,245,245))
    hands(img,10,21,24); return img

def t_anvil(rec):
    c,dark,light = palette(rec)
    if max(c)-min(c) > 80 and not ({"bronze","copper","gold"} & set(rec.get("materials") or [])):
        c, dark, light = (105,112,125), (60,65,75), (190,198,210)
    img=blank(); d=ImageDraw.Draw(img)
    d.polygon([(6,15),(20,13),(26,16),(20,18),(18,18),(18,22),(13,22),(13,18),(8,18)],fill=c+(255,),outline=OUTLINE)
    d.rectangle([10,22,21,25],fill=(90,62,38,255),outline=OUTLINE)
    d.line([8,15,22,14],fill=(200,208,220,255))
    hands(img,11,20,24); return img

def t_trap(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.ellipse([7,15,24,25],outline=(170,176,186,255),width=3)
    for x in range(9,23,3):
        d.polygon([(x,16),(x+1,12),(x+2,16)],fill=(205,212,220,255),outline=OUTLINE)
    d.line([15,20,15,25],fill=dark+(255,),width=2)
    hands(img,10,21,25); return img

def t_key(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.ellipse([9,11,16,18],outline=(220,190,90,255),width=3)
    d.line([14,16,24,24],fill=(220,190,90,255),width=3)
    d.line([21,21,24,19],fill=(220,190,90,255),width=2)
    d.line([23,23,26,21],fill=(220,190,90,255),width=2)
    hands(img,12,12,20); return img

def t_bag(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.rounded_rectangle([9,13,22,26],4,fill=c+(255,),outline=OUTLINE)
    d.arc([11,8,20,16],180,360,fill=dark+(255,),width=2)
    d.rectangle([12,18,19,23],fill=dark+(255,),outline=OUTLINE)
    d.line([9,17,22,17],fill=light+(255,))
    hands(img,10,21,25); return img

def t_instrument(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.ellipse([8,16,19,27],fill=c+(255,),outline=OUTLINE)
    d.ellipse([12,19,16,23],fill=(40,30,25,255))
    d.line([16,18,26,8],fill=(110,75,45,255),width=3)
    d.line([12,24,25,9],fill=(230,230,230,255))
    hands(img,11,20,22); return img

def t_wheel(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.ellipse([8,10,24,26],outline=(45,45,52,255),width=4)
    d.ellipse([13,15,19,21],fill=light+(255,),outline=OUTLINE)
    for a in [(15,11),(9,18),(21,18),(15,25)]:
        d.line([15,18,a[0],a[1]],fill=dark+(255,),width=2)
    hands(img,10,21,25); return img

def t_bucket(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.polygon([(10,13),(21,13),(20,26),(11,26)],fill=c+(255,),outline=OUTLINE)
    d.ellipse([10,11,21,15],fill=light+(255,),outline=OUTLINE)
    d.arc([10,7,21,15],180,360,fill=dark+(255,),width=2)
    hands(img,11,20,25); return img

def t_flat(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img)
    d.polygon([(8,14),(23,12),(24,23),(9,25)],fill=c+(255,),outline=OUTLINE)
    d.polygon([(11,16),(20,15),(20,21),(11,22)],fill=light+(255,))
    ic=icon_for(rec)
    if ic: icon(d,ic,15,18,dark)
    hands(img,10,21,24); return img

def t_small(rec):
    c,dark,light = palette(rec); img=blank(); d=ImageDraw.Draw(img); r=rng(rec["sid"])
    v=r.randrange(3)
    if v==0: d.ellipse([11,13,20,22],fill=c+(255,),outline=OUTLINE)
    elif v==1: d.rounded_rectangle([11,13,20,22],2,fill=c+(255,),outline=OUTLINE)
    else: d.polygon([(15,11),(21,18),(18,24),(12,24),(9,18)],fill=c+(255,),outline=OUTLINE)
    d.ellipse([13,15,16,18],fill=light+(255,))
    ic=icon_for(rec)
    if ic: icon(d,ic,15,18,(245,245,245))
    hands(img,12,19,23); return img

def t_medical(rec):
    img=t_kit(rec); d=ImageDraw.Draw(img)
    d.rectangle([11,14,20,17],fill=(245,245,245,255))
    icon(d,"cross",15,15,(220,50,50)); return img

TEMPLATES = {
    "kit": t_kit, "device": t_device, "bottle": t_bottle, "canister": t_canister,
    "book": t_book, "card": t_card, "garment": t_garment, "mask": t_mask,
    "glasses": t_glasses, "lamp": t_lamp, "blade": t_blade, "long": t_long,
    "handtool": t_handtool, "saw_drill": t_saw_drill, "machine": t_machine,
    "bot": t_bot, "barrel": t_barrel, "anvil": t_anvil, "trap": t_trap,
    "key": t_key, "bag": t_bag, "instrument": t_instrument, "wheel": t_wheel,
    "bucket": t_bucket, "flat": t_flat, "small": t_small, "medical": t_medical,
}

def render(rec):
    mech = rec["mechanism"]
    if mech == "filtered":
        im = ground_place(rec["ground"], rec.get("vol") or 1000)
        if im is not None: return im
    if mech == "garment_worn":
        im = worn_bundle(rec["sid"])
        if im is not None: return im
    img = TEMPLATES[rec["family"]](rec)
    if mech == "degenerate":
        bb = img.getbbox()
        if bb:
            crop = img.crop(bb)
            crop = crop.resize((max(1,round(crop.width*0.88)), max(1,round(crop.height*0.88))), Image.NEAREST)
            out = blank()
            out.alpha_composite(crop, (round((32-crop.width)/2), round(8+(28-crop.height)/2)))
            return out
    return img

def write_batch(records, out_dir, sheet_dir, batch):
    os.makedirs(out_dir, exist_ok=True); os.makedirs(sheet_dir, exist_ok=True)
    entries = []
    for rec in records:
        img = render(rec)
        assert img.size == (32, 36) and img.getbbox(), rec["sid"]
        img.save(os.path.join(out_dir, f"{rec['sid']}_wielded.png"))
        for g in ("male", "female"):
            entries.append({"id": f"overlay_{g}_wielded_{rec['sid']}",
                            "fg": f"{rec['sid']}_wielded"})
    entries.sort(key=lambda e: e["id"])
    with open(os.path.join(out_dir, f"tools_{batch}.json"), "w") as fh:
        json.dump(entries, fh, indent=1); fh.write("\n")
    # preview sheets: clothed figure + overlay, 6 cols x 8 rows, x3
    body = sprite_img("skin_brown_m")
    jeans = sprite_img("jeans_m"); shirt = sprite_img("tshirt_m") or entry_img("overlay_male_worn_tshirt")
    per = 48
    for si in range((len(records) + per - 1) // per):
        chunk = records[si*per:(si+1)*per]
        sheet = Image.new("RGBA", (6*128, 8*168), (38,40,48,255))
        d = ImageDraw.Draw(sheet)
        for i, rec in enumerate(chunk):
            x, y = (i % 6) * 128, (i // 6) * 168
            fig = Image.new("RGBA", (32, 48), (0,0,0,0))
            if body is not None: fig.alpha_composite(body, (0, 0))
            for layer in (jeans, shirt):
                if layer is not None: fig.alpha_composite(layer, (0, 8))
            fig.alpha_composite(render(rec), (0, 8))
            fig = fig.resize((96, 144), Image.NEAREST)
            sheet.alpha_composite(fig, (x+16, y+2))
            d.text((x+4, y+148), rec["sid"][:26], fill=(230,230,230,255))
            d.text((x+4, y+157), f"{rec['mechanism']}/{rec['family']}"[:24], fill=(160,200,160,255))
        sheet.save(os.path.join(sheet_dir, f"preview_tools_{batch}_{si+1}.png"))
    print(f"{batch}: {len(records)} sprites, {len(entries)} entries")
