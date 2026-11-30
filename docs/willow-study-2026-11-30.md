# Willow study — t_tree_willow / t_tree_willow_harvested (2026-11-30)

## Why this study has no sprite

UltiCa (UltimateCataclysm) has **no tile entry for either id** — grep of
`tile_config.json` / the decomposed tileset finds nothing, and neither id
appears in `assets/ultica_run1/materials.json` (12,206 materials),
`tile_sprites.json`, or `missing.log`. The voxelizer's id universe is
tileset entries + `cfg.extra_ids`, so the willows were never in the
universe at all; where a scene places one (e.g. the city park lawn at
(6,131)) the engine falls back to a solid semantic-colour column
(light_green = (0,255,0)) — the green rectangles in the city captures.
Per the project convention, the study below stands in for the sprite
study: the game def is the specification, the real tree is the referent.

## The def (0.I-1, terrain-flora.json)

- `t_tree_willow` — "willow tree", `looks_like: t_tree`, roof `t_treetop`,
  symbol `4`, colour light_green in spring/summer/autumn and brown in
  winter (per-season colour array), coverage 80, flags TREE (etc.),
  `transforms_into: t_tree_willow_harvested`.
- Description (both ids, verbatim in substance): *"A tall, wide deciduous
  tree of the 'Salix' genus, with long, thin, leafy branches that hang
  down like curtains."*
- `t_tree_willow_harvested` — identical description and curtain form;
  colours all brown in the def's colour array; the mechanical difference
  is that the usable bark has been torn off (it is the post-harvest
  state). It is **not** a leafless/dead tree.

## The referent: weeping willow (Salix, e.g. S. babylonica / S. alba 'Tristis')

- **Trunk:** stout, short, heavily ridged grey-brown bark; divides low
  into several major limbs.
- **Limbs:** arching — they rise steeply from the trunk, then bend
  outward and over, forming a wide, spreading, rounded crown outline.
- **Crown:** broad and domed, wider than it is deep; the mass is at the
  top, but it is not solid — light passes between the hanging branchlets.
- **Curtain (the defining feature):** very long, thin, flexible pendant
  branchlets hang from the crown's perimeter *and* interior, descending
  most of the way to the ground in loose curtains. Narrow lanceolate
  leaves, light yellow-green, give the curtain its pale light-green read
  and its see-through-in-places airiness.
- **Scale:** a tall tree — model in the existing tree scale class
  (`vegetation_model` tree base_h = 76; `t_tree`'s model is [32, 80, 32]).

## Every view

The curtain is roughly radially symmetric — there is no designed front
or back (unlike a furniture sprite).

- **Front / back / left / right:** all four read the same in structure:
  central tapered trunk low; arching limb arcs visible inside the upper
  curtain; a domed crown band at the top; long strand curtains falling
  from the crown underside to near the ground, densest at the perimeter,
  with hash-varied gaps you can see through. Views differ only in which
  strands the deterministic hash places in front — strand variation, not
  a designed face.
- **Top:** a rounded foliage dome, radius ~14 cells on the 32-cell grid,
  shell-bright light greens over a darker interior; limb tips reach the
  rim. No trunk visible from directly above except at the very centre
  under the foliage.

## Build decisions (builder: `weeping_willow_model` in props.rs)

- Grid [32, 76, 32], Standing kind — the tree scale class.
- Trunk disc stack (radius 3.4 → 1.8, y 0..29) + root flare, bark browns
  in line with `terrain_tree`'s trunk palette.
- 7 arching limb tubes on quadratic arcs (steep rise, outward bend) to
  the crown rim (r 10..13, y 56..62).
- Crown: wide flat dome — ellipsoid (centre y=62, radii 15×7×15),
  shell kept, interior hash-thinned to ~45% and dark — mass without a
  solid blob. A solid cone/cylinder/blob here is the bug being
  replaced, not a model. (First pass used radii 14×11×14 and read as
  a tall capsule; flattened after the first showcase render.)
- ~90 pendant strands (golden-angle anchors, r 3..15 on the crown
  underside): perimeter strands end at y 8..18, interior strands at
  y 22..40; strand cells hash-dropped ~38% (50% below y=25, so the
  trunk reads through the lower curtain — the first pass's denser
  curtain read as a solid green tube), outward sway as they descend,
  occasional second cell for leafy thickness.
- Foliage palette: five light greens derived from the def's light_green
  plus one dark interior green, per-cell hash pick.
- Harvested: identical form and foliage; trunk/limbs get paler
  stripped-bark patches (~30% hash) — the def's only stated difference.
