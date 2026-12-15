# sim-defs — full CDDA def importer (Phase 11, slice S1a)

Generates the sim-server's `TileDefs` table from the **real** CDDA
JSON data at the pinned commit (Joey's Option C decision,
2026-11-23: full real import, everything), mirroring the semantics
of the fork's real adapter
(`fork/src/voxel_ipc/voxel_real_adapter.cpp`: `tile_defs()`,
`hot_flags_of()`, `item_wire_id()`).

## Usage

```sh
python3 tools/sim-defs/sim_defs.py census    # -> generated/census.json
python3 tools/sim-defs/sim_defs.py build     # -> generated/defs.json
                                             #    + generated/build_report.json
python3 tools/sim-defs/sim_defs.py validate  # -> generated/validation.json
                                             #    exit 1 on any violation
```

Python 3, stdlib only. Paths default to this repo's
`fork-src/cdda/data/json` and `fork-src/cdda/src/mapdata.h`;
override with `--data` / `--mapdata` / `--out-dir`. The fg/bg
join reads the composed tileset config bundled with the data
tree (`<tree>/gfx/UltimateCataclysm/tile_config.json`); override
with `--tile-config`.

Entries are found by their `"type"` field across **all** folders
under `data/json` (terrain/furniture live in
`furniture_and_terrain/`, monsters in `monsters/`, items in
`items/`, vehicle parts in `vehicleparts/`, traps in `traps.json`,
field types in `field_type.json` + `fields/`, and strays elsewhere).
Files that fail to parse or are not top-level lists are counted in
the census report, never silently skipped (at the pinned commit:
3,353 files, 0 parse failures, 0 non-list files).

## What build emits

`generated/defs.json`: `{protocol_version, source, connect_groups,
defs}` where each def is one wire `TileDef`
(`schema/cdda_ipc.fbs`): `{id, string_id, name, kind, flags,
hot_flags, connect_groups, connects_to_groups, rotate_to_groups,
open_result, close_result, bash_result, looks_like, roof_result,
fg_ref, bg_ref}` plus a sim-internal `move_cost` (below; not a
wire field). Kinds: Terrain=0, Furniture=1, Trap=2, Field=3,
Monster=4, Item=5, VehiclePart=6.

- Turret synthesis (2026-12-08): `turret_<gun>` vehicle parts
  have no static JSON def — the game synthesizes one per
  mountable gun at load (0.I-1 `src/veh_type.cpp:568-632`:
  copy of `turret_generic` + gun id/description/colour,
  `USE_TANKS`/`USE_BATTERIES` plumbing flags, `get_looks_like`
  classes, "mounted %s" name; `turret_generic` then hidden).
  The importer reproduces it over the resolved items (237
  defs on 0.I-1; table 13,532 → 13,769, VehiclePart 462 →
  699). Without it armored_car/apc/humvee cannot spawn in the
  sim. Deviation: migrated/blacklisted guns are not hidden
  (`NO_INSTALL_HIDDEN`) — migration/blacklist data is not
  loaded; the flag only hides an install-menu entry. Their
  `looks_like` targets are item/tileset ids by the game's
  design, classified in `find_dangling` by construction, and
  validate recomputes the synthesized count from source.

- `move_cost` (terrain/furniture only, added 2026-11-23): the
  game's passability input — terrain JSON `move_cost`
  (`ter_t::load`, optional, default 0 = impassable) and furniture
  JSON `move_cost_mod` (`furn_t::load`; a negative modifier makes
  the tile impassable). The sim's registry carries it and
  `crates/sim` passability mirrors `map::move_cost_ter_furn`
  exactly. Validate spot-checks the ground truth (walls, trees,
  closed doors, windows, fences = 0; floor/grass/open door = 2;
  `f_bookcase` = −1; `f_table` = +2).

- `hot_flags` (terrain/furniture only): the `ter_furn_flag` enum
  order is **parsed from `fork-src/cdda/src/mapdata.h`** (139 flags
  at the pinned commit), never hardcoded. JSON flag `"TRANSPARENT"`
  maps to `TFLAG_TRANSPARENT`. Only enum indices < 64 set bits —
  the real adapter truncates the same way; later flags stay in the
  string `flags` list. Flag strings with no enum entry are counted
  and listed in `build_report.json` (16 distinct at the pinned
  commit, e.g. `RUG`, `NO_DECONSTRUCT`, `BARRICADABLE_WINDOW`,
  and one apparent upstream typo, `EASY_NO_DECONSTRUCTDECONSTRUCT`
  — these are flags the game's ter/furn loader does not resolve
  into `ter_furn_flag` either).
- Connect groups (terrain/furniture only): JSON
  `connect_groups`/`connects_to`/`rotates_to` (string or list of
  names) are mapped to indices by the load order of
  `data/json/connect_groups.json` (40 groups). Unknown names are
  counted/listed in the build report (0 at the pinned commit).
- Transforms: `open`/`close` are plain string fields;
  `bash_result` is `bash.ter_set` (terrain) / `bash.furn_set`
  (furniture); `roof_result` is `roof` (terrain only);
  `looks_like` is taken for every kind.
- `fg_ref` / `bg_ref` (Phase 11 follow-up, 2026-11-24): joined
  from the composed tileset `tile_config.json` bundled with the
  data tree (UltiCa), keyed by string id — string ids are global
  in the tileset, exactly as in the fork adapter's `FgBgRefs`
  table (`refs.lookup(string_id)`, no `looks_like` resolution).
  The value is the entry's **primary** sprite index (highest
  weight, ties by list order — the tileset crate's
  `SpriteRef::primary` convention, ported from
  `crates/tileset/src/lib.rs`; the port was cross-verified
  value-for-value against the crate's `fg_refs` tool: 12,143 ids,
  0 diffs). Refs are section-local composed indices, matching the
  schema's single-int fields. A def whose string id has no
  composed entry, or whose entry's slot has no index primary,
  keeps **-1** — indices are never invented. Against the 0.I-1
  tree: 12,143 tileset ids (12,139 with fg, 2,654 with bg);
  of the 13,769 defs, 5,028 gain an fg ref and 1,181 a bg ref
  (the 237 synthesized turrets keep -1: the tileset has no
  `turret_<gun>` entry, exactly as the fork adapter's
  string-id lookup leaves them).
  The remaining fg -1s are 8,500 defs with no tileset entry at
  all (6,600 of them items — UltiCa tiles only a fraction of the
  item universe) plus 4 items (`pie`, `pie_maple`, `pie_meat`,
  `pie_veggy`) whose composed entries carry a bg but no fg slot.
  Per-kind coverage is in `build_report.json` (`fg_bg`); validate
  recomputes the join and fails on any mismatch, and spot-checks
  pin `t_door_c` (6076, 6077), `mon_zombie` (12548, 12377),
  `t_floor` (6317, -1), and `pie` (-1, 1445).
- Names: strings pass through; translation dicts take `str`
  (then `str_sp`/`str_pl`); field types take their first
  intensity level's name (the adapter's `field_type::name(0)`).
  Entries with no name at all fall back to their string_id
  (56 traps, 226 vehicle parts at the pinned commit — their JSON
  genuinely carries no name).
- Parity P1 menu data (2026-11-30, divergence map §4.2;
  sim-internal like `move_cost`, never on the wire): per-def
  `description` prose; a per-item `item` summary — weight (g),
  volume (mL), length (mm; from `length` or `longest_side`),
  category, materials, price (cents), charges/count,
  ammo_type, qualities, use-action names, and
  armor/comestible/book/tool/gun/ammo summaries read from the
  resolved entry (in 0.I-1 the subtype data lives on the item
  root — there are no `book`/`comestible` sub-objects, and
  quantities/prices are unit strings: "657 g", "3 L",
  "7 USD 50 cent", "1 kUSD"); terrain/furniture `coverage`,
  `examine_action` (object form reduced to its `type`), and
  deconstruct/bash yield item-id lists; plus top-level
  sections `item_categories` (id → name, sort_rank),
  `recipes` (the full corpus — 5,629 emitted of 5,632 raw
  rows, 3 abstracts; recipes carry no `id` in the JSON, so
  they are keyed by result + variant + id_suffix through the
  same inheritance resolution), and `meta` (MOTD text with
  comment lines stripped, 138 tips). Per-parser unparsed-form
  counts land in `build_report.json` (`parity_p1`) and are 0
  at the pinned commit; validate recomputes the recipe and
  category counts from source and spot-checks the values the
  sim's `data_gate` pins. The sim side is
  `crates/sim/src/defs.rs` (`ItemInfo`, `Recipe`,
  `DefRegistry::recipes_for_result` / `recipes_in_category`).
- Vehicle-editing slice 0 (2026-12-14, plan
  `vehicle-editing-menu-plan-2026-12-14.md` §2.5; sim-internal,
  never on the wire): every VehiclePart def carries a `vpart`
  block read from the resolved entry — install `item`,
  `durability`, `location` slot, `categories`,
  `fuel_type`/`fuel_options`, cargo `size_ml` (JSON `size`, a
  volume; the one bare-int form parses as millilitres, the
  game's units convention), `breaks_into` yields (ranges split
  into `_min`/`_max`; the bare-string form is an item-group
  id), `abstract` (always false — abstract entries are
  copy-from parents and are never emitted), and
  install/removal/repair `requirements` in the recipe
  requirement shape (skills, `time_seconds`, components/tools
  alternative groups, qualities) with `using` bundles folded
  through the same `build_requirements` expansion recipes use,
  so one requirement evaluator serves both. Synthesized
  turrets inherit `turret_generic`'s block with the gun as
  `item`, exactly as their entries are synthesized; the
  install/removal skills and times the game computes for
  turrets at load (`veh_type.cpp`) are not emitted — a
  declared gap. Census at the pinned commit (699 parts: 462
  JSON + 237 turrets): item/durability/categories 699,
  requirements 670 (install 630, removal 660, repair 363),
  location 621, fuel_type 64, fuel_options 14, size_ml 101,
  breaks_into 679; every `item` reference resolves to an Item
  def (zero dangling). Per-field counts land in
  `build_report.json` (`vehicle_editing_slice0`); validate
  spot-checks wheel/frame/engine_v8/turret_m249. The sim side
  is `crates/sim/src/defs.rs` (`VPartInfo`,
  `VPartRequirements`), gated by
  `crates/sim/tests/vpart_defs_gate.rs`.
- Classic-menus slice 2b (2026-12-15, durability/repair/
  item properties; sim-internal, never on the wire): a
  top-level `materials` section (193 resolved `material`
  entries: name, `repaired_with`, `repair_difficulty`,
  `resist` per damage type, `dmg_adj`, `chip_resist`);
  per-item `warmth`, item `flags`, derived armor `layers`
  (item_factory.cpp's flag mapping + portion layers,
  NORMAL fallback), and `repair` parameters for
  `repair_item` tools; armor portions gain `layers` and
  portion `materials` triples. Additive only — verified
  field-for-field against the pre-slice table (0
  non-additive diffs); validate recomputes the material
  count and spot-checks cotton's repair inputs. The sim
  side is `crates/sim/src/defs.rs` (`MaterialDef`,
  `RepairInfo`, `item_property_lines`), gated by
  `crates/sim/tests/classic_menus_gate.rs`.
- Classic-menus slice 3 (2026-12-15, advanced inventory /
  container contents / volume capacity; sim-internal,
  never on the wire): per-item `pockets` from resolved
  `pocket_data` (pocket_type default CONTAINER,
  max_contains_volume/weight, max_item_length, holster
  flag) — 2250 items carry pockets, 1145 with a CONTAINER
  pocket. Additive only — verified field-for-field
  against the pre-slice table (0 non-additive diffs);
  validate spot-checks backpack CONTAINER capacity
  (35510 ml). The sim side is `crates/sim/src/defs.rs`
  (`PocketInfo`, `container_capacity_ml`), gated by
  `crates/sim/tests/classic_menus_gate.rs`.
- Classic-menus slice 6 (2026-12-15, bionics /
  mutations / medical / sort armor; sim-internal, never
  on the wire): top-level `bionics` (128 resolved
  `bionic` entries: name/description/flags, act/deact/
  react/trigger costs + capacity in joules converted
  from the JSON energy strings, charge_time seconds,
  fuel_options/efficiency, occupied bodyparts,
  encumbrance) and `mutations` (959 resolved
  `mutation` entries — CDDA traits are mutation defs:
  points, active/starts_active, cost + kcal/thirst/
  sleepiness/mana drain flags, cooldown seconds,
  player_display/starting_trait/valid/purifiable,
  category, activation_msg) sections; per-item `heal`
  parameters for `heal` use actions (23 items:
  limb/head/torso/bandages/disinfectant power, bleed,
  bite/infect, move_cost). Additive only — verified
  field-for-field against the pre-slice table (defs
  diff = 23 heal additions, every other section
  byte-identical); validate recomputes both counts and
  spot-checks bio_ads / BIOLUM1 / bandages. Regenerated
  against the pinned 0.I-1 tree
  (`~/workspace/cdda-stable/cdda-0.I-1/data/json` +
  `src/mapdata.h`; the composed UltiCa tile_config
  derives from that tree). The sim side is
  `crates/sim/src/defs.rs` (`BionicDef`, `MutationDef`,
  `HealInfo`), gated by `classic_menus_gate.rs` +
  `data_gate.rs`.


- Classic-menus slice 7 (2026-12-15, construction /
  zones; sim-internal, never on the wire): top-level
  `constructions` (756 `construction` entries in source
  order -- stage/group order is CDDA load-order semantics:
  group, category, required_skills with the legacy
  skill+difficulty fold, time_seconds, components/tools
  with LIST refs spliced and `using` requirement bundles
  folded, qualities normalized to alternative groups,
  pre_terrain/pre_flags/pre_special/post_special/
  post_terrain/pre_note, on_display/dark_craftable/
  strict), `construction_groups` (422),
  `construction_categories` (15, file order ALL..FILTER)
  and `zone_types` (64 `LOOT_ZONE` entries: name,
  description, display_field, can_be_personal, hidden)
  sections. Byproducts, do_turn_special and vehicle_start
  are deliberately not imported (declared unsupported
  sim-side rather than inventing item-group rolls).
  Additive only -- verified against the pre-slice table
  (four new top-level keys, no pre-existing section
  changed); validate recomputes all four counts and
  spot-checks constr_fence / constr_pit_shallow /
  NO_AUTO_PICKUP / LOOT_ITEM_GROUP. Regenerated against
  the pinned 0.I-1 tree as slice 6. The sim side is
  `crates/sim/src/defs.rs` (`ConstructionDef`,
  `ConstructionGroupDef`, `ConstructionCategoryDef`,
  `ZoneTypeDef`), gated by `classic_menus_gate.rs` +
  `data_gate.rs`.

## Documented deviations from the real adapter

1. **Per-kind ids are assigned, not the game's.** The adapter
   emits each kind's own game int ids, which are assigned by the
   C++ loader in load order and are *not reproducible from the
   JSON alone* (they depend on mod/load sequencing inside the
   running game). The sim assigns deterministically: string_ids
   sorted within a kind, ids 1..N, 0 = none. (The game's item ids
   happen to use exactly this sorted scheme already — see
   `item_wire_id()` in the adapter.) Ids collide across kinds by
   design, exactly as in the game; the tile field gives context.
2. **fg_ref / bg_ref were -1 for every def in slice S1a** — the
   join against the composed tileset `tile_config.json` was a
   follow-up. **RESOLVED 2026-11-24** (Phase 11 follow-up): the
   join is implemented (see the `fg_ref`/`bg_ref` bullet under
   "What build emits"); -1 now remains only where the tileset
   genuinely has no entry or no index primary for the slot, which
   is also what the real adapter emits for unmapped ids — no
   indices are invented.

## Inheritance rule implemented

`copy-from` chains are resolved per JSON type. A parent is looked
up by its `id`, or by its `abstract` value for abstract templates.
The merged entry starts from the parent's *resolved* dict; the
child overrides field-by-field, except that when both parent and
child values for a key are dicts they merge **one level deep**
(child subkeys win — e.g. a child can override just
`bash.ter_set`). Lists and scalars replace wholesale. An `extend`
dict is applied afterwards the CDDA way (lists append, dicts
update, anything else sets). `relative`/`proportional` are
numeric load-time adjustments to fields this importer does not
emit; they are counted in the census and otherwise ignored.
Load directives never survive into a resolved entry.

Entries with an `abstract` key are templates and are **dropped**
(never emitted); entries with no `id` are dropped. At the pinned
commit the two sets are identical — every abstract entry carries
`"abstract"` instead of `"id"` — so validation subtracts the
**union** of the two sets from the census, never both (a literal
"census − abstracts − id-less" would double-subtract).

## Validation and the known-dangling policy

`validate` recomputes the census from source (it does not trust
the build), then checks: per-kind counts match, zero abstracts in
the output, ids and string_ids unique within a kind, every def
has a string_id, the connect-group registry matches
`connect_groups.json` load order, the spot checks pass
(`t_door_c` → open `t_door_o` + roof `t_wood_roof`; glass doors
bash to `t_mdoor_frame`; `t_floor` → roof `t_wood_treated_roof`),
and **zero dangling transform strings**: every
open/close/bash/roof target must resolve within terrain (for
terrain defs) or furniture (for furniture defs), and every
`looks_like` within its own kind.

The pinned upstream data genuinely contains dangling references,
so they are handled explicitly, not silently passed:

- 668 findings at the pinned commit, all inspected and recorded
  in `generated/known_dangling.json` with a per-entry
  classification. Validation fails on any dangling reference
  **not** in that allowlist, and also fails if an allowlist entry
  stops dangling (stale allowlist).
- The findings fall into three inspected classes:
  1. **239 × `t_null`/`f_null`** — the game's built-in null id
     (`mapdata.cpp`: `set_ter_ids()` binds `ter_id("t_null")` as
     the null terrain sentinel; bashing to it means "remove").
     It has no JSON def by design.
  2. **228 × cross-kind `looks_like`** — string ids are global in
     the game and `looks_like` is a sprite fallback, so terrain
     legitimately looks like furniture (`t_gas_pump` →
     `f_machinery_heavy`), vehicle parts look like furniture,
     etc. They only "dangle" under this slice's stricter
     same-kind rule.
  3. **201 × target nowhere in the data** — legacy/removed ids
     (`t_machinery_electronic`, `t_plut_generator`, `t_foam_roof`
     as a roof), tileset-only sprite names used as monster
     `looks_like` (`chud`, `mon_frog`), ids that survive only as
     MIGRATION entries (`fridge`, `armor_lightplate`), and one
     whitespace `looks_like` (`" "`, `t_deck_coating_no_roof_*`).

Regenerate the allowlist only after inspecting new findings:
`validate --update-known-dangling` rewrites it from the current
findings. Do not run it blindly to make a failure go away.
