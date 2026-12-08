# Slice 1B — Blitz integration: go/no-go record (REDO of slice 1)

Date: 2026-12-07. Branch `menu-blitz`, base `6bbe183` (menu-slice1).
Status: **NO-GO on the wgpu-24 engine line — slice 1 is BLOCKED, needs Joey's decision.**
This is not "spike failed, fall back and move on". Per Joey's redirect
2026-12-07, slice 1 is NOT done: the text-grid Options screen in
menu-slice1 is interim/fallback only, and this slice IS the redo. The
redo cannot land on this branch until the blocker below is cleared.

## 1. The go/no-go check (FAILED on this branch)

| Side | Version |
|---|---|
| Engine (`crates/engine/Cargo.toml`, `Cargo.lock`) | **wgpu 24.0.5** |
| Current Blitz, main `6aa1f6b7a803eaae564507c1c172661e395143c8` (`blitz` 0.3.0-beta.6) | **wgpu 30.0.2** via `anyrender` 0.15.1 → `anyrender_vello` 0.16.1 → `vello` 0.12.1 |
| Engine wgpu-30 upgrade (worktree `~/workspace/cdda-voxel-wgpu30`, untouched) | **wgpu 30.0.2** — matches Blitz exactly |

Proof, not a README table: a scratch crate depending on `blitz` (git,
rev above) **and** `wgpu = "24"` resolves **two** wgpu majors in one
graph — `wgpu 24.0.5` and `wgpu 30.0.2` (`~/workspace/blitz-check/Cargo.lock`).
Two majors means two different `wgpu::Device` types: Blitz cannot render
onto the engine's existing device, and Joey's step 2 ("Vello renderer,
using your existing wgpu device") cannot be built on this branch.
No second device was vendored; the engine's wgpu was not changed.

Blitz's own state has moved since the plan was written: it is **beta** now,
not pre-alpha ("usable for making apps if you are an early adopter"), and
the old `blitz-renderer-vello` crate is gone — rendering is now
`blitz-paint` → `anyrender` (`anyrender_vello` / `anyrender_vello_gpu`),
with the wgpu major fixed by the anyrender release line (oldest line in
the anyrender compatibility table is wgpu 26; current 0.15 is wgpu 30).
There is no current Blitz line that shares a wgpu-24 device.

**Unblock path:** the in-flight wgpu-30 upgrade. Once the engine is on
wgpu 30, Blitz 0.3.0-beta.6 / anyrender 0.15 shares the device (same
major, same 30.0.2 in the resolved graph), and steps 2–4 can be built as
designed. This slice's retry is therefore: rebase onto the wgpu-30
engine, add `blitz-paint` + `anyrender_vello_gpu`, render into a texture,
composite, forward input. Nothing in this slice prejudges that rebase —
no wgpu change was made here.

## 2. What WAS proven (step 1 + document-driven input)

The document half does not need wgpu at all, and it is proven from live
sim state, not hand-written text:

- **Document builder** (`crates/engine/tests/blitz_options_doc.rs`,
  `options_html(&Ui)`): HTML built from the live `Ui` — radio marks from
  `Ui::menu_style()`, override lines from `Ui::menu_override(MenuId)` /
  `effective_menu_style`, cursor from `Ui::cursor()` — mirroring
  `Ui::render_options`. Stylesheet is a real asset,
  `crates/engine/assets/menus/options.css` (flexbox column, no inline
  styles). No Dioxus, no webview, no window.
- **Gate** (`cargo test -p engine --test blitz_options_doc`): the document
  contains the real rows (radio pair, three override rows with correct
  effective styles, footer), queryable via `query_selector`; rebuilding
  after a flip tracks it (`(*) Modern`, overrides `Default (Modern)`).
- **Layout, hover, click — headless, via `blitz-test-harness`:**
  `Harness::from_html` + `pump()` runs style resolution and layout with
  no window/GPU; `layout_rect` gives real boxes — Modern radio at
  (8, 104) 784x15, Classic at (8, 160), Inventory override at (34, 286)
  in the 800x600 default viewport; `move_mouse_to` moves `hovered()`
  between elements; a click dispatches the full DOM sequence
  (`pointerdown`, `mousedown`, `pointerup`, `mouseup`, `click`) and
  `hit(x, y)` resolves to the radio element itself. (Scratch probe
  `~/workspace/blitz-check/tests/harness_probe.rs`, 1 passed.)
- **Input forwarding (prototype in the test):** a Blitz click hit-tests
  the document, resolves to an Options row, and the sim receives the
  SAME `InputKind::MouseButton` input the grid menu's click on that row
  would have sent (row pixel = `OPTIONS_GRID_ROWS[row] * cell_h`,
  `apply_options_click`); keyboard events fall through to the sim
  unchanged — the Options document has no text inputs to consume them.
  A click on the Modern radio flips `world.ui.menu_style()` to Modern;
  clicks on override rows cycle Default → Modern → Classic → Default;
  the same assertions as T-MNU (`menu_equivalence_gate`, grid path) are
  driven through the document in `blitz_options_hover_click_drive_sim`.
  Same rules path, same (zero) turn cost. Blitz is a renderer, not a
  second rules engine — the mapping layer is deliberately thin.

## 3. What is NOT proven (blocked, not skipped)

- **Step 2 — Vello render onto the engine's device.** Blocked by §1.
  Design for the retry (from Blitz's `examples/wgpu_texture`): the
  document is painted with `blitz-paint` into an `anyrender` scene and
  rendered by `anyrender_vello_gpu` — which takes its device from
  `wgpu_context`. Open question for the retry: whether
  `anyrender_vello_gpu` accepts an externally owned `wgpu::Device` or
  always creates its own via `wgpu_context` (the example lets the
  renderer own the device and hands widgets a `DeviceHandle`). If it
  cannot take our device, step 2 needs a design decision from Joey —
  sharing the device is the point of the check.
- **Step 3 — composite after the 3D pass.** Not built; nothing to
  composite yet. Intended path is the `ui-share` compositor (it already
  layers a UI texture over the 3D background); a fullscreen-quad pass is
  the fallback only if the compositor cannot carry a Blitz texture.
  The 07 text-grid renderer stays as the interim/fallback Modern
  renderer until this lands.
- **Step 4 (live) — input forwarding in the running engine.** The
  mapping is proven headlessly (§2); wiring winit events through it in
  `client.rs` is retry work.
- **Pixel proof.** No capture PNG exists: there is no rendered texture
  to capture on this branch. The harness proves layout/hover/hit, not
  pixels. Do not present the harness results as a visual sign-off.

## 4. Acceptance mapping (slice-1 gate, per the redirect)

| Slice-1 assertion (T-MNU) | Grid path (fallback proof) | Blitz path (this redo) |
|---|---|---|
| Options screen reachable, control exists | `t_mnu_menu_style_control` (live, sim) | document contains radio pair + 3 override rows from live state |
| Toggle flips style, applies immediately | same test | click on `#modern-radio` via hit-test flips `menu_style()`; rebuilt doc shows `(*) Modern` |
| Same cursor row kept across toggle | same test | cursor row kept; document's `selected` class follows the cursor |
| Persists for the session | same test | reopen Options, rebuilt doc still `(*) Modern` |
| Per-menu override wins over global | same test | click on `#ov-inventory` cycles override; doc + sim agree |
| Classic grid byte-identical before/after | same test | Blitz round-trip (Modern → Classic) leaves Classic inventory grid identical |
| Hover changes the hovered element | n/a (grid has no hover) | `hovered()` follows `move_mouse_to` |

The grid-path T-MNU stays live and passing — it is the fallback's
proof, not superseded. The text-grid Options renderer stays in the
tree as the fallback; it was not deleted.

## 5. Test evidence (own runs on the committed tree)

- `cargo test --test options_doc` (scratch `~/workspace/blitz-check`,
  hardcoded mirror of the grid dump): **1 passed**.
- `cargo test --test harness_probe` (scratch, layout/hover/click
  pipeline + DOM event names): **1 passed**.
- `cargo test -p engine --test blitz_options_doc` (worktree, live sim
  state): **4 passed, 0 failed** — document from live state, style-flip
  tracking, hover/click driving the sim (full T-MNU bar through the
  document), Classic round-trip byte-identical. Two path bugs found by
  the run itself (scene path pointed at `crates/engine/scenes`, then
  one level too far up) and fixed; the tests failed loudly on the
  missing file, never silently.
- `cargo test -p sim --test menu_equivalence_gate`: **8 passed,
  0 failed, 19 ignored** — grid-path T-MNU still passes; the fallback
  is intact.
- `cargo test -p sim --test ui_gate --test ui_parity_gate --test m2_gate`:
  **28/28, 22/22, 28/28**. Classic untouched.
- `cargo check -p sim -p engine`: **clean** (one pre-existing warning,
  dead `ui_store` field in `crates/engine/src/main.rs`, untouched by
  this slice; plus pre-existing `voxelizer` warnings).

## 6. Wire payload design (follow-up, no proto change in this slice)

The live (sim-server) path needs the structured menu state across the
wire so the engine can build the document without the sim in-process.
Designed, not built — **new `MenuView` table** (new file
`crates/proto/schema/menu.fbs`, no change to the existing `UiFrame`
grid wire):

```flatbuffers
table MenuView {
  menu_id: string;          // e.g. "options", "inventory"
  title: string;
  rows: [MenuRow];          // ordered, cursor-indexed
  cursor: int;              // selected row index
  footer: string;           // key hints, e.g. "j/k move  Enter: select"
}
table MenuRow {
  id: string;               // stable id, e.g. "modern-radio", "ov-inventory"
  label: string;            // rendered text
  detail: string;           // second line, e.g. radio description
  kind: MenuRowKind;        // Radio | Row | Button
  selected: bool;           // radio mark / cursor row
  checked_text: string;     // e.g. "Default (Modern)" for override rows
}
enum MenuRowKind: byte { Radio, Row, Button }
```

Sent alongside `UiFrame` when the open menu is Modern; Classic ignores
it. The engine builds the Blitz document from `MenuView`; input
forwarding maps a hit element `id` back to the row and sends the same
`apply_input` the grid path would have sent. The `UiView` model in
`crates/sim/src/ui.rs` already carries rows/selection/detail — `MenuView`
is its wire form, not a new sim model.

## 7. Decisions made here that Joey has not called

1. **Blitz pinned to git main `6aa1f6b`** (0.3.0-beta.6), not a crates.io
   release — there is no stable release line; the pin is recorded in
   `crates/engine/Cargo.toml` and here.
2. **Only `blitz-dom` / `blitz-html` / `blitz-test-harness` are
   dependencies** (dev-dependencies of `engine`). `blitz-paint` /
   `anyrender` are deliberately NOT added until the wgpu-30 retry —
   adding them now would pull wgpu 30 into the graph beside the
   engine's wgpu 24.
3. **The document builder lives in the test**, not in engine src: the
   engine lib has no `sim` dependency (sim is dev-only), and the
   in-process document builder belongs with the engine-side menu module
   that the retry will create. Its production home is undecided.
4. **`/tmp` is unusable for cargo work on this VM** (512 MB tmpfs,
   100% full); scratch work went to `~/workspace/blitz-check`
   (kept as the resolver evidence; delete after the retry lands).
