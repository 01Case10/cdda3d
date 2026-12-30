// CDDA Voxel Frontend -- lightweight hook declarations.
//
// Adopted into fork/ 2026-12-16 (first written by slice A of the
// real-CDDA integration lane; see tools/fork-apply/README.md A1).
//
// This is the ONLY voxel header game translation units may include:
// it pulls in neither the FlatBuffers-generated IPC header (24.3.25,
// guard-collides with upstream's vendored 1.12.0) nor game headers.
// voxel_ui_types.h (plain structs, F0) is safe on both sides.
// Definitions live in voxel_hooks_frontend.cpp (Frontend side) and
// voxel_hooks_game.cpp (game side).
#pragma once

#include <string>

#include "voxel_ui_types.h"

namespace voxel_ipc
{

class IGameAdapter;
struct QueuedInput; // voxel_input.h

// Defined in voxel_frontend.cpp; redeclared here so game TUs do not
// need voxel_frontend.h.
bool frontend_requested();
void set_frontend_requested( const std::string &ipc_path );
const std::string &frontend_ipc_path();

// H1: construct the RealAdapter over the live map and enable the
// frontend. Empty path = frontend_ipc_path() default.
void enable_frontend( const std::string &ipc_path ); // game glue
void enable_frontend_with_adapter( IGameAdapter &adapter,
                                   const std::string &ipc_path ); // frontend glue

// H5 dirty collection (frontend glue; all no-ops when disabled).
void hook_invalidate_map_cache( int z );
void hook_seen_dirty( int x, int y, int z );
void hook_seen_dirty_z( int z );
void hook_transparency_dirty( int z );
void hook_map_shift();
void hook_creatures_changed();
void hook_vehicles_changed();

// H3/H4 send boundary, frontend side: the game side computes the
// view centre (avatar bubble position) and forwards coordinates, so
// no TU needs both game headers and the generated IPC header.
void hook_send_boundary( int cx, int cy, int cz );

// H6 input hook support (frontend side): poll the peer into the
// input queue and pop queued engine input. hook_frontend_active()
// is frontend_requested() && Frontend::enabled().
bool hook_frontend_active();
bool hook_poll_peer();
bool hook_next_queued_input( QueuedInput &out );

// --- F0 UI publish (H9) ---
// H9 entry point, game side: called at the tail of
// ui_adaptor::redraw_invalidated() after imclient->end_frame()
// (one anchored edit in tools/fork-apply). adaptor_stack_depth is
// ui_stack.size() at the hook site (the stack is file-static in
// ui_manager.cpp). No-op unless UI publish is active -- capture
// never runs while the toggle is off.
void hook_ui_redraw( int adaptor_stack_depth );
// Capture the current grid (newscr retains the last composited
// frame while a menu blocks in handle_input) and publish it.
// Game side; called from the H6 slice and the send-boundary
// wrapper when a forced republish is pending (idle-connect,
// UiStyleRequest, Resize, ResyncRequest).
void hook_ui_publish_current();
// Frontend side: gating + force state + the publish itself.
bool hook_ui_publish_active();
bool hook_ui_force_pending();
bool hook_publish_ui_grid( const UiGridFrame &grid );

} // namespace voxel_ipc
