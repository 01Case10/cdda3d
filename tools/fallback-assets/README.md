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

## Texture rows

Established in batch 5 (plants & flora) for the entity
table's `Texture` rows — the ground-hugging patches (algae,
dandelion, sea lettuce, …) — and the mechanism the terrain
batches reuse (53 texture rows in the programme). A texture
row's builder lives in `models.py`'s `TEXTURE_BUILDERS` and
returns `(pixels, base)`: a 32×32 grid of RGB rows (the
tileable top texture, `[z][x]`) plus the substrate RGB the
patch lies on. Textures are authored tileable by
construction — periodic-lattice value noise (periods
dividing 32) and a toroidal painter for motifs — and are
QA'd with a 3×3 tiled proof.

`generate.py` emits a texture row as ONE material entry
carrying BOTH render paths, marked `"generated": true`
like every generated entry:

- **Layers (coarse path):** `top_layer` = the authored
  texture itself; `bottom_layer` = the texture darkened
  ×0.55 (the projection convention); `side_layer` = a
  substrate strip (texture-mean surface tone along the top
  rows shading down into the darkened substrate, the way
  grass-over-dirt reads on a block face); `sprite_layer`
  = the top layer.
- **Model (fine path):** the `models` entry is a 2-voxel
  **ground slab** spanning the tile (`build_texture_slab`
  in models.py): y=1 reproduces the texture pixel-for-pixel
  as voxel colours, y=0 is the texture darkened toward the
  substrate, visible only as the slab's thin edge. It has
  no `kind` field, so it loads as `Standing` and
  `prop_scene_for_wire` seats it like any furniture prop.

The slab is what makes the marker honest: the gate counts
a def as generated-resolved only when its own marked entry
carries a model (`every_terrain_furniture_def_resolves`),
and a layers-only entry would seat nothing on the fine
path. A texture-row def therefore counts as generated only
because it genuinely renders on both paths — the manifest
records these entries with `"asset": "Texture"` and a
`"mechanism"` note so they stay distinguishable from the
3D-model entries.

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
