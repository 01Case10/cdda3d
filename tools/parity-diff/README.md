# parity-diff — the two-rig parity runner (Lane P0, parity map §5.4)

Drives **both** games through matched key scripts on the 142×45
grid and emits the three-tier structural diff of map §5.2:

- **T1 GEOMETRY** — window/panel border rects, title strings and
  positions, against the reviewed CDDA goldens (re-measured live
  on every run; live-vs-golden drift is reported as a NOTE, never
  silently absorbed — a golden change is a reviewed event, §5.3).
- **T2 FIELD** — every field label CDDA shows must be present in
  the sim grid, or declared as an expected divergence with its
  map §2 row id in the case spec. Undeclared absences fail.
- **T3 DATA-ROW** — item/recipe/content rows compared by
  structure (per-side row patterns) plus side-pinned tokens.
  Literal cross-side row equality is never asserted: the two
  games' world state cannot be made identical (§5.3).

Pixel diff is deliberately not implemented (§5.2: the two sides
rasterise with different fonts). Colour is ignored in v1
(capture-pane is taken without `-e`).

The sim-side half of the gate also exists as cargo tests —
`crates/sim/tests/ui_parity_gate.rs` — which run in the normal
suite with no CDDA dependency. This tool is the audit +
golden-refresh half: run it on demand, not per commit.

## Running it

Prerequisites: `tmux`, a Rust toolchain, and the CDDA rig at
`~/workspace/menu-capture-scratch/` (the official 0.I-1 terminal
release in `cataclysmdda-0.I/` + the capture session's `userdir/`
with its `Cedar Bluff` save). Override with `--scratch <dir>`.

```sh
cd tools/parity-diff
cargo build
./target/debug/parity-diff                      # all 9 cases
./target/debug/parity-diff --case look --case inventory --case pickup
./target/debug/parity-diff --out report.txt     # also write the report
./target/debug/parity-diff --sim-only --case inventory   # dump sim grids only
./target/debug/parity-diff --inject-divergence inventory # failing-first self-check
```

Exit code: 0 when every case diverges only within its declared
tolerances/expected divergences; 1 on any unexpected divergence
or drive error; 2 on bad arguments.

A full run takes several minutes on this VM: CDDA boot ~30 s,
world load ~4 min (the `load_game` wait is 900 s for a reason),
then seconds per case. `--keep-session` leaves the tmux session
(`--session <name>`, default `parity-diff`) alive for debugging.

## How the rigs are driven

- **Sim** — in-process `World` on the pinned `parity_lab` scene
  (`crates/sim/scenes/parity_lab.toml`), keyed with `InputT`
  scripts; text comes from `World::ui_grid().row_strings()`, the
  pre-rasterisation grid — never from pixels.
- **CDDA** — the real game in tmux at 142×45
  (`TERM=screen-256color`, `LC_ALL=C.UTF-8`; both are
  load-bearing — without them the curses build falls back to ACS
  box glyphs and no border tier can match). Drives synchronise
  on what the pane actually shows (`WaitFor`/`WaitGone` steps),
  never on sleeps alone. Two drive facts learned the hard way:
  - The game opens on a **language picker** every boot (the
    userdir has no options file; the choice is only flushed on a
    clean exit and this rig kills its session). `boot()` answers
    "1" (English) when it sees it.
  - "Sidebar visible" does **not** mean "menu closed" — CDDA
    draws the sidebar around its inset selector windows. The
    pickup linked drive therefore waits for `Multidrop` to
    *disappear* (`WaitGone`) before sending `g`; a key sent
    while the menu is closing is eaten by the menu as a mark.

## The save is stateful — read this before trusting a run

The CDDA side loads the capture session's character (Rufus
Downing, evac shelter, world `Cedar Bluff`). The pickup case is
the map §5.3 linked drive: drop the multidrop's first row, wait
for the menu to close, then pick the item back up. Which item
row `a` is depends on the save's current state (at the time of
writing the worn order starts with `briefs`, and a blue t-shirt
from an earlier drive is already on the shelter floor) — the
case therefore pins **no** CDDA item names, only structure.

Runs do not rewrite the save: sessions are killed, not exited,
and CDDA only writes the save on clean exit/autosave (verified:
save mtimes unchanged across runs). If a run is ever allowed to
exit cleanly or autosave fires, the save drifts — re-check the
first-row assumption before blaming the diff.

## Normalisations

Every normalisation is listed in the module doc of
`src/main.rs` (N1–N6): trailing-space trim, grid forced to
45×142, terrain region masked for sidebar states (CDDA draws map
glyphs where the sim leaves transparency for the 3D view — by
design), no literal cross-side scenario text, per-side row
glyphs, colour ignored.

## Declaring a divergence

A divergence the map already catalogues belongs in the case
spec: field labels in `expected_missing_fields` (with the §2 row
id), structural ones in `expected_divergences`. Anything not
declared fails the case. When a parity lane (P2–P6) closes a
row, delete its declaration — the tier then goes PASS, which is
the lane's receipt.
