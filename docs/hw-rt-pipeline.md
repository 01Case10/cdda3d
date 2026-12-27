# Hardware RT pipeline (wgpu 31) — `crates/hwrt`

Status: implemented and wired into the engine,
**default-on in the live frame path** (with software
fallback). `CDDA_VOXEL_HW_RT` is the env switch (`0`/`off`
forces software, `1`/`on` forces hardware including
captures). Since the readback-removal plan (2026-12-27)
the whole engine is on wgpu/naga 31 and HW RT runs on the
engine's one shared device with GPU handover — no CPU
readback, no async ring.

## Why a separate crate

The ray-tracing *pipeline* API (`create_ray_tracing_pipeline`,
`begin_ray_tracing_pass`, `trace_rays`, `@ray_generation` /
`@closest_hit` / `@miss` WGSL) exists only in wgpu 31, so
`crates/hwrt` isolates the RT pipeline, geometry extraction
and shader. Since 2026-12-27 the whole workspace is on
wgpu/naga 31.0.1: the menu stack (`vello_gpu`,
`vello_gpu_shaders`, `anyrender_vello_gpu`, `wgpu_context`)
is vendored under `third-party/` with minimal descriptor
patches until upstream ships a wgpu 31 line (see
`third-party/README.md`). One shared device
(`engine::gpu::create_device`) serves world, overlays,
menus and HW RT; `HwContext` is built from that device and
owns the pipeline plus BLAS/texture caches.
`CDDA_VOXEL_NO_RT_DEVICE=1` forces a plain device (HW RT
off) if the RT driver path misbehaves.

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
   Chunk BLAS are cached on the `HwContext` by content
   hash, so a scene rebuild rebuilds only changed chunks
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
4. Hands GPU outputs to the caller on the shared device:
   color `Rgba8Unorm` storage texture, linear-depth buffer
   (`max_distance` on miss), and — when motion vectors are
   on — `Rg32Float` motion + `R32Float` reactive storage
   textures, all written by `textureStore`/buffer stores in
   ray generation. The trace submits on the shared queue
   ahead of composition; queue order is the only
   synchronization (no wait, fence or readback), and the
   frame is the current camera's. Stats ride along
   (cells/faces/triangles, BLAS build ms, submit-side trace
   ms, adapter identity, shadows active).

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
the mitigation. Transparent-overlay alpha is the reactive
texture (the mask seed). `HwRtFrame::reset` marks frames
with no usable history (first frame, resize, background
flip, FSR mode toggle, and after a software fallback
frame). MV/reactive textures exist only when FSR or TAA
jitter is on (1x1 dummies bound, `None` returned, otherwise).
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
- Output textures/buffer are allocated fresh per frame and
  owned by the returned frame (no pooling yet).
  `HwRtRenderer` builds the BLAS (`PREFER_FAST_TRACE`) once
  per scene; texture sets are cached by spec content hash
  (scene rebuilds with an unchanged spec upload nothing; a
  changed spec uploads level 0 only and generates mips on
  GPU, premultiplied filter + alpha-coverage rescale
  mirroring the CPU chain). A frame is a uniform write and
  one trace dispatch on the shared queue. Geometry
  extraction runs once at scene build, mirroring the
  software tree build. Frame-time claims wait for PC
  numbers.
- Failure handling (Step 4): device loss logs and exits
  (no rebuild); uncaptured errors log; 3 consecutive HW
  render errors disable HW RT for the session (software
  frames continue); an Outdated/Lost surface reconfigures
  and skips a frame; a poisoned HW state lock resets to
  software instead of panicking every frame.
- Wall-clock timings, not GPU timestamps.

## Verification

On this VM: llvmpipe exposes the RT pipeline features in
software, so `CDDA_VOXEL_REQUIRE_HW_RT=1 cargo test -p hwrt
--test hw_rt_gate` covers geometry extraction, the
default-on / opt-out contract, WGSL parse + validation
through naga 31, a real (software) trace with determinism
check, dense (>256-layer) specs, odd-width 1283, reset
semantics and the device-lost callback. REQUIRE turns
Unsupported skips into failures, so green means traces ran.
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
preferred/forced and passes the GPU handles through
`RtFrameOut` (Rgba8Unorm color texture + linear depth
buffer + optional motion/reactive textures, `hw_traced`
flag, `max_dist` 1000 matching the software tracer).
TAA reads the motion texture directly; FSR inputs are
filled by one MRT convert pass (Rg16Float motion, R8Unorm
reactive clamped to 0.9). Grid-space
`SkyUniforms` + `EmitterUniforms` pass through per frame
(neutral sky / empty emitters when unseated, matching SW).

Remaining for the video-options branch:

1. `VideoSettings` gains the hardware-RT toggle (default on);
   the Options row flips it like the other video rows,
   replacing the `CDDA_VOXEL_HW_RT` env switch.
2. PC acceptance of the shared-device path (RX 9070 XT):
   REQUIRE_HW_RT gates, probe, resize/minimize-restore,
   menus over a moving camera, each FSR mode, frame time
   vs the Step 0 baseline.
