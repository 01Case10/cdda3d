// CDDA Voxel Frontend -- F3 chargen state extraction, game
// side.
//
// Defines avatar::voxel_publish_chargen() and
// uilist::voxel_publish_snapshot() -- declared in upstream
// avatar.h / uilist.h by the H14 anchored edits, called
// from each set_* tab's on_redraw lambda (registration
// lands before the H9 redraw tail publishes) and from the
// uilist::query loop respectively. Chargen state lives in
// set_* function locals (cursor, filtered/sorted display
// lists, filter string) over the live avatar + scenario
// global, so -- as with H10/H11 -- member definitions in
// our TU are the smallest legitimate seam. The payload
// shapes live in the pure builder (voxel_ui_chargen.cpp);
// this TU only extracts plain state from real defs and
// registers it with the Frontend registry.
//
// Anchored-call argument shapes (ids / ints / texts):
//   tab 0 POINTS:      ids=offered pool labels,
//                      texts=offered pool descriptions,
//                      ints=offered pool_type values,
//                      cursor=highlighted
//   tab 1 SCENARIO:    ids=sorted scenario ids, cursor=cur_id
//   tab 2 PROFESSION:  ids=sorted profession ids, cursor=cur_id
//   tab 3 BACKGROUND:  ids=sorted hobby ids, cursor=cur_id
//   tab 4 STATS:       cursor=sel
//   tab 5 TRAITS:      ids=trait ids flattened page0+1+2,
//                      ints={page,size0,size1,size2,
//                            line0,line1,line2},
//                      cursor=flattened cursor
//   tab 6 SKILLS:      ids=skill ids in skill_list order
//                      ("" = category header), cursor=cur_pos
//   tab 7 DESCRIPTION: cursor=selector, ints={allow_reroll}
// filter is the tab's filterstring (list tabs).
//
// Point arithmetic is NEVER recomputed here: the H14
// accessor (voxel_chargen_pool_facts, defined in
// newcharacter.cpp over its file-static pool functions)
// supplies points_line + pure/left facts + overspend text.
// Display lists are the upstream locals verbatim (ids), so
// ordering/filter/sort can never drift from the curses
// list the keys will drive.
//
// Cost discipline matches F1/F2: early-out unless the
// frontend was requested; with publish toggled off the
// snapshot only registers internally (no wire, no shm).
// Extraction is O(display list) per redraw -- the same
// order as the upstream tab draw itself.
#include "avatar.h"

#include <algorithm>
#include <string>
#include <vector>

#include "calendar.h" // to_string(time_point)
#include "enum_conversions.h" // io::enum_to_string(blood_type)
#include "game_constants.h" // MAX_STAT
#include "item.h"
#include "mutation.h"
#include "options.h"
#include "output.h" // remove_color_tags
#include "player_difficulty.h" // pool_type, HIGH_STAT
#include "profession.h"
#include "scenario.h"
#include "skill.h"
#include "start_location.h"
#include "string_formatter.h"
#include "translations.h"
#include "uilist.h"
#include "voxel_hooks.h"
#include "voxel_ui_chargen.h"
#include "worldfactory.h"

namespace
{

using namespace voxel_ipc;

std::string strip( const std::string &s )
{
    return remove_color_tags( s );
}

UiLineData line( const std::string &label, const std::string &value )
{
    UiLineData l;
    l.label = label;
    l.value = value;
    return l;
}

std::string signed_pts( int points )
{
    return ( points >= 0 ? "+" : "" ) + std::to_string( points );
}

bool trait_locked( const avatar &u, const trait_id &trait )
{
    if( get_scenario()->is_locked_trait( trait ) ||
        u.prof->is_locked_trait( trait ) ) {
        return true;
    }
    for( const profession *hobby : u.hobbies ) {
        if( hobby->is_locked_trait( trait ) ) { return true; }
    }
    return false;
}

// Profession/hobby detail groups (sim: Skills/Traits/Gear).
void prof_groups( ChargenState &state, const profession &prof,
                  bool male )
{
    UiGroupData skills;
    skills.title = _( "Skills" );
    for( const profession::StartingSkill &e : prof.skills() ) {
        skills.lines.push_back( line( e.first->name(),
                                      std::to_string( e.second ) ) );
    }
    if( !skills.lines.empty() ) { state.detail_groups.push_back( skills ); }
    UiGroupData traits;
    traits.title = _( "Traits" );
    for( const trait_and_var &t : prof.get_locked_traits() ) {
        traits.lines.push_back( line( strip( t.name() ), "" ) );
    }
    if( !traits.lines.empty() ) { state.detail_groups.push_back( traits ); }
    UiGroupData gear;
    gear.title = _( "Gear" );
    for( const item &it : prof.items( male, {} ) ) {
        if( gear.lines.size() >= 16 ) { break; }
        gear.lines.push_back( line( strip( it.tname() ), "" ) );
    }
    if( !gear.lines.empty() ) { state.detail_groups.push_back( gear ); }
}

} // namespace

void avatar::voxel_publish_chargen(
    int tab, pool_type pool, int cursor,
    const std::vector<std::string> &ids,
    const std::vector<int> &ints,
    const std::vector<std::string> &texts,
    const std::string &filter )
{
    if( !voxel_ipc::frontend_requested() ) { return; }
    const avatar &u = *this;
    ChargenState state;
    state.tab = tab;
    state.pool = static_cast<int>( pool );
    state.name = u.name;
    state.prof_name = strip( u.prof->gender_appropriate_name( u.male ) );
    state.filter = filter;
    voxel_chargen_pool_facts( u, pool, state.points_line,
                              state.pure_stat, state.pure_trait,
                              state.pure_skill, state.left_stat,
                              state.left_trait, state.left_skill,
                              state.total_left, state.unspent,
                              state.overspend );
    state.points_line = strip( state.points_line );
    state.overspend = strip( state.overspend );

    UiDispatchState dispatch;
    dispatch.tab = tab;

    switch( tab ) {
        case 0: { // POINTS
            state.cursor = cursor;
            int active = 0;
            for( size_t i = 0; i < ids.size(); ++i ) {
                ChargenEntry e;
                e.label = strip( ids[i] );
                e.detail = i < texts.size() ? strip( texts[i] ) : "";
                const bool selected = i < ints.size() &&
                                      ints[i] == state.pool;
                if( selected ) { active = static_cast<int>( i ); }
                e.checked = selected ? _( "selected" ) : "";
                state.entries.push_back( e );
            }
            if( cursor >= 0 && cursor < static_cast<int>( ids.size() ) ) {
                state.detail_title = strip( ids[static_cast<size_t>( cursor )] );
                state.detail_description =
                    cursor < static_cast<int>( texts.size() )
                    ? strip( texts[static_cast<size_t>( cursor )] ) : "";
                state.detail_stats.push_back(
                    line( _( "Points" ), state.points_line ) );
            }
            dispatch.cursor = state.cursor;
            dispatch.count = static_cast<int>( ids.size() );
            dispatch.aux = { active };
            break;
        }
        case 1: { // SCENARIO
            state.cursor = cursor;
            for( const std::string &id : ids ) {
                const scenario &scen = string_id<scenario>( id ).obj();
                ChargenEntry e;
                e.label = strip( scen.gender_appropriate_name( u.male ) );
                e.detail = strip( scen.start_name() );
                e.checked = std::to_string( scen.point_cost() ) + " pts" +
                            ( &scen == get_scenario() ? " · selected" : "" );
                e.enabled = scen.can_pick().success();
                state.entries.push_back( e );
            }
            if( cursor >= 0 && cursor < static_cast<int>( ids.size() ) ) {
                const scenario &scen =
                    string_id<scenario>( ids[static_cast<size_t>( cursor )] ).obj();
                state.detail_title =
                    strip( scen.gender_appropriate_name( u.male ) );
                state.detail_description = strip( scen.description( u.male ) );
                state.detail_stats = {
                    line( _( "Points" ), std::to_string( scen.point_cost() ) ),
                    line( _( "Start" ), strip( scen.start_name() ) ),
                    line( _( "Selected" ),
                          &scen == get_scenario() ? _( "yes" ) : _( "no" ) ),
                };
                ret_val<void> can_pick = scen.can_pick();
                if( !can_pick.success() ) {
                    state.notes.push_back( strip( can_pick.str() ) );
                }
                UiGroupData locked;
                locked.title = _( "Locked traits" );
                for( const trait_id &t : scen.get_locked_traits() ) {
                    locked.lines.push_back(
                        line( strip( u.mutation_name( t ) ), "" ) );
                }
                if( !locked.lines.empty() ) {
                    state.detail_groups.push_back( locked );
                }
            }
            dispatch.cursor = state.cursor;
            dispatch.count = static_cast<int>( ids.size() );
            break;
        }
        case 2:
        case 3: { // PROFESSION / BACKGROUND
            state.cursor = cursor;
            for( const std::string &id : ids ) {
                const profession &prof = profession_id( id ).obj();
                ChargenEntry e;
                e.label = strip( prof.gender_appropriate_name( u.male ) );
                if( tab == 2 ) {
                    e.checked = std::to_string( prof.point_cost() ) + " pts" +
                                ( &prof == u.prof ? " · selected" : "" );
                } else {
                    e.checked = std::string(
                                    u.hobbies.count( &prof ) ? "[x] " : "[ ] " ) +
                                std::to_string( prof.point_cost() ) + " pts";
                }
                e.enabled = prof.can_pick().success();
                state.entries.push_back( e );
            }
            if( cursor >= 0 && cursor < static_cast<int>( ids.size() ) ) {
                const profession &prof =
                    profession_id( ids[static_cast<size_t>( cursor )] ).obj();
                state.detail_title =
                    strip( prof.gender_appropriate_name( u.male ) );
                state.detail_description = strip( prof.description( u.male ) );
                const bool chosen = tab == 2 ? &prof == u.prof
                                    : u.hobbies.count( &prof ) != 0;
                state.detail_stats = {
                    line( _( "Points" ), std::to_string( prof.point_cost() ) ),
                    line( tab == 2 ? _( "Selected" ) : _( "Chosen" ),
                          chosen ? _( "yes" ) : _( "no" ) ),
                };
                ret_val<void> can_pick = prof.can_pick();
                if( !can_pick.success() ) {
                    state.notes.push_back( strip( can_pick.str() ) );
                }
                prof_groups( state, prof, u.male );
            }
            dispatch.cursor = state.cursor;
            dispatch.count = static_cast<int>( ids.size() );
            break;
        }
        case 4: { // STATS
            state.cursor = std::clamp( cursor, 0, 3 );
            const int max_stat = pool == pool_type::FREEFORM ? 20 : MAX_STAT;
            state.stat_max = max_stat;
            const int values[4] = { u.str_max, u.dex_max, u.int_max,
                                    u.per_max
                                  };
            static const char *names[4] = { "Strength", "Dexterity",
                                            "Intelligence", "Perception"
                                          };
            for( int i = 0; i < 4; ++i ) {
                const int v = values[i];
                const char *desc = v >= 20 ? "inhuman"
                                   : v > 14 ? "extraordinary"
                                   : v > 12 ? "top 1%"
                                   : v > 10 ? "top 10%"
                                   : v > 8 ? "above average"
                                   : v == 8 ? "average human"
                                   : v > 6 ? "below average"
                                   : v > 4 ? "impaired"
                                   : "incapacitated";
                const int pct = std::clamp(
                                    ( v - 4 ) * 100 / std::max( 1, max_stat - 4 ),
                                    0, 100 );
                ChargenEntry e;
                e.label = _( names[i] );
                e.detail = _( desc );
                e.checked = std::to_string( v );
                e.columns = { std::to_string( v ), std::to_string( pct ),
                              _( desc )
                            };
                e.count = v;
                state.entries.push_back( e );
            }
            const int v = values[state.cursor];
            state.stat_value = v;
            state.detail_title = std::string( _( names[state.cursor] ) ) +
                                 " " + std::to_string( v );
            state.detail_description = string_format(
                                           _( "Stats range 4..%d in this pool. Raising past %d costs an extra point per point (Classic stat cost)." ),
                                           max_stat, HIGH_STAT );
            state.detail_stats = {
                line( _( "Value" ), std::to_string( v ) ),
                line( _( "Cost of next point" ),
                      std::to_string( 1 + ( v >= HIGH_STAT ? 1 : 0 ) ) ),
                line( _( "Points" ), state.points_line ),
            };
            dispatch.cursor = state.cursor;
            dispatch.count = 4;
            break;
        }
        case 5: { // TRAITS
            state.cursor = cursor;
            const int sizes[3] = { ints.size() > 1 ? ints[1] : 0,
                                   ints.size() > 2 ? ints[2] : 0,
                                   ints.size() > 3 ? ints[3] : 0
                                 };
            for( size_t i = 0; i < ids.size(); ++i ) {
                const trait_id trait( ids[i] );
                const mutation_branch &mdata = trait.obj();
                const bool locked = trait_locked( u, trait );
                const bool chosen = u.has_trait( trait );
                ChargenEntry e;
                e.label = strip( u.mutation_name( trait ) );
                e.detail = locked ? _( "locked" ) : "";
                e.checked = std::string( chosen || locked ? "[x] " : "[ ] " ) +
                            signed_pts( mdata.points ) + " pts" +
                            ( locked ? " · locked" : "" );
                e.section = static_cast<int>( i ) < sizes[0] ? 0
                            : static_cast<int>( i ) < sizes[0] + sizes[1] ? 1 : 2;
                state.entries.push_back( e );
            }
            if( cursor >= 0 && cursor < static_cast<int>( ids.size() ) ) {
                const trait_id trait( ids[static_cast<size_t>( cursor )] );
                const mutation_branch &mdata = trait.obj();
                const bool locked = trait_locked( u, trait );
                state.detail_title = strip( u.mutation_name( trait ) );
                state.detail_description = strip( u.mutation_desc( trait ) );
                state.detail_stats = {
                    line( _( "Points" ), signed_pts( mdata.points ) ),
                    line( _( "State" ),
                          locked ? _( "locked by scenario/profession" )
                          : u.has_trait( trait ) ? _( "chosen" )
                          : _( "not chosen" ) ),
                };
            }
            dispatch.cursor = state.cursor;
            dispatch.count = static_cast<int>( ids.size() );
            dispatch.aux = { ints.empty() ? 0 : ints[0],
                             sizes[0], sizes[1], sizes[2],
                             ints.size() > 4 ? ints[4] : 0,
                             ints.size() > 5 ? ints[5] : 0,
                             ints.size() > 6 ? ints[6] : 0
                           };
            break;
        }
        case 6: { // SKILLS
            // ids is the upstream skill_list ("" = header);
            // entries are skills only, dispatch maps back to
            // cur_pos space for header-skipping moves.
            std::map<skill_id, int> bonus;
            for( const profession::StartingSkill &e : u.prof->skills() ) {
                bonus[e.first] += e.second;
            }
            for( const profession *hobby : u.hobbies ) {
                for( const profession::StartingSkill &e : hobby->skills() ) {
                    bonus[e.first] += e.second;
                }
            }
            int skill_index = -1;
            for( size_t i = 0; i < ids.size(); ++i ) {
                if( ids[i].empty() ) { continue; }
                ++skill_index;
                const skill_id skill( ids[i] );
                const int allocated =
                    static_cast<int>( u.get_skill_level( skill ) );
                const int extra = bonus[skill];
                ChargenEntry e;
                e.label = strip( skill->name() );
                e.detail = ids[i];
                e.checked = extra > 0
                            ? std::to_string( allocated ) + " (+" +
                            std::to_string( extra ) + ")"
                            : std::to_string( allocated );
                e.columns = { std::to_string( allocated ),
                              std::to_string( extra ),
                              std::to_string( allocated + extra )
                            };
                e.count = allocated;
                state.entries.push_back( e );
                dispatch.aux.push_back( static_cast<int>( i ) );
                if( static_cast<int>( i ) == cursor ) {
                    state.cursor = skill_index;
                    state.skill_allocated = allocated;
                    state.detail_title = strip( skill->name() );
                    state.detail_description = strip( skill->description() );
                    state.detail_stats = {
                        line( _( "Allocated" ), std::to_string( allocated ) ),
                        line( _( "Profession/background bonus" ),
                              std::to_string( extra ) ),
                        line( _( "Total" ),
                              std::to_string( allocated + extra ) ),
                        line( _( "Cost of next level" ),
                              std::to_string(
                                  voxel_chargen_skill_cost( u, skill ) ) ),
                        line( _( "Points" ), state.points_line ),
                    };
                }
            }
            dispatch.cursor = state.cursor;
            dispatch.count = static_cast<int>( state.entries.size() );
            dispatch.aux_cursor = cursor;
            dispatch.total = static_cast<int>( ids.size() );
            break;
        }
        case 7: { // DESCRIPTION / Review
            state.cursor = std::clamp( cursor, 0, 6 );
            state.allow_reroll = !ints.empty() && ints[0] != 0;
            state.select_city = get_option<bool>( "SELECT_STARTING_CITY" );
            // Outfit gender is a file-static in
            // newcharacter.cpp with no accessor; the row
            // shows the upstream draw_outfit convention via
            // the H14 texts argument (anchored call passes
            // the current outfit label).
            const std::string outfit =
                texts.empty() ? "" : strip( texts[0] );
            std::string location = _( "Random location" );
            if( !u.random_start_location ) {
                location = strip( u.start_location->name() );
            }
            if( u.starting_city.has_value() ) {
                location += " (" + u.starting_city->name + ")";
            }
            const std::string blood =
                io::enum_to_string( u.my_blood_type ) +
                ( u.blood_rh_factor ? "+" : "-" );
            const struct {
                const char *label;
                std::string value;
            } fields[7] = {
                { "Name", u.name },
                { "Gender", u.male ? _( "Male" ) : _( "Female" ) },
                { "Outfit", outfit },
                { "Height", std::to_string( u.base_height() ) + " cm" },
                { "Age", std::to_string( u.base_age() ) },
                { "Blood", blood },
                { "Location", location },
            };
            for( const auto &f : fields ) {
                ChargenEntry e;
                e.label = _( f.label );
                e.checked = f.value;
                e.columns = { f.value };
                state.entries.push_back( e );
            }
            state.detail_title = _( "Review" );
            state.detail_description =
                _( "Begin starts the game with this character." );
            state.detail_stats = {
                line( _( "Name" ),
                      u.name.empty() ? _( "(random on Begin)" ) : u.name ),
                line( _( "Scenario" ),
                      strip( get_scenario()->gender_appropriate_name( u.male ) ) ),
                line( _( "Profession" ), state.prof_name ),
                line( _( "Stats" ),
                      string_format( "STR %d DEX %d INT %d PER %d",
                                     u.str_max, u.dex_max, u.int_max,
                                     u.per_max ) ),
                line( _( "Points" ), state.points_line ),
                line( _( "World" ),
                      world_generator->active_world == nullptr ? ""
                      : world_generator->active_world->world_name ),
                line( _( "Cataclysm" ),
                      to_string( get_scenario()->start_of_cataclysm() ) ),
                line( _( "Game start" ),
                      to_string( get_scenario()->start_of_game() ) ),
            };
            dispatch.cursor = state.cursor;
            dispatch.count = 7;
            break;
        }
        default:
            return;
    }

    voxel_ipc::hook_register_surface(
        "chargen", voxel_ipc::chargen_menu_data( state ), dispatch );
}

void uilist::voxel_publish_snapshot() const
{
    if( !voxel_ipc::frontend_requested() ) { return; }
    // Scoped to chargen sub-pickers (F4 owns generic
    // uilist): publish only while a chargen surface is
    // registered. MA style selection runs in
    // avatar::initialize, after chargen completes but
    // before the in-world send boundary clears the surface.
    if( !voxel_ipc::hook_surface_registered( "chargen" ) ) { return; }
    PickerState state;
    state.title = strip( title );
    state.text = strip( text );
    state.filter = filter;
    state.cursor = fselected;
    state.allow_cancel = allow_cancel;
    // First query iteration runs before uilist setup()
    // populates fentries (filterlist on first draw); with
    // no filter the display list is every entry.
    std::vector<int> display = fentries;
    if( display.empty() && filter.empty() ) {
        for( size_t i = 0; i < entries.size(); ++i ) {
            display.push_back( static_cast<int>( i ) );
        }
    }
    for( int idx : display ) {
        const uilist_entry &entry = entries[static_cast<size_t>( idx )];
        PickerEntry e;
        e.label = strip( entry.txt );
        e.detail = strip( entry.ctxt );
        e.description = strip( entry.desc );
        e.enabled = entry.enabled;
        state.entries.push_back( e );
    }
    UiDispatchState dispatch;
    dispatch.cursor = state.cursor;
    dispatch.count = static_cast<int>( state.entries.size() );
    for( const PickerEntry &e : state.entries ) {
        dispatch.enabled.push_back( e.enabled ? 1 : 0 );
    }
    voxel_ipc::hook_register_surface(
        "chargen-picker",
        voxel_ipc::chargen_picker_menu_data( state ), dispatch );
}
