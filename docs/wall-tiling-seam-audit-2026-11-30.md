# Wall-family seam audit — tiling plan P4 (2026-11-30)

Data only; **no family look was changed in this build** (D4-A:
audit first, fix only failing families, each presented before
building).

## Method

For every multitile wall/fence terrain entry in the Ultica
decomposed tileset (88 families with a dedicated `edge` variant
list), the seam ratio of the `edge_ew` sprite — the drawing a
flat E–W wall actually repeats after P2 — was measured as:
mean abs RGB difference across the left/right wrap edge ÷ mean
abs difference between adjacent interior columns (the
`generate.rs` seam-ratio idea). A second ratio does the same
vertically (top/bottom wrap). Ratio ≈ 1 means the wrap edge is
indistinguishable from an interior step (seamless); higher means
a visible vertical line repeats every tile.

## Reading the numbers

Two cautions before the table:

1. **A high ratio here is a property of the game's own art, not
   a pipeline defect.** Under D5-A (identical texture per tile,
   CDDA-faithful) the same discontinuity repeats in the 2D game.
   After P1+P2 our pipeline adds no seam of its own: it samples
   the game's sprite once per tile, world-anchored, exactly as
   drawn. The pre-plan pipeline *did* add seams (per-block
   squash, per-quad phase restarts, wrong variant); those are
   gone by construction, not by per-family tuning.
2. **High V ratios are mostly by design**: plaster/concrete
   sprites carry a top band and a baseboard (a vertical gradient
   that cannot wrap), and the level-relative V mapping restarts
   the texture at every z-level precisely so those land at the
   top and bottom of each storey.

## Results (H ratio > 2.0 = "seam" band, 1.4–2.0 = watch)

| family | H (edge_ew) | V | band |
|---|---|---|---|
| t_wall_glass | 3.95 | 1.62 | seam |
| t_wall_metal | 2.85 | 1.37 | seam |
| t_screened_porch_wall | 2.56 | 0.23 | seam |
| t_wall_rammed_earth | 2.55 | 1.60 | seam |
| t_wall + 13 colour variants (t_wall itself 2.27) | 2.27–2.45 | 5.2–7.7 | seam |
| t_wood_wall + colour variants | 1.83–2.06 | 1.0–3.6 | seam/watch |
| t_brick_wall | 1.57 | 0.53 | watch |
| t_wall_log | 1.43 | 2.55 | watch |
| remaining 66 families | ≤ 1.13 | — | ok |

Notes per band:

- **t_wall_glass**: the pane frame posts sit at the sprite's
  left/right edges, so a run reads as framed panes — that is the
  drawing's intent, visible identically in 2D.
- **Plaster family (t_wall + colours)**: the H discontinuity is
  the picture/plaque element and edge shading of the
  once-per-tile illustration. In 2D the same sprite repeats
  identically; in 3D it now also repeats identically (P1/P2).
  Changing it would mean departing from the tileset (e.g.
  per-tile phase shifts — D5-B, not chosen).
- **t_wall_metal / rammed earth / screened porch**: panel seams
  at the wrap edge; again the drawing's own panel rhythm.
- **t_brick_wall (watch, 1.57)**: brick courses wrap cleanly
  (V 0.53); the mild H step is the half-brick offset at the
  sprite edge — sub-texel at game distance, and identical in 2D.

## Conclusion

No family is proposed for a look change in this build. The
families above the line are presented for Joey's judgment per
D4-A; any fix would be a per-family art decision (phase shift,
mirror-repeat, or a generated seamless variant), each its own
go/no-go, none bundled into the tiling fix.
