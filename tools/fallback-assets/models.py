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
}
