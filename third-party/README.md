# Vendored menu GPU stack (wgpu/naga 31)

Temporary vendoring for the HW RT CPU-readback removal
(Route A: one shared wgpu 31 device). Upstream Blitz /
AnyRender / Vello have no wgpu 31 line yet, and the engine
cannot share a device with hwrt while the menu stack pins
wgpu 30. These are unmodified-version copies of the
crates.io releases the workspace already used, patched
only for the wgpu 31 descriptor changes:

- vello_gpu 0.4.0
- vello_gpu_shaders 0.4.0 (naga 30 -> 31; no source changes)
- anyrender_vello_gpu 0.12.1
- wgpu_context 0.11.0

Blitz itself stays on the pinned git rev
6aa1f6b7a803eaae564507c1c172661e395143c8 (its document
crates have no wgpu dependency). vello_common 0.4.0 and
anyrender 0.15.1 also have no wgpu/naga dependency and stay
on crates.io.

## What changed vs upstream

Source: 11 added lines, 0 removed, 7 files. Every change
is a wgpu 31 descriptor field that did not exist in wgpu 30:

- `texture_binding_view_dimension: None` x10
  (TextureDescriptor; None = inferred, wgpu 30 behaviour)
- `default_queue: wgpu::QueueDescriptor { label: None }` x1
  (DeviceDescriptor)

Manifests: wgpu "30" -> "31" (vello_gpu "30.0.0" ->
"31.0.0"), naga "30.0.0" -> "31.0.0" in
vello_gpu_shaders, and path dependencies between the
vendored crates (version keys kept). Versions unchanged.

`anyrender_vello_gpu/tests/` was dropped: the registry
package's test includes a font file that is not in the
.crate, so it cannot build from the published package
(pre-existing packaging gap, unrelated to wgpu 31).

Licenses: MIT OR Apache-2.0 per each manifest.
vello_gpu / vello_gpu_shaders ship LICENSE-APACHE +
LICENSE-MIT; anyrender_vello_gpu / wgpu_context ship no
license files in their .crate, so the same license texts
were copied in (provenance noted here).

## Dropping the patches

When upstream ships a wgpu 31 line: delete these four
directories, remove the four `[patch.crates-io]` entries
and the `exclude` entries in the workspace root
Cargo.toml, and bump anyrender_vello_gpu / vello_gpu /
wgpu_context in crates/engine/Cargo.toml to the upstream
wgpu-31 versions. Nothing else in the workspace depends
on the vendoring.
