# wgpu 24 -> 30 upgrade: the Sparse-Voxel-64Tree blocker

## What was checked

- crates.io, 2026-12-07: `Sparse-Voxel-64Tree` has exactly ONE release,
  `0.1.0` (2025-03-14, 813 downloads). Its crates.io record lists NO
  repository, homepage, or documentation URL, so there is no upstream
  branch to track and no newer release supporting wgpu 30.
- The crate declares `wgpu = "24.0.1"` in its `Cargo.toml`.

## Why dropping `Tree64GpuManager` alone does NOT solve it

The workspace uses more than the manager from this crate:

- `Sparse64Tree` + `GpuNode64` in `crates/treebuild/src/build.rs`
  (tree construction, `flatten()` to the documented 32-byte records,
  side-table reconstruction);
- `Tree64GpuManager` in `crates/treebuild/src/render.rs` (`RtScene.manager`
  / `fine_manager`, bind groups 0 and 2).

The crate's `wgpu` dependency is unconditional, so even with the manager
dropped the crate would still pull wgpu 24 into the lockfile next to the
workspace's wgpu 30 — two wgpu versions, which this upgrade forbids.
Removing the crate entirely would mean reimplementing the 64-tree itself,
which is out of scope for a wgpu-version lane.

## Choice: (a) vendor + patch, keep the manager

- The crate source (single file, `src/lib.rs`, 756 lines, MIT) is vendored
  at `third-party/Sparse-Voxel-64Tree/`, taken verbatim from the published
  0.1.0 `.crate` file (`Cargo.toml.orig` used as the manifest, its own
  `Cargo.lock` dropped — the workspace lock governs).
- The ONLY change to the vendored copy is `wgpu = "24.0.1"` -> `wgpu = "30"`
  in its `Cargo.toml`. No source changes were needed: its wgpu surface is
  ~15 lines of stable API (`create_bind_group_layout`,
  `create_bind_group`, `create_buffer_init`, `queue.write_buffer`,
  `Buffer::as_entire_binding`), all of which exist unchanged in wgpu 30.
- The workspace root `Cargo.toml` gains a `[patch.crates-io]` entry
  pointing at the vendored copy, and the vendored directory is listed in
  `workspace.exclude` (it is not a workspace member). `treebuild`'s
  `Sparse-Voxel-64Tree = "=0.1.0"` requirement is unchanged; the patch
  satisfies it from the local copy.
- `cargo tree` / `Cargo.lock` must show exactly ONE wgpu version (30.x)
  across the workspace, including via this crate — verified in the
  upgrade report.

## If upstream ever revives

Delete `third-party/Sparse-Voxel-64Tree/`, drop the `[patch.crates-io]`
entry and the `exclude`, and depend on the new release — no code changes
needed, since the manager API is unchanged by this patch.

## Version landed (2026-12-07)

- `Cargo.lock` resolves **wgpu 30.0.2, naga 30.0.2, wgpu-core 30.0.2,
  wgpu-hal 30.0.2, wgpu-types 30.0.2** — the latest 30.x (published
  2026-11-12); exactly one wgpu version in the lockfile. No
  `cargo update --precise` forcing was needed: `wgpu = "30"` resolved
  straight to 30.0.2.
- v30.0.1 changelog entry (the per-frame non-Windows fix, included in
  30.0.2 as the later patch release): "Stop passing an un-waited fence
  to `vkAcquireNextImageKHR` on non-Windows platforms, which triggered
  `VUID-vkAcquireNextImageKHR-fence-10066` validation errors every frame
  since v30.0.0. By @ErichDonGubler in #9855." (CHANGELOG.md,
  `## v30.0.1 (2026-08-21)`, Bug Fixes / Vulkan.)

## Forced behaviour change: RT device limits

- wgpu 30 validates pipeline-layout binding counts against the limits
  requested at device creation; wgpu 24 did not. The RT render layout
  (`rt-render-layout`) uses 9 COMPUTE-stage storage buffers (coarse
  manager 1 + group 1 side tables/output 7 + fine manager 1), above
  `Limits::default()`'s `max_storage_buffers_per_shader_stage` of 8,
  so every device that builds the RT pipeline failed layout creation
  until the requested limit was raised. The layout itself is unchanged
  (pre-existing design — the same test passes on wgpu 24 at the base
  commit).
- Fix: `treebuild::render::rt_device_limits()` returns
  `Limits::default()` with `max_storage_buffers_per_shader_stage = 16`
  (9 needed today, headroom for more side tables); used at the 25
  device-request sites that can build the RT pipeline (engine lib,
  engine/treebuild test helpers). Billboard, fx, and ui-share devices
  never build the RT layout and keep `Limits::default()`. No rendering
  behaviour changes; headless raster + RT captures are pixel-identical
  to the wgpu 24 base (md5-identical, 0/57600 px differing).
