# Willow regen + audit record (2026-11-30)

## Regen recipe (the project's real one, plan.md item 4/8b)

Release voxelizer, `--tileset <UltiCa decomposed> --v2`, plus
`--ids <file>` with the two willow ids (the only way ids outside the
tileset's own entries enter the universe):

```
voxelizer --tileset fork-src/tilesets/gfx/UltimateCataclysm \
          --out assets/ultica_run1 --ids extra_ids.txt --v2
# extra_ids.txt: t_tree_willow / t_tree_willow_harvested
```

Result: **12,208 materials, 39,878 layers, 14,450 sprites, 0 missing**
(the run's stage counter prints "missing: 2" — that is the pre-hook
resolution stage of the two willow ids; the registry hook converts
them, `report.missing` is empty and `missing.log` is empty).
Installed into this worktree's `assets/ultica_run1` (gitignored, an
on-disk emission like every regen) with `effects.json` preserved
from the previous emission (the v2 run does not write it).
Willow entries: material_index 10731/10732, resolution
`sprite_independent`, models [32,76,32] kind `standing`,
9,639 solid cells each, palettes 10 (willow) / 12 (harvested).

## Diff audit

Two comparisons:

1. **vs the stale on-disk emission** (produced by Nov-23 code):
   materials 12,206 → 12,208 (added: exactly the two willows;
   removed: none); common-id materials differ in NO non-index field;
   models 1,422 → 1,424 (added: exactly the two willows; common
   models content-identical); macros 904 = 904, shores 255 = 255.
   Layer count 39,856 → 39,878 (+22, see below).

2. **vs a same-code baseline** (this branch's voxelizer, same
   recipe, NO `--ids`): 12,206 materials / 39,872 layers. The willow
   run is therefore exactly **+2 materials, +6 layers, +2 models**;
   material_index shifts for common ids are only 0 or +2 (sorted
   insertion); sprites.png / sprites.json / tile_sprites.json /
   missing.log / ATTRIBUTION.md byte-identical; macro and shore PNGs
   identical; contact.png differs only by the two new cells.
   - Per-material layer images: top / sprite / subtile layers —
     **0 diffs** on all 12,206 common ids. Side layers differ for
     1,008 ids and bottom layers for 1,006 — **all of them strictly
     after the insertion point** (material_index > 10,730), and the
     cause is pre-existing pipeline behaviour, not the willow hook:
     `make_side_face` is seeded by `mat_idx`, so ANY inserted id
     re-seeds the side faces (and their darkened bottoms) of every
     later id. Flagged here so the shift is not mistaken for a
     willow-caused change; the materials' own records, models and
     top faces are untouched.

## Gates

- `willow_gate` 2/2 (failing-first verified: with the lib.rs hook
  stashed, both ids report missing/filler-only and the gate fails).
- Full voxelizer suite: all green except `gate_5_1_fixture_golden`,
  the known worktree-only artifact (the golden ATTRIBUTION.md embeds
  the main tree's absolute path; documented in plan.md, pre-existing
  at the branch point).
- Engine, isolated on lavapipe (VK_ICD_FILENAMES=stage-a lvp),
  against the regenerated assets: `wire_tree_gate` 4/4,
  `wire_texture_gate` 2/2, `wire_standing_gate` 3/3,
  `wire_seating_gate` 2/2.

## NOT done / blocked

- **City-scene close-up at the park willow (6,131): not obtained.**
  At this base (f3f899c) the headless capture's snapshot sources are
  the fixture houses only; the city render gate lives on the
  unmerged city-scene branch, and a separate lane is fixing an RT
  fine-tree segfault on city captures. No city validation is claimed;
  the 4-angle showcase sheet is the visual evidence.
- Not merged, not pushed, no bundle — Joey signs off first.

## Crown tweak (2026-11-30, Joey: "weirdly flat on the top")

The ellipsoid crown was replaced by 11 overlapping lobes cresting
at the arching-limb endpoints (varied height/radius, hash-jittered
membership, 22% surface erosion) plus 80 short tufts draped over
the top/upper sides; main curtain strands now anchor on the lobed
crown's underside. Solid cells 9,639 -> 9,145 (occupancy 11.8%).
Assets regenerated with the identical recipe above: 12,208
materials / 39,878 layers / 14,450 sprites / 0 missing; willows
still at material_index 10731/10732, resolution
`sprite_independent`, [32,76,32] `standing`, 9,145 solid cells.
`willow_gate` 2/2 (no assertion changes — no gate assertion
encoded the dome). Full voxelizer suite: only the known
`gate_5_1_fixture_golden` worktree-path failure. New sheet:
willow-4angle-v2-2026-11-30.png.
