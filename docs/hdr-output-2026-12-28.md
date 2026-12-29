# HDR output (plan 2026-12-28)

Implementation record for the HDR output plan: SDR stays
byte-identical, HDR matches SDR up to reference white with only
emissive/effects/sky highlights/specular above 1.0, the lit-band
cap stays, opt-in `--hdr auto|off` (default off).

## Phase 0: gaps filled (2026-12-28)

Machine: headless VM, Ubuntu 24.04.5 LTS, no display
(`DISPLAY`/`WAYLAND_DISPLAY` unset), no monitor, OS HDR n/a.
GPU: llvmpipe (LLVM 20.1.2, 256 bits), Mesa 25.2.8 Vulkan ICD
(reinstalled after a VM replacement wiped it). Backend: Vulkan.
No surface can be created here, so `format_capabilities` and
`display_hdr_info` cannot be logged from this machine — there is
no HDR format advertised and no display HDR info; offscreen work
proceeds and display verification is the PC checklist (phase 4).

Surface handling at `main` e5e950dd, verified in code:

- `resumed()` (`crates/engine/src/main.rs`): creates the window
  and surface, shared device via `gpu::create_device`, then
  `caps = surface.get_capabilities(&adapter)`; format = first
  `caps.formats` entry with an sRGB suffix, else `caps.formats[0]`.
  Config: `RENDER_ATTACHMENT`, `PresentMode::Fifo`,
  `alpha_mode = caps.alpha_modes[0]`, `view_formats: []`,
  `desired_maximum_frame_latency: 2`,
  `color_space: SurfaceColorSpace::Auto`. `format_capabilities`
  and `display_hdr_info` are never queried; no HDR format can be
  selected.
- Resize: `WindowEvent::Resized` reconfigures width/height only
  (`overlay::resize_action`); format/present mode/colour space
  and the present blit are untouched. No `Moved` or
  `ScaleFactorChanged` handler: a monitor move is seen only via
  `Resized` and via `Outdated`/`Lost`/`Suboptimal` in `render()`,
  which reconfigures with the same config.
- Monitor use: borderless/fullscreen pick
  `event_loop.primary_monitor()` at startup;
  `apply_video_settings` uses `current_monitor()` for mode
  changes. Nothing re-queries surface capabilities after startup.
- Present: the composed offscreen texture (today always
  `Rgba8UnormSrgb`) is blitted identity to the surface
  (`frame::PresentBlit`, plain sample: sRGB decode on sample,
  encode on write).

wgpu 31.0.1 API (verified in the registry sources, not the
plan): `SurfaceCapabilities::format_capabilities:
Vec<SurfaceFormatCapabilities { format, color_spaces:
SurfaceColorSpaces }>` exists; `formats` lists only
Auto-configurable formats, HDR-only formats appear only in
`format_capabilities`. `SurfaceColorSpace::ExtendedSrgbLinear`
(scRGB) exists. `tone_map_headroom` is a method on
`DisplayHdrInfo` (from `surface.display_hdr_info(&adapter)`),
returning `Option<f32>`; unknown is `None`, never zero.
`DisplayHdrInfo.luminance.sdr_white_nits` carries the Windows
SDR white level. No HDR metadata write API exists.

Baseline SDR captures and test counts: recorded in the lane
report (`your_files/hdr-output-2026-12-28/report.md`) with md5s;
the captures live beside it under `baseline/`.
