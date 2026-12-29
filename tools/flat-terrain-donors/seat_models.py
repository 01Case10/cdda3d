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


def stairs(tones, down=False):
    """Vitrified stairs: 8-step flight, full storey,
    ascending north (terrain_stairs geometry)."""
    m = Model(96)
    f = 0.72 if down else 1.0
    tread = _shade(tones["light"], f)
    riser = _shade(tones["mid"], f)
    side = _shade(tones["dark"], f)
    nosing = _shade(tones["light"], f * 1.25)
    for k in range(8):  # k=0 north, tallest
        top = (8 - k) * 12
        for z in range(k * 4, k * 4 + 4):
            for x in range(32):
                for y in range(top):
                    if y >= top - 2:
                        c = nosing if z == k * 4 + 3 else tread
                    elif z == k * 4 + 3 and y >= top - 12:
                        c = riser
                    elif x in (0, 31):
                        c = side
                    else:
                        c = _shade(tones["dark"], f * 0.8)
                    m.set(x, y, z, c)
    return m


def slope(tones):
    """Triffid root slope: smooth wedge rising north to
    half storey, transverse root ridges, tapered flanks."""
    m = Model(48)
    for z in range(32):
        h = round(4 + 42 * (1 - z / 31))
        ridge = 2 if z % 5 == 0 else 0
        for x in range(32):
            d = abs(x - 15.5)
            col = h if d <= 12 else max(0, round(h * (1 - (d - 12) / 4)))
            for y in range(col + (ridge if d <= 12 else 0)):
                if y >= col - 2:
                    c = tones["light"] if ridge and y >= col else tones["mid"]
                elif d > 12:
                    c = tones["dark"]
                else:
                    c = _shade(tones["mid"], 0.75)
                if _hash(x, z) > 0.92 and y >= col - 2:
                    c = tones["accent"]
                m.set(x, y, z, c)
    return m


def earth_ramp(tones, low):
    """Earth ramp wedge (railroad-ramp heights: low
    3->30, high 30->60 above slab), embankment flanks,
    packed-earth tread bands."""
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
            for y in range(col):
                if y >= col - 2:
                    c = tones["light"] if z % 4 < 2 else tones["mid"]
                elif d > hw:
                    c = tones["dark"]
                else:
                    c = _shade(tones["mid"], 0.8)
                if _hash(x * 3, z) > 0.94 and y >= col - 2:
                    c = tones["accent"]
                m.set(x, y, z, c)
    return m


def low_stairs(tones, begin):
    """Low stairs section: 5 wooden steps ascending
    north; begin 6->30, end 36->60, side stringers."""
    m = Model(64)
    base = 0 if begin else 30
    for k in range(5):  # k=0 north, tallest
        top = base + (5 - k) * 6
        z0 = 3 + k * 5
        for z in range(z0, z0 + 5):
            for x in range(3, 29):
                for y in range(top):
                    if y >= top - 2:
                        c = tones["light"] if z == z0 + 4 else tones["mid"]
                    elif x in (3, 4, 27, 28):
                        c = tones["dark"]  # stringer
                    elif z == z0 + 4 and y >= top - 6:
                        c = _shade(tones["mid"], 0.85)  # riser
                    else:
                        c = _shade(tones["dark"], 0.85)
                    m.set(x, y, z, c)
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


def water_volume(tones, rotor=False):
    """Sunken-helicopter WATER_CUBE: water shell with a
    defined surface over the kept metal slab; rotor
    variant carries mast + four blades above the
    surface (Blackhawk rotors, def name)."""
    m = Model(74 if rotor else 62)
    for y in range(60):
        for z in range(32):
            for x in range(32):
                edge = x < 2 or x > 29 or z < 2 or z > 29
                if edge:
                    c = tones["mid"] if y > 44 else tones["dark"]
                    if _hash(x + y, z) > 0.96:
                        c = tones["light"]
                    m.set(x, y, z, c)
    for z in range(32):  # surface
        for x in range(32):
            c = tones["light"] if _hash(x, z) > 0.35 else tones["mid"]
            m.set(x, 60, z, c)
            m.set(x, 61, z, _shade(c, 1.12))
    if rotor:
        m.cyl_y(16, 16, 3.2, 58, 68, tones["dark"])  # mast
        m.cyl_y(16, 16, 4.5, 67, 70, tones["mid"])  # hub
        for dx, dz in ((1, 1), (1, -1), (-1, 1), (-1, -1)):
            for t in range(5, 22):
                cx = 16 + dx * t * 0.72
                cz = 16 + dz * t * 0.72
                w = 2 if t < 16 else 1
                for ox in range(-w, w + 1):
                    for oz in range(-w, w + 1):
                        if abs(ox - oz * dx * dz) <= 1:
                            c = tones["light"] if t >= 19 else tones["dark"]
                            m.set(round(cx) + ox, 69, round(cz) + oz, c)
                            m.set(round(cx) + ox, 70, round(cz) + oz,
                                  _shade(c, 1.15))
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
    "folded_wall": folded_wall,
    "bark_wall_broken": bark_wall_broken,
    "column": column,
}


def build_seat_entry(name, tones, material_index):
    builder = BUILDERS.get(name)
    if builder is None:
        return None
    return builder(tones).to_entry(material_index)
