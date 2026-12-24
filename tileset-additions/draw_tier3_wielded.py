#!/usr/bin/env python3
"""Tier-3 wielded art: 47 guns + 52 weapons with no CDDA-resolution overlay.
Derivation: closest existing wielded overlay by class, palette-remapped
(luminance preserved) / profile-tweaked; explosives derive from their own
ground sprite placed in the hands. Deterministic PIL only.
Canvas 32x36, item held in front of torso (hands ~x10-22,y14-22)."""
import json, os
from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE = os.path.join(ROOT, "fork-src/tilesets/gfx/UltimateCataclysm")
W = os.path.join(BASE, "pngs_human_body_32x36/overlay/wielded")
OUT = os.path.join(ROOT, "tileset-additions/UltimateCataclysm/pngs_human_body_32x36/overlay/wielded/tier3_wielded")
IDX = {}
for _dp, _, _fs in os.walk(BASE):
    for _f in _fs:
        if _f.endswith(".png"):
            IDX.setdefault(_f[:-4], os.path.relpath(os.path.join(_dp, _f), ROOT))
SKIN = (166, 112, 84, 255); SKIN_D = (110, 70, 50, 255)

def gun(n): return Image.open(f"{W}/aunt_su_guns/overlay_wielded_{n}.png").convert("RGBA")
def wield(p): return Image.open(f"{W}/{p}.png").convert("RGBA")
def ground(fg): return Image.open(os.path.join(ROOT, IDX[fg])).convert("RGBA")

def tint(img, color, strength=1.0, neutral_only=False):
    """Palette-remap toward color, preserving luminance/shading/outlines."""
    img = img.copy(); px = img.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            if a < 10: continue
            if neutral_only and max(r, g, b) - min(r, g, b) > 45: continue
            lum = (0.299*r + 0.587*g + 0.114*b) / 255.0
            # dark -> color -> pale ramp by luminance
            if lum < 0.5:
                t = lum * 2; nr, ng, nb = [c * t for c in color]
            else:
                t = (lum - 0.5) * 2; nr, ng, nb = [c + (255 - c) * t * 0.85 for c in color]
            px[x, y] = (int(r + (nr-r)*strength), int(g + (ng-g)*strength),
                        int(b + (nb-b)*strength), a)
    return img

def scale_crop(img, fx=1.0, fy=1.0, anchor="left"):
    bb = img.getbbox(); crop = img.crop(bb)
    nw, nh = max(1, round(crop.width*fx)), max(1, round(crop.height*fy))
    crop = crop.resize((nw, nh), Image.NEAREST)
    out = Image.new("RGBA", (32, 36), (0, 0, 0, 0))
    x = bb[0] if anchor == "left" else bb[0] + (crop.width - nw)//2 if False else round((bb[0]+bb[2])/2 - nw/2)
    y = round((bb[1]+bb[3])/2 - nh/2)
    out.alpha_composite(crop, (max(0, min(32-nw, x)), max(0, min(36-nh, y))))
    return out

def double_barrel(img, x0=17, dy=2):
    """Second parallel barrel: copy right portion shifted down, darkened."""
    out = img.copy(); part = img.crop((x0, 0, 32, 36))
    part = tint(part, (60, 60, 66), 0.55)
    out.alpha_composite(part, (x0, dy)); return out

def accents(img, pts, color):
    d = ImageDraw.Draw(img)
    for (x, y) in pts: d.point((x, y), fill=color + (255,))
    return img

def spark(img, x, y, color):
    return accents(img, [(x, y), (x-1, y), (x+1, y), (x, y-1), (x, y+1)], color)

def flame(img, x, y):
    d = ImageDraw.Draw(img)
    for dx, dy, c in [(0,0,(255,240,160)),(0,-1,(255,180,40)),(-1,0,(255,120,20)),
                      (1,0,(255,120,20)),(0,-2,(255,90,10)),(-1,-1,(255,160,30)),(1,-1,(255,160,30))]:
        d.point((x+dx, y+dy), fill=c+(255,))
    return img

def hands(img, x0, x1, y):
    """Skin grip blobs at item's lower sides (ground-sprite derivations)."""
    d = ImageDraw.Draw(img)
    for cx in (x0, x1):
        d.rounded_rectangle([cx-2, y-2, cx+2, y+2], 2, fill=SKIN, outline=SKIN_D)
    return img

def place_ground(fg, target_h, cx=15, cy=18, max_w=24, tintc=None, grip=True, grip_frac=0.85):
    im = ground(fg); im = im.crop(im.getbbox())
    s = target_h / im.height
    if im.width * s > max_w: s = max_w / im.width
    im = im.resize((max(1, round(im.width*s)), max(1, round(im.height*s))), Image.NEAREST)
    if tintc: im = tint(im, tintc[0], tintc[1])
    out = Image.new("RGBA", (32, 36), (0, 0, 0, 0))
    x, y = round(cx - im.width/2), round(cy - im.height/2)
    out.alpha_composite(im, (x, y))
    if grip: hands(out, x+1, x+im.width-2, y+round(im.height*grip_frac))
    return out

def blank(): return Image.new("RGBA", (32, 36), (0, 0, 0, 0))

# ---------- custom-drawn derivations (no close template) ----------
def draw_block(color, label, armed=False, dark=False):
    img = blank(); d = ImageDraw.Draw(img)
    d.rounded_rectangle([10, 14, 22, 22], 1, fill=color+(255,), outline=(20,20,20,255))
    d.rectangle([12, 16, 20, 19], fill=label+(255,))
    for i in range(2): d.line([13, 17+i, 19-(i*2), 17+i], fill=(60,60,60,255))
    d.line([13, 14, 13, 11], fill=(180,40,40,255)); d.line([19, 14, 19, 11], fill=(40,40,180,255))
    d.rectangle([14, 10, 18, 13], fill=(50,50,55,255), outline=(15,15,15,255))
    if armed: spark(img, 16, 11, (255, 60, 60))
    hands(img, 10, 22, 21); return img

def draw_canister(color, gas=None):
    img = blank(); d = ImageDraw.Draw(img)
    d.rounded_rectangle([12, 11, 20, 24], 2, fill=color+(255,), outline=(18,18,18,255))
    d.rectangle([14, 8, 18, 11], fill=(90,90,95,255), outline=(18,18,18,255))
    d.line([13, 16, 19, 16], fill=(200,200,200,255)); d.line([13, 20, 19, 20], fill=(200,200,200,255))
    if gas:
        for (x, y) in [(11,7),(16,5),(21,7),(13,4),(19,4)]: accents(img, [(x,y),(x+1,y)], gas)
    hands(img, 12, 20, 23); return img

def draw_orb():
    img = blank(); d = ImageDraw.Draw(img)
    d.ellipse([10, 12, 22, 24], fill=(120,40,140,255), outline=(30,10,40,255))
    d.ellipse([12, 14, 17, 19], fill=(190,90,220,255))
    for p in [(20,14),(21,19),(17,22),(11,20)]: spark(img, *p, (255,120,120))
    hands(img, 10, 22, 23); return img

def draw_crutches(wood=False):
    img = blank(); d = ImageDraw.Draw(img)
    c = (140, 100, 60, 255) if wood else (150, 155, 165, 255)
    cd = (90, 62, 36, 255) if wood else (80, 85, 95, 255)
    for x in (7, 24):
        d.line([x-2, 5, x+2, 5], fill=cd, width=2)          # underarm pad
        d.line([x-2, 6, x, 14], fill=c); d.line([x+2, 6, x, 14], fill=c)
        d.line([x-2, 13, x+2, 13], fill=cd, width=2)        # hand grip
        d.line([x, 14, x, 34], fill=c, width=2)
        d.point((x, 34), fill=(30,30,30,255))
    return img

def draw_cleaver():
    img = blank(); d = ImageDraw.Draw(img)
    d.polygon([(15,19),(22,12),(25,15),(18,21)], fill=(205,210,215,255), outline=(40,40,45,255))
    d.line([17,19,23,14], fill=(240,245,250,255))
    d.line([14,20,10,24], fill=(110,75,45,255), width=2)
    hands(img, 11, 11, 23); return img

def draw_dart():
    img = blank(); d = ImageDraw.Draw(img)
    d.line([9, 24, 24, 11], fill=(150,110,70,255), width=2)
    d.polygon([(24,11),(28,8),(25,14)], fill=(190,195,200,255), outline=(50,50,55,255))
    d.ellipse([17,13,21,17], fill=(90,90,100,255), outline=(40,40,45,255))  # lead weight
    for dx in range(3): d.line([9+dx, 24-dx, 6+dx, 21-dx], fill=(200,60,60,255))
    hands(img, 12, 12, 22); return img

def draw_rock_candy(lit=False):
    img = blank(); d = ImageDraw.Draw(img)
    d.polygon([(16,11),(20,15),(19,22),(13,22),(12,15)], fill=(90,160,80,255), outline=(40,80,35,255))
    d.polygon([(16,13),(18,16),(14,16)], fill=(140,200,120,255))
    if lit: flame(img, 16, 10); accents(img, [(13,5),(19,4),(16,2)], (180,180,180))
    hands(img, 13, 19, 21); return img

def draw_slingshot():
    img = blank(); d = ImageDraw.Draw(img)
    d.line([15,26,15,17], fill=(130,90,55,255), width=3)
    d.line([15,18,9,9], fill=(130,90,55,255), width=2)
    d.line([15,18,21,9], fill=(130,90,55,255), width=2)
    d.line([9,9,15,13], fill=(190,60,50,255)); d.line([21,9,15,13], fill=(190,60,50,255))
    d.ellipse([14,13,17,16], fill=(90,70,55,255), outline=(50,38,28,255))
    hands(img, 15, 15, 24); return img

def draw_frond():
    img = scale_crop(wield("quarterstaff/overlay_male_wielded_q_staff"), 0.75, 0.8, "center")
    img = tint(img, (70, 140, 60), 0.8)
    d = ImageDraw.Draw(img)
    for i in range(6):  # leaflets along the diagonal stem
        x, y = 12+i*3, 20-i*2
        d.line([x, y, x-2, y-4], fill=(90,180,80,255)); d.line([x, y, x+3, y-3], fill=(200,70,70,255))
    spark(img, 28, 7, (120, 230, 255)); spark(img, 24, 10, (120, 230, 255))
    return img

# ---------- item table ----------
FLESH=(165,55,55); ACID=(70,180,60); STEEL=(150,158,168); DARK=(55,58,64)
OLIVE=(95,105,60); TAN=(170,150,105)
def build():
    R = {}
    # GUNS
    R['1911_22'] = scale_crop(tint(gun('m1911'), STEEL, .5, True), .92, .95)
    R['LIXA_spit_light'] = spark(tint(gun('plasma_gun'), (220,60,60), .85), 28, 14, (255,200,200))
    R['LIXA_vector_volley'] = accents(tint(gun('plasma_rifle'), (200,50,90), .8),
        [(26,12),(28,14),(26,16),(29,11)], (80,230,255))
    R['M6_shotgun'] = tint(gun('combination_gun'), (150,70,50), .35, True)
    R['acid_sniper'] = accents(tint(gun('laser_rifle'), ACID, .8), [(27,15),(28,17),(27,19)], (140,255,90))
    R['acid_spit'] = accents(tint(gun('plasma_gun'), ACID, .85), [(27,15),(28,17)], (140,255,90))
    R['acid_spray'] = accents(tint(gun('plasma_rifle'), ACID, .8),
        [(25,11),(27,13),(26,16),(28,18)], (140,255,90))
    at = scale_crop(tint(wield('quarterstaff/overlay_male_wielded_q_staff'), (150,105,60), .6), .8, .85, 'center')
    d = ImageDraw.Draw(at); d.line([8,17,27,8], fill=(210,215,220,255)); d.line([8,18,26,10], fill=(120,85,50,255))
    R['atlatl'] = at
    R['ballista'] = scale_crop(tint(wield('crossbows/overlay_wielded_huge_crossbow'), (140,100,60), .55), 1.12, 1.15, 'center')
    R['barb_launcher'] = accents(tint(gun('plasma_gun'), FLESH, .9), [(27,14),(28,14),(29,14),(28,13)], (240,230,210))
    R['bio_emp_gun'] = spark(tint(gun('emp_gun'), (60,200,220), .8), 25, 14, (180,250,255))
    R['brogyaga'] = scale_crop(tint(gun('trex_gun'), DARK, .5, True), 1.0, 1.0)
    R['browning_a5'] = gun('remington_870_var_browning_a5')
    R['combination_gun_shotgun'] = tint(gun('combination_gun'), (160,80,55), .3, True)
    R['dp_12'] = double_barrel(tint(gun('ksg'), DARK, .45, True), 16, 2)
    R['emp_frond'] = draw_frond()
    rk = blank(); rk.alpha_composite(tint(wield('rock/rock_mf'), (150,100,85), .45), (2,-4)); R['feral_human_thrown_rock'] = rk
    R['firework_cannon'] = accents(tint(gun('mgl'), (190,50,50), .6),
        [(25,10),(27,12),(24,13),(28,9)], (255,210,60))
    gat = scale_crop(tint(gun('laser_rifle'), (70,110,200), .75), 1.12, 1.1)
    gat = double_barrel(gat, 19, -2); gat = double_barrel(gat, 19, 2)
    R['gatling_mech_laser'] = spark(gat, 29, 14, (160,210,255))
    R['gene_sting_gun'] = accents(tint(gun('plasma_gun'), (175,70,80), .9), [(27,14),(28,14),(29,13)], (245,240,220))
    R['glock_34'] = scale_crop(gun('glock_19'), 1.28, 1.0)
    R['glock_44'] = tint(gun('glock_19'), (120,128,140), .45, True)
    R['greatbow_meteor'] = accents(tint(wield('bows/compound_greatbow_mf'), (45,38,34), .75),
        [(23,4),(24,15),(23,26)], (230,200,80))
    gc = tint(wield('crossbows/overlay_wielded_crossbow'), (165,80,60), .45)
    d = ImageDraw.Draw(gc); d.line([10,20,25,20], fill=(45,45,50,255), width=2)
    R['gun_crossbow'] = gc
    R['ithaca37'] = tint(gun('mossberg_500'), (150,110,70), .3, True)
    R['ksg25_aux_shotgun'] = tint(gun('ksg-25'), (165,80,60), .35, True)
    R['m203'] = tint(gun('m320'), DARK, .85)
    R['m26_mass'] = scale_crop(tint(gun('mossberg_500'), (225,228,232), .7), .68, .85)
    R['m26_mass_standalone'] = scale_crop(tint(gun('mossberg_500'), STEEL, .45, True), .72, .9)
    R['m320_mod'] = tint(gun('m320'), (70,72,78), .85)
    R['marlin60'] = tint(gun('ruger_1022'), (145,100,62), .35, True)
    R['masterkey'] = scale_crop(tint(gun('mossberg_500'), (160,85,60), .35, True), .66, .85)
    R['migo_bio_gun'] = accents(tint(gun('plasma_rifle'), FLESH, .9), [(24,13),(25,15)], (255,170,190))
    R['mut_longpull'] = tint(wield('bows/longbow_mf'), (200,60,200), .8)
    mq = tint(gun('plasma_gun'), (185,60,160), .9)
    d = ImageDraw.Draw(mq)
    for i in range(4): d.point((24+i*2, 10-i%2), fill=(245,240,230,255)); d.point((25+i*2, 9-i%2), fill=(245,240,230,255))
    R['mut_quills'] = mq
    nh = tint(gun('plasma_gun'), (170,45,45), .9)
    d = ImageDraw.Draw(nh)
    for i in range(3): d.line([26, 12+i*3, 30, 11+i*3], fill=(240,235,220,255))
    R['nether_huntsman_arm'] = nh
    base320 = scale_crop(tint(gun('m320'), STEEL, .8), .85, .8)
    arr = blank()
    for dy in (-3, 3): arr.alpha_composite(base320, (0, dy))
    R['pseudo_m203'] = arr
    rec = tint(gun('laser_rifle'), (70,110,200), .7)
    d = ImageDraw.Draw(rec); d.rectangle([14,10,19,12], fill=(40,60,110,255), outline=(15,20,40,255))
    R['recon_mech_laser'] = rec
    R['remington_1100'] = gun('remington_870_var_remington_1100')
    R['rm121aux'] = scale_crop(tint(gun('USAS_12'), DARK, .55, True), .88, .95)
    R['rough_rider_pistol'] = tint(gun('colt_saa'), STEEL, .5, True)
    R['rough_rider_pistol_9'] = scale_crop(tint(gun('colt_saa'), STEEL, .5, True), 1.35, 1.0)
    R['scar_16s'] = tint(gun('scar_l'), (60,60,62), .75)
    R['slingshot'] = draw_slingshot()
    R['sr22'] = scale_crop(tint(gun('walther_p22'), (165,165,165), .4, True), 1.25, 1.15)
    R['sw617'] = accents(scale_crop(tint(gun('sw_22'), STEEL, .55, True), 1.18, 1.05), [(13,17)], (90,95,105))
    R['u_shotgun'] = double_barrel(scale_crop(tint(gun('mossberg_500'), (160,85,60), .35, True), .7, .88), 15, 2)
    # WEAPONS
    R['EMPbomb'] = place_ground('EMPbomb', 13)
    R['EMPbomb_act'] = spark(place_ground('EMPbomb_act0', 13), 15, 10, (120,230,255))
    ck = wield('combat_knife/combat_knife_mf')
    d = ImageDraw.Draw(ck); d.line([13,17,10,20], fill=(95,65,40,255), width=2)  # connect handle (gap is hand-covered at 1x, splits when scaled)
    R['arisaka_bayonet'] = scale_crop(tint(ck, STEEL, .35, True), 2.5, 1.7, 'center')
    R['c4'] = draw_block(TAN, (235,230,215))
    R['c4_payload'] = draw_block((80,82,88), (150,150,155), dark=True)
    R['c4armed'] = draw_block(TAN, (235,230,215), armed=True)
    R['crater_bomb'] = draw_orb()
    R['crutches'] = draw_crutches()
    R['dynamite'] = place_ground('dynamite', 14)
    R['dynamite_act'] = flame(place_ground('dynamite_act0', 14), 18, 8)
    R['dynamite_bomb'] = place_ground('dynamite_bomb', 14)
    R['dynamite_bomb_act'] = flame(place_ground('dynamite_bomb_act0', 14), 18, 8)
    R['enfield_bayonet'] = scale_crop(tint(ck, STEEL, .4, True), 2.1, 1.1, 'center')
    R['fake_dynamite_50lbs'] = place_ground('dynamite', 19, cy=19, max_w=20)
    R['flashbang'] = place_ground('flashbang', 11)
    R['flashbang_act'] = spark(place_ground('flashbang_act0', 11), 15, 10, (255,255,200))
    for sid, fg, act in [('full_barrel_bomb','full_barrel_bomb',0),('full_barrel_bomb_act','full_barrel_bomb_act0',1),
                         ('half_barrel_bomb','half_barrel_bomb',0),('half_barrel_bomb_act','half_barrel_bomb_act0',1),
                         ('military_explosive_full_barrel_bomb','full_barrel_bomb',0),
                         ('military_explosive_full_barrel_bomb_act','full_barrel_bomb_act0',1),
                         ('military_explosive_half_barrel_bomb','half_barrel_bomb',0),
                         ('military_explosive_half_barrel_bomb_act','half_barrel_bomb_act0',1)]:
        tc = (OLIVE, .7) if sid.startswith('military') else None
        im = place_ground(fg, 21, cy=19, max_w=20, tintc=tc, grip_frac=0.45)
        R[sid] = flame(im, 15, 7) if act else im
    R['gasbomb_makeshift_act'] = draw_canister((110,115,110), gas=(120,220,120))
    R['homemade_bomb'] = place_ground('homemade_bomb', 15)
    R['homemade_bomb_act'] = flame(place_ground('homemade_bomb_act0', 15), 16, 8)
    R['homemade_demolition_charge'] = place_ground('dynamite', 13, tintc=((150,110,70), .5))
    R['homemade_demolition_charge_act'] = flame(place_ground('dynamite_act0', 13, tintc=((150,110,70), .5)), 18, 9)
    gr = wield('grenades/overlay_wielded_grenade')
    R['homemade_grenade'] = scale_crop(tint(gr, OLIVE, .55), 1.95, 1.95, 'center')
    R['homemade_grenade_act'] = flame(scale_crop(tint(gr, OLIVE, .55), 1.95, 1.95, 'center'), 15, 11)
    R['knife_cleaver'] = draw_cleaver()
    R['knife_huge'] = scale_crop(tint(ck, (215,220,225), .4, True), 2.2, 2.0, 'center')
    R['knife_hunting'] = scale_crop(tint(ck, (70,60,50), .45), 1.8, 1.7, 'center')
    R['knife_large'] = scale_crop(tint(ck, (210,215,220), .4, True), 1.9, 1.75, 'center')
    R['knife_small'] = scale_crop(wield('knifes/overlay_wielded_knife_small_var_knife_steak'), 2.2, 2.2, 'center')
    lou = scale_crop(tint(wield('maces/mace_mf'), DARK, .5, True), 1.85, 1.85, 'center')
    R['louverture'] = accents(lou, [(17,11),(19,12),(16,13)], (255,140,40))
    R['makeshift_crutches'] = draw_crutches(wood=True)
    R['military_explosive_bomb'] = place_ground('homemade_bomb', 15, tintc=(OLIVE, .5))
    R['military_explosive_bomb_act'] = flame(place_ground('homemade_bomb_act0', 15, tintc=(OLIVE, .5)), 16, 8)
    R['mininuke'] = place_ground('mininuke', 16)
    R['mininuke_act'] = spark(place_ground('mininuke_act', 16), 15, 9, (255,70,70))
    R['molotov'] = place_ground('molotov', 15)
    R['molotov_lit'] = flame(place_ground('molotov_act0', 15), 15, 8)
    R['office_letter_opener'] = accents(scale_crop(tint(ck, (225,228,235), .55, True), 1.15, 1.2, 'center'),
                                         [(11,19)], (200,170,60))
    R['small_homemade_grenade'] = scale_crop(tint(gr, OLIVE, .55), 1.45, 1.45, 'center')
    R['small_homemade_grenade_act'] = flame(scale_crop(tint(gr, OLIVE, .55), 1.45, 1.45, 'center'), 15, 13)
    R['tear_gas_payload'] = draw_canister((75,78,85))
    R['tear_gas_payload_act'] = draw_canister((75,78,85), gas=(200,205,210))
    R['tool_rocket_candy'] = draw_rock_candy()
    R['tool_rocket_candy_act'] = draw_rock_candy(lit=True)
    R['weighted_dart'] = draw_dart()
    return R

def main():
    os.makedirs(OUT, exist_ok=True)
    items = []
    for f in ("missing_guns", "missing_weapons"):
        items += [r["sid"] for r in json.load(open(os.path.join(ROOT, "tileset-additions/inputs", f + ".json")))]
    R = build()
    assert set(R) == set(items), (set(items) - set(R), set(R) - set(items))
    entries = []
    for sid in sorted(items):
        img = R[sid]
        assert img.size == (32, 36) and img.getbbox(), sid
        img.save(os.path.join(OUT, f"{sid}_wielded.png"))
        for g in ("male", "female"):
            entries.append({"id": f"overlay_{g}_wielded_{sid}", "fg": f"{sid}_wielded"})
    entries.sort(key=lambda e: e["id"])
    with open(os.path.join(OUT, "tier3_wielded.json"), "w") as fh:
        json.dump(entries, fh, indent=1); fh.write("\n")
    print(f"{len(items)} sprites, {len(entries)} entries -> {OUT}")

if __name__ == "__main__":
    main()
