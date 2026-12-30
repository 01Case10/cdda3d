// CDDA Voxel Frontend -- F3 chargen builder (fork Modern-UI
// publish, plan 2026-12-29 §4/§5 F3).
//
// Pure plain-struct builder: no game headers, no FlatBuffers,
// so the fork harness and cata_test [voxel] can drive it
// directly. The game-side half (voxel_ui_chargen_game.cpp)
// extracts plain state from the live avatar / scenario /
// defs via the H14 anchored declarations (avatar member +
// point-pool accessor in newcharacter.cpp) and registers the
// built payload with the Frontend surface registry; this TU
// owns the payload shape and the click -> key translations
// (plan §3, D6=A: upstream loop stays sole state owner,
// scenario reset-wipe / validation / confirmations come
// free because clicks literally press the keys).
//
// Payload conventions mirror sim chargen_menu_view
// (crates/sim/src/ui.rs) so the engine chargen template
// renders it unchanged: menu_id "chargen", title
// "New character", 6 step tabs cg-step-<slug> over the 8
// upstream tabs (POINTS/SCENARIO/PROFESSION/BACKGROUND/
// STATS/TRAITS/SKILLS/DESCRIPTION = classic-tab 0..7),
// subtabs cg-sub-*, points header_line, rows cg-row-<idx>
// windowed 18, trait section headings cg-heading-<section>,
// detail + applicable-verb buttons, flags step:<slug> +
// classic-tab:<n>, search_text/match_count on list tabs.
// Named divergences from the sim payload (real upstream
// facts, no key path exists -- direct mutation rejected,
// plan D6=A):
//   - cg-reset ("Reset step") is published disabled: upstream
//     chargen has no reset-step key on any tab.
//   - cg-randomize is disabled on Stats/Skills (sim M8
//     seeded randomize has no Classic key) and on Scenario
//     (upstream set_scenario never registers RANDOMIZE, so
//     '*' is dead there); enabled where '*' is a real
//     upstream action (Profession/Background/Traits/
//     Description) and on Points (pool cycle = cursor move
//     + CONFIRM, computed at click time).
//   - trait headings never collapse (collapse is sim-only
//     view state; upstream has no such state to drive).
//   - labels/descriptions/points line are the real
//     translated upstream strings; points_line is upstream
//     pools_to_string via the H14 accessor, colour tags
//     stripped game-side (sim points_line is the same
//     formula, so FREEFORM reads "Survivor" on both).
//   - Scenario tab gains the calendar buttons upstream
//     registers there (#/&/~) and Review gains cg-city when
//     SELECT_STARTING_CITY is on [AD: applicable verbs,
//     D10]; sim shows neither.
//   - TRANSFER pool (template transfer) publishes the same
//     shape; upstream forces the Description tab and most
//     edits are inert there -- named remainder, not a
//     separate surface.
//
// Sub-pickers (trait variants, gender/outfit/blood/start
// location/city, MA style): F4 generic uilist is not built,
// so F3 registers a scoped "chargen-picker" surface from
// the uilist::query loop (H14) ONLY while a chargen surface
// is registered -- every other uilist in the game stays
// grid fallback until F4. Rows cg-pick-row-<i> over the
// filtered entries, click = Up/Down repeats (skipping
// disabled exactly as uilist scrollby does) + Enter.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

#include "voxel_ui_types.h"
#include "voxel_ui_world.h" // UiDispatchState

namespace voxel_ipc
{

// Mirror of upstream pool_type (player_difficulty.h).
enum ChargenPool : int {
    CgPoolFreeform = 0,
    CgPoolOne = 1,
    CgPoolMulti = 2,
    CgPoolTransfer = 3,
};

// One display row of the current tab, preformatted game-side
// from real defs (label/detail/checked/columns follow the
// sim row conventions per tab). section is traits-only:
// 0 positive, 1 negative, 2 neutral (upstream page index);
// -1 elsewhere.
struct ChargenEntry {
    std::string label;
    std::string detail;
    std::string checked;
    std::vector<std::string> columns;
    int count = 0;
    bool enabled = true;
    int section = -1;
};

struct ChargenState {
    int tab = 1; // classic-tab 0..7
    int pool = CgPoolFreeform;
    // Points facts from the H14 accessor (never recomputed
    // fork-side): pools_to_string stripped + pool arithmetic.
    std::string points_line;
    int pure_stat = 0, pure_trait = 0, pure_skill = 0;
    int left_stat = 0, left_trait = 0, left_skill = 0;
    int total_left = 0;
    bool unspent = false;
    // Header identity (sim: "<points> · <name> / <prof>").
    std::string name;
    std::string prof_name;
    std::string filter; // list tabs; search_text
    int cursor = 0; // display index into entries
    std::vector<ChargenEntry> entries; // full display list
    // Detail pane for the cursor row, extracted game-side.
    std::string detail_title;
    std::string detail_description;
    std::vector<UiLineData> detail_stats;
    std::vector<UiGroupData> detail_groups;
    std::vector<std::string> notes;
    // Tab-specific button context.
    bool allow_reroll = false; // Review (RANDOM type only)
    bool select_city = false; // Review cg-city button
    int stat_value = 0; // Stats cursor value (button enable)
    int stat_max = 20;
    int skill_allocated = 0; // Skills cursor allocation
    // Review verdict: upstream overspend popup text, or
    // empty when the build may finish.
    std::string overspend;
};

UiMenuData chargen_menu_data( const ChargenState &state );

// --- dispatch (click -> keys, computed at click time) -----

// One synthetic key: wire code (voxel_input.h kWireKey* or
// printable scalar) + schema modifier bits (PREV_TAB is
// Shift+Tab). Frontend queues these verbatim.
struct ChargenKey {
    int32_t code = 0;
    uint32_t modifiers = 0;
};

// Tab jump between classic tabs. NEVER emits NEXT_TAB from
// Description (7): upstream set_description treats NEXT_TAB
// as completion (confirmations + template save), so jumps
// out of Review are PREV_TAB repeats, and no jump wraps
// through 7 with NEXT_TAB. Direct direction only, <=7 keys.
std::vector<ChargenKey> chargen_tab_jump_keys( int from, int to );

// Row click. List/Points/Review rows select + Enter (the
// Classic CONFIRM path); Stats/Skills rows select only
// (steppers adjust), mirroring sim cg_click_row. Traits
// rows additionally switch page with Left/Right (upstream
// next_avail_page cycle over non-empty pages). Skills rows
// move in upstream cur_pos space, skipping category
// headers exactly as navigate+skip_skill_headers does.
// Dispatch state: tab, cursor (display index), count
// (entries), aux (traits: {page,size0,size1,size2,line0,line1,line2}
// -- per-page remembered cursor lines;
// skills: cur_pos per skill), aux_cursor (skills cur_pos),
// total (skills list length incl. headers).
std::vector<ChargenKey> chargen_row_click_keys(
    const UiDispatchState &st, int target );

// Inline stepper click (cg-stat-<i>-minus/plus,
// cg-skill-<i>-minus/plus): move to the row, then
// Left/Right (upstream stat/skill adjust keys).
std::vector<ChargenKey> chargen_stepper_keys(
    const UiDispatchState &st, int index, int dir );

// Non-row cg-* ids: cg-step-<slug>, cg-sub-<slug>,
// cg-search ('f' FILTER entry on list tabs), cg-name-edit
// (Review: move to Name selector + Enter), cg-randomize
// (Points pool cycle; '*' where upstream registers it;
// empty where disabled), cg-stat-minus/plus and
// cg-skill-minus/plus (detail steppers, Left/Right).
// Anything else (cg-heading-*, cg-reset, unknown) is empty
// and drops in the Frontend.
std::vector<ChargenKey> chargen_action_keys(
    const UiDispatchState &st, const std::string &id );

// --- chargen sub-picker (scoped uilist surface) -----------

struct PickerEntry {
    std::string label;
    std::string detail; // second column (ctxt), may be empty
    std::string description; // desc, may be empty
    bool enabled = true;
};

struct PickerState {
    std::string title; // uilist title, may be empty
    std::string text; // uilist text (header_line)
    std::string filter;
    int cursor = 0; // filtered index (fselected)
    std::vector<PickerEntry> entries; // filtered, upstream order
    bool allow_cancel = true;
};

UiMenuData chargen_picker_menu_data( const PickerState &state );

// Picker row click: Up/Down repeats skipping disabled
// entries (uilist scrollby semantics; wrap-shortest),
// + Enter. Empty when target is disabled/out of range.
// Dispatch state: cursor, count, enabled[] per entry.
std::vector<ChargenKey> chargen_picker_row_click_keys(
    const UiDispatchState &st, int target );

} // namespace voxel_ipc
