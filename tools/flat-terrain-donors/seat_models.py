#!/usr/bin/env python3
"""Shaped fine models for the flat-terrain quality
integration (2026-12-28, sub-lane C).

Coordinator harsh read after lanes A+B: materials
improved but silhouettes stayed full-height cubes /
columns. Root cause per id (pack audit): several donor
models are solid blocks or wall-shell extrusions with
the depiction painted on the surface (t_stairs_up occ
1024/1024 at every height, t_slope_up / t_curtains /
t_water_cube hollow perimeter shells, earth-ramp donors
ground slabs) -- seating the clone changes nothing.
These builders give the object its silhouette, in the
D3 precedent: geometry from the CDDA def, palette =
tinted donor-model tones passed in by generate.py
(no sprite art invented).

Conventions (voxelizer props.rs): model north is z=0,
front is +z (south); stairs/ramps ascend north;
standing models seat at slab top (64 fine cells to the
level top), flag-seated stairs span the full level
(height 96, level-base seating in wire.rs).
"""

import math

from d3_models import Model


def _shade(rgb, f):
    return tuple(max(0, min(255, round(c * f))) for c in rgb)


def _hash(x, z):
    return ((x * 73856093) ^ (z * 19349663)) % 100 / 100.0


def _tex(tones, x, z, lo=2, hi=7):
    """Per-voxel donor texture: pick from the tinted
    donor palette ramp (generate.palette_tones) by hash,
    with a quantised shade step. Quality pass 2: the old
    4 flat tones made wedges/slabs featureless at 1x --
    earth donor palette is 6 near-identical browns, so
    shade steps + structural bands carry the detail."""
    ramp = tones.get("ramp") or [tones["dark"], tones["mid"],
                                  tones["light"]]
    h1 = _hash(x * 3 + 11, z * 5 + 7)
    idx = lo + min(hi - lo, int(h1 * (hi - lo + 1)))
    idx = max(0, min(len(ramp) - 1, idx))
    h2 = _hash(x + 31, z * 7 + 3)
    f = (0.78 if h2 < 0.18 else 0.9 if h2 < 0.42 else
         1.0 if h2 < 0.72 else 1.13 if h2 < 0.92 else 1.3)
    return _shade(ramp[idx], f)


def stairs(tones, down=False):
    """Vitrified black-glass stairs: 8-step flight, full
    storey, ascending north. Quality pass 2 (dark slab
    from behind): open stepped undercroft -- each tread
    is a slab on stepped side stringers + centre spine,
    so the back/side silhouette is a flight, not a wall.
    Light worn nosing on every tread edge (def: bare
    footprints worn in), dark riser panels, polished
    centre wear strip; direction reads from any angle."""
    m = Model(96)
    f = 0.88 if down else 1.0
    nosing = _shade(tones["light"], f * 1.5)
    riser = _shade(tones["dark"], f * 0.62)
    stringer = _shade(tones["dark"], f * 0.9)
    cap = _shade(tones["light"], f * 1.22)
    for k in range(8):  # k=0 north, tallest
        top = (8 - k) * 12
        z0 = k * 4
        for z in range(z0, z0 + 4):
            for x in range(32):
                # Stringers + spine: stepped supports.
                if x < 2 or x > 29:
                    for y in range(top):
                        if y >= top - 3 or (z == 0 and x in (0, 31)):
                            c = cap
                        else:
                            c = _tex(tones, x, z + y // 6, 0, 3)
                        m.set(x, y, z, _shade(c, f))
                elif x in (8, 9, 22, 23):
                    for y in range(top - 9):
                        m.set(x, y, z, _shade(stringer, 0.85))
                # Tread slab.
                for y in range(top - 9, top):
                    if y >= top - 2:
                        if z == z0 + 3 and y == top - 1:
                            c = nosing
                        elif z == z0 and k == 0 and y == top - 1:
                            c = nosing  # back top edge
                        elif 10 <= x <= 21:
                            c = _shade(_tex(tones, x, z, 3, 6),
                                       f * 0.82)  # worn centre
                        else:
                            c = _shade(_tex(tones, x, z, 4, 8), f)
                    elif z == z0 + 3:
                        c = riser
                    else:
                        c = _shade(_tex(tones, x, z, 0, 3), f)
                    m.set(x, y, z, c)
                # Riser panel below the slab front.
                if z == z0 + 3:
                    for y in range(max(0, top - 12), top - 9):
                        streak = 1.25 if x % 6 == 0 else 1.0
                        m.set(x, y, z, _shade(riser, streak))
    return m


def slope(tones):
    """Triffid root slope: wedge rising north to half
    storey. Quality pass 2: light-capped transverse root
    ridges with dark valleys, longitudinal root streaks
    running up the slope, strata flanks, speckle."""
    m = Model(48)
    for z in range(32):
        h = round(4 + 42 * (1 - z / 31))
        ridge = 2 if z % 5 == 0 else 0
        valley = z % 5 == 2
        for x in range(32):
            d = abs(x - 15.5)
            col = h if d <= 12 else max(0, round(h * (1 - (d - 12) / 4)))
            root = (x + round(2 * math.sin(z * 0.35))) % 7 == 0 and d <= 12
            top = col + (ridge if d <= 12 else 0) + (1 if root and not ridge else 0)
            for y in range(top):
                if y >= top - 2:
                    if ridge and y >= col:
                        c = _shade(tones["light"], 1.12)
                    elif root and y == top - 1:
                        c = _shade(tones["accent"], 0.8)
                    elif valley:
                        c = _shade(_tex(tones, x, z, 0, 3), 0.72)
                    else:
                        c = _tex(tones, x, z, 3, 7)
                elif d > 12:
                    band = 0.8 if (y // 5) % 2 else 1.0
                    c = _shade(_tex(tones, x, z + y // 5, 0, 3), band)
                else:
                    c = _shade(_tex(tones, x, z, 1, 4), 0.8)
                m.set(x, y, z, c)
    return m


def earth_ramp(tones, low):
    """Earth ramp wedge (railroad-ramp heights: low
    3->30, high 30->60 above slab). Quality pass 2
    (dark wedge, low tread contrast): transverse packed
    bands with dark grooves, compacted centre track,
    raised light kerb stones along both edges following
    the slope, earth strata on flanks + high end face,
    embedded stones/speckle. Band/groove rhythm + kerbs
    make up-vs-down and low-vs-high read at 1x."""
    m = Model(34 if low else 64)
    h_n, h_s = (30, 3) if low else (60, 30)
    for z in range(32):
        h = h_n + (h_s - h_n) * z / 31
        for x in range(32):
            d = abs(x - 15.5)
            hw = 13.5 - h * 0.06
            if d <= hw:
                col = round(h)
            elif d <= hw + 4:
                col = round(h * (1 - (d - hw) / 4))
            else:
                col = 0
            kerb = d <= hw and d > hw - 2.2 and z % 4 < 3
            top = col + (2 if kerb else 0)
            for y in range(top):
                if kerb and y >= col:
                    c = _shade(tones["light"],
                               1.35 if (z // 4) % 2 else 1.12)
                elif y >= col - 2:
                    if z % 4 == 3:
                        c = _shade(_tex(tones, x, z, 0, 3), 0.62)
                    elif _hash(x * 3, z) > 0.93:
                        c = _shade(tones["light"], 1.4)  # stone
                    else:
                        band = 1.16 if (z // 4) % 2 else 0.94
                        track = 0.86 if d < 5 else 1.0
                        c = _shade(_tex(tones, x, z, 3, 8),
                                   band * track)
                else:
                    # Earth strata: layered bands on every
                    # buried face (flanks + high end).
                    band = 0.85 if (y // 5) % 2 else 1.2
                    c = _shade(_tex(tones, x, z + y // 5, 0, 4), band)
                m.set(x, y, z, c)
    return m


def low_stairs(tones, begin):
    """Low stairs section: 5 wooden steps ascending
    north; begin 6->30, end 36->60. Quality pass 2:
    plank seams + grain on treads, light nosing, dark
    risers, stepped stringer caps, open undercroft on
    the end section (back reads as a flight)."""
    m = Model(64)
    base = 0 if begin else 30
    nosing = _shade(tones["light"], 1.38)
    riser = _shade(tones["dark"], 0.6)
    cap = _shade(tones["light"], 1.15)
    for k in range(5):  # k=0 north, tallest
        top = base + (5 - k) * 6
        z0 = 3 + k * 5
        for z in range(z0, z0 + 5):
            for x in range(3, 29):
                if x < 5 or x > 26:  # stringers to ground
                    for y in range(top):
                        c = cap if y >= top - 3 else _tex(
                            tones, x, z + y // 6, 0, 3)
                        m.set(x, y, z, c)
                elif x in (8, 9, 22, 23) and not begin:
                    for y in range(top - 5):
                        m.set(x, y, z, _shade(tones["dark"], 0.8))
                elif begin:
                    for y in range(top - 5):
                        m.set(x, y, z, _shade(_tex(
                            tones, x, z, 0, 3), 0.85))
                for y in range(top - 5, top):
                    if y >= top - 2:
                        if z == z0 + 4 and y == top - 1:
                            c = nosing
                        elif x % 7 == 3:
                            c = _shade(tones["dark"], 0.62)  # seam
                        elif 11 <= x <= 20:
                            c = _shade(_tex(tones, x, z, 3, 6), 0.85)
                        else:
                            c = _tex(tones, x, z, 4, 8)
                    elif z == z0 + 4:
                        c = riser
                    else:
                        c = _shade(_tex(tones, x, z, 0, 3), 0.9)
                    m.set(x, y, z, c)
                if z == z0 + 4:
                    for y in range(max(0, top - 6), top - 5):
                        m.set(x, y, z, riser)
    return m


def warped_floor(tones):
    """Warped stone floor (def: rough stone, patterns
    shift): low-relief irregular flagstones, each stone
    its own height/tilt/shade, dark joints. Quality
    pass 2: plain magenta slab -> relief that reads at
    1x, magenta preserved via the tinted donor ramp."""
    m = Model(8)
    seeds = []
    for gz in range(4):
        for gx in range(4):
            seeds.append((gx * 8 + 2 + _hash(gx, gz) * 4,
                          gz * 8 + 2 + _hash(gz, gx + 9) * 4,
                          gx, gz))
    joint = _shade(tones["dark"], 0.5)
    for z in range(32):
        for x in range(32):
            dists = sorted(((x - sx) ** 2 + (z - sz) ** 2, sx, sz, gx, gz)
                           for sx, sz, gx, gz in seeds)
            (d1, sx, sz, gx, gz), (d2, *_rest) = dists[0], dists[1]
            is_joint = d2 - d1 < 14
            stone_h = 3 + int(_hash(gx * 7, gz * 13) * 3)
            tilt = round((x - sx) * (_hash(gx, gz + 3) - 0.5) * 0.35
                         + (z - sz) * (_hash(gx + 5, gz) - 0.5) * 0.35)
            top = 2 if is_joint else max(3, min(7, stone_h + tilt))
            base_f = 0.82 + _hash(gx * 3, gz * 11) * 0.45
            for y in range(top):
                if is_joint:
                    c = _shade(joint, 0.9 + _hash(x, z) * 0.3)
                elif y == top - 1:
                    c = _shade(_tex(tones, x, z, 3, 8), base_f)
                elif y == top - 2:
                    c = _shade(_tex(tones, x, z, 1, 5), base_f * 0.8)
                else:
                    c = _shade(joint, 1.15)
                m.set(x, y, z, c)
    return m


def bone_floor(tones):
    """Bone floor (def: impregnable bone structure
    covering the internals): low-relief bone bed --
    long bones with knob ends, rib arcs, a skull dome
    with dark sockets, vertebra discs, over dark seams.
    Quality pass 2: pale slab -> bone identity at 1x.
    Palette is the bone-tinted flesh donor ramp."""
    m = Model(9)
    seam = _shade(tones["dark"], 0.48)
    for z in range(32):
        for x in range(32):
            for y in range(2):
                m.set(x, y, z, _shade(seam, 0.85 + _hash(x, z) * 0.4))

    def bone(x, y, z, f=1.0):
        m.set(x, y, z, _shade(_tex(tones, x, z, 4, 8), f))

    # Long bones: capsules with knob ends.
    for (x0, z0, x1, z1) in ((3, 24, 15, 29), (17, 27, 29, 21),
                              (20, 5, 30, 13), (4, 15, 13, 20),
                              (15, 16, 26, 17)):
        for z in range(32):
            for x in range(32):
                vx, vz = x1 - x0, z1 - z0
                t = max(0.0, min(1.0, ((x - x0) * vx + (z - z0) * vz)
                                 / (vx * vx + vz * vz)))
                d = math.hypot(x - (x0 + t * vx), z - (z0 + t * vz))
                knob = min(math.hypot(x - x0, z - z0),
                           math.hypot(x - x1, z - z1)) < 3.0
                if d < 2.1 or knob:
                    top = 2 + round(2.6 * (1 - (min(d, 2.1) / 2.1) ** 2))
                    if knob:
                        top = max(top, 5)
                    for y in range(2, top + 1):
                        bone(x, y, z, 1.12 if y == top else 0.82)
    # Rib arcs sweeping from the south edge.
    for r in (7, 10.5, 14):
        for a in range(0, 181, 3):
            rad = math.radians(a)
            cx, cz = 16 + r * math.cos(rad), 30 - r * math.sin(rad) * 0.72
            for dx in (-1, 0, 1):
                for dz in (-1, 0, 1):
                    if abs(dx) + abs(dz) < 2:
                        x, z = round(cx) + dx, round(cz) + dz
                        for y in range(2, 6):
                            bone(x, y, z, 1.18 if y == 5 else 0.85)
    # Skull dome with dark sockets (NW).
    for z in range(32):
        for x in range(32):
            d = math.hypot(x - 8.5, z - 8)
            if d < 5.2:
                top = 2 + round(4.6 * math.sqrt(max(0.0, 1 - (d / 5.2) ** 2)))
                for y in range(2, top + 1):
                    bone(x, y, z, 1.22 if y == top else 0.88)
    for sx in (6, 11):
        for dx in (0, 1):
            for y in range(4, 7):
                m.set(sx + dx, y, 12, _shade(seam, 0.8))
    for tx in range(6, 12):  # teeth row
        if tx % 2 == 0:
            bone(tx, 3, 13, 1.25)
    # Vertebra discs with dark centres.
    for (cx, cz) in ((24, 24), (7, 27), (27, 8)):
        for z in range(cz - 3, cz + 4):
            for x in range(cx - 3, cx + 4):
                d = math.hypot(x - cx, z - cz)
                if d < 2.8:
                    top = 5 if d > 1.1 else 3
                    for y in range(2, top + 1):
                        if d <= 1.1 and y == top:
                            m.set(x, y, z, seam)
                        else:
                            bone(x, y, z, 1.1 if y == top else 0.85)
    return m


def curtains(tones):
    """Black-glass curtains: folded hanging panel in the
    window plane (z~16), rod + hem, fold shading."""
    m = Model(64)
    for x in range(1, 31):
        zc = 16 + round(3 * math.sin(x * 1.15))
        fold = 0.75 + 0.25 * math.cos(x * 1.15)
        for y in range(6, 61):
            c = _shade(tones["mid"], fold)
            if y >= 58:
                c = _shade(tones["dark"], fold)  # gathered head
            if y <= 8:
                c = _shade(tones["dark"], fold)  # hem
            m.set(x, y, zc, c)
            m.set(x, y, zc + 1, _shade(c, 0.85))
    for x in range(0, 32):  # rod + finials
        m.set(x, 62, 16, tones["dark"])
        m.set(x, 63, 16, tones["dark"])
    m.set(0, 61, 16, tones["light"])
    m.set(31, 61, 16, tones["light"])
    return m


# Per-palette voxel codes (engine emissive_palette
# channel): 5 = translucent volume (water), 6 =
# translucent glass. Stamped Pass::Transparent with
# real opacity (mesher::block TRANSLUCENT_*_ALPHA);
# code 0 = opaque wreck / frame / rotor.
CODE_VOLUME = 5
CODE_GLASS = 6


def water_volume(tones, rotor=False):
    """Sunken-helicopter WATER_CUBE: a TRANSLUCENT water
    volume (1-cell shell + surface, code 5) over an
    opaque submerged wreck -- hull pan, rib frames and
    spine visible through the water; rotor variant
    carries an engine-deck hump breaking the surface
    with mast + four blades above it, mast connected
    down through the deck to the wreck (Blackhawk
    rotors, def name). Floor/roof variants show a
    broken rib fin breaking the surface."""
    m = Model(74 if rotor else 64)
    surf = 60
    # --- opaque wreck (donor metal tones, darkened so it
    # reads as submerged structure against the water) ---
    hull = _shade(tones["dark"], 0.85)
    hull_mid = _shade(tones["mid"], 1.05)
    hull_light = _shade(tones["light"], 1.35)
    # floor pan + spine
    m.box(3, 28, 2, 5, 10, 21, hull)
    m.box(3, 28, 6, 9, 14, 17, hull_mid)  # keel spine
    # hull side walls with rib gaps
    for z in (10, 21):
        for x in range(3, 29):
            if x % 6 == 0:
                continue  # frame bay opening
            top = 18 + (4 if 10 <= x <= 21 else 0)
            for y in range(6, top):
                c = hull_mid if y > top - 4 else hull
                m.set(x, y, z, c)
    # rib frames (verticals + crown beam, some broken)
    for i, x in enumerate((6, 12, 18, 24)):
        for z in (10, 21):
            m.box(x, x + 1, 6, 30, z, z, hull_light)
        if i != 1:  # one crown beam torn away
            m.box(x, x + 1, 29, 31, 10, 21, hull_mid)
    if rotor:
        # engine deck: hump rising through the surface,
        # mast rooted in it (connected wreck -> rotor)
        m.cyl_y(16, 16, 7.5, 18, 34, hull)
        m.cyl_y(16, 16, 6.0, 35, 58, hull_mid)
        m.cyl_y(16, 16, 5.0, 59, 63, hull_light)  # breaks surface
        m.cyl_y(16, 16, 2.6, 58, 69, hull_mid)  # mast
        m.cyl_y(16, 16, 4.5, 68, 70, hull_mid)  # hub
        for dx, dz in ((1, 1), (1, -1), (-1, 1), (-1, -1)):
            for t in range(5, 22):
                cx = 16 + dx * t * 0.72
                cz = 16 + dz * t * 0.72
                w = 3 if t < 14 else 2
                for ox in range(-w, w + 1):
                    for oz in range(-w, w + 1):
                        if abs(ox - oz * dx * dz) <= 1:
                            c = _shade(hull_light, 1.3) if t >= 18 else hull_mid
                            m.set(round(cx) + ox, 71, round(cz) + oz, c)
                            m.set(round(cx) + ox, 72, round(cz) + oz,
                                  _shade(c, 1.2))
    else:
        # broken rib fin + torn panel breaking the surface
        m.box(24, 25, 30, 63, 15, 16, hull_light)
        m.box(23, 26, 61, 62, 14, 17, hull_mid)
        for t in range(6):
            m.set(7 + t, 58 + t // 2, 12, hull_mid)
            m.set(7 + t, 58 + t // 2, 13, hull)
    # --- translucent water shell (1 cell: front+back
    # layers only, so the wreck stays visible) ---
    for y in range(surf):
        f = 0.85 + 0.55 * ((y // 10) / 6)  # 6 bands
        c = _shade(tones["light"], f)
        for z in range(32):
            for x in range(32):
                if x in (0, 31) or z in (0, 31):
                    cc = _shade(tones["light"], 1.25) \
                        if _hash(x + y, z) > 0.985 else c
                    m.set(x, y, z, cc, emissive=CODE_VOLUME)
    # --- surface: ripple bands + foam flecks (opaque
    # foam reads as surface detail at 1x) ---
    for z in range(32):
        for x in range(32):
            if m.voxels[(surf * 32 + z) * 32 + x] != 0xFFFF:
                continue  # wreck breaking the surface
            ripple = 1.55 + 0.07 * round(3 * math.sin((x + z * 2) * 0.55))
            c = _shade(tones["light"], ripple)
            h = _hash(x * 3, z * 7)
            if h > 0.975:
                m.set(x, surf, z, _shade(tones["light"], 2.4))
            elif h > 0.94:
                m.set(x, surf, z, _shade(tones["light"], 1.95),
                      emissive=CODE_VOLUME)
            else:
                m.set(x, surf, z, c, emissive=CODE_VOLUME)
    return m


def windshield(tones):
    """Sunken-helicopter windshield: raked glazed
    cockpit panels -- dark frame posts/rails and sill
    (opaque), two glass panes (code 6, translucent)
    with a diagonal sheen band and a waterline stain
    low on the glass. Front is +z; panel seating faces
    it to the room."""
    m = Model(58)
    frame = _shade(tones["mid"], 0.55)
    frame_light = _shade(tones["mid"], 0.85)
    sill = _shade(tones["mid"], 0.68)
    glass = _shade(tones["light"], 1.65)
    glass_sheen = _shade(tones["light"], 2.15)
    glass_stain = _shade(tones["light"], 1.05)
    # sill / nose panel below the glass, raked front
    for y in range(0, 11):
        zf = 20 - y // 3
        for x in range(2, 30):
            for z in range(zf - 3, zf + 1):
                c = sill if (x % 7) else frame_light
                if y >= 9:
                    c = frame
                m.set(x, y, z, c)
    # raked glass + frame, y 11..50 (z 19 -> 12)
    for y in range(11, 51):
        zc = 19 - round((y - 11) * 0.18)
        for x in range(2, 30):
            post = x <= 4 or 15 <= x <= 16 or x >= 27
            if post:
                for z in range(zc - 1, zc + 2):
                    m.set(x, y, z, frame if z == zc + 1
                          else frame_light)
            else:
                if y < 19:
                    c = glass_stain  # waterline stain
                elif (x * 2 + y) % 29 < 4:
                    c = glass_sheen  # diagonal sheen
                else:
                    c = glass
                m.set(x, y, zc, c, emissive=CODE_GLASS)
        # side returns at the outer posts
        for x in (2, 29):
            for z in range(zc - 4, zc - 1):
                m.set(x, y, z, frame_light)
    # top rail + header panel
    for y in range(51, 56):
        zc = 12 - (y - 51) // 2
        for x in range(2, 30):
            for z in range(zc - 1, zc + 2):
                m.set(x, y, z, frame if y >= 54 else frame_light)
    return m


def folded_wall(tones):
    """Folded wall: accordion-plan wall panel (the fold
    is the identity; unfolded wall stays a plain wall
    column). Brick-course banding from donor tones."""
    m = Model(64)
    for x in range(32):
        tri = abs((x % 16) - 8) / 8  # 0..1
        zc = 12 + round(tri * 8)
        for y in range(64):
            band = (y // 6) % 2
            c = tones["mid"] if band else tones["dark"]
            if y % 6 == 5:
                c = tones["light"]  # mortar course
            if y >= 62:
                c = tones["light"]  # cap
            m.set(x, y, zc, c)
            m.set(x, y, zc + 1, _shade(c, 0.85))
            m.set(x, y, zc + 2, _shade(c, 0.7))
    return m


def bark_wall_broken(tones):
    """Broken bark wall: jagged-top bark panel in the
    wall plane, vertical bark streaks, splinter tips."""
    m = Model(58)
    for x in range(32):
        h = 30 + round(24 * _hash(x, 7)) + (6 if x % 9 == 4 else 0)
        for y in range(min(h, 58)):
            streak = _hash(x, y // 9)
            c = tones["mid"] if streak > 0.4 else tones["dark"]
            if y >= h - 3:
                c = tones["light"]  # fresh break
            m.set(x, y, 15, c)
            m.set(x, y, 16, _shade(c, 0.88))
            m.set(x, y, 17, _shade(c, 0.75))
    return m


def column(tones):
    """Vitrified column: round fluted column with base
    and capital, radial identity."""
    m = Model(64)
    m.cyl_y(16, 16, 11, 0, 3, tones["dark"])
    m.cyl_y(16, 16, 9.5, 4, 6, tones["mid"])
    for y in range(7, 57):
        for z in range(32):
            for x in range(32):
                dx, dz = x - 15.5, z - 15.5
                r2 = dx * dx + dz * dz
                if r2 <= 81:
                    ang = math.atan2(dz, dx)
                    flute = 0.82 + 0.18 * math.cos(ang * 8)
                    m.set(x, y, z, _shade(tones["mid"], flute))
    m.cyl_y(16, 16, 9.5, 57, 59, tones["mid"])
    m.cyl_y(16, 16, 11, 60, 63, tones["dark"])
    return m


# --- Flat-quality pass 2 props (2026-12-28, lane C) ---
# Accent tones are existing pack palette entries, D3
# precedent (no sprite art invented): arm red + hazard
# yellow + lamp green from t_sai_box, arm white from
# t_guardrail, rust scrap from t_junk_palisade.
ARM_RED = (170, 40, 40)
ARM_WHITE = (224, 224, 224)
HAZARD = (210, 170, 40)
LAMP_GREEN = (40, 140, 70)
RUST = (119, 90, 80)
RUST_DK = (87, 65, 58)


def portcullis(tones):
    """Makeshift portcullis (def: "immense gateway cobbled
    together from various bits of steel and metal scraps",
    TRANSPARENT/PERMEABLE, no open state -- lowered grid).
    Fence-kind WEST HALF (x0..16) composed by connection
    mask like t_bars, but a real grid: frame posts, top
    beam, vertical bars with ground spikes, horizontal
    rails, real see-through gaps, scrap-rust patches and
    a diagonal brace (makeshift). The t_bars clone it
    replaces is a solid 6-thick slab half (occ 4272),
    hence the dark column read."""
    m = Model(60)
    dark, mid, light = tones["dark"], tones["mid"], tones["light"]
    # Frame: wall post (west) + meeting stile (centre),
    # 4 deep so the frame stands proud of the grid.
    m.box(0, 1, 0, 59, 14, 17, mid)
    m.box(15, 16, 0, 59, 14, 17, mid)
    # Post caps + rivet bands.
    m.box(0, 1, 58, 59, 13, 18, light)
    m.box(15, 16, 58, 59, 13, 18, light)
    for y in (10, 28, 46):
        m.box(0, 1, y, y + 1, 13, 18, mid)
        m.box(15, 16, y, y + 1, 13, 18, mid)
    # Top beam the grid hangs from, with chain falls.
    m.box(0, 16, 55, 58, 14, 17, light)
    m.box(0, 16, 59, 59, 15, 16, dark)
    for x in (4, 12):
        for y in range(47, 55):
            if y % 2 == 0:
                m.set(x, y, 18, light)
    # Vertical bars (2 wide, 2 deep) with pointed spikes
    # reaching the ground: lowered, not raised.
    for i, x in enumerate((4, 8, 12)):
        tone = RUST_DK if i == 1 else light
        m.box(x, x + 1, 2, 54, 15, 16, tone)
        m.box(x, x + 1, 1, 1, 15, 16, dark)
        m.set(x, 0, 15, dark)
        m.set(x + 1, 0, 16, dark)
    # Horizontal rails; one scrap-rust rail segment.
    for j, y in enumerate((6, 16, 26, 36, 46)):
        m.box(2, 14, y, y + 1, 15, 16, mid if j % 2 else light)
        if j == 2:
            m.box(8, 11, y, y + 1, 15, 16, RUST)
    # Diagonal scrap brace on the front face + rivets at
    # bar/rail crossings.
    m.beam(3, 8, 17, 13, 34, 17, RUST, thick=0)
    m.beam(3, 9, 17, 13, 35, 17, RUST_DK, thick=0)
    for x in (4, 8, 12):
        for y in (6, 16, 26, 36, 46):
            m.set(x, y, 17, light)
    return m


def _striped_arm(m, x0, x1, phase=0):
    """Red/white striped boom arm bar, y22..26, z14..17
    (barrier height: above a car bonnet, below a cab).
    Stripe width 4 along x; top row lit, bottom shaded."""
    for x in range(x0, x1 + 1):
        base = ARM_RED if ((x + phase) // 4) % 2 == 0 else ARM_WHITE
        for z in range(14, 18):
            m.set(x, 22, z, _shade(base, 0.72))
            m.box(x, x, 23, 25, z, z, base)
            m.set(x, 26, z, _shade(base, 1.12))


def boom_arm(tones):
    """Lowered boom barrier segment (def
    t_boom_barrier_lowered: THIN_OBSTACLE/CLIMBABLE,
    light_red, wooden 2x4 -- a painted timber arm).
    Fence-kind west half so arm tiles compose across a
    road like the t_guardrail looks_like they replace;
    the arm floats at barrier height, no ground post
    (it hangs from the controls pivot / rest)."""
    m = Model(28)
    _striped_arm(m, 0, 16)
    # Worn timber edge: dark end grain at the meeting
    # stile and a scuffed underside patch.
    m.box(16, 16, 22, 26, 14, 17, RUST_DK)
    m.box(5, 7, 22, 22, 14, 17, tones["dark"])
    return m


def boom_controls(tones):
    """Boom barrier controls (def t_gates_boom_barrier:
    "Controls for a boom barrier... raise or lower a
    nearby boom barrier", cyan_red, THIN_OBSTACLE):
    pivot housing cabinet with the striped arm root
    lowered across the tile toward the road (+x when
    the panel faces south/oncoming traffic), continuing
    into t_boom_barrier_lowered tiles. Control panel,
    lever, buttons and warning lamp on the front (+z);
    identity (pivot disc, vents, hazard plinth) on
    every side."""
    m = Model(34)
    dark, mid, light = tones["dark"], tones["mid"], tones["light"]
    accent = tones["accent"]
    # Plinth with hazard stripe, cabinet body.
    m.box(1, 12, 0, 1, 8, 23, dark)
    for x in range(1, 13):
        c = HAZARD if (x // 2) % 2 else dark
        m.set(x, 1, 23, c)
        m.set(x, 1, 8, c)
    m.box(2, 11, 2, 27, 9, 22, light)
    m.box(2, 11, 28, 28, 9, 22, dark)  # lid
    # Corner posts proud (no flat slab faces).
    for x0, z0 in [(1, 8), (11, 8), (1, 22), (11, 22)]:
        m.box(x0, x0 + 1, 2, 27, z0, z0 + 1, dark)
    # Pivot discs front + back (arm axis along z) with
    # hub bolts; arm root + counterweight through them.
    for z in (23, 8):
        m.disc_z(7, 24, 4.2, z, dark)
        m.disc_z(7, 24, 2.2, z, mid)
        m.set(7, 24, z, light)
    _striped_arm(m, 3, 31, phase=1)
    m.box(0, 2, 21, 27, 13, 18, dark)  # counterweight
    # Diagonal support strut housing -> arm underside.
    m.beam(11, 12, 15, 20, 21, 15, dark, thick=0)
    m.beam(11, 12, 16, 20, 21, 16, dark, thick=0)
    # Front control panel: plate, lever, buttons, lamp.
    m.box(4, 10, 10, 19, 23, 23, dark)
    m.box(5, 9, 16, 18, 23, 23, light)
    m.set(5, 17, 23, ARM_RED, emissive=1)
    m.set(7, 17, 23, LAMP_GREEN, emissive=1)
    m.set(9, 17, 23, HAZARD, emissive=1)
    m.beam(7, 11, 24, 9, 15, 24, dark, thick=0)  # lever
    m.set(9, 16, 24, ARM_RED)  # lever knob
    m.box(5, 6, 12, 13, 23, 23, accent)
    # Warning lamp on the lid (depicted lit, assistant
    # default emissive like B4/D3 status lights).
    m.box(6, 8, 29, 29, 14, 17, dark)
    m.box(6, 8, 30, 32, 14, 17, ARM_RED, emissive=1)
    m.box(6, 8, 33, 33, 14, 17, dark)
    # Side vents + door seam on the back.
    for y in (6, 9, 12, 15):
        m.box(12, 12, y, y, 12, 19, dark)
        m.box(1, 1, y, y, 12, 19, dark)
    m.box(4, 10, 4, 20, 8, 8, _shade(light, 0.85))
    m.set(10, 12, 8, light)  # back door handle
    return m

BUILDERS = {
    "stairs_up": lambda t: stairs(t, down=False),
    "stairs_down": lambda t: stairs(t, down=True),
    "slope": slope,
    "earth_ramp_low": lambda t: earth_ramp(t, low=True),
    "earth_ramp_high": lambda t: earth_ramp(t, low=False),
    "low_stairs_begin": lambda t: low_stairs(t, begin=True),
    "low_stairs_end": lambda t: low_stairs(t, begin=False),
    "curtains": curtains,
    "water_volume": lambda t: water_volume(t, rotor=False),
    "water_rotor": lambda t: water_volume(t, rotor=True),
    "windshield": windshield,
    "folded_wall": folded_wall,
    "bark_wall_broken": bark_wall_broken,
    "column": column,
    "warped_floor": warped_floor,
    "bone_floor": bone_floor,
    "portcullis": portcullis,
    "boom_controls": boom_controls,
    "boom_arm": boom_arm,
}


# Fence-kind seat models are WEST HALVES composed by
# connection mask (compose_fence_models), like the
# voxelizer fence panels they replace.
FENCE_SEAT_MODELS = {"portcullis", "boom_arm"}


def build_seat_entry(name, tones, material_index):
    builder = BUILDERS.get(name)
    if builder is None:
        return None
    entry = builder(tones).to_entry(material_index)
    if name in FENCE_SEAT_MODELS:
        entry["kind"] = "fence"
    return entry
