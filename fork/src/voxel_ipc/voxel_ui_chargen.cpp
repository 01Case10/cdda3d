// CDDA Voxel Frontend -- F3 chargen builder + dispatch.
// See header for conventions and named sim divergences.
#include "voxel_ui_chargen.h"

#include <algorithm>
#include <set>

#include "voxel_input.h" // kWireKey* / kModShift

namespace voxel_ipc
{
namespace
{

UiMenuRowData button( const std::string &id, const std::string &label,
                      const std::vector<int32_t> &action_keys,
                      bool enabled = true, bool selected = false )
{
    UiMenuRowData r;
    r.id = id;
    r.label = label;
    r.kind = UiRowKind::Button;
    r.action_keys = action_keys;
    r.enabled = enabled;
    r.selected = selected;
    return r;
}

int step_of( int tab )
{
    switch( tab ) {
        case 0:
        case 1: return 0;
        case 2:
        case 3: return 1;
        case 4: return 2;
        case 5: return 3;
        case 6: return 4;
        default: return 5;
    }
}

const char *step_slug( int step )
{
    static const char *slugs[6] = { "scenario", "profession", "stats",
                                    "traits", "skills", "review"
                                  };
    return slugs[std::clamp( step, 0, 5 )];
}

bool list_tab( int tab )
{
    return tab == 1 || tab == 2 || tab == 3 || tab == 5;
}

void append_key( std::vector<ChargenKey> &keys, int32_t code,
                 uint32_t modifiers = 0 )
{
    ChargenKey k;
    k.code = code;
    k.modifiers = modifiers;
    keys.push_back( k );
}

// Wrap-shortest Up/Down moves in a wrapping list, tie Down
// [AD, F1 precedent].
void append_wrap_moves( std::vector<ChargenKey> &keys, int cur,
                        int target, int count )
{
    if( count <= 0 ) { return; }
    cur = ( ( cur % count ) + count ) % count;
    target = ( ( target % count ) + count ) % count;
    const int down = ( target - cur + count ) % count;
    const int up = ( cur - target + count ) % count;
    if( down <= up ) {
        for( int i = 0; i < down; ++i ) { append_key( keys, kWireKeyDown ); }
    } else {
        for( int i = 0; i < up; ++i ) { append_key( keys, kWireKeyUp ); }
    }
}

// Move-only keys to a display row (no Enter), per tab.
std::vector<ChargenKey> move_keys( const UiDispatchState &st, int target )
{
    std::vector<ChargenKey> keys;
    if( target < 0 || target >= st.count ) { return keys; }
    if( st.tab == 5 ) {
        // Traits: aux = {page, size0, size1, size2,
        // line0, line1, line2}; cursor and target are
        // flattened across the three pages. Upstream
        // iCurrentLine is per-page persistent: entering a
        // page lands on its remembered line, not the line
        // you left.
        if( st.aux.size() < 7 ) { return keys; }
        const int page = std::clamp( st.aux[0], 0, 2 );
        int offset[3] = { 0, st.aux[1], st.aux[1] + st.aux[2] };
        int target_page = 0;
        for( int p = 0; p < 3; ++p ) {
            if( target >= offset[p] ) { target_page = p; }
        }
        // Upstream next_avail_page: Left/Right cycle to the
        // next non-empty page. Simulate both directions.
        auto cycle = [&]( int from, int dir ) {
            int p = from;
            for( int i = 0; i < 3; ++i ) {
                p = ( p + dir + 3 ) % 3;
                if( st.aux[1 + p] > 0 ) { return p; }
            }
            return from;
        };
        int right_steps = 0, left_steps = 0;
        for( int p = page; p != target_page && right_steps < 3; ++right_steps ) {
            p = cycle( p, 1 );
        }
        for( int p = page; p != target_page && left_steps < 3; ++left_steps ) {
            p = cycle( p, -1 );
        }
        if( page != target_page ) {
            if( right_steps <= left_steps ) {
                for( int i = 0; i < right_steps; ++i ) {
                    append_key( keys, kWireKeyRight );
                }
            } else {
                for( int i = 0; i < left_steps; ++i ) {
                    append_key( keys, kWireKeyLeft );
                }
            }
        }
        const int start_line = target_page == page
                               ? st.cursor - offset[page]
                               : st.aux[4 + target_page];
        const int target_line = target - offset[target_page];
        append_wrap_moves( keys, start_line, target_line,
                           st.aux[1 + target_page] );
        return keys;
    }
    if( st.tab == 6 ) {
        // Skills: aux[i] = upstream cur_pos of skill i,
        // aux_cursor = current cur_pos, total = list length
        // incl. headers. Down = cur_pos+1 wrap then skip
        // headers forward; Up symmetric. Simulate both.
        if( static_cast<int>( st.aux.size() ) < st.count ||
            st.total <= 0 ) {
            return keys;
        }
        const std::set<int> skill_pos( st.aux.begin(),
                                       st.aux.begin() + st.count );
        const int want = st.aux[static_cast<size_t>( target )];
        auto steps = [&]( int dir ) {
            int pos = st.aux_cursor;
            for( int n = 0; n <= st.count; ++n ) {
                if( pos == want ) { return n; }
                do {
                    pos = ( pos + dir + st.total ) % st.total;
                } while( skill_pos.count( pos ) == 0 );
            }
            return st.count + 1;
        };
        const int down = steps( 1 );
        const int up = steps( -1 );
        if( down <= up ) {
            for( int i = 0; i < down; ++i ) {
                append_key( keys, kWireKeyDown );
            }
        } else {
            for( int i = 0; i < up; ++i ) { append_key( keys, kWireKeyUp ); }
        }
        return keys;
    }
    append_wrap_moves( keys, st.cursor, target, st.count );
    return keys;
}

} // namespace

UiMenuData chargen_menu_data( const ChargenState &state )
{
    UiMenuData out;
    out.menu_id = "chargen";
    out.title = "New character";
    const int tab = std::clamp( state.tab, 0, 7 );
    const int step = step_of( tab );
    const int count = static_cast<int>( state.entries.size() );
    const int cursor = count > 0 ? std::clamp( state.cursor, 0, count - 1 ) : 0;
    out.cursor = cursor;
    out.header_line = state.points_line + " · " +
                      ( state.name.empty() ? "(unnamed)" : state.name ) +
                      " / " + state.prof_name;
    out.search_text = list_tab( tab ) ? state.filter : "";
    out.match_count = ( tab == 4 || tab == 7 ) ? -1 : count;
    out.flags = { std::string( "step:" ) + step_slug( step ),
                  "classic-tab:" + std::to_string( tab )
                };
    out.footer = tab == 0 ? "Tab next step   Enter choose pool   Esc quit"
                 : tab == 4 ? "Tab/click step   arrows adjust   Enter next   Esc quit"
                 : tab == 6 ? "Tab/click step   Left/Right allocate   Esc quit"
                 : tab == 7 ? "Enter edit   @ gender   $ outfit   ! template   n name   Tab Begin   Esc quit"
                 : "Tab/click step   Enter choose   f filter   r reset filter   s sort   * random   Esc quit";

    static const char *step_labels[6] = { "1 Scenario", "2 Profession",
                                          "3 Stats", "4 Traits",
                                          "5 Skills", "6 Review"
                                        };
    for( int i = 0; i < 6; ++i ) {
        UiMenuRowData t = button( std::string( "cg-step-" ) + step_slug( i ),
                                  step_labels[i], {}, true, i == step );
        t.ordinal = i;
        out.tabs.push_back( t );
    }
    if( step == 0 ) {
        UiMenuRowData a = button( "cg-sub-scenario", "Scenario", {},
                                  true, tab == 1 );
        a.ordinal = 1;
        UiMenuRowData b = button( "cg-sub-points", "Points (pool)", {},
                                  true, tab == 0 );
        b.ordinal = 0;
        out.subtabs = { a, b };
    } else if( step == 1 ) {
        UiMenuRowData a = button( "cg-sub-profession", "Profession", {},
                                  true, tab == 2 );
        a.ordinal = 2;
        UiMenuRowData b = button( "cg-sub-background", "Background", {},
                                  true, tab == 3 );
        b.ordinal = 3;
        out.subtabs = { a, b };
    }

    if( count == 0 && list_tab( tab ) ) {
        out.list_note = "No matches for this search.";
    }
    // Rows, windowed 18 around the cursor (sim pagination);
    // traits get section headings as runs (never collapsed).
    std::vector<UiMenuRowData> full;
    int cursor_pos = 0;
    int last_section = -2;
    static const char *section_names[3] = { "Positive", "Negative",
                                            "Neutral"
                                          };
    static const char *section_slugs[3] = { "positive", "negative",
                                            "neutral"
                                          };
    for( int i = 0; i < count; ++i ) {
        const ChargenEntry &e = state.entries[static_cast<size_t>( i )];
        if( tab == 5 && e.section >= 0 && e.section != last_section ) {
            last_section = e.section;
            int section_count = 0;
            for( const ChargenEntry &o : state.entries ) {
                if( o.section == e.section ) { ++section_count; }
            }
            UiMenuRowData h;
            h.id = std::string( "cg-heading-" ) +
                   section_slugs[std::clamp( e.section, 0, 2 )];
            h.label = std::string( section_names[std::clamp( e.section, 0, 2 )] ) +
                      " traits";
            h.kind = UiRowKind::Heading;
            h.collapsed = false;
            h.count = section_count;
            h.ordinal = -1;
            full.push_back( h );
        }
        if( i == cursor ) { cursor_pos = static_cast<int>( full.size() ); }
        UiMenuRowData r;
        r.id = "cg-row-" + std::to_string( i );
        r.label = e.label;
        r.detail = e.detail;
        r.kind = UiRowKind::Row;
        r.selected = i == cursor;
        r.checked_text = e.checked;
        r.columns = e.columns;
        r.count = e.count;
        r.enabled = e.enabled;
        r.ordinal = i;
        full.push_back( r );
    }
    const int page = 18;
    const int top = cursor_pos >= page ? cursor_pos + 1 - page : 0;
    const int end = std::min( static_cast<int>( full.size() ), top + page );
    for( int i = top; i < end; ++i ) {
        out.rows.push_back( full[static_cast<size_t>( i )] );
    }

    out.has_detail = true;
    out.detail.title = state.detail_title;
    out.detail.description = state.detail_description;
    out.detail.stats = state.detail_stats;
    out.detail.groups = state.detail_groups;
    out.detail.notes = state.notes;
    if( tab == 7 ) {
        // Review verdict from the H14 pool facts (upstream
        // NEXT_TAB validation order: overspend, then unspent
        // discard, then name/finish confirmations -- the
        // confirmations themselves publish as prompts and
        // are never skipped).
        if( !state.overspend.empty() ) {
            out.detail.verdict = "Invalid build: " + state.overspend;
            out.detail.verdict_ok = false;
        } else if( state.unspent && state.pool != CgPoolFreeform ) {
            out.detail.verdict =
                "Valid build. Remaining points will be discarded.";
            out.detail.verdict_ok = true;
        } else {
            out.detail.verdict = "Valid build.";
            out.detail.verdict_ok = true;
        }
        out.detail.has_verdict = true;
    } else if( !state.overspend.empty() ) {
        out.detail.notes.push_back( "Invalid build: " + state.overspend );
    }

    std::vector<UiMenuRowData> &buttons = out.detail.buttons;
    if( tab == 7 ) {
        buttons.push_back( button( "cg-begin", "Begin (Tab)",
                                   { kWireKeyTab }, true, true ) );
        buttons.push_back( button( "cg-name-edit", "Edit name…", {} ) );
        buttons.push_back( button( "cg-random-name", "Random name (n)",
                                   { 'n' } ) );
        buttons.push_back( button( "cg-random-desc",
                                   "Random description (*)", { '*' } ) );
        buttons.push_back( button( "cg-save-template",
                                   "Save template (!)", { '!' } ) );
        buttons.push_back( button( "cg-location",
                                   "Choose location (/)", { '/' } ) );
        if( state.select_city ) {
            buttons.push_back( button( "cg-city", "Choose city (C)",
                                       { 'C' } ) );
        }
        buttons.push_back( button( "cg-date-cataclysm",
                                   "Cataclysm date (#)", { '#' } ) );
        buttons.push_back( button( "cg-date-game",
                                   "Game start date (&)", { '&' } ) );
        buttons.push_back( button( "cg-reset-calendar",
                                   "Reset calendar (~)", { '~' } ) );
        buttons.push_back( button( "cg-reroll", "Reroll character (%)",
                                   { '%' }, state.allow_reroll ) );
        buttons.push_back( button( "cg-reroll-scenario",
                                   "Reroll character + scenario (^)",
                                   { '^' }, state.allow_reroll ) );
    } else if( tab == 4 ) {
        buttons.push_back( button( "cg-stat-minus", "[-] Lower stat", {},
                                   state.stat_value > 4 ) );
        buttons.push_back( button( "cg-stat-plus", "[+] Raise stat", {},
                                   state.stat_value < state.stat_max ) );
    } else if( tab == 6 ) {
        buttons.push_back( button( "cg-skill-minus", "[-] Lower skill", {},
                                   state.skill_allocated > 0 ) );
        buttons.push_back( button( "cg-skill-plus", "[+] Raise skill", {},
                                   state.skill_allocated < 10 ) );
    } else {
        const char *choose_label = tab == 0 ? "Choose pool (Enter)"
                                   : tab == 1 ? "Choose scenario (Enter)"
                                   : tab == 2 ? "Choose profession (Enter)"
                                   : tab == 3 ? "Toggle background (Enter)"
                                   : "Toggle trait (Enter)";
        buttons.push_back( button( "cg-choose", choose_label,
                                   { kWireKeyEnter }, count > 0, true ) );
    }
    if( list_tab( tab ) ) {
        buttons.push_back( button( "cg-sort", "Sort (s)", { 's' } ) );
        buttons.push_back( button( "cg-filter-reset", "Reset filter (r)",
                                   { 'r' }, !state.filter.empty() ) );
    }
    if( tab == 1 || tab == 2 || tab == 3 || tab == 7 ) {
        buttons.push_back( button( "cg-gender", "Change gender (@)",
                                   { '@' } ) );
        buttons.push_back( button( "cg-outfit", "Change outfit ($)",
                                   { '$' } ) );
    }
    if( tab == 1 ) {
        buttons.push_back( button( "cg-date-cataclysm",
                                   "Cataclysm date (#)", { '#' } ) );
        buttons.push_back( button( "cg-date-game",
                                   "Game start date (&)", { '&' } ) );
        buttons.push_back( button( "cg-reset-calendar",
                                   "Reset calendar (~)", { '~' } ) );
    }
    const bool randomize_enabled =
        tab == 0 || tab == 2 || tab == 3 || tab == 5 || tab == 7;
    buttons.push_back( button( "cg-randomize",
                               tab == 4 ? "Randomize stats"
                               : tab == 6 ? "Randomize skills"
                               : tab == 7 ? "Randomize description"
                               : tab == 0 ? "Cycle pool"
                               : "Randomize (*)",
                               {}, randomize_enabled ) );
    buttons.push_back( button( "cg-reset", "Reset step", {}, false ) );
    if( tab != 7 ) {
        static const char *tab_names[8] = { "POINTS", "SCENARIO",
                                            "PROFESSION", "BACKGROUND",
                                            "STATS", "TRAITS",
                                            "SKILLS", "DESCRIPTION"
                                          };
        buttons.push_back( button(
                               "cg-next",
                               std::string( "Next: " ) + tab_names[( tab + 1 ) % 8] +
                               " (Tab)",
                               { kWireKeyTab } ) );
    }
    buttons.push_back( button( "cg-quit", "Quit to main menu (Esc)",
                               { kWireKeyEscape } ) );
    return out;
}

std::vector<ChargenKey> chargen_tab_jump_keys( int from, int to )
{
    std::vector<ChargenKey> keys;
    if( from < 0 || from > 7 || to < 0 || to > 7 || from == to ) {
        return keys;
    }
    if( to > from && from != 7 ) {
        for( int i = from; i < to; ++i ) { append_key( keys, kWireKeyTab ); }
    } else {
        // PREV_TAB is Shift+Tab; also the only way out of
        // Description that is not completion.
        for( int i = to; i < from; ++i ) {
            append_key( keys, kWireKeyTab, kModShift );
        }
    }
    return keys;
}

std::vector<ChargenKey> chargen_row_click_keys(
    const UiDispatchState &st, int target )
{
    std::vector<ChargenKey> keys = move_keys( st, target );
    if( target < 0 || target >= st.count ) { return {}; }
    // Stats/Skills rows select only; every other tab's row
    // click is select + CONFIRM (sim cg_click_row).
    if( st.tab != 4 && st.tab != 6 ) {
        append_key( keys, kWireKeyEnter );
    }
    return keys;
}

std::vector<ChargenKey> chargen_stepper_keys(
    const UiDispatchState &st, int index, int dir )
{
    if( st.tab != 4 && st.tab != 6 ) { return {}; }
    if( index < 0 || index >= st.count ) { return {}; }
    std::vector<ChargenKey> keys = move_keys( st, index );
    append_key( keys, dir < 0 ? kWireKeyLeft : kWireKeyRight );
    return keys;
}

std::vector<ChargenKey> chargen_action_keys(
    const UiDispatchState &st, const std::string &id )
{
    std::vector<ChargenKey> keys;
    static const char *slugs[6] = { "scenario", "profession", "stats",
                                    "traits", "skills", "review"
                                  };
    static const int step_tabs[6] = { 1, 2, 4, 5, 6, 7 };
    for( int i = 0; i < 6; ++i ) {
        if( id == std::string( "cg-step-" ) + slugs[i] ) {
            return chargen_tab_jump_keys( st.tab, step_tabs[i] );
        }
    }
    if( id == "cg-sub-scenario" ) {
        return chargen_tab_jump_keys( st.tab, 1 );
    }
    if( id == "cg-sub-points" ) {
        return chargen_tab_jump_keys( st.tab, 0 );
    }
    if( id == "cg-sub-profession" ) {
        return chargen_tab_jump_keys( st.tab, 2 );
    }
    if( id == "cg-sub-background" ) {
        return chargen_tab_jump_keys( st.tab, 3 );
    }
    if( id == "cg-search" ) {
        if( list_tab( st.tab ) ) { append_key( keys, 'f' ); }
        return keys;
    }
    if( id == "cg-name-edit" ) {
        if( st.tab == 7 && st.count > 0 ) {
            keys = move_keys( st, 0 );
            append_key( keys, kWireKeyEnter );
        }
        return keys;
    }
    if( id == "cg-randomize" ) {
        if( st.tab == 0 ) {
            // Cycle pool: aux[0] = index of the active pool
            // in the offered list; move to the next offered
            // pool and CONFIRM it.
            if( st.count > 0 && !st.aux.empty() ) {
                const int target = ( st.aux[0] + 1 ) % st.count;
                keys = move_keys( st, target );
                append_key( keys, kWireKeyEnter );
            }
        } else if( st.tab == 2 || st.tab == 3 || st.tab == 5 ||
                   st.tab == 7 ) {
            append_key( keys, '*' );
        }
        // Scenario/Stats/Skills: disabled in the payload, no
        // upstream key -- drop.
        return keys;
    }
    // Detail buttons carry action_keys (engine sends the
    // key directly); map the ids too so a menu-action click
    // from any client translates identically.
    struct ButtonKey { const char *id; int32_t code; };
    static const ButtonKey button_keys[] = {
        { "cg-choose", kWireKeyEnter },
        { "cg-sort", 's' },
        { "cg-filter-reset", 'r' },
        { "cg-gender", '@' },
        { "cg-outfit", '$' },
        { "cg-begin", kWireKeyTab },
        { "cg-next", kWireKeyTab },
        { "cg-quit", kWireKeyEscape },
        { "cg-random-name", 'n' },
        { "cg-random-desc", '*' },
        { "cg-save-template", '!' },
        { "cg-location", '/' },
        { "cg-city", 'C' },
        { "cg-date-cataclysm", '#' },
        { "cg-date-game", '&' },
        { "cg-reset-calendar", '~' },
        { "cg-reroll", '%' },
        { "cg-reroll-scenario", '^' },
    };
    for( const ButtonKey &b : button_keys ) {
        if( id == b.id ) {
            // cg-next on Review would complete chargen; the
            // payload never publishes it there -- drop.
            if( id == "cg-next" && st.tab == 7 ) { return keys; }
            if( id == "cg-begin" && st.tab != 7 ) { return keys; }
            append_key( keys, b.code );
            return keys;
        }
    }
    if( id == "cg-stat-minus" && st.tab == 4 ) {
        append_key( keys, kWireKeyLeft );
    } else if( id == "cg-stat-plus" && st.tab == 4 ) {
        append_key( keys, kWireKeyRight );
    } else if( id == "cg-skill-minus" && st.tab == 6 ) {
        append_key( keys, kWireKeyLeft );
    } else if( id == "cg-skill-plus" && st.tab == 6 ) {
        append_key( keys, kWireKeyRight );
    }
    return keys;
}

UiMenuData chargen_picker_menu_data( const PickerState &state )
{
    UiMenuData out;
    out.menu_id = "chargen-picker";
    out.title = state.title.empty() ? "Choose" : state.title;
    out.header_line = state.text;
    out.footer = "Up/Down select   Enter confirm   Esc cancel";
    const int count = static_cast<int>( state.entries.size() );
    const int cursor = count > 0 ? std::clamp( state.cursor, 0, count - 1 ) : 0;
    out.cursor = cursor;
    out.search_text = state.filter;
    out.match_count = count;
    out.flags = { "state:chargen-picker" };
    if( count == 0 ) {
        out.list_note = "No matches for this search.";
    }
    const int page = 18;
    const int top = cursor >= page ? cursor + 1 - page : 0;
    const int end = std::min( count, top + page );
    for( int i = top; i < end; ++i ) {
        const PickerEntry &e = state.entries[static_cast<size_t>( i )];
        UiMenuRowData r;
        r.id = "cg-pick-row-" + std::to_string( i );
        r.label = e.label;
        r.detail = e.detail;
        r.kind = UiRowKind::Row;
        r.selected = i == cursor;
        r.enabled = e.enabled;
        r.ordinal = i;
        out.rows.push_back( r );
    }
    out.has_detail = true;
    if( count > 0 ) {
        const PickerEntry &e = state.entries[static_cast<size_t>( cursor )];
        out.detail.title = e.label;
        out.detail.description = e.description;
        if( !e.detail.empty() ) {
            UiLineData l;
            l.label = "Detail";
            l.value = e.detail;
            out.detail.stats.push_back( l );
        }
    } else {
        out.detail.title = out.title;
        out.detail.description = state.text;
    }
    out.detail.buttons.push_back( button( "cg-pick-choose",
                                          "Choose (Enter)",
                                          { kWireKeyEnter }, count > 0,
                                          true ) );
    if( state.allow_cancel ) {
        out.detail.buttons.push_back( button( "cg-pick-cancel",
                                              "Cancel (Esc)",
                                              { kWireKeyEscape } ) );
    }
    return out;
}

std::vector<ChargenKey> chargen_picker_row_click_keys(
    const UiDispatchState &st, int target )
{
    std::vector<ChargenKey> keys;
    const int count = st.count;
    if( target < 0 || target >= count ) { return keys; }
    auto enabled = [&]( int i ) {
        return i >= static_cast<int>( st.enabled.size() ) ||
               st.enabled[static_cast<size_t>( i )] != 0;
    };
    if( !enabled( target ) ) { return keys; }
    // uilist scrollby: each Up/Down moves to the next
    // enabled entry, wrapping. Simulate both directions.
    auto steps = [&]( int dir ) {
        int pos = std::clamp( st.cursor, 0, count - 1 );
        for( int n = 0; n <= count; ++n ) {
            if( pos == target ) { return n; }
            do {
                pos = ( pos + dir + count ) % count;
            } while( !enabled( pos ) );
        }
        return count + 1;
    };
    const int down = steps( 1 );
    const int up = steps( -1 );
    if( down <= up ) {
        for( int i = 0; i < down; ++i ) { append_key( keys, kWireKeyDown ); }
    } else {
        for( int i = 0; i < up; ++i ) { append_key( keys, kWireKeyUp ); }
    }
    append_key( keys, kWireKeyEnter );
    return keys;
}

} // namespace voxel_ipc
