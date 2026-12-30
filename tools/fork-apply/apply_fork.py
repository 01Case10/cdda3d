#!/usr/bin/env python3
"""Apply the CDDA Voxel fork (hooks H1-H14 + backports B1-B4) to a CDDA
0.I-1 checkout, in place.

Usage:
    apply_fork.py <path-to-cdda-0.I-1-checkout> [--repo-root <path>]
    apply_fork.py <path-to-cdda-0.I-1-checkout> --check

The repo root (this project's tree, holding fork/ and tools/) defaults
to the parent of tools/ relative to this script.

What it does, in order (all anchors are preflight-verified before any
file is written; an anchor mismatch aborts with the hook name and a
nonzero exit, leaving the checkout untouched):

  1. Verifies the checkout really is 0.I-1-shaped (signature anchors:
     free-function do_turn, lit_level : int, cli_opts, non-recursive
     CMake glob, ...). Refuses otherwise.
  2. Copies fork/src/voxel_ipc/ -> src/voxel_ipc/ and
     fork/tests/voxel_exporter_tests.cpp -> tests/.
  3. Stages the FlatBuffers 24.3.25 headers from
     tools/stub-server/third_party/flatbuffers/ into
     src/voxel_ipc/flatbuffers/ (upstream vendors 1.12.0; the
     generated IPC header static_asserts 24.3.25, and its quoted
     "flatbuffers/flatbuffers.h" include resolves next to itself).
  4. Applies hooks H1-H14 (fork/hooks/hook_patches.md) and backports
     B1-B4 (fork/hooks/backport_patches.md) as exact-string anchored
     edits. Adaptations from the documents are listed in README.md.
  5. Adds the CMake build lines to src/CMakeLists.txt (module
     sources + per-source include dir, SKIP_PRECOMPILE_HEADERS for
     the module, ws2_32 link on Windows). Recognises the block
     tools/pc-build/patch_cmake.py installs as already-applied for
     the sources part.

Idempotent: a second run detects every edit as already applied and
changes nothing. --check verifies the applied state without writing
(exit 0 = fully applied, 1 = not / partially applied).

Nothing here compiles anything; see README.md for the build step.
"""
import argparse
import re
import pathlib
import shutil
import sys

# ---------------------------------------------------------------- edits
# (name, relative path in checkout, anchor, replacement)
# Replacement always contains the anchor (insert-style) or is the
# documented substitute (replace-style). Already-applied detection:
# replacement present exactly once. Otherwise the anchor must occur
# exactly once. Anything else is a loud failure naming the edit.

HOOK_INCLUDE = '#include "voxel_ipc/voxel_hooks.h" // cdda-voxel fork hook glue\n'

EDITS = [
    # ---- H1: --frontend / --ipc-path flag (src/main.cpp)
    ("H1 include", "src/main.cpp",
     '#include "main_menu.h"\n',
     '#include "main_menu.h"\n' + HOOK_INCLUDE),
    ("H1 cli_opts fields", "src/main.cpp",
     "    bool disable_ascii_art = false;\n};",
     "    bool disable_ascii_art = false;\n"
     "    bool frontend_ipc = false; // cdda-voxel H1\n"
     "    std::string ipc_path; // cdda-voxel H1\n};"),
    # NOTE: upstream process_args matches the flag string exactly;
    # there is no --flag=value form, so the help text documents the
    # space form the parser actually accepts (adaptation A2).
    ("H1 arg handlers", "src/main.cpp",
     "    const std::vector<arg_handler> first_pass_arguments = {{\n"
     "            {\n"
     '                "--seed",',
     "    const std::vector<arg_handler> first_pass_arguments = {{\n"
     "            {\n"
     '                "--frontend", "<ipc>",\n'
     '                "Run with a frontend over IPC: --frontend ipc --ipc-path <path>",\n'
     "                section_default, 1,\n"
     "                [&result]( int, const char **params ) -> int {\n"
     '                    if( std::string( params[0] ) == "ipc" ) {\n'
     "                        result.frontend_ipc = true;\n"
     '                        voxel_ipc::set_frontend_requested( "" );\n'
     "                    }\n"
     "                    return 1;\n"
     "                }\n"
     "            },\n"
     "            {\n"
     '                "--ipc-path", "<path>",\n'
     '                "Unix socket path for --frontend ipc",\n'
     "                section_default, 1,\n"
     "                [&result]( int, const char **params ) -> int {\n"
     "                    result.ipc_path = params[0];\n"
     "                    voxel_ipc::set_frontend_requested( params[0] );\n"
     "                    return 1;\n"
     "                }\n"
     "            },\n"
     "            {\n"
     '                "--seed",'),
    ("H1 enable", "src/main.cpp",
     "    g = std::make_unique<game>();\n",
     "    g = std::make_unique<game>();\n"
     "\n"
     "    if( cli.frontend_ipc ) { // cdda-voxel H1\n"
     "        voxel_ipc::enable_frontend( cli.ipc_path );\n"
     "    }\n"),

    # ---- H3: send boundary at every do_turn() return (src/do_turn.cpp)
    # 0.I-1: free function bool do_turn(), returns at the two
    # cleanup_at_end() sites and the final return false.
    ("H3 include", "src/do_turn.cpp",
     '#include "do_turn.h"\n',
     '#include "do_turn.h"\n'
     '#include "voxel_ipc/voxel_real_adapter.h" // cdda-voxel H3\n'),
    ("H3 early cleanup return", "src/do_turn.cpp",
     "    if( g->is_game_over() ) {\n"
     "        return turn_handler::cleanup_at_end();\n"
     "    }",
     "    if( g->is_game_over() ) {\n"
     "        voxel_ipc_hook_send_boundary(); // cdda-voxel H3\n"
     "        return turn_handler::cleanup_at_end();\n"
     "    }"),
    ("H3 in-loop cleanup return", "src/do_turn.cpp",
     "                if( g->is_game_over() ) {\n"
     "                    return turn_handler::cleanup_at_end();\n"
     "                }",
     "                if( g->is_game_over() ) {\n"
     "                    voxel_ipc_hook_send_boundary(); // cdda-voxel H3\n"
     "                    return turn_handler::cleanup_at_end();\n"
     "                }"),
    ("H3 final return", "src/do_turn.cpp",
     "#endif\n\n    return false;\n}",
     "#endif\n\n"
     "    voxel_ipc_hook_send_boundary(); // cdda-voxel H3\n"
     "    return false;\n}"),

    # ---- H4: redraw flush + terrain-draw suppression (src/game.cpp)
    ("H4 include", "src/game.cpp",
     '#include "avatar.h"\n',
     '#include "avatar.h"\n'
     '#include "voxel_ipc/voxel_real_adapter.h" // cdda-voxel H4\n'
     + HOOK_INCLUDE),
    ("H4 suppress draw_ter", "src/game.cpp",
     "    werase( w_terrain );\n"
     "    void_blink_curses();\n"
     "    draw_ter();",
     "    werase( w_terrain );\n"
     "    void_blink_curses();\n"
     "    if( !voxel_ipc::frontend_requested() ) { // cdda-voxel H4\n"
     "        draw_ter();\n"
     "    }"),
    ("H4 flush after draw_panels", "src/game.cpp",
     "    draw_panels( true );\n",
     "    draw_panels( true );\n"
     "    voxel_ipc_hook_send_boundary(); // cdda-voxel H4\n"),

    # ---- H5: dirty collection (src/map.cpp; definitions, not the
    # map.h declarations the master-pin doc pointed at -- adaptation A4)
    ("H5 map include", "src/map.cpp",
     '#include "map.h"\n',
     '#include "map.h"\n' + HOOK_INCLUDE),
    ("H5 invalidate_map_cache", "src/map.cpp",
     "void map::invalidate_map_cache( const int zlev )\n{\n",
     "void map::invalidate_map_cache( const int zlev )\n{\n"
     "    voxel_ipc::hook_invalidate_map_cache( zlev ); // cdda-voxel H5\n"),
    ("H5 transparency dirty (z)", "src/map.cpp",
     "void map::set_transparency_cache_dirty( const int zlev )\n{\n",
     "void map::set_transparency_cache_dirty( const int zlev )\n{\n"
     "    voxel_ipc::hook_transparency_dirty( zlev ); // cdda-voxel H5\n"),
    ("H5 transparency dirty (tile)", "src/map.cpp",
     "void map::set_transparency_cache_dirty( const tripoint_bub_ms &p, bool field )\n{\n",
     "void map::set_transparency_cache_dirty( const tripoint_bub_ms &p, bool field )\n{\n"
     "    voxel_ipc::hook_transparency_dirty( p.z() ); // cdda-voxel H5\n"),
    ("H5 seen dirty (tile)", "src/map.cpp",
     "void map::set_seen_cache_dirty( const tripoint_bub_ms &change_location )\n{\n",
     "void map::set_seen_cache_dirty( const tripoint_bub_ms &change_location )\n{\n"
     "    voxel_ipc::hook_seen_dirty( change_location.x(), change_location.y(),\n"
     "                                change_location.z() ); // cdda-voxel H5\n"),
    # Whole-zlevel seen overload exists on 0.I-1 but not in the doc;
    # hooked too, else a z-wide seen change could be missed (A4).
    ("H5 seen dirty (z)", "src/map.cpp",
     "void map::set_seen_cache_dirty( const int zlevel )\n{\n",
     "void map::set_seen_cache_dirty( const int zlevel )\n{\n"
     "    voxel_ipc::hook_seen_dirty_z( zlevel ); // cdda-voxel H5\n"),
    ("H5 map shift", "src/map.cpp",
     "    // actualize after loading all submaps to prevent errors\n"
     "    // with entities at the edges\n"
     "    for( tripoint_rel_sm loaded_grid : loaded_grids ) {\n"
     "        actualize( loaded_grid );\n"
     "    }\n"
     "}\n"
     "\n"
     "void map::vertical_shift( const int newz )",
     "    // actualize after loading all submaps to prevent errors\n"
     "    // with entities at the edges\n"
     "    for( tripoint_rel_sm loaded_grid : loaded_grids ) {\n"
     "        actualize( loaded_grid );\n"
     "    }\n"
     "    voxel_ipc::hook_map_shift(); // cdda-voxel H5: epoch bump + resync\n"
     "}\n"
     "\n"
     "void map::vertical_shift( const int newz )"),
    ("H5 creature_tracker include", "src/creature_tracker.cpp",
     '#include "creature_tracker.h"\n',
     '#include "creature_tracker.h"\n' + HOOK_INCLUDE),
    ("H5 creature add", "src/creature_tracker.cpp",
     "bool creature_tracker::add( const shared_ptr_fast<monster> &critter_ptr )\n{\n",
     "bool creature_tracker::add( const shared_ptr_fast<monster> &critter_ptr )\n{\n"
     "    voxel_ipc::hook_creatures_changed(); // cdda-voxel H5\n"),
    ("H5 creature update_pos", "src/creature_tracker.cpp",
     "bool creature_tracker::update_pos( const monster &critter, const tripoint_abs_ms &old_pos,\n"
     "                                   const tripoint_abs_ms &new_pos )\n{\n",
     "bool creature_tracker::update_pos( const monster &critter, const tripoint_abs_ms &old_pos,\n"
     "                                   const tripoint_abs_ms &new_pos )\n{\n"
     "    voxel_ipc::hook_creatures_changed(); // cdda-voxel H5\n"),
    ("H5 creature remove", "src/creature_tracker.cpp",
     "void creature_tracker::remove( const monster &critter )\n{\n",
     "void creature_tracker::remove( const monster &critter )\n{\n"
     "    voxel_ipc::hook_creatures_changed(); // cdda-voxel H5\n"),
    ("H5 vehicle include", "src/vehicle.cpp",
     '#include "vehicle.h" // IWYU pragma: associated\n',
     '#include "vehicle.h" // IWYU pragma: associated\n' + HOOK_INCLUDE),
    ("H5 vehicle install_part", "src/vehicle.cpp",
     "int vehicle::install_part( map &here, const point_rel_ms &dp, vehicle_part &&vp )\n{\n",
     "int vehicle::install_part( map &here, const point_rel_ms &dp, vehicle_part &&vp )\n{\n"
     "    voxel_ipc::hook_vehicles_changed(); // cdda-voxel H5\n"),
    ("H5 vehicle remove_part", "src/vehicle.cpp",
     "bool vehicle::remove_part( vehicle_part &vp, RemovePartHandler &handler )\n{\n",
     "bool vehicle::remove_part( vehicle_part &vp, RemovePartHandler &handler )\n{\n"
     "    voxel_ipc::hook_vehicles_changed(); // cdda-voxel H5\n"),

    # ---- H6: input injection (src/input_context.cpp)
    # 0.I-1 get_raw_input() only returns next_action; the platform
    # queue is drained in handle_input(). Inject there (adaptation A5):
    # frontend queue first, platform queue otherwise -- the doc's
    # stated semantics at the site that exists on this base.
    ("H6 include", "src/input_context.cpp",
     '#include "input_context.h"\n',
     '#include "input_context.h"\n'
     '#include "voxel_ipc/voxel_input.h" // cdda-voxel H6\n'),
    ("H6 inject in handle_input", "src/input_context.cpp",
     "        next_action = inp_mngr.get_input_event( preferred_keyboard_mode );",
     "        next_action = voxel_ipc::get_input_event_or_platform( inp_mngr, preferred_keyboard_mode, timeout ); // cdda-voxel H6"),

    # ---- H7: trap registry accessor (src/trap.cpp + src/trap.h)
    ("H7 accessor definition", "src/trap.cpp",
     'generic_factory<trap> trap_factory( "trap" );\n\n} // namespace\n',
     'generic_factory<trap> trap_factory( "trap" );\n\n} // namespace\n\n'
     "// cdda-voxel H7: trap defs enumeration for the voxel exporter\n"
     "// (upstream exposes no public get_all() for traps).\n"
     "const std::vector<trap> &get_all_traps_for_voxel()\n"
     "{\n"
     "    return trap_factory.get_all();\n"
     "}\n"),
    ("H7 accessor declaration", "src/trap.h",
     "extern trap_id tr_null;\n",
     "extern trap_id tr_null;\n\n"
     "// cdda-voxel H7: see trap.cpp.\n"
     "const std::vector<trap> &get_all_traps_for_voxel();\n"),

    # ---- H8: connect-group name mirror (src/mapdata.cpp)
    ("H8 include", "src/mapdata.cpp",
     '#include "mapdata.h"\n',
     '#include "mapdata.h"\n'
     '#include "voxel_ipc/voxel_refs.h" // cdda-voxel H8\n'),
    ("H8 record name", "src/mapdata.cpp",
     "    ter_connects_map[ result.id.str() ] = result;",
     "    voxel_ipc::record_connect_group_name( static_cast<int>( result.index ),\n"
     "                                          result.id.str() ); // cdda-voxel H8\n"
     "    ter_connects_map[ result.id.str() ] = result;"),

    # ---- H9: UI publish at redraw tail (src/ui_manager.cpp)
    # F0 fork Modern-UI publish (plan 2026-12-29 §2.3): the tail of
    # ui_adaptor::redraw_invalidated(), after imclient->end_frame(),
    # is the one point every adaptor redraw passes through (menus,
    # chargen tabs, text/number popups that call redraw_invalidated
    # directly). At that point curses cells are staged into newscr
    # and the ImGui frame has ended into its ncurses windows, so
    # the composited grid capture reads the finished frame.
    # ui_stack is file-static in this TU, so the hook receives its
    # depth (menu_active heuristic input). No-op unless UI publish
    # is enabled (toggle default OFF).
    ("H9 include", "src/ui_manager.cpp",
     '#include "ui_manager.h"\n',
     '#include "ui_manager.h"\n' + HOOK_INCLUDE),
    ("H9 redraw tail", "src/ui_manager.cpp",
     "    imclient->end_frame();\n"
     "    imgui_frame_started = false;\n",
     "    imclient->end_frame();\n"
     "    imgui_frame_started = false;\n"
     "    voxel_ipc::hook_ui_redraw( static_cast<int>( ui_stack.size() ) ); // cdda-voxel H9\n"),

    # ---- H10: main-menu snapshot (src/main_menu.h + src/main_menu.cpp)
    # F1 fork Modern-UI publish (plan 2026-12-29 §5 F1, hook budget
    # 0 -- justified overrun): sel1/sel2/sel_line and the item
    # vectors are private members of a main_menu object local to
    # main.cpp; upstream exposes no accessor, so the builder state
    # is unreachable without a hook. Two anchored edits: a public
    # member declaration (definition in our TU,
    # voxel_ui_main_menu_game.cpp, which is what grants legitimate
    # private access) and one call at print_menu entry. The member
    # early-outs unless --frontend ipc was requested; with publish
    # toggled off it only registers an internal snapshot (no wire
    # traffic), so idle-connect/toggle-on seats Modern with no
    # keypress redraw.
    ("H10 declaration", "src/main_menu.h",
     "        bool opening_screen();\n",
     "        bool opening_screen();\n"
     "        // cdda-voxel H10: register the Modern main-menu snapshot\n"
     "        // (defined in voxel_ipc/voxel_ui_main_menu_game.cpp).\n"
     "        void voxel_publish_snapshot( int sel_line ) const;\n"),
    ("H10 print_menu call", "src/main_menu.cpp",
     "                            int sel_line )\n"
     "{\n"
     "    main_menu_button_map.clear();\n",
     "                            int sel_line )\n"
     "{\n"
     "    voxel_publish_snapshot( sel_line ); // cdda-voxel H10\n"
     "    main_menu_button_map.clear();\n"),


    # ---- H11: world surfaces snapshot (src/worldfactory.h/.cpp)
    # F2 fork Modern-UI publish (plan 2026-12-29 §5 F2). The plan
    # assumed pick_world was uilist-shaped; on 0.I-1 both
    # pick_world and show_worldgen_basic are bespoke curses
    # loops with state in function locals and no accessor, so
    # -- as with H10 -- member declarations defined in our TU
    # (voxel_ui_world_game.cpp) plus one call at the end of
    # each on_redraw lambda (registration lands before the H9
    # redraw tail publishes). Members early-out unless
    # --frontend ipc was requested.
    ("H11 declarations", "src/worldfactory.h",
     "        int show_worldgen_basic( WORLD *world );\n",
     "        int show_worldgen_basic( WORLD *world );\n"
     "        // cdda-voxel H11: register the Modern pick-world /\n"
     "        // worldgen snapshots (defined in\n"
     "        // voxel_ipc/voxel_ui_world_game.cpp).\n"
     "        void voxel_publish_pick_world( int sel, int selpage,\n"
     "                                       const std::vector<std::string> &world_names,\n"
     "                                       int page_size ) const;\n"
     "        void voxel_publish_worldgen_basic( const WORLD *world, int sel_opt,\n"
     "                                           const std::string &worldname,\n"
     "                                           const std::vector<option_slider_id> &wg_sliders,\n"
     "                                           const std::vector<int> &wg_slevels,\n"
     "                                           bool custom_opts, bool noname ) const;\n"),
    ("H11 pick_world redraw call", "src/worldfactory.cpp",
     "        wnoutrefresh( w_worlds );\n"
     "    } );\n",
     "        wnoutrefresh( w_worlds );\n"
     "        voxel_publish_pick_world( sel, static_cast<int>( selpage ),\n"
     "                                  world_names, iContentHeight ); // cdda-voxel H11\n"
     "    } );\n"),
    ("H11 worldgen redraw call", "src/worldfactory.cpp",
     "        wnoutrefresh( w_confirmation );\n"
     "    } );\n",
     "        wnoutrefresh( w_confirmation );\n"
     "        voxel_publish_worldgen_basic( world, sel_opt, worldname, wg_sliders,\n"
     "                                      wg_slevels, custom_opts, noname ); // cdda-voxel H11\n"
     "    } );\n"),

    # ---- H12: query_popup snapshot (src/popup.h/.cpp)
    # F2 generic prompt publish (plan H10, renumbered: F1 took
    # H10 for the main menu and H11 above is the world
    # surfaces). query_yn/query_ynq/popup all funnel through
    # query_popup::query_once, so one member declaration +
    # one call in its loop publishes every generic prompt.
    # The impl keyboard cursor rides along (query_popup_impl
    # is popup.cpp-local; `cur` goes stale after Left/Right).
    ("H12 declaration", "src/popup.h",
     "        result query();\n",
     "        result query();\n"
     "        // cdda-voxel H12: register the Modern prompt snapshot\n"
     "        // (defined in voxel_ipc/voxel_ui_prompt_game.cpp).\n"
     "        void voxel_publish_snapshot( int keyboard_cursor ) const;\n"),
    ("H12 query_once call", "src/popup.cpp",
     "    do {\n"
     "        ui_manager::redraw();\n"
     "        res.action = ctxt.handle_input( 50 );\n",
     "    do {\n"
     "        voxel_publish_snapshot( impl->keyboard_selected_option ); // cdda-voxel H12\n"
     "        ui_manager::redraw();\n"
     "        res.action = ctxt.handle_input( 50 );\n"),

    # ---- H13: string/number popup snapshots
    # F2 text-entry publish (plan H11, renumbered as H12
    # above). Both string impls plus the number popup:
    # curses string_input_popup (query_int rides it with
    # only_digits), imgui string_input_popup_imgui, and
    # number_input_popup<T> share the input_popup base
    # member. One call in each query loop, before redraw, so
    # the buffer republishes per keystroke at the H9 tail.
    ("H13 string declaration", "src/string_input_popup.h",
     "        const std::string &query_string( bool loop = true, bool draw_only = false );\n",
     "        const std::string &query_string( bool loop = true, bool draw_only = false );\n"
     "        // cdda-voxel H13: register the Modern text-input snapshot\n"
     "        // (defined in voxel_ipc/voxel_ui_prompt_game.cpp).\n"
     "        void voxel_publish_snapshot( const std::string &buffer, bool modal ) const;\n"),
    ("H13 string query call", "src/string_input_popup.cpp",
     "        if( ui ) {\n"
     "            ui_manager::redraw();\n",
     "        voxel_publish_snapshot( ret.str(), ui != nullptr ); // cdda-voxel H13\n"
     "        if( ui ) {\n"
     "            ui_manager::redraw();\n"),
    ("H13 imgui declaration", "src/input_popup.h",
     "        bool cancelled() const;\n",
     "        bool cancelled() const;\n"
     "        // cdda-voxel H13: register the Modern text-input snapshot\n"
     "        // (defined in voxel_ipc/voxel_ui_prompt_game.cpp).\n"
     "        void voxel_publish_snapshot( const std::string &text, bool numeric ) const;\n"),
    ("H13 imgui string query call", "src/input_popup.cpp",
     "    while( true ) {\n"
     "        ui_manager::redraw_invalidated();\n"
     "\n"
     "        std::string action = ctxt.handle_input();\n"
     "        if( handle_custom_callbacks( action ) ) {\n"
     "            continue;\n"
     "        }\n"
     "\n"
     "        if( action == \"TEXT.CONFIRM\" ) {\n"
     "            add_to_history( text );\n",
     "    while( true ) {\n"
     "        voxel_publish_snapshot( text, false ); // cdda-voxel H13\n"
     "        ui_manager::redraw_invalidated();\n"
     "\n"
     "        std::string action = ctxt.handle_input();\n"
     "        if( handle_custom_callbacks( action ) ) {\n"
     "            continue;\n"
     "        }\n"
     "\n"
     "        if( action == \"TEXT.CONFIRM\" ) {\n"
     "            add_to_history( text );\n"),
    ("H13 number query call", "src/input_popup.cpp",
     "    while( true ) {\n"
     "        ui_manager::redraw_invalidated();\n"
     "        std::string action = ctxt.handle_input();\n",
     "    while( true ) {\n"
     "        voxel_publish_snapshot( std::to_string( value ), true ); // cdda-voxel H13\n"
     "        ui_manager::redraw_invalidated();\n"
     "        std::string action = ctxt.handle_input();\n"),

    # ---- H14: chargen snapshots + point-pool accessor
    # F3 fork Modern-UI publish (plan §5 F3, plan H12
    # renumbered: F1/F2 took H10-H13). Chargen state is
    # set_* function locals over the live avatar/scenario;
    # point pools are file-static free functions. Edits:
    # avatar member + pool-accessor declarations (avatar.h),
    # accessor definitions over the file-statics plus one
    # snapshot call at the head of each tab's on_redraw
    # lambda (newcharacter.cpp; registration lands before
    # the H9 redraw tail publishes), and the scoped
    # sub-picker snapshot (uilist.h/.cpp query loop; the
    # definition registers only while a chargen surface is
    # registered -- F4 owns generic uilist). Members
    # early-out unless --frontend ipc was requested.
    ("H14 declarations", "src/avatar.h",
     "        bool create( character_type type, const std::string &tempname = \"\" );\n",
     "        bool create( character_type type, const std::string &tempname = \"\" );\n"
     "        // cdda-voxel H14: register the Modern chargen snapshot\n"
     "        // (defined in voxel_ipc/voxel_ui_chargen_game.cpp;\n"
     "        // argument shapes documented there).\n"
     "        void voxel_publish_chargen( int tab, pool_type pool, int cursor,\n"
     "                                    const std::vector<std::string> &ids,\n"
     "                                    const std::vector<int> &ints,\n"
     "                                    const std::vector<std::string> &texts,\n"
     "                                    const std::string &filter );\n"),
    ("H14 pool accessor declarations", "src/avatar.h",
     "class avatar : public Character\n{\n",
     "// cdda-voxel H14: point-pool accessor over the\n"
     "// file-static pool functions in newcharacter.cpp\n"
     "// (defined there; fork code never recomputes pools).\n"
     "void voxel_chargen_pool_facts( const avatar &u, pool_type pool,\n"
     "                               std::string &points_line,\n"
     "                               int &pure_stat, int &pure_trait,\n"
     "                               int &pure_skill, int &left_stat,\n"
     "                               int &left_trait, int &left_skill,\n"
     "                               int &total_left, bool &unspent,\n"
     "                               std::string &overspend );\n"
     "int voxel_chargen_skill_cost( const avatar &u,\n"
     "                              const skill_id &skill );\n"
     "\n"
     "class avatar : public Character\n{\n"),
    ("H14 pool accessor definitions", "src/newcharacter.cpp",
     "static void set_points( tab_manager &tabs, avatar &u, pool_type & );\n",
     "// cdda-voxel H14: point-pool accessor (declared in\n"
     "// avatar.h). Wraps the file-static pool functions\n"
     "// above so the fork chargen builder reads real pool\n"
     "// arithmetic instead of recomputing it. Overspend\n"
     "// text mirrors set_description's NEXT_TAB validation\n"
     "// order and strings.\n"
     "void voxel_chargen_pool_facts( const avatar &u, pool_type pool,\n"
     "                               std::string &points_line,\n"
     "                               int &pure_stat, int &pure_trait,\n"
     "                               int &pure_skill, int &left_stat,\n"
     "                               int &left_trait, int &left_skill,\n"
     "                               int &total_left, bool &unspent,\n"
     "                               std::string &overspend )\n"
     "{\n"
     "    points_line = pools_to_string( u, pool );\n"
     "    multi_pool p( u );\n"
     "    pure_stat = p.pure_stat_points;\n"
     "    pure_trait = p.pure_trait_points;\n"
     "    pure_skill = p.pure_skill_points;\n"
     "    left_stat = p.stat_points_left;\n"
     "    left_trait = p.trait_points_left;\n"
     "    left_skill = p.skill_points_left;\n"
     "    total_left = point_pool_total() - points_used_total( u );\n"
     "    unspent = has_unspent_points( u ) != 0;\n"
     "    overspend.clear();\n"
     "    if( pool == pool_type::ONE_POOL && total_left < 0 ) {\n"
     "        overspend = _( \"Too many points allocated, change some features and try again.\" );\n"
     "    } else if( pool == pool_type::MULTI_POOL ) {\n"
     "        if( p.skill_points_left < 0 ) {\n"
     "            overspend = _( \"Too many points allocated, change some features and try again.\" );\n"
     "        } else if( p.trait_points_left < 0 ) {\n"
     "            overspend = _( \"Too many trait points allocated, change some traits or lower some stats and try again.\" );\n"
     "        } else if( p.stat_points_left < 0 ) {\n"
     "            overspend = _( \"Too many stat points allocated, lower some stats and try again.\" );\n"
     "        }\n"
     "    }\n"
     "}\n"
     "\n"
     "int voxel_chargen_skill_cost( const avatar &u,\n"
     "                              const skill_id &skill )\n"
     "{\n"
     "    return skill_increment_cost( u, skill );\n"
     "}\n"
     "\n"
     "static void set_points( tab_manager &tabs, avatar &u, pool_type & );\n"),
    ("H14 points snapshot call", "src/newcharacter.cpp",
     "        werase( w );\n"
     "        tabs.draw( w );\n"
     "\n"
     "        std::string title = std::get<1>( opts[highlighted] );\n",
     "        werase( w );\n"
     "        tabs.draw( w );\n"
     "        { // cdda-voxel H14\n"
     "            std::vector<std::string> voxel_ids, voxel_texts;\n"
     "            std::vector<int> voxel_ints;\n"
     "            for( const auto &voxel_opt : opts ) {\n"
     "                voxel_ids.push_back( std::get<1>( voxel_opt ) );\n"
     "                voxel_texts.push_back( std::get<2>( voxel_opt ) );\n"
     "                voxel_ints.push_back( static_cast<int>( std::get<0>( voxel_opt ) ) );\n"
     "            }\n"
     "            u.voxel_publish_chargen( 0, pool, highlighted, voxel_ids,\n"
     "                                     voxel_ints, voxel_texts, \"\" );\n"
     "        }\n"
     "\n"
     "        std::string title = std::get<1>( opts[highlighted] );\n"),
    ("H14 scenario snapshot call", "src/newcharacter.cpp",
     "        draw_filter_and_sorting_indicators( w, ctxt, filterstring, scenario_sorter );\n",
     "        { // cdda-voxel H14\n"
     "            std::vector<std::string> voxel_ids;\n"
     "            for( const scenario *voxel_scen : sorted_scens ) {\n"
     "                voxel_ids.push_back( voxel_scen->ident().str() );\n"
     "            }\n"
     "            u.voxel_publish_chargen( 1, pool, cur_id, voxel_ids, {}, {},\n"
     "                                     filterstring );\n"
     "        }\n"
     "        draw_filter_and_sorting_indicators( w, ctxt, filterstring, scenario_sorter );\n"),
    ("H14 profession snapshot call", "src/newcharacter.cpp",
     "        const bool cur_id_is_valid = cur_id >= 0 && static_cast<size_t>( cur_id ) < sorted_profs.size();\n",
     "        { // cdda-voxel H14\n"
     "            std::vector<std::string> voxel_ids;\n"
     "            for( const auto &voxel_prof : sorted_profs ) {\n"
     "                voxel_ids.push_back( voxel_prof.str() );\n"
     "            }\n"
     "            u.voxel_publish_chargen( 2, pool, cur_id, voxel_ids, {}, {},\n"
     "                                     filterstring );\n"
     "        }\n"
     "        const bool cur_id_is_valid = cur_id >= 0 && static_cast<size_t>( cur_id ) < sorted_profs.size();\n"),
    ("H14 background snapshot call", "src/newcharacter.cpp",
     "        const bool cur_id_is_valid = cur_id >= 0 && static_cast<size_t>( cur_id ) < sorted_hobbies.size();\n",
     "        { // cdda-voxel H14\n"
     "            std::vector<std::string> voxel_ids;\n"
     "            for( const auto &voxel_hobby : sorted_hobbies ) {\n"
     "                voxel_ids.push_back( voxel_hobby.str() );\n"
     "            }\n"
     "            u.voxel_publish_chargen( 3, pool, cur_id, voxel_ids, {}, {},\n"
     "                                     filterstring );\n"
     "        }\n"
     "        const bool cur_id_is_valid = cur_id >= 0 && static_cast<size_t>( cur_id ) < sorted_hobbies.size();\n"),
    ("H14 stats snapshot call", "src/newcharacter.cpp",
     "        const std::string help_text = assemble_stat_help( ctxt );\n",
     "        u.voxel_publish_chargen( 4, pool, sel, {}, {}, {}, \"\" ); // cdda-voxel H14\n"
     "        const std::string help_text = assemble_stat_help( ctxt );\n"),
    ("H14 traits snapshot call", "src/newcharacter.cpp",
     "        draw_filter_and_sorting_indicators( w, ctxt, filterstring, traits_sorter );\n",
     "        { // cdda-voxel H14\n"
     "            std::vector<std::string> voxel_ids;\n"
     "            for( int voxel_page = 0; voxel_page < 3; ++voxel_page ) {\n"
     "                for( const trait_id *voxel_trait : sorted_traits[voxel_page] ) {\n"
     "                    voxel_ids.push_back( voxel_trait->str() );\n"
     "                }\n"
     "            }\n"
     "            const int voxel_offset = iCurWorkingPage == 0 ? 0\n"
     "                                     : iCurWorkingPage == 1\n"
     "                                     ? static_cast<int>( sorted_traits[0].size() )\n"
     "                                     : static_cast<int>( sorted_traits[0].size() +\n"
     "                                             sorted_traits[1].size() );\n"
     "            u.voxel_publish_chargen( 5, pool,\n"
     "                                     voxel_offset + iCurrentLine[iCurWorkingPage],\n"
     "                                     voxel_ids,\n"
     "                                     { iCurWorkingPage,\n"
     "                                       static_cast<int>( sorted_traits[0].size() ),\n"
     "                                       static_cast<int>( sorted_traits[1].size() ),\n"
     "                                       static_cast<int>( sorted_traits[2].size() ),\n"
     "                                       iCurrentLine[0], iCurrentLine[1],\n"
     "                                       iCurrentLine[2] },\n"
     "                                     {}, filterstring );\n"
     "        }\n"
     "        draw_filter_and_sorting_indicators( w, ctxt, filterstring, traits_sorter );\n"),
    ("H14 skills snapshot call", "src/newcharacter.cpp",
     "        std::string cur_skill_text;\n"
     "        const std::string help_text = assemble_skill_help( ctxt );\n",
     "        { // cdda-voxel H14\n"
     "            std::vector<std::string> voxel_ids;\n"
     "            for( const HeaderSkill &voxel_entry : skill_list ) {\n"
     "                voxel_ids.push_back( voxel_entry.is_header ? \"\"\n"
     "                                     : voxel_entry.skill->ident().str() );\n"
     "            }\n"
     "            u.voxel_publish_chargen( 6, pool, cur_pos, voxel_ids, {}, {},\n"
     "                                     \"\" );\n"
     "        }\n"
     "        std::string cur_skill_text;\n"
     "        const std::string help_text = assemble_skill_help( ctxt );\n"),
    ("H14 description snapshot call", "src/newcharacter.cpp",
     "        char_creation::draw_name( ui, w_name, you, current_selector == char_creation::NAME,\n",
     "        you.voxel_publish_chargen( 7, pool,\n"
     "                                   static_cast<int>( current_selector ), {},\n"
     "                                   { allow_reroll ? 1 : 0 },\n"
     "                                   { outfit ? _( \"Male\" ) : _( \"Female\" ) },\n"
     "                                   \"\" ); // cdda-voxel H14\n"
     "        char_creation::draw_name( ui, w_name, you, current_selector == char_creation::NAME,\n"),
    ("H14 picker declaration", "src/uilist.h",
     "        void set_selected( int index );\n"
     "};\n",
     "        void set_selected( int index );\n"
     "        // cdda-voxel H14: register the Modern chargen\n"
     "        // sub-picker snapshot (defined in\n"
     "        // voxel_ipc/voxel_ui_chargen_game.cpp; registers\n"
     "        // only while a chargen surface is registered).\n"
     "        void voxel_publish_snapshot() const;\n"
     "};\n"),
    ("H14 picker query call", "src/uilist.cpp",
     "    do {\n"
     "        ui_manager::redraw();\n"
     "\n"
     "        ret_act = ctxt.handle_input( timeout );\n",
     "    do {\n"
     "        voxel_publish_snapshot(); // cdda-voxel H14\n"
     "        ui_manager::redraw();\n"
     "\n"
     "        ret_act = ctxt.handle_input( timeout );\n"),

    # ---- B1: def factories public (src/mapdata.h + src/mapdata.cpp)
    ("B1 mapdata.h externs", "src/mapdata.h",
     "struct ter_t;\n",
     "struct ter_t;\n"
     "\n"
     "// cdda-voxel B1: master API restored on the 0.I-1 base\n"
     "// (fork/hooks/backport_patches.md).\n"
     "template <typename T> class generic_factory;\n"
     "\n"
     "namespace mapdata\n"
     "{\n"
     "\n"
     "extern generic_factory<ter_t> terrain_data;\n"
     "extern generic_factory<furn_t> furniture_data;\n"
     "\n"
     "} // namespace mapdata\n"),
    ("B1 mapdata.cpp namespace", "src/mapdata.cpp",
     "namespace\n"
     "{\n"
     "\n"
     'generic_factory<ter_t> terrain_data( "terrain" );\n'
     'generic_factory<furn_t> furniture_data( "furniture" );\n'
     "\n"
     "} // namespace\n",
     "// cdda-voxel B1: master form (was an anonymous namespace).\n"
     "namespace mapdata\n"
     "{\n"
     "\n"
     'generic_factory<ter_t> terrain_data( "terrain" );\n'
     'generic_factory<furn_t> furniture_data( "furniture" );\n'
     "\n"
     "} // namespace mapdata\n"
     "\n"
     "using namespace mapdata;\n"),

    # ---- B2: map::is_roofed (src/map.h + src/map.cpp), verbatim master
    ("B2 map.h declaration", "src/map.h",
     "        bool is_outside( const tripoint_bub_ms &p ) const;\n",
     "        bool is_outside( const tripoint_bub_ms &p ) const;\n"
     "        // cdda-voxel B2: master API restored on the 0.I-1 base.\n"
     "        // Returns true if precipitation cannot reach this tile. Walks upward\n"
     "        // through z-levels looking for any blocking surface: solid floor,\n"
     "        // TRANSPARENT_FLOOR (glass/ramps/grates), NO_FLOOR_WATER, SUN_ROOF_ABOVE\n"
     "        // furniture, or vehicle with ROOF/OPAQUE. Uses floor_cache when valid,\n"
     "        // falls back to direct terrain/furniture/vehicle checks otherwise.\n"
     "        bool is_roofed( const tripoint_bub_ms &p ) const;\n"),
    ("B2 map.h omt wrapper", "src/map.h",
     "        bool is_outside( const tripoint_omt_ms &p ) const {\n"
     "            return map::is_outside( rebase_bub( p ) );\n"
     "        }\n",
     "        bool is_outside( const tripoint_omt_ms &p ) const {\n"
     "            return map::is_outside( rebase_bub( p ) );\n"
     "        }\n"
     "        bool is_roofed( const tripoint_omt_ms &p ) const { // cdda-voxel B2\n"
     "            return map::is_roofed( rebase_bub( p ) );\n"
     "        }\n"),
    ("B2 map.cpp definition", "src/map.cpp",
     "bool map::is_outside( const tripoint_bub_ms &p ) const\n"
     "{\n"
     "    if( !inbounds( p ) ) {\n"
     "        return true;\n"
     "    }\n"
     "\n"
     "    const auto &outside_cache = get_cache_ref( p.z() ).outside_cache;\n"
     "    return outside_cache[p.x()][p.y()];\n"
     "}\n",
     "bool map::is_outside( const tripoint_bub_ms &p ) const\n"
     "{\n"
     "    if( !inbounds( p ) ) {\n"
     "        return true;\n"
     "    }\n"
     "\n"
     "    const auto &outside_cache = get_cache_ref( p.z() ).outside_cache;\n"
     "    return outside_cache[p.x()][p.y()];\n"
     "}\n"
     "\n"
     "// cdda-voxel B2: verbatim from master (fork/hooks/backport_patches.md).\n"
     "bool map::is_roofed( const tripoint_bub_ms &p ) const\n"
     "{\n"
     "    if( !inbounds( p ) ) {\n"
     "        return false;\n"
     "    }\n"
     "\n"
     "    // Walk upward through z-levels looking for any surface that blocks\n"
     "    // precipitation. The first blocking surface found means this tile is roofed.\n"
     "    for( int z = p.z() + 1; z <= OVERMAP_HEIGHT; ++z ) {\n"
     "        const tripoint_bub_ms check_pos( p.x(), p.y(), z );\n"
     "        const level_cache *cache = get_cache_lazy( z );\n"
     "\n"
     "        // Fast path: use floor_cache when it exists and is clean\n"
     "        if( cache && !cache->floor_cache_dirty ) {\n"
     "            if( cache->floor_cache[p.x()][p.y()] ) {\n"
     "                return true;\n"
     "            }\n"
     "            // Transparent floors (glass, ramps, grates) are marked as \"no floor\"\n"
     "            // in floor_cache but are physical surfaces that block precipitation\n"
     "            if( has_flag_ter( ter_furn_flag::TFLAG_TRANSPARENT_FLOOR, check_pos ) ) {\n"
     "                return true;\n"
     "            }\n"
     "            // Water surfaces absorb precipitation before it reaches tiles below\n"
     "            if( has_flag_ter( ter_furn_flag::TFLAG_NO_FLOOR_WATER, check_pos ) ) {\n"
     "                return true;\n"
     "            }\n"
     "            continue;\n"
     "        }\n"
     "\n"
     "        // Fallback: direct terrain/furniture/vehicle checks when cache is\n"
     "        // missing or dirty. Mirrors build_floor_cache semantics.\n"
     "\n"
     "        // TRANSPARENT_FLOOR checked first: blocks precipitation even when\n"
     "        // combined with vertical-transition flags like GOES_DOWN\n"
     "        if( has_flag_ter( ter_furn_flag::TFLAG_TRANSPARENT_FLOOR, check_pos ) ) {\n"
     "            return true;\n"
     "        }\n"
     "\n"
     "        const bool no_floor = has_flag_ter( ter_furn_flag::TFLAG_NO_FLOOR, check_pos );\n"
     "        const bool goes_down = has_flag_ter( ter_furn_flag::TFLAG_GOES_DOWN, check_pos );\n"
     "\n"
     "        if( !no_floor && !goes_down ) {\n"
     "            return true;\n"
     "        }\n"
     "\n"
     "        if( has_flag_ter( ter_furn_flag::TFLAG_NO_FLOOR_WATER, check_pos ) ) {\n"
     "            return true;\n"
     "        }\n"
     "\n"
     "        // SUN_ROOF_ABOVE on furniture at z-1 overrides no-floor at z\n"
     "        // (matching build_floor_cache which checks below_submap furniture)\n"
     "        const tripoint_bub_ms below_pos( p.x(), p.y(), z - 1 );\n"
     "        if( inbounds( below_pos ) &&\n"
     "            has_flag_furn( ter_furn_flag::TFLAG_SUN_ROOF_ABOVE, below_pos ) ) {\n"
     "            return true;\n"
     "        }\n"
     "\n"
     "        // Check for vehicle roof/opaque parts at this level\n"
     "        const optional_vpart_position vp = veh_at( check_pos );\n"
     "        if( vp ) {\n"
     "            if( vp->part_with_feature( VPFLAG_ROOF, false ) ||\n"
     "                vp->part_with_feature( VPFLAG_OPAQUE, false ) ) {\n"
     "                return true;\n"
     "            }\n"
     "        }\n"
     "    }\n"
     "\n"
     "    return false;\n"
     "}\n"),

    # ---- B3: moonlight (calendar.h/.cpp, weather.h/.cpp)
    ("B3 calendar.h declaration", "src/calendar.h",
     "float sun_light_at( const time_point &p );\n",
     "float sun_light_at( const time_point &p );\n"
     "float moon_light_at( const time_point &p ); // cdda-voxel B3\n"),
    ("B3 calendar.cpp un-static", "src/calendar.cpp",
     "static float moon_light_at( const time_point &p )",
     "float moon_light_at( const time_point &p ) // cdda-voxel B3: was static"),
    ("B3 weather.h declaration", "src/weather.h",
     "float incident_sunlight( const weather_type_id &wtype,\n"
     "                         const time_point &t = calendar::turn );\n",
     "float incident_sunlight( const weather_type_id &wtype,\n"
     "                         const time_point &t = calendar::turn );\n"
     "// cdda-voxel B3: master API restored on the 0.I-1 base.\n"
     "// Apply weather and time of day to the moonlight.\n"
     "float incident_moonlight( const weather_type_id &wtype,\n"
     "                          const time_point &t = calendar::turn );\n"),
    ("B3 weather.cpp definition", "src/weather.cpp",
     "float incident_sunlight( const weather_type_id &wtype, const time_point &t )\n"
     "{\n"
     "    return std::max<float>( 0.0f, sun_light_at( t ) * wtype->light_multiplier + wtype->light_modifier );\n"
     "}\n",
     "float incident_sunlight( const weather_type_id &wtype, const time_point &t )\n"
     "{\n"
     "    return std::max<float>( 0.0f, sun_light_at( t ) * wtype->light_multiplier + wtype->light_modifier );\n"
     "}\n"
     "\n"
     "// cdda-voxel B3: verbatim from master.\n"
     "float incident_moonlight( const weather_type_id &wtype, const time_point &t )\n"
     "{\n"
     "    return std::max<float>( 0.0f, moon_light_at( t ) * wtype->light_multiplier +\n"
     "                            wtype->light_modifier );\n"
     "}\n"),

    # ---- B4: weather tints (lightmap.h, weather_type.h/.cpp)
    ("B4 lightmap.h light_color_rgb", "src/lightmap.h",
     "enum class lit_level : int {",
     "// cdda-voxel B4: master type restored on the 0.I-1 base\n"
     "// (fork/hooks/backport_patches.md; from_hsv definition is not\n"
     "// backported -- nothing on this base calls it).\n"
     "// Per-tile accumulated light color energy (float RGB).\n"
     "// Stored as raw energy, not display-ready; the renderer converts to uint8.\n"
     "struct light_color_rgb {\n"
     "    light_color_rgb() = default;\n"
     "    light_color_rgb( float red, float green, float blue )\n"
     "        : r( red ), g( green ), b( blue ) {};\n"
     "    float r;\n"
     "    float g;\n"
     "    float b;\n"
     "    bool is_colored() const {\n"
     "        return r > 0.0f || g > 0.0f || b > 0.0f;\n"
     "    }\n"
     "    light_color_rgb &operator+=( const light_color_rgb &rhs ) {\n"
     "        r += rhs.r;\n"
     "        g += rhs.g;\n"
     "        b += rhs.b;\n"
     "        return *this;\n"
     "    }\n"
     "    bool operator==( const light_color_rgb &rhs ) const {\n"
     "        return r == rhs.r && g == rhs.g && b == rhs.b;\n"
     "    }\n"
     "    bool operator!=( const light_color_rgb &rhs ) const {\n"
     "        return !( *this == rhs );\n"
     "    }\n"
     "    light_color_rgb operator*( float scale ) const {\n"
     "        return { r * scale, g * scale, b * scale };\n"
     "    }\n"
     "\n"
     "    // Create from HSV. h in [0,360), s and v in [0,1].\n"
     "    static light_color_rgb from_hsv( float h, float s, float v );\n"
     "};\n"
     "\n"
     "enum class lit_level : int {"),
    ("B4 weather_type.h include", "src/weather_type.h",
     '#include "color.h"\n',
     '#include "color.h"\n'
     '#include "lightmap.h" // cdda-voxel B4\n'),
    ("B4 weather_type.h fields", "src/weather_type.h",
     "        std::optional<std::string> debug_leave_eoc;\n",
     "        std::optional<std::string> debug_leave_eoc;\n"
     "        // cdda-voxel B4: master fields restored on the 0.I-1 base.\n"
     "        // light color tint applied when weather is active.\n"
     "        // defaults to no color.\n"
     "        light_color_rgb tint_color{};\n"
     "        float tint_strength = 0.0f;\n"),
    ("B4 weather_type.cpp load", "src/weather_type.cpp",
     '    optional( jo, was_loaded, "sun_multiplier", sun_multiplier, 1.f );\n',
     '    optional( jo, was_loaded, "sun_multiplier", sun_multiplier, 1.f );\n'
     "    // cdda-voxel B4: verbatim from master.\n"
     '    if( jo.has_array( "tint_color" ) ) {\n'
     '        JsonArray jarr = jo.get_array( "tint_color" );\n'
     "        tint_color.r = jarr.get_int( 0 ) / 255.0f;\n"
     "        tint_color.g = jarr.get_int( 1 ) / 255.0f;\n"
     "        tint_color.b = jarr.get_int( 2 ) / 255.0f;\n"
     "    }\n"
     '    optional( jo, was_loaded, "tint_strength", tint_strength, 0.0f );\n'),
]

# ---- CMake (src/CMakeLists.txt), handled specially: two blocks.
CMAKE_PATH = "src/CMakeLists.txt"
CMAKE_ANCHOR = "file(GLOB CATACLYSM_DDA_SOURCES ${CMAKE_CURRENT_SOURCE_DIR}/*.cpp)\n"
CMAKE_SOURCES_MARKER = "# cdda-voxel: voxel_ipc module (tools/fork-apply)"
# tools/pc-build/patch_cmake.py installs an equivalent sources block;
# treat its marker as already-applied for that part.
CMAKE_PC_MARKER = "# cdda-voxel: voxel_ipc module (tools/pc-build)"
CMAKE_SOURCES_BLOCK = CMAKE_ANCHOR + """
# cdda-voxel: voxel_ipc module (tools/fork-apply) -- the glob above is
# non-recursive, so src/voxel_ipc/*.cpp must be appended explicitly.
# The include dir is per-source so game TUs never see the flatbuffers
# 24.3.25 headers staged under src/voxel_ipc/flatbuffers (upstream
# vendors 1.12.0 for its own TUs; the generated IPC header asserts
# 24.3.25).
file(GLOB VOXEL_IPC_SOURCES ${CMAKE_CURRENT_SOURCE_DIR}/voxel_ipc/*.cpp)
list(APPEND CATACLYSM_DDA_SOURCES ${VOXEL_IPC_SOURCES})
foreach(_voxel_src IN LISTS VOXEL_IPC_SOURCES)
    set_source_files_properties(${_voxel_src} PROPERTIES
        INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/voxel_ipc")
endforeach()
"""
CMAKE_SUPPLEMENT_MARKER = "# cdda-voxel: voxel_ipc PCH/Winsock supplement (tools/fork-apply)"
CMAKE_SUPPLEMENT_BLOCK = """
# cdda-voxel: voxel_ipc PCH/Winsock supplement (tools/fork-apply)
# SKIP_PRECOMPILE_HEADERS: pch/main-pch.hpp includes upstream's
# flatbuffers 1.12.0 flexbuffers; force-including it into voxel_ipc
# TUs guard-collides with the staged 24.3.25 headers.
# ws2_32: the voxel_server AF_UNIX transport uses Winsock on Windows.
file(GLOB VOXEL_IPC_SOURCES_SUPPLEMENT ${CMAKE_CURRENT_SOURCE_DIR}/voxel_ipc/*.cpp)
foreach(_voxel_src IN LISTS VOXEL_IPC_SOURCES_SUPPLEMENT)
    set_source_files_properties(${_voxel_src} PROPERTIES
        SKIP_PRECOMPILE_HEADERS ON)
endforeach()
if(WIN32)
    foreach(_voxel_target cataclysm-common cataclysm-tiles-common)
        if(TARGET ${_voxel_target})
            target_link_libraries(${_voxel_target} PUBLIC ws2_32)
        endif()
    endforeach()
endif()
"""

# The voxel test TU includes game headers (flatbuffers 1.12 via
# units.h) AND voxel_exporter.h (generated header, 24.3.25): same
# guard collision as the module TUs. Per-source include dir puts the
# staged 24.3.25 headers first for this TU only, and PCH is skipped
# (tiles build). Set in tests/CMakeLists.txt scope, where cata_test
# is defined.
TESTS_CMAKE_PATH = "tests/CMakeLists.txt"
TESTS_CMAKE_MARKER = "# cdda-voxel: voxel test TU properties (tools/fork-apply)"
TESTS_CMAKE_BLOCK = """
# cdda-voxel: voxel test TU properties (tools/fork-apply)
set_source_files_properties(
    ${CMAKE_SOURCE_DIR}/tests/voxel_exporter_tests.cpp PROPERTIES
    INCLUDE_DIRECTORIES "${CMAKE_SOURCE_DIR}/src/voxel_ipc"
    SKIP_PRECOMPILE_HEADERS ON)
"""

# 0.I-1 signature anchors: (relative path, must contain, must not contain)
BASE_CHECKS = [
    ("src/do_turn.cpp", "\nbool do_turn()\n{", "bool game::do_turn"),
    ("src/lightmap.h", "enum class lit_level : int {", None),
    ("src/main.cpp", "struct cli_opts {", None),
    ("src/main.cpp", '"--seed"', None),
    (CMAKE_PATH, CMAKE_ANCHOR, None),
    ("src/input_context.h", "input_event get_raw_input();", None),
    ("src/mapdata.h", "const int NUM_TERCONN = 256;", None),
]


class ApplyError(Exception):
    pass


def read_text(path):
    return path.read_text(encoding="utf-8")


def plan_edits(checkout):
    """Return (new_contents {relpath: text}, report lines).

    Raises ApplyError naming the edit on any anchor mismatch.
    Nothing is written here.
    """
    contents = {}
    report = []

    # Count, per file, how many edits insert each distinctive
    # identifier; used by the partial/corrupt-state guard below.
    distinctive = {
        "is_roofed", "incident_moonlight", "moon_light_at",
        "light_color_rgb", "tint_color", "tint_strength",
        "record_connect_group_name", "frontend_ipc",
        "frontend_requested", "set_frontend_requested",
        "get_input_event_or_platform",
    }
    unique_inserted = {}
    for _name, rel, anchor, replacement in EDITS:
        anchor_words = set(re.findall(r"[A-Za-z_][A-Za-z0-9_]{7,}", anchor))
        for word in set(re.findall(r"[A-Za-z_][A-Za-z0-9_]{7,}", replacement)):
            if word not in anchor_words and ("voxel" in word or word in distinctive):
                unique_inserted[(rel, word)] = unique_inserted.get((rel, word), 0) + 1

    def load(rel):
        if rel not in contents:
            p = checkout / rel
            if not p.is_file():
                raise ApplyError(f"missing file in checkout: {rel}")
            contents[rel] = read_text(p)
        return contents[rel]

    for name, rel, anchor, replacement in EDITS:
        text = load(rel)
        if text.count(replacement) == 1:
            report.append(f"  already applied: {name} ({rel})")
            continue
        if text.count(replacement) > 1:
            raise ApplyError(
                f"{name}: replacement already present "
                f"{text.count(replacement)}x in {rel}; refusing")
        # Partial/corrupt state: a distinctive inserted line is
        # present but the full replacement is not (e.g. someone
        # edited inside an applied hook). Re-applying would nest a
        # second copy around the anchor, so fail loudly instead.
        # Only lines unique to this edit within the file count
        # (H3's three identical hook lines cannot distinguish).
        anchor_words = set(re.findall(r"[A-Za-z_][A-Za-z0-9_]{7,}", anchor))
        inserted = [w for w in set(re.findall(r"[A-Za-z_][A-Za-z0-9_]{7,}",
                                              replacement))
                    if w not in anchor_words
                    and ("voxel" in w or w in distinctive)]
        for token in inserted:
            if unique_inserted.get((rel, token), 0) == 1 and re.search(
                    r'\b' + token + r'\b', text):
                raise ApplyError(
                    f"{name}: partially applied or corrupted in {rel} "
                    f"(inserted identifier {token!r} present but full "
                    f"replacement is not); refusing")
        n = text.count(anchor)
        if n != 1:
            raise ApplyError(
                f"{name}: anchor found {n}x in {rel} (expected exactly 1); "
                f"checkout is not the expected 0.I-1 tree or is partially "
                f"applied. Anchor starts: {anchor[:80]!r}")
        contents[rel] = text.replace(anchor, replacement, 1)
        report.append(f"  apply: {name} ({rel})")

    # CMake sources block.
    text = load(CMAKE_PATH)
    if CMAKE_SOURCES_MARKER in text or CMAKE_PC_MARKER in text:
        report.append(f"  already applied: H2 CMake sources ({CMAKE_PATH})")
    else:
        n = text.count(CMAKE_ANCHOR)
        if n != 1:
            raise ApplyError(
                f"H2 CMake sources: glob anchor found {n}x in {CMAKE_PATH}")
        contents[CMAKE_PATH] = text.replace(
            CMAKE_ANCHOR, CMAKE_SOURCES_BLOCK, 1)
        report.append(f"  apply: H2 CMake sources ({CMAKE_PATH})")
        text = contents[CMAKE_PATH]
    # CMake supplement (PCH skip + ws2_32), appended at EOF so the
    # cataclysm-common / cataclysm-tiles-common targets already exist.
    if CMAKE_SUPPLEMENT_MARKER in text:
        report.append(f"  already applied: H2 CMake supplement ({CMAKE_PATH})")
    else:
        if not text.endswith("\n"):
            text += "\n"
        contents[CMAKE_PATH] = text + CMAKE_SUPPLEMENT_BLOCK
        report.append(f"  apply: H2 CMake supplement ({CMAKE_PATH})")
    # Tests CMake supplement (voxel test TU properties), at EOF.
    text = load(TESTS_CMAKE_PATH)
    if TESTS_CMAKE_MARKER in text:
        report.append(f"  already applied: H2 tests CMake ({TESTS_CMAKE_PATH})")
    else:
        if not text.endswith("\n"):
            text += "\n"
        contents[TESTS_CMAKE_PATH] = text + TESTS_CMAKE_BLOCK
        report.append(f"  apply: H2 tests CMake ({TESTS_CMAKE_PATH})")

    return contents, report


def verify_base(checkout):
    problems = []
    for rel, must, must_not in BASE_CHECKS:
        p = checkout / rel
        if not p.is_file():
            problems.append(f"{rel}: missing")
            continue
        text = read_text(p)
        if must not in text:
            problems.append(f"{rel}: signature anchor not found: {must[:60]!r}")
        if must_not and must_not in text:
            problems.append(f"{rel}: found {must_not!r} (master-shaped, not 0.I-1)")
    if problems:
        raise ApplyError(
            "checkout does not look like CDDA 0.I-1 (7b2efa5); refusing:\n  "
            + "\n  ".join(problems))


def copy_plan(repo, checkout):
    """Return list of (src, dst) file copies."""
    fork_ipc = repo / "fork" / "src" / "voxel_ipc"
    if not fork_ipc.is_dir():
        raise ApplyError(f"fork module not found: {fork_ipc}")
    copies = []
    for src in sorted(fork_ipc.iterdir()):
        if src.is_file():
            copies.append((src, checkout / "src" / "voxel_ipc" / src.name))
    test_src = repo / "fork" / "tests" / "voxel_exporter_tests.cpp"
    if not test_src.is_file():
        raise ApplyError(f"fork tests not found: {test_src}")
    copies.append((test_src, checkout / "tests" / "voxel_exporter_tests.cpp"))
    fb_src = repo / "tools" / "stub-server" / "third_party" / "flatbuffers"
    if not (fb_src / "flatbuffers.h").is_file():
        raise ApplyError(f"flatbuffers 24.3.25 headers not found under {fb_src}")
    for src in sorted(fb_src.rglob("*")):
        if src.is_file() and src.suffix != ".cpp":
            copies.append((src, checkout / "src" / "voxel_ipc" / "flatbuffers"
                           / src.relative_to(fb_src)))
    return copies


def files_identical(a, b):
    return b.is_file() and a.read_bytes() == b.read_bytes()


def do_check(repo, checkout):
    problems = []
    try:
        verify_base(checkout)
    except ApplyError as e:
        problems.append(str(e))
    # Every edit's replacement must be present exactly once.
    for name, rel, _anchor, replacement in EDITS:
        p = checkout / rel
        if not p.is_file() or read_text(p).count(replacement) != 1:
            problems.append(f"not applied: {name} ({rel})")
    cmake = checkout / CMAKE_PATH
    cmake_text = read_text(cmake) if cmake.is_file() else ""
    if CMAKE_SOURCES_MARKER not in cmake_text and CMAKE_PC_MARKER not in cmake_text:
        problems.append("not applied: H2 CMake sources")
    if CMAKE_SUPPLEMENT_MARKER not in cmake_text:
        problems.append("not applied: H2 CMake supplement")
    tests_cmake = checkout / TESTS_CMAKE_PATH
    tests_text = read_text(tests_cmake) if tests_cmake.is_file() else ""
    if TESTS_CMAKE_MARKER not in tests_text:
        problems.append("not applied: H2 tests CMake")
    copies = copy_plan(repo, checkout)
    for src, dst in copies:
        if not files_identical(src, dst):
            problems.append(f"copy missing/stale: {dst.relative_to(checkout)}")
    if problems:
        print("check: NOT fully applied:")
        for p in problems:
            print(f"  {p}")
        return 1
    print("check: fully applied (H1-H14, B1-B4, module copy, "
          "flatbuffers staging, CMake)")
    return 0


def do_apply(repo, checkout):
    verify_base(checkout)
    contents, report = plan_edits(checkout)
    copies = copy_plan(repo, checkout)

    print(f"applying fork to {checkout}")
    for line in report:
        print(line)

    changed = 0
    for rel, text in sorted(contents.items()):
        p = checkout / rel
        if read_text(p) != text:
            p.write_text(text, encoding="utf-8", newline="")
            changed += 1
    copied = 0
    for src, dst in copies:
        if not files_identical(src, dst):
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dst)
            copied += 1
    print(f"  module/test/flatbuffers files copied: {copied} "
          f"(of {len(copies)}; rest already identical)")
    print(f"done: {changed} upstream files edited")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("checkout", help="path to a CDDA 0.I-1 checkout (applied in place)")
    ap.add_argument("--repo-root", default=None,
                    help="cdda-voxel repo root (default: two levels above this script)")
    ap.add_argument("--check", action="store_true",
                    help="verify applied state only; write nothing")
    args = ap.parse_args()

    checkout = pathlib.Path(args.checkout).expanduser().resolve()
    if args.repo_root:
        repo = pathlib.Path(args.repo_root).expanduser().resolve()
    else:
        repo = pathlib.Path(__file__).resolve().parents[2]
    if not (checkout / "src").is_dir():
        print(f"error: {checkout} does not look like a CDDA checkout (no src/)",
              file=sys.stderr)
        return 2
    if checkout == repo or repo in checkout.parents:
        print("error: refusing to apply into the cdda-voxel repo itself",
              file=sys.stderr)
        return 2
    try:
        if args.check:
            return do_check(repo, checkout)
        return do_apply(repo, checkout)
    except ApplyError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
