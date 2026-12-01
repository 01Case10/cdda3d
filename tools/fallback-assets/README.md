# ASCII-fallback generated assets

Programme: `ascii-fallback-generation-plan-2026-12-01.md`
(decisions D1=A scope Terrain+Furniture, D2=A baked offline,
D3=A QA batches in scene-impact order). 282 Terrain/Furniture
defs have no tileset art and no `looks_like` chain to a modelled
def — the game itself falls back to ASCII glyphs for them, and
the wire seaters seated nothing. This tool generates real
models for them, from the per-entity descriptions in the entity
table, and bakes them into a generated asset set the engine
consumes like any other run.

## Files

- `entities.md` — the entity table (the plan appendix, copied
  verbatim): one row per fallback def — ID, asset kind
  (Texture / 3D model), and the detailed visual description the
  asset is generated from. The spec source for every batch.
- `fallback_ids.txt` — the pinned census list (282 ids). The
  gate recomputes the fallback set from the base run and
  requires it to equal this list.
- `models.py` — voxel model builders, one per entity, keyed by
  id with their QA batch number. Conventions (from decoding
  f_chair): 32 voxels per tile, model faces +z (rear at low z),
  y up from the tile floor, flat albedo palette colours.
- `generate.py` — the generator (below).
- `voxrender.py` — a small software voxel renderer (painter's
  algorithm over the generated set's model data, gallery yaws /
  pitch) for QA inspection when no wgpu adapter is available
  for the RT gallery. Batch 2's sheets were produced with it
  after a runtime restart dropped the adapter; the models it
  draws are the exact palette+voxel data the engine stamps.

## The mechanism

`generate.py` emits `assets/ultica_run1_generated/`:

- every base-run file hardlinked through unmodified (the base
  run is never written to);
- `materials.json` rewritten with generated entries APPENDED:
  fresh `material_index` values after the base set, one
  `models` entry each, and three sprite layers per entry
  appended to `blocks/` (front/top/bottom orthographic
  projections of the model itself, so the coarse path shows
  the same object in flat form);
- every generated material carries the marker fields
  `"generated": true, "generated_batch": <n>` — the engine
  loader ignores them; the gate
  (`crates/engine/tests/wire_fallback_assets_gate.rs`) and this
  tooling assert on them;
- `GENERATED.md` + `generated_manifest.json` in the output
  record what was generated, from which base, per batch.

Consumers select the set by pointing at the directory
(`MaterialTable::load`, capture `--textures`, the gate's
active-set rule: generated dir when present, else base). The
seaters resolve generated defs as OWN entries — resolution
order (own → looks_like chain → nothing) is unchanged, so if a
future tileset pin ships real art for one of these ids, the
base run gains the entry, the id leaves the fallback census,
and the generator refuses to emit it (asserted in generate.py).

## Landing a batch

1. Add builders to `models.py` for the batch's ids, authored
   from their `entities.md` rows.
2. Re-run `python3 tools/fallback-assets/generate.py`.
3. Render the batch (4-angle sheet via
   `crates/engine/examples/fallback_gallery.rs`) and inspect
   against the plan's two bars — quality and readability —
   BEFORE presenting the sheet for Joey's sign-off. Iterate on
   the builders until the sheet passes inspection.
4. Run the gates: `wire_fallback_assets_gate` reports the live
   programme counts (unresolved N, generated M of 282) until
   the last batch lands; `wire_looks_like_gate` (base set) must
   stay green throughout.
