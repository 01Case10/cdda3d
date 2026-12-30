// CDDA Voxel Frontend -- hook glue, Frontend side.
// See voxel_hooks.h for why this TU exists.
// Includes the FlatBuffers-generated IPC header (via
// voxel_frontend.h) and therefore must NOT include game headers
// (they reach upstream's flatbuffers 1.12.0; guard collision).
#include "voxel_hooks.h"

#include "voxel_frontend.h"

namespace voxel_ipc
{

void enable_frontend_with_adapter( IGameAdapter &adapter, const std::string &ipc_path )
{
    Frontend::instance().enable(
        adapter, ipc_path.empty() ? frontend_ipc_path() : ipc_path );
}

void hook_invalidate_map_cache( int z )
{
    Frontend::instance().on_invalidate_map_cache( z );
}

void hook_seen_dirty( int x, int y, int z )
{
    Frontend::instance().on_seen_dirty( x, y, z );
}

void hook_seen_dirty_z( int z )
{
    // Whole-zlevel seen invalidation: mark the z dirty (same
    // exporter entry the transparency hook uses).
    Frontend::instance().on_transparency_dirty( z );
}

void hook_transparency_dirty( int z )
{
    Frontend::instance().on_transparency_dirty( z );
}

void hook_map_shift()
{
    Frontend::instance().on_map_shift();
}

void hook_creatures_changed()
{
    Frontend::instance().on_creatures_changed();
}

void hook_vehicles_changed()
{
    Frontend::instance().on_vehicles_changed();
}

void hook_send_boundary( int cx, int cy, int cz )
{
    ViewSpec view;
    view.cx = cx;
    view.cy = cy;
    view.cz = cz;
    // radius / z-window keep ViewSpec defaults (kMaxViewDistance,
    // one level each way); a cutaway setting hookup is a later slice.
    Frontend::instance().on_send_boundary( view );
}

bool hook_frontend_active()
{
    return frontend_requested() && Frontend::instance().enabled();
}

bool hook_poll_peer()
{
    return Frontend::instance().poll_peer();
}

bool hook_next_queued_input( QueuedInput &out )
{
    return Frontend::instance().input().next( out );
}

bool hook_ui_publish_active()
{
    return frontend_requested() && Frontend::instance().ui_publish_active();
}

bool hook_ui_force_pending()
{
    return Frontend::instance().ui_force_pending();
}

bool hook_publish_ui_mode( bool menu_active )
{
    return frontend_requested() &&
           Frontend::instance().publish_mode( menu_active );
}

bool hook_publish_ui_grid( const UiGridFrame &grid )
{
    // publish_ui seats the top registered surface at its
    // bound depth; otherwise grid-only and the UiFrame clears
    // any seated Modern payload -- Classic grid fallback
    // (D3=B). HudView is F5.
    return Frontend::instance().publish_ui( grid );
}

void hook_register_main_menu( const UiMenuData &menu, int tab,
                              int sub_cursor, int sub_count )
{
    Frontend::instance().register_main_menu( menu, tab, sub_cursor, sub_count );
}

void hook_register_surface( const std::string &key,
                            const UiMenuData &menu,
                            const UiDispatchState &dispatch )
{
    Frontend::instance().register_surface( key, menu, dispatch );
}

bool hook_surface_registered( const std::string &key )
{
    return Frontend::instance().surface_registered( key );
}

} // namespace voxel_ipc
