// CDDA Voxel Frontend -- F2 world state extraction, game side.
//
// Defines worldfactory::voxel_publish_pick_world() and
// worldfactory::voxel_publish_worldgen_basic() -- declared in
// upstream worldfactory.h by the H11 anchored edits, called
// from the pick_world / show_worldgen_basic redraw lambdas.
// Both surfaces keep their state in function locals
// (sel/selpage/world_names; sel_opt/worldname/wg_sliders/
// wg_slevels/custom_opts) and neither is a uilist on 0.I-1,
// so -- as with H10 -- a member defined in our TU is the
// smallest legitimate seam. The payload shapes live in the
// pure builders (voxel_ui_world.cpp); this TU only extracts
// plain state and registers it with the Frontend registry.
//
// Cost discipline matches F1: early-out unless the frontend
// was requested; with publish toggled off the snapshot only
// registers internally (no wire traffic, no shm).
#include "worldfactory.h"

#include <string>
#include <vector>

#include "output.h" // remove_color_tags
#include "options.h"
#include "voxel_hooks.h"
#include "voxel_ui_world.h"

void worldfactory::voxel_publish_pick_world(
    int sel, int selpage, const std::vector<std::string> &world_names,
    int page_size ) const
{
    if( !voxel_ipc::frontend_requested() ) { return; }

    voxel_ipc::PickWorldState state;
    state.page_size = page_size;
    state.page = static_cast<int>( selpage );
    for( const std::string &name : world_names ) {
        voxel_ipc::PickWorldEntry entry;
        entry.name = name;
        const auto it = get_all_worlds().find( name );
        entry.saves = it == get_all_worlds().end() ? 0
                      : static_cast<int>( it->second->world_saves.size() );
        state.worlds.push_back( entry );
    }
    // Upstream sel is page-local; the builder/dispatch work
    // in global indices.
    state.cursor = state.page * state.page_size + sel;

    voxel_ipc::UiDispatchState dispatch;
    dispatch.cursor = state.cursor;
    dispatch.count = static_cast<int>( state.worlds.size() );
    dispatch.page = state.page;
    dispatch.page_size = state.page_size > 0 ? state.page_size : 20;
    dispatch.pages = dispatch.count > 0
                     ? ( dispatch.count + dispatch.page_size - 1 ) /
                     dispatch.page_size : 1;
    voxel_ipc::hook_register_surface(
        "pick-world", voxel_ipc::pick_world_menu_data( state ), dispatch );
}

void worldfactory::voxel_publish_worldgen_basic(
    const WORLD *world, int sel_opt, const std::string &worldname,
    const std::vector<option_slider_id> &wg_sliders,
    const std::vector<int> &wg_slevels, bool custom_opts,
    bool noname ) const
{
    if( !voxel_ipc::frontend_requested() ) { return; }

    voxel_ipc::WorldgenState state;
    state.world_name = worldname;
    state.noname = noname;
    state.custom_opts = custom_opts;
    state.cursor = sel_opt;
    state.option_count = world == nullptr ? -1
                         : static_cast<int>( world->WORLD_OPTIONS.size() );
    for( size_t i = 0; i < wg_sliders.size(); ++i ) {
        const option_slider &slider = *wg_sliders[i];
        const int level = i < wg_slevels.size() ? wg_slevels[i] : 0;
        voxel_ipc::WorldgenSliderState s;
        s.name = remove_color_tags( slider.name().translated() );
        s.level = level;
        s.levels = slider.count();
        s.level_name = remove_color_tags(
                           slider.level_name( level ).translated() );
        s.level_desc = remove_color_tags(
                           slider.level_desc( level ).translated() );
        for( int l = 0; l < s.levels; ++l ) {
            s.level_names.push_back( remove_color_tags(
                                         slider.level_name( l ).translated() ) );
        }
        state.sliders.push_back( s );
    }

    voxel_ipc::UiDispatchState dispatch;
    dispatch.cursor = state.cursor;
    dispatch.sliders = static_cast<int>( state.sliders.size() );
    dispatch.count = voxel_ipc::worldgen_row_count( dispatch.sliders );
    voxel_ipc::hook_register_surface(
        "worldgen", voxel_ipc::worldgen_menu_data( state ), dispatch );
}
