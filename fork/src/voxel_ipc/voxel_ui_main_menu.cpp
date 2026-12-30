// CDDA Voxel Frontend -- F1 main-menu builder. See header.
#include "voxel_ui_main_menu.h"

#include <algorithm>

#include "voxel_input.h" // kWireKey* (game-agnostic constants)

namespace voxel_ipc
{
namespace
{

// Sim's MOTD/credits page (main_menu_menu_view take(24)).
constexpr size_t kTextPageLines = 24;

UiMenuRowData button_row( const std::string &id, const std::string &label,
                          bool selected, int ordinal,
                          const std::vector<int32_t> &action_keys )
{
    UiMenuRowData r;
    r.id = id;
    r.label = label;
    r.kind = UiRowKind::Button;
    r.selected = selected;
    r.ordinal = ordinal;
    r.action_keys = action_keys;
    return r;
}

} // namespace

UiMenuData main_menu_menu_data( const MainMenuState &state )
{
    UiMenuData out;
    out.menu_id = "main-menu";
    out.title = "Cataclysm: Dark Days Ahead";
    out.cursor = state.tab;
    out.header_line = state.version;
    out.footer = state.tip.empty() ? std::string()
                 : "Tip of the day: " + state.tip;
    out.has_detail = true; // sim always sets detail (may be empty)

    for( size_t i = 0; i < state.tabs.size(); ++i ) {
        std::vector<int32_t> keys;
        if( state.tabs[i].hotkey != 0 ) {
            keys.push_back( state.tabs[i].hotkey );
        }
        out.tabs.push_back( button_row( "rem-menu-tab-" + std::to_string( i ),
                                        state.tabs[i].label,
                                        static_cast<int>( i ) == state.tab,
                                        static_cast<int>( i ), keys ) );
    }

    if( state.tab == MmTabMotd || state.tab == MmTabCredits ) {
        const std::vector<std::string> &lines =
            state.tab == MmTabMotd ? state.motd_lines : state.credits_lines;
        if( lines.empty() ) {
            out.list_note = "(nothing here yet)";
        } else {
            const size_t start = std::min<size_t>(
                                     static_cast<size_t>( std::max( 0, state.text_scroll ) ),
                                     lines.size() );
            const size_t end = std::min( lines.size(), start + kTextPageLines );
            std::string text;
            for( size_t i = start; i < end; ++i ) {
                if( i > start ) { text += '\n'; }
                text += lines[i];
            }
            out.detail.description = text;
            out.flags.push_back( "text" );
        }
        return out;
    }

    if( state.sub_items.empty() ) {
        // Tutorial/Help/Quit, or Load with no worlds: sim's
        // empty shape. The template renders list_note INSTEAD
        // of rows, so this must stay rows-empty-only.
        out.list_note = "(nothing here yet)";
        return out;
    }
    for( size_t i = 0; i < state.sub_items.size(); ++i ) {
        UiMenuRowData r;
        r.id = "rem-menu-item-" + std::to_string( i );
        r.label = state.sub_items[i];
        r.kind = UiRowKind::Row;
        r.selected = static_cast<int>( i ) == state.sub_cursor;
        r.ordinal = static_cast<int>( i );
        // No action_keys: click -> menu-action:rem-menu-item-<i>
        // -> fork dispatch key translation (sim shape).
        out.rows.push_back( r );
    }
    return out;
}

std::vector<int32_t> main_menu_item_click_keys( int sub_cursor, int target,
        int sub_count )
{
    if( sub_count <= 0 || target < 0 || target >= sub_count ) {
        return {};
    }
    const int cur = ( ( sub_cursor % sub_count ) + sub_count ) % sub_count;
    const int down = ( target - cur + sub_count ) % sub_count;
    const int up = ( cur - target + sub_count ) % sub_count;
    std::vector<int32_t> keys;
    if( down <= up ) { // tie goes Down [AD]
        keys.assign( static_cast<size_t>( down ), kWireKeyDown );
    } else {
        keys.assign( static_cast<size_t>( up ), kWireKeyUp );
    }
    keys.push_back( kWireKeyEnter );
    return keys;
}

} // namespace voxel_ipc
