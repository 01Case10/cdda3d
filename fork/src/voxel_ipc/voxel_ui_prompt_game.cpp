// CDDA Voxel Frontend -- F2 prompt/text state extraction,
// game side.
//
// Defines the H12/H13 snapshot members:
//   query_popup::voxel_publish_snapshot(keyboard_cursor)
//     declared in popup.h, called in query_once's loop
//     before ui_manager::redraw(). query_yn/query_ynq/popup
//     all funnel through query_popup, so this one seam
//     publishes every generic prompt. The keyboard cursor
//     rides along because query_popup_impl (which owns it)
//     is defined only in popup.cpp; `cur` alone goes stale
//     after Left/Right.
//   string_input_popup::voxel_publish_snapshot(buffer, modal)
//     declared in string_input_popup.h, called in
//     query_string's loop before redraw. Only modal popups
//     (own ui_adaptor) publish; embedded custom-window
//     editors stay grid fallback (named remainder).
//   input_popup::voxel_publish_snapshot(text, numeric)
//     declared in input_popup.h, called from
//     string_input_popup_imgui::query and
//     number_input_popup<T>::query loops before
//     redraw_invalidated -- the same choke point covers
//     the number popup. (query_int rides the curses string
//     popup with only_digits, also covered.)
// Buffer republishes per keystroke: every loop iteration
// re-registers, and the H9 redraw tail publishes the change.
//
// Payload shapes live in the pure builders
// (voxel_ui_world.cpp). Early-out unless the frontend was
// requested; toggle-off registration is internal only.
#include "popup.h"

#include <string>
#include <vector>

#include "output.h" // remove_color_tags
#include "input_context.h"
#include "input_popup.h"
#include "string_input_popup.h"
#include "voxel_hooks.h"
#include "voxel_ui_world.h"

void query_popup::voxel_publish_snapshot( int keyboard_cursor ) const
{
    if( !voxel_ipc::frontend_requested() ) { return; }
    // static_popup never calls query_once, so loading/wait
    // popups stay grid fallback (named remainder, F2 report).

    voxel_ipc::PromptState state;
    state.category = category;
    state.message = remove_color_tags( text );
    state.cursor = keyboard_cursor >= 0 ? keyboard_cursor
                   : static_cast<int>( cur );
    state.allow_cancel = cancel;
    state.allow_anykey = anykey;
    // Option labels exactly as upstream fold_query computes
    // them for the buttons: get_desc(action, name, filter).
    input_context ctxt( category, pref_kbd_mode );
    for( const query_option &opt : options ) {
        state.options.push_back( remove_color_tags(
                                     ctxt.get_desc( opt.action,
                                                    ctxt.get_action_name( opt.action ),
                                                    opt.filter ) ) );
    }

    voxel_ipc::UiDispatchState dispatch;
    dispatch.cursor = state.cursor;
    dispatch.count = static_cast<int>( state.options.size() );
    voxel_ipc::hook_register_surface(
        "prompt", voxel_ipc::prompt_menu_data( state ), dispatch );
}

void string_input_popup::voxel_publish_snapshot(
    const std::string &buffer, bool modal ) const
{
    if( !modal || !voxel_ipc::frontend_requested() ) { return; }

    voxel_ipc::TextInputState state;
    state.title = remove_color_tags( _title );
    state.text = buffer;
    state.description = remove_color_tags( _description );
    state.numeric = _only_digits;
    voxel_ipc::hook_register_surface(
        "text-input", voxel_ipc::text_input_menu_data( state ),
        voxel_ipc::UiDispatchState{} );
}

void input_popup::voxel_publish_snapshot( const std::string &text,
        bool numeric ) const
{
    if( !voxel_ipc::frontend_requested() ) { return; }

    voxel_ipc::TextInputState state;
    // The imgui popup's title is its window title (not
    // stored separately); label is the field label upstream
    // shows beside the input (world name uses it).
    state.title = remove_color_tags( label );
    state.text = text;
    state.description = remove_color_tags( description );
    state.numeric = numeric;
    voxel_ipc::hook_register_surface(
        "text-input", voxel_ipc::text_input_menu_data( state ),
        voxel_ipc::UiDispatchState{} );
}
