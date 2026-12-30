# Fork harness — Phase 3 gate evidence (standalone)

Builds the REAL exporter core (`fork/src/voxel_ipc/voxel_exporter.cpp`,
`voxel_server.cpp`, `voxel_input.cpp`, `voxel_frontend.cpp`) against a
mock game-state layer (`mock_world.*`: shelter, house with doors/windows,
road+field, multi-storey+basement, vehicle on a road) implementing the
same `IGameAdapter` interface as the fork's real adapter, and runs the
Part II §6 gate checks that do not require the compiled game:
3.1 (harness form), 3.3, 3.4, 3.5, 3.5b, 3.6, 3.7, 3.8, 3.9 (1,100 turns,
10 seeds), 3.9b, 3.10, 3.11, 3.12, 3.14, 3.17, 3.18 (measured), plus a
schema round-trip and input-order check. It then decodes the produced
snapshot with the real Rust `proto` crate (`rust-decode/`).

Run: `./run.sh` — exit 0 iff every check passes.

What this does NOT prove: anything in-game. Tests 3.1 (full registry),
3.2, 3.13, 3.15, 3.16, 3.19, 3.20 and the in-game forms of the rest wait
for tests 0.1/0.2 on a build-capable machine (see docs/phase3-fork.md §5).

## F0 fork Modern-UI publish (2026-12-29, Lane C)

Added checks, both headless against the real module code:

- **HB1** — `Heartbeat` (voxel_server.h) exact boundaries: ping due
  at ≥1000 ms, timeout at >3000 ms (strict), and a late-drained ping
  (`note_seen`) clearing an already-expired timeout.
- **IDLE1** — idle-connect over a real AF_UNIX socket against the
  real `Frontend` singleton + mock adapter: Hello exactly once on
  accept, repeated no-ack polls (H6-slice shape) stay enabled and
  send nothing further, a late HelloAck completes the handshake
  (TileDefs follows).

### F0 UI round-trip (wired once Lane B landed, same day)

`run.sh` ends with the UI round-trip section, guarded so the
harness also runs on trees without Lane B's module: if any of
`voxel_ui_types.h`, `voxel_ui_exporter.{h,cpp}`,
`voxel_ui_shm.{h,cpp}` is missing it prints
`UI-ROUNDTRIP SKIP: … missing: …`; if the module exists but
`ui_roundtrip.cpp` does not, it prints `UI-ROUNDTRIP NOT WIRED …`
and fails outright under `FORK_HARNESS_REQUIRE_UI=1` (how the F0
exit gate runs it). The main harness compile also picks up
`voxel_ui_exporter.cpp`/`voxel_ui_shm.cpp` when present, since
`voxel_frontend.cpp` depends on them.

Wired form: `ui_roundtrip.cpp` builds plain-struct fixtures,
asserts change-hash semantics (stable; adaptor-depth excluded;
cell/menu/hud-presence changes republish), rasterises + publishes
the grid twice through `UiShmWriter` (seq 1→2, buffer flip; frame 2
has a blue corner cell), serializes HudView → MenuView → UiFrame
through `voxel_ui_exporter`, C++-decodes each
(`decode_payload` verify+unpack, field survival), and writes
`out/ui-{hud,menu,frame}.bin` + `out/ui-test.ui-shm`.
`rust-decode --ui ../out` then proto-decodes the three payloads
(variant + fixture fields) and opens the shm file with the real
`ui_share::UiShmStore::open_file`/`read_latest`, asserting
geometry/seq match the UiFrame and the corner pixel is frame 2's
blue. Golden-fixture sharing with sim builders (plan §5.3) starts
when F1 surfaces exist; F0 fixtures are harness-local.

### F0 remainders (coordinator, post-Lane-A/B)

- **Heartbeat ordering**: the §2.1 fix (drain queued pings before
  the timeout check at a send boundary) is Frontend-level and its
  clock is `steady_clock` inside `voxel_frontend.cpp` — not
  reachable headless without a real >3 s wait. Coordinator adds
  either a clock-injection seam test here or a `cata_test [voxel]`
  case once Lane A's reorder lands; HB1 covers only the pure
  `Heartbeat` arithmetic.
- **Idle-connect UI publish**: IDLE1 proves the ack transition is
  reachable idle; asserting that the transition publishes the
  current surface (Hud→Menu→UiFrame, hash reset on reconnect,
  plan §2.3) needs Lane B's serializer + Lane A's ack wiring.
  Extend IDLE1: ack with `ui-publish-v1`/`ui-shm-v1` capabilities,
  assert the triple arrives with no further input; disconnect,
  reconnect, assert it republishes.
- **Hook-site compile coverage** (H9) comes only from the
  applied-tree CI job (`applied-tree-build-and-test` in
  ci-nightly.yml), never from this harness.
