# tools/fork-apply — apply the voxel fork to a CDDA 0.I-1 checkout

`apply_fork.py <checkout>` turns a pristine CDDA **0.I-1**
(`7b2efa5`) checkout into the applied fork tree, in place:

- copies `fork/src/voxel_ipc/` → `src/voxel_ipc/` and
  `fork/tests/voxel_exporter_tests.cpp` → `tests/` (the tests CMake
  glob `tests/*.cpp` picks it up; no tests build edit needed);
- stages FlatBuffers **24.3.25** headers from
  `tools/stub-server/third_party/flatbuffers/` →
  `src/voxel_ipc/flatbuffers/` (upstream vendors 1.12.0; the
  generated IPC header static_asserts 24.3.25 and its quoted
  `"flatbuffers/flatbuffers.h"` include resolves next to itself);
- applies hooks **H1–H10** (`fork/hooks/hook_patches.md`) and
  backports **B1–B4** (`fork/hooks/backport_patches.md`) as
  exact-string anchored edits — 48 edits across 22 upstream files
  (recounted F1 2026-12-30; H9 F0, H10 F1),
  every anchor verified against the actual 0.I-1 tree;
- adds the CMake build lines to `src/CMakeLists.txt` (module
  sources + per-source include dir; supplement block with
  `SKIP_PRECOMPILE_HEADERS` for the module and `ws2_32` linked into
  `cataclysm-common`/`cataclysm-tiles-common` on Windows for the
  AF_UNIX Winsock transport).

Safety properties:

- **Base check first.** Signature anchors (free-function
  `bool do_turn()`, `enum class lit_level : int`, `cli_opts`,
  non-recursive CMake glob, …) must match or the script refuses
  before touching anything.
- **Preflight, then write.** Every edit anchor is verified (present
  exactly once, or replacement already present exactly once) before
  any file is written. A mismatch aborts with the hook name and a
  nonzero exit, leaving the checkout untouched. A partially
  applied/corrupted hook (distinctive inserted identifier present,
  full replacement absent) also aborts by name instead of nesting a
  second copy.
- **Idempotent.** A second run reports every edit already applied
  and changes nothing. `--check` verifies the applied state without
  writing (exit 0/1).
- Recognises the sources block `tools/pc-build/patch_cmake.py`
  installs as already-applied (the PCH/Winsock supplement is still
  added on top).

The Makefile build is **not** patched (CMake only, matching the PC
build); `docs/phase3-fork.md` §2 has the Makefile lines if needed.

## Adaptations from the hook/backport documents

Each is the minimal faithful change for the 0.I-1 base; none invents
behaviour.

**A1 — Hook glue (`voxel_hooks.h` + two `.cpp`) in `fork/`.**
`voxel_frontend.h` transitively includes `cdda_ipc_generated.h` →
flatbuffers 24.3.25 headers, whose include guards
(`FLATBUFFERS_BASE_H_` etc.) are identical to upstream's vendored
1.12.0. Game TUs reach the 1.12 headers via `units.h` →
`flexbuffer_json.h` → `<flatbuffers/flexbuffers.h>`, via the PCH
(`pch/main-pch.hpp` includes `<flatbuffers/flexbuffers.h>`), and
`main.cpp` includes `<flatbuffers/util.h>` directly — so any game TU
including `voxel_frontend.h` trips the generated header's version
static_assert (or breaks upstream's flatbuffers use, order
depending). The documents' H1/H5 snippets call
`Frontend::instance()` directly from `main.cpp`/`map.cpp`; as
written they cannot compile on this base. Instead, game TUs include
only the lightweight `voxel_ipc/voxel_hooks.h` (no flatbuffers, no
game headers) and call free functions: `enable_frontend(path)` (H1;
constructs the static `RealAdapter` over `get_map()` and enables,
exactly the documented snippet, split across
`voxel_hooks_game.cpp`/`voxel_hooks_frontend.cpp` so no TU mixes
game headers with the generated header) and `hook_*` forwarders
(H5). This is the "tiny free function in fork glue" shape
`hook_patches.md` H3 already specifies. The glue files live in `fork/src/voxel_ipc/` (adopted 2026-12-16,
coordinator-approved; the apply script copies them with the
module). The same split covers the H3/H4 send boundary
(`voxel_ipc_hook_send_boundary()` in `voxel_hooks_game.cpp` →
`hook_send_boundary(cx,cy,cz)` in `voxel_hooks_frontend.cpp`) and
the H6 wrapper's frontend access (`hook_poll_peer` /
`hook_next_queued_input` / `hook_frontend_active`).

**A2 — `--frontend ipc`, space form (H1).** Upstream
`process_args` matches the flag string exactly; there is no
`--flag=value` form. The handler is as documented, but the help
text (and any launcher) must use `--frontend ipc --ipc-path <path>`.

**A3 — Send boundary is a free function (H3/H4).** Already recorded
in `hook_patches.md`: on 0.I-1 `do_turn()` is a free function
(do_turn.cpp:455) with returns at the two
`turn_handler::cleanup_at_end()` sites and the final `return
false;` — all three hooked, plus the `game::draw` flush (H4).
Hook lines call the global `voxel_ipc_hook_send_boundary()`
(coordinator-implemented in `voxel_real_adapter.cpp` glue, declared
in `voxel_real_adapter.h`, which both hook TUs include). H4's
`draw_ter()` suppression reads `voxel_ipc::frontend_requested()`,
declared via `voxel_hooks.h` in `game.cpp` (A1).

**A4 — H5 hook bodies live in `map.cpp`, not `map.h`.** On the
master pin the dirty setters were inline in `map.h`; on 0.I-1
`map.h` only declares them and the definitions are in `map.cpp`
(`set_transparency_cache_dirty` :295/:302,
`set_seen_cache_dirty` :313/:327, `invalidate_map_cache` :397,
`shift` :7949). Hooks sit at those definitions' entries (shift: at
exit, after the actualize loop), so `map.h` — included everywhere —
needs no voxel include at all. Two additions beyond the document:
the whole-zlevel `set_seen_cache_dirty(int)` overload (exists on
0.I-1, not in the doc) is hooked via `hook_seen_dirty_z`, else a
z-wide seen change could be missed; and creature/vehicle hooks are
entry hooks on the core overloads
(`creature_tracker::add/update_pos/remove`,
`vehicle::install_part(vehicle_part&&)`,
`vehicle::remove_part(vp, handler)`), so a failed operation still
sets the dirty flag — harmless (one extra entity/vehicle diff).
`map::vertical_shift` is **not** hooked (document is silent); if
bubble-z remapping needs an epoch bump like `shift`, that is a
coordinator decision.

**A5 — H6 injects in `handle_input`, not `get_raw_input`
(coordinator decision).** On 0.I-1 `get_raw_input()`
(input_context.cpp:1127) only returns `next_action`; the platform
queue is drained in `input_context::handle_input(int)` (:444). The
hook replaces that one line with
`voxel_ipc::get_input_event_or_platform( inp_mngr, preferred_keyboard_mode, timeout )`
and includes `voxel_ipc/voxel_input.h`. All `get_raw_input()`
consumers (menus etc.) are covered since they read the
`next_action` this loop sets. **Named gap:** direct
`inp_mngr.get_input_event()` callers (animation.cpp, debug.cpp,
input.cpp keybindings) bypass injection.

**A6 — CMake supplement.** Beyond the `patch_cmake.py` sources
block: `SKIP_PRECOMPILE_HEADERS ON` for `src/voxel_ipc/*.cpp`
(the PCH's flatbuffers 1.12 flexbuffers would guard-collide with
the staged 24.3.25 headers in every module TU) and, on Windows,
`target_link_libraries(<common> PUBLIC ws2_32)` for whichever of
`cataclysm-common`/`cataclysm-tiles-common` exists (appended at EOF
so the targets are defined; PUBLIC so `cata_test` inherits it).

**A7 — H7 accessor wired 2026-12-16.** `RealAdapter::tile_defs()`
emits trap defs (kind 2) from `get_all_traps_for_voxel()`.

B1–B4 applied **verbatim** as documented (B4's JSON half is a
documented no-op: the tinted weather types don't exist in 0.I-1).
H2 is the CMake work above. H8 is verbatim (include + one line).

## Dependencies on other lanes (compile will name these)

- `voxel_ipc_hook_send_boundary()` — declaration in
  `voxel_real_adapter.h`, definition in `voxel_hooks_game.cpp`.
- `voxel_ipc::get_input_event_or_platform(...)` and
  `to_input_event` — `voxel_input.{h,cpp}` (input lane);
  `voxel_input.h` must be includable from a game TU
  (`input_context.cpp`), i.e. game-header-guarded so it does not
  pull the generated header there (A1).
- `fork/tests/voxel_exporter_tests.cpp` includes game headers
  (→ flatbuffers 1.12) **and** `voxel_ipc/voxel_exporter.h`
  (→ generated header, 24.3.25) in one TU — same guard collision
  as A1. Mitigated by per-source properties in
  `tests/CMakeLists.txt` (staged-header include dir first for that
  TU, `SKIP_PRECOMPILE_HEADERS`); compile will confirm include
  ordering.
- The static `RealAdapter` binds the `map&` that `get_map()`
  returns at enable time. Lifetime verified on 0.I-1: `g` is
  created once in `main()` and reset only at exit; `game::m`
  references the `current_map` owned by that game object, so the
  reference stays valid across world load/save.
- Enable happens right after `g = std::make_unique<game>()`,
  before `load_static_data()`; the handshake waits for the first
  send boundary, so `--jsonverify`/`--check-mods` exits never
  touch the socket.

## Verified (2026-12-16, slice A)

Against a fresh rsync of pristine 0.I-1 (`7b2efa5`) at
`~/workspace/cdda-real-apply-test` (`.git` kept): `--check` fails
on pristine; apply lands all 46 edits (20 upstream files,
+260/−5 lines) + 49 copied files + 3 glue files; second apply is a
no-op (46 already-applied, 0 edited, 0 copied); `--check` passes;
wrong-base directory refused; a corrupted H6 line aborts by name
with nothing written. Pristine tree untouched. **Not compiled** —
that is the coordinator's slice.
