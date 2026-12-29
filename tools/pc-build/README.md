# PC build for gates 0.1 / 0.2 + the Phase 3 fork tests

One command on Joey's PC:

```powershell
cd <your cdda-voxel clone>\tools\pc-build
.\Build-CddaVoxel.ps1
```

That is the whole interface. Everything below is what it does and what
to expect.

## Playing the fake engine (Phase 11 sim-server)

One command builds the Rust side, starts the sim-server (the fake
engine), and opens the renderer window connected to it:

```powershell
cd <your cdda-voxel clone>
powershell -ExecutionPolicy Bypass -File tools\pc-build\Launch-Sim.ps1
```

Options: `-Scene <name>` (default `street_block`), `-Seed <n>`,
`-Record <path>` (writes a replayable session log), `-SkipBuild`,
`-DebugBuild`, `-Headless` (smoke mode: scripted keys, no window).
The bash twin `launch-sim.sh` takes the same options with `--` flags.
Play with the game keys (hjkl / yubn / arrows, o/c, s, g, d, i, &,
;, ., >/<, Esc); WASD also move (w/a are movement aliases, s = smash,
d = drop — they are game keys, not camera keys). On the map, Q/E yaw
the camera and PgUp/PgDn step the cutaway level — but while a menu
is open, EVERY key belongs to the game: q backs out of the menu (it
does not touch the camera), PgUp/PgDn page the menu's list, and Esc
closes the menu. Mouse-drag orbits; close the window to end the
session. The camera follows the player. (Key trouble? Run with the
environment variable CDDA_VOXEL_KEY_DEBUG=1 to log every key event,
the sim mode it routed under, and the decision, to stderr.) With the
UltiCa export in assets/ultica_run1 the live world renders textured
with furniture props, voxel trees, entity billboards (the player
included) and the sim's own menus (i opens the inventory in-window);
without it, it renders the coarse-colour world. (The 2026-11-25
fix round seated all of these in the windowed path — before it,
the window showed the textured coarse world with no player, no
menus, and dead movement keys.)

## Playing REAL CDDA (applied fork + engine)

One command builds the applied fork (hooks H1-H8 + backports, via
`tools/fork-apply/apply_fork.py`), builds the engine, starts real
`cataclysm.exe --frontend=ipc` and opens the renderer on it:

```powershell
cd <your cdda-voxel clone>
powershell -ExecutionPolicy Bypass -File tools\pc-build\Launch-RealCdda.ps1
```

Options: `-Renderer rt|raster`, `-SocketPath <path>` (default
`%TEMP%\cdda-voxel.sock`; keep it under 108 chars -- AF_UNIX
`sun_path` limit, the game refuses to truncate), `-SkipForkBuild` /
`-SkipEngineBuild` (reuse previous builds), `-DebugBuild`,
`-SocketWaitSeconds <n>` (default 180: the game only listens at its
first send boundary, so this covers menu/character-creation time;
the engine starts only once the socket file exists, because its
connect-retry window is ~15 s), `-StopGameOnExit` (default: the game
is left running in its console when the engine window closes --
save/quit there).

The fork half alone is `Build-CddaVoxel.ps1 -Stage Real`: same
staging as `-Stage Fork`, then hook application, then a
`cataclysm.exe`-only build in `build-real/` (path recorded in
`results/real-binary.txt`). It is deliberately NOT part of `-Stage
All`: hooks dirty the checkout, and the baseline/fork gates want a
pristine tree. A marker file (`.real-hooks-applied` in the work dir)
lets the next run reset exactly those script-owned hook edits before
doing anything else. If `tools/fork-apply/apply_fork.py` is absent,
`-Stage Real` fails loudly before touching the checkout -- hook
application is that script's job and is never reimplemented in
PowerShell or bash. The contract assumed at the single call site in
`build-cdda-voxel.sh` is `apply_fork.py <checkout>`; if the
fork-apply slice lands a different CLI, that one line is the
integration point to adjust.

Transport: Winsock AF_UNIX (`afunix.h`), the same filesystem socket
path the engine's `uds_windows::UnixStream` connects to -- no named
pipe, no TCP. `patch_cmake.py` links `ws2_32` PUBLIC on
`cataclysm-common`/`cataclysm-tiles-common` under `WIN32`, so
`cataclysm`, `cataclysm-tiles` and `cata_test` all get it. For a
hand-rolled Makefile build instead of CMake, the equivalent lines
next to the phase3-fork.md §2 module lines are:

```make
ifeq ($(TARGETSYSTEM),WINDOWS)
  LDFLAGS += -lws2_32
endif
```

Note: the real fork publishes no `<socket>.ui-shm` store (that is
sim-server's UI channel); the engine prints `ui shm open failed` and
carries on. Menu/HUD publishing from the real game is a later slice.

## Asset pack (assets/ultica_run1)

The generated UltiCa pack is gitignored (48k files;
`materials.json` alone is 239 MB) and published as a GitHub Release
asset. `asset-pack.json` in this directory pins the release tag,
download URL and SHA-256. All three launchers
(`Launch-Sim.ps1`, `Launch-RealCdda.ps1`, `launch-sim.sh`) fetch and
verify the pack automatically when `assets/ultica_run1/materials.json`
is missing; a failed download (offline, release not published yet)
only means the coarse-colour fallback world, never a blocked launch.
Fetch or refresh by hand with:

```powershell
powershell -ExecutionPolicy Bypass -File tools\pc-build\Get-AssetPack.ps1 [-Force]
```

```sh
bash tools/pc-build/get-asset-pack.sh [--force]
```

Set `CDDA_VOXEL_NO_ASSET_PACK=1` to skip the automatic download.
Publishing a new pack: zip the pack directory as
`ultica-pack-<date>.zip` containing a top-level `ultica_run1/`
folder (exclude `*.bak*` backups and `contact.png`), create a
GitHub Release tagged `assets-<date>` with that zip attached, then
update `asset-pack.json` (tag, asset, URL, SHA-256) in the same
commit that needs the new pack.

## Why this exists

Gates 0.1 (the fork's curses/text build compiles and runs) and 0.2 (the
baseline `cata_test` run is recorded) are the master blocker: they need
a build-capable machine, and the recon VM (1.5 CPU / 6 GB) cannot
compile CDDA's ~1,500 translation units. Everything in-game inherits
them — Phase 3's first real compile of `fork/src/voxel_ipc/`, gates
3.2/3.13/3.15/3.16/3.19/3.20, 4.13/4.14, 5.10's TileDefs form, 6.4's
game-side half, Phase 8's in-game halves, and Phase 2h's live-data
seating.

## What it does, in order

1. **Deps** — finds MSYS2 (installs nothing itself; if MSYS2 is absent
   it stops and says so), then inside a UCRT64 shell pacman-installs
   only what a curses + tests build needs: gcc, cmake, ninja, ccache,
   ncurses, zlib, gettext, pkgconf, git, python. **No SDL3** — the
   tiles build is out of scope for this project (Phase 0 clarification);
   `TILES=OFF` never links it.
2. **Clone** — a *full* checkout of `CleverRaven/Cataclysm-DDA` at the
   pinned commit `7b2efa5cea38e4d4d97dd0e63b28b9148623da59` into
   `Documents\cdda-voxel-build\Cataclysm-DDA`. The repo's
   `fork-src/cdda` is a sparse recon checkout and cannot build or run
   tests (no `data/`, `lang/`, full `tests/`), so it is not used. If
   `git clone` fails, it falls back to the commit tarball over HTTPS.
   The tree must be pristine for the baseline; the script resets only
   the paths it owns and refuses to build a "baseline" on other local
   modifications.
3. **Baseline (0.1/0.2)** — CMake + Ninja, `RelWithDebInfo`,
   `-DTILES=OFF -DCURSES=ON -DSOUND=OFF -DTESTS=ON`, builds the
   `cataclysm` and `cata_test` targets only, in `build-baseline/`.
   - 0.1: runs the binary (`--help`, falling back to `--jsonverify`)
     from the source dir and records the result in `results/gate-0.1.txt`.
   - 0.2: runs the **full** `cata_test` suite (fixed seed, lexical
     order, JUnit reporter) and records `results/baseline-record.txt`,
     `baseline-summary.txt` and `baseline-failed.txt`. Upstream
     failures, if any, are part of the baseline — 0.2 passes by being
     recorded, not by being green.
4. **Fork (Phase 3)** — stages `fork/src/voxel_ipc/` and
   `fork/tests/voxel_exporter_tests.cpp` into the checkout, patches
   `src/CMakeLists.txt` (see "Two build-system facts" below), builds in
   a **separate** `build-fork/` dir, then:
   - `cata_test "[voxel]"` — the in-game form of gates 3.1 / 3.3 / 3.5 /
     3.5b / 3.6 / 3.7 / 3.8 (this is also the first compile ever of
     `voxel_real_adapter.cpp` against the real game headers).
   - Full `cata_test` again, and the failed-test set is diffed against
     the baseline: **gate 3.19 = no new failures** (`results/comparison.txt`).

Results and per-run logs land in `Documents\cdda-voxel-build\results`
and `\logs`. Exit codes: 0 = all gates passed, 2 = environment,
3 = build failure, 4 = test gate failure.

## Options

| Switch | Effect |
|---|---|
| `-Stage Baseline` / `-Stage Fork` / `-Stage Real` | run one stage only (`Real` = applied fork with hooks, playable binary; needs `tools/fork-apply/apply_fork.py`) |
| `-Jobs 8` | cap parallel compile jobs (default: cores, capped at 12 for RAM) |
| `-SkipDeps` | don't run pacman (toolchain already installed) |
| `-SkipFullSuite` | quick mode: builds + 0.1 + `[voxel]` only; no 0.2 record, no 3.19 diff |
| `-Clean` | delete the build dirs first (full recompile) |
| `-DryRun` | print the plan, touch nothing |
| `-WorkDir <path>` | move the clone/builds/results (default `Documents\cdda-voxel-build`) |
| `-Msys2Root <path>` | MSYS2 install location (default: `C:\msys64`) |

## Two build-system facts the script works around

Both were found by reading the pinned sources, not upstream docs:

1. **The source glob is non-recursive.** `src/CMakeLists.txt` collects
   `src/*.cpp` only, and `tests/CMakeLists.txt` globs `tests/*.cpp`
   (that one works in our favour — the voxel cases are picked up
   automatically). `patch_cmake.py` appends `src/voxel_ipc/*.cpp`
   after the glob, idempotently, and fails loudly if the anchor text
   ever changes upstream.
2. **FlatBuffers version split.** The generated IPC header asserts
   FlatBuffers **24.3.25**, but upstream vendors **1.12.0** under
   `src/third-party` for its own TUs (flexbuffers etc.). The script
   stages the 24.3.25 headers from `tools/stub-server/third_party`
   into `src/voxel_ipc/flatbuffers/` and gives only the voxel sources
   `src/voxel_ipc` as an extra include dir (per-source
   `INCLUDE_DIRECTORIES` in the patch), so the generated header's
   quoted include resolves to 24.3.25 and no game TU ever sees it.
   If the first fork compile dies with a FlatBuffers version
   `static_assert` or a `flatbuffers/flatbuffers.h not found` error,
   this isolation is the first thing to check.

## What it deliberately does NOT do

- **Hooks H1–H8 are not applied by the baseline/fork stages.** They
  are only needed for *live* IPC — a running game serving the engine
  — which is `-Stage Real` (above), applying them via
  `tools/fork-apply/apply_fork.py`. The `[voxel]` Catch2 cases link
  the exporter directly and do not need them, and the baseline must
  stay pristine, so `All` never applies hooks.
- **The IPC transport is AF_UNIX on both platforms**: POSIX sockets
  on Linux, Winsock AF_UNIX (`afunix.h`, `ws2_32`) on Windows, same
  socket-path contract the engine connects to. The Windows side is
  cross-compile-gated (mingw) on the VM; its runtime acceptance is
  the `Launch-RealCdda.ps1` run on Joey's PC.
- **No SDL3, no tiles build, ever** (Phase 0 decision).

## Expectations and known risks

- First baseline build: tens of minutes on the 9800X3D (the full suite
  run is of the same order). ccache is on, so rebuilds after a fix are
  much faster. Disk: plan on ~25 GB for clone + two build trees.
- Upstream compiles with `-Werror`. If a newer UCRT gcc than upstream
  CI's turns a new warning into an error in *upstream* files, the
  build stops there — that is a toolchain-drift finding to record,
  not something this script papers over.
- First fork compile will very likely need small fixes in
  `voxel_real_adapter.cpp` — `docs/phase3-fork.md` §4 lists the known
  candidates (string-id conversion spelling, `vpart_info::has_flag`
  form, accessor names). Fix them in `fork/src/voxel_ipc/` in this
  repo (not in the build checkout — the fork stage re-copies from
  here), then re-run `-Stage Fork`.

## After it passes

Send back `results/baseline-record.txt`, `results/voxel-summary.txt`
and `results/comparison.txt` (or just say it passed) — that closes
0.1/0.2, converts Phase 3's conditional gate, and unblocks the
in-game halves listed at the top. The plan's Phase 0/3 records get
updated from those files.
