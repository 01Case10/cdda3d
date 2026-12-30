// CDDA Voxel Frontend -- F1 main-menu builder (fork Modern-UI
// publish, plan 2026-12-29 §4.2/§5 F1).
//
// Pure plain-struct builder: no game headers, no FlatBuffers, so
// the fork harness and cata_test [voxel] can drive it directly.
// The game-side half (voxel_ui_main_menu_game.cpp, a main_menu
// member defined in our TU via the H10 anchored declaration)
// extracts MainMenuState from upstream's private main_menu state
// and registers the built payload with the Frontend surface
// registry; this TU owns the payload shape.
//
// Payload conventions mirror sim main_menu_menu_view
// (crates/sim/src/ui.rs) exactly, so the engine main-menu
// template renders it unchanged:
//   menu_id "main-menu", title "Cataclysm: Dark Days Ahead";
//   tabs rem-menu-tab-<i> (Button, selected = current tab,
//   ordinal i, action_keys = the tab's first hotkey codepoint);
//   sub-items rem-menu-item-<i> (Row, selected = sub-cursor,
//   ordinal i, NO action_keys -- a click therefore arrives as
//   menu-action:rem-menu-item-<i> and the fork dispatch
//   translates it to cursor keys + Enter, plan §3 D6=A);
//   MOTD/Credits tabs: no rows, detail.description = the text
//   window (folded lines from sel_line, 24 lines, sim's page),
//   flag "text"; empty text = list_note "(nothing here yet)"
//   (sim's empty shape -- the template shows list_note instead
//   of rows, so list_note is set ONLY when rows are empty);
//   header_line = version line, footer = "Tip of the day: ..."
//   (empty when no tip, sim shape); cursor = tab index.
//
// Named divergences from the sim payload (real game facts the
// sim does not have): Load/World rows are the real worlds with
// real save counts; sub-item labels are the real (translated)
// upstream strings with hotkey markup stripped; a Load tab with
// no worlds is rows-empty + list_note, where the sim always has
// its one scene world. Dispatch activates Load/World/Settings
// rows with Enter (upstream mouse SELECT does); the sim leaves
// Load display-only because its save system is excluded.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

#include "voxel_ui_types.h"

namespace voxel_ipc
{

// Tab indices, mirroring upstream main_menu_opts order (and sim
// TAB_* constants). The builder does not hardcode the tab count:
// state.tabs drives it (EMSCRIPTEN upstream has no Quit tab).
enum MainMenuTab : int {
    MmTabMotd = 0,
    MmTabNewGame = 1,
    MmTabLoad = 2,
    MmTabWorld = 3,
    MmTabTutorial = 4,
    MmTabSettings = 5,
    MmTabHelp = 6,
    MmTabCredits = 7,
    MmTabQuit = 8,
};

struct MainMenuTabState {
    std::string label; // hotkey markup already stripped
    int32_t hotkey = 0; // first hotkey codepoint, 0 = none
};

struct MainMenuState {
    std::vector<MainMenuTabState> tabs;
    int tab = 0; // sel1
    int sub_cursor = 0; // sel2
    int text_scroll = 0; // sel_line (folded-line offset)
    // Sub-items for the current tab, labels markup-stripped.
    // Empty for MOTD/Credits/Tutorial/Help/Quit and for Load
    // with no worlds. World tab includes "Create World" first
    // (upstream display_sub_menu shape).
    std::vector<std::string> sub_items;
    // Folded (78-col, upstream FULL_SCREEN_WIDTH-2) MOTD/credits
    // lines, colour tags stripped. Only the current text tab's
    // lines are read.
    std::vector<std::string> motd_lines;
    std::vector<std::string> credits_lines;
    std::string tip; // vdaytip, may be empty
    std::string version; // header_line, verbatim
};

// Build the MenuView payload for one main-menu state.
UiMenuData main_menu_menu_data( const MainMenuState &state );

// Dispatch translation (plan §3, D6=A key translation): the wire
// key codes that move the sub-cursor from `sub_cursor` to
// `target` in a wrapping list of `sub_count` and confirm with
// Enter. Direction is whichever wrap is shorter, ties go Down
// [AD]. Empty when the click cannot mean anything (no sub-items,
// target out of range) -- the caller drops the menu-action.
// Wire codes mirror voxel_input.h kWireKey* (duplicated as
// literals here so this TU stays include-light; static_asserted
// in the .cpp against voxel_input.h when available... it is
// always available, it is a sibling header).
std::vector<int32_t> main_menu_item_click_keys( int sub_cursor, int target,
        int sub_count );

} // namespace voxel_ipc
