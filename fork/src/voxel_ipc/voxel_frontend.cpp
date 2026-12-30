// CDDA Voxel Frontend — Phase 3 frontend singleton. See voxel_frontend.h.
#include "voxel_frontend.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "voxel_ui_chargen.h" // F3 dispatch translation
#include "voxel_ui_exporter.h"
#include "voxel_ui_main_menu.h" // F1 dispatch translation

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
bool ui_debug()
{
    static const bool on = env_flag( "CDDA_VOXEL_UI_DEBUG" );
    return on;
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
    burst_active_ = false;
    // F1: the surface registry + phase deliberately survive a
    // session reset -- they are game state, and a reconnect at
    // an idle main menu must republish Modern with no keypress.
    ui_last_mode_sent_ = -1;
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
                // Mode likewise: this peer has heard no mode yet.
                ui_has_hash_ = false;
                ui_force_publish_ = true;
                ui_last_mode_sent_ = -1;
            }
            break;
        }
        case ipc::Message_Input: {
            const ipc::InputT *in = m.AsInput();
            if( in == nullptr ) { break; }
            // F1 (plan §3): menu-action:<id> Text is intercepted
            // BEFORE InputInjector -- queued as text it would be
            // typed literally into whatever surface is open
            // (chargen name entry is the F3 case). Unknown ids
            // are dropped by dispatch, never injected.
            static const std::string kMenuAction = "menu-action:";
            if( in->kind == ipc::InputKind_Text &&
                in->text.compare( 0, kMenuAction.size(), kMenuAction ) == 0 ) {
                dispatch_menu_action( in->text.substr( kMenuAction.size() ) );
                break;
            }
            // Input racing the handshake is queued, not dropped.
            input_.enqueue( *in );
            break;
        }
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

void Frontend::register_surface( const std::string &key,
                                 const UiMenuData &menu,
                                 const UiDispatchState &dispatch,
                                 bool pre_world_only )
{
    if( ui_debug() ) {
        std::fprintf( stderr, "[voxel-ui] register %s surfaces=%zu\n",
                      key.c_str(), surfaces_.size() );
    }
    if( key == "chargen" ) {
        // F3: worldgen/pick-world exited before chargen
        // starts; a stale underlying entry must never seat
        // over chargen on a transient depth change.
        surfaces_.erase(
            std::remove_if( surfaces_.begin(), surfaces_.end(),
        []( const SurfaceEntry & e ) {
            return e.key == "worldgen" || e.key == "pick-world";
        } ),
        surfaces_.end() );
    }
    for( size_t i = 0; i < surfaces_.size(); ++i ) {
        SurfaceEntry &e = surfaces_[i];
        if( e.key == key ) {
            // Update in place, position preserved: underlying
            // surfaces re-register beneath prompts every redraw
            // and must not steal the seat (see header).
            // Rebind at next publish: adaptor depth oscillates
            // within one surface (chargen scenario redraws at
            // depth 4 and 3), and a stale bound depth pops a
            // live surface on the shallower publish. A surface
            // that exited simply stops re-registering, so the
            // pop rule still fires for it.
            e.bound_depth = -1;
            e.menu = menu;
            e.dispatch = dispatch;
            e.pre_world_only = pre_world_only;
            // Overlay surfaces (prompt/text/picker) re-open
            // over whatever base surface registered since
            // their last use (e.g. the Begin query_yn over
            // chargen, with a stale worldgen-finish prompt
            // entry beneath it): move to top. Base surfaces
            // re-registering beneath an overlay stay put.
            if( key == "prompt" || key == "text-input" ||
                key == "chargen-picker" ) {
                SurfaceEntry moved = std::move( surfaces_[i] );
                surfaces_.erase( surfaces_.begin() +
                                 static_cast<long>( i ) );
                surfaces_.push_back( std::move( moved ) );
            }
            return;
        }
    }
    SurfaceEntry e;
    e.key = key;
    e.menu = menu;
    e.dispatch = dispatch;
    e.pre_world_only = pre_world_only;
    surfaces_.push_back( std::move( e ) );
}

void Frontend::register_main_menu( const UiMenuData &menu, int tab,
                                   int sub_cursor, int sub_count )
{
    UiDispatchState dispatch;
    dispatch.cursor = sub_cursor;
    dispatch.count = sub_count;
    dispatch.page = tab; // not used by main-menu dispatch
    // F3: reaching the main menu ends any chargen session
    // (quit abort or finished-and-quit); drop its surfaces
    // so the scoped picker gate cannot fire on a later
    // non-chargen uilist.
    surfaces_.erase(
        std::remove_if( surfaces_.begin(), surfaces_.end(),
    []( const SurfaceEntry & e ) {
        return e.key == "chargen" || e.key == "chargen-picker";
    } ),
    surfaces_.end() );
    register_surface( "main-menu", menu, dispatch, true );
    ui_in_world_ = false; // pre-world phase until a send boundary
}

bool Frontend::surface_registered( const std::string &key ) const
{
    for( const SurfaceEntry &e : surfaces_ ) {
        if( e.key == key ) { return true; }
    }
    return false;
}

bool Frontend::main_menu_registered() const
{
    for( const SurfaceEntry &e : surfaces_ ) {
        if( e.key == "main-menu" ) { return true; }
    }
    return false;
}

std::vector<std::string> Frontend::surface_keys() const
{
    std::vector<std::string> keys;
    for( const SurfaceEntry &e : surfaces_ ) { keys.push_back( e.key ); }
    return keys;
}

namespace
{
// Parse "<prefix><int>" ids; -1 when the shape does not match.
int parse_id_index( const std::string &id, const std::string &prefix )
{
    if( id.compare( 0, prefix.size(), prefix ) != 0 ) { return -1; }
    try {
        size_t used = 0;
        const int v = std::stoi( id.substr( prefix.size() ), &used );
        return used == id.size() - prefix.size() ? v : -1;
    } catch( ... ) {
        return -1;
    }
}
// Parse "wg-slider-<i>-minus|plus" (engine inline steppers).
bool parse_slider_stepper( const std::string &id, int &slider, int &dir )
{
    static const std::string kPrefix = "wg-slider-";
    if( id.compare( 0, kPrefix.size(), kPrefix ) != 0 ) { return false; }
    const std::string rest = id.substr( kPrefix.size() );
    const size_t dash = rest.rfind( '-' );
    if( dash == std::string::npos ) { return false; }
    const std::string tail = rest.substr( dash + 1 );
    if( tail != "minus" && tail != "plus" ) { return false; }
    slider = parse_id_index( rest.substr( 0, dash ), "" );
    dir = tail == "minus" ? -1 : 1;
    return slider >= 0;
}
// Parse "cg-stat-<i>-minus|plus" / "cg-skill-<i>-minus|plus"
// (engine inline steppers on chargen rows).
bool parse_cg_stepper( const std::string &id, int &index, int &dir )
{
    std::string rest;
    if( id.compare( 0, 8, "cg-stat-" ) == 0 ) {
        rest = id.substr( 8 );
    } else if( id.compare( 0, 9, "cg-skill-" ) == 0 ) {
        rest = id.substr( 9 );
    } else {
        return false;
    }
    const size_t dash = rest.rfind( '-' );
    if( dash == std::string::npos ) { return false; }
    const std::string tail = rest.substr( dash + 1 );
    if( tail != "minus" && tail != "plus" ) { return false; }
    index = parse_id_index( rest.substr( 0, dash ), "" );
    dir = tail == "minus" ? -1 : 1;
    return index >= 0;
}
} // namespace

void Frontend::dispatch_menu_action( const std::string &id )
{
    // Key translation only (D6=A): every id maps to keys the
    // upstream loop already understands; unknown ids and
    // clicks for a surface that is not seated drop. The
    // seated surface is the registry top at the last publish
    // (bound depth == last depth); a click racing a surface
    // change therefore drops instead of confirming blindly.
    std::vector<int32_t> keys;
    std::vector<ChargenKey> ckeys; // F3: modifiers ride along
    const SurfaceEntry *top =
        surfaces_.empty() ? nullptr : &surfaces_.back();
    const bool seated = top != nullptr && top->key == seated_key_ &&
                        top->bound_depth == ui_last_depth_ &&
                        ( !top->pre_world_only || !ui_in_world_ );
    if( seated ) {
        const UiDispatchState &st = top->dispatch;
        if( top->key == "main-menu" ) {
            keys = main_menu_item_click_keys(
                       st.cursor, parse_id_index( id, "rem-menu-item-" ),
                       st.count );
        } else if( top->key == "pick-world" ) {
            const int row = parse_id_index( id, "wg-pick-row-" );
            const int page = parse_id_index( id, "wg-pick-page-" );
            if( row >= 0 ) {
                keys = pick_world_click_keys( st, row );
            } else if( page >= 0 ) {
                keys = pick_world_page_keys( st, page );
            }
        } else if( top->key == "worldgen" ) {
            int slider = -1, dir = 0;
            if( id == "wg-name" ) {
                keys = worldgen_row_click_keys( st, 0, true );
            } else if( id == "wg-action-finish" ) {
                keys = worldgen_row_click_keys( st, st.sliders + 1, true );
            } else if( id == "wg-action-reset" ) {
                keys = worldgen_row_click_keys( st, st.sliders + 2, true );
            } else if( id == "wg-action-randomize" ) {
                keys = worldgen_row_click_keys( st, st.sliders + 3, true );
            } else if( id == "wg-create" ) {
                keys = { 'f' }; // FINALIZE; query_yn still gates
            } else if( id == "wg-reset" ) {
                keys = { 'r' }; // RESET; query_yn still gates
            } else if( id == "wg-slider-minus" || id == "wg-slider-plus" ) {
                // Detail steppers act on the cursor slider row.
                keys = worldgen_slider_stepper_keys(
                           st, st.cursor - 1, id == "wg-slider-minus" ? -1 : 1 );
            } else if( parse_slider_stepper( id, slider, dir ) ) {
                keys = worldgen_slider_stepper_keys( st, slider, dir );
            } else if( id == "wg-tab-cities" || id == "wg-tab-monsters" ||
                       id == "wg-tab-items" || id == "wg-search" ) {
                keys = { 's' }; // advanced: Classic grid fallback [AD]
            } else if( id == "wg-tab-mods" ) {
                keys = { 'm' }; // mod manager: grid fallback [AD]
            } else {
                const int row = parse_id_index( id, "wg-slider-" );
                if( row >= 0 ) { // slider row: select only (sim shape)
                    keys = worldgen_row_click_keys( st, row + 1, false );
                }
                // wg-tab-world: already here; drops as no-op below.
            }
        } else if( top->key == "prompt" ) {
            keys = prompt_option_click_keys(
                       st, parse_id_index( id, "prompt-opt-" ) );
        } else if( top->key == "chargen" ) {
            // F3: cg-* ids translate to the keys the upstream
            // chargen loop already understands (tab jumps
            // computed from the registered tab at click time,
            // row clicks are cursor repeats, steppers are
            // Left/Right). Buttons with action_keys never
            // arrive here; disabled/no-key-path ids drop.
            const int row = parse_id_index( id, "cg-row-" );
            int index = -1, dir = 0;
            if( row >= 0 ) {
                ckeys = chargen_row_click_keys( st, row );
            } else if( parse_cg_stepper( id, index, dir ) ) {
                ckeys = chargen_stepper_keys( st, index, dir );
            } else {
                ckeys = chargen_action_keys( st, id );
            }
        } else if( top->key == "chargen-picker" ) {
            if( id == "cg-pick-choose" ) {
                ckeys = { { kWireKeyEnter, 0 } };
            } else if( id == "cg-pick-cancel" ) {
                ckeys = { { kWireKeyEscape, 0 } };
            } else {
                ckeys = chargen_picker_row_click_keys(
                            st, parse_id_index( id, "cg-pick-row-" ) );
            }
        }
        // text-input: Confirm/Cancel carry action_keys, so no
        // menu-action ids exist for it; anything else drops.
    }
    if( ui_debug() ) {
        std::fprintf( stderr,
                      "[voxel-ui] dispatch %s seated=%d top=%s bound=%d last_depth=%d keys=%zu ckeys=%zu\n",
                      id.c_str(), seated ? 1 : 0,
                      top ? top->key.c_str() : "-",
                      top ? top->bound_depth : -99, ui_last_depth_,
                      keys.size(), ckeys.size() );
    }
    if( keys.empty() && ckeys.empty() ) {
        ui_dispatch_dropped_++;
        return;
    }
    for( int32_t code : keys ) {
        QueuedInput q;
        q.kind = QueuedInput::Kind::KeyCode;
        q.code = code;
        q.pressed = true;
        input_.push( q );
    }
    for( const ChargenKey &ck : ckeys ) {
        QueuedInput q;
        q.kind = QueuedInput::Kind::KeyCode;
        q.code = ck.code;
        q.modifiers = ck.modifiers;
        q.pressed = true;
        input_.push( q );
    }
    burst_active_ = true;
    burst_start_ms_ = now_ms();
    ui_dispatch_count_++;
}

bool Frontend::drain_peer()
{
    bool alive = server_.poll_input( [this]( const ipc::MessageUnion & m ) {
        handle_peer_message( m );
    } );
    if( !alive ) { disable(); return false; }
    if( version_mismatch_ ) { disable(); return false; }
    if( enabled_ ) { server_.flush( outbox_ ); } // Pongs queued above
    return enabled_;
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
        // to a previous peer. Same for mode.
        ui_has_hash_ = false;
        ui_force_publish_ = true;
        ui_last_mode_sent_ = -1;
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
    if( !handshake_done() ) {
        // F1 pre-world: after HelloAck the peer may sit at the
        // main menu / chargen for minutes before defs_ready()
        // lets TileDefs go out. Input, UiStyleRequest and Ping
        // must still drain in that window -- it is exactly when
        // Modern main-menu clicks arrive. (Before F1 this path
        // returned without polling, so engine input queued in
        // the socket until the world started.)
        if( ack_received_ && enabled_ ) { return drain_peer(); }
        return enabled_;
    }
    return drain_peer();
}

bool Frontend::publish_ui( const UiGridFrame &grid,
                           const UiMenuData *menu,
                           const UiHudData *hud )
{
    if( !ui_publish_active() || !grid.valid() ) { return false; }
    ui_last_depth_ = grid.adaptor_stack_depth;
    // F1 burst suppression (plan §3/§6.4): a translated click's
    // synthetic keys are still queued -- defer publish so the
    // intermediate cursor positions do not each republish. The
    // burst ends when the queue drains (the final redraw then
    // publishes once); 250 ms fallback publishes regardless so
    // a stuck queue can never wedge publish [AD]. A user key
    // interleaved mid-burst is not swallowed: it queues behind
    // the burst and its redraw publishes after the drain.
    if( burst_active_ ) {
        if( input_.empty() ) {
            burst_active_ = false;
        } else if( now_ms() - burst_start_ms_ < 250 ) {
            ui_force_publish_ = true; // publish on drain even if hash-equal
            return true; // deferred, not dropped
        } else {
            burst_active_ = false; // 250 ms fallback [AD]
        }
    }
    // Surface registry (F1/F2): pop surfaces whose bound
    // depth is deeper than the current stack (they exited;
    // the underlying surface's redraw is this publish), then
    // seat the top surface when its bound depth matches.
    // A fresh surface binds to the current depth at its
    // first publish. Deeper than bound = an unregistered
    // sub-flow is open: grid-only publish, Classic fallback
    // (D3=B), and the UiFrame clears the seated Modern menu.
    // Known limitation [AD]: nested surfaces of the SAME key
    // (query_popup over query_popup) share one entry; the
    // inner payload replaces the outer until it exits and
    // the outer loop re-registers. Sequential chains (the
    // destructive-confirm shape) are exact.
    while( !surfaces_.empty() &&
           surfaces_.back().bound_depth > grid.adaptor_stack_depth ) {
        if( ui_debug() ) {
            std::fprintf( stderr,
                          "[voxel-ui] publish depth=%d pop %s bound=%d\n",
                          grid.adaptor_stack_depth,
                          surfaces_.back().key.c_str(),
                          surfaces_.back().bound_depth );
        }
        surfaces_.pop_back();
    }
    if( ui_debug() ) {
        std::fprintf( stderr,
                      "[voxel-ui] publish depth=%d surfaces=%zu top=%s bound=%d\n",
                      grid.adaptor_stack_depth, surfaces_.size(),
                      surfaces_.empty() ? "-" : surfaces_.back().key.c_str(),
                      surfaces_.empty() ? -99 : surfaces_.back().bound_depth );
    }
    seated_key_.clear();
    if( menu == nullptr && !surfaces_.empty() ) {
        SurfaceEntry &top = surfaces_.back();
        if( top.bound_depth < 0 ) {
            top.bound_depth = grid.adaptor_stack_depth;
        }
        if( top.bound_depth == grid.adaptor_stack_depth &&
            ( !top.pre_world_only || !ui_in_world_ ) ) {
            menu = &top.menu;
            seated_key_ = top.key;
        }
    }
    // Mode signalling (plan §3): a seated surface owns input.
    // Pre-world, any stacked surface (depth >= 2) is UiInput
    // (main menu and its grid-fallback sub-flows alike).
    // In-world with nothing seated keeps the F0 depth
    // heuristic until F5's HUD registry.
    UiGridFrame effective = grid;
    if( !seated_key_.empty() ) {
        effective.menu_active = true;
    } else if( !ui_in_world_ ) {
        effective.menu_active = grid.adaptor_stack_depth >= 2;
    }
    // Style gating (plan §2.4): MenuView only for an
    // effectively-Modern surface, HudView iff global Modern.
    const UiMenuData *send_menu =
        ( menu != nullptr &&
          effective_style( menu->menu_id ) == UiMenuStyle::Modern ) ? menu : nullptr;
    const UiHudData *send_hud =
        ( hud != nullptr && global_style_ == UiMenuStyle::Modern ) ? hud : nullptr;
    const uint64_t hash = ui_publish_hash( effective, send_menu, send_hud );
    if( !ui_force_publish_ && ui_has_hash_ && hash == ui_last_hash_ ) {
        return true; // unchanged: no shm rewrite, no traffic
    }
    std::vector<uint8_t> pixels;
    uint32_t width = 0, height = 0;
    if( !rasterise_ui_grid( effective, pixels, width, height ) ) { return false; }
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
        ui_last_grid_.cols == effective.cols && ui_last_grid_.rows == effective.rows ) {
        int min_x = effective.cols, min_y = effective.rows, max_x = -1, max_y = -1;
        for( int y = 0; y < effective.rows; y++ ) {
            for( int x = 0; x < effective.cols; x++ ) {
                const size_t i = static_cast<size_t>( y ) * effective.cols + x;
                if( effective.cells[i] != ui_last_grid_.cells[i] ) {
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
    dropped_delta |= outbox_.push( frame_ui_frame( info, effective.menu_active ), false ) ==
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
    ui_last_grid_ = effective;
    ui_publish_count_++;
    // The grid frame carried the mode: record it so the
    // mode-only path does not resend the same fact.
    ui_last_mode_sent_ = effective.menu_active ? 1 : 0;
    return true;
}

bool Frontend::publish_mode( bool menu_active )
{
    if( !enabled_ || !ack_received_ || !has_capability( "ui-mode-v1" ) ) {
        return false;
    }
    const int mode = menu_active ? 1 : 0;
    if( mode == ui_last_mode_sent_ ) {
        if( !ui_publish_active() ) {
            ui_force_publish_ = false; // mode was the whole payload
        }
        return true; // peer already current: no traffic
    }
    bool dropped_delta =
        outbox_.push( frame_ui_mode_only( menu_active ), false ) ==
        BoundedOutbox::Push::DroppedDelta;
    if( dropped_delta && exp_ ) {
        exp_->force_resync(); // same control-class rule as publish_ui
    }
    server_.flush( outbox_ );
    ui_last_mode_sent_ = mode;
    if( !ui_publish_active() ) {
        // The forced-republish flag exists to seat a grid; with
        // grid publish off the mode was the whole payload, so
        // the force is satisfied -- otherwise the H6 idle slice
        // would re-enter here every 50 ms for the session.
        // Turning publish on re-arms it (UiStyleRequest handler).
        ui_force_publish_ = false;
    }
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
    // F1 phase: a send boundary means in-world (do_turn/game::draw
    // hook). The main-menu surface stops seating; registering it
    // again (quit-to-menu -> opening_screen) flips back.
    ui_in_world_ = true;
    // F3: chargen is over once the world starts; drop its
    // surfaces (picker gate, see register_main_menu).
    surfaces_.erase(
        std::remove_if( surfaces_.begin(), surfaces_.end(),
    []( const SurfaceEntry & e ) {
        return e.key == "chargen" || e.key == "chargen-picker";
    } ),
    surfaces_.end() );
    burst_active_ = false;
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
