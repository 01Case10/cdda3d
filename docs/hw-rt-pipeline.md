# Hardware RT pipeline (wgpu 31) — `crates/hwrt`

Status: implemented and wired into the engine on branch
`rt-pipeline-hw`, **default-on in the live frame path** (with
software fallback). The menu toggle lands with the
video-options branch; until then `CDDA_VOXEL_HW_RT` is the
switch (`0`/`off` forces software, `1`/`on` forces hardware
including captures).

## Why a separate crate

The engine and the Blitz menu stack share one wgpu 30 device
(Blitz pins wgpu 30; main stays on what Blitz supports). The
ray-tracing *pipeline* API (`create_ray_tracing_pipeline`,
`begin_ray_tracing_pass`, `trace_rays`, `@ray_generation` /
`@closest_hit` / `@miss` WGSL) exists only in wgpu 31. So
`crates/hwrt` carries wgpu 31.0.1 under the renamed dependency
`wgpu31`, creates its own Vulkan device, and renders to CPU
readback. No vendor-patching of the Blitz stack, no workspace
wgpu bump.

## Default-on contract

- `HwRtConfig::default().enabled == true` (Joey, 2026-12-14:
  exposed alongside the software renderer, it is on by
  default; the video-options toggle is the opt-out).
- `render_voxel_world` checks `enabled` before geometry
  extraction or any GPU contact and returns `HwRtError::Disabled`.
- The engine depends on `hwrt`; the live loop
  (`render_rt_frame_cached_live`, called from `frame.rs`)
  prefers hardware and falls back to the software tracer on
  any hwrt error (logged once). One-shot capture/gate entries
  keep the software path as the oracle unless
  `CDDA_VOXEL_HW_RT=1` forces hardware.
- Unsupported adapters (non-RT GPUs) return
  `HwRtError::Unsupported` with the missing feature named —
  never a panic — so the caller falls back to software.

## What it does when enabled

1. Extracts exposed voxel faces from the same worlds the
   software tracer consumes — coarse plus fine (prop) world at
   1/32 scale (mesher face-visibility rules, `LIT_BLANK`
   excluded, cells sorted for deterministic primitive
   indices). One quad = two triangles per face; the
   closest-hit shader maps `primitive_index / 2` to a per-face
   record (normal, flat color, material, lit level, flags,
   cell min/size).
2. Builds one BLAS per 12x12-tile chunk + a TLAS with one
   instance per chunk (closest-hit face lookup via
   `instance_offsets[instance_index] + primitive_index / 2`).
   Chunk BLAS are cached process-wide by content hash, so a
   scene rebuild rebuilds only changed chunks
   (`stats.chunks_built` / `chunks_reused`).
3. Traces primary rays (raygen), shades hits in closest-hit:
   albedo from the software tracer's `TextureSpec` via a port
   of its `tex_albedo` (top/side/bottom, axis-split sides,
   macro + border blend, prop palette words, cone-LOD over
   GPU-generated mip chains; flat color where the spec has no
   entry),
   lit-level scalar (software table), sun diffuse, memorized
   desaturation, shadow ray toward the sun when the adapter's
   recursion depth allows, sky gradient on miss.
4. Reads back packed RGBA8 + linear depth (`max_distance` on
   miss; 8 B/px through one persistent staging buffer) —
   the same frame contract the software path produces — plus
   stats (cells/faces/triangles, BLAS build ms, trace ms,
   adapter identity, shadows active).

Camera is grid space, mirroring `treebuild::render::RtCamera`
(`HwRtCamera: From<RtCamera>`); the engine keeps converting
world → grid exactly once.

## FSR-ready inputs (slice 2; dispatch plan slices 0-1, 2026-12-15)

`HwRtConfig::fsr_mode` (`FsrMode`, default `Off` — Joey D1:
off until toggled). When on, the renderer applies Halton(2,3)
sub-pixel jitter (phase count `8*scale^2`) and emits per-pixel
motion vectors in the frame (`prev_pixel - curr_pixel`,
render-resolution pixels, camera reprojection from depth in
raygen; sky reprojects at max depth). MVs are jitter-free
(slice 0: the current sample position includes jitter, so a
static camera yields MV = 0) and camera-only — moving
objects carry no object motion in v1; the reactive mask is
the mitigation. Transparent-overlay alpha rides the ring as
`reactive_alpha` (the mask seed). `HwRtFrame::reset` marks
frames with no usable history (first frame, resize, mode
toggle, and the ring's prime duplicate, which must never be
dispatched as a second temporal sample). MVs + reactive ride
the readback ring only when FSR is on (20 B/px vs 8); FSR off
is byte-identical to the pre-FSR path.
`FsrMode::render_size` gives the trace resolution per mode
(Quality 1.5x, Balanced 1.7x, Performance 2.0x, Ultra
Performance 3.0x).

## FSR engine plumbing (dispatch plan slice 1) + dispatch stub

`CaptureArgs::fsr_mode`, env `CDDA_VOXEL_FSR=off|quality|
balanced|performance|ultra` overrides it (default off; the
Options row is dispatch-plan slice 4). With FSR on and the
RT renderer, the frame composes at render resolution
(world + fields/billboards/effect quads/cursor, D1=A),
overlay passes max-blend their alpha (clamped 0.9) into an
R8Unorm reactive mask seeded from the transparent-overlay
alpha, and pooled input textures are built in
`FrameScratch`: Rg16Float MVs, R32Float inverted-infinite
depth (`near/view_z`, near 0.1, sky = 0). A pass-through
bilinear upscale stands in for dispatch; post/UI run at
display size over a nearest-upscaled display depth. FSR on
forces `render_scale = 1` (D4=A). The raster renderer and
the software tracer force the native path (logged once,
latched in the scratch). FSR implies the hardware path
unless `CDDA_VOXEL_HW_RT=0`.

Dispatch itself is still the declared stub
(`crates/engine/src/fsr.rs`): the caps ladder decides; when
it allows dispatch, AMD's signed DLL is loaded at runtime
(`libloading`) and the documented ffx entry points are
presence-checked — then a declared `Unsupported` is
returned, because the ffx struct signatures cannot be
verified from local sources and must not be invented. PC
work remaining (dispatch plan slices 2-3): verify signatures
against the SDK 2.4 headers with the signed DLL beside the
exe, fill in context/dispatch, wgpu-hal image interop on
the engine device, replace the pass-through upscale.
Frame generation is out.

## Parity slices (2026-12-15, branch rt-parity)

Joey's acceptance scene: headlight-car at midnight (SW: near-black
ambient + warm cone; HW was uniform dim, no headlights).

1. **Emitters**: shared `lighting::EMITTER_WGSL` verbatim,
   `EmitterUniforms` binding 14, per-emitter shadow ray (SW
   semantics: 0.01 normal nudge, blocked iff hit < d - 0.05).
   Empty set byte-identical by construction.
2. **Sky/night**: `SkyUniforms` binding 15 (shared `SKY_WGSL`),
   closest-hit ports SW `shade()` Option B term for term
   (hemisphere indirect + CPU occupancy AO, sun/moon dominant
   shadow, overcast collapse, interior floor, water sheen/spec,
   emitters into direct, lit-band luminance cap, memorized
   two-stage desaturation, emissive unlit). Declared deviation:
   no `fine_light_normal` slope tilt.
3. **Transparency**: chunk pass split + TLAS masks mirror SW
   two-trace model (mask-1 primary/shadow, mask-2 transparent
   overlay blended by cell alpha). Cutout alpha holes continue
   the trace in raygen — declared deviation: wgpu31/naga WGSL
   has no `ignoreIntersection`, so any-hit cannot reject;
   closest-hit re-trace (bounded 8) instead. Shadow rays occlude
   on cutout, as SW.
4. **Billboards**: composite in `frame::render_frame` over the
   RT depth, so HW already carried them; gate pins visibility +
   HW/SW frame parity. No hwrt change needed.

## Declared gaps (remaining)

- No bounce term (SW has none either beyond hemisphere/indirect
  floor), no fine slope-normal tilt, cutout shadow occlusion
  (above). Vehicles ride the coarse/fine worlds like everything
  else.
- Separate wgpu 31 device with CPU readback + re-upload per
  frame — no zero-copy present until a shared-device path
  exists. Everything else is GPU-resident: one shared
  device/pipeline process-wide; `HwRtRenderer` builds the
  BLAS (`PREFER_FAST_TRACE`) once per scene; texture sets are
  cached by spec content hash (scene rebuilds with an
  unchanged spec upload nothing; a changed spec uploads
  level 0 only and generates mips on GPU, premultiplied
  filter + alpha-coverage rescale mirroring the CPU chain).
  A frame is a uniform write and one trace dispatch; the
  readback runs through a two-slot async ring (submit frame
  N, collect N-1), so neither CPU nor GPU waits on the other
  in steady state — at one frame of latency, with
  `frame.camera` naming the returned frame's camera for
  depth consumers. Resize and the first frame prime the ring
  synchronously. Geometry extraction runs once at scene build,
  mirroring the software tree build. Frame-time claims wait
  for PC numbers.
- Wall-clock timings, not GPU timestamps.

## Verification

On this VM: llvmpipe exposes the RT pipeline features in
software, so `cargo test -p hwrt` covers geometry extraction,
the default-on / opt-out contract, WGSL parse + validation through
naga 31, and a real (software) trace with determinism check.
The graceful-`Unsupported` path covers adapters without the
features. Software timings say nothing about hardware frame
time.

On RT hardware (Joey's RX 9070 XT):

```
cargo run -p hwrt --example hwrt_probe --release
```

prints the adapter probe, traces a test scene twice
(determinism), writes `hwrt_probe.ppm`, and reports BLAS build
/ trace times. That run is the acceptance check for pipeline
creation, image sanity, and timings.

## Engine wiring (done) and the video-options toggle (later)

Wired: `BuiltRtScene` retains the coarse + fine worlds and
the texture spec, and holds a lazily built `HwRtRenderer`
(failure cached, so fallback never retries GPU setup per
frame); `render_built_rt` traces through it first when
preferred/forced and uploads `rgba`/`depth` into the same
`RtFrameOut` shape (Rgba8Unorm texture + linear depth buffer,
`max_dist` 1000 matching the software tracer), so fx, present
and readback downstream are unchanged. Grid-space
`SkyUniforms` + `EmitterUniforms` pass through per frame
(neutral sky / empty emitters when unseated, matching SW).

Remaining for the video-options branch:

1. `VideoSettings` gains the hardware-RT toggle (default on);
   the Options row flips it like the other video rows,
   replacing the `CDDA_VOXEL_HW_RT` env switch.
2. A zero-copy wgpu-31 surface present is a separate decision
   once PC timings exist; today the frame round-trips CPU
   memory (readback + re-upload), the one per-frame CPU cost
   left.
