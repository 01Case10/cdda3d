# Real-CDDA in-world smoke

Proves the forked CDDA gets through character creation and moves
in game over the live IPC socket — the gap left by the Dec 16
main-menu-only smoke.

- `smoke_chargen.py` — PTY driver: fresh userdir, Play Now
  (Default Scenario) via screen-marker assertions, pumps the PTY
  while the IPC client asserts. Play Now with no existing worlds
  skips the world-name prompt entirely
  (`pick_world(show_prompt=false)` -> `make_new_world(false)`);
  chargen type NOW is non-interactive.
- `crates/proto/src/bin/smoke_client.rs` — IPC client: connects
  before chargen, Hello/HelloAck, heartbeat Ping/Pong (fork drops
  a silent handshaken peer after 3 s), asserts TileDefs then a
  Snapshot with the avatar entity, sends movement keys as IPC
  `Input` events (the real frontend path, not PTY keys), and
  asserts 1-tile avatar steps across Delta/Snapshot. Map-shift
  epoch resyncs (bubble-coordinate rebase) are logged as RESYNC,
  not counted as moves.

## Run

```sh
cargo build -p proto --bin smoke_client
pip install pyte   # screen scraping; driver falls back to raw search
python3 tools/real-cdda-smoke/smoke_chargen.py \
  --tree ~/workspace/cdda-real-0.I-1 \
  --client target/debug/smoke_client \
  --workdir ~/workspace/real-cdda-smoke/run --seed 12345
```

`--binary` overrides the cataclysm binary (cwd stays the tree so
`data/` resolves) — used to test a relinked binary without
mutating the applied tree. Exit 0 = PASS. Artifacts in workdir:
`client.log` (message sequence + moves), `screens.log` (PTY
screen dumps), `userdir/` (isolated saves/config). Runtime on
this VM: ~25-36 s end to end (Debug build data load + worldgen
dominates; TileDefs at ~23-35 s).

## History

First run (2026-12-21) reached in-world on screen but TileDefs
never arrived: `Server::flush` dropped the unsent remainder of a
frame on would-block, truncating the ~1.4 MB TileDefs frame.
Fixed with a pending-remainder buffer in `voxel_server`;
regression gate FLUSH1 in `tools/fork-harness` (4 MiB frame,
slow reader, byte-identical; fails on the old code).
