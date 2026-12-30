// CDDA Voxel Frontend -- F0 grid capture, game side.
//
// Game headers allowed, FlatBuffers forbidden (A1 split): this TU
// reads the composited curses screen into plain UiGridFrame cells
// for the module-side rasteriser/serializer. Included only by
// voxel_hooks_game.cpp; game TUs proper see voxel_hooks.h only.
#pragma once

#include "voxel_ui_types.h"

namespace voxel_ipc
{

// Capture the composited terminal grid from newscr (ncurses'
// virtual screen, staged by wnoutrefresh -- exactly the state at
// the H9 hook tail, after imclient->end_frame()).
//
// adaptor_stack_depth is ui_stack.size() at the hook site (the
// stack itself is file-static in ui_manager.cpp, so the hook
// passes its depth; 0 = unknown). It feeds the menu_active
// heuristic [AD]: depth > 1 means a surface is stacked over the
// background pane. Gameplay also stacks adaptors (main UI), so
// this can read UiInput during gameplay until F1's surface
// registry replaces it -- named remainder, F0 acceptance is the
// main menu where depth > 1 is unambiguously a menu.
//
// Returns false when capture is unavailable (TILES/SDL build: no
// ncurses newscr to read -- the voxel frontend's PC build is
// curses; a tiles-build capture is F1+ remainder) or the screen
// has no size yet. Callers must only call this when UI publish is
// enabled: capture is per-cell mvwin_wch over the whole terminal.
bool capture_ui_grid( UiGridFrame &out, int adaptor_stack_depth );

} // namespace voxel_ipc
