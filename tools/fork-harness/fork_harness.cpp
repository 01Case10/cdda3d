// Fork harness — Phase 3 gate evidence at harness level.
// Runs the REAL exporter core (fork/src/voxel_ipc) against a mock world
// and checks the Part II §6 tests that do not require the compiled game.
// Tests that require cata_test are NOT claimed here (see docs/phase3-fork.md).
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <map>
#include <set>
#if !defined( _WIN32 )
#include <poll.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#endif

#include "mock_world.h"
#include "voxel_exporter.h"
#include "voxel_frontend.h"
#include "voxel_input.h"
#include "voxel_refs.h"
#include "voxel_server.h"
#include "voxel_ui_main_menu.h" // F1 builder + dispatch translation
#include "voxel_ui_world.h" // F2 builders + dispatch translation
#include "voxel_ui_chargen.h" // F3 builder + dispatch translation
#include <cstdlib>

using namespace voxel_ipc;
using namespace mock;
namespace ipc = cdda::ipc;

static int g_fail = 0;
static void report( const char *id, bool ok, const std::string &note )
{
    std::printf( "[%s] %s — %s\n", id, ok ? "PASS" : "FAIL", note.c_str() );
    if( !ok ) { ++g_fail; }
}

// ---- wire -> value conversion (mirror side) ----
static TileVal wire_tile( const ipc::SubmapBlockT &b, int i,
                          const std::map<int, std::vector<FieldVal>> &by_tile )
{
    TileVal t;
    t.terrain = b.terrain[i];
    t.furniture = b.furniture[i];
    t.trap = b.trap[i];
    auto it = by_tile.find( i );
    if( it != by_tile.end() ) { t.fields = it->second; }
    t.displayed_type = b.displayed_field[i].field_type();
    t.displayed_intensity = b.displayed_field[i].intensity();
    t.top_item = b.top_item[i];
    t.item_count = b.item_count[i];
    t.lit = static_cast<Lit>( static_cast<uint8_t>( b.lit[i] ) );
    t.seen = b.seen[i];
    t.graffiti = b.has_graffiti[i];
    // Phase 10: outside[] is optional on the wire (pre-10.1 data reads
    // as absent = not exposed).
    t.sky_exposed = i < static_cast<int>( b.outside.size() ) && b.outside[i];
    return t;
}

struct Mirror {
    std::map<std::tuple<int, int, int>, TileVal> tiles;
    std::map<uint64_t, EntVal> ents;
    std::map<uint64_t, VehVal> vehs;
    SeqTracker tracker;

    bool apply_snapshot( const ipc::SnapshotT &s )
    {
        if( !tracker.accept_snapshot( s.seq, s.epoch ) ) { return false; }
        tiles.clear(); ents.clear(); vehs.clear();
        for( const auto &bp : s.blocks ) { ingest_block( *bp ); }
        for( const auto &ep : s.entities ) { ents[ep->id] = from_wire( *ep ); }
        for( const auto &vp : s.vehicles ) { vehs[vp->id] = from_wire( *vp ); }
        return true;
    }
    void ingest_block( const ipc::SubmapBlockT &b )
    {
        std::map<int, std::vector<FieldVal>> by_tile;
        for( const auto &fp : b.fields ) {
            by_tile[fp->tile_index].push_back( FieldVal{ fp->type, fp->intensity } );
        }
        for( int i = 0; i < kTilesPerBlock; ++i ) {
            const int x = b.origin->x() + ( i % kSubmapSize );
            const int y = b.origin->y() + ( i / kSubmapSize );
            tiles[{x, y, b.origin->z()}] = wire_tile( b, i, by_tile );
        }
    }
    static EntVal from_wire( const ipc::EntityT &e )
    {
        EntVal v;
        v.id = e.id; v.type_def = e.type_def; v.sprite_id = e.sprite_id;
        v.x = e.pos->x(); v.y = e.pos->y(); v.z = e.pos->z();
        v.facing = static_cast<Facing>( static_cast<uint8_t>( e.facing ) );
        v.overlays = e.overlays; v.hp_frac = e.hp_frac; v.flags = e.flags;
        return v;
    }
    static VehVal from_wire( const ipc::VehicleT &vv )
    {
        VehVal v;
        v.id = vv.id; v.name = vv.name; v.face_deg = vv.face_deg;
        for( const auto &pp : vv.parts ) {
            VPartVal p;
            p.vpart = pp->vpart;
            p.ax = pp->abs_pos->x(); p.ay = pp->abs_pos->y(); p.az = pp->abs_pos->z();
            p.mx = pp->mount->x(); p.my = pp->mount->y(); p.mz = pp->mount->z();
            p.hp_frac = pp->hp_frac; p.flags = pp->flags;
            v.parts.push_back( p );
        }
        return v;
    }
    DeltaDecision apply_delta( const ipc::DeltaT &d )
    {
        DeltaDecision dec = tracker.observe_delta( d.seq, d.epoch );
        if( dec != DeltaDecision::Apply ) { return dec; }
        for( const auto &tcp : d.tile_changes ) {
            const auto &tc = *tcp;
            TileVal t;
            t.terrain = tc.terrain; t.furniture = tc.furniture; t.trap = tc.trap;
            for( const auto &fp : tc.fields ) {
                t.fields.push_back( FieldVal{ fp->type, fp->intensity } );
            }
            std::sort( t.fields.begin(), t.fields.end(),
            []( const FieldVal &a, const FieldVal &b ) { return a.type < b.type; } );
            // TileChange carries displayed_field (schema fix 2026-11-15);
            // absent (pre-fix data) reads as 0/0 = no displayed field.
            if( tc.displayed_field ) {
                t.displayed_type = tc.displayed_field->field_type();
                t.displayed_intensity = tc.displayed_field->intensity();
            }
            t.top_item = tc.top_item; t.item_count = tc.item_count;
            t.lit = static_cast<Lit>( static_cast<uint8_t>( tc.lit ) );
            t.seen = tc.seen; t.graffiti = tc.has_graffiti;
            t.sky_exposed = tc.outside;
            tiles[{tc.pos->x(), tc.pos->y(), tc.pos->z()}] = t;
        }
        for( const auto &ep : d.entity_updates ) { ents[ep->id] = from_wire( *ep ); }
        for( uint64_t id : d.entity_removed ) { ents.erase( id ); }
        for( const auto &vp : d.vehicle_updates ) { vehs[vp->id] = from_wire( *vp ); }
        for( uint64_t id : d.vehicle_removed ) { vehs.erase( id ); }
        return dec;
    }
};

// Compare mirror against a FRESH snapshot from an independent exporter.
static bool mirror_matches_fresh( World &w, const ViewSpec &view, Mirror &mirror,
                                  std::string &why )
{
    MockAdapter ad( w );
    Exporter fresh( ad );
    ipc::SnapshotT s = fresh.build_snapshot( view );
    std::map<std::tuple<int, int, int>, TileVal> want;
    for( const auto &bp : s.blocks ) {
        const auto &b = *bp;
        std::map<int, std::vector<FieldVal>> by_tile;
        for( const auto &fp : b.fields ) {
            by_tile[fp->tile_index].push_back( FieldVal{ fp->type, fp->intensity } );
        }
        for( int i = 0; i < kTilesPerBlock; ++i ) {
            const int x = b.origin->x() + ( i % kSubmapSize );
            const int y = b.origin->y() + ( i / kSubmapSize );
            TileVal t = wire_tile( b, i, by_tile );
            // displayed_field is compared strictly: TileChange carries it
            // since the 2026-11-15 schema fix, so the 3.9 invariant covers
            // it with no exemption.
            want[{x, y, b.origin->z()}] = t;
        }
    }
    if( want.size() != mirror.tiles.size() ) {
        why = "tile count differs";
        return false;
    }
    for( const auto &[k, t] : want ) {
        auto it = mirror.tiles.find( k );
        if( it == mirror.tiles.end() || it->second != t ) {
            why = "tile mismatch";
            return false;
        }
    }
    if( mirror.ents.size() != s.entities.size() ) { why = "entity count"; return false; }
    for( const auto &ep : s.entities ) {
        EntVal v = Mirror::from_wire( *ep );
        auto it = mirror.ents.find( v.id );
        if( it == mirror.ents.end() || it->second != v ) { why = "entity mismatch"; return false; }
    }
    if( mirror.vehs.size() != s.vehicles.size() ) { why = "vehicle count"; return false; }
    for( const auto &vp : s.vehicles ) {
        VehVal v = Mirror::from_wire( *vp );
        auto it = mirror.vehs.find( v.id );
        if( it == mirror.vehs.end() || it->second != v ) { why = "vehicle mismatch"; return false; }
    }
    return true;
}

static ViewSpec small_view( int cx = 0, int cy = 0, int cz = 0 )
{
    ViewSpec v;
    v.cx = cx; v.cy = cy; v.cz = cz;
    v.radius = 12; v.z_below = 1; v.z_above = 1;
    return v;
}

int main( int argc, char **argv )
{
    const char *snap_out = argc > 1 ? argv[1] : "snapshot.bin";

    // ---------- 3.1 TileDefs (harness level) ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::TileDefsT td = exp.build_tiledefs();
        std::set<std::pair<int, uint32_t>> seen;
        bool uniq = true, groups_ok = true, door_ok = false;
        for( const auto &dp : td.defs ) {
            if( !seen.insert( { static_cast<int>( dp->kind ), dp->id } ).second ) { uniq = false; }
            for( uint16_t gi : dp->connect_groups ) {
                if( gi >= td.connect_groups.size() ) { groups_ok = false; }
            }
            if( dp->string_id == "t_door_c" ) {
                door_ok = dp->open_result == "t_door_o" && dp->bash_result == "t_door_bashed";
            }
        }
        report( "3.1", uniq && groups_ok && door_ok && td.defs.size() >= 20,
                "harness-level: ids unique per kind, group indices resolve, door open/bash present (full registry check needs cata_test)" );
    }

    // ---------- 3.21 fg/bg sprite refs (harness level) ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::TileDefsT td = exp.build_tiledefs();
        bool ok = true;
        for( const auto &dp : td.defs ) {
            if( dp->string_id == "t_floor" ) {
                ok &= dp->fg_ref == 0 && dp->bg_ref == 1;
            } else if( dp->string_id == "t_wall" ) {
                ok &= dp->fg_ref == 3 && dp->bg_ref == -1;
            } else if( dp->string_id == "t_door_c" ) {
                ok &= dp->fg_ref == 7 && dp->bg_ref == 2;
            } else {
                ok &= dp->fg_ref == -1 && dp->bg_ref == -1;
            }
        }
        report( "3.21", ok,
                "fg/bg refs from the composed-config mapping (FgBgRefs, the real adapter's mechanism) reach the wire; unmapped ids keep the -1 sentinel" );
    }

    // ---------- 3.22 connect-group name mirror (hook H8) ----------
    {
        clear_connect_group_names();
        bool ok = connect_group_name( 2 ) == "group_2";
        record_connect_group_name( 2, "wall" );
        ok &= connect_group_name( 2 ) == "wall";
        ok &= connect_group_name( 5 ) == "group_5";
        clear_connect_group_names();
        ok &= connect_group_name( 2 ) == "group_2";
        report( "3.22", ok,
                "H8 mirror: recorded group names win; unrecorded indices keep the stable group_<index> placeholder" );
    }

    // ---------- 3.3 + 3.5 snapshot == game queries, lit exact ----------
    {
        World w = make_house();
        // one tile per lit_level value
        const Lit lits[7] = { Lit::DARK, Lit::LOW, Lit::BRIGHT_ONLY, Lit::LIT,
                              Lit::BRIGHT, Lit::MEMORIZED, Lit::BLANK };
        for( int i = 0; i < 7; ++i ) { w.mut( -6 + i, 3, 0 ).lit = lits[i]; }
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::SnapshotT s = exp.build_snapshot( small_view() );
        size_t checked = 0, bad = 0;
        for( const auto &bp : s.blocks ) {
            const auto &b = *bp;
            std::map<int, std::vector<FieldVal>> by_tile;
            for( const auto &fp : b.fields ) {
                by_tile[fp->tile_index].push_back( FieldVal{ fp->type, fp->intensity } );
            }
            for( int i = 0; i < kTilesPerBlock; ++i ) {
                const int x = b.origin->x() + ( i % kSubmapSize );
                const int y = b.origin->y() + ( i / kSubmapSize );
                TileVal got = wire_tile( b, i, by_tile );
                TileVal want = ad.query_tile( x, y, b.origin->z() );
                std::sort( want.fields.begin(), want.fields.end(),
                []( const FieldVal &a, const FieldVal &b ) { return a.type < b.type; } );
                if( !ad.in_bubble( x, y, b.origin->z() ) ) { want = TileVal{}; want.lit = Lit::BLANK; }
                ++checked;
                if( got != want ) { ++bad; }
            }
        }
        char buf[128];
        std::snprintf( buf, sizeof buf, "%zu tiles compared, %zu mismatches (fields as full (type,intensity) maps, lit exact)", checked, bad );
        report( "3.3", bad == 0, buf );
        report( "3.5", bad == 0, "same comparison: lit_level enum equal per tile incl. all 7 values; seen byte equal" );
    }

    // ---------- 3.4 bounds ----------
    {
        World w = make_road_field();
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::SnapshotT s = exp.build_snapshot( small_view( 24, 24, 0 ) );
        bool blank_ok = true;
        for( const auto &bp : s.blocks ) {
            for( int i = 0; i < kTilesPerBlock; ++i ) {
                const int x = bp->origin->x() + ( i % kSubmapSize );
                const int y = bp->origin->y() + ( i / kSubmapSize );
                if( !ad.in_bubble( x, y, bp->origin->z() ) &&
                    bp->lit[i] != ipc::LitLevel_BLANK ) { blank_ok = false; }
            }
        }
        report( "3.4", blank_ok && !s.blocks.empty(),
                "view at bubble corner: out-of-bubble tiles BLANK, no crash/OOB" );
    }

    // ---------- 3.5b memory layer ----------
    {
        World w = make_shelter();
        // Live contamination on a memorized tile: must NOT leak into memory.
        w.mut( 3, 14, 0 ).fields = { FieldVal{ FD_FIRE, 3 } };
        w.mut( 3, 14, 0 ).top_item = IT_ROCK;
        w.mut( 3, 14, 0 ).item_count = 5;
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::SnapshotT s = exp.build_snapshot( small_view() );
        bool clean = !s.memory_blocks.empty();
        size_t mem_tiles = 0;
        for( const auto &bp : s.memory_blocks ) {
            const auto &b = *bp;
            if( !b.fields.empty() ) { clean = false; }
            for( int i = 0; i < kTilesPerBlock; ++i ) {
                if( b.top_item[i] != 0 || b.item_count[i] != 0 ) { clean = false; }
                if( b.lit[i] == ipc::LitLevel_MEMORIZED ) { ++mem_tiles; }
                else if( b.lit[i] != ipc::LitLevel_BLANK ) { clean = false; }
            }
        }
        char buf[128];
        std::snprintf( buf, sizeof buf, "%zu memorized tiles, fields/items/entities absent from memory layer", mem_tiles );
        report( "3.5b", clean && mem_tiles >= 11, buf );
    }

    // ---------- 3.6 + 3.7 entities / overlays / facing ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::SnapshotT s = exp.build_snapshot( small_view() );
        bool facing_ok = true, order_ok = true;
        std::map<uint64_t, EntVal> want;
        for( const auto &e : ad.entities() ) { want[e.id] = e; }
        if( s.entities.size() != want.size() ) { order_ok = false; }
        for( const auto &ep : s.entities ) {
            const uint8_t f = static_cast<uint8_t>( ep->facing );
            if( f > 2 ) { facing_ok = false; }
            EntVal got = Mirror::from_wire( *ep );
            auto it = want.find( got.id );
            if( it == want.end() || it->second != got ) { order_ok = false; }
        }
        report( "3.6", facing_ok, "facing only NONE/LEFT/RIGHT across exported entities" );
        report( "3.7", order_ok, "overlay lists equal adapter (game) order exactly, incl. player armor+wield" );
        // 3.7b (2026-12-24 lab capture): get_overlay_ids pairs
        // resolve to tileset entry ids, and TileDef.color packs.
        bool overlay_ok =
            resolve_overlay_id( true, "worn_socks", "" ) == "overlay_male_worn_socks" &&
            resolve_overlay_id( true, "worn_pants", "black" ) ==
                "overlay_male_worn_pants_var_black" &&
            resolve_overlay_id( false, "wielded_baton", "" ) ==
                "overlay_female_wielded_baton" &&
            resolve_overlay_id( true, "effect_hunger_blank", "" ) ==
                "overlay_male_effect_hunger_blank";
        ipc::TileDefsT td = exp.build_tiledefs();
        bool color_ok = false;
        for( const auto &d : td.defs ) {
            if( d->string_id == "t_door_c" ) { color_ok = d->color == "c_brown"; }
        }
        report( "3.7b", overlay_ok && color_ok,
                "overlay pairs resolve to tileset ids (variant kept); TileDef.color packs" );
    }

    // ---------- 3.8 vehicles ----------
    {
        bool ok = true;
        for( float deg : { 0.0f, 37.5f, 179.9f, 359.99f } ) {
            World w = make_vehicle_road( deg );
            MockAdapter ad( w );
            Exporter exp( ad );
            ipc::SnapshotT s = exp.build_snapshot( small_view() );
            if( s.vehicles.size() != 1 ) { ok = false; break; }
            const ipc::VehicleT &v = *s.vehicles[0];
            if( v.face_deg != deg ) { ok = false; }
            VehVal want = ad.vehicles()[0];
            if( v.parts.size() != want.parts.size() ) { ok = false; break; }
            for( size_t i = 0; i < want.parts.size(); ++i ) {
                const auto &p = *v.parts[i];
                if( p.abs_pos->x() != want.parts[i].ax || p.abs_pos->y() != want.parts[i].ay ||
                    p.abs_pos->z() != want.parts[i].az ) { ok = false; }
            }
        }
        report( "3.8", ok, "absolute part positions equal game-side values at 0/37.5/179.9/359.99 deg; face_deg float-exact" );
    }

    // ---------- 3.9 delta invariant: 10 seeds x 110 turns ----------
    {
        bool ok = true;
        std::string why;
        long total_turns = 0;
        for( uint64_t seed = 1; seed <= 10 && ok; ++seed ) {
            World w = make_house();
            MockAdapter ad( w );
            Exporter exp( ad );
            Mirror mirror;
            ViewSpec view = small_view();
            mirror.apply_snapshot( exp.build_snapshot( view ) );
            Rng rng( seed * 7919 );
            for( int turn = 0; turn < 110; ++turn ) {
                ++total_turns;
                const int action = rng.range( 10 );
                auto dirty = [&]( int x, int y, int z ) { exp.mark_dirty_tile( x, y, z ); };
                switch( action ) {
                    case 0: { // move player + a monster
                        auto &p = w.ents[0];
                        p.x += rng.range( 3 ) - 1; p.y += rng.range( 3 ) - 1;
                        if( w.ents.size() > 1 ) { w.ents[1].x += rng.range( 3 ) - 1; }
                        exp.mark_entities_dirty();
                        break;
                    }
                    case 1: { // open door
                        if( w.query( 0, 4, 0 ).terrain == T_DOOR_C ) {
                            w.mut( 0, 4, 0 ).terrain = T_DOOR_O; dirty( 0, 4, 0 );
                        }
                        break;
                    }
                    case 2: { // close / bash door
                        TileVal &d = w.mut( 0, 4, 0 );
                        if( d.terrain == T_DOOR_O ) { d.terrain = T_DOOR_C; }
                        else if( d.terrain == T_DOOR_C ) { d.terrain = T_BASHED_DOOR; }
                        else { d.terrain = T_DOOR_C; }
                        dirty( 0, 4, 0 );
                        break;
                    }
                    case 3: { // drop onto stack / pick up
                        TileVal &t = w.mut( 2, 2, 0 );
                        if( rng.range( 2 ) ) {
                            t.top_item = IT_ROCK; t.item_count++;
                        } else if( t.item_count > 0 ) {
                            if( --t.item_count == 0 ) { t.top_item = 0; }
                        }
                        dirty( 2, 2, 0 );
                        break;
                    }
                    case 4: case 5: { // fire: ignite / spread / intensity change / decay
                        TileVal &t = w.mut( 4, 2, 0 );
                        bool has_fire = false;
                        for( auto &f : t.fields ) {
                            if( f.type == FD_FIRE ) {
                                has_fire = true;
                                f.intensity = static_cast<uint8_t>( std::min( 3, f.intensity + 1 ) );
                            }
                        }
                        if( !has_fire ) {
                            t.fields.push_back( FieldVal{ FD_FIRE, 1 } );
                            t.displayed_type = FD_FIRE; t.displayed_intensity = 1;
                        }
                        dirty( 4, 2, 0 );
                        if( action == 5 ) { // spread to neighbour
                            TileVal &n = w.mut( 5, 2, 0 );
                            bool nf = false;
                            for( const auto &f : n.fields ) { if( f.type == FD_SMOKE ) { nf = true; } }
                            if( !nf ) { n.fields.push_back( FieldVal{ FD_SMOKE, 1 } ); }
                            dirty( 5, 2, 0 );
                        }
                        break;
                    }
                    case 6: { // graffiti + trap tile change
                        TileVal &t = w.mut( -4, -2, 0 );
                        t.graffiti = !t.graffiti;
                        dirty( -4, -2, 0 );
                        break;
                    }
                    case 7: { // lit/seen change (torch moved)
                        TileVal &t = w.mut( 1, 1, 0 );
                        t.lit = ( t.lit == Lit::LIT ) ? Lit::BRIGHT : Lit::LIT;
                        t.seen = 200;
                        dirty( 1, 1, 0 );
                        break;
                    }
                    case 8: { // entity spawn/remove
                        if( w.ents.size() < 4 ) {
                            w.ents.push_back( [&] {
                                EntVal e; e.id = 100 + static_cast<uint64_t>( turn );
                                e.type_def = MON_DOG; e.sprite_id = "mon_dog";
                                e.x = 6; e.y = 6; e.z = 0; e.facing = Facing::LEFT;
                                return e;
                            }() );
                        } else {
                            w.ents.pop_back();
                        }
                        exp.mark_entities_dirty();
                        break;
                    }
                    default: break; // wait: no change, delta must be empty-ish
                }
                ipc::DeltaT d = exp.build_delta();
                if( mirror.apply_delta( d ) != DeltaDecision::Apply ) {
                    ok = false; why = "delta not applied in-order"; break;
                }
                if( turn % 10 == 9 ) {
                    if( !mirror_matches_fresh( w, view, mirror, why ) ) { ok = false; break; }
                }
            }
            if( ok && !mirror_matches_fresh( w, view, mirror, why ) ) { ok = false; }
        }
        char buf[192];
        std::snprintf( buf, sizeof buf, "%ld turns across 10 seeds, mirror == fresh snapshot (%s)",
                       total_turns, ok ? "exact" : why.c_str() );
        report( "3.9", ok && total_turns >= 1000, buf );
    }

    // ---------- 3.9b map shift ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        Mirror mirror;
        mirror.apply_snapshot( exp.build_snapshot( small_view() ) );
        const uint64_t epoch_before = exp.epoch();
        exp.on_map_shift();
        bool need = exp.needs_snapshot();
        ipc::SnapshotT s2 = exp.build_snapshot( small_view() );
        bool accepted = mirror.apply_snapshot( s2 );
        std::string why;
        bool synced = mirror_matches_fresh( w, small_view(), mirror, why );
        report( "3.9b", need && s2.epoch == epoch_before + 1 && accepted && synced,
                "shift forces resync; epoch bumps by 1; mirror re-bases and matches" );
    }

    // ---------- 3.10 missed-change hunt ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        Mirror mirror;
        mirror.apply_snapshot( exp.build_snapshot( small_view() ) );
        // Direct submap mutation, NO player action: fire appears via the
        // coarse invalidation path only (invalidate_map_cache(z) shape).
        w.mut( -3, 3, 0 ).fields = { FieldVal{ FD_FIRE, 2 } };
        exp.mark_dirty_z( 0 );
        ipc::DeltaT d = exp.build_delta();
        mirror.apply_delta( d );
        std::string why;
        bool synced = mirror_matches_fresh( w, small_view(), mirror, why );
        report( "3.10", synced && !d.tile_changes.empty(),
                "direct mutation with no player action caught by dirty-submap diff" );
    }

    // ---------- 3.11 gap / 3.12 stale+duplicate ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        Mirror mirror;
        mirror.apply_snapshot( exp.build_snapshot( small_view() ) );
        w.mut( 0, 4, 0 ).terrain = T_DOOR_O;
        exp.mark_dirty_tile( 0, 4, 0 );
        ipc::DeltaT dropped = exp.build_delta(); // never applied
        ( void )dropped;
        w.mut( 0, 4, 0 ).terrain = T_DOOR_C;
        exp.mark_dirty_tile( 0, 4, 0 );
        ipc::DeltaT next = exp.build_delta();
        DeltaDecision gap = mirror.tracker.observe_delta( next.seq, next.epoch );
        // resync path
        mirror.apply_snapshot( exp.build_snapshot( small_view() ) );
        std::string why;
        bool recovered = mirror_matches_fresh( w, small_view(), mirror, why );
        report( "3.11", gap == DeltaDecision::NeedsSnapshot && recovered,
                "dropped delta -> seq gap detected -> fresh snapshot recovers mirror" );

        w.mut( 1, 1, 0 ).lit = Lit::BRIGHT;
        exp.mark_dirty_tile( 1, 1, 0 );
        ipc::DeltaT dd = exp.build_delta();
        DeltaDecision first = mirror.apply_delta( dd );
        DeltaDecision dup = mirror.apply_delta( dd );
        ipc::DeltaT stale = dd;
        stale.epoch = 1; // older than current mirror epoch after snapshots above
        DeltaDecision stale_dec = mirror.tracker.observe_delta( stale.seq, stale.epoch );
        report( "3.12", first == DeltaDecision::Apply && dup == DeltaDecision::Discard &&
               stale_dec == DeltaDecision::Discard,
               "duplicate delta discarded (no double-apply); stale-epoch delta discarded" );
    }

    // ---------- 3.14 replay determinism ----------
    {
        auto run_once = []() -> uint64_t {
            World w = make_house();
            MockAdapter ad( w );
            Exporter exp( ad );
            Rng rng( 4242 );
            uint64_t h = 0;
            for( int turn = 0; turn < 30; ++turn ) {
                TileVal &t = w.mut( rng.range( 8 ) - 4, rng.range( 8 ) - 4, 0 );
                t.item_count = static_cast<uint16_t>( rng.range( 4 ) );
                t.top_item = t.item_count ? IT_CAN : 0;
                exp.mark_dirty_z( 0 );
                exp.build_delta();
                if( turn % 10 == 9 ) {
                    ipc::SnapshotT s = exp.build_snapshot( small_view() );
                    h ^= Exporter::hash_snapshot( s ) + 0x9e3779b97f4a7c15ULL + ( h << 6 ) + ( h >> 2 );
                }
            }
            return h;
        };
        const uint64_t h1 = run_once();
        const uint64_t h2 = run_once();
        char buf[96];
        std::snprintf( buf, sizeof buf, "two seeded runs hash %016llx == %016llx",
                       ( unsigned long long )h1, ( unsigned long long )h2 );
        report( "3.14", h1 == h2 && h1 != 0, buf );
    }

    // ---------- 3.17 slow consumer ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        Mirror mirror;
        mirror.apply_snapshot( exp.build_snapshot( small_view() ) );
        BoundedOutbox outbox( 2048 ); // deliberately tiny: consumer never drains
        bool dropped_seen = false;
        for( int i = 0; i < 40; ++i ) {
            w.mut( 1, 1, 0 ).item_count = static_cast<uint16_t>( i );
            w.mut( 1, 1, 0 ).top_item = IT_CAN;
            exp.mark_dirty_tile( 1, 1, 0 );
            ipc::MessageUnion m;
            m.Set( exp.build_delta() );
            if( outbox.push( frame_message( m ), true ) == BoundedOutbox::Push::DroppedDelta ) {
                dropped_seen = true;
                exp.force_resync(); // documented policy
            }
        }
        bool need = exp.needs_snapshot();
        mirror.apply_snapshot( exp.build_snapshot( small_view() ) );
        std::string why;
        bool recovered = mirror_matches_fresh( w, small_view(), mirror, why );
        char buf[128];
        std::snprintf( buf, sizeof buf, "dropped_deltas=%llu, resync forced, mirror recovered",
                       ( unsigned long long )outbox.dropped_deltas() );
        report( "3.17", dropped_seen && need && recovered && outbox.dropped_deltas() > 0, buf );
    }

    // ---------- 3.18 export cost (measured, full view window) ----------
    {
        World w = make_road_field();
        w.minx = w.miny = -66; w.maxx = w.maxy = 66; // full bubble
        MockAdapter ad( w );
        Exporter exp( ad );
        ViewSpec full;
        full.cx = 0; full.cy = 0; full.cz = 0; full.radius = 60; full.z_below = 1; full.z_above = 1;
        const auto t0 = std::chrono::steady_clock::now();
        ipc::SnapshotT s = exp.build_snapshot( full );
        const double snap_ms = std::chrono::duration<double, std::milli>(
                                   std::chrono::steady_clock::now() - t0 ).count();
        w.mut( 0, 4, 0 ).terrain = T_WALL;
        exp.mark_dirty_tile( 0, 4, 0 );
        const auto t1 = std::chrono::steady_clock::now();
        exp.build_delta();
        const double delta_ms = std::chrono::duration<double, std::milli>(
                                    std::chrono::steady_clock::now() - t1 ).count();
        char buf[192];
        std::snprintf( buf, sizeof buf,
                       "snapshot (%zu blocks, radius 60, 3 z) %.2f ms; typical delta %.3f ms; dirty_submaps=%zu (plan targets: <20 ms / <2 ms on game hardware; harness VM is 1.5 shared CPUs, mock std::map world)",
                       s.blocks.size(), snap_ms, delta_ms, exp.stats().last_dirty_submaps );
        // Gate here is "measured and attributable", per the test text.
        report( "3.18", snap_ms > 0 && delta_ms >= 0 && s.blocks.size() >= 300, buf );
    }

    // ---------- 10.1b environment send rules (Phase 10, gate 10.1b) ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        const std::vector<EnvVal> seq = env_sequence(); // noon-clear, storm, midnight
        w.env = seq[0];
        // Snapshot always carries the current environment.
        ipc::SnapshotT s = exp.build_snapshot( small_view() );
        bool snap_ok = s.environment && s.environment->weather_id == seq[0].weather_id &&
                       s.environment->turn == seq[0].turn &&
                       std::abs( s.environment->time_of_day_sec - seq[0].time_of_day_sec ) < 0.01f &&
                       s.environment->epoch == s.epoch;
        // The snapshot counts as a send: nothing is due immediately after.
        bool quiet_after_snap = !exp.build_environment_update().has_value();
        // 9 quiet game-minutes (10 turns each) emit none; the 10th emits
        // exactly one; the poll after that is quiet again.
        bool quiet9 = true;
        for( int m = 0; m < 9; ++m ) {
            w.env.turn += 10;
            if( exp.build_environment_update().has_value() ) { quiet9 = false; }
        }
        w.env.turn += 10;
        auto tenth = exp.build_environment_update();
        bool tenth_ok = tenth.has_value() && tenth->turn == w.env.turn &&
                        !exp.build_environment_update().has_value();
        // Weather change emits exactly one update, immediately.
        w.env = seq[1]; // storm (weather_id changes, lightning flips on)
        w.env.turn += 1;
        auto storm = exp.build_environment_update();
        bool storm_ok = storm.has_value() && storm->weather_id == seq[1].weather_id &&
                        storm->lightning_active &&
                        !exp.build_environment_update().has_value();
        // A lightning flip alone (same weather id) also emits exactly one.
        w.env.lightning_active = false;
        auto flip = exp.build_environment_update();
        bool flip_ok = flip.has_value() && !flip->lightning_active &&
                       !exp.build_environment_update().has_value();
        // Delta piggyback: a due environment rides the next Delta.
        w.env = seq[2]; // midnight
        ipc::DeltaT d = exp.build_delta();
        bool delta_ok = d.environment && d.environment->weather_id == seq[2].weather_id;
        // Shared stream seq (Phase 5): piggyback env carries the
        // carrier seq; standalone env updates consume the shared
        // counter in order (snapshot, tenth, storm, flip, delta).
        bool seq_ok = s.environment->seq == s.seq &&
                      tenth->seq == s.seq + 1 && storm->seq == s.seq + 2 &&
                      flip->seq == s.seq + 3 && d.seq == s.seq + 4 &&
                      d.environment->seq == d.seq;
        // Per-tile sky exposure reaches the wire: the house interior is
        // not sky-exposed, the field outside is.
        bool outside_ok = true;
        for( const auto &bp : s.blocks ) {
            const auto &b = *bp;
            if( b.outside.size() != kTilesPerBlock ) { outside_ok = false; break; }
            for( int i = 0; i < kTilesPerBlock; ++i ) {
                const int x = b.origin->x() + ( i % kSubmapSize );
                const int y = b.origin->y() + ( i / kSubmapSize );
                TileVal want = ad.query_tile( x, y, b.origin->z() );
                if( !ad.in_bubble( x, y, b.origin->z() ) ) { want.sky_exposed = false; }
                if( b.outside[i] != want.sky_exposed ) { outside_ok = false; }
            }
        }
        report( "10.1b", snap_ok && quiet_after_snap && quiet9 && tenth_ok && storm_ok &&
                flip_ok && delta_ok && seq_ok && outside_ok,
                "snapshot carries env; 9 quiet game-minutes none, 10th one; weather change and lightning flip each exactly one; delta piggybacks when due; outside[] matches adapter sky_exposed per tile" );
    }


    // ---------- live emitters: snapshot seat + delta replace ----------
    {
        World w = make_house();
        EmitterVal e;
        e.px = 1.5f; e.py = 2.5f; e.pz = 0.85f;
        e.dx = 0; e.dy = 0; e.dz = -1;
        e.half_angle_deg = 180.0f; e.range = 4.3f; e.intensity = 1.35f;
        e.color_r = 1.0f; e.color_g = 0.9f; e.color_b = 0.75f; e.kind = 0;
        w.emitters = { e };
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::SnapshotT s = exp.build_snapshot( small_view() );
        bool snap_ok = s.emitters.size() == 1 && s.emitters[0]->kind == 0 &&
                       s.emitters[0]->pos && s.emitters[0]->pos->x() == 1.5f;
        // Unchanged set: delta carries no emitter update.
        ipc::DeltaT d0 = exp.build_delta();
        bool quiet_ok = !d0.emitters_set && d0.emitters.empty();
        // All off: emitters_set rides alone (C++ object API
        // packs an empty vector as absent).
        w.emitters.clear();
        ipc::DeltaT d1 = exp.build_delta();
        bool off_ok = d1.emitters_set && d1.emitters.empty();
        report( "EMIT", snap_ok && quiet_ok && off_ok,
                "snapshot seats declared emitters; unchanged delta absent; all-off delta emitters_set with empty set" );
    }

    // ---------- serialization proof: real schema round-trip ----------
    {
        World w = make_house();
        MockAdapter ad( w );
        Exporter exp( ad );
        ipc::SnapshotT s = exp.build_snapshot( small_view() );
        ipc::MessageUnion m;
        m.Set( s );
        std::vector<uint8_t> frame = frame_message( m );
        ipc::EnvelopeT env;
        bool ok = frame.size() > 4 &&
                  decode_payload( frame.data() + 4, frame.size() - 4, env );
        uint64_t h1 = Exporter::hash_snapshot( s );
        uint64_t h2 = 0;
        if( ok && env.message.AsSnapshot() ) {
            h2 = Exporter::hash_snapshot( *env.message.AsSnapshot() );
        }
        // Write the payload for the Rust proto-crate decode check.
        std::ofstream out( snap_out, std::ios::binary );
        out.write( reinterpret_cast<const char *>( frame.data() + 4 ),
                   static_cast<std::streamsize>( frame.size() - 4 ) );
        out.close();
        char buf[128];
        std::snprintf( buf, sizeof buf, "C++ generated-header verify+unpack round-trip hash equal (%016llx); payload written to %s",
                       ( unsigned long long )h1, snap_out );
        report( "SERDE", ok && h1 == h2, buf );

        // Input injector order preservation (Phase 1 1.12 shape, fork side)
        InputInjector inj;
        ipc::InputT in;
        in.kind = ipc::InputKind_Key; in.key_code = 'i';
        inj.enqueue( in );
        in.key_code = 'x';
        inj.enqueue( in );
        QueuedInput q1, q2;
        bool order = inj.next( q1 ) && inj.next( q2 ) && q1.code == 'i' && q2.code == 'x';
        report( "INPUT", order, "injector preserves engine input order [i, x]" );

        // Input conversion (hook H6): wire QueuedInput -> the
        // game-agnostic ConvertedInput to_input_event() wraps.
        // Expected codes are the upstream values mirrored in
        // voxel_input.cpp (curses KEY_* / keycode::kp_* / MouseInput).
        auto key = []( int code, uint32_t mods = 0, bool pressed = true ) {
            QueuedInput q;
            q.kind = QueuedInput::Kind::KeyCode;
            q.code = code;
            q.modifiers = mods;
            q.pressed = pressed;
            return convert_input( q );
        };
        using CT = ConvertedInput::Type;
        bool conv = true;
        conv &= key( 'i' ).type == CT::KeyboardChar && key( 'i' ).code == 'i';
        // Printable keys carry text (upstream main-menu hotkeys
        // match sInput.text); control forms do not.
        conv &= key( 'm' ).text == "m" && key( 'E', kModShift ).text == "E";
        conv &= key( 'u', kModCtrl ).text.empty() &&
                key( kWireKeyEnter ).text.empty();
        conv &= key( 'E', kModShift ).code == 'E' && key( 'E', kModShift ).modifiers == 0;
        conv &= key( '{', kModShift ).code == '{';
        conv &= key( 'u', kModCtrl ).code == 21; // CTRL+U control code
        conv &= key( kWireKeyEscape ).code == 27;
        conv &= key( kWireKeyEnter ).code == '\n';
        conv &= key( kWireKeyTab ).code == '\t';
        conv &= key( kWireKeyTab, kModShift ).code == 0x161; // KEY_BTAB
        conv &= key( kWireKeyBackspace ).code == 0x107;      // KEY_BACKSPACE
        conv &= key( kWireKeyDelete ).code == 0x14A;         // KEY_DC
        conv &= key( kWireKeyUp ).code == 0x103 && key( kWireKeyDown ).code == 0x102;
        conv &= key( kWireKeyLeft ).code == 0x104 && key( kWireKeyRight ).code == 0x105;
        conv &= key( kWireKeyHome ).code == 0x106 && key( kWireKeyEnd ).code == 0x168;
        conv &= key( kWireKeyPageUp ).code == 0x153 && key( kWireKeyPageDown ).code == 0x152;
        conv &= key( kWireKeyF1 ).code == 0x109 && key( kWireKeyF1 + 11 ).code == 0x114;
        conv &= key( kWireKeyInsert ).type == CT::Error;
        conv &= key( 'i', 0, false ).type == CT::Error; // release: no event
        conv &= key( 0x7FFF ).type == CT::Error;        // unknown wire code
        // Keypad: keyboard_code form, modifiers mapped, meta dropped.
        ConvertedInput kp8 = key( kWireKeyKeypad0 + 8, kModShift | kModMeta );
        conv &= kp8.type == CT::KeyboardCode && kp8.code == 0x40000060 && // kp_8
                kp8.modifiers == kModShift;
        conv &= key( kWireKeyKeypad0 ).code == 0x40000062;          // kp_0
        conv &= key( kWireKeyKeypadDivide ).code == 0x40000054;     // kp_divide
        conv &= key( kWireKeyKeypadPeriod ).code == 0x40000063;     // kp_period
        // Text: first codepoint in sequence, whole string in text.
        QueuedInput tq;
        tq.kind = QueuedInput::Kind::Text;
        tq.text = "\xC3\xA9x"; // é + x
        ConvertedInput tc = convert_input( tq );
        conv &= tc.type == CT::KeyboardChar && tc.code == 0xE9 && tc.text == tq.text;
        tq.text.clear();
        tc = convert_input( tq );
        conv &= tc.type == CT::KeyboardChar && !tc.has_code;
        // Mouse: buttons, move, wheel sign (wire + = down), pixels pass through.
        auto mouse = []( QueuedInput::Kind kind, int button, bool pressed, int wheel ) {
            QueuedInput q;
            q.kind = kind;
            q.button = button;
            q.pressed = pressed;
            q.wheel_delta = wheel;
            q.mouse_x = 640;
            q.mouse_y = 360;
            return convert_input( q );
        };
        using QK = QueuedInput::Kind;
        conv &= mouse( QK::MouseButton, 0, true, 0 ).code == 1;  // LeftButtonPressed
        conv &= mouse( QK::MouseButton, 0, false, 0 ).code == 2; // LeftButtonReleased
        conv &= mouse( QK::MouseButton, 2, true, 0 ).code == 3;  // RightButtonPressed
        conv &= mouse( QK::MouseButton, 1, true, 0 ).type == CT::Error; // no middle
        ConvertedInput mv = mouse( QK::MouseMove, -1, false, 0 );
        conv &= mv.type == CT::Mouse && mv.code == 7 && mv.mouse_x == 640 && mv.mouse_y == 360;
        conv &= mouse( QK::Wheel, -1, false, 1 ).code == 6;  // ScrollWheelDown
        conv &= mouse( QK::Wheel, -1, false, -3 ).code == 5; // ScrollWheelUp
        conv &= mouse( QK::Wheel, -1, false, 0 ).type == CT::Error;
        report( "INPUT2", conv,
                "convert_input: char/keypad/text/mouse mapping incl. shift-tab, ctrl-letter, error cases" );
    }

    // ---- Server::flush partial-send regression ----
    // A frame larger than the socket buffer (real TileDefs ~1.4 MB)
    // cannot leave in one non-blocking send. flush() must keep the
    // unsent remainder and resume on the next call; dropping it
    // truncates the frame and the peer waits forever / desyncs.
    // Found by the real-CDDA chargen smoke 2026-12-21: Hello arrived,
    // TileDefs never did.
#if !defined( _WIN32 )
    {
        const std::string path = "out/flush-test.sock";
        Server server;
        BoundedOutbox outbox;
        bool ok = server.listen_on( path );
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        ok = ok && server.accept_client();
        std::vector<uint8_t> frame( 4 * 1024 * 1024 );
        for( size_t i = 0; i < frame.size(); ++i ) {
            frame[i] = static_cast<uint8_t>( i * 31 + 7 );
        }
        outbox.push( frame, false );
        std::vector<uint8_t> got;
        got.reserve( frame.size() );
        // Slow reader: small reads interleaved with flush() calls,
        // exactly the send-boundary cadence of the real frontend.
        for( int iter = 0; iter < 100000 && got.size() < frame.size(); ++iter ) {
            ok = ok && server.flush( outbox );
            uint8_t buf[8192];
            const ssize_t r = ::recv( client, buf, sizeof( buf ), MSG_DONTWAIT );
            if( r > 0 ) {
                got.insert( got.end(), buf, buf + r );
            } else if( r == 0 ) {
                break; // peer closed early: truncated frame
            }
        }
        ok = ok && got == frame;
        report( "FLUSH1", ok,
                "4 MiB frame survives partial non-blocking sends byte-identical" );
        if( client >= 0 ) { ::close( client ); }
        server.close();
    }
#endif

    // ---------- HB1 heartbeat bookkeeping (fork UI publish F0) ----------
    // Heartbeat is pure/clock-injected (voxel_server.h), so its exact
    // boundaries are harness-testable. The Frontend-level ordering
    // (drain queued pings BEFORE the timeout check at a send
    // boundary, plan §2.1) is not reachable here without waiting out
    // real seconds against the singleton's steady_clock; see README
    // "F0 remainders" for the post-Lane-A/B test the coordinator adds.
    {
        Heartbeat hb;
        bool ok = hb.timeout_ms == 3000 && hb.interval_ms == 1000;
        hb.last_ping_ms = 1000;
        ok &= !hb.should_ping( 1999 ); // 999 ms: not yet due
        ok &= hb.should_ping( 2000 );  // >= interval: due
        hb.last_seen_ms = 1000;
        ok &= !hb.timed_out( 4000 );   // exactly timeout_ms: alive (strict >)
        ok &= hb.timed_out( 4001 );    // timeout_ms + 1: dead
        // A ping that sat queued through a >3 s menu block, drained
        // late, must clear the timeout (note_seen on drain).
        hb.note_seen( 9000 );
        ok &= !hb.timed_out( 9000 );
        ok &= !hb.timed_out( 12000 );
        ok &= hb.timed_out( 12001 );
        report( "HB1", ok,
                "Heartbeat boundaries: ping due at >=1000 ms, timeout at >3000 ms, late-drained ping (note_seen) clears timeout" );
    }

    // ---------- IDLE1 idle-connect handshake (fork UI publish F0) ----------
    // Engine connects while the game sits idle (main-menu shape):
    // Hello is sent exactly once on accept, repeated polls with no
    // ack neither disable the frontend (heartbeat timeout applies
    // only post-handshake) nor resend Hello, and a late HelloAck
    // still completes the handshake (TileDefs follows). The F0
    // publish-on-ack-transition behaviour (plan §2.3 idle-connect
    // UI publish) layers on this same transition; its assertion
    // needs Lane B's serializer — see README "F0 remainders".
#if !defined( _WIN32 )
    {
        const std::string path = "out/idle-test.sock";
        ::unlink( path.c_str() );
        World w = make_house();
        MockAdapter ad( w );
        Frontend &fe = Frontend::instance();
        fe.enable( ad, path );
        bool ok = fe.enabled();
        ok &= fe.poll_peer(); // starts listening; no client yet
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        auto read_frame = [&]( ipc::EnvelopeT &env, int timeout_ms ) -> bool {
            auto read_exact = [&]( uint8_t *dst, size_t n ) -> bool {
                size_t got = 0;
                while( got < n ) {
                    pollfd pfd{ client, POLLIN, 0 };
                    if( ::poll( &pfd, 1, timeout_ms ) <= 0 ) { return false; }
                    const ssize_t r = ::recv( client, dst + got, n - got, 0 );
                    if( r <= 0 ) { return false; }
                    got += static_cast<size_t>( r );
                }
                return true;
            };
            uint8_t hdr[4];
            if( !read_exact( hdr, 4 ) ) { return false; }
            const uint32_t len = static_cast<uint32_t>( hdr[0] ) |
                                 ( static_cast<uint32_t>( hdr[1] ) << 8 ) |
                                 ( static_cast<uint32_t>( hdr[2] ) << 16 ) |
                                 ( static_cast<uint32_t>( hdr[3] ) << 24 );
            if( len == 0 || len > kMaxFrame ) { return false; }
            std::vector<uint8_t> payload( len );
            return read_exact( payload.data(), len ) &&
                   decode_payload( payload.data(), len, env );
        };
        ok &= fe.poll_peer(); // accept + Hello
        ipc::EnvelopeT env;
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_Hello;
        // Idle: no ack, repeated polls (the H6 slice shape). Must
        // stay enabled and must not resend Hello.
        for( int i = 0; i < 5; ++i ) { ok &= fe.poll_peer(); }
        ok &= fe.enabled();
        {
            pollfd pfd{ client, POLLIN, 0 };
            ok &= ::poll( &pfd, 1, 100 ) == 0; // nothing more sent
        }
        // Late ack completes the handshake: TileDefs follows.
        ipc::MessageUnion ack_msg;
        ipc::HelloAckT ack;
        ack.protocol_version = kProtocolVersion;
        ack.engine_version = "harness-idle1";
        ack_msg.Set( ack );
        const std::vector<uint8_t> ack_frame = frame_message( ack_msg );
        ok = ok && ::send( client, ack_frame.data(), ack_frame.size(), 0 ) ==
                       static_cast<ssize_t>( ack_frame.size() );
        ok &= fe.poll_peer();
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_TileDefs;
        ok &= fe.enabled();
        report( "IDLE1", ok,
                "idle connect: Hello exactly once on accept, no-ack polls stay enabled/silent, late HelloAck -> TileDefs" );
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        ::unlink( path.c_str() );
    }
#endif


    // ---------- MM1 main-menu builder (fork UI publish F1) ----------
    // Pure builder vs sim main_menu_menu_view conventions: tab ids/
    // hotkey action_keys, sub-item rows, MOTD detail window + text
    // flag, empty list_note shape, tip footer, version header.
    {
        MainMenuState st;
        st.tabs = { { "MOTD", 'm' }, { "New Game", 'n' }, { "Load", 'a' },
                    { "World", 'w' }, { "Tutorial Game", 'u' },
                    { "Settings", 't' }, { "Help", 'e' },
                    { "Credits", 'c' }, { "Quit", 'q' } };
        st.version = "Version: 0.I-1 (Ito-1) Stable Release";
        st.tip = "stay hydrated";
        st.tab = MmTabNewGame;
        st.sub_cursor = 1;
        st.sub_items = { "Custom Character", "Preset Character",
                         "Random Character", "Play Now!  (Default Scenario)",
                         "Play Now!" };
        UiMenuData m = main_menu_menu_data( st );
        bool ok = m.menu_id == "main-menu" &&
                  m.title == "Cataclysm: Dark Days Ahead" &&
                  m.cursor == 1 && m.header_line == st.version &&
                  m.footer == "Tip of the day: stay hydrated" &&
                  m.tabs.size() == 9 && m.tabs[1].id == "rem-menu-tab-1" &&
                  m.tabs[1].selected && !m.tabs[0].selected &&
                  m.tabs[1].kind == UiRowKind::Button &&
                  m.tabs[1].action_keys == std::vector<int32_t>{ 'n' } &&
                  m.tabs[2].action_keys == std::vector<int32_t>{ 'a' } &&
                  m.rows.size() == 5 && m.rows[1].id == "rem-menu-item-1" &&
                  m.rows[1].selected && m.rows[1].kind == UiRowKind::Row &&
                  m.rows[1].action_keys.empty() && m.list_note.empty() &&
                  m.has_detail && m.flags.empty();
        // MOTD text window: 30 lines, scroll 10 -> lines 10..29
        // (page 24, clamped), flag text, no rows.
        st.tab = MmTabMotd;
        st.sub_items.clear();
        st.text_scroll = 10;
        for( int i = 0; i < 30; ++i ) {
            st.motd_lines.push_back( "line " + std::to_string( i ) );
        }
        m = main_menu_menu_data( st );
        ok &= m.rows.empty() && m.flags == std::vector<std::string>{ "text" } &&
              m.detail.description.rfind( "line 10\n", 0 ) == 0 &&
              m.detail.description.size() >= 7 &&
              m.detail.description.substr( m.detail.description.size() - 7 ) == "line 29" &&
              m.list_note.empty();
        // Empty shapes: Load with no worlds, Quit tab.
        st.tab = MmTabLoad;
        st.motd_lines.clear();
        m = main_menu_menu_data( st );
        ok &= m.rows.empty() && m.list_note == "(nothing here yet)";
        st.tab = MmTabQuit;
        m = main_menu_menu_data( st );
        ok &= m.rows.empty() && m.list_note == "(nothing here yet)" &&
              m.tabs[8].selected;
        // No tip -> empty footer (sim shape).
        st.tip.clear();
        m = main_menu_menu_data( st );
        ok &= m.footer.empty();
        // Dispatch translation: wrap-shortest + Enter, bad target.
        ok &= main_menu_item_click_keys( 0, 2, 5 ) ==
              std::vector<int32_t>( { kWireKeyDown, kWireKeyDown, kWireKeyEnter } );
        ok &= main_menu_item_click_keys( 0, 4, 5 ) ==
              std::vector<int32_t>( { kWireKeyUp, kWireKeyEnter } );
        ok &= main_menu_item_click_keys( 2, 2, 5 ) ==
              std::vector<int32_t>( { kWireKeyEnter } );
        ok &= main_menu_item_click_keys( 0, 5, 5 ).empty();
        ok &= main_menu_item_click_keys( 0, 0, 0 ).empty();
        report( "MM1", ok,
                "main-menu builder mirrors sim payload (tabs/hotkeys/rows/MOTD window/list_note/tip/version) + click key translation" );
    }

    // ---------- MM2 surface registry + dispatch + burst (F1) ----------
    // Socket-level: pre-defs ack (defs_ready false) still drains
    // input; registered main menu publishes MenuView->UiFrame at
    // depth 2, grid-only at depth 3 (sub-flow fallback), menu-
    // action click translates to queued keys with burst publish
    // suppression until drain; unknown menu-action dropped, never
    // injected as text; toggle off publishes nothing, no shm.
#if !defined( _WIN32 )
    {
        struct NoDefsAdapter : MockAdapter {
            explicit NoDefsAdapter( World &w ) : MockAdapter( w ) {}
            bool defs_ready() const override { return false; }
        };
        const std::string path = "out/mm-test.sock";
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
        World w = make_house();
        NoDefsAdapter ad( w );
        Frontend &fe = Frontend::instance();
        ::setenv( "CDDA_VOXEL_UI_PUBLISH", "1", 1 );
        fe.enable( ad, path );
        bool ok = fe.poll_peer();
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        auto read_frame = [&]( ipc::EnvelopeT &env, int timeout_ms ) -> bool {
            auto read_exact = [&]( uint8_t *dst, size_t n ) -> bool {
                size_t got = 0;
                while( got < n ) {
                    pollfd pfd{ client, POLLIN, 0 };
                    if( ::poll( &pfd, 1, timeout_ms ) <= 0 ) { return false; }
                    const ssize_t r = ::recv( client, dst + got, n - got, 0 );
                    if( r <= 0 ) { return false; }
                    got += static_cast<size_t>( r );
                }
                return true;
            };
            uint8_t hdr[4];
            if( !read_exact( hdr, 4 ) ) { return false; }
            const uint32_t len = static_cast<uint32_t>( hdr[0] ) |
                                 ( static_cast<uint32_t>( hdr[1] ) << 8 ) |
                                 ( static_cast<uint32_t>( hdr[2] ) << 16 ) |
                                 ( static_cast<uint32_t>( hdr[3] ) << 24 );
            if( len == 0 || len > kMaxFrame ) { return false; }
            std::vector<uint8_t> payload( len );
            return read_exact( payload.data(), len ) &&
                   decode_payload( payload.data(), len, env );
        };
        auto send_msg = [&]( ipc::MessageUnion &msg ) -> bool {
            const std::vector<uint8_t> frame = frame_message( msg );
            return ::send( client, frame.data(), frame.size(), 0 ) ==
                   static_cast<ssize_t>( frame.size() );
        };
        ipc::EnvelopeT env;
        ok &= fe.poll_peer(); // accept + Hello
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_Hello;
        // Ack + Modern style, pre-defs: no TileDefs may follow.
        ipc::MessageUnion ack_msg;
        ipc::HelloAckT ack;
        ack.protocol_version = kProtocolVersion;
        ack.capabilities = { "ui-publish-v1", "ui-shm-v1" };
        ack_msg.Set( ack );
        ok &= send_msg( ack_msg );
        ipc::MessageUnion style_msg;
        ipc::UiStyleRequestT style;
        style.ui_publish = true;
        style.global_style = ipc::MenuStyle_Modern;
        style_msg.Set( style );
        ok &= send_msg( style_msg );
        ok &= fe.poll_peer();
        ok &= fe.ack_received() && !fe.handshaken() && fe.ui_publish_active();
        {
            pollfd pfd{ client, POLLIN, 0 };
            ok &= ::poll( &pfd, 1, 100 ) == 0; // no TileDefs pre-defs
        }
        // Register + publish at depth 2: MenuView then UiFrame.
        MainMenuState st;
        st.tabs = { { "MOTD", 'm' }, { "New Game", 'n' } };
        st.tab = MmTabNewGame;
        st.sub_cursor = 0;
        st.sub_items = { "Custom Character", "Preset Character",
                         "Random Character", "Play Now!  (Default Scenario)",
                         "Play Now!" };
        st.version = "Version: 0.I-1 (Ito-1) Stable Release";
        fe.register_main_menu( main_menu_menu_data( st ), st.tab,
                               st.sub_cursor, 5 );
        UiGridFrame grid;
        grid.cols = 8;
        grid.rows = 3;
        grid.adaptor_stack_depth = 2;
        grid.cells.assign( 24, UiGridCell{} );
        ok &= fe.publish_ui( grid );
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_MenuView &&
             env.message.AsMenuView()->menu_id == "main-menu" &&
             env.message.AsMenuView()->rows.size() == 5;
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame &&
             env.message.AsUiFrame()->mode == ipc::UiMode_UiInput;
        // Depth 3 (sub-flow): grid-only UiFrame clears the menu.
        grid.adaptor_stack_depth = 3;
        grid.cells[0].codepoint = 'X';
        ok &= fe.publish_ui( grid );
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame &&
             env.message.AsUiFrame()->mode == ipc::UiMode_UiInput;
        // Back to depth 2: menu seats again.
        grid.adaptor_stack_depth = 2;
        grid.cells[0].codepoint = 'Y';
        ok &= fe.publish_ui( grid );
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_MenuView;
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame;
        // Click item 2: menu-action Text intercepted pre-defs,
        // translated to Down Down Enter in the input queue.
        ipc::MessageUnion click_msg;
        ipc::InputT click;
        click.kind = ipc::InputKind_Text;
        click.text = "menu-action:rem-menu-item-2";
        click_msg.Set( click );
        ok &= send_msg( click_msg );
        ok &= fe.poll_peer(); // pre-defs drain (F1 fix)
        ok &= fe.ui_dispatch_count() == 1 && fe.input().size() == 3;
        // Burst suppression: publish deferred while keys queued.
        const uint64_t pubs = fe.ui_publish_count();
        grid.cells[0].codepoint = 'Z';
        ok &= fe.publish_ui( grid ) && fe.ui_publish_count() == pubs;
        {
            pollfd pfd{ client, POLLIN, 0 };
            ok &= ::poll( &pfd, 1, 100 ) == 0; // nothing sent
        }
        QueuedInput q;
        ok &= fe.input().next( q ) && q.code == kWireKeyDown;
        ok &= fe.input().next( q ) && q.code == kWireKeyDown;
        ok &= fe.input().next( q ) && q.code == kWireKeyEnter;
        // Drained: publish goes out (MenuView + UiFrame).
        ok &= fe.publish_ui( grid ) && fe.ui_publish_count() == pubs + 1;
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_MenuView;
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame;
        // Unknown menu-action: dropped, never queued as text.
        ipc::MessageUnion bogus_msg;
        ipc::InputT bogus;
        bogus.kind = ipc::InputKind_Text;
        bogus.text = "menu-action:nope-1";
        bogus_msg.Set( bogus );
        ok &= send_msg( bogus_msg );
        ok &= fe.poll_peer();
        ok &= fe.ui_dispatch_dropped() == 1 && fe.input().empty();
        // Plain text still queues verbatim (name entry shape).
        ipc::MessageUnion text_msg;
        ipc::InputT text;
        text.kind = ipc::InputKind_Text;
        text.text = "Ada";
        text_msg.Set( text );
        ok &= send_msg( text_msg );
        ok &= fe.poll_peer();
        ok &= fe.input().next( q ) && q.kind == QueuedInput::Kind::Text &&
              q.text == "Ada";
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        // Toggle OFF: no publish, no shm file created.
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
        ::unsetenv( "CDDA_VOXEL_UI_PUBLISH" );
        fe.enable( ad, path );
        ok &= fe.poll_peer();
        client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        ok &= fe.poll_peer();
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_Hello;
        ok &= send_msg( ack_msg ); // caps present, no style request
        ok &= fe.poll_peer();
        ok &= !fe.ui_publish_active() && !fe.publish_ui( grid );
        {
            pollfd pfd{ client, POLLIN, 0 };
            ok &= ::poll( &pfd, 1, 100 ) == 0;
            ok &= ::access( ( path + ".ui-shm" ).c_str(), F_OK ) != 0;
        }
        report( "MM2", ok,
                "registry seats main-menu at depth2, grid fallback depth3, pre-defs drain, menu-action dispatch+burst suppression, toggle-off inert/no-shm" );
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
    }
#endif

    // ---------- WG1 world/prompt builders (fork UI publish F2) ----------
    // Pure builders vs sim worldgen conventions + upstream
    // cursor semantics: worldgen rows/tabs/detail/buttons, no
    // seed row, pick-world page window with no create entry,
    // prompt options, text-input edit fields; click
    // translations simulated against the upstream key rules
    // for every (cursor, target) pair.
    {
        WorldgenState ws;
        ws.world_name = "Alpha";
        ws.cursor = 1;
        ws.option_count = 17;
        ws.sliders = {
            { "Cities", "Suburbia", "default size", { "Suburbia", "Cityscape", "Megacity" }, 0, 3 },
            { "Difficulty", "Classic", "classic desc", { "Cakewalk?", "Classic" }, 1, 2 },
            { "Items", "Normal", "normal desc", { "Scarce", "Normal", "Plenty" }, 1, 3 },
        };
        UiMenuData m = worldgen_menu_data( ws );
        bool ok = m.menu_id == "worldgen" && m.title == "World options" &&
                  m.cursor == 1 && m.tabs.size() == 5 &&
                  m.tabs[0].id == "wg-tab-world" && m.tabs[0].selected &&
                  m.tabs[4].id == "wg-tab-mods" &&
                  m.rows.size() == 7 && m.rows[0].id == "wg-name" &&
                  m.rows[0].checked_text == "Alpha" &&
                  m.rows[1].id == "wg-slider-0" && m.rows[1].selected &&
                  m.rows[1].ordinal == 1 &&
                  m.rows[1].columns.size() == 3 &&
                  m.rows[4].id == "wg-action-finish" &&
                  m.rows[4].label == "Create world (f)" &&
                  m.rows[5].id == "wg-action-reset" &&
                  m.rows[6].id == "wg-action-randomize" &&
                  m.header_line == "World: Alpha" && m.match_count == 17 &&
                  m.flags == std::vector<std::string>( { "state:basic", "tab:world" } ) &&
                  !m.has_edit && m.has_detail &&
                  m.detail.title == "Cities: Suburbia";
        bool has_create = false, has_seed = false;
        for( const auto &b : m.detail.buttons ) {
            has_create |= b.id == "wg-create" && b.selected;
        }
        for( const auto &r : m.rows ) { has_seed |= r.id == "wg-seed"; }
        ok &= has_create && !has_seed;
        // Custom-opts detail + noname checked text.
        ws.custom_opts = true;
        ws.noname = true;
        ws.world_name.clear();
        m = worldgen_menu_data( ws );
        ok &= m.rows[0].checked_text == "(no name entered)" &&
              m.rows[1].detail.rfind( "Custom", 0 ) == 0 &&
              m.header_line.find( "Custom options" ) != std::string::npos;
        // Worldgen click translation vs upstream semantics:
        // Up/Down wrap [0, sliders+2), Left/Right move within
        // the action row [finish, sliders+3] (and Left from a
        // slider would adjust it -- translation must never
        // emit Left/Right except between action rows).
        for( int cur = 0; cur < 7 && ok; ++cur ) {
            for( int target = 0; target < 7 && ok; ++target ) {
                UiDispatchState st;
                st.cursor = cur;
                st.sliders = 3;
                st.count = 7;
                const auto keys = worldgen_row_click_keys( st, target, true );
                int at = cur;
                for( size_t i = 0; i + 1 < keys.size(); ++i ) {
                    if( keys[i] == kWireKeyDown ) {
                        at = at >= 4 ? 0 : at + 1;
                    } else if( keys[i] == kWireKeyUp ) {
                        at = at <= 0 ? 4 : at - 1;
                    } else if( keys[i] == kWireKeyRight ) {
                        ok &= at >= 4 && at < 6;
                        at = std::min( 6, at + 1 );
                    } else if( keys[i] == kWireKeyLeft ) {
                        ok &= at > 4;
                        at = std::max( 4, at - 1 );
                    } else {
                        ok = false;
                    }
                }
                ok &= at == target && !keys.empty() &&
                      keys.back() == kWireKeyEnter;
            }
        }
        // Slider stepper from the action row: Left back to
        // Finish, wrap to slider, then Right.
        {
            UiDispatchState st;
            st.cursor = 6;
            st.sliders = 3;
            ok &= worldgen_slider_stepper_keys( st, 0, 1 ) ==
                  std::vector<int32_t>( { kWireKeyLeft, kWireKeyLeft,
                                          kWireKeyDown, kWireKeyDown,
                                          kWireKeyRight } );
            ok &= worldgen_slider_stepper_keys( st, 3, 1 ).empty();
            ok &= worldgen_row_click_keys( st, 7, true ).empty();
        }
        // pick-world: page window, no create entry, page tabs.
        PickWorldState ps;
        for( int i = 0; i < 25; ++i ) {
            ps.worlds.push_back( { "W" + std::to_string( i ), i % 3 } );
        }
        ps.cursor = 22;
        ps.page = 1;
        ps.page_size = 20;
        m = pick_world_menu_data( ps );
        ok &= m.menu_id == "pick-world" && m.rows.size() == 5 &&
              m.rows[0].id == "wg-pick-row-20" && m.rows[2].selected &&
              m.rows[2].ordinal == 22 && m.tabs.size() == 2 &&
              m.tabs[1].selected && m.match_count == 25;
        for( const auto &r : m.rows ) {
            ok &= r.label.find( "Create" ) == std::string::npos;
        }
        {
            UiDispatchState st;
            st.cursor = 22;
            st.count = 25;
            st.page = 1;
            st.pages = 2;
            st.page_size = 20;
            // Same page wrap-shortest: 22 -> 20 is Up Up.
            ok &= pick_world_click_keys( st, 20 ) ==
                  std::vector<int32_t>( { kWireKeyUp, kWireKeyUp, kWireKeyEnter } );
            // Other page: Tab (wraps to page 0, sel=0), Down x3.
            ok &= pick_world_click_keys( st, 3 ) ==
                  std::vector<int32_t>( { kWireKeyTab, kWireKeyDown, kWireKeyDown,
                                          kWireKeyDown, kWireKeyEnter } );
            ok &= pick_world_page_keys( st, 0 ) ==
                  std::vector<int32_t>( { kWireKeyTab } );
            ok &= pick_world_page_keys( st, 1 ).empty();
            ok &= pick_world_click_keys( st, 25 ).empty();
        }
        // Prompt: query_yn shape, cursor on No, cancel button
        // only when allow_cancel, anykey continue.
        PromptState pr;
        pr.category = "YESNO";
        pr.message = "Are you SURE you're finished?";
        pr.options = { "(Y)es", "(N)o" };
        pr.cursor = 1;
        m = prompt_menu_data( pr );
        ok &= m.menu_id == "prompt" && m.rows.size() == 2 &&
              m.rows[1].selected && m.rows[0].action_keys.empty() &&
              m.detail.title == pr.message && m.detail.buttons.empty();
        pr.allow_cancel = true;
        m = prompt_menu_data( pr );
        ok &= m.detail.buttons.size() == 1 &&
              m.detail.buttons[0].id == "prompt-cancel";
        {
            UiDispatchState st;
            st.cursor = 1;
            st.count = 2;
            ok &= prompt_option_click_keys( st, 0 ) ==
                  std::vector<int32_t>( { kWireKeyRight, kWireKeyEnter } );
            ok &= prompt_option_click_keys( st, 2 ).empty();
        }
        pr.options.clear();
        pr.allow_cancel = false;
        pr.allow_anykey = true;
        m = prompt_menu_data( pr );
        ok &= m.rows.empty() && m.list_note == pr.message &&
              m.detail.buttons.size() == 1 &&
              m.detail.buttons[0].id == "prompt-continue";
        // Text input: edit fields present, numeric flag.
        TextInputState ti;
        ti.title = "World name:";
        ti.text = "Alp";
        ti.description = "Press [*] to randomize.";
        m = text_input_menu_data( ti );
        ok &= m.menu_id == "text-input" && m.has_edit &&
              m.edit_prompt == "World name:" && m.edit_text == "Alp" &&
              m.detail.description == ti.description &&
              m.detail.buttons.size() == 2;
        ti.numeric = true;
        m = text_input_menu_data( ti );
        ok &= m.flags.back() == "numeric";
        report( "WG1", ok,
                "worldgen/pick-world/prompt/text builders mirror sim+upstream shapes; click translations exact vs upstream cursor rules (all pairs)" );
    }

    // ---------- WG2 surface stack + dispatch (F2) ----------
    // Socket-level: main-menu (depth 2) -> worldgen (3) ->
    // prompt (4) seats in stack order; prompt exit pops back
    // to worldgen; unregistered deeper surface (advanced)
    // grid-falls-back; underlying re-register does not steal
    // the seat; menu-action dispatch per seated surface;
    // click for a non-seated surface drops.
#if !defined( _WIN32 )
    {
        struct NoDefsAdapter2 : MockAdapter {
            explicit NoDefsAdapter2( World &w ) : MockAdapter( w ) {}
            bool defs_ready() const override { return false; }
        };
        const std::string path = "out/wg-test.sock";
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
        World w = make_house();
        NoDefsAdapter2 ad( w );
        Frontend &fe = Frontend::instance();
        ::setenv( "CDDA_VOXEL_UI_PUBLISH", "1", 1 );
        fe.enable( ad, path );
        bool ok = fe.poll_peer();
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        auto read_frame = [&]( ipc::EnvelopeT &env, int timeout_ms ) -> bool {
            auto read_exact = [&]( uint8_t *dst, size_t n ) -> bool {
                size_t got = 0;
                while( got < n ) {
                    pollfd pfd{ client, POLLIN, 0 };
                    if( ::poll( &pfd, 1, timeout_ms ) <= 0 ) { return false; }
                    const ssize_t r = ::recv( client, dst + got, n - got, 0 );
                    if( r <= 0 ) { return false; }
                    got += static_cast<size_t>( r );
                }
                return true;
            };
            uint8_t hdr[4];
            if( !read_exact( hdr, 4 ) ) { return false; }
            const uint32_t len = static_cast<uint32_t>( hdr[0] ) |
                                 ( static_cast<uint32_t>( hdr[1] ) << 8 ) |
                                 ( static_cast<uint32_t>( hdr[2] ) << 16 ) |
                                 ( static_cast<uint32_t>( hdr[3] ) << 24 );
            if( len == 0 || len > kMaxFrame ) { return false; }
            std::vector<uint8_t> payload( len );
            return read_exact( payload.data(), len ) &&
                   decode_payload( payload.data(), len, env );
        };
        auto send_msg = [&]( ipc::MessageUnion &msg ) -> bool {
            const std::vector<uint8_t> frame = frame_message( msg );
            return ::send( client, frame.data(), frame.size(), 0 ) ==
                   static_cast<ssize_t>( frame.size() );
        };
        auto send_action = [&]( const std::string &id ) -> bool {
            ipc::MessageUnion msg;
            ipc::InputT in;
            in.kind = ipc::InputKind_Text;
            in.text = "menu-action:" + id;
            msg.Set( in );
            return send_msg( msg ) && fe.poll_peer();
        };
        ipc::EnvelopeT env;
        ok &= fe.poll_peer();
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_Hello;
        ipc::MessageUnion ack_msg;
        ipc::HelloAckT ack;
        ack.protocol_version = kProtocolVersion;
        ack.capabilities = { "ui-publish-v1", "ui-shm-v1" };
        ack_msg.Set( ack );
        ok &= send_msg( ack_msg );
        ipc::MessageUnion style_msg;
        ipc::UiStyleRequestT style;
        style.ui_publish = true;
        style.global_style = ipc::MenuStyle_Modern;
        style_msg.Set( style );
        ok &= send_msg( style_msg );
        ok &= fe.poll_peer() && fe.ui_publish_active();

        UiGridFrame grid;
        grid.cols = 8;
        grid.rows = 3;
        grid.cells.assign( 24, UiGridCell{} );
        auto publish_at = [&]( int depth, char mark ) {
            grid.adaptor_stack_depth = depth;
            grid.cells[0].codepoint = static_cast<uint32_t>( mark );
            return fe.publish_ui( grid );
        };
        auto expect_menu = [&]( const char *menu_id ) {
            bool good = read_frame( env, 2000 ) &&
                        env.message.type == ipc::Message_MenuView &&
                        env.message.AsMenuView()->menu_id == menu_id;
            good = good && read_frame( env, 2000 ) &&
                   env.message.type == ipc::Message_UiFrame &&
                   env.message.AsUiFrame()->mode == ipc::UiMode_UiInput;
            return good;
        };
        auto expect_grid_only = [&]() {
            return read_frame( env, 2000 ) &&
                   env.message.type == ipc::Message_UiFrame &&
                   env.message.AsUiFrame()->mode == ipc::UiMode_UiInput;
        };

        // Main menu at depth 2.
        MainMenuState mm;
        mm.tabs = { { "MOTD", 'm' }, { "New Game", 'n' } };
        mm.tab = MmTabNewGame;
        mm.sub_items = { "Custom Character" };
        fe.register_main_menu( main_menu_menu_data( mm ), mm.tab, 0, 1 );
        ok &= publish_at( 2, 'a' ) && expect_menu( "main-menu" );
        // Worldgen registers (new key pushes top), seats at 3.
        WorldgenState ws;
        ws.world_name = "Alpha";
        ws.sliders = { { "Cities", "Suburbia", "d", { "Suburbia" }, 0, 1 } };
        UiDispatchState wg_st;
        wg_st.cursor = 0;
        wg_st.sliders = 1;
        wg_st.count = 5;
        fe.register_surface( "worldgen", worldgen_menu_data( ws ), wg_st );
        ok &= publish_at( 3, 'b' ) && expect_menu( "worldgen" );
        // Main menu re-registers beneath: seat stays worldgen.
        fe.register_main_menu( main_menu_menu_data( mm ), mm.tab, 0, 1 );
        ok &= fe.surface_keys() ==
              std::vector<std::string>( { "main-menu", "worldgen" } );
        ok &= publish_at( 3, 'c' ) && expect_menu( "worldgen" );
        // Prompt over worldgen at depth 4.
        PromptState pr;
        pr.category = "YESNO";
        pr.message = "Are you SURE you're finished?";
        pr.options = { "(Y)es", "(N)o" };
        pr.cursor = 1;
        UiDispatchState pr_st;
        pr_st.cursor = 1;
        pr_st.count = 2;
        fe.register_surface( "prompt", prompt_menu_data( pr ), pr_st );
        ok &= publish_at( 4, 'd' ) && expect_menu( "prompt" );
        // Click Yes: Right (wrap 1->0) + Enter queued.
        const uint64_t dispatched = fe.ui_dispatch_count();
        ok &= send_action( "prompt-opt-0" );
        ok &= fe.ui_dispatch_count() == dispatched + 1 &&
              fe.input().size() == 2;
        QueuedInput q;
        ok &= fe.input().next( q ) && q.code == kWireKeyRight;
        ok &= fe.input().next( q ) && q.code == kWireKeyEnter;
        // Prompt exits: depth 3 publish pops it, worldgen seats.
        ok &= publish_at( 3, 'e' ) && expect_menu( "worldgen" );
        ok &= fe.surface_keys() ==
              std::vector<std::string>( { "main-menu", "worldgen" } );
        // Click for the popped prompt drops, never queues.
        const uint64_t dropped = fe.ui_dispatch_dropped();
        ok &= send_action( "prompt-opt-0" );
        ok &= fe.ui_dispatch_dropped() == dropped + 1 && fe.input().empty();
        // Advanced options (unregistered, depth 4): grid only.
        ok &= publish_at( 4, 'f' ) && expect_grid_only();
        // Back to worldgen depth: seats again. wg-create -> 'f'.
        ok &= publish_at( 3, 'g' ) && expect_menu( "worldgen" );
        ok &= send_action( "wg-create" );
        ok &= fe.input().next( q ) && q.code == 'f';
        // Text input over worldgen: buffer republish shape.
        TextInputState ti;
        ti.title = "World name:";
        ti.text = "Alp";
        fe.register_surface( "text-input", text_input_menu_data( ti ),
                             UiDispatchState{} );
        ok &= publish_at( 4, 'h' );
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_MenuView &&
             env.message.AsMenuView()->menu_id == "text-input" &&
             env.message.AsMenuView()->edit_text == "Alp" &&
             env.message.AsMenuView()->edit_prompt == "World name:";
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame;
        // Exit text + worldgen: main menu seats at depth 2.
        ok &= publish_at( 2, 'i' ) && expect_menu( "main-menu" );
        ok &= fe.surface_keys() == std::vector<std::string>( { "main-menu" } );
        report( "WG2", ok,
                "surface stack seats/pops by bound depth, prompt/worldgen/text dispatch, advanced grid fallback, stale click drops" );
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
        ::unsetenv( "CDDA_VOXEL_UI_PUBLISH" );
    }
#endif

    // ---------- CG1 chargen builder (fork UI publish F3) ----------
    // Pure builder vs sim chargen conventions for all 8
    // classic tabs (steps/subtabs/header/rows/headings/
    // buttons/flags/footer), pool header shapes for
    // FREEFORM/ONE_POOL/MULTI_POOL/TRANSFER facts, Review
    // verdicts, and click translations simulated against
    // upstream cursor rules for every (cursor, target)
    // pair (list wrap, traits pages, skills header skip,
    // picker disabled skip, tab jumps never completing).
    {
        auto cg_state = []( int tab ) {
            ChargenState cs;
            cs.tab = tab;
            cs.pool = CgPoolFreeform;
            cs.points_line = "Survivor";
            cs.name = "Test";
            cs.prof_name = "Unemployed";
            return cs;
        };
        auto has_button = []( const UiMenuData & m, const char *id,
                              bool enabled ) {
            for( const auto &b : m.detail.buttons ) {
                if( b.id == id ) { return b.enabled == enabled; }
            }
            return false;
        };
        bool ok = true;
        // Points tab: step scenario + subtabs, pool rows.
        {
            ChargenState cs = cg_state( 0 );
            cs.entries = { { "Survivor", "no limits", "selected" },
                           { "Legacy: Multiple pools", "separate", "" },
                           { "Legacy: Single pool", "shared", "" }
                         };
            cs.cursor = 0;
            cs.detail_title = "Survivor";
            UiMenuData m = chargen_menu_data( cs );
            ok &= m.menu_id == "chargen" && m.title == "New character" &&
                  m.tabs.size() == 6 && m.tabs[0].id == "cg-step-scenario" &&
                  m.tabs[0].selected && m.subtabs.size() == 2 &&
                  m.subtabs[0].id == "cg-sub-scenario" && !m.subtabs[0].selected &&
                  m.subtabs[1].id == "cg-sub-points" && m.subtabs[1].selected &&
                  m.header_line == "Survivor · Test / Unemployed" &&
                  m.flags == std::vector<std::string>(
                      { "step:scenario", "classic-tab:0" } ) &&
                  m.match_count == 3 && m.rows.size() == 3 &&
                  m.rows[0].id == "cg-row-0" && m.rows[0].selected &&
                  has_button( m, "cg-choose", true ) &&
                  has_button( m, "cg-randomize", true ) &&
                  has_button( m, "cg-reset", false ) &&
                  has_button( m, "cg-next", true ) &&
                  has_button( m, "cg-quit", true );
        }
        // Scenario tab: search/match, calendar buttons,
        // randomize disabled (upstream never registers it).
        {
            ChargenState cs = cg_state( 1 );
            for( int i = 0; i < 25; ++i ) {
                ChargenEntry e;
                e.label = "Scen " + std::to_string( i );
                e.checked = "0 pts";
                cs.entries.push_back( e );
            }
            cs.cursor = 20;
            cs.filter = "scen";
            UiMenuData m = chargen_menu_data( cs );
            ok &= m.subtabs[0].selected && m.search_text == "scen" &&
                  m.match_count == 25 && m.rows.size() == 18 &&
                  m.rows[0].ordinal == 3 && m.rows[17].ordinal == 20 &&
                  m.rows[17].selected &&
                  has_button( m, "cg-sort", true ) &&
                  has_button( m, "cg-filter-reset", true ) &&
                  has_button( m, "cg-gender", true ) &&
                  has_button( m, "cg-date-cataclysm", true ) &&
                  has_button( m, "cg-randomize", false );
            cs.entries.clear();
            m = chargen_menu_data( cs );
            ok &= m.list_note == "No matches for this search." &&
                  has_button( m, "cg-choose", false );
        }
        // Traits: headings as runs, counts, never collapsed.
        {
            ChargenState cs = cg_state( 5 );
            for( int i = 0; i < 4; ++i ) {
                ChargenEntry e;
                e.label = "Pos " + std::to_string( i );
                e.section = 0;
                cs.entries.push_back( e );
            }
            for( int i = 0; i < 3; ++i ) {
                ChargenEntry e;
                e.label = "Neg " + std::to_string( i );
                e.section = 1;
                cs.entries.push_back( e );
            }
            cs.cursor = 5;
            UiMenuData m = chargen_menu_data( cs );
            ok &= m.tabs[3].selected && m.rows.size() == 9 &&
                  m.rows[0].kind == UiRowKind::Heading &&
                  m.rows[0].id == "cg-heading-positive" &&
                  m.rows[0].count == 4 && !m.rows[0].collapsed &&
                  m.rows[5].id == "cg-heading-negative" &&
                  m.rows[5].count == 3 && m.rows[7].selected &&
                  m.rows[7].ordinal == 5 &&
                  has_button( m, "cg-randomize", true );
        }
        // Stats/Skills: steppers, randomize disabled.
        {
            ChargenState cs = cg_state( 4 );
            cs.stat_value = 8;
            cs.stat_max = 20;
            for( int i = 0; i < 4; ++i ) {
                ChargenEntry e;
                e.label = "Stat";
                e.columns = { "8", "25", "average human" };
                e.count = 8;
                cs.entries.push_back( e );
            }
            UiMenuData m = chargen_menu_data( cs );
            ok &= m.match_count == -1 &&
                  has_button( m, "cg-stat-minus", true ) &&
                  has_button( m, "cg-stat-plus", true ) &&
                  has_button( m, "cg-randomize", false );
            cs = cg_state( 6 );
            cs.skill_allocated = 0;
            cs.entries = { { "Melee", "melee", "0" } };
            m = chargen_menu_data( cs );
            ok &= has_button( m, "cg-skill-minus", false ) &&
                  has_button( m, "cg-skill-plus", true ) &&
                  has_button( m, "cg-randomize", false );
        }
        // Review verdicts per pool facts + begin/no-next.
        {
            ChargenState cs = cg_state( 7 );
            cs.entries.assign( 7, ChargenEntry{} );
            UiMenuData m = chargen_menu_data( cs );
            ok &= m.detail.has_verdict && m.detail.verdict_ok &&
                  m.detail.verdict == "Valid build." &&
                  has_button( m, "cg-begin", true ) &&
                  has_button( m, "cg-reroll", false ) &&
                  !has_button( m, "cg-next", true ) &&
                  !has_button( m, "cg-next", false );
            cs.pool = CgPoolMulti;
            cs.points_line = "Points left: 4+0-2=2";
            cs.unspent = true;
            m = chargen_menu_data( cs );
            ok &= m.detail.verdict_ok &&
                  m.detail.verdict.find( "discarded" ) != std::string::npos &&
                  m.header_line.rfind( "Points left: 4+0-2=2", 0 ) == 0;
            cs.overspend = "Too many trait points allocated";
            m = chargen_menu_data( cs );
            ok &= !m.detail.verdict_ok &&
                  m.detail.verdict.rfind( "Invalid build: ", 0 ) == 0;
            cs.tab = 5;
            m = chargen_menu_data( cs );
            ok &= !m.detail.notes.empty() &&
                  m.detail.notes.back().rfind( "Invalid build: ", 0 ) == 0;
        }
        // Tab jumps: all pairs land on target, NEXT_TAB
        // never emitted from tab 7 (completion), PREV_TAB
        // carries Shift.
        for( int from = 0; from < 8 && ok; ++from ) {
            for( int to = 0; to < 8 && ok; ++to ) {
                const auto keys = chargen_tab_jump_keys( from, to );
                int at = from;
                for( const ChargenKey &k : keys ) {
                    ok &= k.code == kWireKeyTab;
                    if( k.modifiers == 0 ) {
                        ok &= at != 7; // would complete chargen
                        at = ( at + 1 ) % 8;
                    } else {
                        ok &= k.modifiers == kModShift;
                        at = ( at + 7 ) % 8;
                    }
                }
                ok &= at == to;
            }
        }
        // List row clicks: wrap-shortest + Enter, all pairs.
        for( int cur = 0; cur < 12 && ok; ++cur ) {
            for( int target = 0; target < 12 && ok; ++target ) {
                UiDispatchState st;
                st.tab = 2;
                st.cursor = cur;
                st.count = 12;
                const auto keys = chargen_row_click_keys( st, target );
                int at = cur;
                for( size_t i = 0; i + 1 < keys.size(); ++i ) {
                    if( keys[i].code == kWireKeyDown ) {
                        at = ( at + 1 ) % 12;
                    } else if( keys[i].code == kWireKeyUp ) {
                        at = ( at + 11 ) % 12;
                    } else { ok = false; }
                }
                ok &= at == target && !keys.empty() &&
                      keys.back().code == kWireKeyEnter;
            }
        }
        // Traits row clicks vs upstream page/line rules:
        // Left/Right cycle non-empty pages, Up/Down wrap
        // within page. Page sizes incl. an empty page.
        for( const auto &sizes : { std::vector<int>{ 5, 4, 3 },
                                   std::vector<int>{ 5, 4, 0 },
                                   std::vector<int>{ 1, 1, 1 } } ) {
            const int total = sizes[0] + sizes[1] + sizes[2];
            for( int cur_page = 0; cur_page < 3 && ok; ++cur_page ) {
                if( sizes[cur_page] == 0 ) { continue; }
                for( int cur_line = 0; cur_line < sizes[cur_page] && ok;
                     ++cur_line ) {
                    for( int target = 0; target < total && ok; ++target ) {
                        UiDispatchState st;
                        st.tab = 5;
                        st.count = total;
                        st.aux = { cur_page, sizes[0], sizes[1], sizes[2],
                                   1 % std::max( 1, sizes[0] ),
                                   2 % std::max( 1, sizes[1] ),
                                   0 };
                        st.cursor = ( cur_page == 0 ? 0
                                      : cur_page == 1 ? sizes[0]
                                      : sizes[0] + sizes[1] ) + cur_line;
                        const auto keys =
                            chargen_row_click_keys( st, target );
                        int page = cur_page;
                        int lines[3] = { 1 % std::max( 1, sizes[0] ),
                                         2 % std::max( 1, sizes[1] ), 0
                                       };
                        lines[cur_page] = cur_line;
                        auto cycle = [&]( int dir ) {
                            for( int i = 0; i < 3; ++i ) {
                                page = ( page + dir + 3 ) % 3;
                                if( sizes[page] > 0 ) { return; }
                            }
                        };
                        for( size_t i = 0; i + 1 < keys.size(); ++i ) {
                            if( keys[i].code == kWireKeyRight ) {
                                cycle( 1 );
                            } else if( keys[i].code == kWireKeyLeft ) {
                                cycle( -1 );
                            } else if( keys[i].code == kWireKeyDown ) {
                                lines[page] = ( lines[page] + 1 ) % sizes[page];
                            } else if( keys[i].code == kWireKeyUp ) {
                                lines[page] = ( lines[page] + sizes[page] - 1 ) %
                                              sizes[page];
                            } else { ok = false; }
                        }
                        const int at = ( page == 0 ? 0
                                         : page == 1 ? sizes[0]
                                         : sizes[0] + sizes[1] ) + lines[page];
                        ok &= at == target && !keys.empty() &&
                              keys.back().code == kWireKeyEnter;
                    }
                }
            }
        }
        // Skills row clicks vs navigate+header-skip, and
        // stepper = move + Left/Right (no Enter).
        {
            // cur_pos layout: H s s H s s s H s (total 9)
            const std::vector<int> pos = { 1, 2, 4, 5, 6, 8 };
            for( int cur = 0; cur < 6 && ok; ++cur ) {
                for( int target = 0; target < 6 && ok; ++target ) {
                    UiDispatchState st;
                    st.tab = 6;
                    st.cursor = cur;
                    st.count = 6;
                    st.aux = pos;
                    st.aux_cursor = pos[cur];
                    st.total = 9;
                    const auto keys = chargen_row_click_keys( st, target );
                    int at = pos[cur];
                    auto is_skill = [&]( int p ) {
                        return std::find( pos.begin(), pos.end(), p ) !=
                               pos.end();
                    };
                    for( const ChargenKey &k : keys ) {
                        const int dir = k.code == kWireKeyDown ? 1 : -1;
                        ok &= k.code == kWireKeyDown || k.code == kWireKeyUp;
                        do {
                            at = ( at + dir + 9 ) % 9;
                        } while( !is_skill( at ) );
                    }
                    ok &= at == pos[target];
                }
            }
            UiDispatchState st;
            st.tab = 4;
            st.cursor = 0;
            st.count = 4;
            const auto keys = chargen_stepper_keys( st, 2, 1 );
            ok &= keys.size() == 3 && keys[0].code == kWireKeyDown &&
                  keys[2].code == kWireKeyRight;
            ok &= chargen_stepper_keys( st, 4, 1 ).empty();
        }
        // Action ids: search, name-edit, pool cycle,
        // randomize gating, heading/reset drop.
        {
            UiDispatchState st;
            st.tab = 1;
            st.count = 5;
            ok &= chargen_action_keys( st, "cg-search" ).size() == 1 &&
                  chargen_action_keys( st, "cg-search" )[0].code == 'f';
            ok &= chargen_action_keys( st, "cg-randomize" ).empty();
            st.tab = 2;
            ok &= chargen_action_keys( st, "cg-randomize" )[0].code == '*';
            st.tab = 7;
            st.cursor = 3;
            st.count = 7;
            const auto keys = chargen_action_keys( st, "cg-name-edit" );
            ok &= keys.size() == 4 && keys.back().code == kWireKeyEnter;
            ok &= chargen_action_keys( st, "cg-heading-positive" ).empty();
            ok &= chargen_action_keys( st, "cg-reset" ).empty();
            st.tab = 0;
            st.cursor = 0;
            st.count = 3;
            st.aux = { 0 };
            const auto cycle = chargen_action_keys( st, "cg-randomize" );
            ok &= cycle.size() == 2 && cycle[0].code == kWireKeyDown &&
                  cycle[1].code == kWireKeyEnter;
        }
        // Picker builder + disabled-skip clicks, all pairs.
        {
            PickerState ps;
            ps.title = "Select gender";
            ps.entries = { { "Female", "", "", true },
                           { "Male", "", "", true },
                           { "Other", "", "", false },
                           { "Random", "", "", true }
                         };
            ps.cursor = 1;
            UiMenuData m = chargen_picker_menu_data( ps );
            ok &= m.menu_id == "chargen-picker" && m.rows.size() == 4 &&
                  m.rows[1].selected && !m.rows[2].enabled &&
                  m.detail.title == "Male";
            for( int cur = 0; cur < 4 && ok; ++cur ) {
                if( cur == 2 ) { continue; }
                for( int target = 0; target < 4 && ok; ++target ) {
                    UiDispatchState st;
                    st.cursor = cur;
                    st.count = 4;
                    st.enabled = { 1, 1, 0, 1 };
                    const auto keys =
                        chargen_picker_row_click_keys( st, target );
                    if( target == 2 ) {
                        ok &= keys.empty();
                        continue;
                    }
                    int at = cur;
                    for( size_t i = 0; i + 1 < keys.size(); ++i ) {
                        const int dir = keys[i].code == kWireKeyDown ? 1 : -1;
                        do {
                            at = ( at + dir + 4 ) % 4;
                        } while( at == 2 );
                    }
                    ok &= at == target && !keys.empty() &&
                          keys.back().code == kWireKeyEnter;
                }
            }
        }
        report( "CG1", ok,
                "chargen builder mirrors sim steps/subtabs/header/headings/buttons/verdicts all 8 tabs + pool shapes; click translations exact vs upstream cursor/page/header/disabled rules (all pairs); tab jumps never complete" );
    }

    // ---------- CG2 chargen surface stack + dispatch (F3) ----------
    // Socket-level: main-menu -> chargen (tab jump dispatch
    // incl. Shift+Tab modifiers) -> picker over chargen ->
    // prompt over chargen -> pop back -> main-menu
    // re-register clears chargen (picker gate).
#if !defined( _WIN32 )
    {
        struct NoDefsAdapter3 : MockAdapter {
            explicit NoDefsAdapter3( World &w ) : MockAdapter( w ) {}
            bool defs_ready() const override { return false; }
        };
        const std::string path = "out/cg-test.sock";
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
        World w = make_house();
        NoDefsAdapter3 ad( w );
        Frontend &fe = Frontend::instance();
        ::setenv( "CDDA_VOXEL_UI_PUBLISH", "1", 1 );
        fe.enable( ad, path );
        bool ok = fe.poll_peer();
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        auto read_frame = [&]( ipc::EnvelopeT &env, int timeout_ms ) -> bool {
            auto read_exact = [&]( uint8_t *dst, size_t n ) -> bool {
                size_t got = 0;
                while( got < n ) {
                    pollfd pfd{ client, POLLIN, 0 };
                    if( ::poll( &pfd, 1, timeout_ms ) <= 0 ) { return false; }
                    const ssize_t r = ::recv( client, dst + got, n - got, 0 );
                    if( r <= 0 ) { return false; }
                    got += static_cast<size_t>( r );
                }
                return true;
            };
            uint8_t hdr[4];
            if( !read_exact( hdr, 4 ) ) { return false; }
            const uint32_t len = static_cast<uint32_t>( hdr[0] ) |
                                 ( static_cast<uint32_t>( hdr[1] ) << 8 ) |
                                 ( static_cast<uint32_t>( hdr[2] ) << 16 ) |
                                 ( static_cast<uint32_t>( hdr[3] ) << 24 );
            if( len == 0 || len > kMaxFrame ) { return false; }
            std::vector<uint8_t> payload( len );
            return read_exact( payload.data(), len ) &&
                   decode_payload( payload.data(), len, env );
        };
        auto send_msg = [&]( ipc::MessageUnion &msg ) -> bool {
            const std::vector<uint8_t> frame = frame_message( msg );
            return ::send( client, frame.data(), frame.size(), 0 ) ==
                   static_cast<ssize_t>( frame.size() );
        };
        auto send_action = [&]( const std::string &id ) -> bool {
            ipc::MessageUnion msg;
            ipc::InputT in;
            in.kind = ipc::InputKind_Text;
            in.text = "menu-action:" + id;
            msg.Set( in );
            return send_msg( msg ) && fe.poll_peer();
        };
        ipc::EnvelopeT env;
        ok &= fe.poll_peer();
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_Hello;
        ipc::MessageUnion ack_msg;
        ipc::HelloAckT ack;
        ack.protocol_version = kProtocolVersion;
        ack.capabilities = { "ui-publish-v1", "ui-shm-v1" };
        ack_msg.Set( ack );
        ok &= send_msg( ack_msg );
        ipc::MessageUnion style_msg;
        ipc::UiStyleRequestT style;
        style.ui_publish = true;
        style.global_style = ipc::MenuStyle_Modern;
        style_msg.Set( style );
        ok &= send_msg( style_msg );
        ok &= fe.poll_peer() && fe.ui_publish_active();

        UiGridFrame grid;
        grid.cols = 8;
        grid.rows = 3;
        grid.cells.assign( 24, UiGridCell{} );
        auto publish_at = [&]( int depth, char mark ) {
            grid.adaptor_stack_depth = depth;
            grid.cells[0].codepoint = static_cast<uint32_t>( mark );
            return fe.publish_ui( grid );
        };
        auto expect_menu = [&]( const char *menu_id ) {
            bool good = read_frame( env, 2000 ) &&
                        env.message.type == ipc::Message_MenuView &&
                        env.message.AsMenuView()->menu_id == menu_id;
            good = good && read_frame( env, 2000 ) &&
                   env.message.type == ipc::Message_UiFrame &&
                   env.message.AsUiFrame()->mode == ipc::UiMode_UiInput;
            return good;
        };

        MainMenuState mm;
        mm.tabs = { { "MOTD", 'm' }, { "New Game", 'n' } };
        mm.tab = MmTabNewGame;
        mm.sub_items = { "Custom Character" };
        fe.register_main_menu( main_menu_menu_data( mm ), mm.tab, 0, 1 );
        ok &= publish_at( 2, 'a' ) && expect_menu( "main-menu" );
        // Chargen (Review tab) seats at depth 3.
        ChargenState cs;
        cs.tab = 7;
        cs.points_line = "Survivor";
        cs.name = "Test";
        cs.prof_name = "Unemployed";
        cs.entries.assign( 7, ChargenEntry{} );
        cs.cursor = 0;
        UiDispatchState cg_st;
        cg_st.tab = 7;
        cg_st.cursor = 0;
        cg_st.count = 7;
        fe.register_surface( "chargen", chargen_menu_data( cs ), cg_st );
        ok &= publish_at( 3, 'b' ) && expect_menu( "chargen" );
        ok &= fe.surface_registered( "chargen" );
        // Step click Review -> Stats: PREV_TAB x3 with Shift,
        // never NEXT_TAB (completion).
        ok &= send_action( "cg-step-stats" );
        QueuedInput q;
        for( int i = 0; i < 3; ++i ) {
            ok &= fe.input().next( q ) && q.code == kWireKeyTab &&
                  q.modifiers == kModShift;
        }
        ok &= fe.input().empty();
        // Picker over chargen at depth 4; row click dispatch.
        PickerState ps;
        ps.title = "Select gender";
        ps.entries = { { "Female", "", "", true },
                       { "Male", "", "", true }
                     };
        ps.cursor = 0;
        UiDispatchState pk_st;
        pk_st.cursor = 0;
        pk_st.count = 2;
        pk_st.enabled = { 1, 1 };
        fe.register_surface( "chargen-picker",
                             chargen_picker_menu_data( ps ), pk_st );
        ok &= publish_at( 4, 'c' ) && expect_menu( "chargen-picker" );
        ok &= send_action( "cg-pick-row-1" );
        ok &= fe.input().next( q ) && q.code == kWireKeyDown;
        ok &= fe.input().next( q ) && q.code == kWireKeyEnter;
        // Picker exits, chargen re-seats; prompt over it.
        ok &= publish_at( 3, 'd' ) && expect_menu( "chargen" );
        PromptState pr;
        pr.category = "YESNO";
        pr.message = "Are you SURE you're finished?";
        pr.options = { "(Y)es", "(N)o" };
        pr.cursor = 1;
        UiDispatchState pr_st;
        pr_st.cursor = 1;
        pr_st.count = 2;
        fe.register_surface( "prompt", prompt_menu_data( pr ), pr_st );
        ok &= publish_at( 4, 'e' ) && expect_menu( "prompt" );
        ok &= publish_at( 3, 'f' ) && expect_menu( "chargen" );
        // Quit to main menu: re-register clears chargen.
        fe.register_main_menu( main_menu_menu_data( mm ), mm.tab, 0, 1 );
        ok &= !fe.surface_registered( "chargen" ) &&
              !fe.surface_registered( "chargen-picker" );
        ok &= publish_at( 2, 'g' ) && expect_menu( "main-menu" );
        report( "CG2", ok,
                "chargen/picker/prompt stack seats+pops, Review step jump is Shift+Tab (never completion), picker dispatch, main-menu clears chargen" );
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        ::unlink( path.c_str() );
        ::unlink( ( path + ".ui-shm" ).c_str() );
        ::unsetenv( "CDDA_VOXEL_UI_PUBLISH" );
    }
#endif

    // ---------- MODE1/MODE2 mode-only signal (fp-review fix 1) ----------
    // Menu/map mode is signalled on change even with grid
    // publish off (the default): ack carries "ui-mode-v1" but
    // NOT "ui-publish-v1" and no UiStyleRequest ever arrives.
    // publish_mode sends a zero-geometry UiFrame, dedups, flips
    // on change, and creates no .ui-shm file. Without the
    // capability (old engine) it stays silent.
#if !defined( _WIN32 )
    {
        // Depth rule (validated vs applied-tree source):
        // gameplay 1 = map; main menu/inventory/look/popup
        // >= 2 = menu; unknown 0 = map until first redraw.
        bool ok = !menu_active_from_depth( 0 ) &&
                  !menu_active_from_depth( 1 ) &&
                  menu_active_from_depth( 2 ) &&
                  menu_active_from_depth( 5 );
        const std::string path = "out/mode-test.sock";
        const std::string shm_path = path + ".ui-shm";
        ::unlink( path.c_str() );
        ::unlink( shm_path.c_str() );
        World w = make_house();
        MockAdapter ad( w );
        Frontend &fe = Frontend::instance();
        fe.enable( ad, path );
        ok &= fe.poll_peer();
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        auto read_frame = [&]( ipc::EnvelopeT &env, int timeout_ms ) -> bool {
            auto read_exact = [&]( uint8_t *dst, size_t n ) -> bool {
                size_t got = 0;
                while( got < n ) {
                    pollfd pfd{ client, POLLIN, 0 };
                    if( ::poll( &pfd, 1, timeout_ms ) <= 0 ) { return false; }
                    const ssize_t r = ::recv( client, dst + got, n - got, 0 );
                    if( r <= 0 ) { return false; }
                    got += static_cast<size_t>( r );
                }
                return true;
            };
            uint8_t hdr[4];
            if( !read_exact( hdr, 4 ) ) { return false; }
            const uint32_t len = static_cast<uint32_t>( hdr[0] ) |
                                 ( static_cast<uint32_t>( hdr[1] ) << 8 ) |
                                 ( static_cast<uint32_t>( hdr[2] ) << 16 ) |
                                 ( static_cast<uint32_t>( hdr[3] ) << 24 );
            if( len == 0 || len > kMaxFrame ) { return false; }
            std::vector<uint8_t> payload( len );
            return read_exact( payload.data(), len ) &&
                   decode_payload( payload.data(), len, env );
        };
        auto no_frame = [&]() -> bool {
            pollfd pfd{ client, POLLIN, 0 };
            return ::poll( &pfd, 1, 100 ) == 0;
        };
        ok &= fe.poll_peer(); // accept + Hello
        ipc::EnvelopeT env;
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_Hello;
        // Before the ack: no mode signal (capability unknown).
        ok &= !fe.publish_mode( true );
        ok &= no_frame();
        ipc::MessageUnion ack_msg;
        ipc::HelloAckT ack;
        ack.protocol_version = kProtocolVersion;
        ack.engine_version = "harness-mode1";
        ack.capabilities = { "ui-shm-v1", "ui-mode-v1" };
        ack_msg.Set( ack );
        const std::vector<uint8_t> ack_frame = frame_message( ack_msg );
        ok = ok && ::send( client, ack_frame.data(), ack_frame.size(), 0 ) ==
                       static_cast<ssize_t>( ack_frame.size() );
        ok &= fe.poll_peer();
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_TileDefs;
        ok &= !fe.ui_publish_active(); // grid publish still off
        // Menu opens (depth >= 2): mode-only UiInput frame.
        ok &= fe.publish_mode( menu_active_from_depth( 2 ) );
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame &&
             env.message.AsUiFrame()->mode == ipc::UiMode_UiInput &&
             env.message.AsUiFrame()->width == 0 &&
             env.message.AsUiFrame()->height == 0 &&
             env.message.AsUiFrame()->seq == 0;
        // Same mode again: deduped, no traffic.
        ok &= fe.publish_mode( true );
        ok &= no_frame();
        // Back to gameplay (depth 1): mode-only MapInput.
        ok &= fe.publish_mode( menu_active_from_depth( 1 ) );
        ok = ok && read_frame( env, 2000 ) &&
             env.message.type == ipc::Message_UiFrame &&
             env.message.AsUiFrame()->mode == ipc::UiMode_MapInput &&
             env.message.AsUiFrame()->width == 0;
        // No grid publish happened: no shm file was created.
        ok &= ::access( shm_path.c_str(), F_OK ) != 0;
        report( "MODE1", ok,
                "mode-only UiFrame on change with grid publish off (ui-mode-v1, dedup, flip, no .ui-shm)" );
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        ::unlink( path.c_str() );
    }
    {
        // Old engine: ack without "ui-mode-v1" -> silence.
        const std::string path = "out/mode-test2.sock";
        ::unlink( path.c_str() );
        World w = make_house();
        MockAdapter ad( w );
        Frontend &fe = Frontend::instance();
        fe.enable( ad, path );
        bool ok = fe.poll_peer();
        int client = ::socket( AF_UNIX, SOCK_STREAM, 0 );
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        std::strncpy( addr.sun_path, path.c_str(), sizeof( addr.sun_path ) - 1 );
        ok = ok && client >= 0 &&
             ::connect( client, reinterpret_cast<sockaddr *>( &addr ),
                        sizeof( addr ) ) == 0;
        ok &= fe.poll_peer(); // accept + Hello (unread; ack still lands)
        ipc::MessageUnion ack_msg;
        ipc::HelloAckT ack;
        ack.protocol_version = kProtocolVersion;
        ack.engine_version = "harness-mode2";
        ack.capabilities = { "ui-shm-v1" };
        ack_msg.Set( ack );
        const std::vector<uint8_t> ack_frame = frame_message( ack_msg );
        ok = ok && ::send( client, ack_frame.data(), ack_frame.size(), 0 ) ==
                       static_cast<ssize_t>( ack_frame.size() );
        ok &= fe.poll_peer();
        ok &= fe.ack_received();
        ok &= !fe.publish_mode( true );
        ok &= !fe.publish_mode( false );
        report( "MODE2", ok,
                "no ui-mode-v1 capability: publish_mode gated off (old engine sees no mode frames)" );
        fe.disable();
        if( client >= 0 ) { ::close( client ); }
        ::unlink( path.c_str() );
    }
#endif
    std::printf( "%s (%d failures)\n", g_fail == 0 ? "ALL HARNESS TESTS PASS" : "FAILURES PRESENT", g_fail );
    return g_fail == 0 ? 0 : 1;
}
