// CDDA Voxel Frontend -- hook glue, game side.
// See voxel_hooks.h for why this TU exists.
// Includes game headers (which reach upstream's flatbuffers 1.12.0)
// and therefore must NOT include voxel_frontend.h / the generated
// IPC header (flatbuffers 24.3.25; guard collision).
#include "voxel_hooks.h"

#include "avatar.h" // get_avatar()
#include "map.h" // get_map()
#include "voxel_real_adapter.h"

namespace voxel_ipc
{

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

} // namespace voxel_ipc

// Hook H3/H4 entry point (global, one line at each hook site;
// declared in voxel_real_adapter.h).
void voxel_ipc_hook_send_boundary()
{
    if( !voxel_ipc::hook_frontend_active() ) { return; }
    const tripoint_bub_ms pos = get_avatar().pos_bub( get_map() );
    voxel_ipc::hook_send_boundary( pos.x(), pos.y(), pos.z() );
}
