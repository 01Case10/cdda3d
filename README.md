# cdda-voxel

A voxel-rendered frontend for *Cataclysm: Dark Days Ahead* (CDDA).

The game keeps simulating. A lightly forked CDDA 0.I-1 publishes world
state over IPC, and a separate Rust engine renders that state as a
textured voxel world — terrain, furniture, vehicles, items, fields and
creatures — using models derived from the UltimateCataclysm (UltiCa)
tileset. The engine never simulates gameplay; it renders what the game
publishes and forwards input back.

```
CDDA 0.I-1 + fork hooks (C++) ──FlatBuffers over AF_UNIX──▶ voxel engine (Rust/wgpu)
        ▲                                                        │
        └──────────────────── input / menu actions ◀─────────────┘

sim-server (Rust) ──same protocol──▶ voxel engine
   bounded development/test simulation using real 0.I-1 definitions
```

**Status as of 2026-12-29** (main `0e897869`, before this README
update): this is a working, playable-in-development frontend, not a
finished release. The simulation-side frontend (menus, vehicle editing,
starting scenarios) is the most complete surface; the real-CDDA path
plays in-world but still owes menu/HUD publishing and a full Windows
acceptance pass on real hardware. Details and honest gaps below.
`plan.md` is the living project plan and phase record.

## What works today

### Two backends, one protocol

- **Real CDDA.** `tools/fork-apply/apply_fork.py` turns a pristine
  CDDA **0.I-1** checkout (commit `7b2efa5`) into the applied fork:
  hooks H1–H8 plus backports B1–B4 restoring the master APIs the hooks
  need. Transport is AF_UNIX on both platforms — POSIX sockets on
  Linux, Winsock AF_UNIX on Windows, same socket-path contract.
  Play Now and custom character generation against the real fork are
  proven on the development VM. Still owed on the real-game path:
  MenuView/HUD/video/vehicle publish port (menus currently come from
  the sim), curses mouse-cell conversion, the `vertical_shift` hook,
  Makefile build support, and windowed keyboard + save/quit
  verification on Windows.
- **sim-server.** A Rust development simulation speaking the same
  protocol, driven by real 0.I-1 definitions and UltiCa art. This is
  where most frontend work is built and gated: all 59 starting
  scenarios have been captured through it, and it is the surface the
  menu and vehicle-editing work below runs on. It is a bounded test
  simulation, not a reimplementation of CDDA.

A tile is never one object in this design: terrain, furniture and trap
are one each, fields are a sparse list, items are top-item-plus-count,
and creatures and vehicles are separate entities. The protocol
(FlatBuffers, `schema/cdda_ipc.fbs`, length-prefixed envelopes) carries
snapshots and deltas with verifier-first decoding.

### Rendering

- **Three render paths** over one shared wgpu/naga 31 device:
  a textured raster path, a software ray tracer over a Sparse-Voxel
  64Tree, and **hardware ray tracing** (default on, software fallback,
  `CDDA_VOXEL_HW_RT=0/1` to force). The old CPU-readback ring is gone;
  HW RT shares the engine device. Dense-scene HW RT is gated on the
  VM; frame time on a real GPU (RX 9070 XT) is still to be measured.
- **Lighting follows the game's tile light values**, not a separate
  artistic model. Enclosed rooms get no sun on rim or interior even
  when the cutaway removes the roof visually; unseen space renders as
  black tiles, not skybox (the sky is visible only on upward rays when
  the player is outside).
- **Live light emitters, default on**: declared light sources shine —
  street/floor lamps with real `light_emitted`, scene lights, fire,
  held and ground light items (flashlight), vehicle headlights. The
  glow comes from dormant source voxels inside the model itself; there
  is no overlay glow volume. Dead lamps (no `light_emitted` in their
  definition) stay dead.
- **Wall cutaway, default on**: camera-facing wall runs stub down
  corner to corner so interiors read; windows and open doors chop the
  run; no corner posts.
- **Ambient occlusion** modes Base / GTAO / Ray-traced (default
  Ray-traced), **TAA** (default off, never stacks on FSR), and
  **video options** (window modes, resolution, keep/revert confirm)
  in both menu systems.
- **HDR output** phases 0–3 plus a test pattern are merged behind
  `--hdr auto|off`, **default off**. SDR output is byte-identical with
  HDR off; HDR parity is gated on the VM. Real HDR display behaviour
  (Windows scRGB, paper-white) is unverified.
- **Volumetric fog** slice 1 (world-grid) is merged, **default off**,
  CLI/env only. The mechanism works; the look is not there yet, so it
  is parked.
- **FSR** is plumbing only: motion vectors and render-resolution
  plumbing are in, but real dispatch needs the FSR SDK and a signed
  DLL on Windows, so the declared fallback runs. Frame generation is
  out of scope.

### World and models

- The **voxelizer** derives textured fine models from UltiCa sprites.
  The current generated pack (`assets/ultica_run1`, gitignored — see
  below) carries **12,273 materials, 1,484 models and 21,073 tile
  sprites**, including worn/wielded equipment overlays (all 1,228
  wielded tools) and translucent model voxels (sunken-heli water,
  glazed windshield).
- **Terrain fine-model programme**: batches B1–B11 are merged —
  shaped models for machines, posts, vegetation, shelters, gates and
  barriers, LIXA/exotic structures and singles. The flat-terrain
  census is down to 34 ids (24 pseudo, 4 treetops, 6 no-art) that stay
  flat by design.
- **Wall-line (fine walls)**: the W1 prototype is merged behind the
  **Wall panels (fine walls)** Options row, **default off** — inset
  wall panels with sprite-proportioned windows and a swinging door
  leaf. It stays off because the measurement gate failed for
  default-on: a dense city scene took 56.8 s and 1.94 M quads with
  fine walls versus 8.7 s and 1,522 quads coarse (naive per-cell
  mesher). Greedy meshing and an LOD bound are the active fix; wall
  destruction must keep working through both. W2–W7 (219 more wall
  ids) are untouched.
- **Creatures are billboards** (UltiCa sprites, worn/wielded overlays
  included); vehicles render as voxel assemblies and are editable
  (below).

### Menus and interaction

- **Classic menus are complete** — every CDDA menu at exact parity
  (character generation, worldgen, NPC dialogue, debug/editmap,
  minigames, bionics, mutations; save excluded, Load display-only).
  Keyboard behaviour matches CDDA exactly; only mouse support is
  added.
- **Modern menus (M1–M9) are complete** — real HTML/CSS via Blitz,
  mouse-navigated, system-level equivalence with Classic (every
  Classic capability exists somewhere in Modern; 70/70 equivalence
  gate). The sim publishes data; the engine draws. Nothing is drawn
  from sim UI in Modern mode.
- **Vehicle editing is complete** (slices 0–6 plus shape variants),
  Classic and Modern. Known gaps: crew, tire change, jacking,
  morale/light, ownership, XP, fault model, variant sprites.
- **First-person**: Phases 0+1 are merged — camera mode, `--fp`
  capture flag, first-person scene policy (unseen fill, background).
  Live first-person controls are the next phase, not yet merged; the
  orbit camera with Q/E yaw and cutaway stepping is the playable
  camera today.

## Known gaps and active work

- **Windows/PC acceptance is the big open item.** Most gates run
  headless on a Linux VM (llvmpipe). Unverified on real hardware:
  Windows real-game build/launch and save/quit, HW RT frame time,
  resize/FSR/menu behaviour, HDR on a real display, live-emitter and
  wall-panel frame time, cutaway feel. Anything unverifiable on the VM
  ships default-off behind a menu toggle; hardware RT and live
  emitters are the two explicit default-on exceptions.
- Greedy meshing + LOD for wall panels (above), then W2–W7.
- Real-fork MenuView/HUD/video/vehicle publishing; baseline test
  record (3.19) on the applied fork.
- A known rendering bug: the trashcan (`f_trashcan`) can draw both its
  fine model and a coarse full-height column. A fix lane is in
  progress; it is not in main yet.
- RT gaps: fine slope-normal tilt, overlay trace performance on PC,
  and a contree panic on llvmpipe for dense oblique city scenes
  (binding-size limit; built even on the HW path).
- Items beyond tools: 7,680 all-items overlay entries are still
  missing (tools are complete at 1,228/1,228).
- Fog calibration/look, flashlight visibility leaking through walls,
  and emitter intensity/range mapping are named, unratified defaults
  awaiting a look-and-feel pass.

## Running it

### Windows (PC build scripts)

```powershell
cd <your cdda3d clone>
powershell -ExecutionPolicy Bypass -File tools\pc-build\Launch-Sim.ps1       # sim-server + engine
powershell -ExecutionPolicy Bypass -File tools\pc-build\Launch-RealCdda.ps1  # real CDDA fork + engine
```

`Launch-RealCdda.ps1` builds the applied fork (MSYS2 UCRT64) and the
engine, starts `cataclysm.exe --frontend=ipc`, and opens the renderer
on it. `tools/pc-build/README.md` documents every option and stage
(`Build-CddaVoxel.ps1 -Stage Baseline|Fork|Real`).

### Linux

```sh
tools/pc-build/launch-sim.sh        # sim-server + engine
tools/capture.sh --snapshot stub-house --camera 6,6,45,45 \
  --size 1280x720 --out captures/house.png   # headless capture
```

Headless capture needs a wgpu adapter (Mesa lavapipe works, slowly).
Useful engine flags: `--renderer raster|rt`, `--ao base|gtao|rt`,
`--aa off|taa`, `--hdr auto|off`, `--fp x,y,z,heading,pitch`,
`--wall-panels on|off`, `--live-emitters on|off`.

### The asset pack

`assets/` is gitignored: the pack is 48k generated files and
`materials.json` alone is 239 MB, so it is published as a **GitHub
Release asset** instead of living in git history. The launchers
download the pinned pack automatically when it is missing
(`tools/pc-build/asset-pack.json` pins the release tag, URL and
SHA-256; `Get-AssetPack.ps1` / `get-asset-pack.sh` fetch and verify
it, ~68 MB compressed). Set `CDDA_VOXEL_NO_ASSET_PACK=1` to skip the
download and render the coarse-colour fallback world instead. The
pack is generated by the voxelizer from the UltimateCataclysm
tileset; derived textures are CC BY-SA 3.0 (see the pack's
`ATTRIBUTION.md`). The worn/wielded overlay step is not yet folded
into the regen recipe, so a from-scratch regen does not yet
reproduce the shipped pack exactly.

## Layout

```
plan.md            living project plan + phase/test record
schema/            cdda_ipc.fbs — IPC FlatBuffers schema
crates/
  proto/           schema codegen, framing, sync, proto client
  engine/          wgpu/winit engine: raster + RT + HW RT, menus, capture
  mesher/          chunk data + meshers, no GPU deps
  voxelizer/       UltiCa sprite → fine voxel model generation
  tileset/         tileset resolution (as the game resolves it)
  sim/             bounded simulation behind sim-server
  hwrt/            hardware ray tracing
  lighting/        tile-light model, emitters
  billboard/       creature/entity billboards
  vehicles/        vehicle assemblies + editing state
  fx/, transient/, hardcases/, treebuild/, ui-share/, release/
tools/
  sim-server/      Rust test simulation speaking the IPC protocol
  fork-apply/      apply hooks H1–H8 + backports to CDDA 0.I-1
  pc-build/        Windows/Linux build + launch scripts
  stub-server/     C++ fake-snapshot server for protocol work
  capture.sh       headless PNG capture wrapper
fork/              fork sources: voxel_ipc exporter, hooks, tests
tileset-additions/ tracked UltiCa additions (overlays, tools)
assets/            generated pack (gitignored)
docs/              phase records, protocol, licensing, audits
```

## Quick checks

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace
tools/stub-server/build.sh && tools/stub-server/cpp-roundtrip
```

Note: the repo is not `cargo fmt`-clean; do not run `cargo fmt` on the
engine crates. In-tree stub binaries (`tools/stub-server/stub-server`,
`cpp-roundtrip`) go stale silently — delete and rebuild them if
cross-language gates fail in the main tree but pass in a clean
worktree.

## Licensing

Project code is MIT (see `LICENSE`; workspace crates declare
MIT OR Apache-2.0). CDDA and the UltimateCataclysm tileset are
CC BY-SA 3.0; derived textures in the asset pack carry that license
with attribution. See `docs/licensing.md`.
