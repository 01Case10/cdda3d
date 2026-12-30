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

## Main-menu smoke (F1)

`smoke_main_menu.py` + `smoke_client --main-menu`: no PTY keys.
Client advertises ui-publish, requests Modern, asserts
MenuView(main-menu) + UiFrame(UiInput) before TileDefs, MOTD
detail republish via tab hotkey, then a menu-action Play Now
click drives upstream into TileDefs/Snapshot/movement. Fresh
userdir required.

```sh
cargo build -p proto --bin smoke_client
python3 tools/real-cdda-smoke/smoke_main_menu.py \
  --tree ~/workspace/cdda-f1-applied \
  --binary ~/workspace/cdda-f1-applied/build-f1/cataclysm \
  --client target/debug/smoke_client \
  --workdir ~/workspace/real-cdda-smoke/f1-run
```

## History

First run (2026-12-21) reached in-world on screen but TileDefs
never arrived: `Server::flush` dropped the unsent remainder of a
frame on would-block, truncating the ~1.4 MB TileDefs frame.
Fixed with a pending-remainder buffer in `voxel_server`;
regression gate FLUSH1 in `tools/fork-harness` (4 MiB frame,
slow reader, byte-identical; fails on the old code).

## Worldgen/prompt smoke (F2)

`smoke_worldgen.py` + `smoke_client --worldgen`: no PTY keys.
Fresh userdir. Asserts the F2 publish sequence: 0-world
auto-create worldgen (no pick-world), text-input name entry
(Ctrl-U clear, per-keystroke buffer republish), slider
stepper click, finish `query_yn` prompt (cursor No) clicked
Yes into chargen (grid-only UiFrame), Esc quit prompt, the
1-world silent path (chargen grid with no pick-world/worldgen
publish between), World-tab Create World for a second world,
then pick-world with exactly the two worlds and no create
entry, Beta click into chargen. Driver also asserts the
upstream `save/F2Alpha` and `save/F2Beta` world folders.

```sh
cargo build -p proto --bin smoke_client
python3 tools/real-cdda-smoke/smoke_worldgen.py \
  --tree ~/workspace/cdda-f1-applied \
  --binary ~/workspace/cdda-f1-applied/build-f1/cataclysm \
  --client target/debug/smoke_client \
  --workdir ~/workspace/real-cdda-smoke/f2-run
```

## Chargen smoke (F3)

`smoke_chargen_modern.py` + `smoke_client --chargen`: no PTY
keys. Fresh userdir. Reuses the F2 main-menu/worldgen path
(world `F3Alpha`), then drives chargen Points/Scenario
(filter text entry + row choose)/Profession/Background/Stats
stepper/Traits toggle (variant picker/popup if upstream opens
one)/Skills stepper/Review (name `F3Hero` entry, gender
picker), Begin confirmation prompt (never skipped), optional
MA-style picker, then TileDefs/Snapshot/movement in-world.
Driver also asserts `save/F3Alpha` with an `F3Hero` save and
reports the "Last Character" template files.

```sh
cargo build -p proto --bin smoke_client
python3 tools/real-cdda-smoke/smoke_chargen_modern.py \
  --tree ~/workspace/cdda-f1-applied \
  --binary ~/workspace/cdda-f1-applied/build-f1/cataclysm \
  --client target/debug/smoke_client \
  --workdir ~/workspace/real-cdda-smoke/f3-run
```
