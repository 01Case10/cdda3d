# Vehicle Stage-G build — plan

Status: STARTED 2026-11-24 (Joey's go, after the slope-normals
plan closed at §15). Design settled in the 2026-11-24 prototype
thread: mockups v1–v3, profile approved ("profile and shape look
good"), tex6 colouring rules, engine captures in 98e2a0b. The
prototype (`~/workspace/vehicle-mockup/mockup3.py` +
`export_models.py`, out of repo) is the SPEC: this build ports it
into the engine so any vehicle composed from parts gets the
treatment at scene prep, not just the gallery car.

## 1. What Stage G is for vehicles

The closed catalog is the PARTS (462 vpart defs), not vehicles.
Per-role constructors turn a part's sprite into fine geometry;
a vehicle-level analysis pass over the part layout supplies the
zones the constructors need (cabin, deck line, front/rear); the
vehicle is composed at scene-prep time from the wire's per-part
tile/state/facing, so a modified vehicle is just a different
part list. Parts with no constructor keep today's coarse
textured stamp (option (b), 98e2a0b).

## 2. Architecture

- `vehicles::analysis` — VehicleModel + vpart names →
  `VehicleLayout` in the vehicle's own frame. Local tile coords
  ARE the parts' mounts (the wire's `mount` is the pre-rotation
  slot; `abs_pos` is its world placement). Zones: roof tiles
  (any part with the wire ROOF flag), glass tiles (windshield),
  cabin x-range (roof ∪ glass), roof front edge, vehicle
  front/rear tile x, row extent. Roles per part from the base
  id: roof / windshield / wheel / frame / seat / body panel /
  internal (engine_, tank, dashboard, horn_, wheel_mount_,
  vehicle_alarm, integrated_heater_small — no sprite, no
  constructor).
- `voxelizer::vehicle` — constructors + profile + colouring,
  sprite-injected like `props::model_for` (caller supplies
  base id → sprite). Output: one `PropModel` per occupied tile
  in vehicle frame, size [32, 96, 32] (mockup z × 2).
- `engine::scene_prep` — builds layouts for the frame's
  vehicles, resolves sprites from the tileset materials (the
  material's top-layer image, the same image the prototype
  read), converts to `PropModelData`, rotates by the vehicle's
  cardinal facing (derived from abs vs mount), stamps into the
  FineLayer at each tile's abs position. A tile with a composed
  model suppresses its coarse stamps; a vehicle tile with no
  constructed part keeps the coarse textured stamp.

## 3. The composition spec (from the prototype, mockup units;

48 per z-level in the prototype, 96 in the engine — ×2)

- CLEAR 9 (body floor), FRAME_Z (3, 11), DECK 26 (beltline),
  GLASS_TOP 40, ROOF_Z (40, 45), WHEEL_R 16, GLASS (70, 92, 110).
- Deck heightfield `deck_top_at`: front tile lerps DECK→17
  (hood leading edge), rear tile lerps 21→30, the tile ahead of
  the roof's rear edge lerps DECK→33 (rear-glass ramp zone),
  else DECK.
- Roof parts: sprite alpha extruded 40→top; rear edge of the
  rearmost roof tile slopes 41→45 over its first 8 columns;
  inset 4 from edges facing non-roof tiles. Crown + cabin
  enclosure (exporter): roof top = 45 − round(3·d²), d = lateral
  distance from the vehicle's lateral centre over its width;
  roof extended across the full cabin cross-section (door rows)
  at the roof tiles' x, plus a 4-column strip past the front
  roof edge where no roof segment exists.
- Windshield: per sprite pixel, body panel CLEAR→z1−3 in sprite
  colour, glass sheet z1−3→z1 in GLASS, z1 lerps GLASS_TOP at
  the cabin edge → DECK at the front edge.
- Frame/xlframe: alpha extruded 3→11. Seats: CLEAR+2→20.
  Other body panels: alpha extruded CLEAR→deck_top_at.
- Rear glass: on the rear tile's front half, glass sheet
  z1−3→z1, z1 lerps 30→41.
- Side glass + pillars on cabin edge rows (tiles in the cabin
  x-range that aren't glass tiles): outer row glass DECK→32,
  next two rows glass DECK→GLASS_TOP (tumblehome); the 4
  columns at the cabin's rear end are solid pillars
  (24, 26, 30) DECK→GLASS_TOP instead.
- Wheel constructor (per tile carrying a wheel part): disc at
  the tile's centre column, outer 3 rows on the vehicle's outer
  side, radius 16 around z=16; tyre colour = sprite top-centre
  pixel, hub = sprite centre pixel (|dx| ≤ 5).

## 4. The colouring spec (tex6 + one fix)

Per part, from its sprite: the 12 most frequent colours
(cleaning table), the dominant colour, the trim colour (most
frequent colour with luminance < 95 among the top 40, else
dominant × 0.55). Per fine row of a segment, by depth below
the segment top: depth < 1 → cleaned sprite colour; panels at
depth < 2 → trim; below → dominant with a downward gradient
(→ ×0.7 across the span, ×0.85 at the bottom unit). Glass is
uniform GLASS; wheels and pillars keep their constructor
colours. Body-panel SIDES unify: SIDE_PAINT = mean(door
dominant, halfboard dominant), SIDE_TRIM = door's most common
non-dominant colour — panel sides use those instead of their
own tables. Underbody: any non-wheel voxel below mockup
z 8.5 is shaded ×0.3 (shadow mass).

THE FIX (new vs the prototype — the hood squiggle, root-caused
2026-11-24): panel TOPS also unify. The prototype computed a
vehicle PAINT (median of the achromatic panel dominants) and a
`repaint()` shift (colour + PAINT − part dominant) but never
applied it; hood tops stayed per-part cleaned sprite colours
and jogged at tile seams. S2 applies repaint to the top rows
of achromatic panel parts (chromatic parts — the blue roof —
keep their own colours). Acceptance is measured: the composed
car's hood-tile top colours collapse to one paint family.

## 5. Slices

- S1: analysis + geometry composition for the car layout,
  flat placeholder colours. Gate: per-tile cell occupancy
  equals the prototype's `car_models.bin` exactly (the
  prototype is the spec).
- S2: the colouring spec incl. the top unification. Gate:
  colour assertions (glass uniform, roof chromatic-preserved,
  panel sides = SIDE_PAINT family, hood tops unified).
- S3: scene_prep wiring — capture path first (the profile
  capture switches from the prototype .bin to the engine
  composer; acceptance diff vs the §15 capture = hood tops
  only), then the frame path; coarse fallback intact.
- S4: pickup (cargo bed constructor: border walls + hollow
  floor) and bicycle (frame rails + the wheel constructor at
  full tile). Other vehicles fall back per tile until their
  roles are covered.
- S5: captures of all three, two-pass review per the prop
  rules; Joey's sign-off is acceptance.

## 6. Known limits (stated up front)

- Cardinal facings exact; diagonal facings compose in mount
  space and rotate by quarter turns, so a diagonal vehicle
  renders as its cardinal approximation (the coarse path has
  the same tile-aligned nature; the wire's continuous facing
  still drives interpolation).
- Per-frame re-stamp cost for moving vehicles is unmeasured
  (same open item as the fine props path generally).
- `#variant` sprites remain unreachable (the wire carries base
  ids only) — constructors see base sprites, as the prototype
  did.

## 7. S1 outcome (2026-11-24)

Done. `voxelizer::vehicle` holds the layout types, the zone
analysis and the composer (the engine adapts `VehicleModel`
to the layout in S3 — the voxelizer cannot depend on the
vehicles crate, and the vehicles crate's rule stands: models
are stamped at the parts' exported absolute positions; the
layout only describes the vehicle's internal arrangement).

The gate (`vehicle_stage_g_gate`) composes the real `car`
def with the real sprites and matches the prototype's
exported models on all 24 tiles — occupied-cell count and
FNV-1a hash of the sorted occupied indices, per tile.
Sensitivity verified: a 1-unit deck change (26 → 25) fails
the gate with per-tile drift; restored, it passes.
Voxelizer suite 116/116 undisturbed. Colours in S1 are the
segments' raw colours; S2 replaces them with the §4 spec.

## 8. S2 outcome (2026-11-24)

Done. `voxelizer::vehicle::Colorizer` ports the tex6 rules
(per-part tables from the sprites, cleaned tops, trim row,
side unification onto SIDE_PAINT/SIDE_TRIM, downward
gradient, underbody ×0.3) and applies the prototype's
unapplied `repaint()` to panel tops. Two porting traps
recorded: Python's `min` takes the FIRST of equal minima
(Rust's `min_by_key` takes the last — the clean() lookup
iterates by hand), and `round()` is half-even throughout.

Gates: `vehicle_color_gate` (voxelizer, synthetic sprites,
hand-computed values) 6/6 — paint median, cross-part top
unification with deltas preserved, chromatic exclusion,
side paint/trim, glass/wheel bypass, underbody. Engine
gate gains `car_colours_follow_tex6_plus_top_unification`:
the real car's PAINT is (41,41,41); 66% of achromatic
front-top voxels sit exactly on it (the hood mass — it sat
on halfboard's (153,153,153) before the fix); strongly
blue tops hold at ~47% (the roof is untouched). Failing-
first verified: with repaint disabled the on-paint share
is 0/4006 and the gate fails. S1 occupancy gate still
green — colouring does not move a single cell.

## 9. S3 outcome (2026-11-24) — wiring

`scene_prep::vehicle_fine_scene` composes every fully-named
vehicle in a VehicleScene into fine PropModels
(VEHICLE_PROP_ID_BASE 1,000,000, assistant-chosen) and
returns the covered tile set; all three fine paths (raster
unlit, raster lit, RT props) merge the result into the prop
scene and stamp coarse vehicles with the covered tiles
excluded (`vehicles::stamp_vehicle_mapped_except`). A
vehicle with ANY unnamed part stays fully coarse — partial
composition would mix two looks on one vehicle. Sprite
resolution reads the MaterialTable's top layer PNGs from the
textures dir; rotation is derived from mount deltas
(exact match, else least-wrong by dot product). Coarse
paths unchanged; voxelizer is now a real engine dependency.

Acceptance: the profile capture renders through the engine
composer (VehicleScene in, no prototype .bin). Quad count
identical to the prototype path (221,840). Diff vs the S15
capture: 0.73% of pixels (raster and RT alike), all inside
the car's bounding box, every sampled transition the old
per-part grey family moving onto the vehicle paint
(41,41,41) — glass, wheels, sides and the blue roof are
pixel-identical. Engine suite green (exit 0), vehicles +
voxelizer 130/130.

## 10. S4 outcome (2026-11-24) — pickup bed, bicycle, variants

Bed: Zones now computes bed_tiles (cargo_space tiles with
no roof part, flooded over 4-connected trunk tiles). On bed
tiles, cargo/trunk panels extrude to BED_FLOOR (14) inside
and keep deck height on a 4-wide rim facing any non-bed
tile — the bed reads hollow with walls and a tailgate. The
rear-glass pass is gated on the rear tile actually backing
a cabin (it previously painted a glass sheet over the
pickup's tailgate tiles).

Thin vehicles (single tile row, e.g. the bicycle): a bike
is a profile object, not a footprint. Footprint parts
extrude only in the centre band (rows 13..19); wheel
sprites are true side profiles and are mapped sprite-row →
height in rows 15..18, drawn after the tile's other parts
so the wheel wins the shared plane; generic parts cap at
20; "saddle" joins the seat branch; basketsm gets the
container rule (rim 26 / floor 17). First render had the
rear wheel swallowed by the basket's solid extrusion —
the deferred wheel draw + hollow basket fixed it.

State variants: NOT built. Open-door sprites exist in the
tileset (vp_door_full_left_open, vp_door_front_open_rot),
but choosing one needs the door's variant family, which
the wire does not carry — the same gap as the #variant
limitation from the (b) work. Named here, unscheduled.

Gates: vehicle_s4_gate 2/2 (bed floor/rim heights, thin
band + profile-wheel occupancy); the S1/S2 car gate is
unchanged and green — the car has no bed tiles and is not
thin, by construction.

## 11. S5 bike correction (2026-11-24, Joey's diagnosis)

Joey: the bicycle sprite is from a side view while the car
sprites are top down. Verified against the tileset: EVERY
bicycle-specific sprite is a side elevation (wheel_bicycle,
vp_saddle — handlebar curve over stem over saddle,
vp_foot_pedals — a crank, vp_basketsm_bike_rear), while the
generic vp_basketsm is top-down and xlframe does not
resolve in the material table at all (the bike's frame was
never drawn). The S4 band extrusions were therefore wrong
in kind, not degree.

New thin rule: on a thin vehicle every part is drawn as a
side elevation in the centre plane (draw_profile: sprite
rows -> height, rows 15..18), wheels deferred so they draw
over the parts behind them, and the tileset's bike variant
vp_<base>_bike_rear wins over the generic sprite when it
exists. Thin itself is now single-row AND no bed tiles —
a one-row cargo cart keeps the footprint treatment (its
sprites are top-down); the first cut profile-mapped the
S4 gate's one-row bed layout and the gate caught it.

## 12. Sprite-resolution fix (2026-11-24, Joey: "that still does not look like a bike")

Root cause, measured: the profile mechanism was fine; the
WHEELS were drawn from the wrong sprite. The bicycle
wheel's real art is rotation-keyed (vp_wheel_bicycle_rotE/
N/S/W — side elevation vs edge-on viewpoints); no material
exists under vp_wheel_bicycle (the part's tileset entries
are the multitile vp_wheel_bicycle_front/_rear, whose fg
is the rotation list). The composer's chain missed them
and landed on bare `wheel_bicycle` — a 20x20 item icon
from small.png whose alpha sits in the frame's top-left
(15px of margin beneath it), which the linear profile map
turned into a small wheel floating ~14 units up.

Audit of the 37 gallery vparts (old chain): most resolve
to their vp_ material; suffixed-variant art exists for
frame (vp_frame_horizontal), seat (vp_seat_rear),
halfboard, door_trunk (already hand-pinned); bare-keyed
entries are genuine for frame and seat; alternator_car/
truck, battery_car, stereo and horn_bicycle resolved to
their item sprites (under-hood parts; prototype parity,
left as-is); xlframe and tank resolve to nothing (tank is
internal by design; xlframe's art exists only as
connection-suffixed sprites with no entry reaching the
composer — the remaining frame gap on car and bike).

Fix, three layers:
- Composer (voxelizer::vehicle::resolve_part_sprite, now
  public): order is vp_<base>, then for wheel parts
  vp_<base>_front/_rear, then the fallback pins, then the
  bare name LAST (it is genuine for frame/seat but an item
  icon for wheels — order is the protection).
- Build (voxelizer): materials gain `sprite_layer` — for
  WHEEL entries whose fg is a rotation list, a dedicated
  layer holding the _rotE element (the canonical side
  elevation); every other entry's sprite_layer equals its
  top_layer. Scoped to wheels on purpose: other parts'
  rotation variants are same-projection redraws whose
  primary the composition is built on (an unscoped rule
  measurably drifted the car's doors/halfboards).
- Engine: Material parses sprite_layer (falling back to
  top_layer in older assets); vehicle_fine_scene's
  resolver reads it.

Gate: vehicle_sprite_gate — the wheel resolves to
vp_wheel_bicycle_front, its art is a grounded disc at
least 20px wide and tall, the composed wheel touches the
ground across at least 20 columns, and no wheel part
resolves to a bare name. Failing-first verified (icon:
"wheel art width 4px" via the _front entry's edge-on
primary). Car gate byte-identical throughout — the car
was never touched by the fix. The 5.1 golden gained only
sprite_layer fields (= top_layer on the fixture set).

Note: regenerating target/gallery_assets (required —
they were built before this change) also refreshed
scene materials from the current tileset source; the
committed car captures were NOT re-rendered in this
commit, so capture-level background drift vs the stale
assets is expected and is not vehicle drift (the car
models are pinned exactly by the S1 gate).

## 13. S7 synthesized frame tubes (2026-11-24, Joey: "Synthisise the tubes")

The approved invention from the S5 options, closing the
xlframe gap: on thin vehicles, compose_vehicle adds a
diamond frame in the centre plane after the part pass —
rear hub -> seat top, rear hub -> bottom bracket,
bracket -> seat top, bracket -> head, seat top -> head
(top tube), head -> front hub. Anchors are measured from
the resolved sprites' alpha bboxes (hub = wheel bbox
centre, bracket = pedals bbox centre, falling back to
the hub midpoint), so the tubes plug into the art as
drawn; seat top / head sit over the bracket at
TUBE_TOP_Z 25 (bracket -7 / +9 in x), inside the saddle
sprite's mass. Tube colour = the saddle/pedals sprite's
most common dark colour (the bike's reads brown off the
saddle art), tagged "pillar" so the colourizer passes it
through. Rasterization paints every integer column in
the run — a parameter-stepped diagonal skipped a column
at fractional endpoints (gate-caught).

Gate: vehicle_tube_gate 3/3 (chainstay gap column, top
tube, centre-plane containment), failing-first verified
for both fill assertions. Car and S4/S6 gates unchanged
and green — tubes are thin-only. With S6's wheel fix the
bicycle now renders as one connected object: two real
wheels, the saddle/pedals/basket slices, and the frame
tying them together.

## 14. Real-car scale, variant B (2026-12-08, Joey's call)

The prototype profile was z-level scale: roof 2.50–2.81 m,
beltline 1.63 m, and the wheel constructor mixed fine
columns with mockup-unit heights, drawing a 1 m wide ×
2 m tall ellipse. Diagnosis (car-diagnosis-iso-
measurements-2026-12-07.md) measured Ultica-ISO part art
(wheel disc 78–81 cm, halfboard deck 94 cm; no vp_wheel /
vp_roof / vp_frame ISO art exists) and Joey picked mockup
variant B over current (A) and an ISO compromise (C).

Profile now (mockup units, 1 unit = 6.25 cm): CLEAR 5.5,
FRAME_Z 4–8, DECK 15, GLASS_TOP 22, ROOF_Z 22–23,
SEAT_Z 7–17, BED_FLOOR 8 (deck-ratio scaled), glass sheet
1.5 thick (glass-band scaled), WHEEL_R 11 FINE cells on
both axes (0.69 m diameter, centre fine row 11, bottom at
the ground; vertical extent ÷2 into mockup units at the
put site). Derived lerps: hood DECK→13, trunk 13→19,
rear-glass ramp DECK→20, rear glass 19→ROOF_Z.0, roof
rear slope ROOF_Z.0→ROOF_Z.1, crown drop 0.5·d² inside
the 1-unit slab, side-glass tumblehome step at 6/14 of
the glass band, underbody shadow below CLEAR−0.5.

Roof colour is the vehicle paint (Colorizer::roof_colour),
not the fixed blue [24,123,180] — vp_roof is blue for
every car in the tileset, a convention, not a colour.
The cabin enclosure no longer extends over part-less
tiles (the city stub's (0,±1) roof slab floated at 2.5 m).
City stub cars gained door (0,±1) and halfboard (±1,±1)
parts in citygen (city.toml regenerated), matching the
real car def's mounts; city/driving/vehicle gates green.

Gates: vehicle_real_scale_gate (new, 5 tests pinning roof
row 43–45, deck row 28–30, wheel ~22×22 fine on the
ground, no roof over part-less tiles, roof = paint) —
0/5 on the old profile, 5/5 after. S1 occupancy fixture
re-baselined (failed on every tile first); the colour
gate's blue-top share went 47% → 0.3% and its assertion
inverted, as did vehicle_texture_gate's blue-added check.
The city capture then exposed the deeper gap: the wire
paths (raster `prepare_raster_wire` props arm, RT
`build_rt_scene_wire_props`) only coarse-stamped vehicles
with per-vpart materials — fine composition ran only on
fixture/gallery paths, so city cars were 3-block slabs
with a blue vp_roof top regardless of the composer. Both
wire arms now seat `vehicle_fine_scene` models and
suppress covered tiles' coarse stamps
(`stamp_vehicles_except_mapped`; a vehicle that does not
compose keeps its textured coarse stamp). Failing-first:
wire_vehicle_gate's textured prep added 38 quads over the
bare world before, thousands after (9/9).

## 15. Height classes (2026-12-08, Joey approved the mockups)

One sedan profile composed every vehicle at 1.44 m: buses,
cube vans, semi cabs and armored hulls wore the sedan
roofline with air between the 0.94 m beltline and the roof
slab. The composer now assigns a height class from part
composition (`classify_features`, never the prototype name —
the composer only sees parts) and each class carries its own
profile (clearance / deck-or-sill / glass band / roof, mockup
units): sedan 5.5/15/22/22–23 (variant B, byte-identical,
hash-pinned), SUV-wagon-pickup 7/18/28/28–29 (1.81 m), van
6/20/32 with box roof 46–47 (2.94 m) and cab roof 33–34
(2.13 m) per column, bus 6/24/46/50–51 (3.19 m), truck
7/22/40/44–45 (2.81 m, flatbed bed deck 20 = 1.25 m),
armored light 8/20/27/29–30 (1.88 m), armored heavy
8/26/38/42–43 (2.69 m, deck = hull shoulder, glass top =
vision-slit top), heli 6/20/36/39–40 (cabin 2.50 m). Thin
bicycle/motorcycle keep the landed 1.10/1.20 m profiles.
Derived heights follow the sedan offsets (frame clear−1.5..
clear+2.5, seat clear+1.5..deck+2, nose deck−2, glass sheet
scaled by band); bed floors, heli glass top/clearance and
the armored slit depth (3 units) are assistant-chosen.
Principal wheels take the mockup radii (SUV wheel 13 fine,
van wheel_wide 15, bus/truck wheel_wide 16, armored
wheel_armor 15 light / 16 heavy); other variants keep their
landed radii.

Walls reach the roof: board/hdboard/clothboard/stowboard/
door_shutter/opaque-door parts under the roof extrude to the
roof underside; doors carry the class glass band plus header
(armored doors a vision slit over solid hull); bus window
tiles are vertical glass with pillars, not sloped wedges;
reinforced_windshield slopes like a windshield. A broken
wall/door takes its band with it (frame-through damage
unchanged). (The turret unnamed-def blocker and the
missing rotor both landed later — §16 rotor, §17 turret.)

Assignment rule (mockup README tree, refined by validation
over all 253 concrete prototypes): rotor → heli; width 1
with no roof → thin; wheel_armor, or hdroof/hdboard with
roof coverage < 0.4 → armored (heavy if seat ≥ 6 or
length ≥ 9); aisle ≥ 3 with seat ≥ 10, or a full window
band (aisle ≥ 5, roof tiles ≥ 40, windshields ≥ 15,
board < 8) → bus; board ≥ 8 with roof coverage ≥ 0.4 → van;
wheel_wide → truck, or SUV height on a car-width (≤ 4 tile)
body (passenger/cargo vans); length ≥ 7 → SUV; else sedan.
Distribution over the 253: sedan 106, thin 46, SUV 36,
van 20, heli 16, truck 11, armored heavy 8, bus 6, armored
light 4. Refinements vs the mockup tree, each from a
systematic misassignment in the sweep: security/prisoner
vans and the Tatra (hd parts over a full van/truck body)
land in Truck, not ArmoredLight; the two military cargo
trucks (differing only in troop seats) both land heavy;
the prison bus (aisle + window band, almost no `seat`
parts) lands Bus; car-width wheel_wide vans land at SUV
height, not truck-cab height. Accepted fallback landings:
limousine in SUV, rotorless Osprey wreck in Bus, trains in
Van/Bus, boats in Sedan/SUV, tour bus in Van.

Bus z-level: the fine stamper caps a model at the layer
depth (`stamp_model_rotated`, mesher/src/fine.rs — height >
depth_z is `ExceedsTile`), so a 102-row bus model cannot
stamp as one model. The composer splits rows past 96 into
an overflow model keyed one z-level up and
`vehicle_fine_scene` places it above its mount tile (only
exact mounts count as covered, so the overflow never
suppresses a coarse stamp on the level above). The bus
composes at the full 3.19 m; nothing is capped at 3.00 m.

Truck-cab tweak (Joey 2026-12-08: "the semi truck scale
looks weird; the cab is way bigger than the back"): the
footprint is faithful (tractor unit, sleeper roofed over
3 of 9 tiles, bare chassis behind), but full-width walls
and roof at 2.81 m over a 5-tile body read as one cargo
box, with a full-tile windshield ramp. A truck *cab* —
Truck class, roof span 1–3 columns, windshield ahead of
the roof, so cargo-box trucks (security/prisoner vans)
keep their box — now insets above the deck by 12 fine
cells a side (assistant-chosen; walls, door glass band,
windshield wedge and roof slab all move in, the outer
band stops at the deck as a fender/step ledge, mirrors
get an arm to the inset side), the windshield slope
steepens to an 18-cell run then flat cowl, and roofed
columns behind the cab column (the sleeper) step 2 units
below the cab roof with a riser at the seam, so cab and
sleeper read as two volumes. Same footprint, same 2.81 m.
Flatbed (cab only) gets inset + steep windshield, no
step, and reads better for it. Gate test
`truck_cab_inset_steep_windshield_sleeper_step` failing-
first (upper cab span 160 fine cells before, ≤136 after;
sleeper top row 85 vs cab 89). Renders:
semi_truck-composer-v2.png / flatbed_truck-composer-v2.png
in the folder below.

Gate: vehicle_height_class_gate (6 tests — heights per
representative from the real fork layouts, bus overflow
level, walls-to-roof, assignment on the 13 representatives,
assignment + distribution over all 253 prototypes via
committed fixtures) — 0/5 on the pre-class composer
(SUV top row 45, cube-van wall top 45, no bus overflow),
6/6 after (5 height-class + 1 truck-cab). vehicle_wheels_damage_gate 8/8 (undamaged sedan
hash unchanged; its hdroof fixture now samples the
armored-light roof row 59 instead of sedan row 45),
real_scale 5/5, color 6/6, s4 2/2, tube 3/3, stage_g 2/2,
sprite 2/2, texture 4/4, wire_vehicle 9/9. Visual sign-off
is Joey's; composer renders in
~/workspace/your_files/vehicle-height-classes-built-2026-12-08/
(labelled, not engine captures).

## 16. Helicopter rotor assets (2026-12-08, Joey: "create assets for the helicopter")

Inventory first: 16 of the 253 prototypes are heli class
(2seater2 ×2 + wreck, SmallFlier1–3, Medevac1–2, Apache
×3, Osprey ×2, Blackhawk ×3; the rotorless Osprey wreck
lands in Bus). Rotor parts in the fork data:
`small_civilian_rotors` (8 prototypes), `heavy_duty_military_rotor`
(Apache ×3), `heavy_duty_military_blackhawk_rotors` (×3),
`heavy_duty_military_osprey_rotors` (Osprey 2a twin, 2b
single). None has an Ultica sprite (no `vp_*rotor*` entry
exists), and no tail-rotor or skid part exists in any heli
prototype's part list — so the main rotor is synthesized
(like the bicycle frame tubes, Joey-approved invention,
never presented as tileset art) and no tail rotor or skids
are invented.

The composer (`rotor_assets` in vehicle.rs) builds mast +
swashplate + hub + four blades over an engine-deck fairing
(doghouse; Osprey: wingtip nacelle). Diameters are the
fork's own `rotor_diameter` metres (vehicleparts/rotor.json):
small civilian 8, Apache 15, Blackhawk 16, Osprey 11; the
fork descriptions say four blades, composed static in an X
(45° to the axes, so iso/side/front/top all read; no
animation). Assistant-chosen, marked: blade plane height
(small civilian blade top 2.81 m, hub cap 2.88 m over the
2.50 m cabin; military/Osprey blade top 3.19 m, hub cap
3.25 m — crossing the 3.0 m z-level, so rows past 96 split
into the overflow model like the bus), chord 3.5% of
diameter at the root tapering to 55% at the tip,
hub/mast/fairing proportions, and the centreline snap (a
single rotor within a tile of the fuselage centreline sits
on it — the 2seater2 mount is half a tile off centre;
twin/wingtip mounts stay at their mounts). Colours sampled
2026-12-08 from related real art in the Ultica pack: blade
71/196/135 grey (main/tip/leading edge) from
`vp_blade_horizontal`, mast/hub 59/41 grey from
`vp_frame_cross`; the fairing takes the vehicle paint.
Damage follows the part: broken rotor emits nothing
(roof/frame shows through), partial darkens. No rotor part,
no rotor — sedan composition byte-identical.

Placement: blades overhang tiles with no mount, and
`vehicle_fine_scene` used to drop composed models with no
mount at their tile (only the bus overflow was placed), so
the blades would have truncated to the footprint in-game.
Overhang models now place by the vehicle transform
(reference mount + quarter-turn rotation of the tile
delta, the same rotation the model itself gets; diagonal
facings take the same least-wrong turn as before). Only
exact mounts count as covered, so an overhang never
suppresses a coarse stamp. This also places the one-cell
wheel-disc tip that overhangs a front tile.

Gates: vehicle_heli_rotor_gate (voxelizer, 5 tests —
2seater2 real layout: blades above cabin row 79, tip
radius ~128 fine cells = 8 m, X quadrants; broken absent /
partial darkened; military 15 m + overflow level; Osprey
twin at mounts; sedan hash pinned pre-change) failing-first
(0/5, top row 79, no blades), vehicle_heli_rotor_gate
(engine, overhang placement at 0 and 1 quarter turns)
failing-first on the old placement, height-class gate heli
top row 79→91 (hub cap; cabin row still pinned by the
broken-rotor test). Composer renders (labelled, not engine
captures) in ~/workspace/your_files/heli-rotor-assets-2026-12-08/;
visual sign-off is Joey's.
## 17. Turret wire fix (2026-12-08, Joey: "fix the coarse wire issue")

`turret_<gun>` parts (armored_car/apc/humvee and 12 other
prototypes) had no static vpart def: the game synthesizes
one per mountable gun at load (0.I-1 src/veh_type.cpp:
568-632, copy of `turret_generic` + gun id/description/
colour, USE_TANKS/USE_BATTERIES plumbing flags,
get_looks_like classes, "mounted %s" name). The sim-defs
importer now reproduces that synthesis (237 defs; table
13,532 -> 13,769), so the vehicles spawn in the sim and
derive named on the wire. One deviation: migrated/
blacklisted guns are not hidden (NO_INSTALL_HIDDEN) — the
importer does not load migration/blacklist data; the flag
only hides an install-menu entry.

Composer: a turret part extrudes its real Ultica CROWS
sprite in plan over the roofline — vp_mounted_<gun> /
vp_<gun> / turret_generic resolution (the tileset keys the
art by gun, never vp_turret_*), tan surround masked out by
corner colour, mount ring +3 units over the roof
underside, housing to +6, dark gun/barrel pixels in the
top band to +8 (0.44 m proud of the roof surface;
assistant-chosen heights). Broken turret/mount emits
nothing (frame-through). Guns whose art the tileset lacks
(m2browning, mark19, 3-inch cannon, atgm) wear the generic
machine-gun CROWS art, matching their in-game looks_like
class except atgm (launcher class would draw the TOW tube;
the composer only sees the base id, not the def's
looks_like).

Resilience: `vehicle_fine_scene` is per-tile now — one
unnamed part leaves only its tile coarse (placeholder in
the layout, its fine/overflow model dropped, tile not
covered), the rest of the vehicle composes fine.

Gates: sim vehicle_turret_gate 3/3 (synthesis, sweep of
all 249 concrete 0.I-1 prototypes' parts, armored spawns),
voxelizer vehicle_turret_gate 3/3 (sprite resolution,
roof composition, broken absent), engine
vehicle_turret_wire_gate 2/2 (armored/apc/humvee fine on
the wire with turret above the roofline; unnamed-part
per-tile fallback) — all failing-first on the pre-fix tree.
