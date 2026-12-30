// CDDA Voxel Frontend — Phase 3 frontend singleton: the ONLY object the
// one-line hooks in do_turn.cpp / game.cpp / map.cpp / main.cpp touch.
//
// Lifecycle: main.cpp's --frontend=ipc handler calls enable() with the
// socket path; the first send boundary starts the server, handshakes
// (Hello -> HelloAck -> TileDefs -> Snapshot), then flushes a Delta at
// every boundary. Shutdown (wire message, peer EOF, or heartbeat
// timeout) stops the frontend without touching simulation state.
//
// F0 (fork Modern-UI publish, plan 2026-12-29 §2/§5): publish_ui()
// sends the HudView -> MenuView -> UiFrame triple (grid rasterised
// into <socket>.ui-shm) when -- and only when -- UI publish is
// enabled: HelloAck capabilities "ui-publish-v1" + "ui-shm-v1" AND
// UiStyleRequest.ui_publish, OR the CDDA_VOXEL_UI_PUBLISH=1 env
// override [AD: env alone enables, for development against an
// engine that does not advertise yet]. Default OFF: no shm file is
// created and capture never runs (the H9 hook checks
// ui_publish_active() before capturing).
//
// fp-review fix 1: menu/map MODE is signalled regardless of that
// toggle. publish_mode() sends a mode-only UiFrame (zero-geometry
// sentinel, voxel_ui_exporter.h) on change to any peer
// advertising "ui-mode-v1" -- the engine always does -- so FP
// arrows / WASD / hjkl route raw inside real-game menus in the
// default configuration. Grid publish stays default-off; its
// flip is F14, not this lane.
#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "voxel_exporter.h"
#include "voxel_hooks.h" // frontend_requested/set_frontend_requested decls
#include "voxel_input.h"
#include "voxel_server.h"
#include "voxel_ui_shm.h"
#include "voxel_ui_types.h"
#include "voxel_ui_world.h" // F2 dispatch state

namespace voxel_ipc
{

class Frontend
{
    public:
        static Frontend &instance();

        void enable( IGameAdapter &adapter, std::string socket_path );
        bool enabled() const { return enabled_; }
        void disable();

        // Hook entry points (all no-ops when disabled).
        void on_send_boundary( const ViewSpec &view ); // do_turn exit + draw redraw
        void on_invalidate_map_cache( int z ) { if( exp_ ) { exp_->mark_dirty_z( z ); } }
        void on_seen_dirty( int x, int y, int z ) { if( exp_ ) { exp_->mark_dirty_tile( x, y, z ); } }
        void on_transparency_dirty( int z ) { if( exp_ ) { exp_->mark_dirty_z( z ); } }
        void on_map_shift() { if( exp_ ) { exp_->on_map_shift(); } }
        void on_creatures_changed() { if( exp_ ) { exp_->mark_entities_dirty(); } }
        void on_vehicles_changed() { if( exp_ ) { exp_->mark_vehicles_dirty(); } }

        // Drain peer messages into the input queue (Input/Ping/Shutdown,
        // plus F0: UiStyleRequest/Resize/ResyncRequest), driving the
        // handshake if it has not completed yet. Called at send
        // boundaries and from the H6 input hook, which is what lets
        // engine input wake a game blocked waiting for a key. Returns
        // false when the peer is gone (frontend disabled).
        bool poll_peer();

        InputInjector &input() { return input_; }
        Exporter *exporter() { return exp_.get(); }
        bool peer_alive( uint64_t now_ms ) const { return !hb_.timed_out( now_ms ); }

        // --- F0 UI publish ---
        // True when capture+publish should run: frontend enabled,
        // HelloAck received (UI keys off ack_received_, not
        // handshaken_ -- TileDefs wait for defs, the main menu does
        // not; plan §2.3), and the gating above satisfied.
        bool ui_publish_active() const;
        // A forced republish is pending (ack transition / reconnect,
        // UiStyleRequest, Resize, ResyncRequest): the next capture
        // point (H9 redraw, H6 idle slice, send boundary) must
        // capture and publish even if the grid hash is unchanged.
        bool ui_force_pending() const { return ui_force_publish_; }
        // Publish one UI triple in wire order Hud -> Menu -> UiFrame.
        // menu/hud may be nullptr (F0 grid-only); a payload whose
        // effective style is Classic is suppressed (MenuView only
        // for effectively-Modern surfaces, HudView iff global
        // Modern -- plan §2.4), and a suppressed/absent payload
        // still pairs: the UiFrame clears the engine slot.
        // Change-hash gated: unchanged payload = no shm rewrite, no
        // traffic. Store-write failure drops the whole triple (no
        // dangling pairing messages) and leaves the hash untouched
        // so the next redraw retries. Returns true when the engine
        // is up to date (published now or already current), false
        // when disabled/gated/invalid/dropped.
        bool publish_ui( const UiGridFrame &grid,
                         const UiMenuData *menu = nullptr,
                         const UiHudData *hud = nullptr );
        uint64_t ui_publish_count() const { return ui_publish_count_; }
        // Surface registry (F1 main menu, generalized F2): the
        // game side registers a surface payload on every redraw
        // of that surface; publish_ui seats the TOP registered
        // surface while the adaptor depth matches the depth it
        // bound at first publish. Deeper = an unregistered
        // sub-flow is open (grid fallback, D3=B); shallower =
        // the surface exited (popped). Re-registering an
        // existing key updates its payload in place WITHOUT
        // moving it to the top -- underlying surfaces redraw
        // (and re-register) beneath prompts, and must not
        // steal the seat. Only a new key pushes on top.
        // pre_world_only surfaces (main menu) additionally
        // require the pre-world phase.
        void register_surface( const std::string &key,
                               const UiMenuData &menu,
                               const UiDispatchState &dispatch,
                               bool pre_world_only = false );
        void register_main_menu( const UiMenuData &menu, int tab,
                                 int sub_cursor, int sub_count );
        bool main_menu_registered() const;
        // F3: is a surface with this key registered? The
        // scoped chargen-picker snapshot (uilist choke
        // point) registers only while "chargen" is present,
        // so non-chargen uilists stay grid fallback (F4).
        bool surface_registered( const std::string &key ) const;
        // Registered surface keys, bottom-to-top (harness).
        std::vector<std::string> surface_keys() const;
        // menu-action dispatch accounting (F1): translated clicks
        // vs dropped (unknown id / surface not top / bad index).
        uint64_t ui_dispatch_count() const { return ui_dispatch_count_; }
        uint64_t ui_dispatch_dropped() const { return ui_dispatch_dropped_; }
        // Outbox delta evictions (plan §6.10 publish-storm meter).
        uint64_t outbox_dropped_deltas() const { return outbox_.dropped_deltas(); }
        // fp-review fix 1: signal menu/map mode on change,
        // independent of ui_publish_active() (see file header).
        // Gated only on enabled + HelloAck + "ui-mode-v1"
        // capability; deduped against the last mode sent by
        // either path (a grid publish also records its mode).
        // Returns true when the peer's mode is current (sent now
        // or already current), false when gated off. No shm file,
        // no capture: one compare per redraw while unchanged.
        bool publish_mode( bool menu_active );
        bool ack_received() const { return ack_received_; }
        bool handshaken() const { return handshaken_; }
        // HelloAck facts (F0: stored, previously discarded).
        uint32_t screen_width() const { return screen_width_; }
        uint32_t screen_height() const { return screen_height_; }
        float dpi() const { return dpi_; }
        const std::string &engine_version() const { return engine_version_; }
        const std::vector<std::string> &capabilities() const { return capabilities_; }
        bool has_capability( const std::string &tag ) const;
        // UiStyleRequest state (engine-owned style, plan §2.4).
        bool ui_publish_requested() const { return ui_publish_requested_; }
        UiMenuStyle global_style() const { return global_style_; }
        UiMenuStyle effective_style( const std::string &menu_id ) const;

    private:
        Frontend() = default;
        bool handshake_done();
        bool drain_peer(); // poll_input + flush; false = peer gone
        void handle_peer_message( const cdda::ipc::MessageUnion &m );
        // F1: menu-action:<id> Text interception (plan §3). Never
        // reaches InputInjector: a literal "menu-action:..." in a
        // text-entry surface would be typed into the game.
        void dispatch_menu_action( const std::string &id );
        void reset_session_state();
        void send_snapshot( const ViewSpec &view );
        void send_delta();

        bool enabled_ = false;
        bool started_ = false;
        bool hello_sent_ = false;
        bool ack_received_ = false;
        bool handshaken_ = false;
        bool client_accepted_ = false;
        bool version_mismatch_ = false;
        std::string path_;
        IGameAdapter *adapter_ = nullptr;
        std::unique_ptr<Exporter> exp_;
        Server server_;
        BoundedOutbox outbox_;
        InputInjector input_;
        Heartbeat hb_;
        // HelloAck / Resize geometry.
        uint32_t screen_width_ = 0;
        uint32_t screen_height_ = 0;
        float dpi_ = 0.0f;
        std::string engine_version_;
        std::vector<std::string> capabilities_;
        // UI publish gating + change detection.
        bool env_ui_publish_ = false; // CDDA_VOXEL_UI_PUBLISH=1 at enable()
        bool ui_publish_requested_ = false;
        UiMenuStyle global_style_ = UiMenuStyle::Classic;
        std::vector<std::pair<std::string, UiMenuStyle>> style_overrides_;
        UiShmWriter ui_shm_;
        bool ui_force_publish_ = false;
        bool ui_has_hash_ = false;
        uint64_t ui_last_hash_ = 0;
        uint64_t ui_publish_count_ = 0;
        UiGridFrame ui_last_grid_; // for the dirty-rect bbox
        // Surface registry + phase (see register_surface).
        // Phase starts in-world (no surface); registering the
        // main menu flips it pre-world; the first send boundary
        // (in-world) flips it back. The registry survives
        // session reset (it is game state, not session state)
        // so a reconnect at an idle menu republishes Modern
        // without a keypress.
        struct SurfaceEntry {
            std::string key;
            UiMenuData menu;
            UiDispatchState dispatch;
            int bound_depth = -1; // adaptor depth at first publish
            bool pre_world_only = false;
        };
        std::vector<SurfaceEntry> surfaces_;
        std::string seated_key_; // surface seated at last publish
        bool ui_in_world_ = true;
        int ui_last_depth_ = 0; // adaptor depth at last publish
        // F1 burst suppression (plan §3/§6.4): while a translated
        // click's synthetic keys are still queued, publish is
        // deferred so intermediate cursor positions do not each
        // republish; 250 ms fallback publishes regardless [AD].
        bool burst_active_ = false;
        uint64_t burst_start_ms_ = 0;
        uint64_t ui_dispatch_count_ = 0;
        uint64_t ui_dispatch_dropped_ = 0;
        // Last menu/map mode sent to this peer (either path);
        // -1 = none yet this session, so the first observation
        // always sends (idle-connect / pre-world main menu).
        int ui_last_mode_sent_ = -1;
};

// frontend_requested()/set_frontend_requested()/frontend_ipc_path()
// are declared in voxel_hooks.h (game TUs include only that header)
// and defined in voxel_frontend.cpp.

} // namespace voxel_ipc
