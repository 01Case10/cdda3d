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

# ---------------------------------------------------------------- batch 5
# Plants & flora. Two asset kinds:
#  * "3D model" rows -> voxel builders below (BUILDERS entries).
#  * "Texture" rows -> TEXTURE_BUILDERS: each returns
#    (pixels, base) where pixels is a 32x32 grid of RGB rows
#    ([z][x], the tileable top texture) and base is the
#    substrate RGB the patch lies on. generate.py turns that
#    into texture layers + a ground-slab model whose top
#    reproduces the texture (see README, "Texture rows").
# Organic forms throughout: stems and leaves always carry a
# real cross-section (never 1-voxel-wide vertical cutouts) —
# Joey's no-flat-sides rule, plants especially.

import math as _math
import random as _random


def _lerp3(c0, c1, t):
    return tuple(int(round(a + (b - a) * t)) for a, b in zip(c0, c1))


def _shade3(c, f):
    return tuple(max(0, min(255, int(round(v * f)))) for v in c)


def _pnoise(x, z, period, seed):
    """Tileable value noise: lattice of the given period over
    the 32-grid (period must divide 32), smooth-interpolated.
    Periodic by construction, so textures wrap seamlessly.
    Period 32 gives per-pixel hash speckle."""
    def lat(ix, iz):
        h = ((ix % period) * 374761393 + (iz % period) * 668265263
             + seed * 974634)
        h = (h ^ (h >> 13)) * 1274126177
        return ((h ^ (h >> 16)) & 0xFFFF) / 65535.0
    fx = x * period / 32.0
    fz = z * period / 32.0
    ix, iz = int(fx), int(fz)
    tx, tz = fx - ix, fz - iz
    sx = tx * tx * (3 - 2 * tx)
    sz = tz * tz * (3 - 2 * tz)
    v00, v10 = lat(ix, iz), lat(ix + 1, iz)
    v01, v11 = lat(ix, iz + 1), lat(ix + 1, iz + 1)
    return (v00 * (1 - sx) + v10 * sx) * (1 - sz) \
        + (v01 * (1 - sx) + v11 * sx) * sz


def _fbm(x, z, seed, periods=(4, 8, 16)):
    v, amp = 0.0, 0.55
    for i, p in enumerate(periods):
        v += amp * _pnoise(x, z, p, seed + i * 131)
        amp *= 0.55
    return v  # ~0..1


class _TPaint:
    """Toroidal texture painter: writes wrap modulo 32, so
    motifs drawn across an edge tile seamlessly."""
    def __init__(self):
        self.px = [[(0, 0, 0)] * 32 for _ in range(32)]

    def set(self, x, z, c):
        self.px[z % 32][x % 32] = c

    def fill(self, fn):
        for z in range(32):
            for x in range(32):
                self.px[z][x] = fn(x, z)

    def disc(self, cx, cz, r, c):
        rr = int(r) + 1
        for dz in range(-rr, rr + 1):
            for dx in range(-rr, rr + 1):
                if dx * dx + dz * dz <= r * r:
                    self.set(cx + dx, cz + dz, c)

    def rows(self):
        return self.px


def _field(c0, c1, seed, speckle=None, speckle_amt=0.0):
    """A noise-lerped ground field as a _TPaint."""
    p = _TPaint()

    def fn(x, z):
        n = _fbm(x, z, seed)
        c = _lerp3(c0, c1, max(0.0, min(1.0, n * 1.45 - 0.18)))
        if speckle is not None:
            s = _pnoise(x, z, 32, seed + 7)
            c = _lerp3(c, speckle, speckle_amt * s)
        return c
    p.fill(fn)
    return p


# --- texture rows -------------------------------------------------

def tex_algae_green():
    # "A flat patch of green algae: a low mat of grassy green
    # seaweed fronds over wet ground, fine leafy strands in
    # mixed shades of green."
    base = (26, 40, 26)
    p = _field((22, 60, 28), (58, 116, 46), 5101,
               speckle=(104, 158, 62), speckle_amt=0.5)
    rng = _random.Random(5101)
    for _ in range(90):  # bright strand tips + wet sheen dots
        x, z = rng.randrange(32), rng.randrange(32)
        if rng.random() < 0.6:
            p.set(x, z, (128, 178, 78))
        else:
            p.set(x, z, (13, 36, 22))
    return p.rows(), base


def tex_algae_red():
    # "A flat patch of red algae: reddish marine plants with
    # rubbery little fronds over an intertidal surface, rusty
    # red and burgundy, wet and slightly glossy."
    base = (44, 34, 28)
    p = _TPaint()

    def fn(x, z):
        m = _fbm(x, z, 5102)
        if m > 0.36:  # frond mat
            c = _lerp3((116, 38, 32), (172, 76, 52),
                       _pnoise(x, z, 8, 5112))
            if _pnoise(x, z, 32, 5122) > 0.93:
                c = (206, 122, 96)  # glossy highlight
            return c
        c = _lerp3((54, 42, 34), (80, 64, 50), _fbm(x, z, 5132))
        if _pnoise(x, z, 32, 5142) > 0.93:
            c = (110, 96, 80)  # wet rock sheen
        return c
    p.fill(fn)
    return p.rows(), base


def tex_bladderwrack():
    # "Leafy olive-green fronds over a wet shore, studded with
    # small round air bladders like tiny paired balloons along
    # the frond midribs. Rubbery and flat-lying."
    base = (50, 46, 36)
    p = _TPaint()

    def fn(x, z):
        m = _fbm(x, z, 5103)
        if m > 0.33:
            return _lerp3((88, 96, 38), (126, 134, 60),
                          _pnoise(x, z, 8, 5113))
        return _lerp3((56, 52, 40), (78, 72, 56), _fbm(x, z, 5133))
    p.fill(fn)
    rng = _random.Random(5103)
    for _ in range(34):  # paired air bladders along the fronds
        x, z = rng.randrange(32), rng.randrange(32)
        for (dx, dz) in ((0, 0), (3, 1)):
            p.disc(x + dx, z + dz, 1.3, (150, 144, 74))
            p.set(x + dx, z + dz, (186, 180, 104))
    return p.rows(), base


def tex_dandelion():
    # "Low green rosettes of jagged leaves at ground level
    # dotted with bright yellow composite flowers, a few gone
    # to fluffy gray seed heads. Nothing above ankle height."
    base = (70, 62, 38)
    p = _field((62, 56, 34), (88, 98, 46), 5104,
               speckle=(52, 96, 40), speckle_amt=0.45)
    rng = _random.Random(5104)
    for _ in range(13):  # leaf rosettes: jagged star of blades
        cx, cz = rng.randrange(32), rng.randrange(32)
        for k in range(7):
            a = k * 2 * _math.pi / 7 + rng.uniform(-0.2, 0.2)
            for i in (1, 2, 3):
                tone = (58, 118, 44) if i < 3 else (84, 148, 54)
                p.set(cx + round(_math.cos(a) * i),
                      cz + round(_math.sin(a) * i), tone)
        p.disc(cx, cz, 1, (44, 96, 36))
    for _ in range(8):  # yellow composite flowers
        cx, cz = rng.randrange(32), rng.randrange(32)
        p.disc(cx, cz, 1.4, (242, 206, 42))
        p.set(cx, cz, (252, 234, 116))
    for _ in range(3):  # gray seed heads
        cx, cz = rng.randrange(32), rng.randrange(32)
        p.disc(cx, cz, 1.4, (198, 198, 190))
        p.set(cx + 1, cz, (226, 226, 218))
    return p.rows(), base


def tex_flower_marloss():
    # "Low fungal-taken flowers at ground level, mostly
    # ordinary blooms except for their brilliant cyan bulbs,
    # vivid blue-green against the soil."
    base = (56, 48, 38)
    p = _TPaint()

    def fn(x, z):
        m = _fbm(x, z, 5105)
        if m > 0.5:
            return _lerp3((64, 98, 48), (92, 128, 60),
                          _pnoise(x, z, 8, 5115))
        return _lerp3((52, 44, 34), (74, 64, 48), _fbm(x, z, 5135))
    p.fill(fn)
    rng = _random.Random(5105)
    for _ in range(11):  # blooms: muted petals, cyan bulb heart
        cx, cz = rng.randrange(32), rng.randrange(32)
        p.disc(cx, cz, 2.2, (204, 184, 184))
        p.disc(cx, cz, 1.5, (36, 214, 228))
        p.set(cx, cz, (158, 250, 252))
    return p.rows(), base


def tex_mustard():
    # "Low ground-hugging plants with small bright yellow
    # four-petaled flowers scattered over green foliage — a
    # sprinkle of yellow over green."
    base = (54, 92, 38)
    p = _field((56, 102, 40), (90, 140, 56), 5106,
               speckle=(44, 84, 32), speckle_amt=0.4)
    rng = _random.Random(5106)
    for _ in range(42):  # four-petaled flowers: plus of petals
        cx, cz = rng.randrange(32), rng.randrange(32)
        for (dx, dz) in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            p.set(cx + dx, cz + dz, (244, 206, 44))
        p.set(cx, cz, (252, 226, 92))
    return p.rows(), base


def tex_mutant_tree_sprout():
    # "A tiny green sprout that has just begun to grow, barely
    # more than a pair of small leaves breaking the soil
    # surface. Essentially flat, easy to miss."
    base = (86, 68, 44)
    p = _TPaint()

    def fn(x, z):
        c = _lerp3((88, 70, 46), (112, 90, 58), _fbm(x, z, 5107))
        if z % 8 < 2:  # tilled furrow shading
            c = _shade3(c, 0.78)
        return c
    p.fill(fn)
    rng = _random.Random(5107)
    for _ in range(4):  # sparse weed flecks, barely emerged
        p.set(rng.randrange(32), rng.randrange(32), (108, 166, 78))
    # THE sprout, centred: stem + two first leaves.
    p.set(16, 15, (96, 148, 68))
    p.set(16, 16, (104, 158, 74))
    for (dx, dz) in ((-2, -1), (-1, -1), (-1, 0), (-2, 0), (0, -1)):
        p.set(16 + dx, 16 + dz, (122, 194, 90))
    for (dx, dz) in ((2, -1), (1, -1), (1, 0), (2, 0), (0, 0)):
        p.set(16 + dx, 16 + dz, (134, 204, 98))
    p.set(14, 14, (152, 216, 112))
    p.set(18, 14, (152, 216, 112))
    return p.rows(), base


def tex_nm_nether_lichen():
    # "A surface covering of orange flowering lichen spread
    # over yellow ichor: a crusty, rough mat of green-orange
    # growth dotted with small flowers, hugging the liquid."
    base = (178, 148, 34)
    p = _TPaint()

    def fn(x, z):
        m = _fbm(x, z, 5108)
        if m > 0.46:  # crusty lichen mat
            c = _lerp3((104, 136, 50), (224, 126, 34),
                       _pnoise(x, z, 8, 5118))
            j = _pnoise(x, z, 32, 5128)
            return _shade3(c, 0.88 + 0.24 * j)
        c = _lerp3((186, 156, 36), (220, 188, 66), _fbm(x, z, 5138))
        if _pnoise(x, z, 32, 5148) > 0.94:
            c = (242, 216, 124)  # ichor gloss
        return c
    p.fill(fn)
    rng = _random.Random(5108)
    for _ in range(30):  # tiny flowers on the crust
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (250, 240, 208) if rng.random() < 0.5
              else (255, 172, 62))
    return p.rows(), base


def tex_sea_lettuce():
    # "Leafy green algae in small bright-green ruffled sheets
    # over rocks and shallows, thin and leafy like lettuce."
    base = (84, 92, 78)
    p = _TPaint()

    def fn(x, z):
        m = _fbm(x, z, 5109)
        if m > 0.43:  # lettuce sheets
            c = _lerp3((108, 178, 60), (152, 216, 96),
                       _pnoise(x, z, 8, 5119))
            if 0.43 < m < 0.50:  # ruffled pale rim
                c = (172, 232, 122)
            if _pnoise(x, z, 32, 5129) > 0.9:
                c = (82, 148, 48)  # fold shadow speckle
            return c
        return _lerp3((78, 86, 72), (104, 112, 96), _fbm(x, z, 5139))
    p.fill(fn)
    return p.rows(), base


def build_texture_slab(pixels, base):
    """The fine-path half of a Texture asset: a 2-voxel
    ground slab spanning the tile. y=1 reproduces the
    texture pixel-for-pixel; y=0 is the texture darkened
    toward the substrate colour (visible only as the
    slab's thin edge). Seats via prop_scene_for_wire like
    any furniture model, so the gate's model requirement
    is met by a model that genuinely renders."""
    b = Builder(2)
    for z in range(32):
        for x in range(32):
            c = pixels[z][x]
            b.set(x, 1, z, c)
            b.set(x, 0, z, _lerp3(_shade3(c, 0.5), base, 0.45))
    return b.build()


TEXTURE_BUILDERS = {
    "f_algae_green": (5, tex_algae_green),
    "f_algae_red": (5, tex_algae_red),
    "f_bladderwrack": (5, tex_bladderwrack),
    "f_dandelion": (5, tex_dandelion),
    "f_flower_marloss": (5, tex_flower_marloss),
    "f_mustard": (5, tex_mustard),
    "f_mutant_tree_sprout": (5, tex_mutant_tree_sprout),
    "f_nm_nether_lichen": (5, tex_nm_nether_lichen),
    "f_sea_lettuce": (5, tex_sea_lettuce),
}

# --- model rows: shared plant helpers ------------------------------

def _doff(r2):
    """Disc offsets with dx*dx + dz*dz <= r2."""
    r = int(r2 ** 0.5) + 1
    return [(dx, dz) for dz in range(-r, r + 1)
            for dx in range(-r, r + 1) if dx * dx + dz * dz <= r2]


def _col(b, cx, cz, y0, y1, r2, color):
    """Vertical column with a disc cross-section."""
    for (dx, dz) in _doff(r2):
        for y in range(y0, y1 + 1):
            b.set(cx + dx, y, cz + dz, color)


def _lean_col(b, x, z, y0, y1, lx, lz, r2, color_fn):
    """Column leaning (lx, lz) voxels over its full height."""
    span = max(1, y1 - y0)
    for y in range(y0, y1 + 1):
        t = (y - y0) / span
        cx, cz = x + round(lx * t), z + round(lz * t)
        for (dx, dz) in _doff(r2):
            b.set(cx + dx, y, cz + dz, color_fn(y))


def _leaf_paddle(b, x, y, z, dx, dz, length, width, color, dip=1):
    """A leaf: a real paddle of voxels extending from
    (x, y, z) toward (dx, dz) (unit steps), width tapering
    to the tip, tip dipping by `dip`. The midrib row sits
    one voxel proud underneath at the base half."""
    for i in range(length + 1):
        cx, cz = x + round(dx * i), z + round(dz * i)
        cy = y - (dip if i == length else 0)
        w = width if i < length - 1 else max(0, width - 1)
        for ox in range(-w, w + 1):
            for oz in range(-w, w + 1):
                if abs(ox) + abs(oz) <= w:
                    b.set(cx + ox, cy, cz + oz, color)
        if i < length // 2:  # midrib under the base half
            b.set(cx, cy - 1, cz, _shade3(color, 0.8))


def _fblob(b, cx, cy, cz, rx, ry, rz, tones, seed):
    """An organic foliage blob: jittered ellipsoid."""
    rng = _random.Random(seed)
    for y in range(cy - ry, cy + ry + 1):
        for z in range(cz - rz, cz + rz + 1):
            for x in range(cx - rx, cx + rx + 1):
                d = (((x - cx) / max(rx, 1)) ** 2
                     + ((y - cy) / max(ry, 1)) ** 2
                     + ((z - cz) / max(rz, 1)) ** 2)
                if d <= 1.0 and rng.random() > 0.16:
                    b.set(x, y, z, tones[rng.randrange(len(tones))])


def _branch(b, x, y, z, dx, dy, dz, length, r2, color):
    """A stepped diagonal branch (26-connected throughout)."""
    for i in range(length + 1):
        cx = x + round(dx * i)
        cy = y + round(dy * i)
        cz = z + round(dz * i)
        for (ox, oz) in _doff(r2 if i < length - 1 else max(0, r2 - 1)):
            b.set(cx + ox, cy, cz + oz, color)


# --- model rows -----------------------------------------------------

def build_cattails():
    # "Tall upright green stalks, each topped with the
    # distinctive brown, hot-dog-shaped seed head, with long
    # flat strap-like leaves arching between them."
    b = Builder(32)
    rng = _random.Random(5201)
    STEM, STEM_D = (62, 108, 42), (47, 86, 33)
    HEAD, HEAD_D = (114, 75, 37), (94, 60, 27)
    TIP = (180, 152, 98)
    LEAF, LEAF_D = (76, 126, 51), (57, 100, 39)
    spots = [(9, 10), (15, 8), (21, 11), (11, 17), (18, 18),
             (24, 17), (14, 24), (20, 25), (8, 22)]
    for (x, z) in spots:
        h = rng.randint(21, 26)
        for s in (-1, 1):  # strap leaves: 2-wide ribbons leaning out
            lh = h - rng.randint(7, 12)
            for y in range(lh):
                lx = x + s * (y // 5)
                tone = LEAF if y % 3 else LEAF_D
                b.set(lx, y, z, tone)
                b.set(lx, y, z + s * (y // 8), tone)
        _col(b, x, z, 0, h, 1,
             STEM if rng.random() < 0.5 else STEM_D)
        for y in range(0, h + 1):  # re-tone the stem in bands
            for (dx, dz) in _doff(1):
                b.set(x + dx, y, z + dz, STEM if y % 4 else STEM_D)
        top = h + 8
        for y in range(h - 1, top):  # hot-dog head, tapered ends
            r2 = 1 if y in (h - 1, top - 1) else 2
            for (dx, dz) in _doff(r2):
                b.set(x + dx, y, z + dz, HEAD if y % 3 else HEAD_D)
        b.set(x, top, z, TIP)
        b.set(x, top + 1, z, TIP)
    return b.build()


def _sunflower_like(head_r, petal_len, stalk_h, seed, leaf_tone,
                    petal_tone, centre_tones):
    """Shared former for f_sunflower / f_jerusalem_artichoke:
    sturdy stalk, rough leaves, a faced flower head (+z)."""
    b = Builder(stalk_h + head_r + 6)
    rng = _random.Random(seed)
    cx, cz = 15, 13
    STEM = (56, 102, 40)
    for y in range(stalk_h + 3):  # stalk bends toward the head
        zc = cz + (3 if y > stalk_h - 3 else 0)
        for (dx, dz) in _doff(2):
            b.set(cx + dx, y, zc + dz, STEM if y % 3 else (46, 86, 33))
    for (ly, dx, dz) in ((8, -1, 0), (13, 1, 0), (18, 0, 1),
                         (stalk_h - 6, -1, 1)):
        _leaf_paddle(b, cx, ly, cz + 1, dx, dz, 6, 1, leaf_tone)
    hy, hz = stalk_h + head_r + 1, cz + 4
    # sepals: green disc behind the head
    for dx in range(-head_r, head_r + 1):
        for dy in range(-head_r, head_r + 1):
            if dx * dx + dy * dy <= head_r * head_r:
                b.set(cx + dx, hy + dy, hz - 1, (66, 112, 42))
    # petals: rays in the head plane, 2 voxels thick
    for k in range(16):
        a = k * 2 * _math.pi / 16
        for i in range(head_r, head_r + petal_len):
            px = cx + round(_math.cos(a) * i)
            py = hy + round(_math.sin(a) * i)
            b.set(px, py, hz, petal_tone)
            b.set(px, py, hz + 1, petal_tone)
    # seed centre: speckled dark disc, 2 thick
    for dx in range(-head_r, head_r + 1):
        for dy in range(-head_r, head_r + 1):
            if dx * dx + dy * dy <= head_r * head_r:
                tone = centre_tones[(dx * 7 + dy * 13) % len(centre_tones)]
                b.set(cx + dx, hy + dy, hz, tone)
                b.set(cx + dx, hy + dy, hz + 1, _shade3(tone, 0.9))
    return b.build()


def build_sunflower():
    # "A tall sturdy green stalk well above waist height,
    # broad rough leaves, a huge flower head: bright yellow
    # petals around a large dark brown centre full of seeds."
    return _sunflower_like(4, 4, 25, 5202, (72, 128, 46),
                           (246, 198, 34),
                           [(94, 64, 30), (110, 78, 38), (78, 52, 24)])


def build_jerusalem_artichoke():
    # "Much like a sunflower: sturdy stalk well above waist
    # height, rough leaves, a yellow sunflower-like head
    # (smaller than a true sunflower's)."
    return _sunflower_like(3, 3, 21, 5203, (66, 118, 44),
                           (240, 200, 58),
                           [(120, 84, 34), (104, 70, 28)])


def build_brambles():
    # "A dense tangle of roots and thorny stems woven into an
    # impassable barrier, brown woody strands twisting over
    # each other with no gaps big enough to squeeze through."
    b = Builder(20)
    rng = _random.Random(5204)
    tones = [(96, 72, 44), (78, 58, 34), (112, 86, 52), (64, 48, 28)]
    for i in range(30):  # arcs woven over the mass
        cx, cz = rng.uniform(10, 22), rng.uniform(10, 22)
        ang = rng.uniform(0, _math.pi)
        dx, dz = _math.cos(ang), _math.sin(ang)
        span = rng.uniform(11, 16)
        peak = rng.uniform(9, 17)
        tone = tones[i % len(tones)]
        steps = 52
        prev_py = 0
        for s in range(steps + 1):
            t = s / steps
            px = cx + dx * (t - 0.5) * span
            pz = cz + dz * (t - 0.5) * span
            py = int(_math.sin(t * _math.pi) * peak)
            # fill the vertical run from the previous step so
            # steep arc sections stay 26-connected
            for yy in range(min(py, prev_py), max(py, prev_py) + 1):
                for (ox, oz) in ((0, 0), (1, 0), (0, 1)):
                    b.set(round(px) + ox, yy, round(pz) + oz, tone)
            prev_py = py
            if s % 7 == 3:  # thorn, diagonally seated on the stem
                b.set(round(px) + 1, py + 1, round(pz),
                      (174, 154, 120))
    for _ in range(9):  # root posts tying the tangle to ground
        x, z = rng.randrange(6, 26), rng.randrange(6, 26)
        _col(b, x, z, 0, rng.randint(4, 7), 1, tones[rng.randrange(4)])
    return b.build()


def build_japanese_knotweed():
    # "A bushy thicket of tall bamboo-like stems, hollow and
    # jointed, green and brown, with broad heart-shaped
    # leaves; stems grow densely from the base."
    b = Builder(30)
    rng = _random.Random(5205)
    STEM, STEM_D, NODE = (88, 128, 52), (74, 112, 44), (116, 100, 56)
    LEAF, LEAF_D = (64, 136, 52), (50, 112, 42)
    bases = [(16, 16), (12, 13), (20, 13), (13, 20), (19, 20),
             (16, 11), (11, 16), (21, 17)]
    for (x, z) in bases:
        h = rng.randint(19, 26)
        lx, lz = (x - 16) // 3, (z - 16) // 3
        span = max(1, h)
        for y in range(h + 1):
            t = y / span
            cx, cz = x + round(lx * t), z + round(lz * t)
            if y % 4 == 3:  # jointed node ring, browner + wider
                for (dx, dz) in _doff(2):
                    b.set(cx + dx, y, cz + dz, NODE)
            else:
                for (dx, dz) in _doff(1):
                    b.set(cx + dx, y, cz + dz,
                          STEM if y % 2 else STEM_D)
            if y >= 9 and y % 4 == 1:  # heart leaf at the node
                d = rng.choice([(1, 0), (-1, 0), (0, 1), (0, -1)])
                _leaf_paddle(b, cx, y, cz, d[0], d[1], 4, 2,
                             LEAF if rng.random() < 0.6 else LEAF_D)
    return b.build()


def build_kelp_sugar():
    # "A single long, leaflike brown blade of kelp rising
    # from the water, rippled along its edges like a ribbon,
    # more than twice a man's height; smooth, leathery,
    # olive-brown." The blade TWISTS slowly as it rises, so
    # it presents its broad face at some height from every
    # viewing angle — a flat untwisted ribbon reads as a
    # stick from half the compass.
    b = Builder(64)
    BODY, RIB, EDGE = (104, 88, 40), (130, 112, 56), (84, 68, 30)
    ROCK = (62, 52, 38)
    for y in range(3):  # holdfast: rocky root mass at the base
        r = 4 - y
        for (dx, dz) in _doff(r * r):
            b.set(16 + dx, y, 16 + dz, ROCK if (dx + y) % 3 else (50, 42, 30))
    for y in range(2, 61):
        sway = round(2 * _math.sin(y / 11.0))
        theta = y * 0.075  # slow twist, ~quarter turn per 21 rows
        ct, st = _math.cos(theta), _math.sin(theta)
        w = 4 + (1 if _math.sin(y / 2.3) > 0.35 else 0)  # edge ripple
        if y > 52:  # frayed taper toward the tip
            w = max(2, w - (y - 52) // 2)
        for t in range(-w, w + 1):
            x = 16 + round(t * ct)
            z = 16 + sway + round(t * st)
            if abs(t) <= 1:
                tone = RIB
            elif abs(t) == w:
                tone = EDGE
            else:
                tone = BODY if (t * 3 + y) % 4 else _shade3(BODY, 0.9)
            if y > 54 and abs(t) == w and (t + y) % 2:
                continue  # frayed edge gaps near the tip
            b.set(x, y, z, tone)
            # thickness: one voxel perpendicular, core only
            if abs(t) < w:
                b.set(x + round(-st), y, z + round(ct),
                      _shade3(tone, 0.92))
    return b.build()


def _mutant_trunk(b, path, bark_tones, seed):
    """path: list of (cx, cz, half_r2) per y level."""
    rng = _random.Random(seed)
    for y, (cx, cz, r2) in enumerate(path):
        for (dx, dz) in _doff(r2):
            tone = bark_tones[(dx * 3 + dz * 5 + y) % len(bark_tones)]
            b.set(cx + dx, y, cz + dz, tone)


def build_mutant_tree_sapling():
    # "A twisted and gnarled little tree, small and young,
    # its few branches bending at unnatural angles — a
    # miniature of the adult mutant tree."
    b = Builder(24)
    BARK = [(130, 140, 98), (120, 130, 90), (140, 150, 106)]
    FOL = [(138, 180, 98), (122, 164, 84), (156, 194, 112)]
    path = []
    for y in range(15):
        cx = 16 + (1 if y >= 6 else 0) + (1 if y >= 11 else 0)
        cz = 16 - (1 if y >= 11 else 0)
        path.append((cx, cz, 2 if y < 9 else 1))
    _mutant_trunk(b, path, BARK, 5206)
    top = path[-1]
    _branch(b, top[0], 12, top[1], 0.8, 0.45, 0.2, 6, 1, BARK[0])
    _branch(b, top[0], 13, top[1], -0.7, 0.5, 0.4, 5, 1, BARK[1])
    _branch(b, top[0], 14, top[1], 0.1, 0.6, -0.8, 5, 1, BARK[2])
    _fblob(b, top[0] + 5, 16, top[1] + 1, 3, 2, 3, FOL, 5216)
    _fblob(b, top[0] - 4, 17, top[1] + 2, 3, 2, 2, FOL, 5226)
    _fblob(b, top[0], 19, top[1] - 3, 2, 2, 2, FOL, 5236)
    return b.build()


def build_mutant_tree_adult():
    # "A bizarre tree whose twisted branches spread at odd
    # angles toward the sky, almost like a human figure with
    # arms raised to catch the sun; bark and foliage pale
    # green, gnarled, asymmetric."
    b = Builder(48)
    BARK = [(134, 146, 100), (124, 136, 92), (146, 158, 110)]
    FOL = [(132, 178, 96), (116, 160, 80), (150, 192, 110)]
    path = []
    for y in range(35):
        if y < 8:
            cx, cz, r2 = 16, 16, 5
        elif y < 16:
            cx, cz, r2 = 15, 17, 2
        elif y < 24:
            cx, cz, r2 = 17, 16, 2
        else:
            cx, cz, r2 = 16, 15, 1
        path.append((cx, cz, r2))
    _mutant_trunk(b, path, BARK, 5207)
    # raised-arm branches, deliberately asymmetric; each
    # foliage blob is centred on its branch's twig end so
    # the crown can never detach from the wood
    arms = [  # (base y, dx, dy, dz, len, blob r)
        (24, 0.75, 0.62, 0.15, 13, 5),
        (26, -0.7, 0.66, -0.2, 12, 4),
        (27, 0.15, 0.7, 0.75, 11, 4),
        (23, -0.3, 0.6, -0.8, 9, 3),
        (28, 0.5, 0.75, -0.5, 9, 3),
    ]
    for (by, dx, dy, dz, ln, br) in arms:
        _branch(b, 16, by, 15, dx, dy, dz, ln, 1, BARK[0])
        ex = 16 + round(dx * ln)
        ey = by + round(dy * ln)
        ez = 15 + round(dz * ln)
        _branch(b, ex, ey, ez, dx * 0.6, 0.8, dz * 0.6, 3, 0, BARK[1])
        tx = ex + round(dx * 0.6 * 3)
        ty = ey + round(0.8 * 3)
        tz = ez + round(dz * 0.6 * 3)
        _fblob(b, tx, ty + 1, tz, br, br - 1, br, FOL, 5217 + by)
    _fblob(b, 16, 36, 15, 4, 3, 4, FOL, 5247)  # sparse crown core
    return b.build()


def build_crystalline_flower():
    # "A small structure of pale green crystal grown in the
    # shape of a plant: faceted petal-like plates radiating
    # from a central stem of translucent mineral."
    b = Builder(14)
    STEM = [(168, 220, 178), (150, 205, 165)]
    PETAL = [(186, 232, 196), (206, 242, 214), (164, 216, 178)]
    TIP = (234, 252, 238)
    for y in range(8):  # 2x2 crystal stem, facet checker
        for (dx, dz) in ((0, 0), (1, 0), (0, 1), (1, 1)):
            b.set(15 + dx, y, 15 + dz, STEM[(dx + dz + y) % 2])
    cx, cz = 15.5, 15.5
    for k in range(6):  # petal plates radiating + tilting up
        a = k * 2 * _math.pi / 6 + 0.3
        dx, dz = _math.cos(a), _math.sin(a)
        for i in range(1, 6):
            px, pz = cx + dx * i, cz + dz * i
            py = 8 + (i * 2) // 3
            w = 1 if i < 4 else 0
            for ox in range(-w, w + 1):
                for oz in range(-w, w + 1):
                    if abs(ox) + abs(oz) <= w:
                        tone = PETAL[(i + k) % 3] if i < 5 else TIP
                        b.set(round(px) + ox, py, round(pz) + oz, tone)
                        if i <= 2:  # plate thickness at the base
                            b.set(round(px) + ox, py - 1,
                                  round(pz) + oz, PETAL[(i + k + 1) % 3])
    for (dx, dz) in _doff(2):  # bud heart
        b.set(15 + dx + (1 if dx > 0 else 0), 10, 15 + dz, TIP)
    b.set(16, 11, 16, TIP)
    return b.build()


def build_sea_anemone():
    # "A small sessile polyp: a short fleshy pink column
    # topped with a crown of waving stinging tentacles."
    b = Builder(14)
    COL, COL_D = (216, 140, 150), (196, 120, 132)
    TENT, TENT_T = (234, 164, 174), (248, 198, 206)
    _col(b, 16, 16, 0, 0, 16, (150, 100, 105))       # anchored foot
    _col(b, 16, 16, 1, 5, 9, COL)
    for (dx, dz) in _doff(9):                        # banded shading
        b.set(16 + dx, 2, 16 + dz, COL_D)
    _col(b, 16, 16, 6, 6, 9, (228, 154, 162))        # oral disc
    for (dx, dz) in _doff(1):                        # mouth
        b.set(16 + dx, 6, 16 + dz, (178, 102, 112))
    rng = _random.Random(5210)
    ring = []
    for k in range(14):
        a = k * 2 * _math.pi / 14
        ring.append((16 + round(3 * _math.cos(a)),
                     16 + round(3 * _math.sin(a)),
                     _math.cos(a), _math.sin(a)))
    for k in range(8):
        a = k * 2 * _math.pi / 8 + 0.4
        ring.append((16 + round(1.8 * _math.cos(a)),
                     16 + round(1.8 * _math.sin(a)),
                     _math.cos(a), _math.sin(a)))
    for (x, z, ox, oz) in ring:  # tentacles lean outward at tips
        h = rng.randint(3, 5)
        for y in range(7, 7 + h):
            t = (y - 6) / h
            b.set(x + round(ox * t * 1.6), y, z + round(oz * t * 1.6),
                  TENT_T if y == 6 + h else TENT)
    return b.build()


def build_sea_sponge():
    # "An immobile, lumpy little brown creature anchored to
    # the sea floor, its irregular porous body full of holes
    # and bumps — nothing like a square kitchen sponge."
    b = Builder(12)
    TONES = [(128, 96, 58), (114, 84, 48), (142, 108, 66)]
    PORE = (64, 46, 27)
    rng = _random.Random(5211)
    radii = [6, 7, 7, 6, 6, 5, 4]
    for y, r in enumerate(radii):
        for (dx, dz) in _doff(r * r):
            if rng.random() < 0.05 and y > 0:
                continue  # surface roughness
            tone = TONES[(dx * 5 + dz * 3 + y * 7) % 3]
            b.set(16 + dx, y, 16 + dz, tone)
    for _ in range(5):  # knobbly bumps
        x, z = 16 + rng.randint(-5, 5), 16 + rng.randint(-5, 5)
        b.set(x, rng.randint(2, 5), z, TONES[rng.randrange(3)])
    for _ in range(16):  # pores: dark pits on the surface
        x = 16 + rng.randint(-6, 6)
        z = 16 + rng.randint(-6, 6)
        y = rng.randint(1, 6)
        if (x - 16) ** 2 + (z - 16) ** 2 <= 49:
            b.set(x, y, z, PORE)
    for (hx, hz) in ((13, 13), (19, 18)):  # top oscula (dark throats)
        for (dx, dz) in _doff(1):
            for y in (5, 6):
                b.set(hx + dx, y, hz + dz, PORE)
    return b.build()


def build_wild_rice():
    # "Tall grass-like stalks in green and brown rising from
    # shallow water, with slender seed heads of grain at
    # their tops — a loose thicket of upright stems."
    b = Builder(32)
    rng = _random.Random(5212)
    STEM, STEM_D = (98, 122, 54), (116, 110, 58)
    GRAIN, GRAIN_D = (198, 172, 102), (176, 148, 80)
    LEAF = (84, 118, 48)
    bases = [(10, 11), (15, 9), (21, 11), (12, 16), (18, 16),
             (23, 18), (10, 22), (16, 22), (21, 24), (14, 26),
             (19, 13)]
    for (x, z) in bases:
        h = rng.randint(23, 29)
        lx = rng.randint(-2, 2)
        for y in range(h):  # plus-section low, single file high
            cx = x + round(lx * y / h)
            if y < h // 2:
                for (dx, dz) in _doff(1):
                    b.set(cx + dx, y, z + dz,
                          STEM if y % 3 else STEM_D)
            else:
                b.set(cx, y, z, STEM if y % 3 else STEM_D)
        top_x = x + lx
        for i in range(6):  # seed head: grains hugging the tip
            y = h - 5 + i
            b.set(top_x, y, z, GRAIN if i % 2 else GRAIN_D)
            if i % 2 == 0:
                b.set(top_x + 1, y, z, GRAIN)
            else:
                b.set(top_x - 1, y, z, GRAIN_D)
        b.set(top_x, h + 1, z, GRAIN)  # awn tip
        if rng.random() < 0.7:  # a strap leaf from the base
            s = rng.choice([-1, 1])
            for y in range(rng.randint(9, 14)):
                b.set(x + s * (y // 5), y, z + s * (y // 7), LEAF)
    return b.build()


# ---------------------------------------------------------------- batch 6
# Three themed furniture sets: cardboard, dirt mounds, generators.

# --- cardboard: one corrugated material language across the set --
# "boxes filled with rags and junk stacked like bricks into a
# brown corrugated wall... Tape seams and crushed corners show
# everywhere." Box courses, tape strips, shipping labels, cut
# corrugated edges on every flap.

CB_TONES = [(176, 142, 96), (166, 132, 88), (184, 150, 104),
            (158, 124, 82)]
CB_DARK = (136, 106, 68)      # seams between boxes
CB_EDGE = (200, 170, 124)     # cut corrugated edge
CB_TAPE = (209, 201, 181)     # duct tape
CB_LABEL = (233, 229, 216)    # shipping label
CB_PRINT = (104, 96, 88)      # label print
CB_CRUSH = (122, 94, 60)      # crushed corner
CB_HOLE = (58, 46, 32)        # hand hole / dark gap


def _cb_face(x, y, z, seed, front, back):
    """Colour of one voxel of a stacked-box wall: per-box tone,
    dark course/box seams on the faces, subtle corrugation
    striping on the faces, tape + label dressing on the front."""
    course = y // 6
    c = _pick(CB_TONES, seed, (x + (course % 2) * 7) // 14, course,
              z // 6)
    if y % 6 == 5:
        c = _shade(c, 0.8)                      # course seam
    if front or back:
        if (x + (course % 2) * 7) % 14 == 0:
            c = CB_DARK                         # box seam
        elif x % 2 == 0:
            c = _shade(c, 1.05)                 # corrugation ridge
    if front:
        if y in (11, 12) and 4 <= x <= 27:
            c = _pick([CB_TAPE, CB_TAPE], seed, x) \
                if _h(seed, x) % 5 else CB_TAPE     # horizontal tape
        if x in (8, 9, 22, 23) and y <= 17:
            c = CB_TAPE                         # vertical tape
        if 17 <= x <= 22 and 14 <= y <= 17:
            c = CB_LABEL                        # shipping label
            if (x * 3 + y) % 4 == 0:
                c = CB_PRINT
    return c


def _cardboard_wall(door, seed):
    """Stacked-box wall x2..29, z13..18, y0..25. door: None
    (plain wall), 'closed' (flap shut in a central opening),
    'open' (flap swung out toward +z, passage clear)."""
    b = Builder(28)
    OX0, OX1, OY1 = 12, 19, 19        # door opening x-range, top
    for y in range(26):
        for z in range(13, 19):
            for x in range(2, 30):
                if door and OX0 <= x <= OX1 and y <= OY1:
                    continue          # the opening
                c = _cb_face(x, y, z, seed, z == 18, z == 13)
                if (x, y, z) in ((2, 0, 18), (2, 1, 18), (3, 0, 18)):
                    c = CB_CRUSH      # crushed bottom corner
                b.set(x, y, z, c)
    if door == "closed":
        # one big box flap, slightly recessed, cut-edge border,
        # tape hinge on the left, hand hole near the top right
        for y in range(20):
            for z in range(15, 18):
                for x in range(OX0, OX1 + 1):
                    c = _pick(CB_TONES, seed, 77, y // 6)
                    if x in (OX0, OX1) or y == OY1:
                        c = CB_EDGE
                    if x == OX0 and z == 17:
                        c = CB_TAPE   # hinge strip
                    if z == 17 and 17 <= x <= 18 and 13 <= y <= 14:
                        c = CB_HOLE   # hand hole
                    b.set(x, y, z, c)
    elif door == "open":
        # flap swung 90 degrees out toward +z, hinged on the
        # wall's front-left jamb; far end sags one voxel
        for y in range(20):
            for z in range(19, 29):
                for x in (10, 11):
                    if z >= 26 and y == 19:
                        continue      # sagging far corner
                    c = _pick(CB_TONES, seed, 78, y // 6)
                    if z == 28 or y == 19 or x == 10:
                        c = CB_EDGE
                    if z in (19, 20) and x == 11:
                        c = CB_TAPE   # hinge
                    if x == 10 and z in (25, 26) and 13 <= y <= 14:
                        c = CB_HOLE   # hand hole
                    b.set(x, y, z, c)
    return b.build()


def build_cardboard_wall():
    return _cardboard_wall(None, 6102)


def build_cardboard_door():
    return _cardboard_wall("closed", 6103)


def build_cardboard_door_o():
    return _cardboard_wall("open", 6104)


def build_cardboard_fort():
    """A large box tipped on its side: crawl-in shelter, open
    side facing +z with a sagging flap, blanket pile inside,
    plastic sheet over the roof."""
    b = Builder(24)
    seed = 6105
    PLASTIC = (198, 206, 210)
    PLASTIC_D = (178, 188, 194)

    def wall(x, y, z):
        c = _cb_face(x, y, z, seed, z >= 25, z <= 6)
        b.set(x, y, z, c)

    for y in range(20):
        for x in range(4, 28):                    # back wall
            for z in (5, 6):
                wall(x, y, z)
        for z in range(5, 27):                    # side walls
            for x in (4, 5, 26, 27):
                wall(x, y, z)
        for x in range(4, 28):                    # front wall
            if 10 <= x <= 21 and y <= 13:
                continue                          # crawl entrance
            for z in (25, 26):
                wall(x, y, z)
    for y in (19, 20):                            # roof slab
        for x in range(4, 28):
            for z in range(5, 27):
                c = _cb_face(x, y, z, seed, False, False)
                if y == 20:
                    c = _shade(c, 1.04)
                b.set(x, y, z, c)
    for x in range(3, 21):                        # plastic sheet
        for z in range(8, 25):
            c = PLASTIC if (x + z) % 7 < 5 else PLASTIC_D
            b.set(x, 21, z, c)
    for y in (18, 19, 20):                        # sheet drapes
        for z in range(8, 25):                    # over the left
            b.set(3, y, z, PLASTIC_D if y == 18 else PLASTIC)
    for x in range(11, 21):                       # entrance flap,
        for y in range(12, 16):                   # hanging + sag
            if y == 12 and _h(seed, x) % 3 == 0:
                continue
            c = CB_EDGE if y == 15 else _pick(CB_TONES, seed, 79, x)
            b.set(x, y, 27, c)
    BLANKET_R = (148, 72, 62)
    BLANKET_B = (74, 88, 128)
    for x in range(8, 24):                        # blanket pile
        for z in range(9, 23):
            c = BLANKET_R if (x // 4 + z // 4) % 2 else BLANKET_B
            b.set(x, 0, z, c)
            if (x + z) % 5 == 0:
                b.set(x, 1, z, _shade(c, 1.08))   # fold ridges
    for x in range(8, 13):                        # pillow lump
        for z in range(8, 12):
            for y in range(2):
                b.set(x, y, z, (216, 208, 192))
    return b.build()


def tex_cardboard_floor():
    # "sheets of brown corrugated cardboard duct-taped together
    # edge to edge, laid over a plastic sheet on the ground"
    base = (116, 120, 124)          # the plastic under-sheet
    p = _TPaint()

    def fn(x, z):
        panel = (x // 16, z // 16)
        c = _pick(CB_TONES, 6111, panel[0], panel[1], (x + z) // 5)
        if x % 2 == 0:
            c = _shade3(c, 1.05)    # corrugation ridges
        if x % 16 == 0 or z % 16 == 0:
            c = tuple(CB_DARK)      # panel seams
        if _pnoise(x, z, 32, 6118) > 0.93:
            c = _shade3(c, 0.78)    # scuffs
        if x >= 26 and z <= 5:
            c = _lerp3(c, (190, 196, 200), 0.55)  # plastic peeks
        return c
    p.fill(fn)
    for x in range(2, 14):          # tape along one seam
        for z in (15, 16):
            p.set(x, z, CB_TAPE if _h(6111, x) % 4 else CB_DARK)
    for z in range(18, 30):         # tape along another
        for x in (15, 16):
            p.set(x, z, CB_TAPE if _h(6112, z) % 4 else CB_DARK)
    return p.rows(), base


def tex_cardboard_roof():
    # "boxes stuffed with scrap cardboard and paper, layered in
    # brown corrugated courses, plastic sheets on top to shed
    # water" — lumpy, taped at the seams
    base = (96, 74, 50)
    p = _TPaint()

    def fn(x, z):
        band = z // 6
        c = _pick(CB_TONES, 6121, band, (x + band * 5) // 11)
        c = _lerp3(c, _shade3(c, 0.82),
                   max(0.0, _fbm(x, z, 6122) - 0.35))  # lumpiness
        if z % 6 == 0:
            c = tuple(CB_DARK)                  # course seam
        elif (x + band * 5) % 11 == 0:
            c = _shade3(c, 0.85)                # box joint
        if z % 6 == 3 and (x // 9) % 2 == 0:
            c = CB_TAPE                         # taped seams
        return c
    p.fill(fn)
    for (x0, z0, x1, z1) in ((3, 4, 13, 13), (17, 18, 28, 27)):
        for x in range(x0, x1 + 1):             # plastic sheets
            for z in range(z0, z1 + 1):
                c = (216, 224, 228) if (x + z) % 7 < 2 \
                    else (200, 208, 212)
                if x in (x0, x1) or z in (z0, z1):
                    c = _shade3(c, 0.9)
                p.set(x, z, c)
    return p.rows(), base


# --- dirt mounds: farming heaps at four growth stages -----------
# pile = "heaped to shoulder height", shallow = "knee height or
# less". Stages per the table: seed (bare, planted spot),
# seedling (tiny sprout), mature (nearly full-grown, green),
# harvest (full-sized, PALE green — ripe, ready for harvest).

SOIL_TONES = [(112, 86, 58), (102, 78, 52), (122, 96, 66),
              (94, 70, 46)]
SOIL_DARK = (82, 60, 38)
SOIL_STONE = (140, 134, 126)
CROP_STEM = (88, 116, 52)
CROP_GREEN = [(74, 128, 52), (64, 116, 46), (88, 142, 60)]
CROP_PALE = [(168, 176, 96), (182, 186, 108), (150, 160, 84)]
CROP_GRAIN = (208, 198, 122)
SPROUT_T = [(110, 180, 80), (126, 192, 92)]


def _crop_plant(b, cx, cz, y0, h, tones, seed, grain=False):
    """A crop plant: tapering stalk, leaf paddles at three
    heights, leafy crown blob; optional pale grain dots."""
    for i in range(h):
        t = i / max(1, h - 1)
        r2 = 1 if t < 0.55 else 0
        for (dx, dz) in _doff(r2):
            b.set(cx + dx, y0 + i, cz + dz,
                  CROP_STEM if i % 3 else _shade(CROP_STEM, 0.85))
    dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)]
    for k, frac in enumerate((0.35, 0.6, 0.82)):
        y = y0 + int(h * frac)
        dx, dz = dirs[(seed + k) % 4]
        _leaf_paddle(b, cx, y, cz, dx, dz, 5, 2,
                     tones[k % len(tones)], dip=1)
        dx, dz = dirs[(seed + k + 2) % 4]
        _leaf_paddle(b, cx, y, cz, dx, dz, 4, 2,
                     tones[(k + 1) % len(tones)], dip=1)
    _fblob(b, cx, y0 + h + 1, cz, 3, 2, 3, tones, seed)
    if grain:
        placed = 0
        for i in range(60):
            if placed >= 14:
                break
            gx = cx + _h(seed, i, 1) % 7 - 3
            gz = cz + _h(seed, i, 2) % 7 - 3
            gy = y0 + h + _h(seed, i, 3) % 4
            # grain only where it touches the plant (no floaters)
            if any((gx + dx, gy + dy, gz + dz) in b.cells
                   for dx in (-1, 0, 1) for dy in (-1, 0, 1)
                   for dz in (-1, 0, 1)):
                b.set(gx, gy, gz, CROP_GRAIN)
                placed += 1


def _dirtmound(H, R, power, stage, seed):
    grid_h = H + 20
    b = Builder(grid_h)
    heights = _mound_heights(H, R, seed, power=power, wobble=0.09)
    tops = _tops(heights)

    def soil(x, y, z, surface, tops_):
        if not surface:
            return _shade(_pick(SOIL_TONES, seed, x // 5, z // 5),
                          0.78)
        if _h(seed, x, z) % 25 == 0:
            return SOIL_STONE                     # small stones
        return _pick(SOIL_TONES, seed, x // 3, z // 3,
                     _h(seed, x, z) % 3)
    _fill_tops(b, tops, soil)
    # crest: highest column nearest the centre
    (cx, cz), top = max(
        tops.items(),
        key=lambda kv: (kv[1], -((kv[0][0] - 16) ** 2
                                  + (kv[0][1] - 16) ** 2)))
    if stage == "seed":
        for (dx, dz) in _doff(9):                 # tilled spot
            x, z = cx + dx, cz + dz
            if (x, z) in tops:
                b.set(x, tops[(x, z)] - 1, z, SOIL_DARK)
        for i in range(5):                        # sown seeds
            x = cx + _h(seed, i, 7) % 5 - 2
            z = cz + _h(seed, i, 8) % 5 - 2
            if (x, z) in tops:
                b.set(x, tops[(x, z)] - 1, z, (198, 180, 132))
    elif stage == "seedling":
        for i in range(3):
            b.set(cx, top + i, cz, CROP_STEM)
        _leaf_paddle(b, cx, top + 3, cz, 1, 0, 3, 1,
                     SPROUT_T[0], dip=1)
        _leaf_paddle(b, cx, top + 3, cz, -1, 0, 3, 1,
                     SPROUT_T[1], dip=1)
        _leaf_paddle(b, cx, top + 2, cz, 0, 1, 2, 1,
                     SPROUT_T[0], dip=1)
    elif stage == "mature":
        _crop_plant(b, cx, cz, top, 13, CROP_GREEN, seed)
    elif stage == "harvest":
        _crop_plant(b, cx, cz, top, 14, CROP_PALE, seed,
                    grain=True)
    return b.build()


# --- generators: four genuinely different machines --------------
# All four defs specify the CDDA green-and-white scheme; they
# differ in size, housing, frame and fittings (and the military
# unit wears it as camouflage).

GEN_GREEN = (70, 108, 64)
GEN_GREEN_D = (54, 86, 50)
GEN_WHITE = (228, 230, 226)
GEN_DARK = (48, 50, 52)
GEN_STEEL = (148, 152, 156)
GEN_STEEL_D = (108, 112, 116)
GEN_RUBBER = (28, 28, 30)
GEN_RED = (170, 54, 46)
GEN_SOCKET = (22, 22, 24)
GEN_PANEL = (216, 218, 214)
GEN_VENT = (38, 42, 40)


def _gen_frame(b, x0, x1, z0, z1, h, c):
    """Rectangular tube frame: 2x2 corner posts, bottom and
    top rails on all four sides."""
    for (px, pz) in ((x0, z0), (x0, z1 - 1), (x1 - 1, z0),
                     (x1 - 1, z1 - 1)):
        b.box(px, 0, pz, px + 1, h - 1, pz + 1, c)
    for pz in (z0, z1 - 1):
        b.box(x0, 0, pz, x1, 1, pz + 1, c)
        b.box(x0, h - 2, pz, x1, h - 1, pz + 1, c)
    for px in (x0, x1 - 1):
        b.box(px, 0, z0, px + 1, 1, z1, c)
        b.box(px, h - 2, z0, px + 1, h - 1, z1, c)


def _gen_outlets(b, x0, y0, z, n, seed):
    """Outlet sockets on a panel face at z: dark 2x2 sockets
    with pale centres, spaced along x from x0."""
    for i in range(n):
        ox = x0 + i * 4
        for dx in range(2):
            for dy in range(2):
                b.set(ox + dx, y0 + dy, z, GEN_SOCKET)
        b.set(ox, y0, z, GEN_PANEL)


def _gen_block_fins(b, x0, x1, z0, z1, y0, y1, seed):
    """Engine block with cooling-fin striping on both z faces."""
    for y in range(y0, y1 + 1):
        for z in (z0, z1):
            for x in range(x0, x1 + 1):
                c = GEN_GREEN_D if x % 3 == 0 else GEN_GREEN
                b.set(x, y, z, c)
    for y in range(y0, y1 + 1):
        for z in range(z0, z1 + 1):
            for x in (x0, x1):
                b.set(x, y, z, GEN_GREEN)


def build_portable_generator():
    """Small camping generator in a tubular frame: small tank,
    recoil starter, simple 2-outlet panel."""
    b = Builder(24)
    _gen_frame(b, 5, 26, 9, 22, 13, GEN_DARK)
    _gen_block_fins(b, 9, 21, 12, 19, 2, 8, 6201)
    for y in range(2, 9):                          # starter disc
        for z in range(12, 20):                    # on the -x face
            if (z - 15.5) ** 2 + (y - 5) ** 2 <= 7:
                b.set(8, y, z, GEN_DARK)
    b.set(8, 5, 15, GEN_STEEL)
    b.set(8, 5, 16, GEN_STEEL)
    b.box(10, 9, 13, 20, 11, 18, GEN_WHITE)        # fuel tank
    b.box(10, 10, 13, 20, 10, 18, GEN_GREEN)       # tank stripe
    b.cyl_y(15, 16, 1.5, 12, 12, GEN_RED)          # fuel cap
    b.box(10, 0, 13, 12, 1, 18, GEN_DARK)          # engine mounts
    b.box(18, 0, 13, 20, 1, 18, GEN_DARK)
    b.box(17, 3, 21, 24, 8, 21, GEN_PANEL)         # outlet panel
    b.box(17, 2, 21, 24, 2, 21, GEN_DARK)          # panel foot rail
    _gen_outlets(b, 18, 4, 21, 2, 6201)
    b.box(22, 7, 21, 23, 8, 21, GEN_RED)           # switch
    return b.build()


def build_gasoline_generator_12000():
    """The big wheeled unit: wheels + pull handle, large tank,
    muffler, 4-outlet breaker panel on the long side."""
    b = Builder(30)
    _gen_frame(b, 4, 27, 8, 23, 19, GEN_DARK)
    for wz in (8, 22):                             # wheels, -x end
        for x in range(4, 11):
            for y in range(9):
                if (x - 7) ** 2 + (y - 4) ** 2 <= 16:
                    b.set(x, y, wz, GEN_RUBBER)
                    b.set(x, y, wz + 1, GEN_RUBBER)
        b.box(6, 3, wz, 8, 5, wz + 1, GEN_STEEL)   # hubs
    _gen_block_fins(b, 8, 23, 11, 20, 2, 12, 6202)
    b.box(9, 13, 12, 22, 16, 19, GEN_WHITE)        # big tank
    b.cyl_y(12, 15, 1.5, 17, 17, GEN_RED)
    b.box(16, 14, 9, 23, 16, 10, GEN_STEEL_D)      # muffler
    for x in range(17, 23, 2):
        b.set(x, 15, 9, GEN_DARK)                  # muffler holes
    b.box(9, 0, 12, 11, 1, 19, GEN_DARK)           # engine mounts
    b.box(20, 0, 12, 22, 1, 19, GEN_DARK)
    b.box(10, 4, 23, 21, 10, 23, GEN_PANEL)        # breaker panel
    for px in (11, 19):                            # panel posts
        b.box(px, 0, 23, px + 1, 3, 23, GEN_DARK)
    _gen_outlets(b, 11, 5, 23, 3, 6202)
    for i in range(2):                             # breakers
        b.box(12 + i * 3, 8, 23, 13 + i * 3, 9, 23, GEN_DARK)
    b.box(19, 8, 23, 20, 9, 23, GEN_RED)           # main switch
    for pz in (10, 21):                            # pull handle
        b.box(27, 13, pz, 28, 18, pz, GEN_STEEL)
    b.box(28, 18, 10, 28, 19, 21, GEN_STEEL)
    return b.build()


def _gen_housing(b, x0, x1, z0, z1, y0, y1, color_fn, seed):
    for y in range(y0, y1 + 1):
        for z in range(z0, z1 + 1):
            for x in range(x0, x1 + 1):
                if x in (x0, x1) or z in (z0, z1) \
                        or y in (y0, y1):
                    b.set(x, y, z, color_fn(x, y, z))


def build_diesel_generator():
    """Blocky industrial unit on skids: vented housing, control
    panel with display, exhaust stack."""
    b = Builder(30)
    for pz in (10, 19):                            # skid rails
        b.box(3, 0, pz, 28, 1, pz + 2, GEN_DARK)

    def diesel_col(x, y, z):
        if y >= 15:
            return GEN_WHITE                       # top band
        if z in (9, 22) and 6 <= y <= 13 and y % 3 == 1:
            return GEN_VENT                        # cooling vents
        return GEN_GREEN_D if (x + y) % 7 == 0 else GEN_GREEN
    _gen_housing(b, 5, 26, 9, 22, 2, 17, diesel_col, 6203)
    b.box(17, 4, 22, 25, 11, 23, GEN_PANEL)        # control panel
    _gen_outlets(b, 18, 5, 23, 2, 6203)
    b.box(18, 9, 23, 20, 10, 23, (150, 200, 160))  # display
    b.box(22, 9, 23, 23, 10, 23, GEN_RED)
    b.cyl_y(9, 12, 1.5, 18, 22, GEN_STEEL_D)       # exhaust stack
    b.box(8, 22, 11, 10, 22, 13, GEN_DARK)         # stack cap
    b.cyl_y(20, 15, 1.5, 18, 18, GEN_DARK)         # fuel cap
    b.box(14, 18, 13, 17, 19, 16, GEN_STEEL_D)     # lifting eye
    b.set(15, 19, 14, GEN_DARK)
    b.set(16, 19, 15, GEN_DARK)
    return b.build()


def build_military_generator():
    """Field unit: camouflage housing (the def's green-and-
    white camo tones), skids, tow bar, weatherproof panel with
    its cover open, lifting eyes, stencil plate."""
    b = Builder(30)
    for pz in (10, 19):
        b.box(3, 0, pz, 28, 1, pz + 2, GEN_DARK)
    b.box(0, 0, 11, 3, 1, 12, GEN_STEEL_D)         # tow bar
    b.box(0, 0, 19, 3, 1, 20, GEN_STEEL_D)
    b.box(0, 0, 11, 0, 1, 20, GEN_STEEL_D)
    OLIVE = (88, 96, 60)
    CAMO_G = (62, 76, 46)
    CAMO_W = (198, 202, 188)

    def camo(x, y, z):
        n = _vnoise(x + y * 2, z + y, 7, 6204)
        if z in (9, 22) and 6 <= y <= 12 and y % 3 == 1:
            return GEN_VENT
        if n < 0.38:
            return OLIVE
        if n < 0.74:
            return CAMO_G
        return CAMO_W
    _gen_housing(b, 5, 26, 9, 22, 2, 16, camo, 6204)
    b.box(17, 4, 22, 25, 8, 23, GEN_DARK)          # panel recess
    _gen_outlets(b, 18, 5, 23, 2, 6204)
    b.box(17, 12, 22, 25, 13, 25, CAMO_G)          # cover, open
    b.box(17, 9, 23, 18, 11, 23, GEN_STEEL_D)      # cover hinge
    for (ex, ez) in ((7, 11), (24, 11), (7, 20), (24, 20)):
        b.box(ex, 17, ez, ex + 1, 19, ez + 1, GEN_STEEL_D)
    b.box(7, 19, 11, 8, 19, 12, GEN_STEEL_D)
    b.box(24, 19, 20, 25, 19, 21, GEN_STEEL_D)
    for z in range(12, 18):                        # stencil plate
        for y in range(8, 11):
            b.set(26, y, z, CAMO_W if (z + y) % 3
                    else GEN_DARK)
    b.cyl_y(10, 18, 1.5, 17, 20, GEN_STEEL_D)      # exhaust
    return b.build()


# batch 6 texture rows (registered here: TEXTURE_BUILDERS is
# defined above the batch-6 section in this file)
TEXTURE_BUILDERS["f_cardboard_floor"] = (6, tex_cardboard_floor)
TEXTURE_BUILDERS["f_cardboard_roof"] = (6, tex_cardboard_roof)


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
    # batch 5 — plants & flora, model rows (texture rows live
    # in TEXTURE_BUILDERS above)
    "f_brambles": (5, build_brambles),
    "f_cattails": (5, build_cattails),
    "f_crystalline_flower": (5, build_crystalline_flower),
    "f_japanese_knotweed": (5, build_japanese_knotweed),
    "f_jerusalem_artichoke": (5, build_jerusalem_artichoke),
    "f_kelp_sugar": (5, build_kelp_sugar),
    "f_mutant_tree_adult": (5, build_mutant_tree_adult),
    "f_mutant_tree_sapling": (5, build_mutant_tree_sapling),
    "f_sea_anemone": (5, build_sea_anemone),
    "f_sea_sponge": (5, build_sea_sponge),
    "f_sunflower": (5, build_sunflower),
    "f_wild_rice": (5, build_wild_rice),
    # batch 6 — cardboard set (texture rows in TEXTURE_BUILDERS)
    "f_cardboard_door": (6, build_cardboard_door),
    "f_cardboard_door_o": (6, build_cardboard_door_o),
    "f_cardboard_fort": (6, build_cardboard_fort),
    "f_cardboard_wall": (6, build_cardboard_wall),
    # batch 6 — dirt mounds: pile (shoulder-high) vs shallow
    # (knee-high), four growth stages each
    "f_dirtmound_pile_seed": (6, lambda: _dirtmound(23, 14, 1.7,
                                                     "seed", 6303)),
    "f_dirtmound_pile_seedling": (6, lambda: _dirtmound(
        23, 14, 1.7, "seedling", 6304)),
    "f_dirtmound_pile_mature": (6, lambda: _dirtmound(23, 14, 1.7,
                                                      "mature", 6302)),
    "f_dirtmound_pile_harvest": (6, lambda: _dirtmound(
        23, 14, 1.7, "harvest", 6301)),
    "f_dirtmound_shallow_seed": (6, lambda: _dirtmound(
        8, 15, 2.4, "seed", 6313)),
    "f_dirtmound_shallow_seedling": (6, lambda: _dirtmound(
        8, 15, 2.4, "seedling", 6314)),
    "f_dirtmound_shallow_mature": (6, lambda: _dirtmound(
        8, 15, 2.4, "mature", 6312)),
    "f_dirtmound_shallow_harvest": (6, lambda: _dirtmound(
        8, 15, 2.4, "harvest", 6311)),
    # batch 6 — generators
    "f_12000_gasoline_generator": (6, build_gasoline_generator_12000),
    "f_diesel_generator": (6, build_diesel_generator),
    "f_military_generator": (6, build_military_generator),
    "f_portable_generator": (6, build_portable_generator),
}


# ---------------------------------------------------------------- batch 7
# Misc furniture singles: 37 one-off objects with no family to
# lean on, each authored from its own entity-table row (the
# real-world referent, per the prop-faithfulness rule).

def _disc_xy(b, cx, cy, z, r, color):
    """Disc in the x-y plane at fixed z (r may be fractional)."""
    ri = int(r) + 1
    for dy in range(-ri, ri + 1):
        for dx in range(-ri, ri + 1):
            if dx * dx + dy * dy <= r * r:
                b.set(cx + dx, cy + dy, z, color)


def _disc_zy(b, cz, cy, x, r, color):
    """Disc in the z-y plane at fixed x."""
    ri = int(r) + 1
    for dy in range(-ri, ri + 1):
        for dz in range(-ri, ri + 1):
            if dz * dz + dy * dy <= r * r:
                b.set(x, cy + dy, cz + dz, color)


def _sphere(b, cx, cy, cz, r, color_fn):
    """Filled sphere; color_fn(x, y, z) -> RGB."""
    ri = int(r) + 1
    for y in range(cy - ri, cy + ri + 1):
        for z in range(cz - ri, cz + ri + 1):
            for x in range(cx - ri, cx + ri + 1):
                if ((x - cx) ** 2 + (y - cy) ** 2
                        + (z - cz) ** 2 <= r * r):
                    b.set(x, y, z, color_fn(x, y, z))


def _grow_blob(b, cx, cy, cz, rx, ry, rz, tones, seed, density=0.55):
    """An amorphous mass grown from a solid core: shell voxels
    are only added when 26-adjacent to an existing voxel of
    this blob, so the result is one connected component by
    construction (fog, alien tissue)."""
    rng = _random.Random(seed)
    core = set()
    for y in range(cy - ry, cy + ry + 1):
        for z in range(cz - rz, cz + rz + 1):
            for x in range(cx - rx, cx + rx + 1):
                d = (((x - cx) / max(rx, 1)) ** 2
                     + ((y - cy) / max(ry, 1)) ** 2
                     + ((z - cz) / max(rz, 1)) ** 2)
                if d <= 0.42:
                    core.add((x, y, z))
    cand = []
    for y in range(cy - ry - 2, cy + ry + 3):
        for z in range(cz - rz - 2, cz + rz + 3):
            for x in range(cx - rx - 2, cx + rx + 3):
                d = (((x - cx) / max(rx, 1)) ** 2
                     + ((y - cy) / max(ry, 1)) ** 2
                     + ((z - cz) / max(rz, 1)) ** 2)
                if 0.42 < d <= 1.15:
                    cand.append((x, y, z))
    rng.shuffle(cand)
    solid = set(core)
    for (x, y, z) in cand:
        if rng.random() > density:
            continue
        near = any((x + dx, y + dy, z + dz) in solid
                   for dx in (-1, 0, 1) for dy in (-1, 0, 1)
                   for dz in (-1, 0, 1))
        if near:
            solid.add((x, y, z))
    for (x, y, z) in solid:
        b.set(x, y, z, tones[rng.randrange(len(tones))])


def build_lixa_unfold_barrier():
    # "A wall of flat space: what appears to be a flat
    # light-gray wall painted in perfect detail with the
    # tunnel behind it, but the surface ripples faintly like
    # lazy water." A thin slab whose front face carries the
    # PAINTED tunnel — flat colour work, no real depth — with
    # faint horizontal ripple sheen bands across the paint.
    b = Builder(28)
    WALL = (198, 200, 202)
    WALL_D = (172, 174, 178)
    for y in range(0, 26):
        for x in range(3, 29):
            c = WALL if (x + y) % 7 else WALL_D
            b.set(x, y, 15, c)
            b.set(x, y, 16, c)
    # The painted tunnel mouth: arch opening (rectangle with a
    # semicircular top) in deep tunnel grays, a lighter back
    # wall at its centre, a painted floor wedge with
    # converging perspective lines.
    for y in range(3, 20):
        for x in range(10, 22):
            dx = x - 15.5
            dy = y - 14
            if y >= 14 and dx * dx + dy * dy > 30:
                continue  # outside the arch curve
            d = max(abs(dx) / 6.0, abs(y - 11) / 9.0)
            c = _lerp3((46, 48, 54), (104, 102, 98),
                       max(0.0, 1.0 - d) * 0.55)
            if 13 <= x <= 18 and 8 <= y <= 13:
                c = (148, 146, 140)  # tunnel back wall
            if y <= 6:  # painted floor wedge
                c = _lerp3((88, 84, 76), (128, 124, 114),
                           (6 - y) / 4.0)
                if abs(dx) < (6 - y) * 0.9 + 0.4:
                    c = (70, 66, 60)  # perspective seam
            b.set(x, y, 16, c)
    # Ripple sheen: faint light bands drifting across the
    # whole face, paint and wall alike.
    for y in range(0, 26):
        for x in range(3, 29):
            if _math.sin(y * 0.75 + x * 0.16) > 0.86:
                cur = b.cells.get((x, y, 16))
                if cur is not None:
                    b.set(x, y, 16, _shade3(cur, 1.13))
    for x in range(3, 29):  # contact shadow row at the foot
        b.set(x, 0, 16, _shade3(b.cells[(x, 0, 16)], 0.8))
    return b.build()


def build_alien_scar():
    # "A scarred lump of alien flesh: a low pile of
    # nondescript green organic tissue, its surface puckered
    # with injured orifices that twitch and belch strange
    # gases. Mottled, moist, visibly not dead."
    b = Builder(14)
    rng = _random.Random(7102)
    TONES = [(86, 122, 62), (102, 140, 70), (70, 104, 52),
             (118, 152, 84)]
    for z in range(4, 28):
        for x in range(4, 28):
            d = _math.hypot(x - 16, z - 16)
            if d > 12.5:
                continue
            h = 1 + round(4.5 * (1 - (d / 12.5) ** 2)
                          + _fbm(x, z, 7102) * 1.6)
            for y in range(0, h + 1):
                c = TONES[rng.randrange(len(TONES))]
                if y == h and rng.random() < 0.14:
                    c = (158, 196, 118)  # moist sheen
                b.set(x, y, z, c)
    # Puckered orifices: dark pits with a paler rim, one
    # belching a small wisp of pale gas (kept attached).
    for (ox, oz) in ((11, 12), (20, 11), (15, 20), (22, 19)):
        top = max(y for (x, y, z) in list(b.cells)
                  if x == ox and z == oz)
        for dx in (-1, 0, 1):
            for dz in (-1, 0, 1):
                for (x, y, z) in list(b.cells):
                    if x == ox + dx and z == oz + dz and y >= top - 1:
                        b.set(x, y, z, (140, 168, 96))
                b.set(ox + dx, top, oz + dz, (140, 168, 96))
        b.set(ox, top, oz, (26, 34, 18))
        b.set(ox, top - 1, oz, (26, 34, 18))
    top = max(y for (x, y, z) in b.cells if x == 15 and z == 20)
    b.set(15, top + 1, 20, (168, 188, 150))
    b.set(16, top + 2, 20, (178, 198, 162))
    return b.build()


def build_ball_mach():
    # "A ball launching machine: a dark-gray metal frame
    # holding a pair of motorized spinning wheels angled to
    # grip and fling a ball, with a feed chute above and a
    # motor housing below. Tripod-steady."
    # Reworked after the first inspection read as a dark
    # camera-like blob: the wheels are now large, proud of
    # the housing, with a white ball visibly gripped in the
    # nip between them; no guard hides them.
    b = Builder(32)
    FRAME = (74, 76, 82)
    FRAME_L = (106, 108, 114)
    TIRE = (22, 22, 24)
    HUB = (162, 164, 170)
    # Tripod legs splayed from the hub.
    _branch(b, 16, 10, 16, -0.66, -0.75, -0.5, 13, 2, FRAME)
    _branch(b, 16, 10, 16, 0.66, -0.75, -0.5, 13, 2, FRAME)
    _branch(b, 16, 10, 16, 0.0, -0.75, 0.8, 13, 2, FRAME)
    for (fx, fz) in ((7, 9), (25, 9), (16, 26)):
        b.box(fx - 1, 0, fz - 1, fx + 1, 1, fz + 1, FRAME)
    # Motor housing below, reaching forward under the wheels.
    b.box(12, 9, 11, 19, 15, 20, FRAME)
    b.box(12, 11, 20, 19, 12, 20, FRAME_L)   # vent band, front
    b.box(20, 10, 13, 21, 13, 16, FRAME_L)   # control box
    b.set(21, 12, 14, (196, 52, 44))         # its red button
    # Axle bar behind the wheels.
    b.box(5, 18, 19, 26, 18, 20, FRAME)
    # The pair of throwing wheels, proud at the front.
    for cx in (10, 22):
        for z in (20, 21):
            _disc_xy(b, cx, 18, z, 5.2, TIRE)
        _disc_xy(b, cx, 18, 21, 2.0, HUB)
    # A ball gripped in the nip between the wheels.
    _sphere(b, 16, 18, 21, 2.2,
            lambda x, y, z: (240, 240, 236))
    # Feed chute angling down from above-behind all the way
    # into the nip, carried on a post off the housing, with
    # another ball waiting in it.
    b.box(15, 15, 12, 16, 24, 13, FRAME)     # chute post
    _branch(b, 16, 29, 5, 0.0, -0.55, 0.85, 18, 2, FRAME_L)
    _sphere(b, 16, 27, 8, 2.2,
            lambda x, y, z: (240, 240, 236))
    return b.build()


def build_beanbag():
    # "A bean bag chair: a large, slumped cushion filled with
    # beads, its fabric shell sagging into a soft amorphous
    # mound with a deep depression where a sitter would sink
    # in. No frame, no legs."
    b = Builder(16)
    FAB = (156, 92, 74)
    FAB_L = (176, 110, 88)
    FAB_D = (128, 72, 56)
    SEAM = (104, 56, 44)
    rng = _random.Random(7104)
    for z in range(3, 29):
        for x in range(3, 29):
            d = _math.hypot(x - 16, z - 16)
            if d > 12.6:
                continue
            prof = 7.2 * _math.sqrt(max(0.0, 1 - (d / 12.6) ** 2))
            dep = 3.6 * _math.exp(-(d / 5.2) ** 2)  # sitter's hollow
            h = max(1, round(prof - dep + _fbm(x, z, 7104) * 0.9))
            for y in range(0, h + 1):
                c = FAB
                if y == h:
                    c = FAB_L if d > 4.5 else FAB_D
                if abs(d - 11.4) < 0.8 and y <= 3:
                    c = SEAM  # piping around the widest girth
                if rng.random() < 0.05:
                    c = FAB_D
                b.set(x, y, z, c)
    return b.build()


def build_bed_down():
    # "A bed with a down mattress: a sturdy wooden frame
    # holding a thick, plump mattress in a deep magenta
    # fabric, soft and overstuffed with down filling."
    b = Builder(26)
    WOOD = (122, 88, 54)
    WOOD_D = (94, 64, 38)
    MAG = (150, 40, 90)
    MAG_L = (170, 58, 108)
    MAG_D = (118, 28, 70)
    for (px, pz) in ((7, 6), (24, 6), (7, 27), (24, 27)):
        b.box(px, 0, pz, px + 1, 9, pz + 1, WOOD_D)
    b.box(7, 4, 6, 25, 6, 7, WOOD)        # headboard low rail
    b.box(7, 10, 6, 25, 23, 7, WOOD)      # headboard panel
    b.box(8, 21, 6, 24, 22, 7, WOOD_D)    # headboard cap line
    b.box(7, 4, 26, 25, 6, 28, WOOD)      # footboard
    b.box(7, 10, 27, 25, 14, 28, WOOD)
    b.box(7, 7, 8, 8, 8, 25, WOOD_D)      # side rails
    b.box(23, 7, 8, 24, 8, 25, WOOD_D)
    # Plump mattress: full slab + a bulged crown + tuft dots.
    b.box(8, 9, 8, 23, 13, 25, MAG)
    b.box(10, 14, 10, 21, 14, 23, MAG_L)
    for tx in (11, 15, 19):
        for tz in (12, 17, 22):
            b.set(tx, 14, tz, MAG_D)
            b.set(tx, 13, tz, MAG)
    return b.build()


def build_bunkbed_down():
    # "A bunk bed with down mattresses: a sturdy wooden frame
    # with two single bunks stacked, each holding a thick
    # down mattress in deep magenta fabric, a ladder at one
    # end, a safety rail on the upper bunk's open side."
    b = Builder(32)
    WOOD = (122, 88, 54)
    WOOD_D = (94, 64, 38)
    MAG = (150, 40, 90)
    MAG_L = (170, 58, 108)
    for (px, pz) in ((7, 6), (24, 6), (7, 27), (24, 27)):
        b.box(px, 0, pz, px + 1, 30, pz + 1, WOOD_D)
    b.box(7, 12, 6, 25, 13, 7, WOOD)      # head panels
    b.box(7, 28, 6, 25, 29, 7, WOOD)
    b.box(7, 12, 27, 25, 13, 28, WOOD)    # foot panels
    b.box(7, 28, 27, 25, 29, 28, WOOD)
    for fy in (8, 23):                    # bunk frames + slats
        b.box(7, fy, 8, 8, fy + 1, 25, WOOD_D)
        b.box(23, fy, 8, 24, fy + 1, 25, WOOD_D)
        for sz in range(9, 25, 3):
            b.box(9, fy, sz, 22, fy, sz + 1, WOOD_D)
    b.box(8, 10, 8, 23, 13, 25, MAG)      # lower mattress
    b.box(10, 14, 10, 21, 14, 23, MAG_L)
    b.box(8, 25, 8, 23, 28, 25, MAG)      # upper mattress
    b.box(10, 29, 10, 21, 29, 23, MAG_L)
    # Safety rail along the upper bunk's open (front) side,
    # with a gap at the ladder end.
    b.box(8, 30, 26, 17, 31, 27, WOOD)
    b.box(8, 29, 26, 8, 29, 27, WOOD_D)
    b.box(17, 29, 26, 17, 29, 27, WOOD_D)
    # Ladder at the front-right end: rails + rungs.
    b.box(20, 0, 28, 20, 24, 29, WOOD_D)
    b.box(23, 0, 28, 23, 24, 29, WOOD_D)
    for ry in (5, 11, 17, 23):
        b.box(20, ry, 28, 23, ry, 29, WOOD)
    return b.build()


def build_broken_boat():
    # "A broken section of an old boat, half-buried: 
    # sun-bleached white-painted wooden hull planking curved
    # in the shape of a boat's side, cracked and weathered,
    # ribs exposed where the hull is split."
    b = Builder(14)
    rng = _random.Random(7107)
    PLANK = (214, 208, 194)
    PLANK_D = (188, 180, 164)
    BARE = (168, 148, 118)
    RIB = (118, 94, 64)
    EARTH = (96, 78, 56)
    for z in range(4, 28):
        for y in range(0, 12):
            halfw = 3 + round(6.6 * ((y + 2) / 13.0) ** 0.8)
            for side in (-1, 1):
                x = 16 + side * halfw
                # the split: a jagged breach on the +x side
                if side > 0 and 17 <= z <= 21 and y >= 7:
                    if (y + z) % 3:
                        continue
                c = PLANK if (y // 2 + z) % 3 else PLANK_D
                if rng.random() < 0.16:
                    c = BARE
                if y <= 1:
                    c = EARTH  # buried, earth-stained
                b.set(x, y, z, c)
                if y <= 3:  # hull bottom curving under
                    b.set(16 + side * (halfw - 1), y, z,
                          _shade3(c, 0.92))
        if y == 0:
            pass
        for x in range(13, 20):  # bottom boards
            b.set(x, 0, z, EARTH if rng.random() < 0.5 else PLANK_D)
        # exposed ribs inside at three stations
        if z in (9, 15, 22):
            for y in range(1, 11):
                halfw = 3 + round(6.6 * ((y + 2) / 13.0) ** 0.8)
                b.set(16 - halfw + 1, y, z, RIB)
                b.set(16 + halfw - 1, y, z, RIB)
            for x in range(13, 20):
                b.set(x, 1, z, RIB)
    for z in range(4, 28):  # gunwale rail, weathered dark
        for side in (-1, 1):
            x = 16 + side * 10
            if side > 0 and 17 <= z <= 21:
                continue
            b.set(x, 12, z, RIB)
    return b.build()


def build_butter_churn():
    # "A pedal-driven butter churn: a tall cylindrical metal
    # tube in pale cyan-tinted steel, sealed at the top with
    # a built-in mixer shaft, and a pedal mechanism at its
    # base like a bicycle drive. A small crank and dasher
    # assembly complete the dairy-work look."
    b = Builder(30)
    STEEL = (168, 208, 214)
    STEEL_D = (128, 172, 180)
    IRON = (70, 72, 76)
    b.cyl_y(16, 16, 7, 0, 1, IRON)          # stand ring
    b.cyl_y(16, 16, 6, 2, 21, STEEL)        # the churn tube
    for y in (6, 12, 18):                   # seam bands
        b.cyl_y(16, 16, 6, y, y, STEEL_D)
    b.cyl_y(16, 16, 6, 22, 22, STEEL_D)     # sealed lid
    b.cyl_y(16, 16, 2, 23, 26, STEEL_D)     # mixer shaft housing
    # Top crank: horizontal bar + drop handle.
    b.box(16, 27, 15, 24, 27, 16, IRON)
    b.box(23, 24, 15, 24, 27, 16, IRON)
    b.box(22, 24, 15, 24, 24, 16, STEEL_D)
    # Bicycle drive at the base: chainring disc on the right
    # side, two pedal arms, a treadle bar at the front.
    _disc_zy(b, 16, 6, 23, 3.4, IRON)
    b.box(23, 6, 16, 25, 6, 16, IRON)
    b.box(23, 2, 15, 23, 3, 17, IRON)       # pedal arm down
    b.box(22, 1, 13, 24, 2, 19, STEEL_D)    # pedal pad
    b.box(23, 10, 15, 23, 11, 17, IRON)     # pedal arm up
    b.box(12, 1, 24, 19, 2, 26, IRON)       # front treadle bar
    b.box(15, 2, 21, 16, 3, 24, IRON)       # treadle link
    return b.build()


def build_chest_minifreezer():
    # "A chest minifreezer: a compact blue chest freezer with
    # a top-opening hinged lid, slightly rounded corners, and
    # a small compressor grille at the base."
    b = Builder(20)
    BLUE = (70, 110, 180)
    BLUE_L = (96, 134, 196)
    BLUE_D = (52, 86, 148)
    DARK = (28, 32, 38)
    b.box(6, 0, 8, 25, 1, 23, BLUE_D)       # plinth
    b.box(6, 2, 8, 25, 15, 23, BLUE)
    for (cx, cz) in ((6, 8), (25, 8), (6, 23), (25, 23)):
        for y in range(2, 16):              # rounded corners
            b.set(cx, y, cz, BLUE_L)
    b.box(5, 16, 7, 26, 17, 24, BLUE_L)     # top lid
    b.box(5, 17, 7, 26, 17, 9, BLUE_D)      # hinge strip
    b.box(13, 16, 24, 18, 17, 25, DARK)     # lid handle
    for gx in range(9, 15):                 # compressor grille
        for gy in (2, 4):
            b.set(gx, gy, 23, DARK)
    b.box(9, 1, 23, 14, 1, 23, DARK)
    return b.build()


def build_minifreezer():
    # "An upright minifreezer: a small blue upright freezer
    # with a front-opening door, a recessed handle, and a
    # compressor grille at the base."
    b = Builder(24)
    BLUE = (66, 104, 176)
    BLUE_L = (88, 126, 192)
    DARK = (30, 34, 40)
    b.box(9, 0, 10, 22, 21, 21, BLUE)
    b.box(9, 22, 10, 22, 22, 22, BLUE_L)    # top cap
    b.box(9, 3, 22, 22, 21, 22, BLUE_L)     # front door slab
    b.box(9, 3, 22, 22, 3, 22, BLUE)        # door foot seam
    b.box(20, 10, 23, 21, 16, 23, DARK)     # recessed handle
    for gx in range(11, 17):                # base grille
        for gy in (0, 2):
            b.set(gx, gy, 22, DARK)
    b.box(11, 1, 22, 16, 1, 22, DARK)
    return b.build()


def build_empty_spike():
    # "An empty otherworldly spike: a tall, slender spike of
    # strange black material rising from the ground, its
    # surface refracting light in odd ways so its edges seem
    # to bend. Nothing rests on it now."
    b = Builder(46)
    BLACK = (16, 16, 22)
    SHEEN = (74, 62, 116)
    SHEEN2 = (44, 66, 96)
    rng = _random.Random(7110)
    b.cyl_y(16, 16, 5, 0, 1, (38, 32, 26))  # disturbed earth collar
    b.cyl_y(16, 16, 3, 1, 2, (24, 22, 26))
    for y in range(2, 44):
        t = (y - 2) / 42.0
        r = 2.3 * (1 - t) + 0.25
        cx = 16 + round(1.6 * _math.sin(t * 2.4))  # the bend
        cz = 16 + round(1.2 * _math.sin(t * 1.7 + 1.0))
        ri = int(r) + 1
        for dz in range(-ri, ri + 1):
            for dx in range(-ri, ri + 1):
                if dx * dx + dz * dz <= r * r:
                    c = BLACK
                    edge = dx * dx + dz * dz > (r - 0.9) ** 2
                    if edge and rng.random() < 0.3:
                        c = SHEEN if rng.random() < 0.6 else SHEEN2
                    b.set(cx + dx, y, cz + dz, c)
    return b.build()


def build_exodii_locator_antenna():
    # "A locator antenna: a tall, straight metal pole fixed
    # solidly to the roof, light gray and utilitarian, rising
    # well above head height. Near its base is a small set of
    # empty sockets; the antenna itself looks inactive."
    b = Builder(50)
    STEEL = (176, 180, 186)
    STEEL_D = (120, 124, 130)
    DARK = (34, 36, 40)
    b.box(11, 0, 11, 20, 1, 20, STEEL_D)    # roof mounting plate
    for (bx, bz) in ((12, 12), (19, 12), (12, 19), (19, 19)):
        b.set(bx, 2, bz, DARK)              # bolt heads
    b.box(13, 2, 13, 18, 4, 18, STEEL)      # base block
    b.box(13, 2, 19, 18, 4, 19, STEEL_D)    # socket plate, front
    for sx in (14, 16, 18 - 1):
        b.set(sx, 3, 19, DARK)              # empty sockets
    b.set(15, 3, 19, DARK)
    b.box(15, 5, 15, 16, 46, 16, STEEL)     # the pole
    for y in (15, 25, 35):                  # segment bands
        b.box(15, y, 15, 16, y, 16, STEEL_D)
    b.box(14, 47, 14, 17, 47, 17, STEEL_D)  # tip cap
    b.set(15, 48, 15, STEEL)
    b.set(16, 48, 16, STEEL)
    return b.build()


def build_exodii_portal_enclosure():
    # "A portal enclosure: a heavy metal ring standing
    # upright, thick light-gray steel with dozens of wires
    # and cables plugged around its circumference. The inner
    # rim is charred with strange residue; scorch marks
    # darken the metal."
    b = Builder(38)
    STEEL = (168, 172, 178)
    STEEL_D = (118, 122, 128)
    CHAR = (38, 34, 32)
    DARK = (30, 30, 34)
    rng = _random.Random(7112)
    b.box(6, 0, 12, 26, 1, 20, STEEL_D)     # ground plate
    b.box(8, 2, 13, 12, 6, 19, STEEL_D)     # feet / struts
    b.box(20, 2, 13, 24, 6, 19, STEEL_D)
    CX, CY, R = 16, 19, 11.0
    for y in range(5, 34):
        for x in range(2, 31):
            rr = _math.hypot(x - CX, y - CY)
            if abs(rr - R) > 2.6:
                continue
            for z in range(14, 19):
                c = STEEL
                if rr < R - 1.4:
                    c = CHAR                # charred inner rim
                elif rng.random() < 0.12:
                    c = STEEL_D
                if z == 18 and _fbm(x, y, 7112) > 0.78:
                    c = CHAR                # scorch marks, front
                b.set(x, y, z, c)
    # Cables plugged around the circumference, drooping to
    # the ground plate.
    for i, ang in enumerate((0.5, 1.35, 2.2, 3.6, 4.45, 5.3)):
        px = CX + round(13.2 * _math.cos(ang))
        py = CY + round(13.2 * _math.sin(ang))
        cc = DARK if i % 3 else (110, 52, 44)
        b.box(px - 1, py - 1, 15, px, py, 17, cc)
        tx = max(8, min(24, px + (4 if px < CX else -4)))
        _branch(b, px, py, 16, (tx - px) / 9.0, -1.0, 0.0, 9, 1, cc)
    return b.build()


def build_firefly_terrarium():
    # "A firefly terrarium: a large glass vivarium box with a
    # framed lid, filled with soil and strange unrecognizable
    # plants in pale green, and inside it one giant mutant
    # firefly, its abdomen a glowing lantern among the
    # leaves. The glass is clear with slight condensation."
    b = Builder(20)
    FRAME = (88, 76, 56)
    GLASS = (186, 214, 216)
    GLASS_L = (216, 238, 238)
    SOIL = (52, 40, 28)
    LEAF = (148, 196, 128)
    LEAF_D = (108, 158, 96)
    rng = _random.Random(7113)
    b.box(5, 0, 7, 26, 2, 24, FRAME)        # tray
    b.box(6, 3, 8, 25, 5, 23, SOIL)         # soil bed
    for (px, pz) in ((5, 7), (25, 7), (5, 23), (25, 23)):
        b.box(px, 3, pz, px + 1, 17, pz + 1, FRAME)  # corner posts
    for z in range(8, 24):                  # glass walls
        for y in range(3, 17):
            for x in (5, 26):
                b.set(x, y, z, GLASS_L if rng.random() < 0.1
                      else GLASS)
    for x in range(6, 26):
        for y in range(3, 17):
            for z in (7, 24):
                b.set(x, y, z, GLASS_L if rng.random() < 0.1
                      else GLASS)
    # Lid: a rim (NOT a solid slab — the first rework's mesh
    # was buried inside a filled lid box) with a mesh grid,
    # so the glowing firefly shows through from above.
    b.box(5, 17, 7, 26, 18, 8, FRAME)       # rim edges
    b.box(5, 17, 23, 26, 18, 24, FRAME)
    b.box(5, 17, 7, 6, 18, 24, FRAME)
    b.box(25, 17, 7, 26, 18, 24, FRAME)
    for gx in (10, 14, 18, 22):
        b.box(gx, 18, 9, gx, 18, 22, FRAME)  # mesh bars
    for gz in (12, 16, 20):
        b.box(7, 18, gz, 24, 18, gz, FRAME)
    # Strange pale plants: stems + jittered blobs.
    for (lx, lz, s) in ((11, 12, 7114), (20, 18, 7115), (13, 19, 7116)):
        _col(b, lx, lz, 6, 8, 1, LEAF_D)
        _fblob(b, lx, 10, lz, 3, 2, 3, [LEAF, LEAF_D], s)
    # The firefly, perched high on the middle plant: dark
    # body, a glowing lantern abdomen.
    b.box(18, 12, 14, 21, 13, 16, (36, 32, 26))
    _sphere(b, 16, 12, 15, 2.2, lambda x, y, z: (216, 238, 130))
    b.set(17, 13, 15, (240, 250, 170))
    b.set(22, 13, 15, (20, 18, 16))         # head
    return b.build()


def build_fog_breather():
    # "A cloud of fog: a soft, misty volume of pink-tinted
    # water vapor hanging in the air as a loose, amorphous
    # cloud. No hard edges — a translucent pinkish haze."
    # INTERPRETATION: a voxel model cannot be translucent;
    # the cloud is built as a sparse grown mass (solid core,
    # ragged shell) in pale pink tones, floating clear of
    # the ground so it reads as a hanging presence.
    b = Builder(30)
    TONES = [(226, 168, 182), (236, 188, 198), (216, 150, 168),
             (242, 204, 212)]
    _grow_blob(b, 16, 16, 16, 10, 5, 9, TONES, 7117, density=0.5)
    _grow_blob(b, 11, 12, 12, 5, 3, 5, TONES, 7118, density=0.45)
    _grow_blob(b, 22, 13, 20, 5, 3, 5, TONES, 7119, density=0.45)
    return b.build()


def build_gazing_ball():
    # "A gazing ball: a perfectly spherical mirrored glass
    # globe in white-silver, mounted on a short cement
    # pedestal. The polished surface warps reflections."
    b = Builder(26)
    CONC = (148, 148, 146)
    CONC_D = (118, 118, 116)
    b.cyl_y(16, 16, 4, 0, 5, CONC)
    b.cyl_y(16, 16, 5, 0, 0, CONC_D)
    b.cyl_y(16, 16, 3, 6, 7, CONC_D)        # the cup
    b.cyl_y(16, 16, 2, 8, 8, CONC_D)        # neck into the globe

    def globe(x, y, z):
        n = _fbm(x + z, y, 7120)
        if n > 0.72:
            return (118, 124, 132)          # warped dark smudge
        if (x + 2 * y + z) % 9 < 1:
            return (238, 242, 244)          # bright warp band
        if y < 11:
            return (178, 184, 188)
        return (208, 212, 216)
    _sphere(b, 16, 15, 16, 7.4, globe)
    return b.build()


def build_glowingbulb():
    # "A small illuminating plant: a little plant growing
    # among roots, bearing a green, onion-like bulb that
    # glows with a soft light of its own."
    b = Builder(16)
    ROOT = (96, 72, 48)
    SOIL = (48, 38, 26)
    LEAF = (84, 140, 66)
    b.cyl_y(16, 16, 7, 0, 0, SOIL)
    _branch(b, 10, 1, 10, 0.8, 0.12, 0.55, 8, 1, ROOT)   # roots
    _branch(b, 22, 1, 12, -0.7, 0.12, 0.6, 8, 1, ROOT)
    _branch(b, 12, 1, 22, 0.6, 0.12, -0.7, 8, 1, ROOT)
    for (dx, dz) in ((0.9, 0.3), (-0.8, 0.5), (0.2, -0.9),
                     (-0.4, -0.8)):
        _leaf_paddle(b, 16, 2, 16, dx, dz, 5, 1, LEAF)
    _col(b, 16, 16, 1, 7, 1, (96, 128, 62))              # stem

    def bulb(x, y, z):
        if y >= 12:
            return (206, 246, 164)          # brightest crown
        if x == 16 and z == 16:
            return (188, 238, 142)
        return (150, 220, 108)
    _sphere(b, 16, 10, 16, 3.2, bulb)                    # the bulb
    b.set(16, 14, 16, (120, 180, 84))                    # sprout tip
    return b.build()


def build_grave_monument():
    # "A grave obelisk monument: a tall carved stone obelisk
    # in black-and-white stone, tapering to a point, on a
    # stepped base with an engraved plaque on its front."
    b = Builder(34)
    BLACK = (36, 36, 40)
    BLACK_L = (58, 58, 64)
    WHITE = (216, 214, 208)
    WHITE_D = (188, 186, 178)
    rng = _random.Random(7122)
    b.box(6, 0, 6, 26, 0, 26, BLACK)        # steps
    b.box(8, 1, 8, 24, 1, 24, BLACK_L)
    b.box(11, 2, 11, 21, 9, 21, BLACK)      # pedestal
    for px in range(14, 19):                # engraved plaque
        for py in range(4, 8):
            c = (198, 198, 202)
            if (px + py) % 3 == 0 and 5 <= py <= 6:
                c = BLACK                   # engraving strokes
            b.set(px, py, 21, c)
    for y in range(10, 28):                 # tapering shaft
        s = round(3.4 - (y - 10) * 2.0 / 17)
        for z in range(16 - s, 16 + s):
            for x in range(16 - s, 16 + s):
                c = WHITE if rng.random() > 0.1 else WHITE_D
                b.set(x, y, z, c)
    for i, s in enumerate((2, 1)):          # pyramidion cap
        y = 28 + i
        for z in range(16 - s, 16 + s):
            for x in range(16 - s, 16 + s):
                b.set(x, y, z, BLACK)
    b.set(16, 30, 16, BLACK)
    b.set(15, 30, 16, BLACK)
    b.set(16, 30, 15, BLACK)
    return b.build()


def build_hobo_stove():
    # "A hobo stove: a small improvised wood stove made from
    # a red-painted metal can, with air holes punched around
    # its sides and an opening for feeding splintered wood.
    # Soot-blackened around the holes."
    b = Builder(16)
    RED = (168, 52, 40)
    RED_D = (138, 40, 30)
    SOOT = (30, 24, 20)
    CHAR = (26, 24, 22)
    EMBER = (232, 122, 42)
    rng = _random.Random(7123)
    for y in range(0, 13):
        r = 6.0 + y * 0.13
        ri = int(r) + 1
        for dz in range(-ri, ri + 1):
            for dx in range(-ri, ri + 1):
                d2 = dx * dx + dz * dz
                if d2 <= r * r:
                    c = RED if rng.random() > 0.12 else RED_D
                    if y >= 11:
                        c = SOOT if rng.random() > 0.3 else RED_D
                    if y == 12:             # charcoal bed on top
                        c = CHAR if d2 > 9 else (44, 38, 32)
                    b.set(16 + dx, y, 16 + dz, c)
    for ang in range(0, 360, 36):           # punched air holes
        a = _math.radians(ang)
        hx = 16 + round(6.9 * _math.cos(a))
        hz = 16 + round(6.9 * _math.sin(a))
        for hy in (4, 8):
            b.set(hx, hy, hz, SOOT)
            b.set(hx, hy + 1, hz, _shade3(RED_D, 0.7))
    for fx in (14, 15, 16, 17):             # feed opening, front
        for fy in (2, 3, 4, 5):
            b.set(fx, fy, 22, CHAR)
            b.set(fx, fy, 23, CHAR)
    for (ex, ez) in ((13, 13), (19, 17), (15, 20)):
        b.set(ex, 12, ez, EMBER)            # embers in the bed
    return b.build()


def build_makeshift_brazier():
    # "A makeshift brazier: a red metal bucket punched with
    # holes around its sides to hold a small fire safely,
    # its rim blackened with soot. Small and squat."
    b = Builder(14)
    RED = (172, 44, 36)
    RED_D = (140, 34, 28)
    SOOT = (32, 26, 22)
    CHAR = (28, 25, 22)
    EMBER = (236, 128, 44)
    rng = _random.Random(7124)
    for y in range(0, 11):
        r = 6.4 + y * 0.17
        ri = int(r) + 1
        for dz in range(-ri, ri + 1):
            for dx in range(-ri, ri + 1):
                d2 = dx * dx + dz * dz
                if d2 <= r * r:
                    c = RED if rng.random() > 0.12 else RED_D
                    if y == 10:
                        c = SOOT if d2 > 16 else CHAR
                    b.set(16 + dx, y, 16 + dz, c)
    for ang in range(0, 360, 30):           # punched holes
        a = _math.radians(ang)
        for hy in (3, 6):
            hx = 16 + round((6.4 + hy * 0.17) * _math.cos(a))
            hz = 16 + round((6.4 + hy * 0.17) * _math.sin(a))
            b.set(hx, hy, hz, SOOT)
    for sx in (7, 24):                      # handle stubs
        b.box(sx, 8, 15, sx, 9, 17, RED_D)
    for (ex, ez) in ((14, 15), (18, 18), (16, 13)):
        b.set(ex, 10, ez, EMBER)
    return b.build()


def _impaled_crystal(b, seed):
    """A jagged glowing red crystal erupting from the
    ground: a tapered main shard with smaller side shards,
    bright core, darker edges, glow cracks in the earth."""
    CORE = (255, 128, 122)
    MID = (228, 66, 86)
    EDGE = (158, 36, 60)
    rng = _random.Random(seed)
    b.cyl_y(16, 16, 8, 0, 0, (44, 36, 30))  # cracked earth
    for _ in range(7):
        gx, gz = 16 + rng.randrange(-6, 7), 16 + rng.randrange(-6, 7)
        b.set(gx, 0, gz, (198, 58, 58))
    for y in range(0, 28):
        t = y / 28.0
        r = 2.5 * (1 - t) + 0.2
        cz = 16 + round(t * 2)
        ri = int(r) + 1
        for dz in range(-ri, ri + 1):
            for dx in range(-ri, ri + 1):
                d2 = dx * dx + dz * dz
                if d2 <= r * r:
                    c = CORE if d2 <= 1 else (MID if d2 <= r * r - 1
                                              else EDGE)
                    b.set(16 + dx, y, cz + dz, c)
    for (sx, sz, sh, lean) in ((11, 13, 9, -0.3), (21, 14, 7, 0.3),
                               (14, 21, 6, 0.0)):
        for y in range(0, sh):
            r = 1.6 * (1 - y / sh) + 0.2
            cxp = sx + round(lean * y)
            ri = int(r) + 1
            for dz in range(-ri, ri + 1):
                for dx in range(-ri, ri + 1):
                    if dx * dx + dz * dz <= r * r:
                        b.set(cxp + dx, y, sz + dz,
                              MID if dx == 0 and dz == 0 else EDGE)


def _impaled_body(b, armor, armor_d, cloth, visor, bulk, seed):
    """A dead armoured figure hanging slumped on the
    crystal: torso leaning forward, head bowed, arms hanging
    limp, legs dangling bent. Built around the crystal at
    (16, 16); the crystal is drawn after and pierces the
    torso. Plain, no gore — the crystal does the telling."""
    x0, x1 = 16 - bulk, 15 + bulk
    for y in range(16, 23):                 # torso, slumping fwd
        cz = 16 + (20 - y) // 2 if y < 20 else 16
        for z in range(cz - 2, cz + 3):
            for x in range(x0, x1 + 1):
                c = armor if z >= cz + 1 else armor_d
                if x in (x0, x1):
                    c = cloth
                b.set(x, y, z, c)
    b.box(x0 - 1, 21, 15, x0 - 1, 22, 17, armor)   # shoulders
    b.box(x1 + 1, 21, 15, x1 + 1, 22, 17, armor)
    # Bowed helmeted head, forward and down.
    b.box(14, 22, 19, 17, 24, 22, armor_d)
    b.box(14, 22, 22, 17, 23, 22, visor)           # visor, front
    b.box(15, 25, 19, 16, 25, 21, armor)           # helmet crown
    # Arms hanging limp from the shoulders.
    _branch(b, x0 - 1, 21, 17, -0.25, -1.0, 0.3, 7, 1, cloth)
    _branch(b, x1 + 1, 21, 17, 0.25, -1.0, 0.3, 7, 1, cloth)
    b.set(x0 - 3, 14, 19, armor_d)                 # hands
    b.set(x1 + 3, 14, 19, armor_d)
    # Pelvis + dangling bent legs.
    b.box(x0, 14, 14, x1, 15, 18, cloth)
    _branch(b, x0 + 1, 14, 16, 0.0, -1.0, 0.42, 4, 2, armor_d)
    _branch(b, x1 - 1, 14, 16, 0.0, -1.0, 0.42, 4, 2, armor_d)
    _branch(b, x0 + 1, 10, 18, 0.0, -1.0, -0.3, 4, 1, cloth)
    _branch(b, x1 - 1, 10, 18, 0.0, -1.0, -0.3, 4, 1, cloth)
    b.box(x0, 6, 16, x0 + 2, 7, 18, (30, 30, 32))  # boots
    b.box(x1 - 2, 6, 16, x1, 7, 18, (30, 30, 32))


def build_impaled_officer():
    # "An impaled officer: a dead body in high-tech armor
    # hanging suspended in the air, impaled on a strange
    # glowing crystal that has seeped up out of the ground
    # through its torso. The armored form looks twisted and
    # refracted by the crystal's red-tinted light."
    b = Builder(30)
    _impaled_body(b, (224, 227, 231), (148, 152, 160),
                  (52, 54, 60), (24, 34, 40), 3, 7125)
    _impaled_crystal(b, 7125)
    return b.build()


def build_impaled_soldier():
    # "An impaled mercenary: a dead body in military armor
    # hanging suspended in the air, impaled on a strange
    # glowing crystal erupting from the ground through its
    # body. The brown-toned armored form is twisted."
    b = Builder(30)
    _impaled_body(b, (112, 98, 70), (84, 72, 50),
                  (58, 56, 44), (22, 26, 24), 4, 7126)
    _impaled_crystal(b, 7126)
    return b.build()


def build_indoor_flagpole():
    # "An indoor flagpole: a 2.5-meter tall light-gray metal
    # pole on a heavy weighted floor stand, with a finial at
    # the top and cleats for a halyard. No flag is hoisted;
    # the stand is a broad, stable disc base."
    b = Builder(48)
    POLE = (178, 182, 186)
    POLE_D = (128, 132, 136)
    BASE = (66, 68, 72)
    GOLD = (198, 164, 84)
    b.cyl_y(16, 16, 8, 0, 1, BASE)          # weighted disc base
    b.cyl_y(16, 16, 5, 2, 2, BASE)
    b.box(15, 3, 15, 16, 42, 16, POLE)      # the pole
    for y in (16, 29):                      # segment bands
        b.box(15, y, 15, 16, y, 16, POLE_D)
    for y in range(12, 42):                 # halyard down one side
        b.set(17, y, 16, (212, 212, 206))
    b.box(17, 10, 15, 17, 11, 16, POLE_D)   # cleat block
    b.box(18, 10, 16, 18, 11, 16, POLE_D)   # cleat horn
    _disc_xy(b, 15, 44, 16, 1.6, GOLD)      # finial ball
    _disc_xy(b, 15, 45, 16, 1.1, GOLD)
    b.set(15, 46, 16, GOLD)
    b.set(16, 44, 15, GOLD)
    b.set(16, 44, 17, GOLD)
    return b.build()


def build_lighthouse_light():
    # "A modern lighthouse light: a very high-power LED
    # light source in a light-gray housing, with banks of
    # finned aluminum heatsinks around the lamp array and a
    # thick lens at the front. Industrial and heavy."
    b = Builder(22)
    HOUSE = (172, 176, 180)
    HOUSE_D = (128, 132, 136)
    FIN = (150, 154, 158)
    DARK = (38, 40, 44)
    b.box(7, 0, 9, 24, 3, 22, DARK)         # heavy base
    b.box(8, 4, 10, 23, 19, 21, HOUSE)      # housing
    for fz in (11, 14, 17, 20):             # heatsink fins, sides
        b.box(6, 6, fz, 7, 18, fz, FIN)
        b.box(24, 6, fz, 25, 18, fz, FIN)
    for fx in (11, 15, 19):                 # heatsink fins, top
        b.box(fx, 20, 11, fx, 21, 20, FIN)
    _disc_xy(b, 16, 12, 22, 6.2, DARK)      # lens gasket ring
    _disc_xy(b, 16, 12, 22, 5.2, (226, 240, 244))
    _disc_xy(b, 16, 12, 23, 5.2, (232, 244, 248))  # thick lens
    _disc_xy(b, 16, 12, 23, 3.0, (248, 253, 255))  # lens core
    for (bx, by) in ((9, 5), (22, 5), (9, 18), (22, 18)):
        b.set(bx, by, 22, DARK)             # face bolts
    b.box(10, 5, 10, 13, 7, 10, HOUSE_D)    # rear service panel
    return b.build()


def build_m224_mortar():
    # "A deployed M224 60mm mortar: a smooth dark-gray
    # barrel tube angled skyward, mounted on a bipod with a
    # round baseplate dug into the ground, with a sight unit
    # and firing tables clipped tightly to the weapon."
    b = Builder(24)
    # Reworked after the first inspection read as a dark
    # tangle: lighter steel, a wider splayed bipod with clear
    # feet, and the firing table clipped to the baseplate.
    STEEL = (94, 96, 102)
    STEEL_D = (52, 54, 60)
    STEEL_L = (130, 132, 138)
    b.cyl_y(16, 17, 7, 0, 0, STEEL_D)       # round baseplate
    b.cyl_y(16, 17, 7, 1, 1, STEEL)         # its rim
    b.cyl_y(16, 17, 5, 1, 1, STEEL_D)
    b.cyl_y(16, 17, 2, 2, 3, STEEL)         # baseplate socket
    # Barrel: from the socket up and toward the front.
    _branch(b, 16, 3, 17, 0.0, 1.0, 0.42, 18, 4, STEEL)
    _branch(b, 16, 20, 24, 0.0, 1.0, 0.42, 2, 6, STEEL_D)  # muzzle rim
    b.set(16, 22, 25, (28, 28, 32))         # dark muzzle bore
    # Bipod legs splaying wide and forward from the collar.
    b.box(14, 10, 19, 18, 12, 21, STEEL_D)  # bipod collar
    _branch(b, 16, 11, 20, -0.62, -0.85, 0.5, 13, 1, STEEL_L)
    _branch(b, 16, 11, 20, 0.62, -0.85, 0.5, 13, 1, STEEL_L)
    b.box(6, 0, 25, 9, 1, 28, STEEL_D)      # feet
    b.box(23, 0, 25, 26, 1, 28, STEEL_D)
    # Sight unit on the barrel's left.
    b.box(12, 13, 20, 13, 15, 22, STEEL_D)
    b.set(12, 15, 21, (190, 220, 200))
    # Firing tables clipped to the baseplate's edge.
    b.box(22, 0, 20, 22, 2, 20, STEEL_D)    # stand post
    b.box(19, 2, 18, 20, 2, 19, STEEL_D)    # clip to the plate
    b.box(20, 3, 18, 25, 3, 22, (216, 208, 182))
    for tx in (21, 23):
        b.set(tx, 3, 20, STEEL_D)
    return b.build()


def build_metal_detector():
    # "A walk-through metal detector: an airport-style
    # security arch in pale blue-gray, two upright panels
    # joined by a top crossbar, with a small status panel on
    # one side. This one is dark and no longer functioning."
    b = Builder(32)
    PANEL = (168, 182, 192)
    PANEL_D = (128, 144, 156)
    DARK = (40, 44, 48)
    b.box(2, 0, 12, 7, 1, 19, PANEL_D)      # feet
    b.box(24, 0, 12, 29, 1, 19, PANEL_D)
    b.box(3, 2, 13, 6, 29, 18, PANEL)       # upright panels
    b.box(25, 2, 13, 28, 29, 18, PANEL)
    b.box(4, 2, 13, 4, 29, 18, PANEL_D)     # inner sensor strips
    b.box(27, 2, 13, 27, 29, 18, PANEL_D)
    b.box(3, 28, 13, 28, 31, 18, PANEL)     # top crossbar
    b.box(3, 28, 15, 28, 28, 16, PANEL_D)   # crossbar sensor strip
    b.box(24, 14, 14, 24, 20, 17, DARK)     # status panel (dead)
    b.set(24, 18, 15, (110, 42, 38))        # one dull red dot
    b.set(24, 16, 15, (70, 74, 78))
    return b.build()


def build_midden():
    # "A composting midden: a hole dug into the roots,
    # ringed by a low rim of dug earth and root matter, the
    # dark pit in the middle filled with composting waste."
    b = Builder(8)
    rng = _random.Random(7131)
    EARTH = (104, 82, 56)
    EARTH_D = (82, 62, 42)
    ROOT = (88, 66, 40)
    COMPOST = (44, 36, 26)
    COMPOST_L = (66, 54, 36)
    for z in range(2, 30):
        for x in range(2, 30):
            d = _math.hypot(x - 16, z - 16)
            if d > 14:
                continue
            if d < 8:                       # the pit
                h = 0
            else:                           # dug-earth rim
                h = round(2.4 * _math.exp(-((d - 11.6) / 2.6) ** 2)
                          + _fbm(x, z, 7131) * 0.8)
            for y in range(0, h + 1):
                c = EARTH if rng.random() > 0.2 else EARTH_D
                if y == h:
                    if d < 8:
                        c = COMPOST if rng.random() > 0.25 \
                            else COMPOST_L
                    elif rng.random() < 0.2:
                        c = ROOT
                b.set(x, y, z, c)
    for (lx, lz) in ((11, 10), (21, 13), (13, 22), (20, 21)):
        b.box(lx, 1, lz, lx + 1, 1, lz + 1,
              COMPOST_L)                    # compost lumps in the pit
    return b.build()


def build_roulette_table():
    # "A roulette table: a huge casino table with a green
    # felt top printed with the betting grid in white and
    # red/black markings, a polished wooden rim, and at one
    # end the roulette wheel — a spinning bowl with numbered
    # red and black pockets around its rim."
    b = Builder(18)
    WOOD = (116, 74, 44)
    WOOD_L = (142, 94, 56)
    FELT = (30, 102, 54)
    LINE = (222, 226, 212)
    RED = (152, 36, 36)
    BLK = (26, 26, 30)
    b.box(6, 0, 11, 9, 11, 20, WOOD)        # panel legs
    b.box(22, 0, 11, 25, 11, 20, WOOD)
    b.box(5, 9, 10, 26, 11, 21, WOOD)       # apron
    # Tabletop: wooden rim around a felt inset (rounded
    # rectangle footprint).
    for z in range(7, 25):
        for x in range(3, 29):
            if (x in (3, 28) and z in (7, 24)) or \
               (x in (3, 4, 27, 28) and z in (7, 8, 23, 24)):
                continue                    # rounded corners
            b.set(x, 12, z, WOOD)
            b.set(x, 13, z, WOOD_L)
    for z in range(9, 23):
        for x in range(5, 27):
            b.set(x, 13, z, FELT)
    # Betting grid on the felt, left two-thirds.
    for gz in (12, 16, 20):
        for gx in range(7, 20):
            b.set(gx, 13, gz, LINE)
    for gx in (10, 14, 18):
        for gz in range(10, 22):
            b.set(gx, 13, gz, LINE)
    cells = [(8, 10), (12, 10), (16, 10), (8, 14), (12, 14),
             (16, 14), (8, 18), (12, 18), (16, 18)]
    for i, (cx, cz) in enumerate(cells):
        cc = RED if i % 2 == 0 else BLK
        b.set(cx, 13, cz, cc)
        b.set(cx + 1, 13, cz, cc)
        b.set(cx, 13, cz + 1, cc)
    b.set(6, 13, 15, (24, 92, 44))          # the green zero
    # The wheel: bowl at the right end, red/black pockets
    # around the rim, brass spindle.
    for dz in range(-5, 6):
        for dx in range(-5, 6):
            d2 = dx * dx + dz * dz
            if d2 <= 25:
                b.set(23 + dx, 13, 15 + dz, WOOD)
            if d2 <= 16:
                b.set(23 + dx, 14, 15 + dz, WOOD_L)
    for i in range(16):
        a = i * _math.pi / 8
        px = 23 + round(3.4 * _math.cos(a))
        pz = 15 + round(3.4 * _math.sin(a))
        b.set(px, 14, pz, RED if i % 2 == 0 else BLK)
    b.cyl_y(23, 15, 1, 14, 16, (176, 148, 84))
    b.set(20, 14, 12, (240, 240, 238))      # the ball, at rest
    return b.build()


def build_screw_press():
    # "A large screw press: a heavy frame in pale red-painted
    # iron holding a massive vertical screw with a long
    # horizontal handle bar, above a pressing plate and a
    # stack of wetted bags for fruit or seed paste."
    b = Builder(32)
    IRON = (178, 84, 74)
    IRON_D = (146, 62, 54)
    STEEL = (70, 72, 78)
    STEEL_L = (102, 104, 110)
    STEEL_D = (48, 50, 54)
    b.box(8, 0, 13, 23, 2, 18, IRON_D)      # base beam
    b.box(8, 3, 14, 10, 28, 17, IRON)       # posts
    b.box(21, 3, 14, 23, 28, 17, IRON)
    b.box(8, 27, 14, 23, 29, 17, IRON)      # top crossbeam
    for (rx, ry) in ((9, 5), (22, 5), (9, 25), (22, 25)):
        b.set(rx, ry, 17, IRON_D)           # rivets
    _col(b, 16, 16, 6, 26, 4, STEEL)        # the massive screw
    for y in range(6, 26):                  # its helical thread
        a = y * 0.95
        b.set(16 + round(2.6 * _math.cos(a)), y,
              16 + round(2.6 * _math.sin(a)), STEEL_L)
    b.box(4, 24, 15, 27, 24, 16, STEEL)     # long handle bar
    _disc_zy(b, 16, 24, 3, 1.6, STEEL_D)    # handle ball ends
    _disc_zy(b, 16, 24, 28, 1.6, STEEL_D)
    b.cyl_y(16, 16, 5, 5, 5, STEEL_L)       # pressing plate
    for i, inset in enumerate((0, 1, 0)):   # wetted bag stack
        y = 2 + i
        tone = (196, 178, 140) if i % 2 == 0 else (172, 152, 112)
        b.box(11 + inset, y, 11 + inset, 20 - inset, y,
              20 - inset, tone)
    b.box(10, 1, 10, 21, 1, 21, STEEL)      # drip plate under bags
    return b.build()


def build_shackle():
    # "A pair of manacles: two light-gray iron shackles
    # joined by a length of heavy chain, mounted with a
    # stout anchor plate. The cuffs are thick hinged rings
    # with a locking bar."
    b = Builder(12)
    IRON = (150, 154, 160)
    IRON_D = (96, 100, 106)
    PLATE = (56, 58, 62)
    b.box(8, 0, 12, 23, 1, 19, PLATE)       # anchor plate
    b.box(14, 2, 14, 17, 3, 17, IRON_D)     # anchor lug
    # Chain: two sagging runs from the lug to the cuffs,
    # drawn as thick links (alternating tones).
    for (ex, ez) in ((9, 20), (23, 11)):
        for i in range(9):
            t = i / 8.0
            px = round(15.5 + (ex - 15.5) * t)
            pz = round(15.5 + (ez - 15.5) * t)
            py = 3 - round(1.4 * _math.sin(t * _math.pi)) + 1
            c = IRON if i % 2 else IRON_D
            b.set(px, py, pz, c)
            b.set(px, py + 1, pz, c)
    # The cuffs: thick rings standing on the plate, each
    # with a locking bar across its top.
    for (cx, cz) in ((8, 21), (24, 10)):
        for dy in range(-4, 5):
            for dx in range(-4, 5):
                d = _math.hypot(dx, dy)
                if 2.1 <= d <= 3.5:
                    b.set(cx + dx, 5 + dy, cz, IRON)
                    b.set(cx + dx, 5 + dy, cz + 1, IRON_D)
        b.box(cx - 3, 9, cz, cx + 3, 10, cz + 1, IRON_D)  # locking bar
        b.set(cx, 8, cz, PLATE)                          # hinge pin
    return b.build()


def build_sink_gravity():
    # "A sink with a gravity-feed tank: a white water basin
    # on a stand, with a water tank suspended on a frame
    # above it feeding the faucet by gravity, and a hand
    # pump beside the basin for refilling."
    b = Builder(32)
    WHITE = (232, 234, 236)
    WHITE_D = (198, 202, 206)
    CHROME = (170, 176, 182)
    IRON = (70, 72, 76)
    for (lx, lz) in ((10, 12), (21, 12), (10, 19), (21, 19)):
        b.box(lx, 0, lz, lx, 10, lz, IRON)  # stand legs
    b.box(9, 9, 11, 22, 10, 20, IRON)       # stand shelf
    b.box(8, 11, 10, 23, 14, 21, WHITE)     # basin block
    for z in range(12, 20):                 # basin hollow (top)
        for x in range(10, 22):
            b.set(x, 14, z, (192, 200, 204))
    b.set(16, 14, 16, IRON)                 # drain
    b.box(15, 15, 11, 16, 19, 11, CHROME)   # faucet riser
    b.box(15, 19, 11, 16, 19, 15, CHROME)   # spout over the basin
    b.set(15, 18, 15, CHROME)
    # Gravity tank on its frame above the basin.
    for (lx, lz) in ((9, 10), (22, 10)):
        b.box(lx, 15, lz, lx, 24, lz, IRON)
    b.box(8, 25, 9, 23, 30, 14, (206, 220, 228))   # the tank
    b.box(8, 30, 9, 23, 30, 14, WHITE_D)           # tank lid line
    b.box(15, 20, 11, 16, 24, 12, CHROME)          # feed pipe
    # Hand pump beside the basin.
    b.box(23, 9, 13, 27, 10, 18, IRON)
    b.cyl_y(25, 15, 2, 11, 16, IRON)
    b.box(25, 17, 12, 25, 18, 18, CHROME)          # pump handle
    b.set(25, 18, 11, (30, 30, 32))
    return b.build()


def build_solar_unit_v2():
    # "A mounted monocrystalline solar panel unit: pale blue
    # photovoltaic panels in aluminum frames, tilted on a
    # mounting rack toward the sun, the panel faces a grid of
    # dark blue monocrystalline cells under glass."
    b = Builder(16)
    FRAME = (168, 172, 176)
    CELL = (38, 66, 142)
    CELL_L = (52, 84, 164)
    RACK = (96, 98, 104)
    b.box(5, 0, 20, 26, 1, 21, RACK)        # ground rails
    b.box(5, 0, 9, 26, 1, 10, RACK)
    for px in (7, 24):                      # rear posts (tall)
        b.box(px, 0, 10, px + 1, 11, 11, RACK)
    for px in (7, 24):                      # front posts (short)
        b.box(px, 0, 20, px + 1, 4, 21, RACK)
    # Two tilted panels: front edge low (z=22, y=6), back
    # edge high (z=11, y=13); face = dark blue cell grid.
    rng = _random.Random(7136)
    for (px0, px1) in ((4, 14), (17, 27)):
        for x in range(px0, px1 + 1):
            for s in range(0, 12):
                z = 22 - s
                y = 6 + round(s * 7 / 11)
                edge = x in (px0, px1) or s in (0, 11)
                grid = (x - px0) % 4 == 0 or s % 3 == 0
                if edge or grid:
                    c = FRAME
                else:
                    c = CELL_L if rng.random() < 0.3 else CELL
                b.set(x, y, z, c)
                if edge:                    # frame thickness below
                    b.set(x, y - 1, z, FRAME)
    b.box(19, 7, 13, 22, 10, 15, RACK)      # junction box under panel
    return b.build()


def build_styling_station():
    # "A hair styling station: a white countertop with a
    # large rectangular mirror mounted on the wall above it,
    # and cubbies and small shelves in the counter holding
    # the space for a stylist's tools, dryers, and bottles."
    b = Builder(32)
    WHITE = (228, 230, 232)
    WHITE_D = (192, 194, 198)
    DARK = (42, 44, 48)
    MIRROR = (176, 206, 220)
    MIRROR_L = (216, 238, 244)
    b.box(5, 0, 16, 26, 11, 24, WHITE)      # counter cabinet
    b.box(4, 12, 15, 27, 12, 25, (240, 242, 244))  # countertop
    for (cx0, cx1) in ((7, 11), (14, 18)):  # open cubbies, front
        for cy in range(3, 9):
            for cx in range(cx0, cx1 + 1):
                b.set(cx, cy, 24, DARK)
        b.box(cx0, 6, 24, cx1, 6, 24, WHITE_D)     # cubby shelf
    b.box(21, 3, 24, 24, 8, 24, WHITE_D)    # drawer front
    b.set(22, 6, 24, DARK)                  # drawer pull
    # Mirror on its back board above the counter.
    b.box(6, 13, 15, 6, 30, 16, WHITE_D)    # posts
    b.box(25, 13, 15, 25, 30, 16, WHITE_D)
    for y in range(15, 30):
        for x in range(7, 25):
            edge = x in (7, 24) or y in (15, 29)
            c = WHITE if edge else (
                MIRROR_L if (x + y) % 9 < 2 else MIRROR)
            b.set(x, y, 16, c)
            b.set(x, y, 15, WHITE_D)
    # Bottles and a dryer on the counter.
    b.cyl_y(9, 20, 1, 13, 16, (176, 120, 52))
    b.cyl_y(12, 21, 1, 13, 15, (64, 128, 120))
    b.box(20, 13, 19, 22, 14, 21, (52, 52, 56))    # hair dryer body
    b.box(22, 13, 20, 24, 13, 20, (52, 52, 56))    # dryer nozzle
    return b.build()


def build_sunkenhelicopter_seat_rotating():
    # "A waterlogged bucket seat: a soft upholstered vehicle
    # seat in green fabric, contoured to hold one person with
    # a shaped backrest and headrest, degraded and slimy
    # after long submersion. The frame is corroded."
    b = Builder(26)
    rng = _random.Random(7138)
    FAB = (74, 110, 66)
    FAB_D = (52, 82, 48)
    SLIME = (38, 62, 36)
    ROT = (126, 138, 104)
    RUST = (110, 78, 54)

    def fab(x, y, z):
        n = _fbm(x, z + y, 7138)
        if n > 0.74:
            return SLIME                    # slimy patches
        if rng.random() < 0.05:
            return ROT                      # rot spots
        return FAB if (x + z) % 3 else FAB_D
    b.cyl_y(16, 16, 4, 0, 2, RUST)          # corroded swivel base
    b.cyl_y(16, 16, 2, 3, 5, RUST)
    for z in range(12, 24):                 # seat cushion
        for x in range(9, 23):
            for y in range(6, 10):
                b.set(x, y, z, fab(x, y, z))
    for x in (8, 23):                       # seat bolsters
        b.box(x, 9, 13, x, 11, 22, FAB_D)
    for y in range(10, 23):                 # contoured backrest
        w = 7 if y < 14 else (6 if y < 20 else 4)
        for z in (11, 12):
            for x in range(16 - w, 16 + w):
                b.set(x, y, z, fab(x, y, z))
    for x in (9, 22):                       # backrest bolsters
        b.box(x, 12, 12, x, 19, 13, FAB_D)
    b.box(12, 21, 11, 19, 24, 13, FAB_D)    # headrest (worn)
    for z in range(12, 23):                 # slime streak, front
        if z % 4 == 0:
            b.set(15, 9, z, SLIME)
    return b.build()


def build_torah_ark():
    # "A Torah Ark: an ornately carved wooden cabinet, warm
    # brown, with double doors decorated with a carved tree
    # motif referencing the Tree of Life, standing on a base
    # with a small platform before it."
    b = Builder(32)
    WOOD = (128, 88, 52)
    WOOD_L = (148, 104, 62)
    WOOD_D = (96, 62, 34)
    DARK = (72, 46, 24)
    b.box(7, 0, 10, 24, 2, 21, DARK)        # plinth
    b.box(9, 0, 22, 22, 1, 26, WOOD_D)      # platform step, front
    b.box(8, 3, 11, 23, 26, 20, WOOD)       # cabinet body
    for x in range(9, 23):                  # door faces + trim
        for y in range(4, 26):
            b.set(x, y, 21, WOOD_L)
    for y in range(4, 26):                  # centre door groove
        b.set(15, y, 21, DARK)
        b.set(16, y, 21, DARK)
    for x in range(9, 23):                  # door frame lines
        b.set(x, 4, 21, WOOD_D)
        b.set(x, 25, 21, WOOD_D)
    for y in range(4, 26):
        b.set(9, y, 21, WOOD_D)
        b.set(22, y, 21, WOOD_D)
    # The carved Tree of Life across both doors: trunk,
    # branches, canopy — drawn in carved dark lines.
    for y in range(7, 15):
        b.set(15, y, 21, WOOD_D)
        b.set(16, y, 21, WOOD_D)
    for i in range(5):
        b.set(14 - i, 14 + i, 21, WOOD_D)   # branches
        b.set(17 + i, 14 + i, 21, WOOD_D)
        b.set(14 - i, 13 + i, 21, WOOD_D)
        b.set(17 + i, 13 + i, 21, WOOD_D)
    rng = _random.Random(7139)
    for _ in range(46):                     # canopy leaf dots
        cx = 15 + rng.randrange(-6, 7)
        cy = 19 + rng.randrange(0, 6)
        if 10 <= cx <= 21 and cy <= 24:
            b.set(cx, cy, 21, WOOD_D)
    b.box(7, 27, 10, 24, 28, 21, WOOD_D)    # crown molding
    b.box(9, 29, 12, 22, 29, 19, WOOD)
    _sphere(b, 9, 30, 15, 1.4, lambda x, y, z: WOOD_D)   # finials
    _sphere(b, 22, 30, 15, 1.4, lambda x, y, z: WOOD_D)
    return b.build()


def build_web_up():
    # "A thick strand of spider web leading up: a single
    # heavy, slightly sticky strand of white web dangling
    # from something securely above, hanging straight down
    # like a rope. Thick enough to climb, faintly glossy."
    # INTERPRETATION: the strand fills the tile vertically —
    # anchored at the tile's top edge (whatever it hangs
    # from is in the tile above), fraying slightly at its
    # free lower end.
    b = Builder(50)
    SILK = (238, 238, 240)
    SILK_D = (198, 198, 204)
    for y in range(6, 48):
        cx = 16 + round(1.1 * _math.sin(y * 0.32))
        cz = 16 + round(1.1 * _math.cos(y * 0.27))
        node = (y % 6 == 0)
        r2 = 2 if node else 1
        for (dx, dz) in _doff(r2):
            c = SILK if (dx + y) % 3 else SILK_D
            b.set(cx + dx, y, cz + dz, c)
    # Frayed free end: two short strands splitting off.
    _branch(b, 16, 6, 16, -0.5, -1.0, 0.2, 3, 0, SILK)
    _branch(b, 17, 6, 16, 0.5, -1.0, -0.2, 3, 0, SILK_D)
    return b.build()


def tex_ground_crafting_spot():
    # "A cleared crafting spot on the ground: a flat patch of
    # ground swept clear of debris and vegetation, bare
    # packed earth in a rough working area, lighter and
    # cleaner than the ground around it. Nothing stands on
    # it — it is simply a prepared place to work."
    base = (74, 58, 40)                     # surrounding dirt
    p = _field((146, 120, 86), (172, 144, 104), 7140,
               speckle=(188, 166, 128), speckle_amt=0.35)
    rng = _random.Random(7140)
    # Faint broom-sweep arcs across the packed earth:
    # PARTIAL arcs around off-centre points (concentric full
    # circles tiled into a decorative medallion pattern at
    # first inspection — a broom sweeps arcs, not targets).
    for (cx, cz, r, a0, span) in ((6, 8, 9.0, 0.3, 3.6),
                                   (26, 24, 11.0, 2.2, 2.8),
                                   (20, 3, 7.0, 1.2, 4.2),
                                   (2, 26, 8.0, 4.0, 2.6)):
        steps = int(span * r)
        for i in range(steps):
            if i % 4 == 3:
                continue                    # broken, hand-swept
            a = a0 + span * i / max(1, steps)
            p.set(cx + round(r * _math.cos(a)),
                  cz + round(r * _math.sin(a)), (128, 104, 72))
    for _ in range(26):                     # a few pebbles / scuffs
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (192, 170, 138) if rng.random() < 0.5
              else (112, 92, 62))
    return p.rows(), base


# batch 7 registrations (BUILDERS / TEXTURE_BUILDERS are
# defined above; update them here, after every builder).
TEXTURE_BUILDERS["f_ground_crafting_spot"] = (7, tex_ground_crafting_spot)

BUILDERS.update({
    "f_LIXA_unfold_barrier": (7, build_lixa_unfold_barrier),
    "f_alien_scar": (7, build_alien_scar),
    "f_ball_mach": (7, build_ball_mach),
    "f_beanbag": (7, build_beanbag),
    "f_bed_down": (7, build_bed_down),
    "f_broken_boat": (7, build_broken_boat),
    "f_bunkbed_down": (7, build_bunkbed_down),
    "f_butter_churn": (7, build_butter_churn),
    "f_chest_minifreezer": (7, build_chest_minifreezer),
    "f_empty_spike": (7, build_empty_spike),
    "f_exodii_locator_antenna": (7, build_exodii_locator_antenna),
    "f_exodii_portal_enclosure": (7, build_exodii_portal_enclosure),
    "f_firefly_terrarium": (7, build_firefly_terrarium),
    "f_fog_breather": (7, build_fog_breather),
    "f_gazing_ball": (7, build_gazing_ball),
    "f_glowingbulb": (7, build_glowingbulb),
    "f_grave_monument": (7, build_grave_monument),
    "f_hobo_stove": (7, build_hobo_stove),
    "f_impaled_officer": (7, build_impaled_officer),
    "f_impaled_soldier": (7, build_impaled_soldier),
    "f_indoor_flagpole": (7, build_indoor_flagpole),
    "f_lighthouse_light": (7, build_lighthouse_light),
    "f_m224_mortar": (7, build_m224_mortar),
    "f_makeshift_brazier": (7, build_makeshift_brazier),
    "f_metal_detector": (7, build_metal_detector),
    "f_midden": (7, build_midden),
    "f_minifreezer": (7, build_minifreezer),
    "f_roulette_table": (7, build_roulette_table),
    "f_screw_press": (7, build_screw_press),
    "f_shackle": (7, build_shackle),
    "f_sink_gravity": (7, build_sink_gravity),
    "f_solar_unit_v2": (7, build_solar_unit_v2),
    "f_styling_station": (7, build_styling_station),
    "f_sunkenhelicopter_seat_rotating": (7,
        build_sunkenhelicopter_seat_rotating),
    "f_torah_ark": (7, build_torah_ark),
    "f_web_up": (7, build_web_up),
})


# ---------------------------------------------------------------- batch 8
# PLACEHOLDERS — the last furniture defs. Every asset in this
# batch is PLACEHOLDER-GRADE by construction and is flagged as
# such (PLACEHOLDER_IDS below; generate.py mirrors the flag
# into the manifest):
#  * the ten f_region_* defs are region-setting pseudo-defs:
#    they carry only meta descriptions ("a placeholder for
#    whatever X the local biome provides"), no symbol, no
#    colour. Each asset below is a SIMPLE representation of
#    the named biome feature in exactly the terms its table
#    description gives — no invented detail beyond that.
#  * f_clear / f_no_item are internal bug markers; their
#    table rows prescribe a featureless black cube, built
#    exactly as prescribed.

# --- texture rows -------------------------------------------------

def tex_region_plain():
    # "A flat patch of plain ground vegetation: coarse
    # grasses and low plants in an even, unremarkable
    # ground-level mix over soil." (First pass read as
    # flat mud — the grass has to be visible as grass:
    # an even scatter of short grass strokes over the
    # grass/soil field.)
    base = (62, 52, 34)
    p = _field((88, 104, 46), (124, 128, 62), 8101,
               speckle=(100, 86, 52), speckle_amt=0.35)
    rng = _random.Random(8101)
    for _ in range(210):  # even grass strokes
        x, z = rng.randrange(32), rng.randrange(32)
        c = rng.choice([(70, 118, 44), (84, 130, 50),
                        (60, 104, 38), (104, 138, 62)])
        p.set(x, z, c)
        if rng.random() < 0.6:
            p.set(x, z - 1, c)
    for _ in range(26):  # low plant dots
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (52, 92, 36))
    return p.rows(), base


def tex_region_weed():
    # "A flat patch of weeds: scraggly ground-level weeds,
    # mixed green stems and leaves in an untidy natural
    # sprawl over soil." More bare soil and clumpier, more
    # ragged strokes than f_region_plain's even mix.
    base = (70, 58, 36)
    p = _field((70, 62, 36), (92, 84, 44), 8102,
               speckle=(104, 92, 54), speckle_amt=0.35)
    rng = _random.Random(8102)
    for _ in range(46):  # scraggly weed clumps: short strokes
        x, z = rng.randrange(32), rng.randrange(32)
        c = rng.choice([(58, 104, 40), (76, 122, 48),
                        (48, 88, 36), (96, 128, 56)])
        dx, dz = rng.choice([(1, 0), (0, 1), (1, 1), (1, -1)])
        for i in range(rng.randrange(2, 5)):
            p.set(x + dx * i, z + dz * i, c)
    return p.rows(), base


def tex_region_flower():
    # "A flat patch of wildflowers: low flowering plants at
    # ground level, small blooms scattered over green
    # foliage in an even natural mix."
    base = (34, 52, 26)
    p = _field((40, 84, 34), (66, 116, 48), 8103,
               speckle=(30, 66, 28), speckle_amt=0.4)
    rng = _random.Random(8103)
    blooms = [(238, 238, 230), (240, 200, 60), (196, 120, 200),
              (240, 150, 170), (250, 160, 60)]
    for _ in range(52):  # scattered single blooms, even mix
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, rng.choice(blooms))
    return p.rows(), base


def tex_region_flower_decorative():
    # "A decorative flower bed: a tended flat planting of
    # ornamental flowers in neat rows or clusters, blooms
    # over trimmed green foliage." The tended counterpart
    # of f_region_flower: blooms in straight rows over dark
    # mulched soil, one colour per row.
    base = (52, 40, 28)
    p = _field((56, 44, 30), (74, 58, 38), 8104,
               speckle=(44, 72, 32), speckle_amt=0.25)
    row_cols = [(226, 60, 60), (240, 200, 70), (238, 238, 235),
                (230, 130, 190), (240, 140, 50), (190, 110, 210)]
    # Neat rows of 2x2 bloom clusters over trimmed foliage
    # bands. (First pass used single-pixel dashes every 3px,
    # which tiled into a barcode/stripe pattern; clusters
    # read as planted flowers.)
    for i, rz in enumerate((1, 6, 11, 16, 21, 26)):
        c = row_cols[i]
        for x in range(32):  # trimmed foliage band
            for dz in (0, 1, 2):
                p.set(x, rz + dz,
                      (40, 76, 34) if (x + dz) % 2 else (46, 84, 38))
        for x in range(0, 32, 4):  # bloom clusters along the band
            for (dx, dz) in ((0, 0), (1, 0), (0, 1), (1, 1)):
                p.set(x + dx, rz + dz, c)
            p.set(x, rz, _shade3(c, 1.25))
    return p.rows(), base


def tex_region_lake_bed():
    # "A lake bed surface: a submerged bed of sand and silt
    # with aquatic plants rooted in it, seen through shallow
    # water, flat and soft."
    base = (96, 100, 74)
    p = _field((150, 152, 116), (118, 128, 96), 8105,
               speckle=(168, 170, 134), speckle_amt=0.35)
    rng = _random.Random(8105)
    for _ in range(22):  # sparse rooted plant tufts
        x, z = rng.randrange(32), rng.randrange(32)
        for (dx, dz) in ((0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)):
            p.set(x + dx, z + dz, (74, 116, 66))
        p.set(x, z, (96, 140, 84))
    # shallow-water tint over everything
    rows = [[_lerp3(c, (120, 160, 150), 0.18) for c in row]
            for row in p.rows()]
    return rows, base


def tex_region_ocean_bed():
    # "An ocean bed surface: a submerged bed of sand with
    # marine growth rooted in it, flat and silted under
    # salt water." Deeper tint and darker marine growth
    # than the lake bed, with shell speckle.
    base = (88, 94, 70)
    p = _field((138, 140, 106), (106, 114, 86), 8106,
               speckle=(156, 156, 124), speckle_amt=0.3)
    rng = _random.Random(8106)
    for _ in range(9):  # dark seaweed patches
        x, z = rng.randrange(32), rng.randrange(32)
        p.disc(x, z, rng.choice([1.6, 2.2, 2.8]), (52, 88, 58))
        p.set(x, z, (70, 108, 72))
    for _ in range(30):  # shell flecks
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (216, 208, 186))
    rows = [[_lerp3(c, (84, 138, 140), 0.30) for c in row]
            for row in p.rows()]
    return rows, base


# --- model rows ---------------------------------------------------

_REGION_BARK = [(96, 74, 52), (84, 64, 44), (106, 84, 58)]
_REGION_LEAF = [(52, 98, 40), (64, 114, 46), (44, 84, 34),
                (74, 126, 54)]


def _region_floor(b, tones, seed):
    rng = _random.Random(seed)
    for z in range(32):
        for x in range(32):
            b.set(x, 0, z, rng.choice(tones))


def _region_blob(b, cx, cy, cz, r, seed, squash=0.72):
    """A noise-eroded canopy/undergrowth blob of leaf tones."""
    rng = _random.Random(seed)
    for dy in range(-r, r + 1):
        for dz in range(-r, r + 1):
            for dx in range(-r, r + 1):
                d2 = dx * dx + dz * dz + (dy / squash) ** 2
                if d2 > r * r:
                    continue
                if d2 > (r - 1) ** 2 and rng.random() < 0.35:
                    continue  # ragged shell
                b.set(cx + dx, cy + dy, cz + dz,
                      rng.choice(_REGION_LEAF))


def _region_tree(b, cx, cz, h, canopy_r, seed):
    """Trunk (disc cross-section, slight taper) + canopy
    blob. Stands on the y=0 floor, so the model stays one
    connected component."""
    rng = _random.Random(seed)
    for y in range(1, h + 1):
        r2 = 2 if y <= h - 3 else 1
        for (dx, dz) in _doff(r2):
            b.set(cx + dx, y, cz + dz, rng.choice(_REGION_BARK))
    _region_blob(b, cx, h + canopy_r - 2, cz, canopy_r, seed + 1)


def build_region_forest():
    # "A cluster of forest vegetation: young trees,
    # saplings, and undergrowth in a loose green mass."
    b = Builder(32)
    _region_floor(b, [(76, 62, 38), (86, 70, 44), (64, 74, 38),
                      (70, 58, 34)], 8111)
    _region_tree(b, 9, 10, 15, 5, 8112)
    _region_tree(b, 22, 8, 18, 6, 8113)
    _region_tree(b, 16, 22, 13, 5, 8114)
    _region_tree(b, 26, 24, 9, 3, 8115)   # sapling
    _region_tree(b, 6, 25, 8, 3, 8116)    # sapling
    rng = _random.Random(8117)
    for _ in range(7):  # loose undergrowth
        _region_blob(b, rng.randrange(3, 29), 2, rng.randrange(3, 29),
                     rng.choice([2, 3]), rng.randrange(1 << 30))
    return b.build()


def build_region_forest_dense():
    # "A dense cluster of forest vegetation: closely packed
    # saplings, young trees, and thick undergrowth forming
    # an almost impassable green mass." Same language as
    # f_region_forest, packed tighter and taller.
    b = Builder(32)
    _region_floor(b, [(66, 54, 34), (74, 62, 40), (56, 66, 34)], 8121)
    _region_tree(b, 7, 7, 19, 6, 8122)
    _region_tree(b, 16, 6, 21, 6, 8123)
    _region_tree(b, 25, 8, 18, 6, 8124)
    _region_tree(b, 8, 17, 20, 6, 8125)
    _region_tree(b, 17, 16, 22, 7, 8126)
    _region_tree(b, 26, 18, 19, 6, 8127)
    _region_tree(b, 11, 26, 17, 5, 8128)
    _region_tree(b, 22, 27, 18, 5, 8129)
    rng = _random.Random(8130)
    for _ in range(12):  # thick undergrowth filling the gaps
        _region_blob(b, rng.randrange(2, 30), 3, rng.randrange(2, 30),
                     rng.choice([3, 4]), rng.randrange(1 << 30))
    return b.build()


def build_region_forest_water():
    # "A cluster of waterlogged forest vegetation: trees
    # and undergrowth standing in shallow water, roots and
    # trunks rising from a flooded floor with green canopy
    # above."
    b = Builder(32)
    _region_floor(b, [(58, 50, 36), (66, 56, 40), (50, 46, 34)], 8141)
    # flooded floor: a water sheet over the mud
    rngw = _random.Random(8142)
    for z in range(32):
        for x in range(32):
            b.set(x, 1, z, rngw.choice([(86, 128, 138),
                                        (96, 138, 146),
                                        (78, 118, 130)]))
    for (cx, cz, h, cr, seed) in ((9, 9, 16, 5, 8143),
                                  (23, 11, 18, 6, 8144),
                                  (15, 23, 14, 5, 8145)):
        rng = _random.Random(seed)
        for y in range(2, 5):  # root flare rising from the water
            for (dx, dz) in _doff(4 if y == 2 else 2):
                b.set(cx + dx, y, cz + dz, rng.choice(_REGION_BARK))
        for y in range(5, h + 1):
            for (dx, dz) in _doff(2 if y <= h - 3 else 1):
                b.set(cx + dx, y, cz + dz, rng.choice(_REGION_BARK))
        _region_blob(b, cx, h + cr - 2, cz, cr, seed + 1)
    rng = _random.Random(8146)
    for _ in range(6):  # undergrowth poking through the water
        _region_blob(b, rng.randrange(3, 29), 3, rng.randrange(3, 29),
                     2, rng.randrange(1 << 30))
    return b.build()


def build_region_water_plant():
    # "A generic water plant: green stems rising through
    # the water with leaves spreading at the surface,
    # rooted below." Built as a pond cutaway: bed, a water
    # surface sheet held by a perimeter water rim, stems
    # from the bed to the surface, leaf pads spread on it.
    b = Builder(16)
    _region_floor(b, [(120, 116, 84), (108, 104, 74),
                      (130, 124, 92)], 8151)
    water = [(92, 140, 146), (102, 148, 152), (84, 130, 138)]
    rngw = _random.Random(8152)
    for i in range(32):  # perimeter water rim, bed to surface
        for y in range(1, 7):
            c = rngw.choice(water)
            b.set(i, y, 0, c)
            b.set(i, y, 31, c)
            b.set(0, y, i, c)
            b.set(31, y, i, c)
    for z in range(32):  # surface sheet
        for x in range(32):
            b.set(x, 6, z, rngw.choice(water))
    rng = _random.Random(8153)
    stems = [(7, 8), (15, 6), (24, 9), (9, 20), (19, 17),
             (26, 24), (13, 27)]
    for (cx, cz) in stems:
        for y in range(1, 7):  # stem, rooted in the bed
            b.set(cx, y, cz, (56, 104, 48))
            b.set(cx + 1, y, cz, (64, 114, 54))
        for (dx, dz) in _doff(5):  # leaf pad spread on the surface
            if rng.random() < 0.12:
                continue  # a notch / ragged edge
            b.set(cx + dx, 7, cz + dz,
                  rng.choice([(66, 128, 52), (76, 138, 58),
                              (58, 116, 46)]))
    # two emergent leaves on taller stems
    for (cx, cz) in ((11, 13), (22, 21)):
        for y in range(7, 10):
            b.set(cx, y, cz, (56, 104, 48))
        _region_blob(b, cx, 10, cz, 2, rng.randrange(1 << 30))
    return b.build()


def _black_cube():
    # f_clear / f_no_item: "A plain solid black placeholder
    # block with no features at all: this def is an internal
    # bug marker that should never appear in play." Built
    # exactly as prescribed — a featureless black cube.
    b = Builder(32)
    b.box(0, 0, 0, 31, 31, 31, (0, 0, 0))
    return b.build()


def build_clear():
    return _black_cube()


def build_no_item():
    return _black_cube()


# Every batch-8 asset is placeholder-grade (see the batch
# header): generate.py mirrors this set into the manifest.
PLACEHOLDER_IDS = {
    "f_region_flower", "f_region_flower_decorative",
    "f_region_forest", "f_region_forest_dense",
    "f_region_forest_water", "f_region_lake_bed",
    "f_region_ocean_bed", "f_region_plain",
    "f_region_water_plant", "f_region_weed",
    "f_clear", "f_no_item",
}

# batch 8 registrations
TEXTURE_BUILDERS.update({
    "f_region_flower": (8, tex_region_flower),
    "f_region_flower_decorative": (8, tex_region_flower_decorative),
    "f_region_lake_bed": (8, tex_region_lake_bed),
    "f_region_ocean_bed": (8, tex_region_ocean_bed),
    "f_region_plain": (8, tex_region_plain),
    "f_region_weed": (8, tex_region_weed),
})

BUILDERS.update({
    "f_region_forest": (8, build_region_forest),
    "f_region_forest_dense": (8, build_region_forest_dense),
    "f_region_forest_water": (8, build_region_forest_water),
    "f_region_water_plant": (8, build_region_water_plant),
    "f_clear": (8, build_clear),
    "f_no_item": (8, build_no_item),
})


# ---------------------------------------------------------------- batch 9
# TERRAIN FLORA — the first terrain batch. Scope derived
# from the entity table (entities.md), NOT from any external
# list: the table's terrain section contains NO planted-crop
# defs (t_planted_* etc. resolve in the base run and are not
# fallback defs at all), so the terrain-flora family is what
# the table actually holds: the t_region_* vegetation
# placeholders (groundcover/soil textures, shrubs, trees),
# the four treetops, the fungus colony, and the two alien /
# grazed ground textures.
#
# The t_region_* rows are region-setting pseudo-defs whose
# descriptions say so themselves ("This is a placeholder
# surface/plant for whatever the local biome provides") —
# like batch 8's f_region_*, they are flagged placeholder-
# grade (PLACEHOLDER_IDS below; generate.py mirrors the
# flag into the manifest). The treetops, fungus colony,
# grazed grass and gelatinous groundcover are real defs
# with concrete descriptions and are NOT flagged.
#
# Excluded from this family (they belong to later terrain
# batches): t_fungus_wall_transformed and t_paper_brood
# (walls), t_triffid_slope_up/down (ramps), the vitrified
# set, and t_floor_brood_fake (an open-air void, no flora).

import math as _math9

_LEAF9 = [(52, 98, 40), (64, 114, 46), (44, 84, 34), (74, 126, 54)]
_LEAF9_DARK = [(38, 78, 32), (46, 88, 36), (32, 66, 28), (54, 98, 42)]
_LEAF9_YELLOW = [(74, 116, 40), (88, 128, 46), (62, 104, 36),
                (98, 140, 56)]
_NEEDLE9 = [(30, 68, 34), (38, 80, 40), (26, 58, 30), (46, 92, 46)]
_BARK9 = [(96, 74, 52), (84, 64, 44), (106, 84, 58), (76, 58, 40)]
_BARK9_GRAY = [(128, 120, 110), (110, 102, 94), (142, 134, 122),
               (96, 90, 84)]
_STEM9 = [(92, 72, 48), (80, 62, 40), (102, 82, 56)]
_SOIL9 = [(88, 70, 46), (98, 78, 50), (78, 62, 40), (106, 86, 56)]


def _blob9(b, cx, cy, cz, r, seed, tones, squash=0.72, erode=0.35):
    """Noise-eroded ellipsoid blob of the given tones (the
    batch-8 canopy blob, generalised to any palette)."""
    rng = _random.Random(seed)
    for dy in range(-r, r + 1):
        for dz in range(-r, r + 1):
            for dx in range(-r, r + 1):
                d2 = dx * dx + dz * dz + (dy / squash) ** 2
                if d2 > r * r:
                    continue
                if d2 > (r - 1) ** 2 and rng.random() < erode:
                    continue  # ragged shell
                b.set(cx + dx, cy + dy, cz + dz, rng.choice(tones))


def _trunk9(b, cx, cz, h, seed, tones, r2_base=5, r2_mid=2,
            r2_top=1):
    """Tapered trunk standing on the y=0 floor: squared
    radius steps base -> mid -> top over the height."""
    rng = _random.Random(seed)
    for y in range(1, h + 1):
        t = y / max(1, h)
        r2 = r2_base if t < 0.22 else (r2_mid if t < 0.72
                                      else r2_top)
        for (dx, dz) in _doff(r2):
            b.set(cx + dx, y, cz + dz, rng.choice(tones))


def _branch9(b, x, y, z, dx, dz, length, rise, tones, seed,
             r2_0=2):
    """A branch: steps outward (dx, dz) one voxel per step
    (26-connected by construction), rising `rise` voxels
    over `length` steps, cross-section shrinking from
    r2_0 to a single-voxel tip."""
    rng = _random.Random(seed)
    px, py, pz = x, y, z
    for i in range(length + 1):
        t = i / max(1, length)
        nx = x + round(dx * i)
        nz = z + round(dz * i)
        ny = y + round(rise * t)
        r2 = r2_0 if t < 0.4 else (1 if t < 0.75 else 0)
        for (ox, oz) in _doff(r2):
            b.set(nx + ox, ny, nz + oz, rng.choice(tones))
        px, py, pz = nx, ny, nz
    return px, py, pz


def _fruit_clusters(b, leaf_tones, fruit_tones, n, seed,
                    hang=True):
    """Stamp n small fruit/nut clusters on exposed foliage
    surfaces: each cluster sits in empty cells directly
    against leaf cells (on top of, beside, or hanging
    below), so every fruit voxel touches the canopy."""
    rng = _random.Random(seed)
    leafset = set(leaf_tones)
    dirs = [(0, 1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1),
            (0, 0, -1)] + ([(0, -1, 0)] if hang else [])
    cand = []
    for (x, y, z), c in list(b.cells.items()):
        if c not in leafset:
            continue
        for (dx, dy, dz) in dirs:
            p = (x + dx, y + dy, z + dz)
            if p not in b.cells:
                cand.append(p)
    rng.shuffle(cand)
    placed = 0
    used = set()
    for p in cand:
        if placed >= n:
            break
        if p in used or p in b.cells:
            continue
        b.set(p[0], p[1], p[2], rng.choice(fruit_tones))
        used.add(p)
        placed += 1
        # grow the cluster by 1-2 attached neighbours
        for _ in range(rng.choice([0, 1, 1, 2])):
            for (dx, dy, dz) in [(1, 0, 0), (0, 0, 1),
                                 (-1, 0, 0), (0, 0, -1),
                                 (0, -1, 0)]:
                q = (p[0] + dx, p[1] + dy, p[2] + dz)
                if q not in b.cells and q not in used:
                    b.set(q[0], q[1], q[2],
                          rng.choice(fruit_tones))
                    used.add(q)
                    break


# --- texture rows -------------------------------------------------

def tex_gelatinous_groundcover():
    # "A ground surface of otherworldly gelatinous
    # substrate: a smooth, slightly glossy pink expanse
    # like hardened gelatin, semi-translucent at the edges
    # with soft undulations and faint internal swirls."
    # Low-contrast pink field; the swirls are a periodic
    # band pattern warped by the tileable fbm, so the
    # texture still wraps seamlessly.
    base = (206, 128, 148)
    p = _TPaint()

    def fn(x, z):
        n = _fbm(x, z, 9101)
        c = _lerp3((226, 142, 162), (238, 168, 184),
                   max(0.0, min(1.0, n * 1.5 - 0.2)))
        s = 0.5 + 0.5 * _math9.sin(
            2 * _math9.pi * (x + 2 * z) / 32.0 + 5.0 * n)
        c = _lerp3(c, (246, 196, 208), 0.16 * s)
        c = _lerp3(c, (216, 118, 142), 0.10 * (1.0 - s))
        return c
    p.fill(fn)
    rng = _random.Random(9101)
    for _ in range(46):  # sparse glossy glints
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (250, 222, 228))
    return p.rows(), base


def tex_grass_grazed():
    # "Grazed-down grass ground: extremely short green
    # stubble poking from brown dirt, cropped nearly to
    # the soil. Mostly bare earth with a sparse fuzz of
    # tiny green shoots and a few trampled, muddy patches."
    base = (104, 82, 50)
    p = _field((122, 98, 64), (104, 82, 50), 9102,
               speckle=(134, 110, 72), speckle_amt=0.3)
    rng = _random.Random(9102)
    for _ in range(5):  # trampled muddy patches
        x, z = rng.randrange(32), rng.randrange(32)
        p.disc(x, z, rng.choice([2.2, 2.8, 3.4]), (92, 70, 42))
        p.set(x, z, (84, 62, 38))
    for _ in range(150):  # sparse stubble fuzz
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, rng.choice([(74, 116, 46), (84, 126, 52),
                                (64, 102, 40)]))
        if rng.random() < 0.3:
            p.set(x + 1, z, (70, 110, 44))
    return p.rows(), base


def tex_region_grass():
    # "A generic grass ground surface: a continuous turf
    # of green grass blades over soil, even and
    # unremarkable, with natural variation between fresh
    # green and dry patches." PLACEHOLDER (region def).
    base = (66, 84, 40)
    p = _field((74, 118, 44), (96, 138, 58), 9103,
               speckle=(150, 138, 80), speckle_amt=0.28)
    rng = _random.Random(9103)
    for _ in range(400):  # dense short blade strokes
        x, z = rng.randrange(32), rng.randrange(32)
        c = rng.choice([(62, 108, 38), (80, 128, 48),
                        (56, 96, 34), (92, 142, 58)])
        p.set(x, z, c)
        if rng.random() < 0.45:
            p.set(x, z - 1, c)
    return p.rows(), base


def tex_region_groundcover():
    # "A generic groundcover surface: low green plants,
    # leaf litter, and soil showing between them in an
    # even natural mix." PLACEHOLDER (region def).
    base = (72, 62, 38)
    p = _field((70, 96, 44), (88, 80, 48), 9104,
               speckle=(128, 100, 58), speckle_amt=0.35)
    rng = _random.Random(9104)
    for _ in range(120):  # low plant strokes
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, rng.choice([(56, 98, 38), (68, 110, 44),
                                (48, 84, 32)]))
    for _ in range(70):  # leaf litter flecks
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, rng.choice([(140, 104, 56), (120, 88, 48),
                                (156, 122, 70)]))
    return p.rows(), base


def tex_region_groundcover_barren():
    # "A barren groundcover surface where plant life has
    # been trampled or cleared away: mostly bare packed
    # earth and dead plant residue with only sparse,
    # flattened remnants of vegetation." PLACEHOLDER.
    base = (104, 84, 54)
    p = _field((118, 96, 66), (100, 80, 52), 9105,
               speckle=(130, 108, 74), speckle_amt=0.3)
    rng = _random.Random(9105)
    for _ in range(90):  # flattened dead residue: flat straw runs
        x, z = rng.randrange(32), rng.randrange(32)
        c = rng.choice([(168, 148, 96), (152, 130, 84),
                        (178, 160, 108)])
        dx, dz = rng.choice([(1, 0), (0, 1)])
        for i in range(rng.randrange(2, 4)):
            p.set(x + dx * i, z + dz * i, c)
    for _ in range(36):  # sparse surviving green remnants
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (76, 108, 46))
    return p.rows(), base


def tex_region_groundcover_forest():
    # "A forest groundcover surface: leaf litter, ferns,
    # moss, and low woodland plants over dark soil,
    # dappled and uneven." PLACEHOLDER (region def).
    base = (50, 42, 30)
    p = _field((52, 44, 32), (68, 58, 40), 9106,
               speckle=(120, 84, 44), speckle_amt=0.35)
    rng = _random.Random(9106)
    for _ in range(7):  # moss patches
        x, z = rng.randrange(32), rng.randrange(32)
        p.disc(x, z, rng.choice([2.0, 2.6, 3.2]), (72, 106, 50))
        p.set(x, z, (84, 120, 58))
    for _ in range(110):  # litter flecks
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, rng.choice([(150, 100, 54), (132, 88, 46),
                                (164, 118, 66), (110, 74, 40)]))
    for _ in range(12):  # fern fronds: small green stars
        x, z = rng.randrange(32), rng.randrange(32)
        for (dx, dz) in ((0, 0), (1, 0), (-1, 0), (0, 1),
                         (0, -1), (1, 1), (-1, -1)):
            p.set(x + dx, z + dz, (58, 112, 44))
        p.set(x, z, (76, 132, 54))
    return p.rows(), base


def tex_region_groundcover_swamp():
    # "A swamp groundcover surface: muddy saturated soil
    # with reeds, sedges, and standing shallow water
    # between tufts of wetland plants." PLACEHOLDER.
    base = (58, 50, 34)
    p = _field((70, 60, 40), (54, 46, 32), 9107,
               speckle=(82, 72, 48), speckle_amt=0.3)
    rng = _random.Random(9107)
    for _ in range(6):  # standing shallow water
        x, z = rng.randrange(32), rng.randrange(32)
        p.disc(x, z, rng.choice([2.4, 3.0, 3.8]), (88, 122, 126))
        p.set(x, z, (104, 140, 142))
    for _ in range(16):  # reed / sedge tufts
        x, z = rng.randrange(32), rng.randrange(32)
        for (dx, dz) in ((0, 0), (1, 0), (0, 1), (-1, 0),
                         (0, -1)):
            p.set(x + dx, z + dz,
                  rng.choice([(84, 122, 52), (96, 134, 60),
                              (72, 108, 44)]))
        p.set(x, z, (110, 148, 70))
    return p.rows(), base


def tex_region_groundcover_urban():
    # "An urban groundcover surface: weeds and coarse
    # grass pushing through cracked pavement edges, dirt,
    # and gravel in a neglected city mix." PLACEHOLDER.
    base = (102, 100, 94)
    p = _field((118, 116, 110), (98, 96, 92), 9108,
               speckle=(140, 136, 128), speckle_amt=0.35)
    rng = _random.Random(9108)
    cracks = []
    for _ in range(4):  # jagged cracks: random walks
        x, z = rng.randrange(32), rng.randrange(32)
        for _ in range(rng.randrange(10, 18)):
            p.set(x, z, (58, 56, 54))
            cracks.append((x, z))
            x += rng.choice([-1, 0, 1, 1])
            z += rng.choice([-1, 0, 1])
    for _ in range(90):  # gravel speckle
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, rng.choice([(150, 146, 138), (86, 84, 80),
                                (128, 122, 112)]))
    for (x, z) in cracks:  # weeds push through the cracks
        if rng.random() < 0.55:
            p.set(x + rng.choice([-1, 0, 1]),
                  z + rng.choice([-1, 0, 1]),
                  rng.choice([(70, 112, 42), (84, 126, 50),
                              (60, 98, 36)]))
    for _ in range(50):  # coarse grass at the edges of things
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (74, 116, 44))
    return p.rows(), base


def tex_region_soil():
    # "A soil surface kept clear of plants for planting:
    # bare tilled earth, brown and loose, clean planting
    # ground." PLACEHOLDER (region def). The read is the
    # tillage itself: furrow rows (period 8, tileable)
    # with loose clods on the ridges.
    base = (96, 72, 44)
    p = _TPaint()

    def fn(x, z):
        n = _fbm(x, z, 9109)
        ph = z % 8
        if ph in (0, 1):      # furrow bottom, shadowed
            c = (86, 62, 38)
        elif ph in (3, 4, 5):  # ridge top, loose and light
            c = (128, 98, 62)
        else:                  # furrow shoulder
            c = (108, 80, 50)
        return _lerp3(c, _shade3(c, 1.18), n * 0.55)
    p.fill(fn)
    rng = _random.Random(9109)
    for _ in range(120):  # loose clods, mostly on the ridges
        x, z = rng.randrange(32), rng.randrange(32)
        if z % 8 in (3, 4, 5) or rng.random() < 0.25:
            p.set(x, z, rng.choice([(140, 108, 68),
                                    (116, 86, 52),
                                    (96, 70, 42)]))
    return p.rows(), base


# --- model rows: shrubs -------------------------------------------

def _shrub9(b, seed, height, spread, leaf_tones, erode=0.35,
            squash=0.78, lean=(0, 0), stems=6, blob_r=None,
            floor_tones=None):
    """A woody shrub: thin leaning stems rise from a
    ground disc and carry a mass of leaf blobs at their
    tops plus one central crown blob. Every blob overlaps
    a stem top or the crown, keeping one component."""
    rng = _random.Random(seed)
    _region_floor(b, floor_tones or _SOIL9, seed + 5000)
    cx, cz = 16, 16
    r = blob_r or max(4, spread // 2)
    tops = []
    for _ in range(stems):
        ang = rng.uniform(0, 6.283)
        rr = rng.uniform(0, spread * 0.38)
        sx = cx + round(rr * _math9.cos(ang))
        sz = cz + round(rr * _math9.sin(ang))
        sh = int(height * rng.uniform(0.55, 0.78))
        lx = lean[0] + round(rng.uniform(-spread * 0.3,
                                         spread * 0.3))
        lz = lean[1] + round(rng.uniform(-spread * 0.3,
                                         spread * 0.3))
        lx = max(-sh, min(sh, lx))
        lz = max(-sh, min(sh, lz))
        _lean_col(b, sx, sz, 1, sh, lx, lz, 0,
                  lambda y: rng.choice(_STEM9))
        tops.append((sx + lx, sh, sz + lz))
    for (tx, ty, tz) in tops:
        _blob9(b, tx, ty + r // 2, tz, max(3, r - 1), seed + tx,
               leaf_tones, squash=squash, erode=erode)
    _blob9(b, cx + lean[0], height, cz + lean[1], r, seed + 99,
           leaf_tones, squash=squash, erode=erode)
    return b


def build_region_shrub():
    # "A generic shrub: a waist-high woody bush with many
    # thin branching stems and a full mass of green
    # leaves, rounded and unremarkable." PLACEHOLDER.
    b = Builder(24)
    _shrub9(b, 9201, 14, 11, _LEAF9)
    return b.build()


def build_region_shrub_decorative():
    # "A decorative shrub: a neatly shaped ornamental
    # bush with dense, trimmed green foliage in a tidy
    # rounded or squared form, the kind planted along
    # buildings and paths." PLACEHOLDER. Built as a
    # trimmed block: dense foliage clipped to a squared
    # form with a gently domed top, over a mulch bed —
    # deliberately geometric against the wild shrubs.
    b = Builder(24)
    _region_floor(b, [(70, 52, 34), (80, 60, 40), (62, 46, 30)],
                  9202)
    rng = _random.Random(9203)
    for z in range(7, 26):
        for x in range(7, 26):
            dx, dz = x - 16, z - 16
            corner = max(abs(dx), abs(dz))
            dome = 13 - int((dx * dx + dz * dz) / 34.0)
            for y in range(2, dome + 1):
                if corner >= 9 and y > 5:
                    continue  # clipped corners
                if rng.random() < 0.04:
                    continue  # sparse trim nicks, interior-safe
                b.set(x, y, z, rng.choice(_LEAF9_DARK))
    for (sx, sz) in ((13, 13), (19, 13), (13, 19), (19, 19),
                     (16, 16)):  # stems, hidden inside the mass
        _col(b, sx, sz, 1, 4, 0, rng.choice(_STEM9))
    return b.build()


def build_region_shrub_forest():
    # "A forest shrub: a woody understory bush with
    # irregular branching and a loose mass of green
    # leaves, growing in woodland shade." PLACEHOLDER.
    b = Builder(26)
    _shrub9(b, 9204, 16, 12, _LEAF9_DARK, erode=0.5,
            floor_tones=[(52, 44, 32), (62, 52, 38),
                         (46, 40, 28)])
    return b.build()


def build_region_shrub_forest_dense():
    # "A dense forest shrub: a thick, heavily branched
    # understory bush with a dense mass of overlapping
    # green leaves that blocks passage and sight."
    # PLACEHOLDER. Bigger, darker, barely eroded.
    b = Builder(28)
    _shrub9(b, 9205, 18, 14, _LEAF9_DARK, erode=0.12,
            stems=9, floor_tones=[(48, 40, 30), (56, 48, 36),
                                  (42, 36, 26)])
    return b.build()


def build_region_shrub_fruit():
    # "A fruiting shrub: a woody bush with green leaves
    # and clusters of small ripe fruit visible among the
    # branches." PLACEHOLDER.
    b = Builder(24)
    _shrub9(b, 9206, 14, 11, _LEAF9)
    _fruit_clusters(b, _LEAF9, [(216, 62, 46), (232, 84, 52),
                                (200, 50, 44)], 16, 9207)
    return b.build()


def build_region_shrub_plains():
    # "A plains shrub: a low, wind-shaped woody bush with
    # sparse branching and small tough leaves, adapted to
    # open grassland." PLACEHOLDER. Low, leaned hard to
    # one side by the wind, sparse olive foliage.
    b = Builder(20)
    _shrub9(b, 9208, 9, 10, [(86, 104, 44), (96, 114, 50),
                             (74, 92, 38)], erode=0.55,
            lean=(5, 1), stems=5,
            floor_tones=[(104, 90, 54), (114, 100, 60),
                         (94, 80, 48)])
    return b.build()


def build_region_shrub_swamp():
    # "A swamp shrub: a woody wetland bush with arching
    # branches and green leaves, rooted in saturated
    # muddy ground with water around its base."
    # PLACEHOLDER. Arching stems lean outward in all
    # directions over a mud floor with standing water.
    b = Builder(26)
    _region_floor(b, [(58, 50, 34), (66, 56, 40), (50, 44, 30)],
                  9209)
    rngw = _random.Random(9210)
    for _ in range(9):  # standing water patches at the base
        x, z = rngw.randrange(2, 30), rngw.randrange(2, 30)
        for (dx, dz) in _doff(rngw.choice([2, 4, 5])):
            b.set(x + dx, 1, z + dz,
                  rngw.choice([(86, 120, 124), (96, 130, 132)]))
    rng = _random.Random(9211)
    for i in range(7):  # arching stems: lean far outward
        ang = i * 6.283 / 7 + rng.uniform(-0.3, 0.3)
        sx = 16 + round(3 * _math9.cos(ang))
        sz = 16 + round(3 * _math9.sin(ang))
        sh = rng.randrange(10, 14)
        lx = round(8 * _math9.cos(ang))
        lz = round(8 * _math9.sin(ang))
        _lean_col(b, sx, sz, 1, sh, lx, lz, 0,
                  lambda y: rng.choice(_STEM9))
        _blob9(b, sx + lx, sh + 2, sz + lz, 4, 9212 + i,
               _LEAF9, squash=0.8, erode=0.4)
    _lean_col(b, 16, 16, 1, 11, 0, 0, 0,
              lambda y: rng.choice(_STEM9))  # centre stem
    _blob9(b, 16, 13, 16, 5, 9219, _LEAF9, squash=0.8,
           erode=0.4)
    return b.build()


# --- model rows: region trees -------------------------------------

_LITTER9 = [(76, 62, 38), (86, 70, 44), (64, 74, 38),
            (70, 58, 34)]


def _tree9(b, seed, trunk_h, canopy_r, leaf_tones, squash=0.72,
           erode=0.35, bark_tones=None, r2_base=5, canopy_lift=0,
           floor_tones=None):
    """A single tree on a litter floor: tapered trunk,
    canopy blob centred just above the trunk top."""
    _region_floor(b, floor_tones or _LITTER9, seed + 5000)
    _trunk9(b, 16, 16, trunk_h, seed, bark_tones or _BARK9,
            r2_base=r2_base)
    cy = trunk_h + canopy_r - 2 + canopy_lift
    _blob9(b, 16, cy, 16, canopy_r, seed + 1, leaf_tones,
           squash=squash, erode=erode)
    return cy


def build_region_tree():
    # "A generic tree: a single trunk of rough bark
    # rising to a full canopy of green leaves, ordinary
    # in proportion and form." PLACEHOLDER.
    b = Builder(40)
    _tree9(b, 9301, 20, 8, _LEAF9)
    return b.build()


def build_region_tree_dead():
    # "A dead tree: a bare trunk of gray, weathered bark
    # with leafless branches reaching upward, no foliage
    # at all." PLACEHOLDER. Gray trunk, bare branches
    # fanning up and out, two broken stubs, twig tips.
    b = Builder(44)
    _region_floor(b, [(94, 82, 58), (104, 92, 64), (84, 72, 50)],
                  9302)
    _trunk9(b, 16, 16, 24, 9303, _BARK9_GRAY)
    rng = _random.Random(9304)
    for i in range(7):  # bare branches reaching upward
        ang = i * 6.283 / 7 + rng.uniform(-0.35, 0.35)
        y0 = rng.randrange(15, 23)
        dx, dz = _math9.cos(ang), _math9.sin(ang)
        tip = _branch9(b, 16, y0, 16, dx, dz,
                       rng.randrange(7, 11), rng.randrange(4, 8),
                       _BARK9_GRAY, 9310 + i)
        _branch9(b, tip[0], tip[1], tip[2], dx, dz, 3, 2,
                 _BARK9_GRAY, 9320 + i, r2_0=0)  # twig
    for i in range(2):  # broken stubs: short and blunt
        ang = rng.uniform(0, 6.283)
        _branch9(b, 16, rng.randrange(10, 15), 16,
                 _math9.cos(ang), _math9.sin(ang), 3, 1,
                 _BARK9_GRAY, 9330 + i)
    return b.build()


def build_region_tree_evergreen():
    # "A generic evergreen tree: a straight trunk rising
    # to a conical canopy of dark green needles,
    # symmetrical and dense from base to tip."
    # PLACEHOLDER. A stacked-disc cone of needle tones,
    # ragged at the rim, over a short visible trunk.
    b = Builder(44)
    _region_floor(b, _LITTER9, 9305)
    _trunk9(b, 16, 16, 12, 9306, _BARK9)
    rng = _random.Random(9307)
    top = 38
    for y in range(6, top + 1):
        t = (y - 6) / (top - 6)
        r = 1.0 + 10.5 * (1.0 - t) ** 0.85
        for (dx, dz) in _doff(r * r):
            d2 = dx * dx + dz * dz
            if d2 > (r - 1.1) ** 2 and rng.random() < 0.3:
                continue  # ragged rim
            b.set(16 + dx, y, 16 + dz, rng.choice(_NEEDLE9))
    _col(b, 16, 16, top, top + 2, 0, (84, 64, 44))  # tip spike
    return b.build()


def build_region_tree_forest():
    # "A generic forest tree: a tall straight trunk with
    # rough bark and a broad canopy of green leaves high
    # above the forest floor." PLACEHOLDER.
    b = Builder(52)
    _tree9(b, 9308, 30, 9, _LEAF9)
    return b.build()


def build_region_tree_forest_dense():
    # "A forest tree in dense woodland: a tall trunk
    # packed close among its neighbors, its green canopy
    # merging into a continuous ceiling of leaves
    # overhead." PLACEHOLDER. The canopy is extra wide
    # and flattened, spilling past the tile edges — a
    # ceiling, not a crown.
    b = Builder(52)
    _region_floor(b, [(66, 54, 34), (74, 62, 40), (56, 66, 34)],
                  9309)
    _trunk9(b, 16, 16, 30, 9310, _BARK9)
    _blob9(b, 16, 35, 16, 13, 9311, _LEAF9_DARK, squash=0.42,
           erode=0.15)
    _blob9(b, 8, 36, 9, 8, 9312, _LEAF9_DARK, squash=0.45,
           erode=0.15)
    _blob9(b, 24, 36, 23, 8, 9313, _LEAF9_DARK, squash=0.45,
           erode=0.15)
    return b.build()


def build_region_tree_forest_other():
    # "A generic forest tree of a less common local
    # species: a single trunk with bark and a green
    # leafy canopy, ordinary proportions but not the
    # dominant species." PLACEHOLDER. Slimmer trunk and
    # a yellower-green canopy set it apart from
    # t_region_tree / t_region_tree_forest.
    b = Builder(40)
    _tree9(b, 9314, 19, 7, _LEAF9_YELLOW, r2_base=2)
    return b.build()


def build_region_tree_fruit():
    # "A fruit tree: a medium tree with a spreading green
    # canopy and visible clusters of ripe fruit hanging
    # among the leaves." PLACEHOLDER.
    b = Builder(40)
    cy = _tree9(b, 9315, 16, 9, _LEAF9, squash=0.6,
                canopy_lift=-2)
    _fruit_clusters(b, _LEAF9, [(232, 120, 40), (240, 150, 52),
                                (222, 100, 34)], 18, 9316)
    return b.build()


def build_region_tree_nut():
    # "A nut tree: a medium-to-large tree with a sturdy
    # trunk and a broad green canopy bearing clusters of
    # nuts among the leaves." PLACEHOLDER.
    b = Builder(44)
    _tree9(b, 9317, 18, 10, _LEAF9, r2_base=8)
    _fruit_clusters(b, _LEAF9, [(178, 142, 86), (164, 128, 74),
                                (192, 156, 98)], 14, 9318)
    return b.build()


def build_region_tree_shade():
    # "A shade tree: a large tree with a high,
    # wide-spreading canopy of green leaves casting deep
    # shade beneath, its trunk thick and its branches
    # broad." PLACEHOLDER. Thick trunk, thick branches
    # running out into a very wide, flat canopy.
    b = Builder(44)
    _region_floor(b, [(58, 56, 34), (66, 64, 40), (50, 50, 30)],
                  9319)
    _trunk9(b, 16, 16, 18, 9320, _BARK9, r2_base=8, r2_mid=5)
    rng = _random.Random(9321)
    for i in range(5):  # broad branches into the canopy
        ang = i * 6.283 / 5 + rng.uniform(-0.3, 0.3)
        _branch9(b, 16, 15, 16, _math9.cos(ang),
                 _math9.sin(ang), rng.randrange(8, 11), 4,
                 _BARK9, 9322 + i, r2_0=2)
    _blob9(b, 16, 22, 16, 14, 9328, _LEAF9_DARK, squash=0.4,
           erode=0.25)
    return b.build()


# --- model rows: treetops ------------------------------------------

_LEAF9_LIGHT = [(96, 140, 58), (110, 152, 66), (84, 128, 50),
                (124, 164, 76)]


def _walk9(b, pts, tones, seed):
    """Set voxels along a point list, inserting unit
    steps so the chain is 26-connected throughout."""
    rng = _random.Random(seed)
    prev = None
    for p in pts:
        if prev is None:
            b.set(p[0], p[1], p[2], rng.choice(tones))
            prev = p
            continue
        cur = list(prev)
        while tuple(cur) != tuple(p):
            for i in range(3):
                if cur[i] < p[i]:
                    cur[i] += 1
                elif cur[i] > p[i]:
                    cur[i] -= 1
            b.set(cur[0], cur[1], cur[2], rng.choice(tones))
        prev = p


def build_treetop():
    # "The upper branches of a leafy tree: a cluster of
    # spreading branches thick with light-green leaves
    # forming a loose perch platform high in the canopy.
    # Gaps between the branches show the ground far
    # below." A branch skeleton radiating from a central
    # knot, leaf blobs laid over it as a loose, pitted
    # platform with a gap at the very centre.
    b = Builder(20)
    rng = _random.Random(9402)
    for y in (2, 3):  # central knot the branches grow from
        for (dx, dz) in _doff(5):
            b.set(16 + dx, y, 16 + dz, rng.choice(_BARK9))
    for i in range(6):
        ang = i * 6.283 / 6 + rng.uniform(-0.25, 0.25)
        _branch9(b, 16, 3, 16, _math9.cos(ang),
                 _math9.sin(ang), rng.randrange(9, 12), 2,
                 _BARK9, 9403 + i)
    for i in range(4):  # ring of leaf blobs — centre gap
        ang = i * 6.283 / 4 + 0.4
        cx = 16 + round(7 * _math9.cos(ang))
        cz = 16 + round(7 * _math9.sin(ang))
        _blob9(b, cx, 8, cz, 6, 9410 + i, _LEAF9_LIGHT,
               squash=0.5, erode=0.45)
    _blob9(b, 16, 6, 16, 5, 9415, _LEAF9_LIGHT, squash=0.5,
           erode=0.45)
    return b.build()


def build_treetop_dead():
    # "The bare upper branches of a dead tree: a cluster
    # of leafless brown-gray branches spreading into a
    # sparse perch, the bark peeling and the wood dry and
    # weathered." Branches and twigs only — no foliage.
    b = Builder(20)
    rng = _random.Random(9416)
    for y in (2, 3):
        for (dx, dz) in _doff(5):
            b.set(16 + dx, y, 16 + dz, rng.choice(_BARK9_GRAY))
    peel = _BARK9_GRAY + [(168, 160, 148)]  # peeling pale bark
    for i in range(7):
        ang = i * 6.283 / 7 + rng.uniform(-0.3, 0.3)
        dx, dz = _math9.cos(ang), _math9.sin(ang)
        tip = _branch9(b, 16, 3, 16, dx, dz,
                       rng.randrange(9, 13), rng.randrange(2, 5),
                       peel, 9417 + i)
        _branch9(b, tip[0], tip[1], tip[2], dx, dz, 3, 2,
                 peel, 9430 + i, r2_0=0)  # twig fork
        _branch9(b, tip[0], tip[1], tip[2], -dz, dx, 3, 1,
                 peel, 9440 + i, r2_0=0)
    return b.build()


def build_treetop_evergreen():
    # "The upper branches of an evergreen tree: dense
    # boughs of dark green needles forming a thick,
    # springy perch near the top of the conifer. The
    # needle-covered branches pack tightly enough to
    # almost stand on." A dense needle mat: stacked
    # discs doming gently, branch cores underneath.
    b = Builder(16)
    rng = _random.Random(9450)
    for y, r in ((0, 7), (1, 9)):  # branch cores below
        for (dx, dz) in _doff(r * r):
            b.set(16 + dx, y, 16 + dz, rng.choice(_BARK9))
    for i, (y, r) in enumerate(((2, 12), (3, 12), (4, 11),
                                (5, 10), (6, 9), (7, 7),
                                (8, 5))):
        for (dx, dz) in _doff(r * r):
            d2 = dx * dx + dz * dz
            if d2 > (r - 1) ** 2 and rng.random() < 0.22:
                continue  # ragged rim
            b.set(16 + dx, y, 16 + dz, rng.choice(_NEEDLE9))
    return b.build()


def build_treetop_giant_fern():
    # "The top of an unearthly gigantic fern: enormous
    # arching fronds in an alien red hue spreading from
    # a central crown, their divided leaflets forming a
    # precarious perch. Each frond is as long as a tree
    # branch." Eight arching fronds walk out from the
    # crown, rise, and droop; leaflets run along both
    # sides of each spine, lengths alternating for the
    # divided, serrated read.
    b = Builder(20)
    rng = _random.Random(9460)
    spine_t = [(128, 48, 40), (116, 42, 36)]
    leaf_t = [(186, 72, 58), (204, 88, 66), (168, 60, 50),
              (220, 104, 76)]
    for y in (2, 3, 4):  # the crown
        for (dx, dz) in _doff(9 if y < 4 else 4):
            b.set(16 + dx, y, 16 + dz,
                  rng.choice([(110, 40, 34), (96, 34, 30)]))
    for k in range(8):
        ang = k * 6.283 / 8 + rng.uniform(-0.15, 0.15)
        ca, sa = _math9.cos(ang), _math9.sin(ang)
        L = 15
        pts = []
        for i in range(L + 1):
            x = 16 + round(i * ca)
            z = 16 + round(i * sa)
            y = 4 + round(6.5 * _math9.sin(0.55 * _math9.pi
                                           * i / L)) \
                - round(max(0, i - 11) * 0.8)
            pts.append((x, y, z))
        _walk9(b, pts, spine_t, 9461 + k)
        px, pz = -sa, ca  # perpendicular
        for i in range(2, L):
            li = 2 + round(3.5 * _math9.sin(_math9.pi * i / L))
            for sgn in (1, -1):
                for j in range(1, li + 1):
                    if j == li and (i + (sgn > 0)) % 2 == 0:
                        continue  # serrated tips
                    x = pts[i][0] + round(px * j * sgn)
                    z = pts[i][2] + round(pz * j * sgn)
                    y = pts[i][1] - (1 if j >= 4 else 0)
                    b.set(x, y, z, leaf_t[(i + j) % len(leaf_t)])
    return b.build()


# --- model rows: fungus colony --------------------------------------

def build_fungus_colony():
    # "A large mound of dark organic matter completely
    # molded over with fungus: a lumpy gray-dark pile
    # whose top sprouts dense clusters of mundane
    # mushroom caps in assorted sizes, their stems pale
    # and crowded. The surface between caps is fuzzy
    # with mold growth, damp and soft."
    b = Builder(20)
    heights = _mound_heights(9, 15, 9470, power=1.5,
                             wobble=0.09)
    tops = _tops(heights)
    dark = [(74, 70, 66), (82, 78, 72), (66, 62, 60),
            (90, 84, 78)]

    def cf(x, y, z, surface, _tops_):
        hsh = _h(9471, x, y, z) % 100
        if surface:
            if hsh < 16:  # fuzzy mold patches
                return (150, 152, 138)
            if _vnoise(x, z, 7, 9472) > 0.62:  # damp patches
                return (54, 52, 50)
        return dark[hsh % len(dark)]
    _fill_tops(b, tops, cf)
    rng = _random.Random(9473)
    spots = [(x, z) for (x, z), t in tops.items() if t >= 3]
    rng.shuffle(spots)
    chosen = []
    for (x, z) in spots:  # spaced-out mushroom clusters
        if all((x - a) ** 2 + (z - c) ** 2 >= 9
               for (a, c) in chosen):
            chosen.append((x, z))
        if len(chosen) >= 24:
            break
    cap_t = [(150, 120, 90), (168, 138, 102), (138, 108, 80)]
    for (x, z) in chosen:
        top = tops[(x, z)]
        size = rng.choice([1, 1, 2, 2, 3])
        sh = size + rng.randrange(1, 3)  # stem height
        for y in range(top, top + sh):
            b.set(x, y, z, (198, 190, 170))
        for (dx, dz) in _doff(size * size):  # cap
            b.set(x + dx, top + sh, z + dz, rng.choice(cap_t))
        if size > 1:  # gill disc under the cap rim
            for (dx, dz) in _doff((size - 1) ** 2):
                b.set(x + dx, top + sh - 1, z + dz,
                      (122, 102, 78))
    return b.build()


# batch 9 registrations
TEXTURE_BUILDERS.update({
    "t_gelatinous_groundcover": (9, tex_gelatinous_groundcover),
    "t_grass_grazed": (9, tex_grass_grazed),
    "t_region_grass": (9, tex_region_grass),
    "t_region_groundcover": (9, tex_region_groundcover),
    "t_region_groundcover_barren": (9,
                                    tex_region_groundcover_barren),
    "t_region_groundcover_forest": (9,
                                    tex_region_groundcover_forest),
    "t_region_groundcover_swamp": (9,
                                   tex_region_groundcover_swamp),
    "t_region_groundcover_urban": (9,
                                   tex_region_groundcover_urban),
    "t_region_soil": (9, tex_region_soil),
})

BUILDERS.update({
    "t_region_shrub": (9, build_region_shrub),
    "t_region_shrub_decorative": (9,
                                  build_region_shrub_decorative),
    "t_region_shrub_forest": (9, build_region_shrub_forest),
    "t_region_shrub_forest_dense": (9,
                                    build_region_shrub_forest_dense),
    "t_region_shrub_fruit": (9, build_region_shrub_fruit),
    "t_region_shrub_plains": (9, build_region_shrub_plains),
    "t_region_shrub_swamp": (9, build_region_shrub_swamp),
    "t_region_tree": (9, build_region_tree),
    "t_region_tree_dead": (9, build_region_tree_dead),
    "t_region_tree_evergreen": (9, build_region_tree_evergreen),
    "t_region_tree_forest": (9, build_region_tree_forest),
    "t_region_tree_forest_dense": (9,
                                   build_region_tree_forest_dense),
    "t_region_tree_forest_other": (9,
                                   build_region_tree_forest_other),
    "t_region_tree_fruit": (9, build_region_tree_fruit),
    "t_region_tree_nut": (9, build_region_tree_nut),
    "t_region_tree_shade": (9, build_region_tree_shade),
    "t_treetop": (9, build_treetop),
    "t_treetop_dead": (9, build_treetop_dead),
    "t_treetop_evergreen": (9, build_treetop_evergreen),
    "t_treetop_giant_fern": (9, build_treetop_giant_fern),
    "t_fungus_colony": (9, build_fungus_colony),
})

# The t_region_* terrain rows are region-setting pseudo-
# defs, exactly like batch 8's f_region_*: placeholder-
# grade, flagged into the manifest by generate.py.
PLACEHOLDER_IDS.update({
    "t_region_grass", "t_region_groundcover",
    "t_region_groundcover_barren", "t_region_groundcover_forest",
    "t_region_groundcover_swamp", "t_region_groundcover_urban",
    "t_region_soil", "t_region_shrub", "t_region_shrub_decorative",
    "t_region_shrub_forest", "t_region_shrub_forest_dense",
    "t_region_shrub_fruit", "t_region_shrub_plains",
    "t_region_shrub_swamp", "t_region_tree", "t_region_tree_dead",
    "t_region_tree_evergreen", "t_region_tree_forest",
    "t_region_tree_forest_dense", "t_region_tree_forest_other",
    "t_region_tree_fruit", "t_region_tree_nut",
    "t_region_tree_shade",
})


# ---------------------------------------------------------------- batch 10
# STRUCTURAL TERRAIN — walls & floors, fences & gates, ramps
# & stairs. Scope derived from the entity table (entities.md)
# alone: of the 85 terrain defs still unresolved after batch
# 9, this batch takes the wall/floor/window/door rows, the
# fence/gate rows, and the slope/stair rows.
#
# Borderline calls (recorded here, per the standing rule):
#  IN (a): t_paper_hard — the sibling wasp-paper wall of
#    t_paper_brood (named in the batch brief); t_canvas_roof
#    and t_dirt_isherwood_player_spawnpoint — horizontal
#    surface coverings (roof / bare ground) with no themed
#    set claiming them, so they land with the floors.
#  IN (b): t_portcullis — a gateway grate is a gate.
#  OUT: t_gates_boom_barrier — despite the id, its
#    description is a control PEDESTAL (a machine single,
#    later batch), not a fence/gate structure.
#  OUT (themed sets stay whole — the same rule that keeps
#    t_vitrified_floor out of the floors): the vitrified set
#    (wall/floor/fence/stairs rows included), the nether set
#    (t_nether_glass_wall/floors, t_nether_basalt),
#    t_nl_broken_metal_floor + t_nl_mist (nl set),
#    t_nm_cartilage + t_nm_floor_bone (nm floors), the
#    warped/folded set (t_wall_warped, t_floor_warped,
#    t_warped_roof, t_folded_wall, t_unfolded_wall), and
#    the sunken-helicopter set (floor/roof rows included).
#  OUT: t_floor_brood_fake + t_open_air* — voids: no
#    surface exists to author; not floors in any
#    renderable sense.
#
# Geometry conventions: walls run along x with the front
# face at high z (the model's facing), full storey height
# (32). Fences/gates are waist-high lines along x at z~15.
# Ramps ascend toward the back (-z) for the "up" defs; the
# "down" defs are the mirror (descending toward the back),
# with the high/low band and the flat lip position
# carrying the rest of the distinction.

import math as _math10
import random as _random10

_BARK10_RIDGE = [(128, 106, 80), (138, 116, 88), (120, 98, 74)]
_BARK10_MID = [(104, 82, 58), (96, 76, 54), (112, 90, 64)]
_BARK10_FURROW = [(62, 46, 32), (70, 52, 36), (56, 42, 28)]
_BARK10_FRESH = [(198, 166, 122), (188, 156, 112), (208, 176, 132)]
_WOOD10 = [(124, 98, 66), (114, 88, 58), (134, 106, 72)]
_WOOD10_DARK = [(100, 78, 52), (92, 70, 46), (108, 84, 56)]
_STEEL10 = [(140, 146, 152), (150, 156, 162), (130, 136, 142)]
_STEEL10_DARK = [(84, 88, 94), (74, 78, 84), (94, 98, 104)]
_EARTH10 = [(116, 92, 62), (108, 84, 56), (124, 100, 68)]
_EARTH10_DARK = [(88, 68, 46), (80, 62, 42), (96, 74, 50)]


def _bark10_tone(x, y, seed):
    """Vertical bark furrows: a sine ridge pattern across x,
    warped by fbm so the furrows wander as they climb."""
    warp = _fbm(x, y, seed) * 4.0
    v = _math10.sin((x + warp) * 2 * _math10.pi / 5.0)
    if v > 0.3:
        pal = _BARK10_RIDGE
    elif v < -0.3:
        pal = _BARK10_FURROW
    else:
        pal = _BARK10_MID
    return _pick(pal, seed, x, y)


def _wall10(b, z0, z1, tone_fn, top_jitter=0, seed=0):
    """A full-height wall slab along x between z0..z1.
    tone_fn(x, y, z, is_face) -> colour."""
    rng = _random10.Random(seed)
    tops = {}
    for x in range(32):
        tops[x] = 31 - (rng.randrange(top_jitter + 1)
                        if top_jitter else 0)
    for x in range(32):
        for y in range(0, tops[x] + 1):
            for z in range(z0, z1 + 1):
                face = z in (z0, z1)
                b.set(x, y, z, tone_fn(x, y, z, face))


def build_bark_wall_chipped():
    # "A solid wall formed from the bark of a massive tree
    # trunk: vertical sheets of rough brown bark with deep
    # ridges and furrows... Chunks have been broken away in
    # places, exposing paler fresh wood and leaving chipped,
    # splintered notches along its face."
    b = Builder(32)

    def tone(x, y, z, face):
        if face:
            return _bark10_tone(x, y, 10101)
        return _pick(_BARK10_FURROW, 10102, x, y, z)
    _wall10(b, 12, 19, tone, top_jitter=1, seed=10103)
    # Chips: bite shallow notches out of the faces; the cell
    # behind each removed face cell becomes pale fresh wood.
    rng = _random10.Random(10104)
    chips = [(5, 9, 19), (13, 22, 19), (21, 5, 19), (27, 16, 19),
             (9, 14, 12), (24, 26, 12), (17, 29, 19)]
    for (cx, cy, fz) in chips:
        r = rng.choice([1, 1, 2])
        for dy in range(-r, r + 1):
            for dx in range(-r, r + 1):
                if dx * dx + dy * dy > r * r + 1:
                    continue
                x, y = cx + dx, cy + dy
                if not (0 <= x < 32 and 0 <= y < 32):
                    continue
                b.cells.pop((x, y, fz), None)
                behind = fz - 1 if fz == 19 else fz + 1
                if (x, y, behind) in b.cells:
                    b.cells[(x, y, behind)] = _pick(
                        _BARK10_FRESH, 10105, x, y)
    # Two splintered notches bitten out of the top edge.
    for (x0, depth) in ((11, 3), (25, 2)):
        for x in range(x0, x0 + 2):
            for y in range(32 - depth, 32):
                for z in range(12, 20):
                    b.cells.pop((x, y, z), None)
    return b.build()


def build_bark_wall_broken():
    # "A wall of thick tree bark... now almost completely
    # destroyed: most of the span has collapsed away, leaving
    # jagged torn edges, splintered bark slabs leaning at
    # angles, and gaps you can see through. Only a crumbling
    # stub of the original solid wall remains standing."
    b = Builder(32)
    rng = _random10.Random(10111)
    # A continuous rubble bed along the wall line (y=0, with
    # y=1 chunks) — debris where the wall fell; it also keeps
    # every piece of the ruin in one connected component.
    for x in range(32):
        for z in range(12, 20):
            if z in (14, 15, 16, 17) or rng.random() < 0.55:
                b.set(x, 0, z, _bark10_tone(x, 0, 10112))
        if rng.random() < 0.4:
            z = rng.randrange(13, 19)
            b.set(x, 1, z, _bark10_tone(x, 1, 10112))
    # The standing stub (left end), jagged torn top and edge.
    for x in range(0, 9):
        h = [11, 12, 10, 9, 10, 8, 7, 5, 3][x]
        for y in range(0, h):
            for z in range(12, 20):
                face = z in (12, 19)
                c = (_bark10_tone(x, y, 10113) if face else
                     _pick(_BARK10_FURROW, 10114, x, y, z))
                b.set(x, y, z, c)
    # A splintered slab leaning against the stub: a stepped
    # diagonal plane from the ground at x~15 up to the stub.
    for t in range(0, 9):
        x = 15 - t
        y = t
        for z in range(13, 19):
            for k in range(0, 2):
                b.set(x - k, y, z, _bark10_tone(x, y, 10115))
                b.set(x - k, y + 1, z, _bark10_tone(x, y, 10115))
    # A fallen slab lying tilted on the rubble at the right:
    # near edge on the bed, far edge propped two voxels up.
    for x in range(19, 29):
        for z in range(12, 20):
            lift = 2 if z >= 17 else (1 if z >= 15 else 0)
            b.set(x, 1 + lift, z, _bark10_tone(x, z, 10116))
            if lift:
                b.set(x, lift, z, _pick(_BARK10_MID, 10117, x, z))
    # Splinters: thin bark shards lying on the bed.
    for (sx, sz, ln) in ((11, 14, 4), (17, 17, 3), (26, 13, 4)):
        for i in range(ln):
            b.set(sx + i, 1, sz, _pick(_BARK10_MID, 10118, sx, i))
    return b.build()


def build_fungus_wall_transformed():
    # "A solid wall grown entirely from fungus: fungal
    # matter packed thickly and tightly into a rigid, stiff
    # barrier with a dark gray, leathery surface. Fused
    # mycelium strands and flattened fruiting growths
    # texture the face."
    b = Builder(32)
    base = [(74, 72, 68), (66, 64, 60), (82, 80, 74), (70, 68, 62)]

    def tone(x, y, z, face):
        return _pick(base, 10121, x, y, z if not face else 0)
    _wall10(b, 12, 19, tone, top_jitter=1, seed=10122)
    # Fused mycelium strands: pale wandering verticals down
    # both faces.
    rng = _random10.Random(10123)
    for fz in (19, 12):
        for s in range(7):
            x = rng.randrange(2, 30)
            for y in range(31, -1, -1):
                b.set(x, y, fz, (148, 144, 134))
                if rng.random() < 0.3:
                    b.set(x + rng.choice([-1, 1]), y, fz,
                          (138, 134, 124))
                x += rng.choice([-1, 0, 0, 1])
                x = max(0, min(31, x))
    # Flattened fruiting growths: shelf discs proud of the
    # faces.
    for (cx, cy, fz, dz) in ((8, 12, 20, 1), (19, 21, 20, 1),
                             (26, 7, 20, 1), (13, 17, 11, -1),
                             (24, 27, 11, -1)):
        for dx in range(-3, 4):
            w = 3 - abs(dx)
            for dy in range(0, w + 1):
                b.set(cx + dx, cy + dy, fz,
                      _pick([(112, 102, 90), (104, 94, 82)],
                            10124, cx + dx, cy + dy))
    return b.build()


def build_paper_brood():
    # "A wasp-nest paper wall: a huge wall of ambiguous
    # pulpy matter in off-white, its surface lumpy and
    # fibrous like chewed wood pulp, coated in patches of
    # sticky, glossy wasp saliva. Fragile and soft."
    b = Builder(32)
    pulp = [(206, 196, 176), (196, 184, 160), (216, 206, 188),
            (188, 176, 152)]
    gloss = [(234, 226, 202), (228, 218, 192)]
    patches = [(7, 10), (20, 22), (27, 6)]
    for x in range(32):
        for y in range(32):
            bump_f = 1 if _fbm(x, y, 10131) > 0.60 else 0
            bump_b = 1 if _fbm(x, y, 10132) > 0.62 else 0
            zf, zb = 19 + bump_f, 13 - bump_b
            for z in range(zb, zf + 1):
                c = _pick(pulp, 10133, x, y, z)
                if z in (zb, zf):
                    for (px, py) in patches:
                        if (x - px) ** 2 + (y - py) ** 2 <= 10:
                            c = _pick(gloss, 10134, x, y)
                b.set(x, y, z, c)
    # Two shallow dents where the soft wall has been pushed.
    for (cx, cy, fz) in ((14, 26, 20), (24, 14, 12)):
        for dy in range(-1, 2):
            for dx in range(-1, 2):
                b.cells.pop((cx + dx, cy + dy, fz), None)
    return b.build()


def build_paper_hard():
    # "A layered paper wall hardened against the elements:
    # thick strata of tree pulp and wasp saliva compressed
    # into a tough dark-gray barrier, its face showing
    # laminated fibrous layers like coarse papier-mache
    # concrete."
    b = Builder(32)
    bands = [(98, 96, 94), (84, 82, 80)]

    def tone(x, y, z, face):
        c = bands[(y // 3) % 2]
        if _h(10141, x, y, z) % 11 == 0:
            c = (122, 118, 112)  # fibrous fleck
        elif _h(10142, x, y, z) % 7 == 0:
            c = _shade3(c, 0.88)
        return c
    _wall10(b, 12, 20, tone, top_jitter=0, seed=10143)
    return b.build()


_ROOT10 = [(104, 80, 52), (92, 70, 44), (116, 92, 60),
           (98, 74, 48)]
_ROOT10_TIP = [(130, 118, 66), (122, 110, 60)]


def _root_row(b, cy, seed, r2=4):
    """A thick horizontal root across the tile at height cy,
    in the z 14..17 plane."""
    for x in range(32):
        for (dy, dz) in _disc(r2):
            b.set(x, cy + dy, 15 + dz,
                  _pick(_ROOT10, seed, x, cy + dy))


def _root_col(b, cx, seed, r2=4):
    """A thick vertical root up the tile at column cx."""
    for y in range(32):
        for (dx, dz) in _disc(r2):
            b.set(cx + dx, y, 15 + dz,
                  _pick(_ROOT10, seed, cx + dx, y))


def build_bramble_door_c():
    # "A dense tangle of thick brown roots woven across a
    # large hole, forming a closed barrier door. The roots
    # twist over and under each other like a wicker mat of
    # living wood, with small gaps between them and fresh
    # root tips curling at the edges."
    b = Builder(32)
    for i, cy in enumerate((2, 7, 12, 17, 22, 27, 30)):
        _root_row(b, cy, 10151 + i)
    for i, cx in enumerate((3, 9, 15, 21, 27)):
        _root_col(b, cx, 10161 + i)
    # Fresh tips curling at the rim: pale hooks reaching
    # inward from the top and side edges.
    rng = _random10.Random(10171)
    for (x, y, dx, dy) in ((1, 30, 1, -1), (30, 29, -1, -1),
                           (2, 4, 1, 1), (29, 8, -1, 1),
                           (15, 31, 0, -1), (22, 1, 0, 1)):
        for t in range(3):
            b.set(x + dx * t, y + dy * t, 15,
                  _pick(_ROOT10_TIP, 10172, x, t))
            b.set(x + dx * t, y + dy * t, 16,
                  _pick(_ROOT10, 10173, x, t))
    return b.build()


def build_bramble_door_o():
    # "A tangle of thick brown roots pulled apart to either
    # side of a large dark hole, like curtains of living
    # wood drawn open. The twisted roots bunch up along the
    # rim of the opening, leaving the passage clear."
    b = Builder(32)
    rng = _random10.Random(10181)
    # Bunched curtains at both sides: dense root tangles.
    for side in (0, 1):
        x0 = 0 if side == 0 else 25
        for x in range(x0, x0 + 7):
            for y in range(32):
                for z in range(13, 19):
                    if rng.random() < 0.72:
                        b.set(x, y, z, _pick(_ROOT10, 10182,
                                             x, y, z))
        # solid core strands so the bunch is one mass
        for cx in (x0 + 1, x0 + 3, x0 + 5):
            _root_col(b, cx, 10183 + cx, r2=3)
        for cy in (5, 13, 21, 28):
            for x in range(x0, x0 + 7):
                for (dy, dz) in _disc(3):
                    b.set(x, cy + dy, 15 + dz,
                          _pick(_ROOT10, 10184, x, cy))
    # The rim bunch across the top, sagging over the hole.
    for x in range(32):
        sag = 1 if 9 <= x <= 22 else 0
        for y in range(28 - sag, 32):
            for z in range(13, 19):
                if z in (14, 15, 16, 17) or rng.random() < 0.6:
                    b.set(x, y, z, _pick(_ROOT10, 10185, x, y, z))
    # Root tips curling at the bottom corners of the bunches.
    for (x, dx) in ((7, 1), (24, -1)):
        for t in range(3):
            b.set(x + dx * t, t, 15, _pick(_ROOT10_TIP, 10186, x, t))
            b.set(x + dx * t, t, 16, _pick(_ROOT10, 10187, x, t))
    return b.build()


def build_reinforced_glass_lab():
    # "A reinforced glass wall panel: a thick pane of clear
    # glass with a grid of thin metal wires embedded
    # throughout it, visible as a fine mesh inside the
    # glass. The pane sits in a laboratory wall frame."
    b = Builder(32)
    frame = [(168, 172, 176), (158, 162, 166), (178, 182, 186)]
    # Frame: posts and rails, z 13..18.
    for x in list(range(0, 3)) + list(range(29, 32)):
        for y in range(32):
            for z in range(13, 19):
                b.set(x, y, z, _pick(frame, 10191, x, y, z))
    for y in list(range(0, 3)) + list(range(29, 32)):
        for x in range(32):
            for z in range(13, 19):
                b.set(x, y, z, _pick(frame, 10192, x, y, z))
    # Pane with the embedded wire grid showing through.
    glass = [(176, 208, 218), (168, 200, 212)]
    wire = (108, 126, 136)
    for x in range(3, 29):
        for y in range(3, 29):
            for z in (15, 16):
                if x % 5 == 3 or y % 5 == 3:
                    b.set(x, y, z, wire)
                else:
                    b.set(x, y, z, _pick(glass, 10193, x, y))
    return b.build()


def build_window_boarded_shutters_closed():
    # "A window with makeshift shutters, closed: a glass
    # window in a frame, covered by a heavy shutter of
    # brown wooden planks bolted into the frame, with a
    # thick wooden bar across the inside holding it shut."
    b = Builder(32)
    # Wooden window frame in a shallow wall reveal.
    for x in list(range(0, 4)) + list(range(28, 32)):
        for y in range(32):
            for z in range(12, 20):
                b.set(x, y, z, _pick(_WOOD10_DARK, 10201, x, y, z))
    for y in list(range(0, 4)) + list(range(28, 32)):
        for x in range(32):
            for z in range(12, 20):
                b.set(x, y, z, _pick(_WOOD10_DARK, 10202, x, y, z))
    # A sill protruding at the front bottom.
    for x in range(2, 30):
        for z in range(20, 22):
            b.set(x, 2, z, _pick(_WOOD10_DARK, 10203, x, z))
    # The glass, dark behind the shutter.
    for x in range(4, 28):
        for y in range(4, 28):
            c = (58, 72, 84)
            if _h(10204, x, y) % 13 == 0:
                c = (84, 100, 112)
            b.set(x, y, 14, c)
    # The shutter: vertical planks bolted over the glass.
    for x in range(5, 27):
        if (x - 5) % 5 == 4:
            continue  # hairline gap between planks
        tone = _WOOD10[(x // 5) % len(_WOOD10)]
        for y in range(3, 29):
            for z in (17, 18):
                b.set(x, y, z, _shade3(tone, 0.92 + 0.08 *
                                       ((_h(10205, x, y) % 5) / 4)))
    # Bolts: dark heads proud of the shutter face.
    for (bx, by) in ((7, 6), (7, 25), (15, 6), (15, 25),
                     (23, 6), (23, 25), (11, 15), (19, 15)):
        b.set(bx, by, 19, (42, 38, 34))
    # The thick bar across the inside (back face), its
    # ends socketed into the frame posts.
    for x in range(3, 29):
        for y in range(14, 17):
            for z in (10, 11):
                b.set(x, y, z, _pick(_WOOD10_DARK, 10206, x, y))
    for x in (8, 23):
        for y in range(11, 20):
            b.set(x, y, 11, _pick(_WOOD10_DARK, 10207, x, y))
    return b.build()


# --- texture rows (a): floors and floor-like surfaces ---------

def tex_barkfloor():
    # "A floor surface of solid tree bark: overlapping
    # plates of rough brown bark with deep longitudinal
    # furrows, cracks, and ridges... dark umber in the
    # crevices to weathered gray-brown on the raised
    # ridges." (t_barkfloor_noroof's row is word-identical;
    # both ids register this builder.)
    base = (56, 42, 30)
    p = _TPaint()

    def fn(x, z):
        warp = _fbm(x, z, 10211) * 4.0
        v = _math10.sin((x + warp) * 2 * _math10.pi / 6.0)
        if v > 0.3:
            c = _pick(_BARK10_RIDGE, 10212, x, z)
        elif v < -0.3:
            c = _pick(_BARK10_FURROW, 10212, x, z)
        else:
            c = _pick(_BARK10_MID, 10212, x, z)
        # plate-end cracks across the furrows
        crack = (z + (_h(10213, x // 8) % 5)) % 11
        if crack == 0:
            c = _shade3(c, 0.55)
        return c
    p.fill(fn)
    return p.rows(), base


def tex_brick_floor():
    # "A floor of tightly placed fired-clay bricks in a
    # regular running bond, pale reddish terracotta tones
    # (light_red) with gray mortar lines... slight per-brick
    # height variation, worn edges, minor color variation."
    base = (118, 114, 106)
    mortar = (168, 164, 156)
    bricks = [(188, 120, 96), (178, 110, 88), (196, 128, 104),
              (170, 104, 84), (184, 116, 92)]
    p = _TPaint()

    def fn(x, z):
        course = z // 4
        if z % 4 == 3:
            return _shade3(mortar, 0.92 + 0.08 *
                           ((_h(10221, x, z) % 5) / 4))
        off = 4 if course % 2 else 0
        if (x + off) % 8 == 7:
            return _shade3(mortar, 0.92 + 0.08 *
                           ((_h(10221, x, z) % 5) / 4))
        bid = (x + off) // 8 + course * 4
        c = bricks[_h(10222, bid) % len(bricks)]
        n = _pnoise(x, z, 32, 10223)
        return _shade3(c, 0.94 + 0.10 * n)
    p.fill(fn)
    return p.rows(), base


def tex_broken_metal_floor():
    # "A metal floor plate surface, pale cyan-gray steel,
    # cratered and ruptured by a heavy impact: the center
    # is dished inward with torn, curled metal edges, radial
    # cracks, scorch-darkened patches, and scattered dents.
    # The surrounding plating is buckled and uneven."
    base = (96, 106, 110)
    plate = [(158, 172, 176), (150, 164, 168), (166, 180, 184)]
    p = _field((150, 164, 168), (166, 180, 184), 10231,
               speckle=(138, 152, 156), speckle_amt=0.35)
    # panel seams + rivets
    for i in range(32):
        for s in (0, 16):
            p.set(s, i, (110, 122, 126))
            p.set(i, s, (110, 122, 126))
    for (rx, rz) in ((2, 2), (14, 2), (18, 2), (30, 2), (2, 14),
                     (2, 18), (2, 30), (14, 30), (30, 30),
                     (30, 14), (18, 30), (30, 18)):
        p.set(rx, rz, (96, 108, 112))
    rng = _random10.Random(10232)
    for _ in range(90):  # dents and scuffs
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (128, 140, 144))

    # One irregular rupture, not a circular target: the
    # radius varies with angle, the bowl is deep gray-blue
    # rather than a black disc, and a torn gash runs from
    # the crater to one corner. (Round 1's neat circular
    # crater + second mini-crater tiled into a polka-dot
    # grid at 3x3 — batch-10 QA round 1.)
    cx, cz = 12, 10
    for dz in range(-11, 12):
        for dx in range(-11, 12):
            d = _math10.sqrt(dx * dx + dz * dz)
            a = _math10.atan2(dz, dx)
            r = 6.0 + 1.8 * _math10.sin(3 * a + 1.7) \
                + 1.2 * _math10.sin(7 * a + 0.4)
            if d > r + 0.5:
                continue
            x, z = cx + dx, cz + dz
            if d < r - 1.2:  # dished, scorched bowl
                t = 1.0 - d / max(1.0, r)
                c = _lerp3((110, 118, 122), (56, 58, 62),
                           0.30 + 0.55 * t)
                if _h(10233, x, z) % 5 == 0:
                    c = (40, 38, 40)  # scorch blotch
                p.set(x, z, c)
            else:  # torn bright rim
                if _h(10234, x, z) % 3:
                    p.set(x, z, (198, 208, 212))
    for a in (0.4, 1.5, 2.6, 3.8, 5.3):  # radial cracks
        for t in range(1, 12):
            x = int(round(cx + t * _math10.cos(a)))
            z = int(round(cz + t * _math10.sin(a)))
            p.set(x, z, (58, 60, 64))
    # the torn gash, running off toward the corner
    for t in range(0, 15):
        x, z = 16 + t, 15 + t
        if x > 30 or z > 30:
            break
        p.set(x, z, (52, 54, 58))
        p.set(x + 1, z, (188, 198, 202))
        if t % 3 == 0:
            p.set(x, z + 1, (70, 74, 78))
    # a soft dented scorch patch instead of a second hole
    p.disc(28, 4, 2.6, (104, 110, 114))
    p.disc(28, 4, 1.4, (88, 94, 98))
    return p.rows(), base


def tex_canvas_roof():
    # "A roof surface of stretched blue canvas fabric: taut
    # cloth panels with visible seams and stitching, slight
    # sag between supports, and a matte woven texture with
    # faded patches."
    base = (52, 74, 110)
    p = _TPaint()

    def fn(x, z):
        c = _lerp3((86, 118, 168), (96, 128, 176),
                   _fbm(x, z, 10241))
        faded = _fbm(x, z, 10242)
        if faded > 0.58:  # sun-faded patches
            c = _lerp3(c, (148, 166, 192),
                       min(0.6, (faded - 0.58) * 2.2))
        sag = 1.0 - 0.10 * _math10.sin(
            _math10.pi * (x % 8) / 8.0)  # sag between seams
        c = _shade3(c, sag)
        if (x + z) % 2:  # woven checker
            c = _shade3(c, 0.97)
        if x % 8 == 0:  # seam
            c = (60, 88, 130)
        elif x % 8 == 1 and z % 2 == 0:  # stitching dashes
            c = (156, 176, 204)
        return c
    p.fill(fn)
    return p.rows(), base


def tex_dirt_isherwood():
    # "Bare dirt ground: fine brown soil, loose and slightly
    # clumpy, with small stones, root fragments, and faint
    # darker patches of moisture."
    base = (92, 70, 46)
    p = _field((124, 98, 64), (102, 80, 50), 10251,
               speckle=(136, 110, 74), speckle_amt=0.3)
    rng = _random10.Random(10252)
    for _ in range(4):  # moisture patches
        x, z = rng.randrange(32), rng.randrange(32)
        p.disc(x, z, rng.choice([2.4, 3.2]), (84, 64, 42))
    for _ in range(42):  # small stones
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, _pick([(142, 136, 126), (128, 122, 112)],
                          10253, x, z))
    for _ in range(14):  # root fragments: short dark dashes
        x, z = rng.randrange(30), rng.randrange(30)
        dx, dz = rng.choice([(1, 0), (0, 1)])
        for t in range(rng.choice([2, 3])):
            p.set(x + dx * t, z + dz * t, (70, 54, 36))
    return p.rows(), base


# --- fences & gates --------------------------------------------

def _fence_posts(b, seed):
    """End posts for a fence/gate line along x at z 14..16."""
    for x in list(range(1, 4)) + list(range(28, 31)):
        for y in range(16):
            for z in range(14, 17):
                b.set(x, y, z, _pick(_WOOD10_DARK, seed, x, y, z))


def build_fence():
    # "A wooden picket fence: vertical brown wooden slats
    # with pointed tops, evenly spaced and nailed to two
    # horizontal rails, standing about waist height."
    b = Builder(20)
    # rails on the back of the line
    for y in (5, 6, 11, 12):
        for x in range(32):
            b.set(x, y, 14, _pick(_WOOD10, 10261, x, y))
    # slats: 3-wide pickets with 2-wide gaps, pointed tops
    for x in range(32):
        if x % 5 > 2:
            continue
        tone = _WOOD10[(x // 5) % len(_WOOD10)]
        for y in range(15):
            b.set(x, y, 15, _shade3(tone, 0.94 + 0.06 *
                                    ((_h(10262, x, y) % 5) / 4)))
        if x % 5 == 1:  # the point of the picket
            b.set(x, 15, 15, tone)
    return b.build()


def build_fence_wire():
    # "A plain wire fence: posts strung with several strands
    # of smooth taut wire, dull steel-blue in color, forming
    # a light waist-high barrier."
    b = Builder(20)
    _fence_posts(b, 10271)
    for y in (4, 7, 10, 13):
        for x in range(32):
            b.set(x, y, 15, _pick([(128, 140, 152),
                                   (120, 132, 144)], 10272, x, y))
    return b.build()


def build_fence_barbed():
    # "A barbed wire fence: posts strung with several
    # strands of taut wire studded with sharp four-point
    # barbs at regular intervals. The wire is dull steel
    # with a bluish tint, the barbs visibly sharp."
    b = Builder(20)
    _fence_posts(b, 10281)
    # Barbs are SPARSE two-point ticks, not crosses: a cross
    # every 4 voxels on 3 strands merged into a chain-link
    # blanket at render scale (batch-10 QA round 1). A tick
    # every 6 voxels reads as strands studded with barbs.
    barb = (176, 188, 198)
    for si, y in enumerate((5, 9, 13)):
        for x in range(32):
            b.set(x, y, 15, _pick([(120, 132, 144),
                                   (112, 124, 136)], 10282, x, y))
            if x % 6 == si * 2:  # a twisted-pair barb tick
                if (x // 6) % 2:
                    b.set(x, y + 1, 15, barb)
                    b.set(x, y, 16, barb)
                else:
                    b.set(x, y - 1, 15, barb)
                    b.set(x, y, 14, barb)
    return b.build()


def build_fencegate_c():
    # "A closed wooden gate in a fence line: a sturdy
    # commercial-made gate of vertical brown wooden boards
    # on a framed brace, hung on hinges with a metal latch
    # system holding it shut. It fills the fence opening."
    b = Builder(20)
    for x in list(range(0, 4)) + list(range(28, 32)):
        for y in range(18):
            for z in range(13, 18):
                b.set(x, y, z, _pick(_WOOD10_DARK, 10291, x, y, z))
    # the leaf: vertical boards with hairline gaps
    for x in range(4, 28):
        if (x - 4) % 5 == 4:
            continue
        tone = _WOOD10[((x - 4) // 5) % len(_WOOD10)]
        for y in range(1, 16):
            for z in (15, 16):
                b.set(x, y, z, _shade3(tone, 0.94 + 0.06 *
                                       ((_h(10292, x, y) % 5) / 4)))
    # framed brace on the back: two rails + a diagonal
    for y in (3, 4, 12, 13):
        for x in range(4, 28):
            b.set(x, y, 14, _pick(_WOOD10_DARK, 10293, x, y))
    for x in range(4, 28):
        y = 3 + (x - 4) * 10 // 23
        b.set(x, y, 14, _pick(_WOOD10_DARK, 10294, x))
        b.set(x, y + 1, 14, _pick(_WOOD10_DARK, 10294, x))
    # hinges (hinge side, left) and the latch (right)
    for y in (4, 12):
        for x in (3, 4):
            for z in (15, 16, 17):
                b.set(x, y, z, (70, 70, 74))
    for x in (26, 27):
        for y in (9, 10):
            b.set(x, y, 17, (70, 70, 74))
    b.set(26, 8, 17, (52, 52, 56))
    return b.build()


def build_fencegate_o():
    # "A wooden gate of vertical brown boards on a braced
    # frame, swung wide open on its hinges so the fence
    # opening is completely clear. The gate leaf rests
    # against the fence line beside the gap, its metal
    # latch hanging loose."
    b = Builder(20)
    for x in list(range(0, 4)) + list(range(28, 32)):
        for y in range(18):
            for z in range(13, 18):
                b.set(x, y, z, _pick(_WOOD10_DARK, 10301, x, y, z))
    # the leaf, swung 90 degrees: boards running along z
    # beside the hinge post, the opening left clear
    for z in range(17, 31):
        if (z - 17) % 5 == 4:
            continue
        tone = _WOOD10[((z - 17) // 5) % len(_WOOD10)]
        for y in range(1, 16):
            for x in (4, 5):
                b.set(x, y, z, _shade3(tone, 0.94 + 0.06 *
                                       ((_h(10302, z, y) % 5) / 4)))
    # brace rails on the leaf's inner face
    for y in (3, 4, 12, 13):
        for z in range(17, 31):
            b.set(3, y, z, _pick(_WOOD10_DARK, 10303, z, y))
    # hinges joining post to leaf
    for y in (4, 12):
        for x in (3, 4):
            b.set(x, y, 17, (70, 70, 74))
            b.set(x, y, 16, (70, 70, 74))
    # the latch, hanging loose off the leaf's free edge
    b.set(4, 9, 30, (70, 70, 74))
    b.set(5, 9, 30, (70, 70, 74))
    b.set(4, 8, 30, (58, 58, 62))
    b.set(4, 7, 30, (58, 58, 62))
    return b.build()


def build_gate_metal_c():
    # "A closed metal gate: a frame of light-gray steel
    # bars and mesh filling a gateway, shut and latched.
    # Vertical bars with cross-bracing, slightly weathered."
    b = Builder(20)
    for x in list(range(0, 3)) + list(range(29, 32)):
        for y in range(18):
            for z in range(14, 18):
                b.set(x, y, z, _pick(_STEEL10_DARK, 10311, x, y, z))
    # leaf frame: rails and stiles
    for y in (1, 2, 15, 16, 8):
        for x in range(3, 29):
            for z in (15, 16):
                b.set(x, y, z, _pick(_STEEL10, 10312, x, y))
    for x in (3, 28):
        for y in range(1, 17):
            for z in (15, 16):
                b.set(x, y, z, _pick(_STEEL10, 10313, x, y))
    # vertical bars
    for x in range(5, 29, 4):
        for y in range(2, 16):
            for z in (15, 16):
                b.set(x, y, z, _pick(_STEEL10, 10314, x, y))
    # mesh wires between the bars
    for y in (5, 11):
        for x in range(3, 29):
            b.set(x, y, 15, (172, 178, 184))
    # diagonal cross-brace
    for x in range(4, 28):
        y = 3 + (x - 4) * 11 // 23
        b.set(x, y, 16, _pick(_STEEL10_DARK, 10315, x))
    # latch box
    for x in (26, 27, 28):
        for y in (9, 10):
            b.set(x, y, 17, (80, 84, 88))
    return b.build()


def build_gate_metal_o():
    # "A metal gate of light-gray steel bars and mesh, swung
    # fully open so the gateway is clear. The gate leaf
    # stands folded back against the fence or wall beside
    # the opening."
    b = Builder(20)
    for x in list(range(0, 3)) + list(range(29, 32)):
        for y in range(18):
            for z in range(14, 18):
                b.set(x, y, z, _pick(_STEEL10_DARK, 10321, x, y, z))
    # the leaf folded back along z beside the hinge post
    for y in (1, 2, 15, 16, 8):
        for z in range(16, 31):
            for x in (3, 4):
                b.set(x, y, z, _pick(_STEEL10, 10322, z, y))
    for z in (16, 30):
        for y in range(1, 17):
            for x in (3, 4):
                b.set(x, y, z, _pick(_STEEL10, 10323, z, y))
    for z in range(18, 31, 4):
        for y in range(2, 16):
            for x in (3, 4):
                b.set(x, y, z, _pick(_STEEL10, 10324, z, y))
    for y in (5, 11):
        for z in range(16, 31):
            b.set(3, y, z, (172, 178, 184))
    # hinges
    for y in (4, 12):
        b.set(2, y, 16, (80, 84, 88))
        b.set(3, y, 16, (80, 84, 88))
    return b.build()


def build_portcullis():
    # "A makeshift portcullis: an immense gateway grate
    # cobbled together from assorted steel pieces and metal
    # scraps — mismatched bars, plates, and beams welded
    # into a heavy lattice that fills the gateway. The
    # metal has a cyan-tinted steel sheen and the
    # construction is crude but massive."
    b = Builder(32)
    scrap = [(128, 150, 158), (110, 132, 142), (142, 162, 168),
             (96, 116, 126), (120, 140, 148)]
    # heavy side posts
    for x in list(range(0, 4)) + list(range(28, 32)):
        for y in range(32):
            for z in range(13, 19):
                b.set(x, y, z, _pick(_STEEL10_DARK, 10331, x, y, z))
    # top beam
    for x in range(32):
        for y in range(29, 32):
            for z in range(13, 19):
                b.set(x, y, z, _pick(_STEEL10_DARK, 10332, x, y, z))
    # vertical bars, each a different scrap tone/thickness
    for i, bx in enumerate((5, 9, 13, 17, 21, 25)):
        tone = scrap[i % len(scrap)]
        w = 2 if i % 2 == 0 else 3
        for x in range(bx, bx + w):
            for y in range(0, 29):
                for z in range(14, 18):
                    b.set(x, y, z, _shade3(tone, 0.92 + 0.08 *
                                           ((_h(10333, x, y) % 5) / 4)))
    # horizontal beams tying the lattice
    for y0 in (6, 14, 22):
        for x in range(4, 28):
            for y in range(y0, y0 + 2):
                for z in range(14, 18):
                    b.set(x, y, z, _pick(_STEEL10_DARK, 10334, x, y))
    # welded-on scrap plates
    for (px, py, pz, pw, ph) in ((10, 17, 18, 5, 5),
                                 (20, 8, 13, 4, 4), (6, 24, 18, 4, 3)):
        for x in range(px, px + pw):
            for y in range(py, py + ph):
                b.set(x, y, pz, _pick(scrap, 10335, x, y))
    # lumpy welds at bar/beam crossings
    for bx in (5, 13, 21):
        for y0 in (6, 14, 22):
            b.set(bx, y0, 18, (172, 180, 184))
            b.set(bx + 1, y0 + 1, 12 + 6, (172, 180, 184))
    return b.build()


# --- ramps & stairs ----------------------------------------------

def _wedge10(b, h_at, seed, tones, dark_tones, track=True,
             roots=False):
    """A solid stepped earth wedge. h_at(z) gives the
    column height (in voxels) for each depth row; the mass
    is filled from y=0 up. The top voxel of each column is
    the surface: a worn track down the centre, embedded
    stones, and — for the triffid slopes — root ridges
    crossing the slope."""
    root_tones = [(88, 60, 38), (76, 52, 32), (98, 70, 44)]
    for z in range(32):
        h = h_at(z)
        for x in range(32):
            for y in range(h):
                if y == h - 1:
                    if track and 12 <= x <= 19:
                        c = _pick([(150, 122, 84), (142, 114, 78)],
                                  seed, x, z)
                    elif _h(seed + 1, x, z) % 23 == 0:
                        c = (138, 132, 122)  # embedded stone
                    else:
                        c = _pick(tones, seed, x, z)
                else:
                    c = _pick(dark_tones, seed + 2, x, y, z)
                b.set(x, y, z, c)
    if roots:
        # root ridges crossing the slope, following its
        # surface, plus two diagonal strands
        for z in (4, 9, 14, 19, 24, 29):
            h = h_at(z)
            for x in range(32):
                b.set(x, h, z, _pick(root_tones, seed + 3, x, z))
                if _h(seed + 4, x, z) % 9 == 0:
                    b.set(x, h + 1, z, _pick(root_tones,
                                             seed + 5, x, z))
        for (x0, z0, dx) in ((6, 2, 1), (24, 30, -1), (16, 6, 1)):
            for t in range(14):
                x, z = x0 + dx * t, z0 + t
                if 0 <= x < 32 and 0 <= z < 32:
                    b.set(x, h_at(z), z,
                          _pick(root_tones, seed + 6, x, z))


def _ramp_h(h_lo, h_hi, lip_lo=0, lip_hi=0):
    """Height profile along z: flat lip at the low-z end
    (lip_lo rows at the z=0 height), flat lip at the high-z
    end, linear steps between. Heights are given at z=0
    (h_lo) and z=31 (h_hi)."""
    def h_at(z):
        if z < lip_lo:
            return h_lo
        if z > 31 - lip_hi:
            return h_hi
        t = (z - lip_lo) / max(1, 31 - lip_lo - lip_hi)
        return round(h_lo + (h_hi - h_lo) * t)
    return h_at


def build_earth_ramp_up_low():
    # "The low end of a ramp made of packed brown earth,
    # beginning at ground level and rising in a smooth
    # incline... small embedded stones and edges that
    # crumble slightly."
    b = Builder(24)
    _wedge10(b, _ramp_h(11, 1, lip_hi=2), 10341,
             _EARTH10, _EARTH10_DARK)
    return b.build()


def build_earth_ramp_up_high():
    # "The high end of a ramp made of packed brown earth,
    # where the upward slope levels off onto the higher
    # floor."
    b = Builder(24)
    _wedge10(b, _ramp_h(21, 11, lip_lo=4), 10342,
             _EARTH10, _EARTH10_DARK)
    return b.build()


def build_earth_ramp_down_high():
    # "The high end of a ramp made of packed brown earth,
    # sloping downward" — the mirror wedge: the high floor
    # edge is at the front, the slope descends to the back.
    b = Builder(24)
    _wedge10(b, _ramp_h(11, 21, lip_hi=4), 10343,
             _EARTH10, _EARTH10_DARK)
    return b.build()


def build_earth_ramp_down_low():
    # "The low end of a ramp made of packed brown earth,
    # where the slope levels out into flat ground."
    b = Builder(24)
    _wedge10(b, _ramp_h(1, 11, lip_lo=5), 10344,
             _EARTH10, _EARTH10_DARK)
    return b.build()


def _stairs10(b, bands, seed):
    """Stepped mass: bands = [(z_from, height), ...] in
    ascending z order; each band fills from its z to the
    next band's z (or 32). Dark gray worn stone."""
    stone = [(106, 106, 110), (98, 98, 102), (114, 114, 118)]
    dark = [(80, 80, 84), (74, 74, 78)]
    for i, (z0, h) in enumerate(bands):
        z1 = bands[i + 1][0] if i + 1 < len(bands) else 32
        for z in range(z0, z1):
            for x in range(32):
                for y in range(h):
                    if y == h - 1:
                        # worn tread, lighter at the nosing
                        c = _pick([(130, 130, 134), (122, 122, 126)],
                                  seed, x, z)
                        if z == z0:
                            c = (142, 142, 146)
                    else:
                        c = _pick(dark if y < h - 2 else stone,
                                  seed + 1, x, y, z)
                    b.set(x, y, z, c)


def build_low_stairs_begin():
    # "The beginning section of a low flight of stairs
    # leading up: a short run of broad, shallow steps in
    # dark gray, more like a stepped ramp than a full
    # staircase... rising gently from the floor."
    b = Builder(24)
    _stairs10(b, [(0, 11), (8, 8), (16, 5), (24, 2)], 10351)
    return b.build()


def build_low_stairs_end():
    # "The end section of a low flight of stairs: the final
    # shallow steps in dark gray reaching the upper level,
    # broad treads leveling out onto the floor above."
    b = Builder(24)
    _stairs10(b, [(0, 17), (10, 17), (17, 14), (24, 11)], 10352)
    return b.build()


def build_triffid_slope_up():
    # "An upward slope of root-covered dirt: an incline of
    # brown earth densely threaded with exposed roots,
    # rising like a natural ramp. The roots cross the slope
    # in ridges, giving the surface a ribbed, organic
    # texture."
    b = Builder(24)
    _wedge10(b, _ramp_h(15, 1), 10361,
             [(112, 86, 58), (104, 78, 52), (120, 94, 64)],
             _EARTH10_DARK, track=False, roots=True)
    return b.build()


def build_triffid_slope_down():
    # "A downward slope of root-covered dirt: an incline of
    # brown earth densely threaded with exposed roots,
    # descending like a natural ramp into the triffid
    # grove's depths."
    b = Builder(24)
    _wedge10(b, _ramp_h(1, 15), 10362,
             [(112, 86, 58), (104, 78, 52), (120, 94, 64)],
             _EARTH10_DARK, track=False, roots=True)
    return b.build()


# batch 10 registrations
TEXTURE_BUILDERS.update({
    "t_barkfloor": (10, tex_barkfloor),
    # t_barkfloor_noroof's table row is word-identical to
    # t_barkfloor's (the defs differ only by a roof flag in
    # game data, not by surface), so it registers the same
    # builder.
    "t_barkfloor_noroof": (10, tex_barkfloor),
    "t_brick_floor": (10, tex_brick_floor),
    "t_broken_metal_floor": (10, tex_broken_metal_floor),
    "t_canvas_roof": (10, tex_canvas_roof),
    "t_dirt_isherwood_player_spawnpoint": (10, tex_dirt_isherwood),
})

BUILDERS.update({
    # (a) walls & doors & windows
    "t_bark_wall_broken": (10, build_bark_wall_broken),
    "t_bark_wall_chipped": (10, build_bark_wall_chipped),
    "t_bramble_door_c": (10, build_bramble_door_c),
    "t_bramble_door_o": (10, build_bramble_door_o),
    "t_fungus_wall_transformed": (10, build_fungus_wall_transformed),
    "t_paper_brood": (10, build_paper_brood),
    "t_paper_hard": (10, build_paper_hard),
    "t_reinforced_glass_lab": (10, build_reinforced_glass_lab),
    "t_window_boarded_shutters_closed": (10,
                                        build_window_boarded_shutters_closed),
    # (b) fences & gates
    "t_fence": (10, build_fence),
    "t_fence_barbed": (10, build_fence_barbed),
    "t_fence_wire": (10, build_fence_wire),
    "t_fencegate_c": (10, build_fencegate_c),
    "t_fencegate_o": (10, build_fencegate_o),
    "t_gate_metal_c": (10, build_gate_metal_c),
    "t_gate_metal_o": (10, build_gate_metal_o),
    "t_portcullis": (10, build_portcullis),
    # (c) ramps & stairs
    "t_earth_ramp_down_high": (10, build_earth_ramp_down_high),
    "t_earth_ramp_down_low": (10, build_earth_ramp_down_low),
    "t_earth_ramp_up_high": (10, build_earth_ramp_up_high),
    "t_earth_ramp_up_low": (10, build_earth_ramp_up_low),
    "t_low_stairs_begin": (10, build_low_stairs_begin),
    "t_low_stairs_end": (10, build_low_stairs_end),
    "t_triffid_slope_down": (10, build_triffid_slope_down),
    "t_triffid_slope_up": (10, build_triffid_slope_up),
})


# ---------------------------------------------------------------- batch 11
# THEMED TERRAIN SETS — the four themed families among the 53
# terrain defs still unresolved after batch 10. Scope derived
# from the entity table (entities.md) alone:
#  (a) VITRIFIED TERRAIN (16): the t_vitrified_* terrain rows.
#      They MUST share the signed-off batch-4 material
#      language — the same GLASS_* tone ladder, _gbox/_gcyl
#      facet fill and _glass_finish edge/glint pass — so a
#      vitrified room reads as one event across its furniture
#      (batch 4) and its terrain. All rows describe BLACK
#      glass; the stairs' "pale-gray steps" are the worn
#      tread surface, carried by the finish's EDGE tone on
#      the tread rims, exactly as batch 4 handled pale
#      highlights on black bodies.
#  (b) NETHER set (8): t_nether_basalt, t_nether_glass_wall,
#      the three t_nether_glass_floor* textures, t_nl_mist,
#      t_nm_cartilage, t_nm_floor_bone. Obsidian-smooth black
#      glass, perfect basalt geometry, luminous green mist,
#      and the nm organic floors (cartilage webbing, magenta-
#      white bone). OUT: t_nl_broken_metal_floor — already
#      chain-resolves via looks_like to batch 10's generated
#      t_broken_metal_floor; not this batch (per brief).
#  (c) SUNKEN-HELICOPTER set (5): two floor textures, roof
#      texture, rotor, windshield — one waterlogged Blackhawk
#      material family: cyan-tinted corroded metal, algae
#      film, silt.
#  (d) WARPED set (5): t_floor_warped, t_warped_roof,
#      t_folded_wall, t_unfolded_wall, t_wall_warped —
#      magenta-violet non-Euclidean stone and impossible
#      geometry patterns. The remaining PAPER rows the
#      brief mentions do not exist: t_paper_brood and
#      t_paper_hard both landed in batch 10, so this set is
#      warped/folded only.
#  OUT (per brief): the voids (t_floor_brood_fake,
#  t_open_air, t_open_air_rooved, t_open_air_rooved_outside)
#  — no surface exists to author; they get an explicit
#  treatment decision in the final batch. OUT:
#  t_gates_boom_barrier (machine single) and all other misc
#  singles.
#
# Identical-row registrations (batch-10 barkfloor
# precedent): the table rows for t_nether_glass_floor,
# t_nether_glass_floor_basalt and
# t_nether_glass_floor_clairvoyance are word-identical
# ("a perfectly smooth, glossy black surface..."), as are
# t_sunkenhelicopter_floor and
# t_sunkenhelicopter_floor_rotator — the defs differ in
# game data, not in described surface, so each group
# registers one builder.

import math as _math11
import random as _random11

_BASALT11 = [(46, 46, 50), (54, 54, 58), (40, 40, 44),
             (62, 62, 66)]
_BASALT11_EDGE = (94, 94, 100)
_MIST11 = [(46, 168, 104), (66, 196, 124), (36, 138, 88),
           (88, 216, 142)]
_MIST11_CORE = (156, 242, 184)
_MIST11_DEEP = (24, 104, 64)
_HELI11 = [(96, 116, 120), (86, 106, 112), (106, 126, 128),
           (76, 96, 100)]
_HELI11_CORR = (118, 102, 70)
_HELI11_ALGAE = (78, 118, 80)
_SHIELD11 = [(158, 200, 206), (172, 210, 214), (146, 188, 196),
             (186, 218, 220)]


# --- (a) vitrified terrain: models --------------------------------

def build_vitrified_bars():
    # "Bars of black glass: thick vertical spars of glossy
    # black glass extending from floor to ceiling in a row,
    # like the bars of a cage."
    b = Builder(32)
    for i, cx in enumerate((3, 9, 15, 21, 27)):
        _gbox(b, cx - 1, 0, 14, cx + 1, 31, 17, 1101 + i)
    _glass_finish(b)
    return b.build()


def _glass_finish_sparse(b, seed):
    """A restrained finish for thin glass geometry (twigs,
    the column shaft): the full _glass_finish turns every
    voxel of a thin form EDGE-pale and it leaves the black
    family. Here only a sparse hash pick of top-exposed
    voxels takes FACET; the body keeps the dark ladder."""
    solid = set(b.cells)
    for (x, y, z) in list(solid):
        if b.cells[(x, y, z)] in _FINISH_SKIP:
            continue
        if (x, y + 1, z) not in solid and _h(seed, x, y, z) % 6 == 0:
            b.cells[(x, y, z)] = GLASS_FACET


def build_vitrified_bush():
    # "A bush turned to black glass: each branch now twisting
    # into delicate spirals of dark glass. The glass twigs
    # curl in fine helixes, frozen mid-growth."
    b = Builder(20)
    _gdisc(b, 16, 16, 9, 0, 1110)
    _gdisc(b, 16, 16, 7, 1, 1111)
    _gdisc(b, 16, 16, 5, 2, 1112)
    rng = _random11.Random(1113)
    for t_i in range(7):
        ang = t_i * 2.39996  # golden angle spread
        cx = 16 + int(4.2 * _math11.cos(ang))
        cz = 16 + int(4.2 * _math11.sin(ang))
        hgt = 8 + rng.randrange(6)
        turns = 2.0 + 0.5 * (t_i % 3)
        phase = rng.random() * 6.28
        steps = 90
        prev = None
        for s in range(steps + 1):
            t = s / steps
            th = phase + t * turns * 2 * _math11.pi
            r = 3.0 * (1.0 - t) + 0.4
            x = int(round(cx + r * _math11.cos(th)))
            y = 1 + int(round(t * hgt))
            z = int(round(cz + r * _math11.sin(th)))
            b.set(x, y, z, _gtone(False, 1114, t_i, s))
            b.set(x, y - 1, z, _gtone(False, 1115, t_i, s))
            if prev is not None:
                mx = (x + prev[0]) // 2
                my = (y + prev[1]) // 2
                mz = (z + prev[2]) // 2
                b.set(mx, my, mz, _gtone(False, 1116, t_i, s))
            prev = (x, y, z)
        b.set(prev[0], prev[1] + 1, prev[2], GLASS_GLINT)
    _glass_finish_sparse(b, 1117)
    return b.build()


def build_vitrified_column():
    # "A tremendous column of black glass: a single massive
    # spar of glossy black glass rising like a pillar."
    # The full _glass_finish fluted the whole shaft EDGE-
    # pale (every rim voxel of a cylinder is a "corner");
    # instead the shaft keeps the dark ladder with a sparse
    # finish, and only the base/capital rims and the top
    # face take the pale edge language.
    b = Builder(32)
    _gcyl(b, 16, 16, 8.5, 0, 2, 1120)
    _gcyl(b, 16, 16, 7, 3, 28, 1121)
    _gcyl(b, 16, 16, 8.5, 29, 31, 1122)
    _glass_finish_sparse(b, 1123)
    solid = set(b.cells)
    for (x, y, z) in list(solid):
        rim = any((x + dx, y, z + dz) not in solid
                  for dx, dz in ((1, 0), (-1, 0), (0, 1), (0, -1)))
        if rim and y in (0, 1, 30, 31):
            b.cells[(x, y, z)] = GLASS_EDGE
        elif y == 31 and _h(1124, x, z) % 23 == 0:
            b.cells[(x, y, z)] = GLASS_GLINT
    return b.build()


def build_vitrified_curtains():
    # "A window turned to black glass: the shape of a window
    # and its trim, draped with curtains of solid dark glass
    # hanging in frozen folds."
    b = Builder(32)
    _gbox(b, 2, 28, 13, 29, 31, 16, 1130)      # top beam / rod
    _gbox(b, 2, 0, 13, 5, 31, 16, 1131)        # post L
    _gbox(b, 26, 0, 13, 29, 31, 16, 1132)      # post R
    _gbox(b, 2, 0, 13, 29, 4, 16, 1133)        # sill
    for x in range(6, 26):
        if 14 <= x <= 17:
            _gbox(b, x, 5, 13, x, 27, 15, 1134)   # parted centre pane
            continue
        off = int(round(1.6 * _math11.sin((x - 6) * 2 * _math11.pi / 5.0)))
        _gbox(b, x, 5, 13, x, 27, 16 + max(0, off), 1135 + x)
    _glass_finish(b)
    return b.build()


def build_vitrified_edge():
    # "The edge of a vastness: a sheer face of black glass,
    # featureless and absolute." Deliberately NO facet
    # variance and NO _glass_finish: the description demands
    # a featureless expanse, so the face is near-uniform
    # GLASS_DEEP with the faintest body-tone drift.
    b = Builder(32)
    for y in range(32):
        for z in range(22, 32):
            for x in range(32):
                c = GLASS_BODY if _h(1140, x // 8, y // 8) % 5 == 0 \
                    else GLASS_DEEP
                b.set(x, y, z, c)
    return b.build()


def build_vitrified_fence_barbed():
    # "A fence of spined glasswire: rolling coils of thin
    # black glass wire covered in delicate barbs, looped like
    # razor wire along a fence line."
    b = Builder(24)
    _gbox(b, 1, 0, 14, 3, 21, 17, 1150)        # post L
    _gbox(b, 28, 0, 14, 30, 21, 17, 1151)      # post R
    for x in range(3, 29):                     # strands (tie into posts)
        b.set(x, 5, 15, GLASS_FACET)
        b.set(x, 5, 16, GLASS_MID)
        b.set(x, 19, 15, GLASS_FACET)
        b.set(x, 19, 16, GLASS_MID)
    steps = 700                                # the coil
    prev = None
    for s in range(steps + 1):
        t = s / steps
        th = t * 3.5 * 2 * _math11.pi
        x = int(round(3 + t * 25))
        y = int(round(12 + 4.6 * _math11.sin(th)))
        z = int(round(15.5 + 4.6 * _math11.cos(th)))
        col = _gtone(False, 1152, s)
        b.set(x, y, z, col)
        if prev is not None:
            b.set((x + prev[0]) // 2, (y + prev[1]) // 2,
                  (z + prev[2]) // 2, col)
        if s % 55 == 20:                       # a delicate barb
            by = y + (1 if _math11.sin(th) >= 0 else -1)
            bz = z + (1 if _math11.cos(th) >= 0 else -1)
            b.set(x, by, bz, GLASS_GLINT)
        prev = (x, y, z)
    _glass_finish(b)
    return b.build()


def _vitrified_stairs(ascending):
    # "A staircase of black glass: smooth pale-gray glass
    # steps worn by countless years of bare footprints,
    # their treads subtly dished and polished by use. The
    # glass is translucent at the step edges" — the finish
    # pass puts the pale EDGE tone on every tread rim.
    # Ascending rises toward the back (-z), batch-10 ramp
    # convention; descending is the z-mirror.
    b = Builder(32)
    for i in range(8):
        h = (i + 1) * 4
        if ascending:
            z0, z1 = 28 - 4 * i, 31 - 4 * i
        else:
            z0, z1 = 4 * i, 4 * i + 3
        _gbox(b, 0, 0, z0, 31, h - 1, z1, 1160 + i)
    _glass_finish(b)
    return b.build()


def build_vitrified_stairs_up():
    return _vitrified_stairs(True)


def build_vitrified_stairs_down():
    return _vitrified_stairs(False)


def build_vitrified_wall():
    # "A heavy wall of black glass textured with the knots
    # and whorls of old wood boards, as if a timber wall had
    # been vitrified whole... the ghost of wood grain frozen
    # inside it."
    b = Builder(32)
    _gbox(b, 0, 0, 12, 31, 31, 19, 1170)
    for z in (12, 19):                          # grain on both faces
        for x in range(32):
            for y in range(32):
                g = _math11.sin(y * 0.9 + _fbm(x, y, 1171) * 5.0)
                if g > 0.86:
                    b.set(x, y, z, GLASS_DEEP)  # grain streak
        for (kx, ky) in ((8, 9), (21, 22), (15, 4)):
            for dx in range(-2, 3):             # knot whorls
                for dy in range(-2, 3):
                    d2 = dx * dx + dy * dy
                    if d2 in (2, 4, 5):
                        b.set(kx + dx, ky + dy, z, GLASS_DEEP)
                    elif d2 == 0:
                        b.set(kx + dx, ky + dy, z, GLASS_MID)
    _glass_finish(b)
    return b.build()


def build_vitrified_wall_glass():
    # "A translucent wall of black glass: a barrier of pale,
    # smoky glass just transparent enough that murky shapes
    # can be seen moving through it." Voxels cannot be
    # translucent; the pale ladder + cloudy silhouette
    # patches carry the read against the black t_vitrified_
    # wall.
    b = Builder(32)
    _gbox(b, 0, 0, 13, 31, 31, 18, 1180, pale=True)
    rng = _random11.Random(1181)
    for _ in range(9):                          # murky shapes inside
        cx, cy = rng.randrange(3, 29), rng.randrange(3, 29)
        r = rng.randrange(2, 5)
        for dx in range(-r, r + 1):
            for dy in range(-r, r + 1):
                if dx * dx + dy * dy <= r * r:
                    c = _lerp3(PALE_BODY, GLASS_MID,
                               0.45 + 0.3 * rng.random())
                    b.set(cx + dx, cy + dy, 18, c)
                    b.set(cx + dx, cy + dy, 13,
                          _lerp3(PALE_BODY, GLASS_MID, 0.3))
    _glass_finish(b, pale=True)
    return b.build()


def build_vitrified_window_frame():
    # "A jagged aperture in black glass: a ragged hole
    # smashed through a thin section of black glass wall,
    # ringed with sharp cracked shards and fracture lines
    # radiating from the break."
    b = Builder(32)
    _gbox(b, 0, 0, 14, 31, 31, 17, 1190)
    cx, cy = 16, 17
    for x in range(32):                         # smash the hole
        for y in range(32):
            dx, dy = x - cx, y - cy
            ang = _math11.atan2(dy, dx)
            bucket = int((ang + _math11.pi) / (2 * _math11.pi) * 24)
            r_edge = 5.2 + (_h(1191, bucket) % 100) / 100.0 * 2.2
            d = _math11.sqrt((dx / 1.15) ** 2 + dy ** 2)
            if d < r_edge:
                for z in range(14, 18):
                    b.cells.pop((x, y, z), None)
    rim = [(x, y) for x in range(32) for y in range(32)
           if (x, y, 16) in b.cells
           and (x - cx) ** 2 + (y - cy) ** 2 < 110
           and ((x, y + 1, 16) not in b.cells or (x, y - 1, 16) not in b.cells
                or (x + 1, y, 16) not in b.cells
                or (x - 1, y, 16) not in b.cells)]
    rng = _random11.Random(1192)
    for (x, y) in rng.sample(rim, 10):          # shards jutting inward
        dx = (1 if x < cx else -1) if abs(x - cx) > abs(y - cy) \
            else 0
        dy = (1 if y < cy else -1) if abs(y - cy) >= abs(x - cx) \
            else 0
        for i in range(1, 3):
            for z in (15, 16):
                b.set(x + dx * i, y + dy * i, z,
                      _gtone(False, 1193, x, y, i, z))
    for k in range(6):                          # fracture lines
        ang = k * 1.13 + 0.4
        dx, dy = _math11.cos(ang), _math11.sin(ang)
        for i in range(5, 13):
            x = int(round(cx + dx * i + (rng.random() - 0.5)))
            y = int(round(cy + dy * i + (rng.random() - 0.5)))
            if (x, y, 17) in b.cells:
                b.set(x, y, 17, GLASS_EDGE)
    _glass_finish(b)
    return b.build()


# --- (b) nether set: models ---------------------------------------

_HEX11 = [(dx, dz) for dz in range(-2, 3) for dx in range(-2, 3)
          if not (abs(dz) == 2 and abs(dx) == 2)]


def build_nether_basalt():
    # "A wall of perfect basalt columns: tightly packed
    # hexagonal pillars of dark gray-black volcanic rock,
    # each column an identical copy of the next with crisp
    # geometric faces."
    # One rank of hex columns against a dark backing. The
    # pillar read is carried by baked facet shading: each
    # column's front strip (dz=+2) is lit, its shoulders
    # fall off, and the seams between columns are shadow
    # grooves — constant per column along y (a first build
    # banded the tone every 6 rows and read as brickwork).
    b = Builder(32)
    for z in range(9, 15):                       # dark backing
        for y in range(32):
            for x in range(32):
                b.set(x, y, z, (30, 30, 34))
    for ci, cx in enumerate(range(2, 34, 5)):
        base = _pick(_BASALT11, 1201, ci)
        facet = {2: (88, 88, 94), 1: _shade3(base, 1.18),
                 0: base, -1: _shade3(base, 0.8),
                 -2: _shade3(base, 0.62)}
        for (dx, dz) in _HEX11:
            for y in range(32):
                c = facet[dz]
                if abs(dx) == 2 and dz <= 1:
                    c = _shade3(c, 0.68)         # seam groove
                if _h(1200, cx + dx, y, dz) % 7 == 0:
                    c = _shade3(c, 1.1)          # stone fleck
                if y == 31:
                    c = _shade3(c, 1.25)         # lit hex top
                b.set(cx + dx, y, 17 + dz, c)
    return b.build()


def build_nether_glass_wall():
    # "A wall of black glass: a sheer, perfectly smooth
    # black surface rising like a cliff of polished
    # obsidian, reflecting only darkness." Smooth = low
    # facet variance (deep-weighted pick) + one soft
    # vertical sheen band; distinct from the grain-carrying
    # t_vitrified_wall.
    b = Builder(32)
    ladder = (GLASS_DEEP, GLASS_DEEP, GLASS_DEEP, GLASS_DEEP,
              GLASS_BODY, GLASS_BODY, GLASS_MID)
    for y in range(32):
        for z in range(12, 20):
            for x in range(32):
                c = _pick(ladder, 1210, x, y, z)
                if (x + y // 3) % 32 in (9, 10, 11) and z in (12, 19):
                    c = GLASS_BODY if c == GLASS_DEEP else GLASS_MID
                b.set(x, y, z, c)
    _glass_finish(b)
    return b.build()


def build_nl_mist():
    # "A wall of swirling mist: a vertical volume of exotic
    # green vapor in constantly shifting, ill-defined
    # patterns... less a solid wall than a bank of luminous
    # fog holding a wall's shape." Built by a growth rule —
    # a voxel is placed only at y=0 or with a placed voxel
    # in the 3x3 layer below — so every wisp is 26-connected
    # to the ground bank by construction, however ragged
    # the top gets.
    b = Builder(32)

    def n3(x, y, z):
        return (_fbm(x, z, 1220) + _fbm(x, y, 1221)
                + _fbm(z, y, 1222)) / 3.0

    placed_below = set()
    for y in range(32):
        placed = set()
        for x in range(32):
            for z in range(9, 23):
                edge = min(x, 31 - x, z - 9, 22 - z) / 7.0
                thr = 0.60 - 0.14 * min(1.0, edge)
                if y == 0:
                    thr -= 0.10
                v = n3(x, y, z)
                supported = y == 0 or any(
                    (x + dx, z + dz) in placed_below
                    for dx in (-1, 0, 1) for dz in (-1, 0, 1))
                if supported and v > thr:
                    if v > 0.74:
                        c = _MIST11_CORE
                    elif v > thr + 0.07:
                        c = _pick(_MIST11, 1223, x, y, z)
                    else:
                        c = _MIST11_DEEP
                    b.set(x, y, z, c)
                    placed.add((x, z))
        placed_below = placed
    return b.build()


# --- (c) sunken-helicopter set: models -----------------------------

def build_sunkenhelicopter_rotor():
    # "A set of four heavy-duty military helicopter rotor
    # blades from a Blackhawk, lying waterlogged and
    # degraded: long, broad composite blades radiating from
    # a central hub, their surfaces filmed and corroded."
    b = Builder(12)
    b.cyl_y(16, 16, 3.5, 0, 4, (64, 74, 78))
    b.cyl_y(16, 16, 2.0, 5, 5, (52, 62, 66))
    for (dx, dz) in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        for i in range(4, 15):                   # blade stations
            along = 16 + dx * i if dx else 16
            across_c = 16 + dz * i if dz else 16
            top = 4 - i // 5                     # droop to ground
            halfw = 2 if i < 11 else 1           # taper
            for off in range(-halfw, halfw + 1):
                x = along if dx else 16 + off
                z = across_c if dz else 16 + off
                for y in range(0, top + 1):
                    c = _pick(_HELI11, 1230, i, off, y)
                    if y == top:
                        hsh = _h(1231, x, z) % 10
                        if hsh < 3:
                            c = _HELI11_ALGAE       # algae film
                        elif hsh == 3:
                            c = _HELI11_CORR        # corrosion
                    b.set(x, y, z, c)
    return b.build()


def build_sunkenhelicopter_windshield_n():
    # "A waterlogged helicopter windshield: a broad curved
    # sheet of transparent glass, pale cyan-tinted, clouded
    # and degraded after long submersion, set in the front
    # of the cockpit frame and looking out over the nose."
    b = Builder(30)
    for x in (3, 4, 5, 26, 27, 28):              # frame posts
        for y in range(28):
            for z in (18, 19, 20):
                b.set(x, y, z, _pick(_HELI11, 1240, x, y, z))
    for x in range(3, 29):                       # rails
        for z in (18, 19, 20):
            for y in range(0, 4):
                b.set(x, y, z, _pick(_HELI11, 1241, x, y))
            for y in range(25, 28):
                b.set(x, y, z, _pick(_HELI11, 1242, x, y))
    for x in range(6, 26):                       # the curved sheet
        zc = 17 + int(round(3 * _math11.sin(
            _math11.pi * (x - 3) / 25.0)))
        for y in range(4, 25):
            c = _pick(_SHIELD11, 1243, x, y)
            if _h(1244, x, y) % 13 == 0:
                c = _HELI11_ALGAE               # algae streak
            b.set(x, y, zc, c)
            if x in (6, 25):
                b.set(x, y, zc - 1, c)
    for z in range(21, 28):                      # nose cowl below
        top = 5 - (z - 21) // 2
        for x in range(8, 24):
            for y in range(0, top + 1):
                c = _pick(_HELI11, 1245, x, z, y)
                if _h(1246, x, z) % 9 == 0:
                    c = _HELI11_CORR
                b.set(x, y, z, c)
    return b.build()


# --- (d) warped set: models ----------------------------------------

def build_folded_wall():
    # "An impossible wall that seems to bend and fold in on
    # itself at the edges of vision, while head-on it
    # resolves into a repeating pattern of solid concrete
    # hexagons... tinted an unnatural yellow-cyan, the
    # geometry subtly wrong, curving where it should be
    # flat." The wall bows (centre proud of the edges) and
    # both faces carry a hexagonal-cell tessellation.
    b = Builder(32)
    tints = [(198, 192, 138), (150, 184, 182), (172, 178, 148),
             (186, 200, 160), (164, 168, 170)]
    grout = (94, 98, 86)
    centers = []
    for j, cy in enumerate(range(2, 34, 5)):
        for i, cx in enumerate(range(2, 34, 6)):
            centers.append((cx + (3 if j % 2 else 0), cy))

    def face_tone(x, y):
        dmin, cid = 1e9, (0, 0)
        for c in centers:
            d = (x - c[0]) ** 2 + (y - c[1]) ** 2
            if d < dmin:
                dmin, cid = d, c
        if dmin > 8.5:
            return grout
        return _pick(tints, 1250, cid[0], cid[1])

    for x in range(32):
        zc = 15 + int(round(2.2 * _math11.sin(_math11.pi * x / 31.0)))
        for y in range(32):
            for z in range(zc - 2, zc + 3):
                if z in (zc - 2, zc + 2):
                    c = face_tone(x, y)
                else:
                    c = (168, 166, 144)
                b.set(x, y, z, c)
    return b.build()


def build_unfolded_wall():
    # "An unfolded wall: a wall surface that tessellates as
    # you look at it, its pattern of cyan and red geometry
    # repeating and shifting so the eye cannot settle on a
    # single flat plane." Bold 4-voxel checker on both
    # faces, phase-shifted half a period above y=16, with a
    # dark diagonal fault line.
    b = Builder(32)
    cyan = [(52, 192, 202), (62, 202, 210), (44, 180, 192)]
    red = [(196, 62, 58), (206, 72, 66), (184, 54, 52)]
    for y in range(32):
        for z in range(12, 20):
            for x in range(32):
                if z in (12, 19):
                    xx = x + (2 if y >= 16 else 0)
                    if abs((x - y) % 24) < 2:
                        c = (56, 56, 62)
                    elif ((xx // 4) + (y // 4)) % 2 == 0:
                        c = _pick(cyan, 1260, x, y)
                    else:
                        c = _pick(red, 1261, x, y)
                else:
                    c = (148, 146, 140)
                b.set(x, y, z, c)
    return b.build()


def build_wall_warped():
    # "A warped stone wall: at first glance a simple stone
    # wall in magenta-tinged rock, but the angles do not add
    # up... stones that seem to lean in directions they
    # should not." Masonry courses whose blocks carry a
    # per-block z lean, so the faces never quite line up.
    b = Builder(32)
    stone = [(128, 84, 128), (116, 74, 118), (140, 94, 138),
             (122, 80, 110)]
    mortar = (72, 48, 78)
    for y in range(32):
        course = y // 4
        off = 4 if course % 2 else 0
        for x in range(32):
            blk = (x + off) // 8
            lean = (_h(1270, blk, course) % 3) - 1
            for z in range(12 + lean, 19 + lean):
                if y % 4 == 0 or (x + off) % 8 == 0:
                    c = mortar
                else:
                    c = _pick(stone, 1271, blk, course, z)
                b.set(x, y, z, c)
    return b.build()


# --- (a) vitrified terrain: textures -------------------------------

def tex_vitrified_dirt():
    # "A ground surface of black glass: roughly textured
    # solid black glass, mostly opaque, with larger darker
    # pebble-like forms faintly visible through the clearer
    # patches near the surface. Coarse and uneven like
    # frozen gravel."
    base = (10, 10, 12)
    p = _field(GLASS_DEEP, (32, 40, 48), 1301,
               speckle=GLASS_MID, speckle_amt=0.25)
    rng = _random11.Random(1302)
    for _ in range(14):                          # pebble forms
        cx, cz = rng.randrange(32), rng.randrange(32)
        r = rng.randrange(2, 4)
        p.disc(cx, cz, r, (8, 10, 12))
        for a in range(10):                      # lit rim arc
            th = 2.2 + a * 0.22
            p.set(cx + int(r * _math11.cos(th)),
                  cz + int(r * _math11.sin(th)), GLASS_FACET)
    for _ in range(16):                          # sparse glints
        p.set(rng.randrange(32), rng.randrange(32), GLASS_GLINT)
    return p.rows(), base


def tex_vitrified_floor():
    # "A floor of black glass textured with the knots and
    # whorls of old wood boards, as if a beloved wooden
    # floor had been transformed mid-grain."
    base = (12, 12, 13)
    p = _TPaint()

    def fn(x, z):
        if x % 4 == 0:
            return (8, 8, 10)                    # board seam
        c = _lerp3(GLASS_DEEP, GLASS_BODY, _fbm(x, z, 1311))
        g = _math11.sin(z * 0.7 + _fbm(x, z, 1312) * 4.0)
        if g > 0.88:
            c = GLASS_MID                        # grain streak
        if _pnoise(x, z, 32, 1313) > 0.985:
            c = GLASS_GLINT
        return c
    p.fill(fn)
    for (kx, kz) in ((9, 8), (22, 24)):          # knots
        for dx in range(-2, 3):
            for dz in range(-2, 3):
                d2 = dx * dx + dz * dz
                if d2 in (2, 4, 5):
                    p.set(kx + dx, kz + dz, GLASS_DEEP)
                elif d2 == 0:
                    p.set(kx + dx, kz + dz, GLASS_MID)
    return p.rows(), base


def tex_vitrified_grass():
    # "A patch of black glass grass: thick, luxuriant grass
    # made entirely of midnight-black glass, every blade a
    # razor. The dark blades stand densely like real turf."
    base = (13, 15, 17)
    p = _field((14, 18, 22), (22, 28, 34), 1321)
    rng = _random11.Random(1322)
    for _ in range(750):                         # blade strokes
        x, z = rng.randrange(32), rng.randrange(32)
        ln = rng.randrange(2, 5)
        tone = _pick((GLASS_MID, GLASS_FACET, GLASS_BODY), 1323, x, z)
        for i in range(ln):
            p.set(x, z + i, tone if i < ln - 1 else GLASS_EDGE)
    return p.rows(), base


def tex_vitrified_sand():
    # "A ground surface of black glass dust: glass ground so
    # finely it behaves like pale gray sand, piled softly
    # underfoot. The grains are tiny glass shards, fine as
    # powder."
    base = (148, 150, 154)
    p = _TPaint()

    def fn(x, z):
        n = _fbm(x, z, 1331)
        c = _lerp3((166, 170, 174), (198, 202, 206),
                   max(0.0, min(1.0, n * 1.5 - 0.2)))
        drift = 0.97 + 0.03 * _math11.sin(z * 0.5 + n * 3.0)
        c = _shade3(c, drift)
        s = _pnoise(x, z, 32, 1332)
        if s > 0.93:
            c = (128, 132, 138)                  # darker grain
        elif s < 0.05:
            c = (226, 230, 232)                  # bright shard
        return c
    p.fill(fn)
    return p.rows(), base


def tex_vitrified_tile():
    # "A floor of black glass tiles: tessellated octagonal
    # tiles of glossy black glass in a regular geometric
    # pattern, their grout lines forming a repeating
    # octagon grid."
    base = (58, 62, 68)
    p = _TPaint()

    def fn(x, z):
        lx, lz = x % 8, z % 8
        cut = min(lx + lz, (7 - lx) + lz, lx + (7 - lz),
                  (7 - lx) + (7 - lz))
        if cut < 2:
            return (118, 126, 134)               # grout corner
        c = _lerp3(GLASS_DEEP, GLASS_BODY, _fbm(x, z, 1341))
        if cut == 2:
            c = GLASS_FACET                      # tile rim light
        if _pnoise(x, z, 32, 1342) > 0.98:
            c = GLASS_GLINT
        return c
    p.fill(fn)
    return p.rows(), base


# --- (b) nether set: textures ---------------------------------------

def tex_nether_glass_floor():
    # "A floor of black glass: a perfectly smooth, glossy
    # black surface that reflects the darkness around it
    # like a dark mirror. No seams, no texture variation."
    # Registered for all three word-identical table rows
    # (floor / floor_basalt / floor_clairvoyance).
    base = (8, 8, 10)
    p = _TPaint()

    def fn(x, z):
        n = _fbm(x, z, 1351, periods=(4,))
        c = _lerp3((10, 12, 16), (30, 38, 48),
                   max(0.0, n - 0.52) * 1.6)
        if _h(1352, x, z) % 997 == 0:
            c = (120, 150, 170)                  # lone glint
        return c
    p.fill(fn)
    return p.rows(), base


def tex_nm_cartilage():
    # "A floor covering of thin cartilage webbing: a
    # translucent white membrane, slightly glossy and
    # organic, with fine web-like strands and a faintly
    # veined, flexible look."
    base = (196, 188, 176)
    p = _field((214, 208, 196), (230, 226, 216), 1361)
    rng = _random11.Random(1362)
    for w in range(26):                          # web strands
        x, z = rng.randrange(32), rng.randrange(32)
        dx, dz = rng.choice(((1, 0), (0, 1), (1, 1), (1, -1)))
        for i in range(rng.randrange(12, 30)):
            c = (244, 242, 236) if i % 5 else (206, 186, 182)
            p.set(x, z, c)
            x += dx + (rng.randrange(3) - 1 if rng.random() < 0.3
                       else 0)
            z += dz + (rng.randrange(3) - 1 if rng.random() < 0.3
                       else 0)
    return p.rows(), base


def tex_nm_floor_bone():
    # "A floor of impossibly hard bone: a smooth, dense bone
    # surface in an unnatural magenta-white hue, polished
    # and seamless... faint marrow-toned veining."
    base = (198, 168, 188)
    p = _TPaint()

    def fn(x, z):
        c = _lerp3((226, 196, 214), (238, 222, 230),
                   _fbm(x, z, 1371))
        if _fbm(x, z, 1372) > 0.60:              # magenta depth
            c = _lerp3(c, (212, 156, 196), 0.5)
        v = abs(_pnoise(x, z, 8, 1373) - 0.5)
        if v < 0.035:                            # marrow veining
            c = (186, 118, 166)
        if _pnoise(x, z, 32, 1374) > 0.97:
            c = (244, 238, 226)                  # polish sheen
        return c
    p.fill(fn)
    return p.rows(), base


# --- (c) sunken-helicopter set: textures -----------------------------

def tex_sunkenhelicopter_floor():
    # "A waterlogged helicopter aisle floor: a narrow metal
    # deck plate, cyan-tinted by the water over it, degraded
    # and corroded after long submersion, with algae film
    # and silt settled into its tread pattern." Registered
    # for both word-identical floor rows.
    base = (50, 70, 72)
    p = _TPaint()

    def fn(x, z):
        c = _lerp3((84, 116, 120), (104, 134, 136), _fbm(x, z, 1381))
        if _fbm(x, z, 1382) > 0.62:              # corrosion
            c = _lerp3(c, _HELI11_CORR, 0.6)
        if _fbm(x, z, 1383) > 0.58:              # algae film
            c = _lerp3(c, _HELI11_ALGAE, 0.45)
        if (x % 4, z % 4) in ((1, 1), (3, 3)):   # tread studs
            c = _shade3(c, 1.22)
        elif (x % 4, z % 4) in ((2, 2), (0, 0)):
            c = _shade3(c, 0.78)                 # silted lows
        return c
    p.fill(fn)
    return p.rows(), base


def tex_sunkenhelicopter_roof():
    # "A waterlogged helicopter roof panel: a curved sheet
    # of aircraft metal, cyan-tinted under the water, its
    # paint degraded and surface filmed with algae. The
    # metal skin is dented and corroding."
    base = (50, 70, 72)
    p = _TPaint()

    def fn(x, z):
        c = _lerp3((96, 128, 132), (116, 146, 148), _fbm(x, z, 1391))
        dent = _fbm(x, z, 1392, periods=(4, 8))
        if dent > 0.66:
            c = _shade3(c, 0.8)                  # dent shading
        if _fbm(x, z, 1393) > 0.60:
            c = _lerp3(c, _HELI11_ALGAE, 0.4)    # algae film
        if x % 16 == 0 or z % 16 == 0:
            c = (56, 78, 82)                     # panel seams
        elif (x % 4 == 0 and z % 16 == 8) or (z % 4 == 0 and x % 16 == 8):
            c = (140, 164, 164)                  # rivets
        if _fbm(x, z, 1394) > 0.70:
            c = _lerp3(c, _HELI11_CORR, 0.5)
        return c
    p.fill(fn)
    return p.rows(), base


# --- (d) warped set: textures -----------------------------------------

def tex_floor_warped():
    # "A warped stone floor from an otherworldly place:
    # rough stone slabs in an unsettling magenta-violet hue,
    # their carved patterns seeming to shift and crawl...
    # veins of brighter magenta running through darker
    # stone."
    base = (58, 38, 68)
    p = _TPaint()

    def fn(x, z):
        if x % 8 == 0 or z % 8 == 0:
            return (50, 32, 62)                  # slab grout
        slab = (x // 8, z // 8)
        c = _lerp3((104, 58, 116), (138, 82, 146),
                   _fbm(x, z, 1401 + slab[0] * 7 + slab[1]))
        d = _math11.sqrt((x % 8 - 3.5) ** 2 + (z % 8 - 3.5) ** 2)
        if 2.4 < d < 3.4:                        # carved ring
            c = (82, 42, 94)
        v = abs(_pnoise(x, z, 8, 1402) - 0.5)
        if v < 0.04:                             # bright veins
            c = (208, 96, 196)
        return c
    p.fill(fn)
    return p.rows(), base


def tex_warped_roof():
    # "A warped rooftop surface: flat, stone-like roofing in
    # a magenta hue, patterned with grooves and lines that
    # constantly shift and crawl."
    base = (88, 48, 86)
    p = _TPaint()

    def fn(x, z):
        c = _lerp3((136, 72, 130), (160, 92, 150), _fbm(x, z, 1411))
        if x % 6 == 0 or z % 12 == 0:
            c = (102, 50, 100)                   # grooves
        if _pnoise(x, z, 32, 1412) > 0.90 and x % 3 == 0:
            c = (216, 110, 200)                  # crawling vein dash
        if _pnoise(x, z, 32, 1413) < 0.04:
            c = (110, 58, 108)                   # stone speckle
        return c
    p.fill(fn)
    return p.rows(), base


# batch 11 registrations
TEXTURE_BUILDERS.update({
    # (a) vitrified terrain
    "t_vitrified_dirt": (11, tex_vitrified_dirt),
    "t_vitrified_floor": (11, tex_vitrified_floor),
    "t_vitrified_grass": (11, tex_vitrified_grass),
    "t_vitrified_sand": (11, tex_vitrified_sand),
    "t_vitrified_tile": (11, tex_vitrified_tile),
    # (b) nether set — the three glass-floor rows are
    # word-identical in the table; one builder (see header).
    "t_nether_glass_floor": (11, tex_nether_glass_floor),
    "t_nether_glass_floor_basalt": (11, tex_nether_glass_floor),
    "t_nether_glass_floor_clairvoyance": (11, tex_nether_glass_floor),
    "t_nm_cartilage": (11, tex_nm_cartilage),
    "t_nm_floor_bone": (11, tex_nm_floor_bone),
    # (c) sunken helicopter — floor rows word-identical.
    "t_sunkenhelicopter_floor": (11, tex_sunkenhelicopter_floor),
    "t_sunkenhelicopter_floor_rotator": (11,
                                         tex_sunkenhelicopter_floor),
    "t_sunkenhelicopter_roof": (11, tex_sunkenhelicopter_roof),
    # (d) warped set
    "t_floor_warped": (11, tex_floor_warped),
    "t_warped_roof": (11, tex_warped_roof),
})

BUILDERS.update({
    # (a) vitrified terrain
    "t_vitrified_bars": (11, build_vitrified_bars),
    "t_vitrified_bush": (11, build_vitrified_bush),
    "t_vitrified_column": (11, build_vitrified_column),
    "t_vitrified_curtains": (11, build_vitrified_curtains),
    "t_vitrified_edge": (11, build_vitrified_edge),
    "t_vitrified_fence_barbed": (11, build_vitrified_fence_barbed),
    "t_vitrified_stairs_down": (11, build_vitrified_stairs_down),
    "t_vitrified_stairs_up": (11, build_vitrified_stairs_up),
    "t_vitrified_wall": (11, build_vitrified_wall),
    "t_vitrified_wall_glass": (11, build_vitrified_wall_glass),
    "t_vitrified_window_frame": (11, build_vitrified_window_frame),
    # (b) nether set
    "t_nether_basalt": (11, build_nether_basalt),
    "t_nether_glass_wall": (11, build_nether_glass_wall),
    "t_nl_mist": (11, build_nl_mist),
    # (c) sunken helicopter
    "t_sunkenhelicopter_rotor": (11, build_sunkenhelicopter_rotor),
    "t_sunkenhelicopter_windshield_n": (11,
                                        build_sunkenhelicopter_windshield_n),
    # (d) warped set
    "t_folded_wall": (11, build_folded_wall),
    "t_unfolded_wall": (11, build_unfolded_wall),
    "t_wall_warped": (11, build_wall_warped),
})


# ---------------------------------------------------------------- batch 12
# FINAL BATCH — the last 19 unresolved terrain defs. Scope derived
# from the entity table (entities.md) alone: the gate's unresolved
# list after batch 11 was exactly these 19.
#  (a) MISC TERRAIN SINGLES (15): t_beehive_natural,
#  t_brick_oven_base, t_cvdbody, t_elevator_control_no_roof,
#  t_elevator_control_off_no_roof, t_gates_boom_barrier,
#  t_intercom_balthazar, t_leanto, t_milking_machine, t_missile,
#  t_missile_exploded, t_nanofab_body, t_nuclear_reactor,
#  t_rad_platform, t_saltwater_cube.
#  (b) VOID DEFS (4): t_floor_brood_fake, t_open_air,
#  t_open_air_rooved, t_open_air_rooved_outside — Joey's called
#  decision (2026-12-01): an EMPTY entry that seats and renders
#  as nothing, so the gate goes fully green.
#
# The void mechanism, established empirically in this batch
# (see generate.py's void branch + crates/engine/tests/
# void_entry_gate.rs):
#  * The loader ACCEPTS a zero-solid-voxel model:
#    PropModelData::parse only requires a non-zero size
#    product and a voxels hex string whose length matches
#    it; the palette may be empty because no index is ever
#    referenced. The entry therefore carries model: Some,
#    so the gate's model test passes.
#  * The fine path stamps nothing: stamp_terrain's Standing
#    branch clears the tile's standing volume, then stamps
#    the model's cells — zero of them — so the tile
#    contributes no fine-layer blocks at all.
#  * The coarse path samples nothing: the entry's layers are
#    fully transparent 32x32 RGBA (alpha 0 everywhere).
#  * Material fields mirror the base run's OWN t_open_air
#    entry (transparency "transparent", transparent true,
#    cutout false) — the voxelizer already marks open air
#    exactly this way.
#  The void path lives in generate.py (VOID_IDS), not in
#  BUILDERS/TEXTURE_BUILDERS: a void is neither a model nor
#  a texture, and the generator refuses to emit an id that
#  is not in the table / pinned list / builder set, so the
#  void branch is the only way these four land.

import math as _math12

VOID_IDS = {
    "t_floor_brood_fake",
    "t_open_air",
    "t_open_air_rooved",
    "t_open_air_rooved_outside",
}


def build_void_model():
    """The void entry's model: a 32x1x32 grid with NO solid
    voxels and an empty palette. solid_count is 0 by
    construction — that is the point of the entry."""
    return Model([32, 1, 32], [], [EMPTY] * (32 * 1 * 32))


# t_beehive_natural — "A natural beehive tucked into a cavity
# in a tree trunk: layered golden-yellow wax comb bulging from
# a dark hollow in rough bark, its surface a dense pattern of
# hexagonal cells. Bees swarm in and out of the opening..."
BEE_BARK = (96, 74, 52)
BEE_BARK_D = (74, 56, 40)
BEE_BARK_L = (120, 94, 66)
BEE_HOLLOW = (28, 20, 14)
BEE_COMB = (214, 168, 62)
BEE_COMB_D = (178, 134, 44)
BEE_COMB_L = (236, 196, 96)
BEE_BEE = (40, 32, 20)


def build_beehive_natural():
    b = Builder(28)
    # Trunk: rough bark column with vertical striping.
    for x in range(6, 26):
        for z in range(6, 26):
            r = (x * 7 + z * 13) % 100
            c = BEE_BARK_D if r < 30 else (BEE_BARK_L if r > 82
                                           else BEE_BARK)
            for y in range(0, 28):
                # slight taper at the top
                if y > 22 and (x < 8 or x > 23 or z < 8 or z > 23):
                    continue
                b.set(x, y, z, c)
    # Dark hollow on the front face (high z).
    for x in range(11, 21):
        for y in range(8, 21):
            b.set(x, y, 25, BEE_HOLLOW)
    # Golden comb bulging out of the hollow: layered, with
    # hex-cell dots and soft honey-light rims.
    for y in range(9, 20):
        for x in range(12, 20):
            for z in range(26, 30):
                c = BEE_COMB_D if y % 3 == 0 else BEE_COMB
                if (x * 3 + y * 5 + z * 2) % 7 == 0:
                    c = BEE_COMB_D
                if (x * 3 + y * 5 + z * 2) % 11 == 0:
                    c = BEE_COMB_L
                b.set(x, y, z, c)
    for y in range(9, 20):
        b.set(12, y, 29, BEE_COMB_L)
        b.set(19, y, 29, BEE_COMB_L)
    # Bees swarming at the opening — each one touching the
    # comb or the trunk face, never floating.
    for (x, y, z) in [(13, 19, 30), (17, 12, 30), (15, 18, 30),
                      (11, 15, 29), (20, 19, 30), (14, 10, 30)]:
        b.set(x, y, z, BEE_BEE)
    return b.build()


# t_brick_oven_base — "A low, flat-topped platform of carefully
# stacked fired bricks, yellowish-tan in color, laid in neat
# level courses to form the base of an oven that was never
# finished... no firebox opening or chimney."
OVEN_BRICK = (188, 162, 108)
OVEN_BRICK_D = (168, 142, 92)
OVEN_BRICK_L = (204, 178, 124)
OVEN_MORTAR = (148, 128, 94)


def build_brick_oven_base():
    b = Builder(8)
    for y in range(0, 7):
        for z in range(2, 30):
            for x in range(2, 30):
                course = y // 2
                joint = ((x + (4 if course % 2 else 0)) % 8 == 0)
                seam = (y % 2 == 1)
                if joint or seam:
                    c = OVEN_MORTAR
                elif (x * 5 + z * 3 + y) % 9 == 0:
                    c = OVEN_BRICK_D
                elif (x + z) % 11 == 0:
                    c = OVEN_BRICK_L
                else:
                    c = OVEN_BRICK
                b.set(x, y, z, c)
    # flat even top: brick tops with a mortar grid
    for z in range(2, 30):
        for x in range(2, 30):
            joint = ((x + 4) % 8 == 0) or (z % 8 == 0)
            b.set(x, 7, z, OVEN_MORTAR if joint else OVEN_BRICK)
    return b.build()


# t_cvdbody — "The main body of a chemical vapor deposition
# machine: a bulky dark-gray industrial apparatus, a large
# sealed metal chamber with heavy flanges, pipes and cable
# conduits running into its sides, and status fittings on its
# face."
CVD_DARK = (70, 72, 78)
CVD_DARK2 = (56, 58, 64)
CVD_STEEL = (120, 124, 130)
CVD_STEEL_D = (96, 100, 106)
CVD_PIPE = (88, 90, 96)


def build_cvdbody():
    b = Builder(28)
    # sealed chamber
    b.box(4, 0, 4, 27, 24, 27, CVD_DARK)
    # plinth
    b.box(3, 0, 3, 28, 1, 28, CVD_DARK2)
    # heavy flange bands, proud of the chamber
    b.box(3, 8, 3, 28, 9, 28, CVD_STEEL_D)
    b.box(3, 18, 3, 28, 19, 28, CVD_STEEL_D)
    # flange bolts on the front face
    for x in range(4, 28, 4):
        b.set(x, 8, 28, CVD_STEEL)
        b.set(x, 19, 28, CVD_STEEL)
    # pipes running into the sides
    b.box(0, 12, 12, 4, 14, 16, CVD_PIPE)
    b.box(27, 14, 10, 31, 16, 14, CVD_PIPE)
    b.box(12, 25, 12, 16, 27, 16, CVD_PIPE)
    # cable conduit down the front face
    b.box(24, 2, 28, 25, 22, 28, CVD_DARK2)
    # status fittings: small panel with a dark display and
    # three indicator lights, front face
    b.box(18, 14, 28, 23, 19, 28, CVD_STEEL_D)
    b.box(19, 17, 28, 22, 18, 28, (20, 24, 30))
    b.set(19, 15, 28, (90, 220, 110))
    b.set(21, 15, 28, (225, 165, 45))
    b.set(23, 15, 28, (200, 60, 50))
    return b.build()


# t_elevator_control_no_roof / t_elevator_control_off_no_roof —
# "An elevator control panel: a dark-gray metal faceplate
# mounted at standing height, with a column of floor buttons,
# a small indicator display, and a key switch." The _off
# twin is identical in form but dead: dark display, no lit
# button, duller face.
ELEV_FACE = (92, 94, 98)
ELEV_FACE_D = (70, 72, 76)
ELEV_POST = (60, 62, 66)
ELEV_BTN = (180, 180, 185)
ELEV_LIT = (90, 220, 110)
ELEV_AMBER = (225, 165, 45)
ELEV_DARK = (28, 28, 32)


def _elevator_panel(powered):
    b = Builder(27)
    # mounting post
    b.box(14, 0, 14, 17, 10, 17, ELEV_POST)
    # faceplate at standing height
    face = ELEV_FACE if powered else ELEV_FACE_D
    b.box(11, 10, 14, 20, 26, 17, face)
    # column of floor buttons on the front face
    for i, y in enumerate((13, 16, 19, 22)):
        c = ELEV_AMBER if (powered and i == 1) else ELEV_BTN
        b.box(14, y, 18, 15, y + 1, 18, c)
    # indicator display
    if powered:
        b.box(13, 24, 18, 18, 25, 18, ELEV_LIT)
        b.set(15, 24, 18, ELEV_DARK)
        b.set(16, 25, 18, ELEV_DARK)
    else:
        b.box(13, 24, 18, 18, 25, 18, ELEV_DARK)
    # key switch, bottom right of the plate
    b.box(18, 11, 18, 19, 12, 18, ELEV_DARK)
    b.set(18, 12, 18, (220, 220, 220))
    return b.build()


def build_elevator_control_no_roof():
    return _elevator_panel(True)


def build_elevator_control_off_no_roof():
    return _elevator_panel(False)


# t_gates_boom_barrier — "A control pedestal for a parking
# boom barrier: a compact post-mounted control box with a
# red-and-cyan marked face, buttons and a key switch for
# raising and lowering a nearby barrier arm."
BOOM_POST = (70, 74, 80)
BOOM_BOX = (142, 150, 158)
BOOM_RED = (200, 60, 55)
BOOM_CYAN = (60, 180, 200)
BOOM_GREEN = (40, 200, 80)


def build_gates_boom_barrier():
    b = Builder(26)
    # mounting post
    b.box(14, 0, 14, 18, 12, 18, BOOM_POST)
    # control box with a stepped lid
    b.box(11, 12, 13, 20, 24, 19, BOOM_BOX)
    b.box(12, 25, 14, 19, 25, 18, BOOM_BOX)
    # red-and-cyan marked face (front, proud of the box)
    b.box(12, 21, 20, 19, 23, 20, BOOM_RED)
    b.box(12, 20, 20, 19, 20, 20, BOOM_CYAN)
    # buttons + key switch below the stripe
    b.box(13, 16, 20, 14, 17, 20, BOOM_GREEN)
    b.box(16, 16, 20, 17, 17, 20, BOOM_RED)
    b.box(18, 16, 20, 19, 17, 20, (30, 30, 34))
    b.set(18, 17, 20, (220, 220, 220))
    return b.build()


# t_intercom_balthazar — "A hastily installed intercom panel:
# a plain light-gray metal box with a speaker grille and a
# push-to-talk button, with the microphone and speaker left
# dangling on their wires beside it instead of properly
# mounted. The wiring is exposed and improvised."
INTERCOM_BOX = (178, 180, 184)
INTERCOM_POST = (90, 92, 96)
INTERCOM_DARK = (40, 42, 46)
INTERCOM_WIRE = (30, 30, 34)


def build_intercom_balthazar():
    b = Builder(26)
    # mounting post + light-gray box
    b.box(14, 0, 14, 17, 12, 17, INTERCOM_POST)
    b.box(12, 12, 14, 20, 24, 17, INTERCOM_BOX)
    # speaker grille: dark dotted grid on the face
    for x in range(13, 20, 2):
        for y in range(18, 23, 2):
            b.set(x, y, 18, INTERCOM_DARK)
    # push-to-talk button below the grille
    b.box(15, 14, 18, 16, 15, 18, (195, 70, 60))
    # improvised wiring: a diagonal run across the face
    for i in range(4):
        b.set(12 + i, 23 - i, 18, INTERCOM_WIRE)
    # dangling microphone on its wire, left of the box
    for y in range(7, 12):
        b.set(12, y, 16, INTERCOM_WIRE)
    b.box(11, 4, 15, 13, 6, 17, (50, 52, 56))
    # dangling speaker on its wire, right of the box
    for y in range(9, 12):
        b.set(21, y, 16, INTERCOM_WIRE)
    b.box(20, 6, 15, 22, 8, 17, (60, 62, 66))
    return b.build()


# t_leanto — "A pine lean-to shelter: a slanted roof of
# layered pine branches and boughs, green-brown with needles,
# propped on poles against a support so one side is open."
LEANTO_NEEDLE = (70, 92, 56)
LEANTO_NEEDLE_L = (96, 108, 62)
LEANTO_BRANCH = (110, 88, 58)
LEANTO_POLE = (110, 88, 60)


def build_leanto():
    b = Builder(22)
    # support poles: tall pair at the back, short pair at
    # the front (the roof's low edge)
    for (x, z, h) in [(3, 4, 20), (28, 4, 20),
                      (3, 26, 9), (28, 26, 9)]:
        b.box(x, 0, z, x + 1, h, z + 1, LEANTO_POLE)
    # slanted roof: y 20 at the back (z=3) down to y 8 at
    # the front (z=27), three voxels thick, pine masses
    for z in range(3, 29):
        t = (z - 3) / 25.0
        ytop = round(20 - 12 * t)
        for x in range(2, 30):
            for dy in range(0, 3):
                y = ytop - dy
                if y < 0:
                    continue
                r = (x * 5 + z * 11 + y * 3) % 100
                c = (LEANTO_NEEDLE if r < 45 else
                     (LEANTO_NEEDLE_L if r < 80 else LEANTO_BRANCH))
                b.set(x, y, z, c)
    return b.build()


# t_milking_machine — "A dairy milking machine: a light-gray
# stainless steel unit with a cylindrical collection vessel,
# rubber-lined suction cups on flexible hoses, and a small
# pump housing with dials and fittings."
MILK_STEEL = (172, 177, 182)
MILK_STEEL_D = (140, 145, 150)
MILK_HOUSING = (150, 154, 158)
MILK_RUBBER = (26, 26, 30)
MILK_CUP = (30, 30, 34)


def build_milking_machine():
    b = Builder(20)
    # cylindrical collection vessel, brushed steel
    b.cyl_y(14, 15, 6, 0, 15, MILK_STEEL)
    b.cyl_y(14, 15, 6, 0, 1, MILK_STEEL_D)
    b.cyl_y(14, 15, 6, 14, 15, (150, 155, 160))
    # lid handle
    b.box(13, 16, 14, 15, 17, 16, (120, 124, 130))
    # pump housing with dials on top
    b.box(21, 0, 10, 28, 10, 20, MILK_HOUSING)
    for (x, z) in [(23, 13), (26, 16)]:
        b.box(x, 11, z, x + 1, 11, z + 1, (235, 235, 235))
        b.set(x, 11, z, (200, 60, 50))
    # black rubber hoses: stepped runs from the housing to
    # the vessel rim
    for i in range(6):
        b.box(21 - i, 8 + i, 15, 22 - i, 9 + i, 16, MILK_RUBBER)
    for i in range(5):
        b.box(21 - i, 4 + i, 12, 22 - i, 5 + i, 13, MILK_RUBBER)
    # suction cups at the vessel top rim
    for (x, z) in [(10, 12), (18, 12), (10, 18), (18, 18)]:
        b.box(x, 16, z, x + 1, 17, z + 1, MILK_CUP)
    # coiled tubing at the side, rings stacked against the
    # housing so each ring is attached
    for y in range(2, 9, 2):
        b.cyl_y(29, 15, 2, y, y, MILK_RUBBER)
    return b.build()


# t_missile — "A section of an intercontinental ballistic
# missile: a huge cylindrical segment of pale blue-gray
# missile body, smooth painted metal with panel seams, rivet
# lines, and stenciled markings."
MISSILE = (166, 180, 190)
MISSILE_D = (140, 156, 166)
MISSILE_L = (190, 202, 210)
MISSILE_RIVET = (120, 134, 144)


def _missile_surface_z(x):
    """Front-surface z of the r=13 cylinder at column x."""
    dx = x - 16
    return 16 + int(round(_math12.sqrt(max(0, 169 - dx * dx))))


def build_missile():
    b = Builder(32)
    # base ring
    b.cyl_y(16, 16, 14, 0, 2, (120, 128, 134))
    # main body
    b.cyl_y(16, 16, 13, 3, 30, MISSILE)
    # panel seams: darker rings
    for y in (10, 20):
        b.cyl_y(16, 16, 13, y, y, MISSILE_D)
    # rivet lines along the seams, on the cylinder surface
    for k in range(24):
        ang = k * _math12.pi / 12
        x = 16 + int(round(13 * _math12.cos(ang)))
        z = 16 + int(round(13 * _math12.sin(ang)))
        for y in (10, 20):
            b.set(x, y, z, MISSILE_RIVET)
    # stenciled markings: a pale panel with dark letter
    # blocks, hugging the front surface
    for x in range(13, 20):
        z = _missile_surface_z(x)
        for y in range(22, 26):
            b.set(x, y, z, MISSILE_L)
    for x in range(14, 18):
        z = _missile_surface_z(x)
        b.set(x, 23, z, (52, 58, 64))
        b.set(x, 24, z, (52, 58, 64))
    # top cap
    b.cyl_y(16, 16, 11, 31, 31, MISSILE_L)
    return b.build()


# t_missile_exploded — "A blown-out section of an ICBM: a huge
# cylindrical missile body segment in light gray, ruptured and
# peeled open with blackened, twisted metal around the breach.
# Scorch marks, torn panel seams, and exposed internal
# structure show this rocket is never going anywhere."
MISSILE_X = (170, 170, 172)
MISSILE_X_SCORCH = (58, 48, 42)
MISSILE_X_DARK = (34, 30, 28)
MISSILE_X_TORN = (92, 88, 82)
MISSILE_X_STEEL = (110, 112, 118)


def build_missile_exploded():
    b = Builder(32)
    # base ring
    b.cyl_y(16, 16, 14, 0, 2, (110, 112, 116))
    # lower body intact
    b.cyl_y(16, 16, 13, 3, 17, MISSILE_X)
    # upper shell (r 12..13): the front-right quadrant is
    # peeled away above a jagged edge that varies with angle
    for y in range(18, 31):
        for x in range(3, 30):
            for z in range(3, 30):
                dx, dz = x - 16, z - 16
                r2 = dx * dx + dz * dz
                if not (144 <= r2 <= 169):
                    continue
                ang = _math12.atan2(dz, dx)
                top = 20 + int(4 * _math12.sin(ang * 3.0))
                if 0 < ang < _math12.pi / 2 and y >= top:
                    continue  # peeled away by the blast
                c = MISSILE_X
                # scorch on the shell just outside the breach
                if (y >= top - 2 and
                        ((-0.35 < ang <= 0) or
                         (_math12.pi / 2 <= ang <
                          _math12.pi / 2 + 0.35))):
                    if (x * 3 + y * 7 + z * 5) % 3 == 0:
                        c = MISSILE_X_SCORCH
                b.set(x, y, z, c)
    # blackened interior ring (r 10..11), breached in the
    # same quadrant so the guts show through
    for y in range(18, 31):
        for x in range(5, 28):
            for z in range(5, 28):
                dx, dz = x - 16, z - 16
                r2 = dx * dx + dz * dz
                if not (100 <= r2 <= 121):
                    continue
                ang = _math12.atan2(dz, dx)
                top = 18 + int(4 * _math12.sin(ang * 3.0))
                if 0 < ang < _math12.pi / 2 and y >= top:
                    continue
                b.set(x, y, z, MISSILE_X_DARK)
    # exposed internal structure: steel ring bands at the
    # breach levels + a central pipe rising through the gap
    for y in (18, 26):
        for x in range(3, 30):
            for z in range(3, 30):
                dx, dz = x - 16, z - 16
                if 144 <= dx * dx + dz * dz <= 169:
                    b.set(x, y, z, MISSILE_X_STEEL)
    b.cyl_y(16, 16, 2, 10, 26, MISSILE_X_STEEL)
    # twisted flaps bent outward from the breach rims
    # (three voxels long: the shell rim is at 29, the grid
    # ends at 31)
    for i in range(3):
        b.set(29 + i, 22 - i // 2, 16, MISSILE_X_TORN)
        b.set(29 + i, 22 - i // 2, 17, MISSILE_X_TORN)
        b.set(16, 22 - i // 2, 29 + i, MISSILE_X_TORN)
        b.set(17, 22 - i // 2, 29 + i, MISSILE_X_TORN)
    b.set(31, 20, 16, MISSILE_X_SCORCH)
    b.set(16, 20, 31, MISSILE_X_SCORCH)
    return b.build()


# t_nanofab_body — "A nanofabricator: a great dark-gray column
# of advanced machinery, a self-contained miniature factory
# with a sealed build chamber, articulated robotic assembler
# arms visible behind a viewing panel, and layered printer
# gantries stacked inside."
NANO_DARK = (76, 79, 86)
NANO_DARK2 = (60, 63, 70)
NANO_BAND = (88, 91, 98)
NANO_GLASS = (150, 182, 192)
NANO_ARM = (52, 54, 60)


def build_nanofab_body():
    b = Builder(31)
    # main column + plinth
    b.box(8, 0, 8, 23, 30, 23, NANO_DARK)
    b.box(7, 0, 7, 24, 2, 24, NANO_DARK2)
    # layered printer gantries: proud bands
    b.box(7, 6, 7, 24, 8, 24, NANO_BAND)
    b.box(7, 24, 7, 24, 26, 24, NANO_BAND)
    # viewing panel on the front face, glassy
    for x in range(12, 20):
        for y in range(14, 23):
            b.set(x, y, 24, NANO_GLASS)
    # robotic assembler arms visible through the panel
    b.box(13, 15, 24, 13, 19, 24, NANO_ARM)
    b.box(13, 19, 24, 16, 19, 24, NANO_ARM)
    b.box(17, 16, 24, 17, 20, 24, NANO_ARM)
    b.box(17, 20, 24, 19, 20, 24, NANO_ARM)
    # status lights along the top edge
    for i, c in enumerate([(90, 220, 110), (225, 165, 45),
                           (80, 140, 230)]):
        b.set(12 + i * 3, 29, 24, c)
    # ports at the base front
    for x in (10, 20):
        b.box(x, 3, 24, x + 1, 4, 24, (40, 42, 48))
    # subtle vertical seams on the front
    for y in range(3, 30):
        b.set(9, y, 24, (64, 67, 74))
        b.set(22, y, 24, (64, 67, 74))
    return b.build()


# t_nuclear_reactor — "A naval nuclear reactor core
# installation: a massive cylindrical pressure vessel of heavy
# steel with a pale green painted finish, ringed with coolant
# pipes, valve wheels, and armored conduit. Bolted flanges,
# warning placards, and thick shielding walls..."
REACTOR_GREEN = (150, 176, 150)
REACTOR_GREEN_D = (120, 144, 120)
REACTOR_PIPE = (100, 118, 100)
REACTOR_SHIELD = (110, 130, 110)


def build_nuclear_reactor():
    b = Builder(30)
    # thick shielding skirt
    b.box(2, 0, 2, 29, 4, 29, REACTOR_SHIELD)
    # pressure vessel
    b.cyl_y(16, 16, 14, 5, 28, REACTOR_GREEN)
    # bolted flanges with bolt dots
    b.cyl_y(16, 16, 15, 6, 7, REACTOR_GREEN_D)
    b.cyl_y(16, 16, 15, 20, 21, REACTOR_GREEN_D)
    for k in range(16):
        ang = k * _math12.pi / 8
        x = 16 + int(round(15 * _math12.cos(ang)))
        z = 16 + int(round(15 * _math12.sin(ang)))
        b.set(x, 6, z, (90, 108, 90))
        b.set(x, 21, z, (90, 108, 90))
    # coolant pipes ringing the vessel
    for (px, pz) in [(16, 2), (16, 30), (2, 16), (30, 16)]:
        b.cyl_y(px, pz, 2, 5, 26, REACTOR_PIPE)
    # valve wheels on the pipe fronts
    for (px, pz) in [(16, 0), (16, 31), (0, 16), (31, 16)]:
        b.box(px - 1, 15, pz - 1, px + 1, 17, pz + 1,
              (150, 60, 55))
    # armored conduit across the front
    b.box(4, 24, 30, 27, 25, 31, (96, 112, 96))
    # warning placards on the front: yellow, flush on the
    # r=14 surface (the r=13 helper + 1 lands on it)
    for x in range(12, 16):
        z = _missile_surface_z(x) + 1  # r=14 surface
        for y in range(12, 15):
            b.set(x, y, z, (225, 190, 60))
    # stepped top cap
    b.cyl_y(16, 16, 12, 29, 29, (140, 164, 140))
    return b.build()


# t_rad_platform — "A radiation exposure platform: a pale blue
# industrial platform apparatus with a containment housing at
# its center, a hoist mechanism above it for raising a
# radioactive source from a shielded well, and heavy sealed
# doors. Warning trefoils and thick shielding..."
RAD_BLUE = (142, 172, 196)
RAD_HOUSING = (160, 186, 205)
RAD_FRAME = (110, 132, 152)
RAD_DOOR = (52, 58, 64)
RAD_TREFOIL = (225, 190, 60)


def build_rad_platform():
    b = Builder(20)
    # pale blue platform slab
    b.box(4, 0, 4, 27, 3, 27, RAD_BLUE)
    # containment housing at the center
    b.box(12, 4, 12, 19, 12, 19, RAD_HOUSING)
    # heavy sealed door on the housing front
    b.box(12, 5, 20, 15, 11, 20, RAD_DOOR)
    # hoist frame: posts at the housing corners
    for (x, z) in [(11, 11), (20, 11), (11, 20), (20, 20)]:
        b.box(x, 4, z, x, 18, z, RAD_FRAME)
    # crossbeam + cable + hook above the housing
    b.box(11, 18, 15, 20, 19, 16, RAD_FRAME)
    b.box(15, 13, 15, 16, 17, 16, (40, 44, 48))
    b.box(15, 12, 15, 16, 12, 16, (40, 44, 48))
    b.set(16, 11, 15, (40, 44, 48))
    # warning trefoil on the housing front
    for (x, y) in [(13, 8), (14, 9), (15, 8), (14, 7)]:
        b.set(x, y, 20, RAD_TREFOIL)
    b.set(14, 8, 20, (30, 30, 30))
    # trefoil on the platform top near the front edge
    for (x, y) in [(6, 4), (7, 4), (8, 4), (7, 4)]:
        b.set(x, 4, 26, RAD_TREFOIL)
    b.set(7, 4, 26, (30, 30, 30))
    return b.build()


# t_saltwater_cube — "A full volume of deep salt water:
# translucent blue water filling the whole space from surface
# to bottom, deep enough that feet cannot touch ground. Light
# fades with depth and faint suspended particles drift in the
# blue."
# Voxels cannot be translucent, so this is the honest
# approximation the format supports: a full 32^3 volume whose
# blue darkens with depth, with pale suspended specks. It
# reads as a solid block of deep water, not as a container.
def build_saltwater_cube():
    b = Builder(32)
    for y in range(32):
        t = y / 31.0
        c = _lerp3((96, 164, 212), (10, 48, 108), 1.0 - t)
        for z in range(32):
            for x in range(32):
                cc = c
                if (x * 7 + y * 13 + z * 17) % 67 == 0:
                    cc = _lerp3(c, (220, 235, 245), 0.5)
                b.set(x, y, z, cc)
    return b.build()


# batch 12 registrations — the 15 singles. The 4 void ids are
# NOT registered here: generate.py handles VOID_IDS on its own
# branch (a void is neither a model nor a texture).
BUILDERS.update({
    "t_beehive_natural": (12, build_beehive_natural),
    "t_brick_oven_base": (12, build_brick_oven_base),
    "t_cvdbody": (12, build_cvdbody),
    "t_elevator_control_no_roof": (12, build_elevator_control_no_roof),
    "t_elevator_control_off_no_roof": (12,
                                       build_elevator_control_off_no_roof),
    "t_gates_boom_barrier": (12, build_gates_boom_barrier),
    "t_intercom_balthazar": (12, build_intercom_balthazar),
    "t_leanto": (12, build_leanto),
    "t_milking_machine": (12, build_milking_machine),
    "t_missile": (12, build_missile),
    "t_missile_exploded": (12, build_missile_exploded),
    "t_nanofab_body": (12, build_nanofab_body),
    "t_nuclear_reactor": (12, build_nuclear_reactor),
    "t_rad_platform": (12, build_rad_platform),
    "t_saltwater_cube": (12, build_saltwater_cube),
})


# t_nl_broken_metal_floor — "A metal floor plate surface, pale
# cyan-gray steel, cratered and ruptured by impact with torn
# curled edges and radial cracks — and through the cracks and
# dents emanates a faint, eerie glow."
#
# This id is pinned in the 282 census but chain-resolves via
# looks_like to batch 10's t_broken_metal_floor, so it never
# appeared in any batch's unresolved list — and the gate's
# end state demands an OWN marked entry for every pinned id
# (282/282), not just resolution. It lands here, in the
# final batch, as its own asset: the same cratered plate
# geometry as the plain floor (same crater centre, same
# rupture shape — it IS the same plate type), with the eerie
# glow emanating through the cracks, the gash, and the
# deepest part of the bowl. Without the glow it would be a
# duplicate registration; with it, the two plates are
# blind-distinguishable.
def tex_nl_broken_metal_floor():
    base = (96, 106, 110)
    p = _field((150, 164, 168), (166, 180, 184), 10231,
               speckle=(138, 152, 156), speckle_amt=0.35)
    # panel seams + rivets (same plate as the plain floor)
    for i in range(32):
        for s in (0, 16):
            p.set(s, i, (110, 122, 126))
            p.set(i, s, (110, 122, 126))
    for (rx, rz) in ((2, 2), (14, 2), (18, 2), (30, 2), (2, 14),
                     (2, 18), (2, 30), (14, 30), (30, 30),
                     (30, 14), (18, 30), (30, 18)):
        p.set(rx, rz, (96, 108, 112))
    rng = _random10.Random(10232)
    for _ in range(90):  # dents and scuffs
        x, z = rng.randrange(32), rng.randrange(32)
        p.set(x, z, (128, 140, 144))

    # the same irregular rupture as the plain floor
    cx, cz = 12, 10
    for dz in range(-11, 12):
        for dx in range(-11, 12):
            d = _math10.sqrt(dx * dx + dz * dz)
            a = _math10.atan2(dz, dx)
            r = 6.0 + 1.8 * _math10.sin(3 * a + 1.7) \
                + 1.2 * _math10.sin(7 * a + 0.4)
            if d > r + 0.5:
                continue
            x, z = cx + dx, cz + dz
            if d < r - 1.2:  # dished, scorched bowl
                t = 1.0 - d / max(1.0, r)
                c = _lerp3((110, 118, 122), (56, 58, 62),
                           0.30 + 0.55 * t)
                if _h(10233, x, z) % 5 == 0:
                    c = (40, 38, 40)  # scorch blotch
                p.set(x, z, c)
            else:  # torn bright rim
                if _h(10234, x, z) % 3:
                    p.set(x, z, (198, 208, 212))
    for a in (0.4, 1.5, 2.6, 3.8, 5.3):  # radial cracks
        for t in range(1, 12):
            x = int(round(cx + t * _math10.cos(a)))
            z = int(round(cz + t * _math10.sin(a)))
            p.set(x, z, (58, 60, 64))
    # the torn gash, running off toward the corner
    for t in range(0, 15):
        x, z = 16 + t, 15 + t
        if x > 30 or z > 30:
            break
        p.set(x, z, (52, 54, 58))
        p.set(x + 1, z, (188, 198, 202))
        if t % 3 == 0:
            p.set(x, z + 1, (70, 74, 78))
    # a soft dented scorch patch instead of a second hole
    p.disc(28, 4, 2.6, (104, 110, 114))
    p.disc(28, 4, 1.4, (88, 94, 98))

    # THE GLOW: eerie pale-green light emanating through the
    # cracks, the gash, and the deepest part of the bowl.
    # Crack cores go bright; a one-pixel halo beside each
    # crack line goes dim, so the light reads as coming
    # THROUGH the metal rather than painted on it.
    GLOW = (150, 235, 205)
    GLOW_DIM = (80, 160, 130)
    for a in (0.4, 1.5, 2.6, 3.8, 5.3):
        for t in range(1, 12):
            x = int(round(cx + t * _math10.cos(a)))
            z = int(round(cz + t * _math10.sin(a)))
            p.set(x, z, GLOW)
            for (nx, nz) in ((x + 1, z), (x - 1, z),
                             (x, z + 1), (x, z - 1)):
                if 0 <= nx < 32 and 0 <= nz < 32:
                    if _h(10235, nx, nz) % 2 == 0:
                        p.set(nx, nz, GLOW_DIM)
    for t in range(0, 15):  # glow along the gash
        x, z = 16 + t, 15 + t
        if x > 30 or z > 30:
            break
        if t % 2 == 0:
            p.set(x, z, GLOW)
    # glow flecks in the deepest part of the bowl
    for dz in range(-3, 4):
        for dx in range(-3, 4):
            if dx * dx + dz * dz <= 9 and _h(10236, cx + dx,
                                            cz + dz) % 3 == 0:
                p.set(cx + dx, cz + dz, GLOW_DIM)
    return p.rows(), base


# The nl floor is a Texture row in the table; it registers
# here, in the final batch, for the reason in the builder
# comment above (gate end state: an own entry per pinned id).
TEXTURE_BUILDERS.update({
    "t_nl_broken_metal_floor": (12, tex_nl_broken_metal_floor),
})
