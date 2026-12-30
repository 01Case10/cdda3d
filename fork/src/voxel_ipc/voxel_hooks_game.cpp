// CDDA Voxel Frontend -- hook glue, game side.
// See voxel_hooks.h for why this TU exists.
// Includes game headers (which reach upstream's flatbuffers 1.12.0)
// and therefore must NOT include voxel_frontend.h / the generated
// IPC header (flatbuffers 24.3.25; guard collision).
#include "voxel_hooks.h"

#include "avatar.h" // get_avatar()
#include "map.h" // get_map()
#include "voxel_real_adapter.h"
#include "voxel_ui_capture.h"

namespace voxel_ipc
{
namespace
{
// Last adaptor stack depth H9 observed; the idle/force capture
// path (H6 slice, send boundary) has no stack access of its own
// and reuses it for the menu_active heuristic.
int g_last_adaptor_depth = 0;

void capture_and_publish( int adaptor_stack_depth )
{
    if( hook_ui_publish_active() ) {
        UiGridFrame grid;
        if( capture_ui_grid( grid, adaptor_stack_depth ) &&
            hook_publish_ui_grid( grid ) ) {
            return; // grid frame carried the mode with it
        }
        // Capture unavailable (tiles build) or publish dropped:
        // fall through to the mode-only signal so menu keys
        // still route raw.
    }
    // fp-review fix 1: mode on change even with grid publish
    // off (the default). Deduped frontend-side; no capture, no
    // shm file.
    hook_publish_ui_mode( menu_active_from_depth( adaptor_stack_depth ) );
}
} // namespace

void enable_frontend( const std::string &ipc_path )
{
    // One adapter for the process lifetime, bound to the map object
    // get_map() returns at enable time (hook_patches.md H1 shape).
    // Lifetime verified on 0.I-1: g is created once in main()
    // (main.cpp:783) and reset only at exit; game::m references the
    // current_map owned by that game object, so the map& stays valid
    // across world load/save for the process lifetime.
    static RealAdapter adapter( get_map() );
    enable_frontend_with_adapter( adapter, ipc_path );
}

void hook_ui_redraw( int adaptor_stack_depth )
{
    g_last_adaptor_depth = adaptor_stack_depth;
    // Capture is the expensive part (per-cell newscr readback);
    // it runs only when publish is active, so toggle-off redraws
    // pay one mode compare. Change-hash gating lives in
    // publish_ui, mode dedup in publish_mode.
    capture_and_publish( adaptor_stack_depth );
}

void hook_ui_publish_current()
{
    capture_and_publish( g_last_adaptor_depth );
}

} // namespace voxel_ipc

// Hook H3/H4 entry point (global, one line at each hook site;
// declared in voxel_real_adapter.h).
void voxel_ipc_hook_send_boundary()
{
    if( !voxel_ipc::hook_frontend_active() ) { return; }
    const tripoint_bub_ms pos = get_avatar().pos_bub( get_map() );
    voxel_ipc::hook_send_boundary( pos.x(), pos.y(), pos.z() );
    // F0: a forced UI republish pending at a boundary (ack /
    // style / resize / resync consumed in the poll above) captures
    // here. The steady-state publish point is H9; capturing at
    // every boundary as well would double the readback cost for a
    // hash-identical grid. F5 HUD publish revisits this.
    if( voxel_ipc::hook_ui_force_pending() ) {
        voxel_ipc::hook_ui_publish_current();
    }
}
