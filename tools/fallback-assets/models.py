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
}
