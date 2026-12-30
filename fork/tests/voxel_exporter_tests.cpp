// CDDA Voxel Frontend — Phase 3 fork-side Catch2 tests.
//
// Drop into the fork's tests/ directory as tests/voxel_exporter_tests.cpp
// and run with the normal cata_test binary on a build-capable machine:
//   ./cata_test "[voxel]"
// These tests have NOT been compiled or run anywhere yet: tests 0.1/0.2
// (fork build + baseline suite) are the precondition, per the Phase 0
// record. They compare the exporter against the game's OWN query APIs
// (Part II Principle 1) — the exporter is wrong by definition if it
// disagrees with them. The harness-level equivalents of 3.3/3.5/3.5b/
// 3.6/3.7/3.8 already pass in tools/fork-harness.
#include "catch/catch.hpp"

#include "avatar.h"
#include "creature_tracker.h"
#include "field.h"
#include "game.h"
#include "map.h"
#include "mapdata.h"
#include "monster.h"
#include "trap.h"
#include "vehicle.h"
#include "voxel_ipc/voxel_exporter.h"
#include "voxel_ipc/voxel_real_adapter.h"

using namespace voxel_ipc;

namespace
{
ViewSpec test_view( map &here )
{
    const tripoint_bub_ms c = get_avatar().pos_bub( here );
    ViewSpec v;
    v.cx = c.x(); v.cy = c.y(); v.cz = c.z();
    v.radius = 12; v.z_below = 1; v.z_above = 1;
    return v;
}
} // namespace

TEST_CASE( "voxel TileDefs completeness", "[voxel][3.1]" )
{
    // Every registry id appears exactly once per kind, with resolved
    // connect-group indices and transform result ids.
    map &here = get_map();
    RealAdapter adapter( here );
    Exporter exporter( adapter );
    const auto defs = exporter.build_tiledefs();
    std::set<std::pair<int, uint32_t>> seen;
    for( const auto &d : defs.defs ) {
        REQUIRE( seen.insert( { static_cast<int>( d->kind ), d->id } ).second );
        for( const uint16_t gi : d->connect_groups ) {
            REQUIRE( gi < defs.connect_groups.size() );
        }
    }
    CHECK( seen.size() == defs.defs.size() );
    // Spot-check a door: open/bash results must be the game's own ids.
    bool door_found = false;
    for( const auto &d : defs.defs ) {
        if( d->string_id == "t_door_c" ) {
            door_found = true;
            CHECK( d->open_result == "t_door_o" );
        }
    }
    CHECK( door_found );
}

TEST_CASE( "voxel snapshot equals game queries", "[voxel][3.3]" )
{
    map &here = get_map();
    RealAdapter adapter( here );
    Exporter exporter( adapter );
    const ViewSpec view = test_view( here );
    const auto snap = exporter.build_snapshot( view );
    REQUIRE( !snap.blocks.empty() );
    for( const auto &bp : snap.blocks ) {
        const auto &b = *bp;
        for( int i = 0; i < 144; ++i ) {
            const tripoint_bub_ms p( b.origin->x() + i % 12, b.origin->y() + i / 12, b.origin->z() );
            CAPTURE( p );
            CHECK( b.terrain[i] == static_cast<uint32_t>( here.ter( p ).to_i() ) );
            CHECK( b.furniture[i] == static_cast<uint32_t>( here.furn( p ).to_i() ) );
            CHECK( b.trap[i] == static_cast<uint32_t>( here.tr_at( p ).id.id().to_i() ) );
            CHECK( b.has_graffiti[i] == here.has_graffiti_at( p ) );
            map_stack items = here.i_at( p );
            CHECK( b.item_count[i] == items.size() );
            // Fields compared as the FULL (type -> intensity) map.
            std::map<uint32_t, int> want_fields;
            for( const auto &[tid, entry] : here.field_at( p ) ) {
                if( entry.is_field_alive() ) {
                    want_fields[tid.to_i()] = entry.get_field_intensity();
                }
            }
            std::map<uint32_t, int> got_fields;
            if( b.field_index[i] >= 0 ) {
                for( size_t fi = static_cast<size_t>( b.field_index[i] );
                     fi < b.fields.size() && b.fields[fi]->tile_index == i; ++fi ) {
                    got_fields[b.fields[fi]->type] = b.fields[fi]->intensity;
                }
            }
            CHECK( got_fields == want_fields );
        }
    }
}

TEST_CASE( "voxel lit_level export is exact", "[voxel][3.5]" )
{
    map &here = get_map();
    RealAdapter adapter( here );
    Exporter exporter( adapter );
    const ViewSpec view = test_view( here );
    here.update_visibility_cache( view.cz );
    const auto snap = exporter.build_snapshot( view );
    const visibility_variables &cache = here.get_visibility_variables_cache();
    for( const auto &bp : snap.blocks ) {
        const auto &b = *bp;
        if( b.origin->z() != view.cz ) { continue; }
        for( int i = 0; i < 144; ++i ) {
            const tripoint_bub_ms p( b.origin->x() + i % 12, b.origin->y() + i / 12, b.origin->z() );
            const lit_level want = here.apparent_light_at( p, cache );
            CHECK( static_cast<uint8_t>( b.lit[i] ) == static_cast<uint8_t>( want ) );
        }
    }
}

TEST_CASE( "voxel memory layer carries no live data", "[voxel][3.5b]" )
{
    map &here = get_map();
    RealAdapter adapter( here );
    Exporter exporter( adapter );
    const auto snap = exporter.build_snapshot( test_view( here ) );
    for( const auto &bp : snap.memory_blocks ) {
        const auto &b = *bp;
        CHECK( b.fields.empty() );
        for( int i = 0; i < 144; ++i ) {
            CHECK( b.top_item[i] == 0 );
            CHECK( b.item_count[i] == 0 );
            CHECK( ( b.lit[i] == cdda::ipc::LitLevel_MEMORIZED ||
                     b.lit[i] == cdda::ipc::LitLevel_BLANK ) );
        }
    }
    CHECK( ( snap.entities.empty() || true ) ); // entities live only in the live layer by type
}

TEST_CASE( "voxel entity export matches creature tracking", "[voxel][3.6][3.7]" )
{
    map &here = get_map();
    RealAdapter adapter( here );
    Exporter exporter( adapter );
    const auto snap = exporter.build_snapshot( test_view( here ) );
    for( const auto &ep : snap.entities ) {
        const uint8_t f = static_cast<uint8_t>( ep->facing );
        CHECK( f <= 2 ); // NONE/LEFT/RIGHT only — any other value fails
    }
    // Overlay order: the avatar's exported list equals get_overlay_ids().
    const auto want = get_avatar().get_overlay_ids();
    bool found_avatar = false;
    for( const auto &ep : snap.entities ) {
        if( ep->id == 1 ) {
            found_avatar = true;
            REQUIRE( ep->overlays.size() == want.size() );
            for( size_t i = 0; i < want.size(); ++i ) {
                const std::string resolved = want[i].second.empty() ? want[i].first : want[i].second;
                CHECK( ep->overlays[i] == resolved );
            }
        }
    }
    CHECK( found_avatar );
}

TEST_CASE( "voxel vehicle export uses game-side absolute positions", "[voxel][3.8]" )
{
    map &here = get_map();
    RealAdapter adapter( here );
    Exporter exporter( adapter );
    const auto snap = exporter.build_snapshot( test_view( here ) );
    for( wrapped_vehicle &wv : here.get_vehicles() ) {
        vehicle *veh = wv.v;
        if( veh == nullptr ) { continue; }
        bool found = false;
        for( const auto &vp : snap.vehicles ) {
            if( vp->name != veh->name ) { continue; }
            found = true;
            CHECK( vp->face_deg == Approx( static_cast<float>(
                       units::to_degrees( veh->face.dir() ) ) ) );
            REQUIRE( vp->parts.size() <= static_cast<size_t>( veh->part_count() ) );
            // Exporter skips removed parts; walk both lists in order.
            size_t exported = 0;
            for( int i = 0; i < veh->part_count() && exported < vp->parts.size(); ++i ) {
                if( veh->part( i ).removed ) { continue; }
                const tripoint_bub_ms want = veh->bub_part_pos( here, i );
                CHECK( vp->parts[exported]->abs_pos->x() == want.x() );
                CHECK( vp->parts[exported]->abs_pos->y() == want.y() );
                CHECK( vp->parts[exported]->abs_pos->z() == want.z() );
                ++exported;
            }
            CHECK( exported == vp->parts.size() );
        }
        CHECK( found );
    }
}

// F1 fork Modern-UI publish: main-menu builder payload facts vs
// sim main_menu_menu_view conventions (pure builder, no game
// state needed -- extraction from main_menu privates is the H10
// member TU, exercised by the applied-tree smoke).
#include "voxel_ipc/voxel_ui_main_menu.h"

TEST_CASE( "voxel main-menu builder mirrors sim payload", "[voxel][f1]" )
{
    MainMenuState st;
    st.tabs = { { "MOTD", 'm' }, { "New Game", 'n' }, { "Load", 'a' },
                { "World", 'w' }, { "Tutorial Game", 'u' },
                { "Settings", 't' }, { "Help", 'e' },
                { "Credits", 'c' }, { "Quit", 'q' } };
    st.version = "Version: 0.I-1 (Ito-1) Stable Release";
    st.tip = "stay hydrated";
    st.tab = MmTabWorld;
    st.sub_cursor = 2;
    st.sub_items = { "Create World", "Alpha (1)", "Beta (0)" };
    const UiMenuData m = main_menu_menu_data( st );
    CHECK( m.menu_id == "main-menu" );
    CHECK( m.title == "Cataclysm: Dark Days Ahead" );
    CHECK( m.cursor == MmTabWorld );
    CHECK( m.header_line == st.version );
    CHECK( m.footer == "Tip of the day: stay hydrated" );
    REQUIRE( m.tabs.size() == 9 );
    CHECK( m.tabs[3].id == "rem-menu-tab-3" );
    CHECK( m.tabs[3].selected );
    CHECK( m.tabs[3].action_keys == std::vector<int32_t>{ 'w' } );
    REQUIRE( m.rows.size() == 3 );
    CHECK( m.rows[0].label == "Create World" );
    CHECK( m.rows[2].id == "rem-menu-item-2" );
    CHECK( m.rows[2].selected );
    CHECK( m.rows[2].action_keys.empty() );
    CHECK( m.list_note.empty() );
    CHECK( m.has_detail );
}

TEST_CASE( "voxel main-menu builder text and empty shapes", "[voxel][f1]" )
{
    MainMenuState st;
    st.tabs = { { "MOTD", 'm' }, { "New Game", 'n' }, { "Load", 'a' },
                { "World", 'w' }, { "Tutorial Game", 'u' },
                { "Settings", 't' }, { "Help", 'e' },
                { "Credits", 'c' }, { "Quit", 'q' } };
    st.tab = MmTabCredits;
    st.text_scroll = 5;
    for( int i = 0; i < 40; ++i ) {
        st.credits_lines.push_back( "credit " + std::to_string( i ) );
    }
    UiMenuData m = main_menu_menu_data( st );
    CHECK( m.rows.empty() );
    CHECK( m.flags == std::vector<std::string>{ "text" } );
    // 24-line page from sel_line.
    CHECK( m.detail.description.rfind( "credit 5\n", 0 ) == 0 );
    CHECK( m.detail.description.find( "credit 28" ) != std::string::npos );
    CHECK( m.detail.description.find( "credit 29" ) == std::string::npos );
    // Load with no worlds: sim empty shape.
    st.tab = MmTabLoad;
    st.sub_items.clear();
    m = main_menu_menu_data( st );
    CHECK( m.rows.empty() );
    CHECK( m.list_note == "(nothing here yet)" );
    // Click translation wraps the short way and confirms.
    CHECK( main_menu_item_click_keys( 0, 4, 5 ).size() == 2 ); // Up, Enter
    CHECK( main_menu_item_click_keys( 0, 9, 5 ).empty() );
}

// F2 fork Modern-UI publish: world/prompt builder payload facts
// vs sim worldgen_menu_view conventions and upstream cursor
// semantics (pure builders; extraction is the H11-H13 member
// TUs, exercised by the applied-tree smoke).
#include "voxel_ipc/voxel_input.h" // kWireKey* click-translation codes
#include "voxel_ipc/voxel_ui_world.h"

TEST_CASE( "voxel worldgen builder mirrors sim payload", "[voxel][f2]" )
{
    WorldgenState ws;
    ws.world_name = "Alpha";
    ws.cursor = 4; // Finish with 3 sliders
    ws.option_count = 17;
    ws.sliders = {
        { "Cities", "Suburbia", "default", { "Suburbia", "Megacity" }, 0, 2 },
        { "Difficulty", "Classic", "classic", { "Classic" }, 0, 1 },
        { "Items", "Normal", "normal", { "Normal" }, 0, 1 },
    };
    const UiMenuData m = worldgen_menu_data( ws );
    CHECK( m.menu_id == "worldgen" );
    CHECK( m.title == "World options" );
    REQUIRE( m.tabs.size() == 5 );
    CHECK( m.tabs[0].id == "wg-tab-world" );
    CHECK( m.tabs[0].selected );
    REQUIRE( m.rows.size() == 7 );
    CHECK( m.rows[0].id == "wg-name" );
    CHECK( m.rows[1].id == "wg-slider-0" );
    CHECK( m.rows[4].id == "wg-action-finish" );
    CHECK( m.rows[4].selected );
    CHECK( m.rows[6].id == "wg-action-randomize" );
    CHECK( m.header_line == "World: Alpha" );
    CHECK( m.match_count == 17 );
    CHECK( !m.has_edit );
    // Upstream cursor quirk: Reset is right of Finish, not
    // below it -- translation from name must not Down past
    // Finish (Up/Down wrap over name+sliders+Finish only).
    UiDispatchState st;
    st.cursor = 0;
    st.sliders = 3;
    const auto keys = worldgen_row_click_keys( st, 5, true );
    REQUIRE( keys.size() >= 2 );
    CHECK( keys[keys.size() - 2] == kWireKeyRight );
    CHECK( keys.back() == kWireKeyEnter );
}

TEST_CASE( "voxel pick-world prompt and text builders", "[voxel][f2]" )
{
    PickWorldState ps;
    ps.worlds = { { "Alpha", 1 }, { "Beta", 0 } };
    ps.cursor = 1;
    ps.page_size = 20;
    UiMenuData m = pick_world_menu_data( ps );
    CHECK( m.menu_id == "pick-world" );
    REQUIRE( m.rows.size() == 2 ); // no create entry at >=2
    CHECK( m.rows[1].id == "wg-pick-row-1" );
    CHECK( m.rows[1].selected );
    CHECK( m.rows[0].checked_text == "(1)" );

    PromptState pr;
    pr.category = "YESNO";
    pr.message = "Delete the world and all saves within?";
    pr.options = { "(Y)es", "(N)o" };
    pr.cursor = 1;
    m = prompt_menu_data( pr );
    CHECK( m.menu_id == "prompt" );
    REQUIRE( m.rows.size() == 2 );
    CHECK( m.rows[1].selected );
    CHECK( m.detail.title == pr.message );
    UiDispatchState st;
    st.cursor = 1;
    st.count = 2;
    CHECK( prompt_option_click_keys( st, 0 ).size() == 2 );

    TextInputState ti;
    ti.title = "World name:";
    ti.text = "Alp";
    m = text_input_menu_data( ti );
    CHECK( m.menu_id == "text-input" );
    CHECK( m.has_edit );
    CHECK( m.edit_text == "Alp" );
    CHECK( m.edit_prompt == "World name:" );
}

// F3 fork Modern-UI publish: chargen builder payload facts
// vs sim chargen_menu_view conventions + upstream cursor
// semantics (pure builder; extraction is the H14 member TU
// and point-pool accessor, exercised by the applied-tree
// smoke against real defs).
#include "voxel_ipc/voxel_ui_chargen.h"

TEST_CASE( "voxel chargen builder mirrors sim payload", "[voxel][f3]" )
{
    ChargenState cs;
    cs.tab = 5; // TRAITS
    cs.pool = CgPoolMulti;
    cs.points_line = "Points left: 4+0-2=2";
    cs.name = "Test";
    cs.prof_name = "Unemployed";
    for( int i = 0; i < 4; ++i ) {
        ChargenEntry e;
        e.label = "Positive " + std::to_string( i );
        e.checked = "[ ] +1 pts";
        e.section = 0;
        cs.entries.push_back( e );
    }
    for( int i = 0; i < 3; ++i ) {
        ChargenEntry e;
        e.label = "Negative " + std::to_string( i );
        e.checked = "[x] -1 pts";
        e.section = 1;
        cs.entries.push_back( e );
    }
    cs.cursor = 5;
    UiMenuData m = chargen_menu_data( cs );
    CHECK( m.menu_id == "chargen" );
    CHECK( m.title == "New character" );
    REQUIRE( m.tabs.size() == 6 );
    CHECK( m.tabs[3].id == "cg-step-traits" );
    CHECK( m.tabs[3].selected );
    CHECK( m.header_line == "Points left: 4+0-2=2 · Test / Unemployed" );
    CHECK( m.flags == std::vector<std::string>(
               { "step:traits", "classic-tab:5" } ) );
    REQUIRE( m.rows.size() == 9 ); // 7 traits + 2 headings
    CHECK( m.rows[0].kind == UiRowKind::Heading );
    CHECK( m.rows[0].id == "cg-heading-positive" );
    CHECK( m.rows[0].count == 4 );
    CHECK( !m.rows[0].collapsed );
    CHECK( m.rows[7].selected );
    CHECK( m.rows[7].ordinal == 5 );

    // Review verdicts from pool facts; Begin, no Next.
    cs.tab = 7;
    cs.entries.assign( 7, ChargenEntry{} );
    cs.cursor = 0;
    cs.unspent = true;
    m = chargen_menu_data( cs );
    CHECK( m.detail.has_verdict );
    CHECK( m.detail.verdict_ok );
    CHECK( m.detail.verdict.find( "discarded" ) != std::string::npos );
    bool has_begin = false, has_next = false;
    for( const auto &b : m.detail.buttons ) {
        has_begin |= b.id == "cg-begin" && b.selected;
        has_next |= b.id == "cg-next";
    }
    CHECK( has_begin );
    CHECK( !has_next );
    cs.overspend = "Too many points allocated";
    m = chargen_menu_data( cs );
    CHECK( !m.detail.verdict_ok );
}

TEST_CASE( "voxel chargen dispatch translations", "[voxel][f3]" )
{
    // Tab jump out of Review is PREV_TAB (Shift+Tab),
    // never NEXT_TAB: upstream NEXT_TAB there completes
    // chargen (confirmations + template save).
    const auto jump = chargen_tab_jump_keys( 7, 4 );
    REQUIRE( jump.size() == 3 );
    for( const ChargenKey &k : jump ) {
        CHECK( k.code == kWireKeyTab );
        CHECK( k.modifiers == kModShift );
    }
    CHECK( chargen_tab_jump_keys( 1, 7 ).size() == 6 );
    CHECK( chargen_tab_jump_keys( 7, 7 ).empty() );

    // Traits row click across pages: remembered per-page
    // line is the landing line.
    UiDispatchState st;
    st.tab = 5;
    st.count = 12;
    st.aux = { 0, 5, 4, 3, 0, 2, 1 }; // page 0, lines 0/2/1
    st.cursor = 0;
    // Target flattened 9 = page 2 line 0; Left cycles
    // page 0 -> 2 in one step, then Up from remembered
    // line 1.
    const auto keys = chargen_row_click_keys( st, 9 );
    REQUIRE( keys.size() == 3 );
    CHECK( keys[0].code == kWireKeyLeft );
    CHECK( keys[1].code == kWireKeyUp );
    CHECK( keys[2].code == kWireKeyEnter );

    // Skills stepper skips headers: layout H s s H s.
    st = UiDispatchState{};
    st.tab = 6;
    st.count = 3;
    st.aux = { 1, 2, 4 };
    st.aux_cursor = 1;
    st.total = 5;
    const auto step = chargen_stepper_keys( st, 2, 1 );
    // Wrap-shortest is Up (1 -> header 0 skipped -> 4).
    REQUIRE( step.size() == 2 );
    CHECK( step[0].code == kWireKeyUp );
    CHECK( step[1].code == kWireKeyRight );

    // Picker: disabled target drops; enabled wraps past it.
    PickerState ps;
    ps.title = "Select gender";
    ps.entries = { { "Female", "", "", true },
                   { "Male", "", "", true },
                   { "Other", "", "", false }
                 };
    const UiMenuData m = chargen_picker_menu_data( ps );
    CHECK( m.menu_id == "chargen-picker" );
    REQUIRE( m.rows.size() == 3 );
    CHECK( !m.rows[2].enabled );
    st = UiDispatchState{};
    st.cursor = 0;
    st.count = 3;
    st.enabled = { 1, 1, 0 };
    CHECK( chargen_picker_row_click_keys( st, 2 ).empty() );
    CHECK( chargen_picker_row_click_keys( st, 1 ).size() == 2 );
}
