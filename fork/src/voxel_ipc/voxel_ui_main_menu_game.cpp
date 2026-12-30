// CDDA Voxel Frontend -- F1 main-menu state extraction, game side.
//
// Defines main_menu::voxel_publish_snapshot() -- declared in
// upstream main_menu.h by the H10 anchored edit, called from
// print_menu() by the second H10 edit. Defining a member in our
// TU is what gives legitimate access to the private sel1/sel2/
// vectors: the main_menu object is a local in main.cpp and
// upstream exposes no accessor, so without this hook the state
// is unreachable (reconstructing it by shadowing input events
// would duplicate upstream's transition logic and drift).
//
// Game headers allowed, FlatBuffers forbidden (A1 split). The
// payload shape lives in the pure builder
// (voxel_ui_main_menu.cpp); this TU only extracts plain state
// and registers it with the Frontend surface registry.
//
// Cost discipline: early-out unless the frontend was requested
// (--frontend ipc). With the frontend requested but UI publish
// toggled OFF, the snapshot still registers (internal only, no
// wire traffic, no shm) so toggling on / idle-connect seats the
// Modern menu without a keypress redraw; print_menu runs once
// per menu-loop iteration, and the extraction is a few dozen
// short strings plus one fold of the current text tab.
#include "main_menu.h"

#include <cstdint>
#include <string>
#include <vector>

#include "color.h"
#include "get_version.h"
#include "output.h"
#include "string_formatter.h"
#include "translations.h"
#include "voxel_hooks.h"
#include "voxel_ui_main_menu.h"
#include "worldfactory.h"

namespace
{

// Upstream display text for a hotkey-markup item: exactly what
// print_menu_items / display_sub_menu render, minus colour tags.
std::string display_label( const std::string &markup )
{
    return remove_color_tags( shortcut_text( c_white, markup ) );
}

// First codepoint of a UTF-8 string (hotkeys are single chars;
// a translated hotkey may be multibyte).
int32_t first_codepoint( const std::string &s )
{
    if( s.empty() ) { return 0; }
    const auto *p = reinterpret_cast<const unsigned char *>( s.data() );
    if( p[0] < 0x80 ) { return p[0]; }
    int32_t cp = 0;
    int extra = 0;
    if( ( p[0] & 0xE0 ) == 0xC0 ) { cp = p[0] & 0x1F; extra = 1; }
    else if( ( p[0] & 0xF0 ) == 0xE0 ) { cp = p[0] & 0x0F; extra = 2; }
    else if( ( p[0] & 0xF8 ) == 0xF0 ) { cp = p[0] & 0x07; extra = 3; }
    else { return 0; }
    for( int i = 1; i <= extra; ++i ) {
        if( static_cast<size_t>( i ) >= s.size() ||
            ( p[i] & 0xC0 ) != 0x80 ) {
            return 0;
        }
        cp = ( cp << 6 ) | ( p[i] & 0x3F );
    }
    return cp;
}

// The action_key a tab click sends: sim convention is the
// lowercase hotkey ('m','n','a',...). Upstream hotkey lists
// carry both cases ("<M|m>"); prefer a lowercase ASCII
// alternative when present, else the first alternative. Either
// matches upstream's sInput.text hotkey check.
int32_t tab_hotkey( const std::vector<std::string> &hotkeys )
{
    for( const std::string &h : hotkeys ) {
        const int32_t cp = first_codepoint( h );
        if( cp >= 'a' && cp <= 'z' ) { return cp; }
    }
    return hotkeys.empty() ? 0 : first_codepoint( hotkeys[0] );
}

std::vector<std::string> folded_lines( const std::string &text )
{
    // Same fold upstream uses for mmenu_*_len / display_text
    // (FULL_SCREEN_WIDTH-2), so sel_line offsets line up.
    std::vector<std::string> lines = foldstring( text, FULL_SCREEN_WIDTH - 2 );
    for( std::string &line : lines ) {
        line = remove_color_tags( line );
    }
    return lines;
}

} // namespace

void main_menu::voxel_publish_snapshot( int sel_line ) const
{
    if( !voxel_ipc::frontend_requested() ) { return; }

    voxel_ipc::MainMenuState state;
    state.tab = sel1;
    state.sub_cursor = sel2;
    state.text_scroll = sel_line;
    state.tip = remove_color_tags( vdaytip );
    // Verbatim print_menu version line (the format string has
    // no placeholder on this release; upstream passes the
    // version string anyway, and so do we).
    state.version = string_format(
                        _( "Version: 0.I-1 (Ito-1) Stable Release" ),
                        getVersionString() );

    for( size_t i = 0; i < vMenuItems.size(); ++i ) {
        voxel_ipc::MainMenuTabState tab;
        tab.label = display_label( vMenuItems[i] );
        if( i < vMenuHotkeys.size() ) {
            tab.hotkey = tab_hotkey( vMenuHotkeys[i] );
        }
        state.tabs.push_back( tab );
    }

    switch( sel1 ) {
        case voxel_ipc::MmTabMotd:
            state.motd_lines = folded_lines( mmenu_motd );
            break;
        case voxel_ipc::MmTabCredits:
            state.credits_lines = folded_lines( mmenu_credits );
            break;
        case voxel_ipc::MmTabNewGame:
            for( const std::string &item : vNewGameSubItems ) {
                state.sub_items.push_back( display_label( item ) );
            }
            break;
        case voxel_ipc::MmTabSettings:
            for( const std::string &item : vSettingsSubItems ) {
                state.sub_items.push_back( display_label( item ) );
            }
            break;
        case voxel_ipc::MmTabLoad:
        case voxel_ipc::MmTabWorld: {
            // display_sub_menu shape: World leads with
            // "Create World", then "Name (savecount)" per world
            // in world_generator order (the order sel2 indexes).
            if( sel1 == voxel_ipc::MmTabWorld ) {
                state.sub_items.push_back( _( "Create World" ) );
            }
            for( const auto &[name, world] : world_generator->get_all_worlds() ) {
                state.sub_items.push_back(
                    string_format( "%s (%d)", name,
                                   static_cast<int>( world->world_saves.size() ) ) );
            }
            break;
        }
        default:
            // Tutorial / Help / Quit: no sub-items upstream.
            break;
    }

    voxel_ipc::hook_register_main_menu(
        voxel_ipc::main_menu_menu_data( state ), state.tab,
        state.sub_cursor, static_cast<int>( state.sub_items.size() ) );
}
