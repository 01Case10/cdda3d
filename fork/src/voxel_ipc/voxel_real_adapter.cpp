// CDDA Voxel Frontend — Phase 3: REAL game adapter (fork-only build).
// Every game API below was grep-verified against the pinned source
// (CDDA master @ 6a3e59e0, fork-src/cdda) on 2026-11-15; file:line for
// each is in docs/phase3-fork.md. Base moved to CDDA 0.I-1 (release
// tag 0.I-1, 7b2efa5c) on 2026-11-23 (plan.md Addendum 12): every API
// re-verified against the 0.I-1 tree (~/workspace/cdda-stable/
// reverify/REPORT.md); the five master-only APIs this file uses are
// restored by fork/hooks/backport_patches.md (B1-B4), so this file
// is unchanged apart from this comment. This file does NOT compile in the
// standalone harness and has never been compiled anywhere — see the
// Phase 3 record: tests 0.1/0.2 must run first on a build-capable
// machine, then this file gets its first real compile.
#include "voxel_real_adapter.h"

#include <algorithm>
#include <cmath>
#include <cstdlib>             // std::getenv (CDDA_VOXEL_FG_REFS)

#include "avatar.h"            // avatar::get_memorized_tile (avatar.h:165)
#include "calendar.h"          // calendar::turn, sun_azimuth_altitude, get_moon_phase (Phase 10)
#include "character.h"         // Character::get_overlay_ids (character.h:2553)
#include "color.h"             // get_all_colors().get_name (color.h:471)
#include "creature_tracker.h"  // creature_tracker::get_monsters_list
#include "field.h"             // field / field_entry iteration
#include "field_type.h"        // get_all_field_types (field_type.h:58)
#include "game.h"              // game::all_npcs, get_vehicles via map
#include "item.h"              // item::typeId
#include "item_factory.h"      // item_controller->get_generic_factory()
#include "lightmap.h"          // lit_level (lightmap.h:96)
#include "map.h"               // the map:: query APIs (see header comment)
#include "map_memory.h"        // memorized_tile::get_ter_id/get_dec_id
#include "mapdata.h"           // ter_t/furn_t, mapdata::terrain_data/furniture_data
#include "monster.h"           // monster::get_overlay_ids (monster.h:630)
#include "monstergenerator.h"  // MonsterGenerator::generator().get_all_mtypes()
#include "submap.h"            // const_maptile::get_uppermost_item (submap.h:439)
#include "trap.h"
#include "units.h"             // units::to_degrees
#include "veh_type.h"          // vehicles::parts::get_all (veh_type.h)
#include "vehicle.h"           // vehicle::bub_part_pos / face
#include "weather.h"           // get_weather(), incident_sunlight/moonlight (Phase 10)
#include "weather_type.h"      // weather_type resolved fields (Phase 10)
// NOTE: no voxel_frontend.h here -- this TU includes game headers
// (flatbuffers 1.12 via units.h) and the generated IPC header needs
// 24.3.25; the send-boundary glue lives in voxel_hooks_game.cpp.

namespace voxel_ipc
{
namespace
{

tripoint_bub_ms P( int x, int y, int z ) { return tripoint_bub_ms( x, y, z ); }

uint8_t hp_frac_of( const Creature &c )
{
    const int pct = c.hp_percentage(); // creature.h: pure virtual, 0..100
    return static_cast<uint8_t>( std::clamp( pct, 0, 100 ) * 255 / 100 );
}

std::vector<uint16_t> bits_to_indices( const std::bitset<NUM_TERCONN> &bits )
{
    std::vector<uint16_t> out;
    for( size_t i = 0; i < bits.size(); ++i ) {
        if( bits.test( i ) ) { out.push_back( static_cast<uint16_t>( i ) ); }
    }
    return out;
}

uint64_t hot_flags_of( const map_data_common_t &d )
{
    // ter_furn_flag bitset -> low 64 bits of the wire uint64. Flags past
    // bit 63 are still present verbatim in the string flag list.
    uint64_t out = 0;
    for( int i = 0; i < 64 && i < static_cast<int>( ter_furn_flag::NUM_TFLAG_FLAGS ); ++i ) {
        if( d.has_flag( static_cast<ter_furn_flag>( i ) ) ) { out |= 1ULL << i; }
    }
    return out;
}

void fill_common( DefVal &out, const map_data_common_t &d )
{
    out.flags.assign( d.get_flags().begin(), d.get_flags().end() );
    out.hot_flags = hot_flags_of( d );
    out.connect_groups = bits_to_indices( d.connect_groups );
    out.connects_to_groups = bits_to_indices( d.connect_to_groups );
    out.rotate_to_groups = bits_to_indices( d.rotate_to_groups );
    if( !d.looks_like.empty() ) { out.looks_like = d.looks_like; }
    // Lane J colour name: schema TileDef.color existed and the
    // sim published it, but the fork never filled it, so every
    // flat (material-less) tile on the real-fork path took the
    // engine's hash-palette fallback instead of the game's own
    // colour (t_nanofab_body dark_gray rendered magenta).
    // get_name returns the "c_..." form; the engine's
    // semantic_color resolves prefixed names as-is.
    const std::string color_name = get_all_colors().get_name( d.color() );
    if( !color_name.empty() && color_name != "c_unset" ) { out.color = color_name; }
    out.name = d.name();
}


// Live emitters (Addendum 11): same assistant-default mapping
// as crates/lighting/src/emitters.rs
// intensity_range_for_light_emitted -- keep in sync.
std::pair<float, float> emitter_intensity_range( float light_emitted )
{
    const float l = std::max( light_emitted, 0.0f );
    return { std::clamp( 0.55f * std::sqrt( l ), 0.35f, 3.2f ),
             std::clamp( 2.2f * std::log( 1.0f + l ), 3.0f, 14.0f ) };
}

EmitterVal make_emitter( float px, float py, float pz,
                         float dx, float dy, float dz,
                         float half_angle_deg, float light_emitted,
                         float r, float g, float b, uint8_t kind )
{
    EmitterVal e;
    e.px = px; e.py = py; e.pz = pz;
    e.dx = dx; e.dy = dy; e.dz = dz;
    e.half_angle_deg = half_angle_deg;
    const auto [intensity, range] = emitter_intensity_range( light_emitted );
    e.intensity = intensity;
    e.range = range;
    e.color_r = r; e.color_g = g; e.color_b = b;
    e.kind = kind;
    return e;
}

// Tier 1 per-id emitter colours (Joey 2026-12-28;
// ASSISTANT DEFAULTS awaiting his ratification) so
// code-3 source voxels recolour to the depicted source
// colour. Values are deepened past the depicted
// albedo: code-3 recolour is x2.2 unlit, and pale
// values clip to white in captures (2026-12-28
// capture loop). Keep in sync with sim
// crates/sim/src/world.rs colour_for_id in
// World::emitters_wire.
struct EmitterColour { float r, g, b; };
EmitterColour emitter_colour_for_id( const std::string &id )
{
    if( id == "t_lava" ) { return { 0.42f, 0.13f, 0.03f }; }
    if( id == "t_utility_light" ||
        ( id.size() > 7 && id.compare( id.size() - 7, 7, "_olight" ) == 0 ) ) {
        return { 0.38f, 0.32f, 0.22f };
    }
    if( id == "f_console" ) { return { 0.10f, 0.85f, 0.25f }; }
    if( id == "f_alien_tendril" ) { return { 0.04f, 0.09f, 0.32f }; }
    if( id == "f_alien_anemone" ) { return { 0.03f, 0.22f, 0.16f }; }
    if( id == "f_alien_pod_organ" ) { return { 0.07f, 0.03f, 0.055f }; }
    if( id == "f_alien_table" ) { return { 0.08f, 0.03f, 0.04f }; }
    if( id == "t_nm_ichor_sh" ) { return { 0.30f, 0.25f, 0.04f }; }
    if( id == "f_exodii_lamp" || id == "f_nl_exodii_lamp" ) {
        return { 0.12f, 0.40f, 0.18f };
    }
    if( id == "f_glowingbulb" ) { return { 0.15f, 0.45f, 0.20f }; }
    if( id == "f_firefly_terrarium" ) { return { 0.35f, 0.45f, 0.15f }; }
    return { 1.0f, 0.9f, 0.75f }; // warm white
}

} // namespace

void RealAdapter::prepare_visibility( int z )
{
    here_.update_visibility_cache( z ); // map.h:2520
}

bool RealAdapter::in_bubble( int x, int y, int z ) const
{
    return here_.inbounds( P( x, y, z ) );
}

TileVal RealAdapter::query_tile( int x, int y, int z )
{
    const tripoint_bub_ms p = P( x, y, z );
    TileVal t;
    t.terrain = static_cast<uint32_t>( here_.ter( p ).to_i() );   // map.h:1045
    t.furniture = static_cast<uint32_t>( here_.furn( p ).to_i() ); // map.h:1020 (by value)
    t.trap = static_cast<uint32_t>( here_.tr_at( p ).id.id().to_i() );  // map.h:1614
    const field &fld = here_.field_at( p );                        // map.h:1660, FULL map
    for( const auto &[type_id, entry] : fld ) {
        if( entry.is_field_alive() ) {
            t.fields.push_back( FieldVal{ static_cast<uint32_t>( type_id.to_i() ),
                                          static_cast<uint8_t>( entry.get_field_intensity() ) } );
        }
    }
    t.displayed_type = static_cast<uint32_t>( fld.displayed_field_type().to_i() );
    t.displayed_intensity = static_cast<uint8_t>( fld.displayed_intensity() );
    map_stack items = here_.i_at( p );                             // map.h:1424
    t.item_count = static_cast<uint16_t>( items.size() );
    if( !items.empty() ) {
        // submap maptile helper (submap.h:439) via map::maptile_at (map.h:662)
        const item &top = here_.maptile_at( p ).get_uppermost_item();
        t.top_item = item_wire_id( top.typeId().str() );
    }
    t.graffiti = here_.has_graffiti_at( p );                       // map.h:1811
    // Phase 10 sky exposure: the game's own conjunction (the same one
    // character.cpp uses for weather exposure) — is_outside is an O(1)
    // outside_cache read (map.h:1232), is_roofed walks upward
    // (map.h:1238). docs/phase10-sky-gi.md §11 Q1.
    t.sky_exposed = here_.is_outside( p ) && !here_.is_roofed( p );
    const lit_level ll = here_.apparent_light_at( p, here_.get_visibility_variables_cache() );
    t.lit = static_cast<Lit>( static_cast<uint8_t>( ll ) );         // enum order matches schema
    // seen: the visibility cache's float is not exposed per-tile by a
    // public getter; MEMORIZED/BLANK are exact from lit_level, and for
    // visible tiles the exporter quantizes apparent visibility coarsely.
    // (Flagged in docs/phase3-fork.md: if a future upstream exposes
    // seen_cache per tile, wire it here — do not invent an accessor.)
    t.seen = ( ll == lit_level::BLANK ) ? 0 : ( ll == lit_level::MEMORIZED ? 64 : 255 );
    return t;
}

uint32_t RealAdapter::item_wire_id( const std::string &string_id )
{
    if( !item_ids_built_ ) {
        std::vector<std::string> all;
        for( const itype &it : item_controller->get_generic_factory().get_all() ) {
            all.push_back( it.id.str() );
        }
        std::sort( all.begin(), all.end() );
        all.erase( std::unique( all.begin(), all.end() ), all.end() );
        for( size_t i = 0; i < all.size(); ++i ) {
            item_ids_[all[i]] = static_cast<uint32_t>( i + 1 ); // 0 = none
        }
        item_ids_built_ = true;
    }
    auto it = item_ids_.find( string_id );
    return it == item_ids_.end() ? 0 : it->second;
}

uint32_t RealAdapter::monster_wire_id( const std::string &string_id )
{
    if( monster_ids_.empty() ) {
        const std::vector<mtype> &all = MonsterGenerator::generator().get_all_mtypes();
        for( size_t i = 0; i < all.size(); ++i ) {
            monster_ids_[all[i].id.str()] = static_cast<uint32_t>( i );
        }
    }
    auto it = monster_ids_.find( string_id );
    return it == monster_ids_.end() ? 0 : it->second;
}

uint32_t RealAdapter::vpart_wire_id( const std::string &string_id )
{
    if( vpart_ids_.empty() ) {
        const std::vector<vpart_info> &all = vehicles::parts::get_all();
        for( size_t i = 0; i < all.size(); ++i ) {
            vpart_ids_[all[i].id.str()] = static_cast<uint32_t>( i );
        }
    }
    auto it = vpart_ids_.find( string_id );
    return it == vpart_ids_.end() ? 0 : it->second;
}

std::vector<std::string> RealAdapter::connect_group_table()
{
    // connect_group registry: indices are the bit positions used by
    // map_data_common_t's bitsets (set via connect_group::load order).
    // get_connect_group maps name->group only, so hook H8 mirrors
    // each loaded name into voxel_ipc's registry at load time and
    // this table reads the mirror back (voxel_refs.h). An index H8
    // has not recorded keeps the stable placeholder "group_<index>"
    // -- indices (the load-bearing data) are exact either way.
    std::vector<std::string> out;
    out.reserve( NUM_TERCONN );
    for( int i = 0; i < NUM_TERCONN; ++i ) {
        out.push_back( voxel_ipc::connect_group_name( i ) );
    }
    return out;
}

const FgBgRefs &RealAdapter::fg_bg()
{
    // Lazy one-time load of the composed-config sprite-ref table
    // (generated by the tileset crate's fg_refs tool from the
    // tileset's tile_config.json). No env var / unreadable file =
    // an empty table: every def keeps the -1 sentinel rather than
    // an invented index.
    if( !fg_bg_loaded_ ) {
        fg_bg_loaded_ = true;
        if( const char *path = std::getenv( "CDDA_VOXEL_FG_REFS" ) ) {
            fg_bg_.load_file( path );
        }
    }
    return fg_bg_;
}

bool RealAdapter::defs_ready() const
{
    // Static data (core + mods) populates these registries during
    // load; before that they are empty and TileDefs would be a lie.
    return !mapdata::terrain_data.get_all().empty() &&
           !item_controller->get_generic_factory().get_all().empty();
}

std::vector<DefVal> RealAdapter::tile_defs()
{
    std::vector<DefVal> out;
    for( const ter_t &d : mapdata::terrain_data.get_all() ) {
        DefVal v;
        v.id = static_cast<uint32_t>( d.id.id().to_i() );
        v.string_id = d.id.str();
        v.kind = 0; // Terrain
        fill_common( v, d );
        if( !d.open.is_empty() && !d.open.is_null() ) { v.open_result = d.open.str(); }
        if( !d.close.is_empty() && !d.close.is_null() ) { v.close_result = d.close.str(); }
        if( d.bash && !d.bash->ter_set.is_null() ) { v.bash_result = d.bash->ter_set.str(); }
        if( !d.roof.is_empty() && !d.roof.is_null() ) { v.roof_result = d.roof.str(); }
        out.push_back( std::move( v ) );
    }
    for( const furn_t &d : mapdata::furniture_data.get_all() ) {
        DefVal v;
        v.id = static_cast<uint32_t>( d.id.id().to_i() );
        v.string_id = d.id.str();
        v.kind = 1; // Furniture
        fill_common( v, d );
        if( !d.open.is_empty() && !d.open.is_null() ) { v.open_result = d.open.str(); }
        if( !d.close.is_empty() && !d.close.is_null() ) { v.close_result = d.close.str(); }
        if( d.bash && !d.bash->furn_set.is_null() ) { v.bash_result = d.bash->furn_set.str(); }
        out.push_back( std::move( v ) );
    }
    // Traps via the H7 accessor (trap_factory is file-local to
    // trap.cpp and upstream exposes no public get_all()).
    for( const trap &d : get_all_traps_for_voxel() ) {
        DefVal v;
        v.id = static_cast<uint32_t>( d.id.id().to_i() );
        v.string_id = d.id.str();
        v.kind = 2; // Trap
        v.name = d.name();
        out.push_back( std::move( v ) );
    }
    for( const field_type &d : get_all_field_types().get_all() ) {
        DefVal v;
        v.id = static_cast<uint32_t>( d.id.id().to_i() );
        v.string_id = d.id.str();
        v.kind = 3; // Field
        v.name = d.get_name( 0 );
        out.push_back( std::move( v ) );
    }
    for( const mtype &d : MonsterGenerator::generator().get_all_mtypes() ) {
        DefVal v;
        v.id = monster_wire_id( d.id.str() );
        v.string_id = d.id.str();
        v.kind = 4; // Monster
        v.name = d.nname();
        out.push_back( std::move( v ) );
    }
    if( !item_ids_built_ ) { item_wire_id( "" ); }
    for( const itype &d : item_controller->get_generic_factory().get_all() ) {
        DefVal v;
        v.id = item_wire_id( d.id.str() );
        v.string_id = d.id.str();
        v.kind = 5; // Item
        v.name = d.nname( 1 );
        out.push_back( std::move( v ) );
    }
    for( const vpart_info &d : vehicles::parts::get_all() ) {
        DefVal v;
        v.id = vpart_wire_id( d.id.str() );
        v.string_id = d.id.str();
        v.kind = 6; // VehiclePart
        v.name = d.name(); // already translated string
        out.push_back( std::move( v ) );
    }
    // fg/bg sprite refs from the composed tile_config mapping
    // (voxel_refs.h): one post-pass over every def, by string id.
    // Unmapped ids keep DefVal's -1 defaults.
    const FgBgRefs &refs = fg_bg();
    if( refs.size() > 0 ) {
        for( DefVal &v : out ) {
            const std::pair<int32_t, int32_t> fg_bg = refs.lookup( v.string_id );
            v.fg_ref = fg_bg.first;
            v.bg_ref = fg_bg.second;
        }
    }
    return out;
}

std::vector<EntVal> RealAdapter::entities()
{
    std::vector<EntVal> out;
    // No get_game() on 0.I-1: g is the extern unique_ptr<game>.
    // Player (avatar) first, then NPCs, then tracked monsters — all from
    // creature tracking / the active lists, never from submaps.
    auto push_creature = [&]( const Creature &c, uint64_t stable_id, uint32_t type_def,
                              const std::string &sprite, bool male,
                              const std::vector<std::pair<std::string, std::string>> &overlays ) {
        EntVal e;
        e.id = stable_id;
        e.type_def = type_def;
        e.sprite_id = sprite;
        const tripoint_bub_ms pos = c.pos_bub( here_ );
        e.x = pos.x(); e.y = pos.y(); e.z = pos.z();
        e.facing = static_cast<Facing>( static_cast<uint8_t>( c.facing ) ); // NONE/LEFT/RIGHT only
        e.overlays.reserve( overlays.size() );
        for( const auto &[id, variant] : overlays ) {
            // (id, variant) -> tileset entry id, game order kept.
            e.overlays.push_back( resolve_overlay_id( male, id, variant ) );
        }
        e.hp_frac = hp_frac_of( c );
        out.push_back( std::move( e ) );
    };
    avatar &u = get_avatar();
    // The sprite id is the tile-entry id the game itself draws
    // for the base body (`cata_tiles::draw_entity_with_overlays`:
    // `player_male`/`player_female`, `npc_male`/`npc_female`) —
    // the engine resolves it through the tileset's entry table
    // to the entry's fg sprite, then composites these overlays
    // on top in game order, exactly as the game does.
    push_creature( u, 1, 0, u.male ? "player_male" : "player_female", u.male,
                   u.get_overlay_ids() );
    uint64_t npc_id = 1000000;
    for( npc &n : g->all_npcs() ) {
        push_creature( n, npc_id + static_cast<uint64_t>( n.getID().get_value() ),
                       0, n.male ? "npc_male" : "npc_female", n.male,
                       n.get_overlay_ids() );
    }
    for( const shared_ptr_fast<monster> &mp : get_creature_tracker().get_monsters_list() ) {
        const monster &m = *mp;
        EntVal e;
        e.id = 2000000 + static_cast<uint64_t>( get_creature_tracker().temporary_id( m ) );
        e.type_def = monster_wire_id( m.type->id.str() );
        e.sprite_id = m.type->id.str();
        const tripoint_bub_ms pos = m.pos_bub( here_ );
        e.x = pos.x(); e.y = pos.y(); e.z = pos.z();
        e.facing = static_cast<Facing>( static_cast<uint8_t>( m.facing ) );
        for( const auto &[id, variant] : m.get_overlay_ids() ) {
            // The game resolves monster overlays as male
            // (find_overlay_looks_like(true, ...) in
            // draw_entity_with_overlays(monster)).
            e.overlays.push_back( resolve_overlay_id( true, id, variant ) );
        }
        e.hp_frac = hp_frac_of( m );
        out.push_back( std::move( e ) );
    }
    return out;
}

std::vector<VehVal> RealAdapter::vehicles()
{
    std::vector<VehVal> out;
    uint64_t vid = 1;
    for( wrapped_vehicle &wv : here_.get_vehicles() ) {
        vehicle *veh = wv.v;
        if( veh == nullptr ) { continue; }
        VehVal v;
        v.id = vid++;
        v.name = veh->name;
        v.face_deg = static_cast<float>( units::to_degrees( veh->face.dir() ) ); // float, continuous
        for( int i = 0; i < veh->part_count(); ++i ) {
            const vehicle_part &part = veh->part( i );
            if( part.removed ) { continue; }
            VPartVal p;
            p.vpart = vpart_wire_id( part.info().id.str() );
            const tripoint_bub_ms abs = veh->bub_part_pos( here_, i ); // vehicle.h:1555
            p.ax = abs.x(); p.ay = abs.y(); p.az = abs.z();
            p.mx = part.mount.x(); p.my = part.mount.y(); p.mz = 0;
            const double hp = part.health_percent();
            p.hp_frac = static_cast<uint8_t>( std::clamp( hp, 0.0, 1.0 ) * 255.0 );
            p.flags = ( part.open ? 1u : 0u ) | ( part.is_broken() ? 2u : 0u ) |
                      ( part.info().has_flag( "ROOF" ) ? 4u : 0u );
            v.parts.push_back( p );
        }
        out.push_back( std::move( v ) );
    }
    return out;
}

std::vector<MemVal> RealAdapter::memory_tiles()
{
    // Avatar map memory (avatar.h:165 get_memorized_tile over abs coords).
    // The memory API is absolute-coordinate based; the exporter works in
    // bubble coords, so convert via the map's abs origin. Only tiles whose
    // memorized terrain differs from the default (never-seen) tile are
    // emitted; terrain/furniture string ids are resolved back to wire ids
    // through the registries. NO live data is read here by construction.
    std::vector<MemVal> out;
    avatar &u = get_avatar();
    const tripoint_abs_ms origin = here_.get_abs( tripoint_bub_ms::zero );
    for( int z = kZMin; z <= kZMax; ++z ) {
        for( int y = 0; y < MAPSIZE_X; ++y ) {
            for( int x = 0; x < MAPSIZE_Y; ++x ) {
                const tripoint_abs_ms ap = origin + tripoint_rel_ms( x, y, z );
                const memorized_tile &mt = u.get_memorized_tile( ap );
                if( mt == mm_submap::default_tile ) { continue; }
                MemVal m;
                m.x = x; m.y = y; m.z = z;
                m.terrain = static_cast<uint32_t>( ter_id( mt.get_ter_id() ).to_i() );
                if( !mt.get_dec_id().empty() ) {
                    m.furniture = static_cast<uint32_t>( furn_id( mt.get_dec_id() ).to_i() );
                }
                out.push_back( m );
            }
        }
    }
    return out;
}

EnvVal RealAdapter::environment()
{
    // Phase 10 (docs/phase10-sky-gi.md §2.2/§11 Q2): every function
    // below is a public free function verified against the pinned
    // source on 2026-11-23. UNCOMPILED half, same status as the rest
    // of this file: first compile happens on a build-capable machine
    // (standing 0.1/0.2 condition).
    const time_point now = calendar::turn;
    const weather_manager &wm = get_weather();              // weather.h:257
    const weather_type &wt = *wm.weather_id;                // resolved type (JSON/mod-defined)
    EnvVal e;
    e.turn = static_cast<int64_t>( to_turns<int>( now - calendar::turn_zero ) );
    // Seconds into the game day, from the same (p - turn_zero) % 1_days
    // the calendar itself uses for time-of-day (calendar.h:579). (There
    // is no second_of_minute upstream; hour/minute_of_day exist but
    // this is exact in one step.)
    e.time_of_day_sec = static_cast<float>( to_seconds<int>( ( now - calendar::turn_zero ) % 1_days ) );
    e.sunrise_sec = static_cast<float>( to_seconds<int>( sunrise( now ) - calendar::turn_zero ) % 86400 );
    e.sunset_sec = static_cast<float>( to_seconds<int>( sunset( now ) - calendar::turn_zero ) % 86400 );
    e.season = static_cast<uint8_t>( season_of_year( now ) ); // SPRING=0..WINTER=3 (calendar.h:24)
    e.sun_light = incident_sunlight( wm.weather_id, now );   // weather.h:187 (weather folded in)
    e.moon_light = incident_moonlight( wm.weather_id, now ); // weather.h:190
    const std::pair<units::angle, units::angle> sun_pos = sun_azimuth_altitude( now ); // calendar.h:664
    e.sun_azimuth_deg = static_cast<float>( units::to_degrees( sun_pos.first ) );
    e.sun_altitude_deg = static_cast<float>( units::to_degrees( sun_pos.second ) );
    e.moon_phase = static_cast<uint8_t>( get_moon_phase( now ) ); // calendar.h:621
    e.weather_id = wm.weather_id.str();
    e.light_multiplier = wt.light_multiplier;                // weather_type.h:103
    e.light_modifier = static_cast<float>( wt.light_modifier ); // weather_type.h:99 (int upstream)
    e.sun_multiplier = wt.sun_multiplier;                    // weather_type.h:105
    e.precip_class = static_cast<uint8_t>( wt.precip );      // weather_type.h:111 (none=0..heavy=3)
    e.rains = wt.rains;                                      // weather_type.h:113
    e.sight_penalty = wt.sight_penalty;                      // weather_type.h:97
    if( wt.tint_color.is_colored() ) {                       // lightmap.h:61 light_color_rgb
        e.tint_rgb = std::array<float, 3>{ wt.tint_color.r, wt.tint_color.g, wt.tint_color.b };
    }
    e.tint_strength = wt.tint_strength;                      // weather_type.h:135
    e.temperature_c = static_cast<float>( units::to_celsius( wm.temperature ) ); // units.h:444
    e.windspeed_mph = static_cast<float>( wm.windspeed );     // weather.h:144/223 (mph upstream)
    e.wind_dir_deg = static_cast<float>( wm.winddirection ); // weather.h:222 (degrees upstream)
    e.lightning_active = wm.lightning_active;                // weather.h:219
    return e;
}

std::vector<EmitterVal> RealAdapter::emitters()
{
    // Declared local light sources, mirroring the sources
    // map::build_lightmap_cache floods (lightmap.cpp): terrain/
    // furniture def light_emitted, field intensity light_emitted,
    // ground items via item::getlight, enabled vehicle light
    // parts via vehicle::lights(), and the avatar's
    // Character::active_light(). Dead defs (f_street_light,
    // f_floor_lamp: light_emitted 0) declare nothing.
    // Scan window matches the snapshot view (radius 60,
    // avatar z +/- 1); the engine selects nearest 16.
    std::vector<EmitterVal> out;
    avatar &u = get_avatar();
    const tripoint_bub_ms upos = u.pos_bub( here_ );
    const int zlo = std::max( kZMin, upos.z() - 1 );
    const int zhi = std::min( kZMax, upos.z() + 1 );
    for( int z = zlo; z <= zhi; ++z ) {
        for( int y = upos.y() - 60; y <= upos.y() + 60; ++y ) {
            for( int x = upos.x() - 60; x <= upos.x() + 60; ++x ) {
                const tripoint_bub_ms p = P( x, y, z );
                if( !here_.inbounds( p ) ) { continue; }
                const float cx = x + 0.5f, cy = y + 0.5f;
                if( here_.ter( p )->light_emitted > 0 ) {
                    const EmitterColour c =
                        emitter_colour_for_id( here_.ter( p ).id().str() );
                    out.push_back( make_emitter( cx, cy, z + 0.15f, 0, 0, 1, 180.0f,
                                                 static_cast<float>( here_.ter( p )->light_emitted ),
                                                 c.r, c.g, c.b, 0 ) );
                }
                if( here_.furn( p )->light_emitted > 0 ) {
                    const EmitterColour c =
                        emitter_colour_for_id( here_.furn( p ).id().str() );
                    out.push_back( make_emitter( cx, cy, z + 0.7f, 0, 0, -1, 180.0f,
                                                 static_cast<float>( here_.furn( p )->light_emitted ),
                                                 c.r, c.g, c.b, 0 ) );
                }
                for( const auto &[type_id, entry] : here_.field_at( p ) ) {
                    if( !entry.is_field_alive() ) { continue; }
                    const float le = entry.get_intensity_level().light_emitted;
                    if( le <= 0 ) { continue; }
                    const std::string id = type_id.id().str();
                    const bool fire = id == "fd_fire" || id == "fd_incendiary";
                    out.push_back( make_emitter( cx, cy, z + 0.4f, 0, 0, 1, 180.0f, le,
                                                 1.0f, fire ? 0.55f : 0.9f, fire ? 0.25f : 0.75f,
                                                 fire ? 3 : 0 ) );
                }
                for( const item &it : here_.i_at( p ) ) {
                    float lum = 0;
                    units::angle width = 0_degrees, dir = 0_degrees;
                    if( !it.getlight( lum, width, dir ) || lum <= 0 ) { continue; }
                    if( width > 0_degrees ) {
                        const double rad = units::to_radians( dir );
                        out.push_back( make_emitter( cx, cy, z + 0.25f,
                                                     static_cast<float>( std::cos( rad ) ),
                                                     static_cast<float>( std::sin( rad ) ), -0.08f,
                                                     static_cast<float>( units::to_degrees( width ) ) * 0.5f,
                                                     lum, 1.0f, 0.95f, 0.85f, 2 ) );
                    } else {
                        out.push_back( make_emitter( cx, cy, z + 0.25f, 0, 0, 1, 180.0f,
                                                     lum, 1.0f, 0.9f, 0.75f, 2 ) );
                    }
                }
            }
        }
    }
    // Vehicle lights: vehicle::lights() is enabled + available
    // + is_light parts only (vehicle.cpp), so toggled-off or
    // broken headlights declare nothing. Cone widths are the
    // game's apply_light_arc widths (lightmap.cpp), halved.
    for( wrapped_vehicle &wv : here_.get_vehicles() ) {
        vehicle *veh = wv.v;
        if( veh == nullptr ) { continue; }
        auto lights = veh->lights();
        float veh_luminance = 0.0f;
        float iteration = 1.0f;
        for( const vehicle_part *pt : lights ) {
            const vpart_info &vp = pt->info();
            if( vp.has_flag( VPFLAG_CONE_LIGHT ) || vp.has_flag( VPFLAG_WIDE_CONE_LIGHT ) ) {
                veh_luminance += vp.bonus / iteration;
                iteration *= 1.1f;
            }
        }
        for( const vehicle_part *pt : lights ) {
            const vpart_info &vp = pt->info();
            const tripoint_bub_ms src = veh->bub_part_pos( here_, *pt );
            if( !here_.inbounds( src ) ) { continue; }
            const double rad = units::to_radians( veh->face.dir() + pt->direction );
            const float dx = static_cast<float>( std::cos( rad ) );
            const float dy = static_cast<float>( std::sin( rad ) );
            const float px = src.x() + 0.5f + dx * 0.9f; // outside own voxel: RT shadow origin
            const float py = src.y() + 0.5f + dy * 0.9f;
            const float pz = src.z() + 0.5f;
            if( vp.has_flag( VPFLAG_CONE_LIGHT ) || vp.has_flag( VPFLAG_WIDE_CONE_LIGHT ) ) {
                if( veh_luminance <= lit_level::LIT ) { continue; }
                // Cone floor 45 / dip -0.02: assistant defaults
                // (Joey 2026-12-26 tree-crown miss). The game's
                // arc width is horizontal truth; the renderer's
                // circular cone needs the vertical coverage.
                EmitterVal e = make_emitter( px, py, pz, dx, dy, -0.02f,
                                             45.0f,
                                             veh_luminance, 1.0f, 0.85f, 0.62f, 1 );
                // Headlight reach/intensity assistant defaults,
                // matching the sim lane (bonus luminance is on
                // the lightmap scale, not a beam throw).
                e.intensity = 2.2f;
                e.range = 14.0f;
                out.push_back( e );
            } else if( vp.has_flag( VPFLAG_HALF_CIRCLE_LIGHT ) ) {
                out.push_back( make_emitter( px, py, pz, dx, dy, -0.05f, 90.0f,
                                             static_cast<float>( vp.bonus ),
                                             1.0f, 0.9f, 0.75f, 1 ) );
            } else {
                out.push_back( make_emitter( src.x() + 0.5f, src.y() + 0.5f, pz,
                                             0, 0, -1, 180.0f,
                                             static_cast<float>( vp.bonus ),
                                             1.0f, 0.9f, 0.75f, 1 ) );
            }
        }
    }
    // Avatar held/worn light: Character::active_light() is the
    // brightest emissive carried item (getlight_emit, so an
    // off flashlight contributes 0), mutation, or enchantment.
    // The game floods it as a point source
    // (map::apply_character_light) and carries no compass
    // facing (Creature::facing is a sprite flip), so the fork
    // declares a point emitter; the sim lane's flashlight cone
    // uses sim player_dir state the real game does not have.
    const float held = u.active_light();
    if( held > 0 ) {
        out.push_back( make_emitter( upos.x() + 0.5f, upos.y() + 0.5f, upos.z() + 0.6f,
                                     0, 0, -1, 180.0f, held,
                                     1.0f, 0.95f, 0.85f, 2 ) );
    }
    return out;
}

std::string RealAdapter::game_version() const { return "CDDA-fork"; } // fork stamps its git describe here
std::string RealAdapter::tileset_id() const { return "UltiCa"; }

} // namespace voxel_ipc

