// CDDA Voxel Frontend -- F2 world + prompt builders. See header.
#include "voxel_ui_world.h"

#include <algorithm>

#include "voxel_input.h" // kWireKey* (game-agnostic constants)

namespace voxel_ipc
{
namespace
{

UiMenuRowData row( const std::string &id, const std::string &label,
                   int ordinal, bool selected )
{
    UiMenuRowData r;
    r.id = id;
    r.label = label;
    r.kind = UiRowKind::Row;
    r.ordinal = ordinal;
    r.selected = selected;
    return r;
}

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

UiLineData line( const std::string &label, const std::string &value )
{
    UiLineData l;
    l.label = label;
    l.value = value;
    return l;
}

// Wrap-shortest moves in a wrapping list of `count`
// (down_key/up_key), tie goes down [AD, F1 precedent].
void append_wrap_moves( std::vector<int32_t> &keys, int cur, int target,
                        int count, int32_t down_key, int32_t up_key )
{
    if( count <= 0 ) { return; }
    cur = ( ( cur % count ) + count ) % count;
    target = ( ( target % count ) + count ) % count;
    const int down = ( target - cur + count ) % count;
    const int up = ( cur - target + count ) % count;
    if( down <= up ) {
        keys.insert( keys.end(), static_cast<size_t>( down ), down_key );
    } else {
        keys.insert( keys.end(), static_cast<size_t>( up ), up_key );
    }
}

std::string join( const std::vector<std::string> &parts,
                  const std::string &sep )
{
    std::string out;
    for( size_t i = 0; i < parts.size(); ++i ) {
        if( i > 0 ) { out += sep; }
        out += parts[i];
    }
    return out;
}

} // namespace

// --- pick_world ------------------------------------------------

UiMenuData pick_world_menu_data( const PickWorldState &state )
{
    UiMenuData out;
    out.menu_id = "pick-world";
    out.title = "World selection";
    const int count = static_cast<int>( state.worlds.size() );
    const int page_size = state.page_size > 0 ? state.page_size : 20;
    const int pages = count > 0 ? ( count + page_size - 1 ) / page_size : 1;
    const int page = std::clamp( state.page, 0, pages - 1 );
    const int cursor = count > 0 ? std::clamp( state.cursor, 0, count - 1 ) : 0;
    out.cursor = cursor;
    out.header_line = std::to_string( count ) + " world(s)";
    out.footer = "Pick a world to enter game   Up/Down select   "
                 "Enter confirm   Tab page   Esc back";
    out.match_count = count;
    out.flags = { "state:pick-world", "page:" + std::to_string( page ) };
    out.has_detail = true;
    if( pages > 1 ) {
        for( int i = 0; i < pages; ++i ) {
            UiMenuRowData t = button( "wg-pick-page-" + std::to_string( i ),
                                      "Page " + std::to_string( i + 1 ),
                                      {}, true, i == page );
            t.ordinal = i;
            out.tabs.push_back( t );
        }
    }
    if( count == 0 ) {
        // Unreachable upstream (0 worlds auto-creates); keep
        // the sim empty shape rather than a blank document.
        out.list_note = "(nothing here yet)";
        out.detail.title = "World selection";
        out.detail.description = "No worlds to pick from.";
        return out;
    }
    const int top = page * page_size;
    const int end = std::min( count, top + page_size );
    for( int i = top; i < end; ++i ) {
        UiMenuRowData r = row( "wg-pick-row-" + std::to_string( i ),
                               state.worlds[static_cast<size_t>( i )].name,
                               i, i == cursor );
        r.checked_text = "(" +
                         std::to_string( state.worlds[static_cast<size_t>( i )].saves ) + ")";
        r.columns = { r.checked_text };
        out.rows.push_back( r );
    }
    const PickWorldEntry &sel = state.worlds[static_cast<size_t>( cursor )];
    out.detail.title = sel.name;
    out.detail.description = "Enter this world. New worlds are created "
                             "from the World tab of the main menu.";
    out.detail.stats = { line( "Saved characters",
                               std::to_string( sel.saves ) ) };
    out.detail.buttons = {
        button( "wg-pick-choose", "Enter world (Enter)", { kWireKeyEnter } ),
        button( "wg-pick-back", "Back (Esc)", { kWireKeyEscape } ),
    };
    return out;
}

std::vector<int32_t> pick_world_click_keys( const UiDispatchState &st,
        int target )
{
    if( st.count <= 0 || target < 0 || target >= st.count ||
        st.page_size <= 0 || st.pages <= 0 ) {
        return {};
    }
    const int target_page = target / st.page_size;
    const int target_in_page = target % st.page_size;
    std::vector<int32_t> keys;
    if( target_page == st.page ) {
        const int page_top = st.page * st.page_size;
        const int page_count = std::min( st.page_size, st.count - page_top );
        append_wrap_moves( keys, st.cursor - page_top, target_in_page,
                           page_count, kWireKeyDown, kWireKeyUp );
    } else {
        // NEXT_TAB wraps through pages and resets sel to 0.
        const int tabs = ( target_page - st.page + st.pages ) % st.pages;
        keys.assign( static_cast<size_t>( tabs ), kWireKeyTab );
        keys.insert( keys.end(), static_cast<size_t>( target_in_page ),
                     kWireKeyDown );
    }
    keys.push_back( kWireKeyEnter );
    return keys;
}

std::vector<int32_t> pick_world_page_keys( const UiDispatchState &st,
        int target_page )
{
    if( st.pages <= 1 || target_page < 0 || target_page >= st.pages ||
        target_page == st.page ) {
        return {};
    }
    const int tabs = ( target_page - st.page + st.pages ) % st.pages;
    return std::vector<int32_t>( static_cast<size_t>( tabs ), kWireKeyTab );
}

// --- worldgen basic --------------------------------------------

UiMenuData worldgen_menu_data( const WorldgenState &state )
{
    UiMenuData out;
    out.menu_id = "worldgen";
    out.title = "World options";
    const int sliders = static_cast<int>( state.sliders.size() );
    const int cursor = std::clamp( state.cursor, 0,
                                   worldgen_row_count( sliders ) - 1 );
    out.cursor = cursor;
    out.header_line = "World: " + state.world_name +
                      ( state.custom_opts ? " · Custom options" : "" );
    out.footer = "Up/Down select   Left/Right slider   Enter edit/activate   "
                 "f finish   r reset   a randomize   Esc abort";
    out.match_count = state.option_count;
    out.flags = { "state:basic", "tab:world" };
    out.has_detail = true;

    const char *tab_labels[5] = { "World", "Cities", "Monsters", "Items", "Mods" };
    const char *tab_slugs[5] = { "world", "cities", "monsters", "items", "mods" };
    for( int i = 0; i < 5; ++i ) {
        UiMenuRowData t = button( std::string( "wg-tab-" ) + tab_slugs[i],
                                  tab_labels[i], {}, true, i == 0 );
        t.ordinal = i;
        out.tabs.push_back( t );
    }

    const std::string create_label = "Create world (f)";
    {
        UiMenuRowData r = row( "wg-name", "World name", 0, cursor == 0 );
        r.checked_text = state.noname ? "(no name entered)" : state.world_name;
        r.columns = { state.world_name };
        out.rows.push_back( r );
    }
    for( int i = 0; i < sliders; ++i ) {
        const WorldgenSliderState &s = state.sliders[static_cast<size_t>( i )];
        UiMenuRowData r = row( "wg-slider-" + std::to_string( i ), s.name,
                               i + 1, cursor == i + 1 );
        r.detail = state.custom_opts
                   ? "Custom (advanced options changed)" : s.level_desc;
        r.checked_text = s.level_name;
        r.columns = { s.level_name, std::to_string( s.level ),
                      std::to_string( s.levels ) };
        out.rows.push_back( r );
    }
    const struct {
        const char *id;
        std::string label;
    } actions[3] = {
        { "wg-action-finish", create_label },
        { "wg-action-reset", "Reset (r)" },
        { "wg-action-randomize", "Randomize (a)" },
    };
    for( int i = 0; i < 3; ++i ) {
        const int ordinal = sliders + 1 + i;
        out.rows.push_back( row( actions[i].id, actions[i].label, ordinal,
                                 cursor == ordinal ) );
    }

    // Detail per cursor row (sim basic shapes).
    if( cursor == 0 ) {
        out.detail.title = "World name";
        out.detail.description = "Enter edits the name; * picks a random name.";
        out.detail.stats = { line( "Name", state.world_name ) };
        out.detail.buttons = {
            button( "wg-name-edit", "Edit name… (Enter)", { kWireKeyEnter } ),
            button( "wg-random-name", "Random name (*)", { '*' } ),
        };
    } else if( cursor <= sliders ) {
        const WorldgenSliderState &s =
            state.sliders[static_cast<size_t>( cursor - 1 )];
        out.detail.title = s.name + ": " + s.level_name;
        out.detail.description = state.custom_opts
                                 ? "Custom (advanced options changed). Moving a slider "
                                 "re-applies slider values."
                                 : s.level_desc;
        out.detail.stats = {
            line( "Level", std::to_string( s.level + 1 ) + " of " +
                  std::to_string( s.levels ) ),
            line( "Range", join( s.level_names, " / " ) ),
        };
        out.detail.buttons = {
            button( "wg-slider-minus", "[-] Previous level", {},
                    s.level > 0 ),
            button( "wg-slider-plus", "[+] Next level", {},
                    s.level + 1 < s.levels ),
        };
    } else if( cursor == sliders + 1 ) {
        out.detail.title = create_label;
        out.detail.description =
            "Finish world generation (Classic f, with its confirm query).";
    } else if( cursor == sliders + 2 ) {
        out.detail.title = "Reset";
        out.detail.description =
            "Reset world options and mods to defaults (Classic r, with its "
            "confirm query). Name and seed are kept.";
    } else {
        out.detail.title = "Randomize";
        out.detail.description = "Randomize the sliders (Classic a).";
    }
    // Shared worldgen buttons (sim basic set). wg-create /
    // wg-reset carry no action_keys in sim (menu-action
    // dispatch); fork dispatch translates them to f/r.
    out.detail.buttons.push_back(
        button( "wg-create", create_label, {}, true, true ) );
    out.detail.buttons.push_back(
        button( "wg-reset", "Reset to defaults (r)", {} ) );
    out.detail.buttons.push_back(
        button( "wg-randomize", "Randomize sliders (a)", { 'a' } ) );
    out.detail.buttons.push_back(
        button( "wg-advanced", "Advanced options (s)", { 's' } ) );
    out.detail.buttons.push_back(
        button( "wg-mods", "Open mod manager (m)", { 'm' } ) );
    out.detail.buttons.push_back(
        button( "wg-abort", "Abort world generation (Esc)",
                { kWireKeyEscape } ) );
    return out;
}

namespace
{
// Move sel_opt from `cur` to `target` with upstream keys:
// Up/Down wrap over [0, sliders+2) (name+sliders+Finish);
// Reset/Randomize (sliders+2, sliders+3) sit right of
// Finish via Left/Right. See header quirk note.
void append_worldgen_moves( std::vector<int32_t> &keys, int cur,
                            int target, int sliders )
{
    const int finish = sliders + 1;
    const int nav_count = sliders + 2; // Up/Down wrap range size
    int at = cur;
    if( at > finish ) { // step left back to Finish first
        keys.insert( keys.end(), static_cast<size_t>( at - finish ),
                     kWireKeyLeft );
        at = finish;
    }
    if( target > finish ) {
        append_wrap_moves( keys, at, finish, nav_count,
                           kWireKeyDown, kWireKeyUp );
        keys.insert( keys.end(), static_cast<size_t>( target - finish ),
                     kWireKeyRight );
    } else {
        append_wrap_moves( keys, at, target, nav_count,
                           kWireKeyDown, kWireKeyUp );
    }
}
} // namespace

std::vector<int32_t> worldgen_row_click_keys( const UiDispatchState &st,
        int target, bool activate )
{
    const int count = worldgen_row_count( st.sliders );
    if( st.sliders < 0 || target < 0 || target >= count ||
        st.cursor < 0 || st.cursor >= count ) {
        return {};
    }
    std::vector<int32_t> keys;
    append_worldgen_moves( keys, st.cursor, target, st.sliders );
    if( activate ) {
        keys.push_back( kWireKeyEnter );
    }
    return keys;
}

std::vector<int32_t> worldgen_slider_stepper_keys(
    const UiDispatchState &st, int slider, int dir )
{
    if( slider < 0 || slider >= st.sliders || dir == 0 ) {
        return {};
    }
    std::vector<int32_t> keys =
        worldgen_row_click_keys( st, slider + 1, false );
    if( keys.empty() && st.cursor != slider + 1 ) {
        return {};
    }
    keys.push_back( dir < 0 ? kWireKeyLeft : kWireKeyRight );
    return keys;
}

// --- query_popup / query_yn ------------------------------------

UiMenuData prompt_menu_data( const PromptState &state )
{
    UiMenuData out;
    out.menu_id = "prompt";
    out.title = "Prompt";
    out.header_line = state.category;
    const int count = static_cast<int>( state.options.size() );
    const int cursor = count > 0
                       ? std::clamp( state.cursor, 0, count - 1 ) : 0;
    out.cursor = cursor;
    out.footer = count > 0
                 ? "Left/Right select   Enter confirm"
                 : "Press any key to continue";
    out.match_count = count;
    out.flags = { "state:prompt" };
    if( state.allow_anykey ) {
        out.flags.push_back( "anykey" );
    }
    out.has_detail = true;
    out.detail.title = state.message;
    for( int i = 0; i < count; ++i ) {
        out.rows.push_back( row( "prompt-opt-" + std::to_string( i ),
                                 state.options[static_cast<size_t>( i )],
                                 i, i == cursor ) );
    }
    if( count == 0 ) {
        out.list_note = state.message;
        out.detail.buttons = {
            button( "prompt-continue", "Continue (Space)", { ' ' } ),
        };
    } else if( state.allow_cancel ) {
        out.detail.buttons = {
            button( "prompt-cancel", "Cancel (Esc)", { kWireKeyEscape } ),
        };
    }
    return out;
}

std::vector<int32_t> prompt_option_click_keys(
    const UiDispatchState &st, int target )
{
    if( st.count <= 0 || target < 0 || target >= st.count ) {
        return {};
    }
    std::vector<int32_t> keys;
    append_wrap_moves( keys, st.cursor, target, st.count,
                       kWireKeyRight, kWireKeyLeft );
    keys.push_back( kWireKeyEnter );
    return keys;
}

// --- string / number input -------------------------------------

UiMenuData text_input_menu_data( const TextInputState &state )
{
    UiMenuData out;
    out.menu_id = "text-input";
    out.title = state.title.empty() ? "Text input" : state.title;
    out.footer = "Type, Enter confirms, Esc cancels";
    out.flags = { "state:text-input", "editing" };
    if( state.numeric ) {
        out.flags.push_back( "numeric" );
    }
    out.has_edit = true;
    out.edit_prompt = state.title;
    out.edit_text = state.text;
    out.has_detail = true;
    out.detail.title = out.title;
    out.detail.description = state.description.empty()
                             ? "Type, Enter confirms, Esc cancels."
                             : state.description;
    out.detail.buttons = {
        button( "text-edit-confirm", "Confirm (Enter)", { kWireKeyEnter } ),
        button( "text-edit-cancel", "Cancel (Esc)", { kWireKeyEscape } ),
    };
    return out;
}

} // namespace voxel_ipc
