// CDDA Voxel Frontend -- F2 world + prompt builders (fork
// Modern-UI publish, plan 2026-12-29 §4.2/§5 F2).
//
// Pure plain-struct builders: no game headers, no FlatBuffers,
// so the fork harness and cata_test [voxel] can drive them
// directly. The game-side halves (voxel_ui_world_game.cpp,
// voxel_ui_prompt_game.cpp) extract plain state from upstream
// locals/privates via the H11-H13 anchored member declarations
// and register the built payloads with the Frontend surface
// registry; this TU owns the payload shapes and the click ->
// key translations (plan §3, D6=A: upstream loop stays sole
// state owner, confirmations are never skipped).
//
// Worldgen payload conventions mirror sim worldgen_menu_view
// (crates/sim/src/ui.rs) so the engine worldgen template
// renders it unchanged: menu_id "worldgen", title
// "World options", tabs wg-tab-<slug> (World/Cities/Monsters/
// Items/Mods), rows wg-name / wg-slider-<i> /
// wg-action-finish|reset|randomize, detail per cursor row,
// shared detail buttons wg-create / wg-reset / wg-randomize /
// wg-advanced / wg-mods / wg-abort, flags state:basic +
// tab:world, footer = sim basic footer. Named divergences
// from the sim payload (real upstream basic screen facts):
//   - no wg-seed row: upstream show_worldgen_basic has no
//     seed row (seed is an advanced option); a seed row would
//     break the sel_opt cursor mapping. Header therefore
//     carries no seed either.
//   - labels/descriptions are the real translated upstream
//     strings; slider count is data-driven (3 on 0.I-1).
//   - advanced (Cities/Monsters/Items) and Mods tabs fall
//     back to the Classic grid [AD, plan D8=A]: clicking
//     those tabs sends the upstream 's'/'m' keys, which open
//     the real advanced/mod screens over the grid fallback;
//     returning re-seats this payload. Search likewise opens
//     advanced ('s') instead of sim's in-document filter.
//   - cursor range replicates upstream exactly: Up/Down
//     wrap over name+sliders+Finish only
//     (navigate_ui_list size = sliders+2); Reset/Randomize
//     are reached by Left/Right from Finish. The click
//     translation below encodes that quirk; a naive
//     wrap-over-all-rows translation would confirm the
//     wrong row.
//
// pick_world is NOT a uilist on 0.I-1 (bespoke curses list,
// worldfactory.cpp pick_world) and neither is
// show_worldgen_basic, so the plan's "uilist choke point
// pulled forward" does not apply to either -- bespoke
// builders + H11 extraction, F4 still owns generic uilist.
// pick-world payload: menu_id "pick-world" [AD fork-only
// surface, engine template reuses the M8 list components],
// rows wg-pick-row-<global index> windowed to the upstream
// page (page tabs wg-pick-page-<i> when >1 page), NO
// create-new entry at >=2 worlds (upstream semantics
// replicated exactly: creation is the World main-menu tab;
// 1 world is silent upstream and never registers; 0 worlds
// auto-creates via worldgen basic).
//
// Prompt payload (query_popup/query_yn generic, H12):
// menu_id "prompt" [AD fork-only], detail.title = message,
// rows prompt-opt-<i> (no action_keys: a click arrives as
// menu-action and dispatch translates to Left/Right cursor
// moves + Enter -- the upstream mouse/CONFIRM path, which
// deliberately bypasses the option hotkey filter exactly as
// an upstream mouse click does; FORCE_CAPITAL_YN therefore
// cannot strand a click, and no confirmation is skipped:
// the click IS the explicit choice). allow_cancel adds a
// prompt-cancel detail button (Esc) [AD: upstream does not
// list it; discoverability]. Any-key popups (options empty)
// get one prompt-continue button (Space).
//
// Text-input payload (string popups both impls + number
// popup, H13): menu_id "text-input" [AD fork-only],
// edit_prompt/edit_text carry title + live buffer
// (republished per keystroke via the redraw tail), detail
// description + Confirm (Enter) / Cancel (Esc) buttons,
// flags editing (+ numeric for only-digits/number popups).
// Generic surface replaces the whole screen where sim
// overlays a modal on the underlying document [AD
// divergence, named]: the fork choke points do not know
// the underlying surface's payload.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

#include "voxel_ui_types.h"

namespace voxel_ipc
{

// Dispatch state the Frontend registry keeps beside a
// registered payload: everything click -> key translation
// needs at click time (re-derived per registration, which
// happens every redraw, so it is never publish-time stale).
struct UiDispatchState {
    int cursor = 0; // surface cursor (sel_opt / sel / option)
    int count = 0; // selectable count (rows / options)
    int page = 0; // pick-world page index
    int pages = 1; // pick-world page count
    int page_size = 0; // pick-world rows per page
    int sliders = 0; // worldgen slider count
    // F3 chargen / picker (voxel_ui_chargen.h documents the
    // per-tab aux shapes).
    int tab = -1; // chargen classic-tab 0..7
    int aux_cursor = 0; // skills upstream cur_pos
    int total = 0; // skills list length incl. headers
    std::vector<int> aux;
    std::vector<char> enabled; // picker per-entry enabled
};

// --- pick_world ------------------------------------------------

struct PickWorldEntry {
    std::string name;
    int saves = 0;
};

struct PickWorldState {
    std::vector<PickWorldEntry> worlds; // eligible, upstream order
    int cursor = 0; // global index
    int page = 0;
    int page_size = 20; // upstream iContentHeight; <=0 -> 20
};

UiMenuData pick_world_menu_data( const PickWorldState &state );

// Click translation: target is a global world index. Same
// page: wrap-shortest Up/Down within the page + Enter.
// Other page: Tab repeats (NEXT_TAB wraps and resets the
// page cursor to 0 upstream) then Down to the row + Enter.
// Empty when target is out of range.
std::vector<int32_t> pick_world_click_keys( const UiDispatchState &st,
        int target );
// Page-tab click: Tab repeats to the target page (cursor
// resets to the page's first row upstream). Empty when the
// page is already current or out of range.
std::vector<int32_t> pick_world_page_keys( const UiDispatchState &st,
        int target_page );

// --- worldgen basic --------------------------------------------

struct WorldgenSliderState {
    std::string name;
    std::string level_name;
    std::string level_desc;
    std::vector<std::string> level_names; // detail Range line
    int level = 0;
    int levels = 1;
};

struct WorldgenState {
    std::string world_name;
    bool noname = false; // upstream empty-name warning state
    bool custom_opts = false; // advanced options changed
    int cursor = 0; // sel_opt: 0 name, 1..n sliders, n+1..n+3 actions
    std::vector<WorldgenSliderState> sliders;
    int option_count = -1; // advanced options count (search matches)
};

UiMenuData worldgen_menu_data( const WorldgenState &state );

// Total selectable rows: name + sliders + Finish/Reset/Randomize.
inline int worldgen_row_count( int sliders ) { return sliders + 4; }

// Click translation for a row target (select only when
// `activate` is false -- slider rows; +Enter otherwise),
// replicating the upstream cursor quirk documented above.
std::vector<int32_t> worldgen_row_click_keys( const UiDispatchState &st,
        int target, bool activate );
// Inline stepper click (engine wg-slider-<i>-minus/plus):
// move to the slider row, then Left/Right. When custom_opts
// upstream first asks query_yn before adjusting -- the
// Left/Right key raises that prompt, which publishes as a
// prompt surface; nothing is auto-confirmed.
std::vector<int32_t> worldgen_slider_stepper_keys(
    const UiDispatchState &st, int slider, int dir );

// --- query_popup / query_yn ------------------------------------

struct PromptState {
    std::string category; // input context category
    std::string message; // colour tags stripped game-side
    std::vector<std::string> options; // display labels, upstream order
    int cursor = 0; // keyboard_selected_option
    bool allow_cancel = false;
    bool allow_anykey = false;
};

UiMenuData prompt_menu_data( const PromptState &state );

// Option click: wrap-shortest Left/Right + Enter (upstream
// query_popup cursor keys wrap). Empty when out of range or
// there are no options.
std::vector<int32_t> prompt_option_click_keys(
    const UiDispatchState &st, int target );

// --- string / number input -------------------------------------

struct TextInputState {
    std::string title; // edit_prompt
    std::string text; // live buffer
    std::string description; // may be empty
    bool numeric = false; // only-digits / number popup
};

UiMenuData text_input_menu_data( const TextInputState &state );

} // namespace voxel_ipc
