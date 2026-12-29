#!/usr/bin/env python3
"""Shaped fine models for the D3 machinery terrain ids
(flat-terrain quality rework, 2026-12-28, Joey: "fix the
pillar representation and create a fine model").

These five terrain ids have no UltiCa sprite of their own.
Each model is built from what the CDDA def says the object
IS (tools/sim-defs/generated/defs.json), in the B4
machines precedent (crates/voxelizer/src/props.rs
terrain_* builders: box/cyl/beam primitives, identity on
every side, palette = measured donor tones). Palettes are
sampled from the donor sprites' pack palettes
(f_machinery_heavy / f_machinery_light / f_oven /
t_brick_wall); the reactor hazard yellow is the existing
t_sai_box indicator tone (210,170,40) and its core green
the f_machinery_light pale tone -- no sprite art invented,
geometry + existing palette only.

Def evidence (name / description / flags):
- t_nanofab_body "nanofabricator": "A great column of
  advanced machinery. Within this self-contained,
  miniaturized factory, several 3D printers work in
  tandem with a robotic assembler..." -> tall column,
  stacked printer chambers, assembler arm visible in the
  main chamber window.
- t_cvdbody "CVD machine" (WALL, coverage 65): "The bulk
  of a highly technical-looking apparatus controlled by a
  nearby console" + t_cvdmachine "Chemical Vapor
  Deposition Machine... coat one's weapon with diamond"
  -> squat wide deposition cabinet, round chamber hatch,
  gas manifold + feed cylinders on top.
- t_milking_machine: "A machine used in the dairy
  industry to milk cows" (deconstruct: pipe_fittings,
  hose) -> stainless receiving tank on a frame, vacuum
  pump box, four teat-cup cluster hanging at the front
  on hoses, milk bucket.
- t_nuclear_reactor "nuclear reactor core": "A naval A1B
  reactor... produce enough steam to generate 125
  megawatts" (colour light_green, TRANSPARENT) -> massive
  cylindrical pressure vessel, domed head, coolant pipes,
  hazard band + trefoil plate, green core window.
- t_brick_oven_base "brick oven base" (move_cost 4, no
  flags): "A flat assembly of carefully stacked bricks
  that is not quite an oven" -> LOW stacked-brick
  platform, courses + mortar, incomplete top course.
  Deliberately NOT a tall oven with a mouth: that is
  t_brick_oven / t_brick_oven_struct, different ids.

Models seat Standing at the slab top (band above slab =
64 fine cells); heights: nanofab 60 (great column, near
full storey), reactor 56, CVD 48, milking 38, brick
base 11 (flat). Chair model is 26, table 11 for scale.
Front is +z; every side carries identity (chamber /
hatch / cluster / trefoil repeated or vented backs).
"""

import math

EMPTY = 0xFFFF


class Model:
    def __init__(self, height):
        self.size = [32, height, 32]
        self.palette = []
        self.emissive = []
        self.voxels = [EMPTY] * (32 * height * 32)

    def _idx(self, rgb, emissive=0):
        rgb = list(rgb)
        for i, c in enumerate(self.palette):
            if c == rgb and self.emissive[i] == emissive:
                return i
        self.palette.append(rgb)
        self.emissive.append(emissive)
        return len(self.palette) - 1

    def set(self, x, y, z, rgb, emissive=0):
        if 0 <= x < 32 and 0 <= y < self.size[1] and 0 <= z < 32:
            self.voxels[(y * 32 + z) * 32 + x] = self._idx(rgb, emissive)

    def box(self, x0, x1, y0, y1, z0, z1, rgb, emissive=0):
        for y in range(y0, y1 + 1):
            for z in range(z0, z1 + 1):
                for x in range(x0, x1 + 1):
                    self.set(x, y, z, rgb, emissive)

    def cyl_y(self, cx, cz, r, y0, y1, rgb, emissive=0):
        for y in range(y0, y1 + 1):
            for z in range(32):
                for x in range(32):
                    if (x - cx) ** 2 + (z - cz) ** 2 <= r * r:
                        self.set(x, y, z, rgb, emissive)

    def ring_y(self, cx, cz, r_out, r_in, y0, y1, rgb, emissive=0):
        for y in range(y0, y1 + 1):
            for z in range(32):
                for x in range(32):
                    d2 = (x - cx) ** 2 + (z - cz) ** 2
                    if r_in * r_in < d2 <= r_out * r_out:
                        self.set(x, y, z, rgb, emissive)

    def beam(self, x0, y0, z0, x1, y1, z1, rgb, thick=0, emissive=0):
        steps = max(abs(x1 - x0), abs(y1 - y0), abs(z1 - z0), 1) * 2
        for i in range(steps + 1):
            t = i / steps
            x = round(x0 + (x1 - x0) * t)
            y = round(y0 + (y1 - y0) * t)
            z = round(z0 + (z1 - z0) * t)
            for dx in range(-thick, thick + 1):
                for dy in range(-thick, thick + 1):
                    for dz in range(-thick, thick + 1):
                        if dx * dx + dy * dy + dz * dz <= thick * thick + (1 if thick else 0):
                            self.set(x + dx, y + dy, z + dz, rgb, emissive)

    def disc_z(self, cx, cy, r, z, rgb, emissive=0):
        for y in range(32):
            for x in range(32):
                if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
                    self.set(x, y, z, rgb, emissive)

    def ring_z(self, cx, cy, r_out, r_in, z, rgb, emissive=0):
        for y in range(self.size[1]):
            for x in range(32):
                d2 = (x - cx) ** 2 + (y - cy) ** 2
                if r_in * r_in < d2 <= r_out * r_out:
                    self.set(x, y, z, rgb, emissive)

    def to_entry(self, material_index):
        entry = {
            "material_index": material_index,
            "size": self.size,
            "palette": self.palette,
            "voxels": "".join(f"{v:04x}" for v in self.voxels),
            "kind": "standing",
        }
        if any(self.emissive):
            entry["emissive_palette"] = self.emissive
        return entry


# Donor palette tones (pack palettes, see module docstring).
HEAVY = (121, 129, 139)
HEAVY_LT = (179, 186, 190)
HEAVY_MID = (101, 108, 118)
HEAVY_DK = (63, 69, 78)
HEAVY_XDK = (36, 40, 48)
BLACK = (16, 17, 22)
RED = (186, 64, 32)
RED_DK = (135, 31, 12)
GREEN = (96, 106, 44)
GREEN_DK = (52, 57, 24)
PALE = (172, 174, 166)
PALE_GREEN = (181, 200, 160)
OVEN_GREY = (132, 132, 132)
OVEN_DK = (65, 65, 65)
GLASS_BLUE = (52, 58, 104)  # f_oven glass (73,78,148) darkened
GLASS_PALE = (177, 181, 242)
HAZARD_YELLOW = (210, 170, 40)
BRICK = (166, 85, 61)
BRICK_LT = (194, 117, 78)
BRICK_MID = (142, 71, 54)
BRICK_DK = (110, 52, 45)
MORTAR = (76, 35, 34)
# Light mortar (f_fireplace palette tone): pass-2 brick
# read -- dark mortar merged the courses into one red
# slab at 1x; pale joints separate every brick.
MORTAR_LT = (129, 105, 98)
FIRE_BRICK_PALE = (194, 117, 78)  # = BRICK_LT, fire_brick


def nanofab():
    """Great column factory: plinth, three stacked printer
    decks around a tall glazed fabrication chamber (front
    + back), robotic assembler arm + print bed inside,
    side vent stacks and feed pipes, cap with status
    beacon. Height 60."""
    m = Model(60)
    # Plinth + feet.
    m.box(4, 27, 0, 2, 4, 27, HEAVY_XDK)
    m.box(5, 26, 3, 4, 5, 26, HEAVY_DK)
    # Main column body x7..24 z7..24.
    m.box(5, 26, 5, 53, 5, 26, HEAVY)
    # Corner posts proud, darker (reads as frame from
    # every side, no flat slab faces).
    for x0, z0 in [(4, 4), (26, 4), (4, 26), (26, 26)]:
        m.box(x0, x0 + 1, 5, 53, z0, z0 + 1, HEAVY_DK)
    # Printer deck bands wrapping the column.
    for y in (16, 17, 32, 33, 48, 49):
        m.box(4, 27, y, y, 4, 27, HEAVY_MID)
    # Fabrication chamber: glazed recess front (+z) and
    # back, dark interior, print bed, gantry + arm.
    for z_face, z_in, sgn in [(27, 26, 1), (4, 5, -1)]:
        # Chamber frame proud of the body.
        m.box(8, 23, 18, 47, z_face, z_face, HEAVY_DK)
        m.box(10, 21, 20, 45, z_face, z_face, GLASS_BLUE)
        # Glass with pale diagonal sheen + lit interior
        # strip at the chamber roof (emissive code 1).
        m.box(10, 21, 20, 45, z_in, z_in, BLACK)
        for i in range(10):
            m.set(10 + i, 24 + i * 2, z_face, GLASS_PALE)
        m.box(10, 21, 44, 45, z_face, z_face, PALE_GREEN, emissive=1)
        # Print bed + half-printed object + gantry rail.
        m.box(10, 21, 20, 21, z_face, z_face, HEAVY_LT)
        m.box(14, 17, 22, 26, z_face, z_face, RED)
        m.box(10, 21, 38, 38, z_face, z_face, HEAVY_LT)
        # Robotic assembler arm: shoulder, upper arm,
        # forearm down to the print, red joints.
        m.box(19, 20, 36, 39, z_face, z_face, HEAVY_XDK)
        m.beam(19, 37, z_face, 16, 33, z_face, HEAVY_LT)
        m.set(16, 33, z_face, RED)
        m.beam(16, 33, z_face, 15, 28, z_face, HEAVY_LT)
        m.set(15, 27, z_face, RED_DK)
    # Side vent stacks + vertical feed pipes (both sides).
    for x_face in (4, 27):
        for y in (10, 26, 42):
            m.box(x_face, x_face, y, y + 5, 10, 21, HEAVY_XDK)
            for yy in range(y + 1, y + 5, 2):
                m.box(x_face, x_face, yy, yy, 11, 20, HEAVY_MID)
        m.box(x_face, x_face, 5, 53, 6, 7, RED_DK)
        m.box(x_face, x_face, 5, 53, 24, 25, HEAVY_DK)
    # Lower service hatch front/back + status lights.
    for z_face in (27, 4):
        m.box(10, 21, 7, 13, z_face, z_face, HEAVY_DK)
        m.box(12, 19, 8, 12, z_face, z_face, HEAVY_MID)
        m.set(13, 14, z_face, PALE_GREEN, emissive=1)
        m.set(16, 14, z_face, HAZARD_YELLOW, emissive=1)
        m.set(19, 14, z_face, RED, emissive=1)
    # Cap: stepped crown, exhaust stack, beacon.
    m.box(4, 27, 54, 55, 4, 27, HEAVY_DK)
    m.box(9, 22, 56, 57, 9, 22, HEAVY)
    m.cyl_y(16, 16, 3.4, 58, 58, HEAVY_MID)
    m.cyl_y(16, 16, 1.8, 59, 59, RED, emissive=1)
    return m


def cvd():
    """Deposition chamber cabinet: squat wide body, round
    chamber hatch with porthole + wheel handle front and
    back, gas manifold pipes + two feed cylinders on top,
    side coolant fins. Height 48, wider than nanofab."""
    m = Model(48)
    # Skid base + body x3..28 z6..25.
    m.box(2, 29, 0, 2, 5, 26, HEAVY_XDK)
    m.box(3, 28, 3, 38, 6, 25, HEAVY_MID)
    m.box(3, 28, 3, 5, 6, 25, HEAVY_DK)
    # Top deck.
    m.box(2, 29, 39, 40, 5, 26, HEAVY)
    # Chamber hatch front (+z) and back: raised ring,
    # dark porthole glass, hub + spokes (wheel handle).
    for z_face, z_ring in [(26, 27), (5, 4)]:
        m.ring_z(16, 22, 11.5, 8.5, z_face, HEAVY_LT)
        m.ring_z(16, 22, 11.5, 9.5, z_ring, HEAVY_DK)
        m.disc_z(16, 22, 8.5, z_face, BLACK)
        m.disc_z(16, 22, 6.5, z_ring, GLASS_BLUE)
        # Diamond-coating glow inside the porthole.
        m.disc_z(16, 22, 3.0, z_ring, GLASS_PALE, emissive=1)
        # Wheel: hub + 4 spokes proud of the glass.
        m.disc_z(16, 22, 1.8, z_ring, RED_DK)
        m.ring_z(16, 22, 7.6, 6.6, z_ring, HEAVY_XDK)
        for dx, dy in [(1, 1), (-1, 1), (1, -1), (-1, -1)]:
            m.beam(16, 22, z_ring, 16 + dx * 5, 22 + dy * 5, z_ring, HEAVY_XDK)
        # Hinge blocks + latch.
        m.box(4, 6, 19, 25, z_face, z_ring, HEAVY_XDK)
        m.box(26, 27, 20, 24, z_face, z_ring, RED_DK)
    # Control strip under the hatch, both faces: dark
    # panel, lit readouts, red stop.
    for z_face in (26, 5):
        m.box(7, 24, 6, 10, z_face, z_face, HEAVY_XDK)
        m.box(8, 14, 7, 9, z_face, z_face, PALE_GREEN, emissive=1)
        m.box(16, 19, 7, 9, z_face, z_face, GLASS_BLUE, emissive=1)
        m.set(22, 8, z_face, RED, emissive=1)
        m.set(23, 8, z_face, HAZARD_YELLOW, emissive=1)
    # Side coolant fins + pipe runs.
    for x_face in (2, 29):
        for z in range(8, 25, 4):
            m.box(x_face, x_face, 8, 34, z, z + 1, HEAVY_DK)
        m.box(x_face, x_face, 35, 36, 7, 24, RED_DK)
    # Gas manifold on the deck: two feed cylinders
    # (hydrogen / process gas) with caps, pipes arcing
    # down into the chamber top, centre vent stack.
    for cx, body in [(8, HEAVY_LT), (24, GREEN)]:
        m.cyl_y(cx, 16, 3.6, 41, 45, body)
        m.cyl_y(cx, 16, 2.2, 46, 46, HEAVY_DK)
        m.cyl_y(cx, 16, 1.2, 47, 47, RED_DK)
        m.beam(cx, 44, 16, 16, 42, 16, HEAVY_DK, thick=0)
    m.cyl_y(16, 16, 2.6, 41, 44, HEAVY_DK)
    m.cyl_y(16, 16, 3.4, 45, 45, HEAVY_XDK)
    return m


def milking():
    """Dairy milking machine: stainless receiving tank on
    a green frame, domed lid + vacuum pump box, four
    teat cups hanging at the front on hoses from the
    claw, milk bucket beside the frame. Height 38."""
    m = Model(38)
    steel = PALE
    steel_dk = (135, 142, 129)
    # Frame: four legs + stretchers (green, donor tone).
    for x0, z0 in [(7, 7), (23, 7), (7, 23), (23, 23)]:
        m.box(x0, x0 + 1, 0, 15, z0, z0 + 1, GREEN)
        m.box(x0 - 1, x0 + 2, 0, 1, z0 - 1, z0 + 2, GREEN_DK)
    m.box(7, 24, 12, 13, 7, 8, GREEN)
    m.box(7, 24, 12, 13, 23, 24, GREEN)
    m.box(7, 8, 12, 13, 7, 24, GREEN)
    m.box(23, 24, 12, 13, 7, 24, GREEN)
    m.box(7, 24, 3, 4, 23, 24, GREEN_DK)
    m.box(7, 24, 3, 4, 7, 8, GREEN_DK)
    # Receiving tank: cylinder with banding, conical
    # bottom outlet, domed lid, top inlet pipes.
    m.cyl_y(16, 15, 8.6, 14, 15, steel_dk)
    m.cyl_y(16, 15, 7.6, 16, 30, steel)
    m.ring_y(16, 15, 8.7, 7.6, 20, 20, steel_dk)
    m.ring_y(16, 15, 8.7, 7.6, 26, 26, steel_dk)
    # Sight glass strip front + back (milk level).
    for z in (23, 7):
        m.box(15, 16, 17, 29, z, z, GLASS_PALE)
        m.box(15, 16, 17, 23, z, z, (238, 234, 196))
    m.cyl_y(16, 15, 6.5, 31, 32, steel)
    m.cyl_y(16, 15, 4.2, 33, 33, steel_dk)
    m.cyl_y(16, 15, 1.6, 34, 35, GREEN_DK)
    # Outlet tap under the tank.
    m.box(15, 16, 9, 13, 14, 15, steel_dk)
    m.set(17, 11, 15, RED_DK)
    # Vacuum pump box on the frame side + motor cylinder.
    m.box(24, 29, 14, 21, 10, 20, GREEN)
    m.box(24, 29, 14, 15, 10, 20, GREEN_DK)
    m.cyl_y(27, 15, 2.6, 22, 25, HEAVY_DK)
    m.box(29, 29, 17, 19, 13, 17, BLACK)
    # Pulsator + claw at the front, four teat cups
    # hanging on hoses (the dairy read), mirrored at the
    # back so the silhouette works from behind.
    for z_claw, z_cup, sgn in [(26, 28, 1), (5, 3, -1)]:
        m.box(13, 18, 26, 29, z_claw, z_claw, HEAVY_XDK)
        m.set(15, 30, z_claw, RED)
        for cx in (7, 12, 19, 24):
            # Hose from claw arcing down to the cup.
            m.beam(15, 27, z_claw, cx, 19, z_cup, BLACK, thick=0)
            # Teat cup: steel shell + dark liner tip.
            m.cyl_y(cx, z_cup, 2.5, 14, 19, steel_dk)
            m.cyl_y(cx, z_cup, 2.6, 18, 19, GREEN)
            m.cyl_y(cx, z_cup, 1.7, 10, 13, BLACK)
        # Main milk hose from claw up to the tank lid.
        m.beam(16, 29, z_claw, 16, 33, 15 + 6 * sgn, BLACK)
    # Milk bucket on the ground beside the frame.
    m.cyl_y(27, 26, 3.4, 0, 1, steel_dk)
    m.cyl_y(27, 26, 3.0, 2, 6, steel)
    m.cyl_y(27, 26, 2.4, 7, 7, (238, 234, 196))
    m.beam(24, 7, 26, 27, 10, 26, steel_dk)
    m.beam(30, 7, 26, 27, 10, 26, steel_dk)
    return m


def reactor():
    """Naval reactor core: massive cylindrical pressure
    vessel on a shield plinth, domed head with lifting
    lugs, coolant pipes around the barrel, hazard band,
    trefoil plates front/back, green core window.
    Height 56."""
    m = Model(56)
    # Shield plinth: octagonal-ish stepped base.
    m.cyl_y(16, 16, 14.5, 0, 2, HEAVY_XDK)
    m.cyl_y(16, 16, 13.5, 3, 5, HEAVY_DK)
    # Hazard band around the plinth (yellow/black
    # diagonal striping by angle).
    for z in range(32):
        for x in range(32):
            dx, dz = x - 16, z - 16
            d2 = dx * dx + dz * dz
            if 12.4 ** 2 < d2 <= 13.6 ** 2:
                ang = math.atan2(dz, dx)
                stripe = int((ang + math.pi) / (math.pi / 8)) % 2
                m.set(x, 4, z, HAZARD_YELLOW if stripe else BLACK)
                m.set(x, 5, z, BLACK if stripe else HAZARD_YELLOW)
    # Pressure vessel barrel + reinforcing rings.
    m.cyl_y(16, 16, 11.5, 6, 40, HEAVY_MID)
    for y in (12, 24, 36):
        m.ring_y(16, 16, 12.3, 10.8, y, y + 1, HEAVY_DK)
    # Vertical coolant pipes around the barrel.
    for i in range(8):
        ang = i * math.pi / 4 + math.pi / 4
        px = round(16 + 12.6 * math.cos(ang))
        pz = round(16 + 12.6 * math.sin(ang))
        m.cyl_y(px, pz, 1.7, 8, 38, HEAVY)
        m.cyl_y(px, pz, 2.1, 8, 9, HEAVY_DK)
        m.cyl_y(px, pz, 2.1, 37, 38, HEAVY_DK)
    # Domed head: stepped rings + top nozzle + lugs.
    m.cyl_y(16, 16, 11.8, 41, 42, HEAVY_DK)
    m.cyl_y(16, 16, 10.2, 43, 45, HEAVY)
    m.cyl_y(16, 16, 8.0, 46, 48, HEAVY)
    m.cyl_y(16, 16, 5.4, 49, 50, HEAVY_MID)
    m.cyl_y(16, 16, 3.0, 51, 53, HEAVY_DK)
    m.cyl_y(16, 16, 1.6, 54, 54, RED, emissive=1)
    for lx, lz in [(8, 16), (24, 16), (16, 8), (16, 24)]:
        m.box(lx - 1, lx, 44, 47, lz - 1, lz, HEAVY_XDK)
    # Trefoil plates front (+z) and back: yellow disc,
    # black trefoil (centre + three blades), on the
    # barrel; green core window beneath each plate.
    for z_face in (29, 2):
        m.disc_z(16, 30, 7.4, z_face, HAZARD_YELLOW)
        m.ring_z(16, 30, 7.4, 6.5, z_face, BLACK)
        m.disc_z(16, 30, 1.5, z_face, BLACK)
        for ang in (math.pi / 2, math.pi / 2 + 2.094, math.pi / 2 + 4.189):
            bx = 16 + 4.2 * math.cos(ang)
            by = 30 + 4.2 * math.sin(ang)
            m.disc_z(bx, by, 2.5, z_face, BLACK)
        # Core window: green glow slit with frame.
        m.box(12, 19, 15, 19, z_face, z_face, HEAVY_XDK)
        m.box(13, 18, 16, 18, z_face, z_face, PALE_GREEN, emissive=1)
    # Side steam outlet pipes (both sides) with valves.
    for x_face, sgn in [(28, 1), (3, -1)]:
        m.beam(16 + 11 * sgn, 34, 16, x_face, 34, 16, HEAVY, thick=1)
        m.beam(x_face, 34, 16, x_face, 18, 16, HEAVY, thick=1)
        m.cyl_y(x_face, 16, 2.4, 15, 17, RED_DK)
    return m


def brick_oven_base():
    """Flat stacked-brick assembly (not yet an oven):
    low platform of brick courses with LIGHT mortar
    joints (pass 2: dark mortar read as one red slab),
    staggered per-brick tones on every face, paved top
    with mortar grid, incomplete top course of separate
    gapped bricks with a front gap where the mouth will
    open, loose brick stack. No firebox/ash: the def
    has no FIRE_CONTAINER and is "not quite an oven"
    (that is t_brick_oven). Height 11."""
    m = Model(11)
    tones = [BRICK, BRICK_MID, BRICK_LT, BRICK_DK]
    m.box(2, 29, 0, 8, 2, 29, BRICK_MID)
    # Three courses of 2-high bricks + 1 mortar line,
    # staggered joints, per-brick tone variation.
    for y in range(9):
        course = y // 3
        if y % 3 == 2:
            m.box(2, 29, y, y, 29, 29, MORTAR_LT)
            m.box(2, 29, y, y, 2, 2, MORTAR_LT)
            m.box(2, 2, y, y, 2, 29, MORTAR_LT)
            m.box(29, 29, y, y, 2, 29, MORTAR_LT)
            continue
        off = 3 if course % 2 else 0
        for x in range(2, 30):
            joint = (x + off) % 7 == 0
            m.set(x, y, 29, MORTAR_LT if joint
                  else tones[(x // 7 + course) % 4])
            m.set(x, y, 2, MORTAR_LT if (x + 3 + off) % 7 == 0
                  else tones[(x // 7 + course + 1) % 4])
        for z in range(2, 30):
            joint = (z + off) % 7 == 0
            m.set(2, y, z, MORTAR_LT if joint
                  else tones[(z // 7 + course + 2) % 4])
            m.set(29, y, z, MORTAR_LT if (z + 3 + off) % 7 == 0
                  else tones[(z // 7 + course + 3) % 4])
    # Paved top: brick grid with light mortar joints and
    # a pale worn centre (the future oven floor).
    for z in range(2, 30):
        for x in range(2, 30):
            joint = x % 7 == 0 or z % 7 == 0
            if joint:
                tone = MORTAR_LT
            elif 11 <= x <= 20 and 11 <= z <= 20:
                tone = FIRE_BRICK_PALE
            else:
                tone = tones[(x // 7 + z // 7) % 4]
            m.set(x, 8, z, tone)
    # Incomplete top course: SEPARATE bricks (mortar gaps
    # between them) on three sides, wide front gap where
    # the mouth will open, one brick laid askew.
    def ring_brick(x0, z0, along_x, tone):
        if along_x:
            m.box(x0, x0 + 5, 9, 10, z0, z0 + 2, tone)
            m.box(x0, x0 + 5, 10, 10, z0, z0, MORTAR_LT)
        else:
            m.box(x0, x0 + 2, 9, 10, z0, z0 + 5, tone)
            m.box(x0, x0, 10, 10, z0, z0 + 5, MORTAR_LT)
    for i, x in enumerate((3, 10, 17, 24)):
        ring_brick(x, 3, True, tones[i % 4])          # back
    for i, x in enumerate((3, 22)):
        ring_brick(x, 26, True, tones[(i + 1) % 4])   # front stubs
    for i, z in enumerate((10, 17)):
        ring_brick(3, z, False, tones[(i + 2) % 4])   # west
        ring_brick(26, z, False, tones[(i + 3) % 4])  # east
    # Loose stack + single bricks waiting on the paving.
    m.box(22, 27, 9, 9, 20, 22, BRICK_LT)
    m.box(23, 27, 10, 10, 20, 22, BRICK)
    m.box(6, 11, 9, 9, 20, 22, BRICK_MID)
    m.box(13, 17, 9, 9, 24, 26, BRICK_DK)
    return m

BUILDERS = {
    "t_nanofab_body": nanofab,
    "t_cvdbody": cvd,
    "t_milking_machine": milking,
    "t_nuclear_reactor": reactor,
    "t_brick_oven_base": brick_oven_base,
}


def build_model_entry(target_id, material_index):
    """Pack model entry for a D3 id, or None if not D3."""
    builder = BUILDERS.get(target_id)
    if builder is None:
        return None
    return builder().to_entry(material_index)
