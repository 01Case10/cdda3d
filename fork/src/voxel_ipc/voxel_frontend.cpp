// CDDA Voxel Frontend — Phase 3 frontend singleton. See voxel_frontend.h.
#include "voxel_frontend.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "voxel_ui_exporter.h"

namespace voxel_ipc
{
namespace ipc = cdda::ipc;
namespace
{
bool g_requested = false;
std::string g_path = "/tmp/cdda-voxel.sock";
uint64_t now_ms()
{
    return static_cast<uint64_t>( std::chrono::duration_cast<std::chrono::milliseconds>(
               std::chrono::steady_clock::now().time_since_epoch() ).count() );
}
bool env_flag( const char *name )
{
    const char *v = std::getenv( name );
    return v != nullptr && std::strcmp( v, "1" ) == 0;
}
} // namespace

bool frontend_requested() { return g_requested; }
void set_frontend_requested( const std::string &ipc_path )
{
    g_requested = true;
    if( !ipc_path.empty() ) { g_path = ipc_path; }
}
const std::string &frontend_ipc_path() { return g_path; }

Frontend &Frontend::instance()
{
    static Frontend f;
    return f;
}

void Frontend::reset_session_state()
{
    started_ = false;
    hello_sent_ = false;
    ack_received_ = false;
    handshaken_ = false;
    client_accepted_ = false;
    version_mismatch_ = false;
    screen_width_ = 0;
    screen_height_ = 0;
    dpi_ = 0.0f;
    engine_version_.clear();
    capabilities_.clear();
    ui_publish_requested_ = false;
    global_style_ = UiMenuStyle::Classic;
    style_overrides_.clear();
    ui_shm_.close();
    ui_force_publish_ = false;
    ui_has_hash_ = false;
    ui_last_hash_ = 0;
    ui_last_grid_ = UiGridFrame{};
}

void Frontend::enable( IGameAdapter &adapter, std::string socket_path )
{
    adapter_ = &adapter;
    path_ = std::move( socket_path );
    exp_ = std::make_unique<Exporter>( adapter );
    reset_session_state();
    // Developer override, read once at enable (plan §2.4). Default
    // off; with it unset and no capability+request, UI publish is
    // inert and no shm file is ever created.
    env_ui_publish_ = env_flag( "CDDA_VOXEL_UI_PUBLISH" );
    enabled_ = true;
    hb_.last_seen_ms = hb_.last_ping_ms = now_ms();
}

void Frontend::disable()
{
    if( started_ ) {
        ipc::MessageUnion m;
        ipc::ShutdownT sd; sd.reason = "game exiting"; m.Set( sd );
        // best effort: queue + one flush attempt, never block on exit
        outbox_.push( frame_message( m ), false );
        server_.flush( outbox_ );
    }
    server_.close();
    enabled_ = false;
    reset_session_state();
}

bool Frontend::has_capability( const std::string &tag ) const
{
    return std::find( capabilities_.begin(), capabilities_.end(), tag ) !=
           capabilities_.end();
}

bool Frontend::ui_publish_active() const
{
    if( !enabled_ || !ack_received_ ) { return false; }
    if( env_ui_publish_ ) { return true; } // [AD] override, see header
    return has_capability( "ui-publish-v1" ) &&
           has_capability( "ui-shm-v1" ) && ui_publish_requested_;
}

UiMenuStyle Frontend::effective_style( const std::string &menu_id ) const
{
    for( const auto &ov : style_overrides_ ) {
        if( ov.first == menu_id ) { return ov.second; }
    }
    return global_style_;
}

void Frontend::handle_peer_message( const ipc::MessageUnion &m )
{
    if( !enabled_ ) { return; } // Shutdown earlier in this drain
    hb_.note_seen( now_ms() );
    switch( m.type ) {
        case ipc::Message_HelloAck: {
            const auto *ack = m.AsHelloAck();
            if( ack == nullptr ) { break; }
            if( ack->protocol_version != kProtocolVersion ) {
                // Clean stop, not the old stall-forever: the ack is
                // consumed here, so waiting would never recover.
                std::fprintf( stderr,
                              "voxel_ipc: protocol version mismatch: engine %u, "
                              "fork %u -- frontend disabled\n",
                              ack->protocol_version, kProtocolVersion );
                version_mismatch_ = true;
                break;
            }
            const bool was_acked = ack_received_;
            screen_width_ = ack->screen_width;
            screen_height_ = ack->screen_height;
            dpi_ = ack->dpi;
            engine_version_ = ack->engine_version;
            capabilities_ = ack->capabilities;
            ack_received_ = true;
            if( !was_acked ) {
                // Idle-connect fix (plan §2.3): an engine connecting
                // to an already-drawn idle menu gets UI without a
                // keypress -- reset the hash and force one publish
                // at the next capture point (H6 slice / H9 / boundary).
                ui_has_hash_ = false;
                ui_force_publish_ = true;
            }
            break;
        }
        case ipc::Message_Input:
            // Input racing the handshake is queued, not dropped.
            input_.enqueue( *m.AsInput() );
            break;
        case ipc::Message_Ping: {
            ipc::MessageUnion pong;
            auto p = ipc::PongT{};
            p.nonce = m.AsPing()->nonce;
            p.sent_ms = now_ms();
            pong.Set( std::move( p ) );
            outbox_.push( frame_message( pong ), false );
            break;
        }
        case ipc::Message_UiStyleRequest: {
            const auto *req = m.AsUiStyleRequest();
            if( req == nullptr ) { break; }
            ui_publish_requested_ = req->ui_publish;
            global_style_ = static_cast<UiMenuStyle>( req->global_style );
            style_overrides_.clear();
            for( const auto &ov : req->overrides ) {
                if( ov ) {
                    style_overrides_.emplace_back(
                        ov->menu_id, static_cast<UiMenuStyle>( ov->style ) );
                }
            }
            // Style/gating changed: what seats may differ even with
            // an identical grid -- reset and republish current UI.
            ui_has_hash_ = false;
            ui_force_publish_ = true;
            break;
        }
        case ipc::Message_Resize: {
            const auto *rz = m.AsResize();
            if( rz == nullptr ) { break; }
            screen_width_ = rz->width;
            screen_height_ = rz->height;
            dpi_ = rz->dpi;
            // The shm geometry is grid-derived (cols/rows x cell),
            // not screen-derived, so no store recreate here: a
            // terminal resize changes the next capture's size and
            // publish_ui recreates the store then. Force a
            // republish so the engine re-reads geometry/dirty.
            ui_has_hash_ = false;
            ui_force_publish_ = true;
            break;
        }
        case ipc::Message_ResyncRequest:
            // Fresh Snapshot at the next send boundary (same epoch,
            // next seq -- Exporter::force_resync) + UI republish.
            if( exp_ ) { exp_->force_resync(); }
            ui_has_hash_ = false;
            ui_force_publish_ = true;
            break;
        case ipc::Message_Shutdown:
            disable();
            break;
        default:
            // PickResult / VideoState / unknown union members:
            // ignored (F12 look-pick and video echo are later
            // slices; old-reader tolerance is the protocol rule).
            break;
    }
}

bool Frontend::handshake_done()
{
    if( handshaken_ ) { return true; }
    if( !started_ ) {
        if( !server_.listen_on( path_ ) ) { return false; }
        started_ = true;
    }
    if( !server_.accept_client() ) { return false; }
    if( !client_accepted_ ) {
        client_accepted_ = true;
        // New accept (first connect or reconnect after re-enable):
        // the peer has no UI frame yet, whatever we last published
        // to a previous peer.
        ui_has_hash_ = false;
        ui_force_publish_ = true;
    }
    if( !hello_sent_ ) {
        // Send Hello exactly once; the ack is polled for on later
        // boundaries / input-hook polls. (Resending Hello every
        // boundary until the ack landed was the pre-integration shape:
        // the ack cannot arrive in the same instant Hello is flushed.)
        ipc::MessageUnion hello;
        hello.Set( exp_->build_hello() );
        outbox_.push( frame_message( hello ), false );
        server_.flush( outbox_ );
        hello_sent_ = true;
        return false;
    }
    if( !ack_received_ ) {
        bool alive = server_.poll_input( [this]( const ipc::MessageUnion & m ) {
            handle_peer_message( m );
        } );
        if( !alive ) { disable(); return false; }
        if( version_mismatch_ ) { disable(); return false; }
        if( !enabled_ ) { return false; } // Shutdown during handshake
        if( !ack_received_ ) { return false; }
    }
    if( !adapter_->defs_ready() ) { return false; } // data still loading
    ipc::MessageUnion defs;
    defs.Set( exp_->build_tiledefs() );
    outbox_.push( frame_message( defs ), false );
    server_.flush( outbox_ );
    hb_.note_seen( now_ms() );
    hb_.last_ping_ms = now_ms();
    handshaken_ = true;
    return true;
}

bool Frontend::poll_peer()
{
    if( !enabled_ ) { return false; }
    if( !handshake_done() ) { return enabled_; }
    bool alive = server_.poll_input( [this]( const ipc::MessageUnion & m ) {
        handle_peer_message( m );
    } );
    if( !alive ) { disable(); return false; }
    if( version_mismatch_ ) { disable(); return false; }
    if( enabled_ ) { server_.flush( outbox_ ); } // Pongs queued above
    return enabled_;
}

bool Frontend::publish_ui( const UiGridFrame &grid,
                           const UiMenuData *menu,
                           const UiHudData *hud )
{
    if( !ui_publish_active() || !grid.valid() ) { return false; }
    // Style gating (plan §2.4): MenuView only for an
    // effectively-Modern surface, HudView iff global Modern.
    const UiMenuData *send_menu =
        ( menu != nullptr &&
          effective_style( menu->menu_id ) == UiMenuStyle::Modern ) ? menu : nullptr;
    const UiHudData *send_hud =
        ( hud != nullptr && global_style_ == UiMenuStyle::Modern ) ? hud : nullptr;
    const uint64_t hash = ui_publish_hash( grid, send_menu, send_hud );
    if( !ui_force_publish_ && ui_has_hash_ && hash == ui_last_hash_ ) {
        return true; // unchanged: no shm rewrite, no traffic
    }
    std::vector<uint8_t> pixels;
    uint32_t width = 0, height = 0;
    if( !rasterise_ui_grid( grid, pixels, width, height ) ) { return false; }
    if( !ui_shm_.is_open() || ui_shm_.width() != width ||
        ui_shm_.height() != height ) {
        // Geometry fixed per store generation; a size change is a
        // recreate at the same path (Rust resize semantics). This
        // is the first moment the shm file can appear -- never
        // while publish is off.
        if( !ui_shm_.open( path_ + ".ui-shm", width, height ) ) {
            return false; // drop the triple; hash untouched, retry later
        }
    }
    // Dirty rect: cell bbox vs the last published grid; full frame
    // on first publish, geometry change, or a forced republish
    // (the engine may have reopened the store).
    int32_t dx = 0, dy = 0;
    int32_t dw = static_cast<int32_t>( width );
    int32_t dh = static_cast<int32_t>( height );
    if( !ui_force_publish_ && ui_last_grid_.valid() &&
        ui_last_grid_.cols == grid.cols && ui_last_grid_.rows == grid.rows ) {
        int min_x = grid.cols, min_y = grid.rows, max_x = -1, max_y = -1;
        for( int y = 0; y < grid.rows; y++ ) {
            for( int x = 0; x < grid.cols; x++ ) {
                const size_t i = static_cast<size_t>( y ) * grid.cols + x;
                if( grid.cells[i] != ui_last_grid_.cells[i] ) {
                    min_x = std::min( min_x, x ); max_x = std::max( max_x, x );
                    min_y = std::min( min_y, y ); max_y = std::max( max_y, y );
                }
            }
        }
        if( max_x >= 0 ) {
            dx = min_x * kUiCellW;
            dy = min_y * kUiCellH;
            dw = ( max_x - min_x + 1 ) * kUiCellW;
            dh = ( max_y - min_y + 1 ) * kUiCellH;
        } else {
            dw = dh = 0; // payload-only change (menu/hud), grid identical
        }
    }
    UiShmFrameInfo info;
    if( !ui_shm_.write_frame( pixels.data(), pixels.size(), dx, dy, dw, dh, info ) ) {
        return false; // store-write failure drops the whole triple
    }
    // Wire order Hud -> Menu -> UiFrame (pairing invariant).
    bool dropped_delta = false;
    if( send_hud != nullptr ) {
        dropped_delta |= outbox_.push( frame_ui_hud( *send_hud ), false ) ==
                         BoundedOutbox::Push::DroppedDelta;
    }
    if( send_menu != nullptr ) {
        dropped_delta |= outbox_.push( frame_ui_menu( *send_menu ), false ) ==
                         BoundedOutbox::Push::DroppedDelta;
    }
    dropped_delta |= outbox_.push( frame_ui_frame( info, grid.menu_active ), false ) ==
                     BoundedOutbox::Push::DroppedDelta;
    if( dropped_delta && exp_ ) {
        // UI frames are control-class and evict queued deltas under
        // pressure; the seq gap that creates is recovered by resync.
        exp_->force_resync();
    }
    server_.flush( outbox_ );
    ui_last_hash_ = hash;
    ui_has_hash_ = true;
    ui_force_publish_ = false;
    ui_last_grid_ = grid;
    ui_publish_count_++;
    return true;
}

void Frontend::send_snapshot( const ViewSpec &view )
{
    ipc::MessageUnion m;
    m.Set( exp_->build_snapshot( view ) );
    outbox_.push( frame_message( m ), false ); // snapshots evict deltas, never drop
}

void Frontend::send_delta()
{
    ipc::MessageUnion m;
    m.Set( exp_->build_delta() );
    if( outbox_.push( frame_message( m ), true ) == BoundedOutbox::Push::DroppedDelta ) {
        // Test 3.17 policy: drop the delta, force resync via new epoch.
        exp_->force_resync();
    }
}

void Frontend::on_send_boundary( const ViewSpec &view )
{
    if( !enabled_ ) { return; }
    // Drain first (F0 heartbeat fix): pings queued in the socket
    // buffer during a >3s menu block must count as liveness before
    // the timeout check, or the frontend disables itself at the
    // next boundary with a live peer. Previously the check ran
    // before poll_peer().
    if( !poll_peer() ) { return; }
    // Heartbeat timeout applies only once a peer has handshaken: the
    // engine may connect long after enable() (main menu, world load),
    // and timing out before first contact would kill the frontend
    // before it ever served a frame.
    if( handshaken_ && hb_.timed_out( now_ms() ) ) {
        disable(); // peer dead: clean frontend shutdown, game continues headless-safe
        return;
    }
    if( !handshaken_ ) { return; }
    const uint64_t now = now_ms();
    if( exp_->needs_snapshot() ) {
        send_snapshot( view );
    } else {
        send_delta();
    }
    // Phase 10: a due environment update that did not ride the
    // snapshot/delta above goes out as a standalone message.
    if( auto env = exp_->build_environment_update() ) {
        ipc::MessageUnion m;
        m.Set( std::move( *env ) );
        outbox_.push( frame_message( m ), false );
    }
    if( hb_.should_ping( now ) ) {
        ipc::MessageUnion ping;
        auto p = ipc::PingT{};
        p.nonce = exp_->seq() + 1;
        p.sent_ms = now;
        ping.Set( std::move( p ) );
        outbox_.push( frame_message( ping ), false );
        hb_.last_ping_ms = now;
    }
    server_.flush( outbox_ );
}

} // namespace voxel_ipc
