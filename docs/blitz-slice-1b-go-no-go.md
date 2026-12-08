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

## 8. Retry (wgpu-30 landed, main bf9f477) — step 1 answer

Branch `menu-blitz-retry`, base `bf9f477` (wgpu 30.0.2, one wgpu
version in the graph). The menu chain 9d85247 / 20ef15e / 6bbe183 /
cdebc76 was cherry-picked onto it cleanly except `Cargo.lock`
(one conflict, resolved by keeping main's wgpu-30 lock; the blitz
git deps re-resolve into it on the next build).

### Step 1: device ownership — MIXED, and the retry does not need the window renderer

Read from the actual sources (not the README): `anyrender_vello_gpu`
0.12.0 (`~/workspace/blitz-check/anyrender-src/`, the published crate)
and `wgpu_context` 0.11.0 (registry), against Blitz main `6aa1f6b`.

- `VelloGpuWindowRenderer` — the only ready-made renderer in the
  crate — **cannot** take an externally owned device. `with_options`
  builds its own `WGPUContext` (`build_wgpu_context`, `src/wgpu/
  window_renderer.rs`), and `resume` creates a fresh device via
  `DeviceHandle::new_from_compatible_surface` (new adapter request).
  It hands its handle *out* (`current_device_handle()`,
  `renderer_specific_context()`), never takes one in. Step 2 as
  literally specified ("use the window renderer on our device") is a
  NO-GO for that component — reported, not worked around.
- The crate publicly exports the pieces the window renderer itself
  composes, and they **do** accept an external device:
  - `VelloGpuScenePainter::new(&mut scene, ImageManager,
    &DeviceHandle)` — implements `RenderContext` and `PaintScene`,
    i.e. exactly what `blitz-paint::paint_scene` paints into.
  - `ImageManager::new(&mut Resources, &Device, &Queue, &mut
    ImageCache, &mut ExternalTextures)` — device and queue directly.
  - `vello_gpu::Renderer::new(&Device, &Queue, &RenderTargetConfig)
    -> (Renderer, Resources)` and `Renderer::render(&scene, &mut
    resources, &mut encoder, RenderTarget { view, depth_view },
    bindings, RenderOptions)` — renders a recorded scene into ANY
    texture view on our device (this is what the window renderer's
    own `render` calls internally, with its surface's view).
  - `wgpu_context::DeviceHandle` has public fields (`instance`,
    `adapter`, `device`, `queue`), so it can be built from an
    external device.
- One wrinkle: the engine drops its `Instance`/`Adapter` after
  `request_device` (`crates/engine/src/main.rs::resumed`, `GpuState`
  keeps only device/queue), and a `DeviceHandle` needs all four.
  The retry retains them in `GpuState` (additive, no behaviour
  change). (The painter only clones the handle out via
  `renderer_specific_context()` for custom widgets; the Options
  screen has none — but a real handle is built anyway.)
- The pin does NOT move: Blitz 6aa1f6b / anyrender 0.15 /
  `anyrender_vello_gpu` 0.12.0 / `vello_gpu` 0.4 all specify wgpu
  30; the engine is wgpu 30.0.2 — one major in the graph.

**Verdict: GO via the composable path.** The retry builds the
`VelloGpuScenePainter` + `vello_gpu::Renderer` on the engine's own
device/queue, paints the document with `blitz-paint`, renders into
an offscreen texture, and composites it with the `ui-share`
`UiPass` pipeline (`draw_view`, new — same shader/pipeline as the
grid UI's `draw`, different texture source). CORRECTION (found by
the render test, 2026-12-08): the texture is `Rgba8Unorm`
(LINEAR), not `Rgba8UnormSrgb` as first written here — Vello
encodes scene colors as sRGB 8-bit values and writes them
directly, so an sRGB target double-encodes (the #121218 panel
came out (75,75,87)). The compositor samples the texture's
`Rgba8UnormSrgb` VIEW (declared in `view_formats`), so the
stored bytes decode exactly as the grid UI's do. See §9.

### Step 3: compositor reuse

`UiPass::upload`/`draw` take RGBA bytes and own their texture — they
cannot carry a Blitz texture as-is. The reuse is one level down: a new
`UiPass::draw_view` in `crates/ui-share/src/compositor.rs` draws a
caller-supplied texture view through the SAME pipeline, shader, blend
state and viewport math. A separate minimal quad pass was not needed.
`CaptureArgs` gains `blitz_ui: Option<BlitzUiFrame>` (defaults to
None; all literals use `..Default::default()`); the UI stage in
`composite_overlays` draws it after the grid UI, so it wins if both
are ever seated. The headless-capture CLI gains `--blitz-menu
options`, which builds the Options document from a live `parity_lab`
world and seats the rendered texture — that is the capture proof.

## §9 — Retry outcome: GO (2026-12-08)

Slice 1B retry is DONE and the render half is proven. Slice 1's
gate is now proven through the Blitz document AND the rendered
texture; the text-grid Options renderer stays as fallback.

### What landed (worktree `cdda-voxel-menu-blitz-retry`, branch `menu-blitz-retry`)

- `crates/engine/src/blitz_menu.rs` (new, production home):
  `options_html` / `build_options_document` moved verbatim from the
  test; `row_for_node` / `row_at_point` / `grid_click_input` /
  `forward_blitz_click` (hit -> the grid menu's own MouseButton
  input, same rules path, zero turn cost); `BlitzMenuRenderer`
  (Vello on the engine's own device/queue, `vello_gpu::Renderer`
  + `VelloGpuScenePainter` + `ImageManager`, `DeviceHandle` built
  from the retained instance/adapter/device/queue);
  `open_options_world` / `render_menu_frame` (headless-capture
  path: live `parity_lab` world -> Options document -> texture).
- `blitz-paint` + `anyrender_vello_gpu` 0.12 + `vello_gpu` 0.4 +
  `wgpu_context` 0.11 as regular engine deps; `blitz-dom` /
  `blitz-html` moved dev -> regular; `sim` moved dev -> regular
  (the production module builds from live sim state — the 1B
  summary's "engine already depends on sim" was wrong; it was
  dev-only). Pin unchanged: Blitz git main `6aa1f6b`.
- `UiPass::draw_view` (`crates/ui-share/src/compositor.rs`):
  caller-supplied texture through the same pipeline/shader/blend/
  viewport math as `draw`. No separate quad pass.
- `CaptureArgs.blitz_ui` + `blitz_menu` request field;
  `composite_overlays` draws the Blitz texture after the grid UI
  in the UI stage (last, over the post-processed world);
  `--blitz-menu options` CLI flag; `GpuState` retains
  instance/adapter (`#[allow(dead_code)]` — nothing reads them
  until the live-loop wiring in the follow-up below).
- `crates/engine/assets/menus/options.css`: the menu is a PANEL
  now, as the CSS always said it should be — body transparent,
  `main#options` carries the #121218 background at max-width
  640px, so the 3D world shows around it. (Before: body #121218
  made the texture fullscreen-opaque and would have hidden the
  world.)

### The sRGB finding (the retry's one real surprise)

Vello encodes scene colors as sRGB 8-bit values and writes them
directly (`vello_encoding::DrawColor`: `convert::<Srgb>().
to_rgba8()`); the window renderer renders into `Rgba8Unorm`
(`anyrender_vello_gpu` `DEFAULT_TEXTURE_FORMAT`). My first
texture was `Rgba8UnormSrgb`: the render test's histogram showed
the #121218 panel as (75,75,87) — exactly `sRGB_encode(#121218)`,
double-encoded. Fix: render into `Rgba8Unorm`, create the texture
with `view_formats: [Rgba8UnormSrgb]`, composite via the sRGB view.
Exact CSS colors now round-trip (panel (18,18,24), selected
(50,70,94), text (210,210,200)).

### Proof

- Headless capture `~/workspace/headless-capture-test/
  blitz-options-raster.png` (1280x720, raster, 7300 quads, 4708
  distinct colors): the Blitz Options panel over the textured
  stub house — panel-bg pixels 190400/245760 in the panel region,
  0 in the world region. Text is crisp, colors exact.
- `blitz_options_doc` 6/6 (was 4/4): + `blitz_options_lib_click_
  forwarding` (production `forward_blitz_click`/`row_at_point`
  driven directly: hover resolves the Crafting row, Modern-radio
  click flips the style, cursor row kept, Inventory override
  cycles Default -> Modern on the second click — the first click
  only moves the cursor, grid click semantics) +
  `blitz_options_renders_to_texture` (lavapipe readback: distinct
  > 50, panel/text colors exact, transparent surround > 1/3).
- `menu_equivalence_gate` 8 passed / 19 ignored live;
  `--ignored` 0 passed / 19 failed — the expected baseline
  (spot-checked `t_pic_quantity_prompt`: fails on the Modern leg
  only, "Modern pickup offers a Quantity prompt"; Classic leg
  passes). `ui_gate` 28/28, `ui_parity_gate` 22/22, `m2_gate`
  33/33 (28 on the old base; grew on new main), `cargo check
  -p sim -p engine` clean (one pre-existing bin warning
  remains: `ui_store` never read).

### Baseline repair (not the retry's job, but it blocked it)

Main `bf9f477` did NOT compile `fx`: the combat-effects
effect-quad pass (`crates/fx/src/passes.rs`, merged in `f789b9f`)
was never migrated to wgpu 30 — the wgpu-30 upgrade migrated the
other four render-pass sites but not this one, so the tree was red
at the retry's base. Fixed mechanically (7 errors, all in that
one pass): `bind_group_layouts: &[Some(&layout)]`,
`push_constant_ranges` -> `immediate_size: 0` (push constants
are gone in wgpu 30), `depth_write_enabled` /
`depth_compare` -> `Some(...)`, `multiview` ->
`multiview_mask`, `depth_slice: None` + `multiview_mask: None`
on the render pass. No behaviour change; the pass renders the
same quads. Flagged for the parent: main needs this fix too (or
confirmation the retry's is the one to take).

### Follow-up: live-loop wiring — BLOCKED on MenuView (named, not attempted)

The windowed live loop was NOT wired, deliberately: the engine's
live loop never sees sim `Ui` state — it receives only the
`UiFrame` grid wire (`live_ui_share: SharedUiScene`) and an
input channel (`live_input`). Building the Blitz document needs
`menu_style` / cursor / overrides, which only the sim has. The
designed route is the `MenuView` table (§7, designed not built):
sim/fork publishes `MenuView` alongside `UiFrame`, the engine
ingests it, builds the document, renders on `GpuState`'s retained
device (retention + `BlitzMenuRenderer` + `forward_blitz_click`
are all ready for it), and routes winit clicks through the Blitz
hit path instead of `handle_live_click_press` for the Options
screen. That needs the proto/schema change + fork-side publish —
fork work, out of this slice. Slice 1B's acceptance (render +
composite + input forwarding proven headlessly) does not need it.
