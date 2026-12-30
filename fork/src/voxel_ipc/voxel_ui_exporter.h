// CDDA Voxel Frontend -- F0 UI serializer (module TU: FlatBuffers
// 24.3.25 via the generated header, no game headers; SKIP_PRECOMPILE
// via the H2 CMake glob like every voxel_ipc TU).
//
// Plain structs (voxel_ui_types.h) -> wire payloads. Each builder
// returns the framed wire bytes (u32 LE length + Envelope, via
// voxel_server frame_message) ready for BoundedOutbox, so the
// harness can decode them with decode_payload / Rust proto without
// a Frontend. Wire ORDER (HudView -> MenuView -> UiFrame, pairing
// invariant) is the Frontend's job, not this TU's (plan §2.2).
#pragma once

#include <cstdint>
#include <vector>

#include "cdda_ipc_generated.h"
#include "voxel_ui_shm.h" // UiShmFrameInfo
#include "voxel_ui_types.h"

namespace voxel_ipc
{

// Payload conversions (also useful to the harness directly).
cdda::ipc::MenuRowT ui_row_to_wire( const UiMenuRowData &row );
cdda::ipc::MenuLineT ui_line_to_wire( const UiLineData &line );
cdda::ipc::MenuGroupT ui_group_to_wire( const UiGroupData &group );
cdda::ipc::MenuDetailT ui_detail_to_wire( const UiDetailData &detail );
cdda::ipc::MenuViewT ui_menu_to_wire( const UiMenuData &menu );
cdda::ipc::HudViewT ui_hud_to_wire( const UiHudData &hud );

// UiFrame notification for one published shm frame. mode:
// menu_active -> UiInput, else MapInput (F0 heuristic lives in the
// capture; this mapping is the wire rule). Terrain rect stays
// unknown (-1 schema default) and look cursor inactive in F0 --
// F5/F12 fill them.
cdda::ipc::UiFrameT ui_frame_to_wire( const UiShmFrameInfo &info, bool menu_active );

// Framed envelopes, ready for BoundedOutbox::push(frame, false).
std::vector<uint8_t> frame_ui_menu( const UiMenuData &menu );
std::vector<uint8_t> frame_ui_hud( const UiHudData &hud );
std::vector<uint8_t> frame_ui_frame( const UiShmFrameInfo &info, bool menu_active );

// Mode-only UiFrame (fp-review fix 1): menu/map mode with NO grid
// -- width/height/stride/seq all zero, the sentinel the engine
// checks before pairing/shm handling. Sent on mode change even
// when grid publish is off (the default), so FP arrows / WASD /
// hjkl route raw inside real-game menus without flipping the
// ui_publish default on (that flip is F14). No schema change: a
// real grid frame never has zero geometry, and the fork only
// sends this to a peer advertising "ui-mode-v1", so an old engine
// never sees one. It must NOT clear seated MenuView/HudView
// slots engine-side -- it pairs with nothing.
std::vector<uint8_t> frame_ui_mode_only( bool menu_active );

} // namespace voxel_ipc
