"""Voxel model builders for the ASCII-fallback asset programme.

One builder function per entity id, authored from the entity's
row in `entities.md` (the plan appendix). Models follow the
export's conventions, learned from neighbouring entries in
ultica_run1 (f_chair decoded 2026-12-01):

  * grid is [width x, height y, depth z] model voxels, 32 voxels
    per tile; furniture occupies a 32x32 footprint at most;
  * the model FACES +z: the backrest / rear of the object sits
    at LOW z, the front edge at HIGH z (f_chair: backrest at
    z~11 of its 11..21 footprint, seat front at z~20);
  * y is up, y=0 is the floor of the tile;
  * a real chair (f_chair) is 26 voxels tall with its seat top
    at y~13 — generated furniture matches that scale;
  * voxel colours are flat albedo RGB (the engine shades them);
    EMPTY cells are simply absent from the build.

A builder returns a `Model` (size, palette, voxel index list in
the export's `(y * depth + z) * width + x` order, EMPTY =
0xFFFF). `BUILDERS` maps entity id -> (batch, builder fn); the
generator emits entries for exactly the ids present here (or an
explicit --ids subset), so a QA batch lands by adding builders
and re-running the generator.
"""

EMPTY = 0xFFFF


class Model:
    def __init__(self, size, palette, voxels):
        self.size = size          # [w, h, d]
        self.palette = palette    # [[r, g, b], ...]
        self.voxels = voxels      # list of u16 palette indices / EMPTY

    def solid_count(self):
        return sum(1 for v in self.voxels if v != EMPTY)


class Builder:
    """Accumulates coloured voxels in a 32 x H x 32 grid."""

    def __init__(self, height=32):
        self.w, self.h, self.d = 32, height, 32
        self.cells = {}           # (x, y, z) -> (r, g, b)

    def set(self, x, y, z, color):
        if 0 <= x < self.w and 0 <= y < self.h and 0 <= z < self.d:
            self.cells[(x, y, z)] = color

    def box(self, x0, y0, z0, x1, y1, z1, color):
        """Filled box, inclusive bounds."""
        for y in range(y0, y1 + 1):
            for z in range(z0, z1 + 1):
                for x in range(x0, x1 + 1):
                    self.set(x, y, z, color)

    def cyl_y(self, cx, cz, r, y0, y1, color):
        """Vertical cylinder (disc stack), centre (cx, cz)."""
        r2 = r * r
        for z in range(int(cz - r), int(cz + r) + 1):
            for x in range(int(cx - r), int(cx + r) + 1):
                if (x - cx) ** 2 + (z - cz) ** 2 <= r2:
                    for y in range(y0, y1 + 1):
                        self.set(x, y, z, color)

    def build(self):
        palette = []
        index = {}
        voxels = [EMPTY] * (self.w * self.h * self.d)
        for (x, y, z), color in self.cells.items():
            if color not in index:
                index[color] = len(palette)
                palette.append(list(color))
            voxels[(y * self.d + z) * self.w + x] = index[color]
        return Model([self.w, self.h, self.d], palette, voxels)


# ---------------------------------------------------------------- batch 1

# f_barber_chair — "A classic barber chair: a heavy reclining
# chair with a padded cloth seat, backrest, and adjustable
# headrest in dark gray upholstery, mounted on a round hydraulic
# pedestal base of polished steel with a pump pedal and a curved
# metal footrest."
BARBER_UPH = (74, 74, 80)       # dark gray upholstery (def colour)
BARBER_UPH_L = (94, 94, 102)    # worn top faces of the cushions
BARBER_UPH_D = (56, 56, 62)     # shaded upholstery (rear / seams)
BARBER_STEEL = (182, 186, 192)  # polished steel
BARBER_STEEL_M = (150, 154, 160)
BARBER_STEEL_D = (108, 112, 118)


def build_barber_chair():
    b = Builder(32)
    # Round hydraulic pedestal: broad disc base + column.
    b.cyl_y(16, 15, 9, 0, 1, BARBER_STEEL_M)
    b.cyl_y(16, 15, 8, 2, 2, BARBER_STEEL)
    b.cyl_y(16, 15, 3, 3, 8, BARBER_STEEL)
    b.cyl_y(16, 15, 4, 7, 9, BARBER_STEEL_D)   # hydraulic housing
    # Pump pedal: linkage rod + treadle bar in front of the column.
    b.box(15, 6, 19, 16, 8, 24, BARBER_STEEL_M)
    b.box(12, 5, 24, 19, 6, 27, BARBER_STEEL_D)
    # Footrest: two arms reaching forward from under the seat and
    # a ridged rest plate at shin height.
    b.box(9, 8, 20, 10, 9, 26, BARBER_STEEL_M)
    b.box(21, 8, 20, 22, 9, 26, BARBER_STEEL_M)
    b.box(9, 7, 25, 22, 8, 28, BARBER_STEEL)
    b.box(9, 9, 28, 22, 9, 29, BARBER_STEEL_M)  # heel bar
    # Under-seat mechanism plate.
    b.box(8, 10, 6, 23, 11, 24, BARBER_STEEL_D)
    # Seat cushion: plump, lighter on top, rolled front edge.
    b.box(7, 12, 6, 24, 14, 24, BARBER_UPH)
    b.box(8, 15, 7, 23, 15, 23, BARBER_UPH_L)
    b.box(8, 12, 24, 23, 14, 25, BARBER_UPH)
    # Armrests: steel supports + padded arms.
    for x0 in (5, 25):
        b.box(x0, 15, 9, x0 + 1, 18, 11, BARBER_STEEL_M)
        b.box(x0, 15, 18, x0 + 1, 18, 20, BARBER_STEEL_M)
    b.box(4, 19, 8, 7, 20, 22, BARBER_UPH)
    b.box(24, 19, 8, 27, 20, 22, BARBER_UPH)
    b.box(5, 21, 9, 6, 21, 21, BARBER_UPH_L)
    b.box(25, 21, 9, 26, 21, 21, BARBER_UPH_L)
    # Backrest: reclines as it rises (front face steps back 2 over
    # its height), upholstered front, darker rear, seam row.
    for y in range(15, 28):
        front = 6 - (y - 15) * 2 // 12
        b.box(8, y, front - 3, 23, y, front, BARBER_UPH)
        b.box(8, y, front - 3, 23, y, front - 3, BARBER_UPH_D)
        if y == 21:
            b.box(8, y, front, 23, y, front, BARBER_UPH_D)
    # Headrest: twin steel posts + padded cushion above the back.
    top_front = 6 - 2
    b.box(12, 28, top_front - 3, 13, 29, top_front - 2, BARBER_STEEL)
    b.box(18, 28, top_front - 3, 19, 29, top_front - 2, BARBER_STEEL)
    b.box(11, 29, top_front - 3, 20, 31, top_front, BARBER_UPH)
    b.box(11, 29, top_front, 20, 31, top_front, BARBER_UPH_L)
    return b.build()


# f_exam_chair — "A medical exam chair bolted to the floor: a
# padded examination chair with an adjustable backrest and leg
# supports on a fixed steel pedestal base, with an articulated
# overhead examination light mounted above it on a swing arm."
EXAM_VIN = (168, 176, 174)      # pale clinical vinyl
EXAM_VIN_L = (198, 206, 202)
EXAM_VIN_D = (138, 146, 144)
EXAM_STEEL = (150, 154, 160)
EXAM_STEEL_D = (94, 98, 104)
EXAM_FRAME = (66, 70, 76)       # dark bolted base frame
EXAM_SHADE = (118, 122, 128)
EXAM_LAMP = (246, 244, 224)     # the lamp face


def build_exam_chair():
    # Reworked after Joey's batch-1 verdict ("looks wrong";
    # barber chair signed off, this one looped back). Fixes:
    # flat seat (the "commode pan" was the flat lamp slab's
    # square shadow + the inset top pad's tray rim), a domed
    # lamp head on an articulated arm, a 3-section padded back
    # instead of the banded slab, and legrests carried at seat
    # level on visible rails instead of hanging blocks.
    b = Builder(32)
    # Bolted base: heavy rectangular plate (NOT a round disc —
    # the fixed-vs-hydraulic tell against the barber chair).
    b.box(9, 0, 7, 22, 1, 24, EXAM_FRAME)
    for (x, z) in ((10, 8), (21, 8), (10, 23), (21, 23)):
        b.set(x, 2, z, EXAM_STEEL_D)  # bolt heads
    # Boxy pedestal column with a proud front panel.
    b.box(12, 2, 10, 19, 10, 21, EXAM_STEEL_D)
    b.box(13, 3, 21, 18, 9, 21, EXAM_STEEL)
    # Pull-out step plate at the base front.
    b.box(11, 1, 25, 20, 2, 29, EXAM_STEEL)
    b.box(11, 2, 26, 20, 2, 26, EXAM_STEEL_D)
    b.box(11, 2, 28, 20, 2, 28, EXAM_STEEL_D)
    # Seat cushion: FLAT pad — the top layer spans the full
    # footprint, one level surface with no inset rim or pan.
    b.box(7, 11, 6, 24, 13, 23, EXAM_VIN)
    b.box(7, 14, 6, 24, 14, 23, EXAM_VIN_L)
    # Split legrest: two padded supports extending forward AT
    # SEAT LEVEL (tops flush with the seat top), a clear gap
    # between them, each carried on a steel rail that runs
    # from the pedestal front out under the pad.
    for x0 in (8, 18):
        b.box(x0 + 1, 9, 19, x0 + 4, 10, 30, EXAM_STEEL_D)   # rail
        b.box(x0, 11, 24, x0 + 5, 13, 31, EXAM_VIN)          # pad
        b.box(x0, 14, 24, x0 + 5, 14, 31, EXAM_VIN_L)        # pad top
    # Backrest: THREE thick padded sections, each stepping
    # back 1 (a slight recline in 2 steps, not 13 per-row
    # steps — no fine banding), shaded rear skin, a light
    # crown row on each section's front top edge.
    for (y0, front) in ((14, 7), (17, 6), (20, 5)):
        b.box(8, y0, front - 3, 23, y0 + 2, front, EXAM_VIN)
        b.box(8, y0, front - 3, 23, y0 + 2, front - 3, EXAM_VIN_D)
        b.box(9, y0 + 2, front, 22, y0 + 2, front, EXAM_VIN_L)
    # Headrest cushion on short posts above the back.
    b.box(12, 23, 3, 13, 23, 4, EXAM_STEEL_D)
    b.box(18, 23, 3, 19, 23, 4, EXAM_STEEL_D)
    b.box(11, 24, 2, 20, 26, 5, EXAM_VIN)
    b.box(11, 24, 5, 20, 26, 5, EXAM_VIN_L)
    # Exam light: floor pole behind the chair's left rear, a
    # chunky knuckle, and a stepped articulated arm arcing
    # forward over the seat to a DOMED lamp head — flared rim,
    # bright lens recessed under the dome — hovering over the
    # rear-centre of the seat.
    b.box(3, 0, 2, 6, 1, 5, EXAM_FRAME)                       # lamp foot
    b.box(4, 2, 3, 5, 25, 4, EXAM_STEEL_D)                    # pole
    b.box(3, 25, 2, 6, 27, 5, EXAM_STEEL_D)                   # knuckle
    b.box(6, 27, 3, 10, 28, 4, EXAM_STEEL)                    # arm seg 1
    b.box(10, 28, 4, 13, 29, 7, EXAM_STEEL)                   # arm seg 2
    b.box(13, 27, 7, 15, 28, 11, EXAM_STEEL)                  # arm seg 3
    b.box(15, 27, 11, 17, 27, 13, EXAM_STEEL_D)               # head joint
    # Dome shade: ROUND in plan (disc layers) — a square-plan
    # head casts a square shadow on the seat that reads as a
    # hole; the round dome's shadow reads as a lamp shadow.
    b.cyl_y(16, 12, 2, 26, 26, EXAM_SHADE)                    # dome cap
    b.cyl_y(16, 12, 3, 25, 25, EXAM_SHADE)                    # dome flare
    b.cyl_y(16, 12, 3, 24, 24, EXAM_SHADE)                    # rim
    b.cyl_y(16, 12, 3, 23, 23, EXAM_SHADE)                    # lens ring
    b.cyl_y(16, 12, 2, 23, 23, EXAM_LAMP)                     # lens underside
    return b.build()


# ---------------------------------------------------------------- batch 2
# The STACK family: 24 furniture defs — 8 materials x 3 heights
# (short / mid / tall). Each material gets a parametric builder
# whose STRUCTURE differs per material (offset brick courses,
# alternating log layers, hex-packed pipe bores, flat plank
# layers, ribbed rebar bundles, parallel pole bundles, a
# jumbled stick heap) — not one pile recoloured. Heights are
# genuinely graduated against the chair scale (seat top ~14):
# short ~knee (10-13), mid ~shoulders (22-25), tall well above
# head (36-43). Deterministic hash variation only — the build
# must be reproducible byte-for-byte.


def _h(*nums):
    """Small deterministic hash for per-piece colour variation."""
    x = 0x811C9DC5
    for n in nums:
        x = ((x ^ (n & 0xFFFFFFFF)) * 0x01000193) & 0xFFFFFFFF
        x ^= x >> 13
    return x


def _pick(palette, *seed):
    return palette[_h(*seed) % len(palette)]


def _disc(r2max):
    """Offsets (a, b) with a^2 + b^2 <= r2max, sorted."""
    r = int(r2max ** 0.5) + 1
    return [(a, b) for b in range(-r, r + 1) for a in range(-r, r + 1)
            if a * a + b * b <= r2max]


def _hcyl(b, axis, c_cross, c_up, r2max, a0, a1, color_fn):
    """Horizontal cylinder. axis 'x': cross-section in (z, y),
    centred (c_cross=z, c_up=y), running x=a0..a1. axis 'z':
    cross-section in (x, y), running z=a0..a1.
    color_fn(along, r2, x, y, z) -> colour or None (skip)."""
    for da, db in _disc(r2max):
        r2 = da * da + db * db
        for a in range(a0, a1 + 1):
            if axis == "x":
                x, y, z = a, c_up + db, c_cross + da
            else:
                x, y, z = c_cross + da, c_up + db, a
            col = color_fn(a - a0, r2, x, y, z)
            if col is not None:
                b.set(x, y, z, col)


# --- bricks: dry-stacked offset courses over a seam underlay ---

def _brick_pile(courses, brick_len, brick_h, brick_dep, depth_rows,
                tones, seam, seed, grid_h, fleck=None, fleck_pct=0,
                burnt=None):
    b = Builder(grid_h)
    x_lo, x_hi = 2, 29
    z_lo = 3
    z_hi = z_lo + depth_rows * brick_dep - 1
    pitch_x = brick_len + 1
    for c in range(courses):
        y0 = c * brick_h
        # Seam underlay: any joint or jitter gap reads as shadow.
        b.box(x_lo, y0, z_lo, x_hi, y0 + brick_h - 1, z_hi, seam)
        offset = (pitch_x // 2) if c % 2 else 0
        # Phase guard: if a vertical joint would land exactly on
        # the +x end face, EVERY row's joint coincides there and
        # the whole end face of the course reads as seam instead
        # of brick headers. Shift the course phase by 1.
        j = x_lo - offset + brick_len
        while j < x_hi:
            j += pitch_x
        if j == x_hi:
            offset = offset - 1 if offset > 0 else -1
        for r in range(depth_rows):
            z0 = z_lo + r * brick_dep
            k = 0
            x = x_lo - offset
            while x <= x_hi:
                bx0, bx1 = max(x, x_lo), min(x + brick_len - 1, x_hi)
                if bx1 >= bx0:
                    tone = _pick(tones, seed, c, r, k)
                    if burnt is not None and _h(seed, c, r, k, 77) % 100 < 9:
                        tone = burnt
                    for bx in range(bx0, bx1 + 1):
                        for by in range(y0, y0 + brick_h):
                            for bz in range(z0, z0 + brick_dep):
                                col = tone
                                if fleck is not None and (
                                        bx in (bx0, bx1) or bz in (z_lo, z_hi)
                                        or by == y0 + brick_h - 1) \
                                        and _h(seed, bx, by, bz) % 100 < fleck_pct:
                                    col = fleck
                                b.set(bx, by, bz, col)
                x += pitch_x
                k += 1
    return b.build()


# Adobe: big chunky mud bricks, earthy browns, straw flecks.
ADOBE_TONES = [(146, 110, 72), (138, 102, 66), (154, 118, 78), (130, 96, 62)]
ADOBE_SEAM = (94, 70, 45)
ADOBE_STRAW = (198, 166, 94)


def _adobe(courses, grid_h):
    return _brick_pile(courses, 10, 4, 5, 5, ADOBE_TONES, ADOBE_SEAM,
                       1101, grid_h, fleck=ADOBE_STRAW, fleck_pct=4)


# Fired brick: smaller standard bricks, red-browns, kiln variation.
BRICK_TONES = [(158, 74, 52), (150, 68, 48), (166, 82, 58), (144, 64, 44),
               (158, 74, 52)]
BRICK_SEAM = (96, 64, 52)
BRICK_BURNT = (108, 54, 44)


def _brick(courses, grid_h):
    return _brick_pile(courses, 8, 3, 4, 5, BRICK_TONES, BRICK_SEAM,
                       2202, grid_h, burnt=BRICK_BURNT)


# --- logs: alternating-direction layers, bark sides, ringed ends ---

LOG_BARK = [(106, 79, 51), (98, 72, 46), (114, 86, 56)]
LOG_BARK_D = (84, 61, 38)
# Diameter-7 disc as per-row halfwidths — genuinely round in
# plan (a squared disc reads as a crate, not a log).
LOG_ROWS = {-3: 1, -2: 2, -1: 3, 0: 3, 1: 3, 2: 2, 3: 1}


def _hcyl_mask(b, axis, c_cross, c_up, rows, a0, a1, color_fn):
    """Horizontal cylinder with an explicit disc mask.
    rows: {d_up: halfwidth}. color_fn(along, da, db, rim, x, y, z)
    where rim marks disc-boundary cells."""
    cells = {(da, db) for db, hw in rows.items()
             for da in range(-hw, hw + 1)}

    def rim(da, db):
        return any((da + dx, db + dy) not in cells
                   for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)))

    for da, db in cells:
        for a in range(a0, a1 + 1):
            if axis == "x":
                x, y, z = a, c_up + db, c_cross + da
            else:
                x, y, z = c_cross + da, c_up + db, a
            col = color_fn(a - a0, da, db, rim(da, db), x, y, z)
            if col is not None:
                b.set(x, y, z, col)


def _log_ends(r2, rim):
    if rim:
        return (96, 71, 45)  # bark ring at the rim
    if r2 <= 2:
        return (222, 200, 158)
    if r2 <= 5:
        return (207, 181, 138)
    return (196, 166, 118)


def _log_pile(layers, grid_h):
    b = Builder(grid_h)
    for layer in range(layers):
        cy = 3 + layer * 6
        along_x = layer % 2 == 0
        for c in (6, 12, 18, 24):
            def fn(along, da, db, rim, x, y, z, c=c, layer=layer):
                if along in (0, 25):
                    return _log_ends(da * da + db * db, rim)
                if rim and _h(3303, layer, c, along // 3) % 7 == 0:
                    return LOG_BARK_D
                return _pick(LOG_BARK, 3303, layer, c)
            _hcyl_mask(b, "x" if along_x else "z", c, cy, LOG_ROWS,
                       3, 28, fn)
    return b.build()


# --- pipes: parallel tubes, hex-packed, open bores at the faces ---

PIPE_WALL = [(168, 173, 179), (161, 166, 172), (175, 180, 186)]
PIPE_INNER = (138, 143, 150)
PIPE_CUT = (188, 193, 199)


def _pipe_pile(rows, grid_h):
    b = Builder(grid_h)
    for r in range(rows):
        cy = 3 + r * 6
        xs = (5, 12, 19, 26) if r % 2 == 0 else (8, 15, 22)
        for cx in xs:
            def fn(along, r2, x, y, z, cx=cx, r=r):
                if r2 <= 4:
                    return None  # the open bore
                if along in (0, 23):
                    return PIPE_CUT
                if r2 <= 6:
                    return PIPE_INNER
                return _pick(PIPE_WALL, 4404, r, cx)
            _hcyl(b, "z", cx, cy, 10, 4, 27, fn)
    return b.build()


# --- planks: flat boards, aligned edges, grain on the top board ---

PLANK_TONES = [(156, 118, 74), (146, 110, 68), (166, 128, 84), (138, 102, 62)]
PLANK_GRAIN = (116, 84, 48)


def _plank_pile(layers, grid_h):
    b = Builder(grid_h)
    for layer in range(layers):
        y0 = layer * 2
        for bi, z0 in enumerate((3, 8, 13, 18, 23)):
            # Rotating tones: adjacent layers never share a tone,
            # and each board is two-toned (dark underside row,
            # lit top row) so the layer lines read as separate
            # boards, not one solid box.
            tone = PLANK_TONES[(layer + bi) % len(PLANK_TONES)]
            dark = tuple(int(c * 0.7) for c in tone)
            end = tuple(min(255, int(c * 1.12)) for c in tone)
            end_d = tuple(int(c * 0.78) for c in end)
            b.box(2, y0, z0, 29, y0, z0 + 4, dark)
            b.box(2, y0 + 1, z0, 29, y0 + 1, z0 + 4, tone)
            for z in range(z0, z0 + 5):
                b.set(2, y0, z, end_d)
                b.set(2, y0 + 1, z, end)
                b.set(29, y0, z, end_d)
                b.set(29, y0 + 1, z, end)
    # Wood grain: broken darker streaks along the top board faces.
    y_top = layers * 2 - 1
    for bi, z0 in enumerate((3, 8, 13, 18, 23)):
        for s in range(2):
            gz = z0 + 1 + _h(5505, bi, s) % 3
            for x in range(3, 29):
                if _h(5505, bi, s, x // 5) % 5:
                    b.set(x, y_top, gz, PLANK_GRAIN)
    return b.build()


# --- rebar: dense bundle of thin ribbed rods, ends bristling ---

REBAR_ROD = [(158, 163, 169), (151, 156, 162), (165, 170, 176)]
REBAR_RIB = (136, 141, 148)
REBAR_CUT = (180, 185, 191)


def _rebar_pile(rows, grid_h):
    # Rods on a tight pitch-3 grid (3x3 cross-sections touching).
    # Readability lessons from inspection: rod ends must sit
    # FLUSH (per-rod end jitter read as notches bitten out of
    # the face) with only a few rods bristling proud; the end
    # slice gets a bright centre + darker perimeter per rod so
    # the end grid reads; rib bands are phase-shifted per rod
    # (synchronised bands corrugated the whole pile).
    b = Builder(grid_h)
    for ry in range(rows):
        cy = 1 + ry * 3
        for cx in (3, 6, 9, 12, 15, 18, 21, 24, 27):
            zb = 1
            zf = 28
            if _h(6606, cx, cy, 7) % 100 < 15:
                zf = 29 + _h(6606, cx, cy, 8) % 2  # bristling rods
            rod = _pick(REBAR_ROD, 6606, cx, cy)
            phase = _h(6606, cx, cy, 9) % 4
            edge = tuple(int(v * 0.8) for v in rod)
            back = tuple(int(v * 0.85) for v in rod)
            for z in range(zb, zf + 1):
                col = REBAR_RIB if (z + phase) % 4 == 3 else rod
                for dx, dy in _disc(2):
                    c = col
                    if z == zf:
                        c = REBAR_CUT if (dx == 0 and dy == 0) else edge
                    elif z == zb:
                        c = back
                    b.set(cx + dx, cy + dy, z, c)
    return b.build()


# --- long sticks: neat parallel pole bundle, cut ends uneven ---

POLE_BARK = [(112, 86, 54), (102, 78, 48), (122, 94, 60)]
POLE_CUT = (202, 174, 130)


# 4x4-minus-corners cross-section: roundish poles (a full 3x3
# section read as square timber beams, not poles).
POLE_MASK = {(da, db) for da in (-1, 0, 1, 2) for db in (-1, 0, 1, 2)} \
    - {(-1, -1), (2, -1), (-1, 2), (2, 2)}


def _pole_pile(rows, grid_h):
    b = Builder(grid_h)
    for ry in range(rows):
        cy = 1 + ry * 5
        for cx in (3, 8, 13, 18, 23, 28):
            zb = _h(7707, cx, cy, 1) % 3
            zf = 27 + _h(7707, cx, cy, 2) % 4
            tone = _pick(POLE_BARK, 7707, cx, cy)
            for z in range(zb, zf + 1):
                end = z in (zb, zf)
                for da, db in POLE_MASK:
                    col = POLE_CUT if end else tone
                    if not end and _h(7707, cx, cy, z // 4, da, db) % 13 == 0:
                        col = (92, 70, 42)
                    b.set(cx + da, cy + db, z, col)
    return b.build()


# --- sticks: a jumbled heap — drifting thin branches, tapered ---

STICK_BARK = [(110, 84, 52), (100, 76, 47), (120, 92, 58), (94, 70, 43)]
STICK_CUT = (198, 168, 124)


def _stick_pile(rows, grid_h):
    b = Builder(grid_h)
    for ly in range(rows):
        y0 = 1 + ly * 3
        taper = ly * 1  # heap narrows as it rises
        x_lo, x_hi = 3 + taper, 28 - taper
        sx = x_lo
        k = 0
        while sx + 1 <= x_hi:
            tone = _pick(STICK_BARK, 8808, ly, k)
            zb = _h(8808, ly, k, 1) % 4
            zf = 26 + _h(8808, ly, k, 2) % 5
            drift = (_h(8808, ly, k, 3) % 3) - 1
            rise = 1 if _h(8808, ly, k, 4) % 6 == 0 else 0
            for z in range(zb, zf + 1):
                seg = z // 7
                ox = sx + drift * seg
                oy = y0 + (rise if z > 18 else 0)
                end = z in (zb, zf)
                for dx in (0, 1):
                    for dy in (0, 1):
                        b.set(ox + dx, oy + dy, z,
                              STICK_CUT if end else tone)
            sx += 3 + _h(8808, ly, k, 5) % 2
            k += 1
    return b.build()


# ---------------------------------------------------------------- batch 3
# The MOUND family: 21 furniture defs — 7 materials x 3 heights
# (short / mid / tall). Every mound starts from a radial
# heightfield (wide base, sloped sides, irregular crest), but
# the material identity is built ON TOP of that shared profile
# per material — surface structure, noise scale, colour work
# and extra geometry differ: clay gets smooth value-noise clod
# lumps and smear tones; glass gets a spiky crushed-glass heap
# with individual leaning shards; gravel is fine per-voxel
# aggregate; pebble is a heap of individually toned rounded
# stones (nearest-centre colouring + dome bumps); rock is
# quantised into chunky blocks with shadowed gaps and
# protruding chunks; rock_large uses bigger blocks plus
# distinct boulders; sand is the smoothest — a clean dune
# profile with wind-ripple colour banding only. Heights follow
# the stack scale: short ~knee (10-13), mid ~shoulder (22-25),
# tall above head (38-43). Deterministic hash variation only.


def _vnoise(x, z, cell, seed):
    """Smooth value noise in [0, 1): hashed lattice points,
    smoothstep bilinear interpolation. cell = feature size."""
    import math
    gx = math.floor(x / cell)
    gz = math.floor(z / cell)
    fx = (x - gx * cell) / cell
    fz = (z - gz * cell) / cell

    def lat(i, j):
        return (_h(seed, int(i), int(j)) % 10000) / 10000.0

    sx = fx * fx * (3 - 2 * fx)
    sz = fz * fz * (3 - 2 * fz)
    a, bb = lat(gx, gz), lat(gx + 1, gz)
    c, d = lat(gx, gz + 1), lat(gx + 1, gz + 1)
    return a + (bb - a) * sx + (c - a) * sz + (a - bb - c + d) * sx * sz


def _mound_heights(H, R, seed, power=1.8, wobble=0.06):
    """Radial heap profile -> {(x, z): float height}. The crest
    radius wobbles with angle (3 seeded harmonics) so no two
    mounds share a silhouette and none is a perfect cone."""
    import math
    ph = [(_h(seed, 91 + i) % 628) / 100.0 for i in range(3)]
    heights = {}
    for x in range(32):
        for z in range(32):
            dx, dz = x - 15.5, z - 15.5
            r = math.hypot(dx, dz)
            if r > R * 1.18:
                continue
            ang = math.atan2(dz, dx)
            w = (1.0 + wobble * math.sin(ang + ph[0])
                 + wobble * 0.6 * math.sin(2 * ang + ph[1])
                 + wobble * 0.35 * math.sin(3 * ang + ph[2]))
            rr = r / (R * w)
            if rr >= 1.0:
                continue
            heights[(x, z)] = H * (1.0 - rr ** power)
    return heights


def _tops(heights):
    return {k: int(round(v)) for k, v in heights.items()
            if int(round(v)) >= 1}


def _fill_tops(b, tops, color_fn):
    """Fill every column 0..top-1. color_fn(x, y, z, surface,
    tops) -> colour or None."""
    for (x, z), top in tops.items():
        for y in range(top):
            col = color_fn(x, y, z, y == top - 1, tops)
            if col is not None:
                b.set(x, y, z, col)


def _shade(col, f):
    return tuple(max(0, min(255, int(c * f))) for c in col)


# --- sand: the smoothest — clean dune, ripple colour bands ---

SAND_TONES = [(219, 186, 120), (212, 177, 110), (226, 194, 130),
              (205, 168, 102)]


def _sand(H, grid_h, seed):
    import math
    b = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.6, wobble=0.05)
    for k in list(heights):
        heights[k] += (_vnoise(k[0], k[1], 9, seed + 3) - 0.5) * 0.8
    tops = _tops(heights)

    def fn(x, y, z, surface, tops):
        # Wind ripples: soft diagonal bands across the surface,
        # broken up by large-scale noise so they never look
        # printed on.
        rip = math.sin((x + 0.6 * z) * 0.85
                       + 5.0 * _vnoise(x, z, 11, seed + 8))
        tone = SAND_TONES[1 + (1 if rip > 0 else -1)
                          + (1 if rip > 0.75 else 0)]
        tone = _pick(SAND_TONES, seed, x // 3, z // 3) if not surface else tone
        if not surface:
            tone = _shade(tone, 0.82)
        if _h(seed, x, y, z) % 23 == 0:
            tone = _shade(tone, 1.07)
        return tone

    _fill_tops(b, tops, fn)
    return b.build()


# --- clay: packed earth, clod lumps, smeared tone patches -----

CLAY_TONES = [(129, 95, 63), (121, 88, 58), (137, 103, 69),
              (113, 81, 53)]
CLAY_SMEAR = (104, 74, 47)


def _clay(H, grid_h, seed):
    b = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.8, wobble=0.07)
    for k in list(heights):
        # Clod-scale lumps (feature ~5 voxels) + a fine skin.
        heights[k] += (_vnoise(k[0], k[1], 5, seed + 3) - 0.5) * 3.2
        heights[k] += (_vnoise(k[0], k[1], 2.5, seed + 4) - 0.5) * 0.9
    tops = _tops(heights)

    def fn(x, y, z, surface, tops):
        patch = _vnoise(x, z, 7, seed + 6)
        tone = CLAY_TONES[int(patch * len(CLAY_TONES)) % len(CLAY_TONES)]
        # Smears: elongated darker streaks running downhill-ish
        # (stretched noise, long in x, thin in z).
        if surface and _vnoise(x * 0.45, z * 1.6, 6, seed + 9) > 0.68:
            tone = CLAY_SMEAR
        if not surface:
            tone = _shade(tone, 0.8)
        if y < 2:
            tone = _shade(tone, 0.85)  # damp base ring
        if _h(seed, x, y, z) % 29 == 0:
            tone = _shade(tone, 1.08)
        return tone

    _fill_tops(b, tops, fn)
    return b.build()


# --- gravel: fine loose aggregate, per-voxel stone speckle ----

GRAVEL_TONES = [(169, 169, 171), (157, 157, 161), (179, 177, 173),
                (149, 147, 149), (162, 155, 143), (172, 165, 150)]


def _gravel(H, grid_h, seed):
    b = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.8, wobble=0.07)
    for k in list(heights):
        # Loose surface: every column jitters independently.
        heights[k] += (_h(seed, k[0], k[1], 5) % 3) - 1
    tops = _tops(heights)

    def fn(x, y, z, surface, tops):
        tone = _pick(GRAVEL_TONES, seed, x, y, z)
        if surface:
            tone = _shade(tone, 1.05)
        else:
            tone = _shade(tone, 0.78)
        return tone

    _fill_tops(b, tops, fn)
    return b.build()


# --- pebble: individually toned rounded stones -----------------

PEBBLE_TONES = [(178, 176, 172), (166, 164, 160), (188, 186, 180),
                (158, 156, 152), (172, 166, 154), (182, 172, 158)]
PEBBLE_GAP = (120, 118, 114)


def _pebble(H, grid_h, seed):
    b = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.8, wobble=0.06)
    for k in list(heights):
        heights[k] += (_vnoise(k[0], k[1], 4, seed + 5) - 0.5) * 1.4
    # Stone centres on a jittered 4-voxel grid; each stone is a
    # shallow dome (height bump) with its own tone.
    centres = []
    for gx in range(-2, 32, 4):
        for gz in range(-2, 32, 4):
            cx = gx + 2 + (_h(seed, gx, gz, 1) % 3) - 1
            cz = gz + 2 + (_h(seed, gx, gz, 2) % 3) - 1
            if (cx, cz) in heights:
                tone = _pick(PEBBLE_TONES, seed, gx, gz)
                centres.append((cx, cz, tone))
    bumped = dict(heights)
    for (x, z) in heights:
        best = 0.0
        for (cx, cz, _t) in centres:
            d2 = (x - cx) ** 2 + (z - cz) ** 2
            if d2 <= 9:
                best = max(best, (1 - d2 ** 0.5 / 3.0) * 1.4)
        bumped[(x, z)] = heights[(x, z)] + best
    tops = _tops(bumped)

    def fn(x, y, z, surface, tops):
        if not surface:
            return _shade(_pick(GRAVEL_TONES, seed, x, y, z), 0.75)
        # Nearest stone centre owns the surface voxel; voxels
        # far from every centre are the shadowed gaps between
        # stones.
        best_d, best_tone = 1e9, None
        for (cx, cz, tone) in centres:
            d = (x - cx) ** 2 + (z - cz) ** 2
            if d < best_d:
                best_d, best_tone = d, tone
        if best_d > 7.5:
            return PEBBLE_GAP
        tone = best_tone
        if best_d > 4.5:
            tone = _shade(tone, 0.82)  # stone edge rolling away
        if _h(seed, x, z, 3) % 17 == 0:
            tone = _shade(tone, 1.06)
        return tone

    _fill_tops(b, tops, fn)
    return b.build()


# --- rock / rock_large: quantised blocks, shadowed gaps --------

ROCK_TONES = [(105, 105, 109), (97, 97, 101), (113, 111, 107),
              (91, 91, 95)]
ROCK_LARGE_TONES = [(89, 89, 93), (81, 81, 85), (97, 95, 91),
                      (75, 75, 79)]


def _rock(H, grid_h, seed, cell, off_amp, tones, chunk_n, chunk_max):
    b = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.8, wobble=0.06)
    for (x, z) in list(heights):
        bx, bz = x // cell, z // cell
        off = ((_h(seed, bx, bz, 11) % 1000) / 1000.0 - 0.5) * 2 * off_amp
        heights[(x, z)] += off + (_vnoise(x, z, 3, seed + 3) - 0.5) * 1.2
    tops = _tops(heights)

    def block_tone(x, z):
        return tones[_h(seed, x // cell, z // cell, 7) % len(tones)]

    def fn(x, y, z, surface, tops):
        tone = block_tone(x, z)
        tone = _shade(tone, 0.92 + (_h(seed, x, y, z) % 13) / 100.0)
        if not surface:
            return _shade(tone, 0.72)
        # Shadowed gap: a much taller neighbour means this
        # surface sits in a crevice; a much shorter one means
        # an exposed lit edge.
        here = tops[(x, z)]
        taller = shorter = False
        for (nx, nz) in ((x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)):
            nt = tops.get((nx, nz), 0)
            if nt >= here + 3:
                taller = True
            if nt <= here - 3:
                shorter = True
        if taller:
            tone = _shade(tone, 0.62)
        elif shorter:
            tone = _shade(tone, 1.1)
        return tone

    _fill_tops(b, tops, fn)
    # Protruding angular chunks locked into the slope.
    placed = 0
    tries = 0
    while placed < chunk_n and tries < chunk_n * 12:
        tries += 1
        x = 4 + _h(seed, tries, 21) % 24
        z = 4 + _h(seed, tries, 22) % 24
        top = tops.get((x, z), 0)
        if top < H * 0.2 or top > H * 0.72:
            continue
        w = 3 + _h(seed, tries, 23) % chunk_max
        d = 3 + _h(seed, tries, 24) % chunk_max
        hh = 2 + _h(seed, tries, 25) % 3
        tone = _pick(tones, seed, tries, 26)
        # The whole footprint must sit on the heap: a chunk
        # overhanging the steep tall slope stamped columns over
        # empty air (floating cubes beside rock_mound_tall in
        # the first batch-3 render). No default height for
        # off-heap columns — skip the chunk instead.
        if any((cx, cz) not in tops
               for cx in range(x, x + w) for cz in range(z, z + d)):
            continue
        for cx in range(x, x + w):
            for cz in range(z, z + d):
                base = tops[(cx, cz)]
                for cy in range(base - 1, base + hh):
                    # Cut some corners for an angular, un-boxy
                    # silhouette.
                    if (cx in (x, x + w - 1) and cz in (z, z + d - 1)
                            and cy == base + hh - 1
                            and _h(seed, cx, cz, 27) % 2):
                        continue
                    b.set(cx, cy, cz, _shade(tone, 0.9 + (cy - base) * 0.05))
        placed += 1
    return b.build()


def _rock_mound(H, grid_h, seed):
    return _rock(H, grid_h, seed, cell=6, off_amp=2.0,
                 tones=ROCK_TONES, chunk_n=6, chunk_max=3)


def _rock_large(H, grid_h, seed):
    # Bigger quantisation blocks + distinct boulders on top of
    # the shared rock machinery: the heap uses large cells, then
    # boulders are seated into the slope.
    import math
    bb = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.8, wobble=0.06)
    cell = 9
    for (x, z) in list(heights):
        bx, bz = x // cell, z // cell
        off = ((_h(seed, bx, bz, 11) % 1000) / 1000.0 - 0.5) * 2 * 2.6
        heights[(x, z)] += off + (_vnoise(x, z, 3, seed + 3) - 0.5) * 1.2
    tops = _tops(heights)
    tones = ROCK_LARGE_TONES

    def fn(x, y, z, surface, tops):
        tone = tones[_h(seed, x // cell, z // cell, 7) % len(tones)]
        tone = _shade(tone, 0.9 + (_h(seed, x, y, z) % 15) / 100.0)
        if not surface:
            return _shade(tone, 0.7)
        here = tops[(x, z)]
        taller = shorter = False
        for (nx, nz) in ((x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)):
            nt = tops.get((nx, nz), 0)
            if nt >= here + 3:
                taller = True
            if nt <= here - 3:
                shorter = True
        if taller:
            tone = _shade(tone, 0.6)
        elif shorter:
            tone = _shade(tone, 1.1)
        return tone

    _fill_tops(bb, tops, fn)
    # Boulders: angular blobs (sphere with hashed radius jitter
    # and cut corners) seated into the slope, each its own tone,
    # underside darkened.
    placed = 0
    tries = 0
    want = 5 if H > 20 else 4
    while placed < want and tries < 60:
        tries += 1
        x = 5 + _h(seed, tries, 31) % 22
        z = 5 + _h(seed, tries, 32) % 22
        top = tops.get((x, z), 0)
        if top < H * 0.18 or top > H * 0.7:
            continue
        r = 3 + _h(seed, tries, 33) % 3  # radius 3..5
        tone = _pick(tones, seed, tries, 34)
        cy = top + r - 3  # embedded ~2 into the heap
        for dx in range(-r, r + 1):
            for dy in range(-r, r + 1):
                for dz in range(-r, r + 1):
                    d = math.sqrt(dx * dx + dy * dy + dz * dz)
                    lim = r * (0.82 + 0.3 * ((_h(seed, dx, dy, dz, 35)
                                              % 100) / 100.0))
                    if d > lim:
                        continue
                    col = tone
                    if dy < -r // 2:
                        col = _shade(tone, 0.66)
                    elif dy > r // 2:
                        col = _shade(tone, 1.08)
                    bb.set(x + dx, cy + dy, z + dz, col)
        placed += 1
    return bb.build()


# --- glass: crushed-glass heap + leaning shards -----------------

GLASS_TONES = [(169, 209, 205), (157, 197, 199), (181, 217, 211),
               (141, 181, 183)]
GLASS_DEEP = (97, 151, 151)
GLASS_BRIGHT = (228, 245, 241)
GLASS_GREEN = (122, 172, 132)
GLASS_AMBER = (172, 142, 92)


def _glass(H, grid_h, seed, shard_n):
    b = Builder(grid_h)
    heights = _mound_heights(H, 15, seed, power=1.7, wobble=0.07)
    for k in list(heights):
        # Crushed glass is spiky at column scale.
        heights[k] += (_h(seed, k[0], k[1], 5) % 5) - 2
    tops = _tops(heights)

    def fn(x, y, z, surface, tops):
        tone = _pick(GLASS_TONES, seed, x, y, z)
        roll = _h(seed, x, y, z, 6) % 100
        if surface and roll < 7:
            tone = GLASS_BRIGHT      # a facet catching the light
        elif roll < 11:
            tone = GLASS_DEEP
        elif roll < 14:
            tone = GLASS_GREEN       # bottle glass
        elif roll < 16:
            tone = GLASS_AMBER       # bottle glass
        if not surface:
            tone = _shade(tone, 0.8)
        return tone

    _fill_tops(b, tops, fn)
    # Shards: thin leaning plates tapering to a point, embedded
    # 1 voxel into the heap. Axis-leaning (x or z) so the plate
    # is a clean 1-voxel-thick diagonal; the row ends are the
    # brightest (cut edges).
    import math
    for s in range(shard_n):
        ang = (_h(seed, s, 41) % 628) / 100.0
        rf = math.sqrt((_h(seed, s, 42) % 100) / 100.0) * 0.92
        bx = int(15.5 + math.cos(ang) * rf * 14)
        bz = int(15.5 + math.sin(ang) * rf * 14)
        base = tops.get((bx, bz), 0)
        if base < 1:
            continue
        along_x = _h(seed, s, 43) % 2 == 0
        lean = 1 if _h(seed, s, 44) % 2 else -1
        length = 4 + _h(seed, s, 45) % 6          # 4..9
        width = 3 + _h(seed, s, 46) % 3           # 3..5
        tint = _pick(GLASS_TONES, seed, s, 47)
        roll = _h(seed, s, 48) % 100
        if roll < 12:
            tint = GLASS_GREEN
        elif roll < 18:
            tint = GLASS_AMBER
        for t in range(length):
            wrow = max(1, int(round(width * (1 - t / length))))
            off = int(round(t * 0.55)) * lean     # lean as it rises
            y = base - 1 + t
            for wcell in range(-(wrow // 2), wrow - wrow // 2):
                edge = abs(wcell) == wrow // 2 or wrow == 1
                col = GLASS_BRIGHT if edge else _shade(tint, 1.06)
                if along_x:
                    b.set(bx + off, y, bz + wcell, col)
                else:
                    b.set(bx + wcell, y, bz + off, col)
    return b.build()


# ---------------------------------------------------------------- batch 4
# The VITRIFIED set: 32 furniture defs — ordinary household
# objects transformed into glass. The entity table's rows (from
# the game defs' own descriptions) are explicit: this is BLACK
# glass — "a <object> of black glass" for 28 of the 32. Four
# defs are described as PALE glass (birdbath, floor_lamp,
# mailbox, rack) and take the pale variant of the same language.
# One def (f_vitrified_doll) is not glass at all in its
# description — a dark gray plush torso — and is modelled as
# described, fabric only.
#
# THE unified material language (batch-level acceptance point):
#   body      facet-varied glass tones, per-voxel hash pick from
#             a weighted tone ladder (deep / body / mid / facet)
#   edges     every exposed top rim and vertical silhouette
#             corner takes the bright EDGE tone (applied by
#             _glass_finish to the whole model, so the language
#             is mechanical, not per-builder taste)
#   glints    sparse GLINT voxels on exposed top faces
#   accents   only what a description demands: black sand
#             (SAND_BLACK, matte — never edge-lit), frozen
#             glass flames (FLAME_*), the lamp's glow core.
# Form first, material second: each model is its object,
# proportioned against the batch-1 chair scale and the base
# set's exported counterparts (f_fridge h39, f_bookcase h36,
# f_locker h36, f_shower h57, f_floor_lamp h44).

GLASS_DEEP = (20, 26, 32)
GLASS_BODY = (36, 45, 53)
GLASS_MID = (53, 66, 77)
GLASS_FACET = (71, 88, 101)
GLASS_EDGE = (146, 176, 192)
GLASS_GLINT = (206, 230, 238)
PALE_DEEP = (118, 144, 158)
PALE_BODY = (160, 184, 194)
PALE_FACET = (184, 206, 214)
PALE_EDGE = (222, 238, 243)
PALE_GLINT = (244, 251, 252)
SAND_BLACK = (14, 13, 12)
FLAME_BODY = (96, 146, 164)
FLAME_CORE = (170, 210, 220)
GLOW_CORE = (240, 236, 214)
FABRIC = (86, 84, 90)
FABRIC_L = (106, 104, 110)
FABRIC_D = (64, 62, 68)

_DARK_LADDER = (GLASS_DEEP, GLASS_BODY, GLASS_BODY, GLASS_BODY,
                GLASS_MID, GLASS_MID, GLASS_FACET)
_PALE_LADDER = (PALE_DEEP, PALE_BODY, PALE_BODY, PALE_BODY,
                PALE_FACET, PALE_FACET, PALE_EDGE)
# Colours _glass_finish must never brighten: matte accents.
_FINISH_SKIP = frozenset({SAND_BLACK, FLAME_BODY, FLAME_CORE,
                          GLOW_CORE, FABRIC, FABRIC_L, FABRIC_D})


def _gtone(pale, *seed):
    return _pick(_PALE_LADDER if pale else _DARK_LADDER, *seed)


def _gbox(b, x0, y0, z0, x1, y1, z1, seed, pale=False):
    """Filled box in facet-varied glass."""
    for y in range(y0, y1 + 1):
        for z in range(z0, z1 + 1):
            for x in range(x0, x1 + 1):
                b.set(x, y, z, _gtone(pale, seed, x, y, z))


def _gcyl(b, cx, cz, r, y0, y1, seed, pale=False):
    """Vertical glass cylinder (disc stack), per-voxel tones."""
    r2 = r * r
    for z in range(int(cz - r), int(cz + r) + 1):
        for x in range(int(cx - r), int(cx + r) + 1):
            if (x - cx) ** 2 + (z - cz) ** 2 <= r2:
                for y in range(y0, y1 + 1):
                    b.set(x, y, z, _gtone(pale, seed, x, y, z))


def _gdisc(b, cx, cz, r, y, seed, pale=False):
    _gcyl(b, cx, cz, r, y, y, seed, pale)


def _glass_finish(b, pale=False):
    """Apply the batch's edge/glint language to a built model:
    exposed top rims and convex vertical corners take EDGE;
    sparse glints on exposed top faces. Matte accent colours
    (sand, flame, fabric) are never touched."""
    edge = PALE_EDGE if pale else GLASS_EDGE
    glint = PALE_GLINT if pale else GLASS_GLINT
    cells = b.cells
    solid = set(cells)
    for (x, y, z) in list(solid):
        if cells[(x, y, z)] in _FINISH_SKIP:
            continue
        empty = {(dx, dz): (x + dx, y, z + dz) not in solid
                 for dx, dz in ((1, 0), (-1, 0), (0, 1), (0, -1))}
        n_empty = sum(empty.values())
        if (x, y + 1, z) not in solid:
            if n_empty >= 1:
                cells[(x, y, z)] = edge          # top rim
            elif _h(x, y, z, 4099) % 29 == 0:
                cells[(x, y, z)] = glint         # sparse top glint
        elif n_empty >= 2:
            # convex vertical corner (two adjacent sides open)
            adj = ((empty[(1, 0)] and empty[(0, 1)]) or
                   (empty[(0, 1)] and empty[(-1, 0)]) or
                   (empty[(-1, 0)] and empty[(0, -1)]) or
                   (empty[(0, -1)] and empty[(1, 0)]))
            if adj:
                cells[(x, y, z)] = edge


def _shard(b, x, z, y0, h, seed, pale=False, tone=None):
    """A single tapered glass shard: 2x2 base narrowing to a
    point, slight hash lean. Sits on y0 (base voxel at y0)."""
    lean_x = (_h(seed, 1) % 3) - 1
    lean_z = (_h(seed, 2) % 3) - 1
    for i in range(h):
        cx = x + (lean_x * i) // max(2, h // 2)
        cz = z + (lean_z * i) // max(2, h // 2)
        w = 1 if i < h - 2 else 0
        for dx in range(-w, w + 1):
            for dz in range(-w, w + 1):
                if w and abs(dx) == 1 and abs(dz) == 1:
                    continue
                col = tone or _gtone(pale, seed, i, dx, dz)
                b.set(cx + dx, y0 + i, cz + dz, col)
    b.set(x + lean_x, y0 + h, z + lean_z,
          tone or (PALE_GLINT if pale else GLASS_GLINT))


def _flame(b, x, z, y0, h, seed):
    """A frozen glass flame tongue: stacked discs shrinking
    with height, FLAME_BODY with a FLAME_CORE tip."""
    for i in range(h):
        r = max(0, 2 - (3 * i) // max(1, h))
        col = FLAME_CORE if i >= h - 2 else FLAME_BODY
        for dx in range(-r, r + 1):
            for dz in range(-r, r + 1):
                if dx * dx + dz * dz <= r * r + (1 if r else 0):
                    b.set(x + dx + (i // 3 if seed % 2 else -(i // 3)),
                          y0 + i, z + dz, col)


def build_vitrified_armchair():
    # "shape of a plush overstuffed armchair with rounded
    # cushions, arms, and back, all in hard dark glass"
    b = Builder(30)
    _gbox(b, 7, 0, 10, 24, 3, 23, 101)                    # plinth
    _gbox(b, 6, 4, 9, 9, 16, 24, 102)                     # arm L
    _gbox(b, 22, 4, 9, 25, 16, 24, 103)                   # arm R
    _gbox(b, 10, 6, 11, 21, 11, 23, 104)                  # seat cushion
    _gbox(b, 11, 7, 24, 20, 10, 24, 105)                  # cushion front roll
    _gbox(b, 6, 12, 9, 25, 27, 12, 106)                   # back
    _gbox(b, 10, 13, 13, 21, 25, 14, 107)                 # back cushion pad
    _glass_finish(b)
    return b.build()


def build_vitrified_sofa():
    # "a long bench-sofa in dark glass, padded in form with
    # cold glass cushions along seat and back"
    b = Builder(28)
    _gbox(b, 4, 0, 10, 27, 3, 23, 111)
    _gbox(b, 3, 4, 9, 6, 15, 24, 112)
    _gbox(b, 25, 4, 9, 28, 15, 24, 113)
    for i, x0 in enumerate((7, 13, 19)):
        _gbox(b, x0, 6, 11, x0 + 5, 11, 23, 114 + i)      # seat cushions
    _gbox(b, 3, 12, 9, 28, 24, 12, 117)
    for i, x0 in enumerate((7, 13, 19)):
        _gbox(b, x0, 13, 13, x0 + 5, 23, 14, 118 + i)     # back cushions
    _glass_finish(b)
    return b.build()


def build_vitrified_chair():
    # "a simple chair in dark glass — thin seat, straight
    # back, four legs — the seat plate very thin and fragile"
    b = Builder(28)
    for (x0, z0) in ((9, 10), (20, 10), (9, 20), (20, 20)):
        _gbox(b, x0, 0, z0, x0 + 2, 11, z0 + 2, 121)
    _gbox(b, 8, 12, 9, 23, 13, 23, 122)                   # thin seat plate
    _gbox(b, 9, 14, 9, 11, 27, 10, 123)                   # back post L
    _gbox(b, 20, 14, 9, 22, 27, 10, 124)                  # back post R
    _gbox(b, 9, 19, 9, 22, 26, 10, 125)                   # back panel
    _glass_finish(b)
    return b.build()


def build_vitrified_bed():
    # "headboard, frame, and rumpled covers all frozen in
    # glass, the cover's folds jagged and sharp"
    b = Builder(24)
    _gbox(b, 5, 0, 4, 26, 20, 6, 131)                     # headboard
    _gbox(b, 5, 2, 7, 26, 6, 27, 132)                     # frame
    _gbox(b, 6, 7, 7, 25, 10, 26, 133)                    # mattress
    _gbox(b, 7, 11, 8, 24, 13, 12, 134)                   # pillow
    # rumpled covers: lumpy jagged top over the lower 2/3
    for z in range(13, 27):
        for x in range(6, 26):
            hh = 11 + (_h(x, z, 135) % 3)
            for y in range(11, hh + 1):
                b.set(x, y, z, _gtone(False, 136, x, y, z))
    _glass_finish(b)
    return b.build()


def build_vitrified_bench():
    # "a long, low slab of dark glass on short supports, its
    # surface crossed by fine fissures" — legs, not panel
    # supports, and a seat-height slab: panel supports at
    # table height read as a table (first build's failure).
    b = Builder(14)
    for (x0, z0) in ((6, 12), (23, 12), (6, 17), (23, 17)):
        _gbox(b, x0, 0, z0, x0 + 2, 7, z0 + 2, 141)
    _gbox(b, 4, 8, 11, 27, 11, 20, 143)
    _glass_finish(b)
    # fissures: thin deep lines wandering across the top face
    for x in range(6, 26):
        z = 14 + (_h(x, 144) % 3)
        b.set(x, 11, z, GLASS_DEEP)
    for z in range(12, 20):
        b.set(18 + (_h(z, 145) % 2), 11, z, GLASS_DEEP)
    return b.build()


def build_vitrified_table():
    # "a slab of smooth dark glass on four stout legs, and on
    # its surface a shallowly rounded mass, like liquid
    # spilled and frozen"
    b = Builder(16)
    for (x0, z0) in ((6, 8), (22, 8), (6, 20), (22, 20)):
        _gbox(b, x0, 0, z0, x0 + 3, 11, z0 + 3, 151)
    _gbox(b, 5, 12, 7, 26, 14, 24, 152)
    _glass_finish(b)
    _gdisc(b, 13, 13, 3, 15, 153)                          # frozen spill
    _gdisc(b, 20, 19, 2, 15, 154)
    b.set(13, 16, 13, GLASS_FACET)
    return b.build()


def build_vitrified_desk():
    # "flat-topped desk in dark glass with jagged shapes
    # fused atop it suggesting pens, paper, knickknacks"
    b = Builder(20)
    _gbox(b, 5, 0, 7, 11, 11, 22, 161)                    # drawer pedestal
    for y in (3, 7):
        for x in range(5, 12):
            b.set(x, y, 22, GLASS_DEEP)                   # drawer seams
    _gbox(b, 24, 0, 8, 26, 11, 10, 162)                   # leg R rear
    _gbox(b, 24, 0, 20, 26, 11, 22, 163)                  # leg R front
    _gbox(b, 4, 12, 6, 27, 13, 23, 164)                   # top slab
    _glass_finish(b)
    _gbox(b, 8, 14, 10, 15, 14, 16, 165, pale=True)       # fused paper sheet
    _shard(b, 20, 12, 14, 4, 166)                         # knickknack shards
    _shard(b, 22, 15, 14, 3, 167)
    _shard(b, 19, 18, 14, 5, 168)
    b.box(10, 14, 19, 16, 14, 19, GLASS_FACET)            # fused pen row
    return b.build()


def build_vitrified_counter():
    # "a thick cube-like counter of dark glass with a flat
    # top, on whose surface stand fused statues of utensils"
    b = Builder(20)
    _gbox(b, 4, 0, 6, 27, 13, 25, 171)
    _gbox(b, 3, 14, 5, 28, 15, 26, 172)
    _glass_finish(b)
    _gcyl(b, 10, 12, 3, 16, 20, 173)                      # fused pot
    _gdisc(b, 10, 12, 4, 16, 174)
    b.box(16, 16, 10, 17, 19, 20, GLASS_MID)              # fused board/knife mass
    b.box(17, 20, 18, 17, 22, 21, GLASS_FACET)            # handle up
    _gcyl(b, 23, 19, 2, 16, 18, 175)                      # fused jug
    b.box(22, 16, 8, 26, 16, 9, GLASS_FACET)              # fused tray
    return b.build()


def build_vitrified_box():
    # "a container of thin dark glass panels with glisteningly
    # sharp edges" — thin-walled hollow box, lid on top
    b = Builder(18)
    _gbox(b, 8, 0, 8, 23, 0, 23, 181)                     # floor
    _gbox(b, 8, 1, 8, 8, 13, 23, 182)                     # wall -x
    _gbox(b, 23, 1, 8, 23, 13, 23, 183)                   # wall +x
    _gbox(b, 8, 1, 8, 23, 13, 8, 184)                     # wall rear
    _gbox(b, 8, 1, 23, 23, 13, 23, 185)                   # wall front
    _gbox(b, 7, 14, 7, 24, 15, 24, 186)                   # lid
    _glass_finish(b)
    return b.build()


def _bookcase(b, seed, gap):
    _gbox(b, 5, 0, 6, 26, 2, 13, seed)                    # plinth
    _gbox(b, 5, 0, 6, 6, 35, 13, seed + 1)                # side L
    _gbox(b, 25, 0, 6, 26, 35, 13, seed + 2)              # side R
    _gbox(b, 5, 0, 6, 26, 35, 7, seed + 3)                # back
    _gbox(b, 5, 34, 6, 26, 35, 13, seed + 4)              # top
    for si, sy in enumerate((3, 11, 19, 27)):
        if sy > 3:
            _gbox(b, 7, sy - 1, 7, 24, sy - 1, 13, seed + 5 + si)  # shelf
        x = 7
        row = 0
        while x < 23:
            w = 2 + (_h(seed, si, row) % 2)
            hh = 6 + (_h(seed, si, row, 7) % 2)
            if gap and si == 2 and 12 <= x <= 16:
                x += w + 1
                row += 1
                continue                          # the talker's missing book
            _gbox(b, x, sy, 8, min(x + w - 1, 24), sy + hh - 1, 12,
                  seed + 20 + si * 7 + row)
            x += w
            row += 1


def build_vitrified_bookcase():
    # "several shelves laden with books, all fused into the
    # shelves and each other"
    b = Builder(38)
    _bookcase(b, 190, gap=False)
    _glass_finish(b)
    return b.build()


def build_vitrified_bookcase_talker():
    # same bookcase "except for one gap where a single book
    # is missing, an empty slot among the fused spines"
    b = Builder(38)
    _bookcase(b, 210, gap=True)
    _glass_finish(b)
    return b.build()


def build_vitrified_cupboard():
    # "kitchen cupboard with doors fused shut, the glass just
    # translucent enough to suggest the glasses inside"
    b = Builder(34)
    _gbox(b, 5, 0, 6, 6, 31, 15, 221)
    _gbox(b, 25, 0, 6, 26, 31, 15, 222)
    _gbox(b, 5, 30, 6, 26, 31, 15, 223)
    _gbox(b, 5, 0, 6, 26, 2, 15, 224)
    _gbox(b, 5, 0, 6, 26, 31, 7, 225)                     # back
    # door panels: lighter glass so the contents can ghost
    for (x0, x1) in ((7, 15), (16, 24)):
        for y in range(3, 30):
            for x in range(x0, x1 + 1):
                b.set(x, y, 15, _pick((GLASS_MID, GLASS_MID, GLASS_FACET),
                                      226, x, y))
    _glass_finish(b)
    # glasses ghosting through the doors: dark cup silhouettes
    for (cx, cy) in ((9, 20), (13, 20), (18, 20), (22, 20),
                     (10, 8), (20, 8)):
        for dy in range(0, 5):
            w = 1 if dy < 4 else 2
            for dx in range(-w, w + 1):
                b.set(cx + dx, cy + dy, 15, GLASS_DEEP)
    b.set(15, 16, 15, GLASS_GLINT)                        # knob L
    b.set(16, 16, 15, GLASS_GLINT)                        # knob R
    return b.build()


def build_vitrified_dresser():
    # "cabinet with its doors slightly ajar, revealing inside
    # a row of hangers bearing neatly folded, rigid clothing"
    b = Builder(24)
    _gbox(b, 5, 0, 6, 6, 19, 16, 231)
    _gbox(b, 25, 0, 6, 26, 19, 16, 232)
    _gbox(b, 5, 18, 6, 26, 19, 16, 233)
    _gbox(b, 5, 0, 6, 26, 19, 7, 234)                     # back
    _gbox(b, 5, 0, 6, 26, 1, 16, 235)                     # floor
    # doors ajar: stepped panels swinging out from the sides
    _gbox(b, 5, 2, 16, 6, 17, 17, 236)                    # door L seg 1
    _gbox(b, 4, 2, 18, 5, 17, 19, 237)                    # door L seg 2
    _gbox(b, 25, 2, 16, 26, 17, 17, 238)                  # door R seg 1
    _gbox(b, 26, 2, 18, 27, 17, 19, 239)                  # door R seg 2
    _glass_finish(b)
    # hanger rail + hangers with folded rigid clothing
    for x in range(7, 25):
        b.set(x, 16, 11, GLASS_EDGE)
    for hx in (11, 15, 19):
        b.set(hx, 15, 11, GLASS_FACET)
        b.set(hx - 1, 14, 11, GLASS_FACET)
        b.set(hx + 1, 14, 11, GLASS_FACET)
        _gbox(b, hx - 2, 8, 10, hx + 2, 13, 12, 240 + hx)  # folded garment
    return b.build()


def build_vitrified_locker():
    # "a tall dark-glass cabinet with a door seamless with
    # its frame" — flush front, only a faint seam + vents
    b = Builder(38)
    _gbox(b, 9, 0, 7, 22, 35, 14, 251)
    _glass_finish(b)
    for x in range(10, 22):                               # faint door seam
        b.set(x, 33, 14, GLASS_DEEP)
        b.set(x, 3, 14, GLASS_DEEP)
    for y in range(3, 34):
        b.set(10, y, 14, GLASS_DEEP)
        b.set(21, y, 14, GLASS_DEEP)
    for i in range(3):                                    # vent louvers
        for x in range(12, 20):
            b.set(x, 30 - i * 3, 14, GLASS_DEEP)
            b.set(x, 29 - i * 3, 14, GLASS_DEEP)
    for y in range(15, 21):                               # handle plate
        b.set(20, y, 14, GLASS_DEEP)
    b.set(19, 17, 14, GLASS_GLINT)
    b.set(19, 18, 14, GLASS_GLINT)
    return b.build()


def build_vitrified_rack():
    # PALE glass "display rack: shelving unit with angled
    # display shelves covered in jagged miscellany"
    b = Builder(32)
    for x0 in (6, 24):
        _gbox(b, x0, 0, 8, x0 + 1, 29, 9, 261, pale=True)   # rear post
        _gbox(b, x0, 0, 19, x0 + 1, 29, 20, 262, pale=True)  # front post
    _gbox(b, 6, 29, 8, 25, 30, 20, 263, pale=True)          # top frame
    _glass_finish(b, pale=True)
    for si, y0 in enumerate((4, 12, 20)):
        for i in range(11):                                # angled shelf
            z = 9 + i
            y = y0 + 3 - (3 * i) // 10
            _gbox(b, 7, y, z, 24, y, z, 264 + si, pale=True)
        for j in range(3):                                 # fused miscellany
            mx = 9 + 5 * j + (si % 2)
            mz = 11 + 3 * j
            my = y0 + 3 - (3 * (mz - 9)) // 10 + 1
            _shard(b, mx, mz, my, 3 + (j % 2), 270 + si * 3 + j)
    return b.build()


def build_vitrified_mailbox():
    # PALE glass "mailbox on its post, the door open, and
    # inside a pile of glass envelopes, all razor-edged"
    b = Builder(28)
    _gbox(b, 14, 0, 12, 17, 13, 15, 281, pale=True)         # post
    _gbox(b, 11, 0, 10, 20, 1, 17, 282, pale=True)          # post foot
    for z in range(8, 22):                                  # tunnel body
        _gbox(b, 8, 14, z, 8, 20, z, 283, pale=True)
        _gbox(b, 23, 14, z, 23, 20, z, 284, pale=True)
        _gbox(b, 8, 14, z, 23, 14, z, 285, pale=True)       # floor of box
        _gbox(b, 9, 21, z, 22, 21, z, 286, pale=True)       # arch rows
        _gbox(b, 11, 22, z, 20, 22, z, 287, pale=True)
        _gbox(b, 13, 23, z, 18, 23, z, 288, pale=True)
    _gbox(b, 8, 14, 8, 23, 23, 8, 289, pale=True)           # rear cap
    # door open: ONE tilted slab in three stepped bands,
    # the top band widest (the arch) — three equal stacked
    # slabs read as louvers in the first build
    _gbox(b, 10, 12, 22, 21, 14, 22, 290, pale=True)
    _gbox(b, 11, 9, 23, 20, 11, 23, 290, pale=True)
    _gbox(b, 12, 6, 24, 19, 8, 24, 290, pale=True)
    _glass_finish(b, pale=True)
    for i in range(4):                                      # glass envelopes
        _gbox(b, 11 + i, 15, 10 + i * 2, 17 + i, 15, 12 + i * 2,
              291 + i, pale=True)
        b.set(11 + i, 16, 10 + i * 2, PALE_GLINT)
    return b.build()


def build_vitrified_planter():
    # "low dark-glass planter box filled with black soil,
    # from which sharp, twisting glass sprouts emerge"
    b = Builder(16)
    _gbox(b, 5, 0, 9, 26, 7, 10, 301)
    _gbox(b, 5, 0, 21, 26, 7, 22, 302)
    _gbox(b, 5, 0, 9, 6, 7, 22, 303)
    _gbox(b, 25, 0, 9, 26, 7, 22, 304)
    _gbox(b, 5, 0, 9, 26, 1, 22, 305)
    for y in range(5, 8):
        for z in range(11, 21):
            for x in range(7, 25):
                b.set(x, y, z, SAND_BLACK)                  # black soil
    _glass_finish(b)
    for (sx, sz, sh) in ((9, 13, 8), (13, 17, 10), (17, 12, 7),
                         (20, 18, 9), (23, 14, 8), (11, 19, 6),
                         (22, 20, 6)):
        _shard(b, sx, sz, 8, sh, 310 + sx, tone=GLASS_FACET)
    return b.build()


def build_vitrified_doll():
    # NOT glass: "an incomplete plush doll: a soft plush
    # torso in dark gray fabric, featureless and empty of
    # any face or detail. It is only a torso." Modelled as
    # an organic mass: horizontal ellipse layers with
    # hash-jittered rims (rectangular terraces read as a
    # stepped pyramid — first build's failure), a domed
    # chest, and a short neck stub at the head end (low z).
    b = Builder(12)
    layers = [  # (y, rx, rz, centre z)
        (0, 5.5, 10.0, 15.0), (1, 6.0, 10.5, 15.0),
        (2, 6.0, 10.0, 15.0), (3, 5.5, 9.0, 15.0),
        (4, 4.5, 7.5, 14.5),
    ]
    for (y, rx, rz, cz) in layers:
        for x in range(8, 25):
            for z in range(3, 28):
                dx, dz = x - 16, z - cz
                q = (dx / rx) ** 2 + (dz / rz) ** 2
                jit = 0.3 * ((_h(x, y, z, 321) % 100) / 100.0 - 0.5)
                if q <= 1.0 + jit:
                    col = FABRIC_L if y >= 4 else FABRIC
                    if _h(x, y, z, 322) % 7 == 0:
                        col = FABRIC_D
                    b.set(x, y, z, col)
    for x in range(8, 25):                                  # domed chest
        for z in range(3, 28):
            dx, dz = x - 16, z - 14.0
            if (dx / 3.0) ** 2 + (dz / 5.5) ** 2 <= 1.0:
                b.set(x, 5, z, FABRIC_L)
    for z in range(9, 12):                                  # neck stub
        for x in range(14, 19):
            b.set(x, 5, z, FABRIC)
            b.set(x, 6, z, FABRIC)
    return b.build()


def build_vitrified_birdbath():
    # PALE glass pedestal + bowl; inside, "frozen mid-wash
    # in black sand, the delicate figure of a small bird"
    b = Builder(24)
    _gcyl(b, 16, 16, 6, 0, 1, 331, pale=True)               # base
    _gcyl(b, 16, 16, 3, 2, 13, 332, pale=True)              # pedestal
    _gdisc(b, 16, 16, 4, 3, 333, pale=True)                 # collar low
    _gdisc(b, 16, 16, 4, 13, 334, pale=True)                # collar high
    _gcyl(b, 16, 16, 10, 14, 16, 335, pale=True)            # bowl
    _gcyl(b, 16, 16, 11, 17, 17, 336, pale=True)            # rim
    _glass_finish(b, pale=True)
    for (dx, dz) in _disc(36):                              # black sand bed
        if _h(dx, dz, 337) % 3:
            b.set(16 + dx, 17, 16 + dz, SAND_BLACK)
    # the bird: tiny body + head + tail, glass like the bowl
    b.box(15, 18, 15, 17, 19, 17, PALE_FACET)
    b.set(16, 20, 15, PALE_EDGE)                            # head
    b.set(16, 19, 14, PALE_GLINT)                           # beak
    b.box(16, 18, 18, 16, 18, 20, PALE_FACET)               # tail
    return b.build()


def build_vitrified_floor_lamp():
    # PALE glass "tall pale glass pole on a base, topped
    # with a translucent glass shade like a lantern" that
    # "seems to hold a soft glow"
    b = Builder(46)
    _gcyl(b, 16, 16, 5, 0, 1, 341, pale=True)               # base
    _gbox(b, 15, 2, 15, 16, 33, 16, 342, pale=True)         # pole
    for y in range(35, 43):                                 # lantern shade
        r = 5 - (y - 35) // 3
        for (dx, dz) in _disc(r * r):
            if dx * dx + dz * dz > (r - 2) * (r - 2):
                b.set(16 + dx, y, 16 + dz, _gtone(True, 343, y, dx, dz))
    _gdisc(b, 16, 16, 3, 43, 344, pale=True)                # shade cap
    _gbox(b, 15, 34, 15, 16, 34, 16, 345, pale=True)        # shade collar
    _glass_finish(b, pale=True)
    for y in range(35, 43):                                 # glow core
        for z in range(15, 17):
            for x in range(15, 17):
                b.set(x, y, z, GLOW_CORE)
    return b.build()


def build_vitrified_fridge():
    # "dark-glass fridge with its door hanging open, the
    # interior a seamless glass surface with protrusions
    # resembling fresh fruit and plastic bottles fused in"
    b = Builder(40)
    _gbox(b, 7, 0, 6, 8, 37, 16, 351)                     # side L
    _gbox(b, 23, 0, 6, 24, 37, 16, 352)                   # side R
    _gbox(b, 7, 0, 6, 24, 37, 7, 353)                     # back
    _gbox(b, 7, 36, 6, 24, 37, 16, 354)                   # top
    _gbox(b, 7, 0, 6, 24, 1, 16, 355)                     # floor
    for sy in (12, 22):                                   # shelves
        _gbox(b, 9, sy, 8, 22, sy, 15, 356 + sy)
    # door swung open 90 degrees from the left hinge: a
    # panel extending forward, ridges proud of its inner
    # face, handle at the free edge. (Flat against the side
    # it read as part of the carcass — first build.)
    _gbox(b, 5, 1, 16, 6, 36, 25, 358)
    for ry in (10, 20, 30):
        _gbox(b, 7, ry, 19, 7, ry + 1, 22, 359)
    _gbox(b, 5, 18, 26, 6, 24, 26, 366)
    _glass_finish(b)
    for (fx, fz, fs) in ((12, 11, 360), (16, 10, 361), (20, 12, 362)):
        _gdisc(b, fx, fz, 2, 13, fs)                      # fused fruit
        b.set(fx, 14, fz, GLASS_FACET)
    for (bx, bz) in ((13, 10), (18, 11)):                 # fused bottles
        _gcyl(b, bx, bz, 1, 23, 28, 363)
        b.set(bx, 29, bz, GLASS_FACET)
    return b.build()


def build_vitrified_oven():
    # "a glass sculpture of a gas oven, dark and glossy,
    # with a crown of jagged shards bristling from one
    # burner in the rough shape of an uncontrolled fire"
    b = Builder(32)
    _gbox(b, 7, 0, 7, 24, 25, 17, 371)
    _glass_finish(b)
    for x in range(10, 22):                               # door window
        for y in range(9, 18):
            b.set(x, y, 17, GLASS_DEEP)
    _gbox(b, 9, 21, 17, 22, 22, 18, 372)                  # handle bar
    for kx in (10, 14, 18, 21):                           # control knobs
        b.set(kx, 24, 17, GLASS_GLINT)
    for (bx, bz) in ((11, 10), (20, 10), (11, 15), (20, 15)):
        _gdisc(b, bx, bz, 2, 26, 373)                     # burners
    for (sx, sz, sh) in ((10, 9, 9), (12, 11, 11), (11, 12, 8),
                         (13, 10, 10), (10, 12, 7), (12, 9, 8),
                         (14, 11, 7), (9, 10, 6)):
        _shard(b, sx, sz, 27, sh, 374 + sx, tone=FLAME_BODY)  # frozen burst
    return b.build()


def build_vitrified_dishwasher():
    # "door hanging open, racks inside holding glass plates
    # and utensils half-buried in black sand drifted in"
    b = Builder(28)
    _gbox(b, 7, 0, 8, 8, 25, 17, 381)
    _gbox(b, 23, 0, 8, 24, 25, 17, 382)
    _gbox(b, 7, 0, 8, 24, 25, 9, 383)                     # back
    _gbox(b, 7, 24, 8, 24, 25, 17, 384)                   # top
    _gbox(b, 7, 0, 8, 24, 1, 17, 388)                     # tub floor
    _gbox(b, 9, 2, 10, 22, 2, 16, 389)                    # lower rack frame
    _gbox(b, 7, 0, 18, 24, 1, 27, 385)                    # door, open flat
    _glass_finish(b)
    for z in range(10, 17):                               # sand drift in tub
        for x in range(9, 23):
            if _h(x, z, 386) % 4:
                b.set(x, 1, z, SAND_BLACK)
    for x in range(10, 22, 3):                            # lower rack plates
        _gbox(b, x, 3, 10, x, 9, 15, 387 + x)
    _gbox(b, 9, 12, 10, 22, 12, 16, 390)                  # upper rack frame
    for x in range(11, 21, 4):                            # cups on upper rack
        _gbox(b, x, 13, 11, x + 2, 15, 14, 391 + x)
    for z in range(19, 26):                               # sand spill on door
        for x in range(11, 20):
            if _h(x, z, 392) % 3:
                b.set(x, 2, z, SAND_BLACK)
    return b.build()


def build_vitrified_washer():
    # "a glass washer with a round door, its interior
    # completely filled with black sand, some spilled out
    # onto the floor in front of it"
    b = Builder(30)
    _gbox(b, 7, 0, 8, 24, 26, 17, 401)
    _glass_finish(b)
    for (dx, dz) in _disc(30):                            # round door glass
        b.set(15 + dx, 14 + dz, 17, GLASS_FACET)
    for (dx, dz) in _disc(13):                            # sand behind glass
        b.set(15 + dx, 14 + dz, 17, SAND_BLACK)
    b.set(21, 24, 17, GLASS_GLINT)                        # knob
    for z in range(18, 28):                               # sand spill fan
        wdt = 3 + (z - 18) // 2
        for x in range(15 - wdt, 16 + wdt):
            if _h(x, z, 402) % 3:
                b.set(x, 0, z, SAND_BLACK)
    for (dx, dz) in _disc(12):                            # spill moundlet
        b.set(15 + dx, 1, 20 + dz, SAND_BLACK)
    return b.build()


def build_vitrified_dryer():
    # "a glass mechanical dryer with its round door hanging
    # open, and inside the drum a jumble of glass pieces"
    b = Builder(30)
    _gbox(b, 7, 0, 8, 24, 26, 17, 411)
    _glass_finish(b)
    for (dx, dz) in _disc(26):                            # drum opening
        b.set(15 + dx, 14 + dz, 17, GLASS_DEEP)
    for (cx, cy, cz) in ((12, 8, 16), (16, 7, 16), (18, 9, 16),
                         (14, 10, 16), (17, 11, 15)):
        _gbox(b, cx, cy, cz, cx + 2, cy + 1, cz + 1, 412 + cx)  # glass jumble
    # round door swung open against the left side (disc in
    # the y-z plane at x=6, touching the carcass)
    for (dy, dz) in _disc(30):
        b.set(6, 14 + dy, 11 + dz, _gtone(False, 418, dy, dz))
    b.set(21, 24, 17, GLASS_GLINT)
    return b.build()


def build_vitrified_sink():
    # "a glass basin with a tap, the water inside frozen
    # halfway down in a sheet of concentric ripples, with
    # the tiny spire of a splashing droplet at the center"
    b = Builder(24)
    _gbox(b, 12, 0, 10, 19, 2, 15, 421)                   # pedestal foot
    _gbox(b, 13, 3, 11, 18, 11, 14, 422)                  # pedestal
    _gbox(b, 7, 12, 7, 24, 16, 20, 423)                   # basin block
    for z in range(9, 19):                                # bowl cavity
        for x in range(9, 23):
            for y in range(15, 17):
                b.cells.pop((x, y, z), None)
    _glass_finish(b)
    for z in range(9, 19):                                # frozen water sheet
        for x in range(9, 23):
            dx, dz = x - 16, z - 13
            ring = int((dx * dx + dz * dz) ** 0.5)
            b.set(x, 15, z, FLAME_CORE if ring % 2 else PALE_FACET)
    for i, r in enumerate((1, 1, 0, 0)):                   # droplet spire
        _gdisc(b, 16, 13, r, 16 + i, 424)
    _gbox(b, 15, 17, 7, 16, 21, 8, 425)                   # tap riser
    _gbox(b, 15, 21, 8, 16, 22, 12, 426)                  # tap spout
    b.set(14, 20, 7, GLASS_GLINT)                         # handle
    return b.build()


def build_vitrified_bathtub():
    # "a full tub form in dark glass with a faucet at one
    # end, from which a frozen column of onyx pours down
    # into the basin and stops, solid"
    b = Builder(16)
    _gbox(b, 4, 0, 7, 27, 2, 24, 431)                     # base
    _gbox(b, 4, 3, 6, 27, 8, 8, 432)                      # rear wall
    _gbox(b, 4, 3, 23, 27, 8, 25, 433)                    # front wall
    _gbox(b, 4, 3, 6, 6, 8, 25, 434)                      # end wall (faucet)
    _gbox(b, 25, 3, 6, 27, 8, 25, 435)                    # end wall far
    _gbox(b, 4, 4, 6, 27, 4, 25, 436)                     # basin floor
    _glass_finish(b)
    _gbox(b, 5, 9, 13, 6, 12, 14, 437)                    # faucet riser
    _gbox(b, 5, 12, 13, 9, 13, 14, 438)                   # faucet spout
    b.set(4, 11, 13, GLASS_GLINT)                         # tap knobs
    b.set(4, 11, 14, GLASS_GLINT)
    for y in range(5, 12):                                # frozen onyx column
        for z in range(13, 15):
            b.set(8, y, z, GLASS_DEEP)
            b.set(9, y, z, GLASS_DEEP)
    _gdisc(b, 10, 13, 3, 5, 439)                          # frozen pool
    for (dx, dz) in _disc(9):
        b.set(10 + dx, 5, 13 + dz, GLASS_DEEP)
    return b.build()


def build_vitrified_shower():
    # "a shower stall in dark glass with a shower head from
    # which descend a dozen streams of thin black glass,
    # frozen droplets strung along them like pearls"
    b = Builder(48)
    _gbox(b, 7, 0, 6, 24, 1, 21, 441)                     # tray
    _gbox(b, 7, 2, 6, 24, 2, 6, 448)                      # tray curb (rear)
    _gbox(b, 7, 2, 21, 24, 2, 21, 449)                    # tray curb (front)
    _gbox(b, 7, 0, 6, 24, 40, 7, 442)                     # back wall
    _gbox(b, 7, 0, 6, 8, 30, 16, 443)                     # side partition L
    _gbox(b, 23, 0, 6, 24, 30, 16, 450)                   # side partition R
    _gbox(b, 15, 20, 8, 16, 41, 9, 444)                   # riser pipe
    _gbox(b, 15, 41, 9, 16, 42, 13, 445)                  # arm
    _glass_finish(b)
    _gdisc(b, 16, 13, 4, 41, 446)                         # shower head
    _gdisc(b, 16, 13, 3, 40, 447)
    pts = [(14, 11), (18, 11), (14, 15), (18, 15), (16, 13),
           (13, 13), (19, 13), (16, 10), (16, 16), (15, 12),
           (17, 14), (15, 15)]
    # Frozen streams in MID glass with bright droplet beads:
    # DEEP streams against the dark wall were invisible at
    # every yaw in the first build — the stall read as a
    # plain wall slab.
    for (sx, sz) in pts:
        for y in range(2, 40):
            if y % 4 == 0:
                col = GLASS_EDGE                          # droplet bead
            elif (y + sx) % 6 == 0:
                col = GLASS_FACET
            else:
                col = GLASS_MID
            b.set(sx, y, sz, col)
    return b.build()


def build_vitrified_toilet():
    # "a complete toilet form in dark glass — bowl, tank,
    # and seat — with the lid, perhaps mercifully, fused
    # shut"
    b = Builder(30)
    _gbox(b, 12, 0, 9, 19, 6, 17, 451)                    # pedestal
    _gbox(b, 10, 6, 8, 21, 10, 20, 452)                   # bowl lower
    _gbox(b, 9, 11, 7, 22, 13, 21, 453)                   # bowl upper
    _gbox(b, 8, 14, 6, 23, 15, 22, 454)                   # seat + fused lid
    _gbox(b, 9, 16, 5, 22, 27, 9, 455)                    # tank
    _gbox(b, 8, 28, 4, 23, 28, 10, 456)                   # tank lid
    _glass_finish(b)
    b.set(16, 29, 7, GLASS_GLINT)                         # flush button
    return b.build()


def build_vitrified_fireplace():
    # "a hearth built of pitted glass bricks in dark tones,
    # with a fire frozen in glass inside it — glass flames
    # locked mid-flicker"
    b = Builder(38)
    _gbox(b, 4, 0, 5, 27, 23, 13, 461)                    # breast
    _gbox(b, 8, 24, 6, 23, 36, 12, 462)                   # chimney
    _gbox(b, 3, 24, 4, 28, 25, 14, 463)                   # mantel shelf
    for z in range(6, 14):                                # firebox cavity
        for x in range(11, 21):
            for y in range(3, 17):
                b.cells.pop((x, y, z), None)
    _glass_finish(b)
    for y in range(0, 37, 4):                             # brick courses
        for x in range(4, 28):
            if (x, y, 13) in b.cells:
                b.set(x, y, 13, GLASS_DEEP)
    for i in range(40):                                   # pitting
        px = 4 + (_h(i, 464) % 24)
        py = _h(i, 465) % 24
        if (px, py, 13) in b.cells:
            b.set(px, py, 13, GLASS_DEEP)
    _gbox(b, 11, 3, 8, 17, 4, 9, 466)                     # frozen logs
    _gbox(b, 13, 3, 10, 19, 4, 11, 467)
    _flame(b, 13, 9, 4, 11, 468)                          # glass flames
    _flame(b, 17, 10, 4, 12, 469)
    _flame(b, 15, 8, 4, 8, 470)
    return b.build()


def build_vitrified_firering():
    # "a circle of smooth dark glass pebbles on the ground,
    # and inside the ring, frozen tendrils of slightly
    # translucent glass fire"
    b = Builder(12)
    for (dx, dz) in _disc(49):                            # scorched ground
        b.set(16 + dx, 0, 16 + dz, SAND_BLACK)
    _glass_finish(b)
    import math
    for i in range(14):                                   # pebble ring
        a = 2 * math.pi * i / 14
        px, pz = int(16 + 10.5 * math.cos(a)), int(16 + 10.5 * math.sin(a))
        _gdisc(b, px, pz, 2, 0, 471 + i)
        _gdisc(b, px, pz, 2, 1, 471 + i)
        b.set(px, 2, pz, GLASS_FACET)
    for (fx, fz, fh) in ((14, 15, 8), (18, 16, 9), (16, 13, 7),
                         (13, 18, 6), (19, 19, 7), (16, 17, 10)):
        _flame(b, fx, fz, 1, fh, 480 + fx)
    return b.build()


def build_vitrified_water_heater():
    # "a tall cylinder of thick dark glass, its top burst
    # apart in frozen shards, with rivulets of black sand
    # running down its side from the rupture"
    b = Builder(40)
    _gcyl(b, 16, 15, 8, 0, 34, 491)
    _gdisc(b, 16, 15, 7, 35, 492)
    _glass_finish(b)
    # heater cues to break the plain-cylinder read: a bright
    # rim band, pipe stubs beside the burst, a drain valve
    for (dx, dz) in _disc(64):
        if dx * dx + dz * dz > 36:
            b.set(16 + dx, 33, 15 + dz, GLASS_EDGE)
    _gcyl(b, 12, 12, 1, 35, 38, 495)
    _gcyl(b, 20, 18, 1, 35, 37, 496)
    _gbox(b, 15, 5, 23, 16, 6, 24, 497)
    b.set(16, 20, 23, GLASS_GLINT)                        # dial
    for (dx, dz) in _disc(16):                            # ruptured core
        b.set(16 + dx, 35, 15 + dz, SAND_BLACK)
    import math
    for i in range(9):                                    # burst shards
        a = 2 * math.pi * i / 9
        px, pz = int(16 + 7 * math.cos(a)), int(15 + 7 * math.sin(a))
        _shard(b, px, pz, 35, 3 + (i % 3), 493 + i, tone=GLASS_FACET)
    for (ax, az, ln) in ((23, 12, 20), (10, 19, 14), (20, 21, 24),
                         (10, 10, 10)):
        for y in range(35 - ln, 35):                      # sand rivulets
            if (y // 3) % 2 == 0:                         # (broken runs)
                b.set(ax, y, az, SAND_BLACK)
    for (dx, dz) in _disc(9):                             # sand at base
        if _h(dx, dz, 499) % 2:
            b.set(21 + dx, 0, 20 + dz, SAND_BLACK)
    for (dx, dz) in _disc(4):                             # second layer
        if (21 + dx, 0, 20 + dz) in b.cells:
            b.set(21 + dx, 1, 20 + dz, SAND_BLACK)
    return b.build()

BUILDERS = {
    "f_barber_chair": (1, build_barber_chair),
    "f_exam_chair": (1, build_exam_chair),
    # batch 2 — stacks (short / mid / tall per material)
    "f_adobe_stack_short": (2, lambda: _adobe(3, 16)),
    "f_adobe_stack_mid": (2, lambda: _adobe(6, 28)),
    "f_adobe_stack_tall": (2, lambda: _adobe(10, 44)),
    "f_brick_stack_short": (2, lambda: _brick(4, 16)),
    "f_brick_stack_mid": (2, lambda: _brick(8, 28)),
    "f_brick_stack_tall": (2, lambda: _brick(13, 44)),
    "f_log_stack_short": (2, lambda: _log_pile(2, 16)),
    "f_log_stack_mid": (2, lambda: _log_pile(4, 28)),
    "f_log_stack_tall": (2, lambda: _log_pile(7, 46)),
    "f_pipe_stack_short": (2, lambda: _pipe_pile(2, 16)),
    "f_pipe_stack_mid": (2, lambda: _pipe_pile(4, 28)),
    "f_pipe_stack_tall": (2, lambda: _pipe_pile(7, 46)),
    "f_plank_stack_short": (2, lambda: _plank_pile(5, 14)),
    "f_plank_stack_mid": (2, lambda: _plank_pile(11, 26)),
    "f_plank_stack_tall": (2, lambda: _plank_pile(18, 40)),
    "f_rebar_stack_short": (2, lambda: _rebar_pile(4, 14)),
    "f_rebar_stack_mid": (2, lambda: _rebar_pile(8, 26)),
    "f_rebar_stack_tall": (2, lambda: _rebar_pile(15, 46)),
    "f_stick_long_stack_short": (2, lambda: _pole_pile(3, 16)),
    "f_stick_long_stack_mid": (2, lambda: _pole_pile(5, 26)),
    "f_stick_long_stack_tall": (2, lambda: _pole_pile(9, 46)),
    "f_stick_stack_short": (2, lambda: _stick_pile(3, 14)),
    "f_stick_stack_mid": (2, lambda: _stick_pile(7, 26)),
    "f_stick_stack_tall": (2, lambda: _stick_pile(12, 40)),
    # batch 3 — mounds (short / mid / tall per material)
    "f_sand_mound_short": (3, lambda: _sand(10, 16, 3101)),
    "f_sand_mound_mid": (3, lambda: _sand(21, 28, 3102)),
    "f_sand_mound_tall": (3, lambda: _sand(36, 44, 3103)),
    "f_clay_mound_short": (3, lambda: _clay(11, 16, 3201)),
    "f_clay_mound_mid": (3, lambda: _clay(23, 28, 3202)),
    "f_clay_mound_tall": (3, lambda: _clay(39, 46, 3203)),
    "f_gravel_mound_short": (3, lambda: _gravel(11, 16, 3301)),
    "f_gravel_mound_mid": (3, lambda: _gravel(23, 28, 3302)),
    "f_gravel_mound_tall": (3, lambda: _gravel(40, 46, 3303)),
    "f_pebble_mound_short": (3, lambda: _pebble(11, 16, 3401)),
    "f_pebble_mound_mid": (3, lambda: _pebble(23, 28, 3402)),
    "f_pebble_mound_tall": (3, lambda: _pebble(40, 46, 3403)),
    "f_rock_mound_short": (3, lambda: _rock_mound(12, 16, 3501)),
    "f_rock_mound_mid": (3, lambda: _rock_mound(24, 28, 3502)),
    "f_rock_mound_tall": (3, lambda: _rock_mound(41, 46, 3503)),
    "f_rock_large_mound_short": (3, lambda: _rock_large(12, 16, 3601)),
    "f_rock_large_mound_mid": (3, lambda: _rock_large(24, 28, 3602)),
    "f_rock_large_mound_tall": (3, lambda: _rock_large(41, 48, 3603)),
    "f_glass_mound_short": (3, lambda: _glass(11, 20, 3701, 26)),
    "f_glass_mound_mid": (3, lambda: _glass(22, 32, 3702, 44)),
    "f_glass_mound_tall": (3, lambda: _glass(38, 48, 3703, 64)),
    # batch 4 — the vitrified set (32): household objects in
    # black glass (pale glass where the def says pale)
    "f_vitrified_armchair": (4, build_vitrified_armchair),
    "f_vitrified_bathtub": (4, build_vitrified_bathtub),
    "f_vitrified_bed": (4, build_vitrified_bed),
    "f_vitrified_bench": (4, build_vitrified_bench),
    "f_vitrified_birdbath": (4, build_vitrified_birdbath),
    "f_vitrified_bookcase": (4, build_vitrified_bookcase),
    "f_vitrified_bookcase_talker": (4, build_vitrified_bookcase_talker),
    "f_vitrified_box": (4, build_vitrified_box),
    "f_vitrified_chair": (4, build_vitrified_chair),
    "f_vitrified_counter": (4, build_vitrified_counter),
    "f_vitrified_cupboard": (4, build_vitrified_cupboard),
    "f_vitrified_desk": (4, build_vitrified_desk),
    "f_vitrified_dishwasher": (4, build_vitrified_dishwasher),
    "f_vitrified_doll": (4, build_vitrified_doll),
    "f_vitrified_dresser": (4, build_vitrified_dresser),
    "f_vitrified_dryer": (4, build_vitrified_dryer),
    "f_vitrified_fireplace": (4, build_vitrified_fireplace),
    "f_vitrified_firering": (4, build_vitrified_firering),
    "f_vitrified_floor_lamp": (4, build_vitrified_floor_lamp),
    "f_vitrified_fridge": (4, build_vitrified_fridge),
    "f_vitrified_locker": (4, build_vitrified_locker),
    "f_vitrified_mailbox": (4, build_vitrified_mailbox),
    "f_vitrified_oven": (4, build_vitrified_oven),
    "f_vitrified_planter": (4, build_vitrified_planter),
    "f_vitrified_rack": (4, build_vitrified_rack),
    "f_vitrified_shower": (4, build_vitrified_shower),
    "f_vitrified_sink": (4, build_vitrified_sink),
    "f_vitrified_sofa": (4, build_vitrified_sofa),
    "f_vitrified_table": (4, build_vitrified_table),
    "f_vitrified_toilet": (4, build_vitrified_toilet),
    "f_vitrified_washer": (4, build_vitrified_washer),
    "f_vitrified_water_heater": (4, build_vitrified_water_heater),
}
