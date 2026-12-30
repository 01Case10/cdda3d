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
// passes its depth; 0 = unknown). It feeds menu_active via
// menu_active_from_depth() (voxel_ui_types.h): gameplay is
// depth 1 by construction, every menu/pre-world surface stacks
// to >= 2; direction prompts and the wait popup are the named
// UiInput exceptions.
//
// Returns false when capture is unavailable (TILES/SDL build: no
// ncurses newscr to read -- the voxel frontend's PC build is
// curses; a tiles-build capture is F1+ remainder) or the screen
// has no size yet. Callers must only call this when UI publish is
// enabled: capture is per-cell mvwin_wch over the whole terminal.
bool capture_ui_grid( UiGridFrame &out, int adaptor_stack_depth );

} // namespace voxel_ipc
