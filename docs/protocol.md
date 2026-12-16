# IPC protocol — versioning and wire rules

Phase 1 deliverable. The schema is `schema/cdda_ipc.fbs`; the Rust
implementation is `crates/proto`; the reference C++ peer for tests is
`tools/stub-server`. Design rationale: plan.md §6.

## Wire format

- Transport: local stream socket (Unix domain socket on Linux; named pipe
  on Windows later). The game is the server, the engine is the client and
  spawns the game with `--frontend=ipc --ipc-path=<path>`.
- One frame = **u32 little-endian length prefix + one FlatBuffers
  `Envelope` payload**. The length prefix is not part of the FlatBuffers
  buffer.
- Max frame payload: **32 MiB** (`MAX_FRAME_LEN` in
  `crates/proto/src/framing.rs`, `kMaxFrame` in the stub). A length prefix
  above the cap is rejected from the prefix alone, before any allocation of
  that size, and the connection is closed.
- Every payload carries the FlatBuffers file identifier `CDDA`. Decoders
  must run the FlatBuffers verifier before any table access, and the Rust
  decoder additionally checks the identifier bytes and rejects an Envelope
  whose union is `NONE` (the stock verifier does neither — found by the
  gate 1.4 bit-flip sweep).
- The UI texture does **not** travel on the socket. It uses shared memory
  with the `UiShmHeader` layout defined in `crates/proto/src/shm.rs`
  (48 bytes, magic `0x43444155`); the socket only carries `UiFrame`
  notifications. The C++ side static_asserts the same layout.

## Versioning rules

- `PROTOCOL_VERSION` is a single integer, currently **1**. It appears in
  `Hello.protocol_version`, `HelloAck.protocol_version`, and
  `TileDefs.protocol_version`, and as a constant in both implementations
  (`proto::PROTOCOL_VERSION`, `house::kProtocolVersion` in the stub; the
  fork will carry its own copy in `src/voxel_ipc/`).
- **Handshake:** versions must match exactly. A mismatch is a clear error
  (`ProtoError::VersionMismatch` in Rust; the stub logs both versions) and
  a clean exit on both sides — never a silent proceed with a guessed dialect.
- **Breaking changes bump `PROTOCOL_VERSION`:** removing or renaming a
  field/table/union member, changing a field's type or id, changing an
  enum's values, changing the framing, the max frame size, or the
  shared-memory header layout.
- **Non-breaking changes do not bump it:** adding a field to a table,
  adding a member to the `Message` union (at the end), adding an enum
  value, adding a new table. Old readers ignore unknown fields by
  FlatBuffers construction (proven by gate test 1.9, which encodes with a
  v2 schema carrying an extra `Hello` field and decodes with the v1
  reader). Senders must therefore treat every field as omittable by peers
  and every enum as open-ended: an unknown enum value must be handled, not
  assumed impossible.
- **Look cursor (additive, 2026-11-30):** the `UiFrame` table ends with
  `look_cursor_active: bool` and `look_cursor_x/y/z: int32` — the
  look-around cursor's absolute tile position. In CDDA the look cursor
  is drawn on the terrain (`game::draw_look_around_cursor`), so the
  engine needs the tile to draw its highlight there. The sim sets
  `active` only while the UI is in the LookAround state (coords are
  meaningless otherwise); the engine draws a translucent highlight box
  + edge outline around that tile column while active and clears it on
  the first inactive frame. Appended at the end of the table, so old
  readers ignore the fields (proven by
  `crates/proto/tests/look_cursor_gate.rs` against the frozen v1
  schema bindings); no version bump.
- **Absent vs empty:** for optional result/string fields (`open_result`,
  `looks_like`, ...), "none" is sent as an *absent* field, not an empty
  string. The C++ object API packs `""` as absent, so the two are
  indistinguishable on the wire for C++ peers; receivers must treat absent
  and empty identically.
- **Sync:** state syncs by monotonic `seq` + `epoch`, never by game turn.
  `epoch` increments on every fresh `Snapshot`. The `seq` counter spans
  **every** stream carrier — Snapshot, Delta, LightUpdate,
  EnvironmentUpdate and Effects each consume exactly one seq, in flush
  order — so a receiver must observe the seq of every carrier, not just
  Deltas (a receiver that skipped the seq of a smash turn's `Effects`
  companion read the next Delta as gapped and wedged; 2026-11-25). A
  delta with a skipped `seq` means the receiver requests a fresh
  snapshot with the additive `ResyncRequest` message (appended last in
  the `Message` union; old servers ignore it and the receiver stays
  wedged, the pre-2026-11-25 behaviour); the server answers with a
  fresh `Snapshot` at the same `epoch` and the next `seq`, which also
  becomes its new diff baseline. A duplicate `seq` is discarded
  (applied zero times); a delta from an old `epoch` is discarded. The
  reference implementation is `SeqTracker` in
  `crates/proto/src/sync.rs` (gate test 1.14; the live round trip is
  `crates/engine/tests/wire_smash_gate.rs`).
- **Crafting requirements verdict (additive, 2026-12-08):**
  `CraftRequirementsView` is appended last in the `Message`
  union; no version bump. While the Crafting menu is open the
  sim sends it immediately before its `UiFrame` — met/not for
  the cursor recipe plus the missing entries (kind
  skill/material/tool/light, label, have, need, display text)
  and whether the Modern requirements menu is open. The sim
  evaluates; the wire carries the verdict, so a peer with no
  sim state renders the Craft button state and the
  requirements menu from the payload alone. A `UiFrame` with
  no preceding verdict means no crafting menu. Old readers
  ignore the unknown member and render the grid as before.
- **Video options (additive, 2026-12-14):** `VideoState`
  (engine → game) and `VideoSettingsRequest` (game → engine)
  are appended last in the `Message` union, in that order; no
  version bump. The engine owns the window/monitor/settings
  and echoes the authoritative state (mode, current
  resolution, the monitor's selectable resolutions ≥800×600
  with highest refresh per size, native resolution) right
  after the handshake and whenever it changes; the game
  holds that copy for its Options rows and never displays an
  unconfirmed value. A pick sends `VideoSettingsRequest`
  (both fields always); the engine validates against the
  real monitor, applies, persists, and echoes the corrected
  `VideoState` — a clamped/rejected pick visibly corrects
  itself in the echo. Sizes are physical pixels. Old readers
  ignore both members; a game that never receives
  `VideoState` shows the video rows disabled ("not available
  in this session"). `MenuRow.enabled` (additive, default
  true, slice 3) carries that disabled state explicitly —
  both video rows before the first echo, the resolution row
  in Borderless — so the document renders it without parsing
  display text. Keep/revert confirm (slice 4, D7=A, additive):
  an exclusive-fullscreen change applies at once but is not
  persisted until kept — `VideoState.pending_confirm` +
  `confirm_remaining_ms` (appended fields, defaults false/0)
  carry the 15 s countdown in the echo (re-echoed each whole
  second), and `VideoSettingsRequest.kind` (appended,
  `VideoRequestKind`: `Pick` default = the slice-2 meaning,
  `Keep`, `Revert`) answers it. Timeout, `Revert`, a
  superseding pick, or the session going away restores the
  previous settings and file; a reverted mode is never
  persisted, so a crash during the confirm reopens in the
  old mode. Windowed/Borderless changes never confirm.
  Ambient occlusion (AO-modes lane, additive) and
  anti-aliasing (TAA lane, 2026-12-16, additive) ride the
  same pair: `ao: AoMode` / `aa: AaMode` appended last in
  both tables, default `Unspecified` — a sender predating
  a field cannot reset it (the engine keeps its current
  value), and a state predating it displays the pre-lane
  behaviour (Ray-traced AO, AA Off). Both apply live and
  persist at once, including during a pending
  exclusive-fullscreen confirm; neither confirms. No
  version bump.
- **Heartbeat:** either side may `Ping` at any time; the peer answers
  `Pong` with the same nonce. Expected cadence is 1 s; a peer that sends
  nothing for 3 s is considered dead and the other side shuts down
  (`HeartbeatTracker`, gate test 1.10).
- **Shutdown:** either side may send `Shutdown`; the receiver exits
  cleanly (target: within 2 s, gate test 1.11). A dropped connection is
  treated the same as a `Shutdown` with no reason.

## Regenerating code

- Rust: `crates/proto/build.rs` runs flatc 24.3.25 at build time
  (`$FLATC`, else the project copy at `~/workspace/tools/flatbuffers/flatc`,
  else `/tmp/flatc`, else `$PATH`) on `schema/cdda_ipc.fbs` with
  `--rust --gen-object-api`. Nothing generated is checked in on the Rust
  side.
- C++: the generated header **is** checked in at
  `tools/stub-server/cdda_ipc_generated.h` (and the fork will do the same),
  produced with `flatc --cpp --gen-object-api`. CI regenerates it and
  fails on diff, so schema changes must regenerate and check it in.
- Golden files live in `crates/proto/tests/golden/` (written by the C++
  tool: `tools/stub-server/cpp-roundtrip write <dir>`). Regenerate them
  after any intentional schema or sample-house change; CI's cross-language
  tests regenerate and compare live, so stale goldens fail loudly.
