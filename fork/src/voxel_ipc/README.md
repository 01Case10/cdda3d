# src/voxel_ipc — Phase 3 game-side exporter (fork module)

Layout and mapping into a real CDDA checkout: docs/phase3-fork.md.
Core (voxel_types/adapter/exporter/server/input/frontend) is
game-API-agnostic and is exercised by tools/fork-harness; only
voxel_real_adapter.cpp includes game headers and compiles solely in the
fork build. cdda_ipc_generated.h is checked-in flatc 24.3.25 output for
schema/cdda_ipc.fbs (regenerate on schema change, per docs/protocol.md).

F0 UI publish (2026-12-29, fork Modern-UI plan §2/§5): voxel_ui_types.h
(plain structs, both sides), voxel_ui_capture.{h,cpp} (game side: newscr
grid readback, no FlatBuffers), voxel_ui_exporter.{h,cpp} +
voxel_ui_shm.{h,cpp} (module side: MenuView/HudView/UiFrame serializer,
<socket>.ui-shm double-buffer writer + grid rasteriser; embedded font
voxel_ui_font.h, baked by generate_ui_font.py from the sim's
LiberationMono). Hook H9 (ui_adaptor::redraw_invalidated tail) drives
capture+publish; toggle default OFF (capabilities + UiStyleRequest, or
CDDA_VOXEL_UI_PUBLISH=1).
