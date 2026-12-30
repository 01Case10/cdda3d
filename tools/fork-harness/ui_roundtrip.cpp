// F0 UI serializer + shm round-trip (fork Modern-UI publish, plan §5.3).
//
// Builds plain-struct fixtures (voxel_ui_types.h), serializes
// HudView -> MenuView -> UiFrame through Lane B's voxel_ui_exporter
// in wire order, rasterises + publishes the grid through
// voxel_ui_shm, and writes payloads + the shm file for the Rust
// decode check (rust-decode --ui: proto decode + ui-share
// UiShmStore::open_file/read_latest). C++-side assertions cover
// decode_payload verify+unpack, field survival, change-hash
// semantics, and shm seq/buffer-flip across two publishes.
//
// Usage: ui-roundtrip <out-dir>   (run.sh passes out/)
#include <cstdint>
#include <cstdio>
#include <fstream>
#include <string>
#include <vector>

#include "voxel_server.h" // decode_payload
#include "voxel_ui_exporter.h"
#include "voxel_ui_shm.h"
#include "voxel_ui_types.h"

using namespace voxel_ipc;
namespace ipc = cdda::ipc;

static int g_fail = 0;
static void report( const char *id, bool ok, const std::string &note )
{
    std::printf( "[%s] %s — %s\n", id, ok ? "PASS" : "FAIL", note.c_str() );
    if( !ok ) { ++g_fail; }
}

static bool write_payload( const std::string &path, const std::vector<uint8_t> &framed )
{
    if( framed.size() <= 4 ) { return false; }
    std::ofstream out( path, std::ios::binary );
    out.write( reinterpret_cast<const char *>( framed.data() + 4 ),
               static_cast<std::streamsize>( framed.size() - 4 ) );
    return out.good();
}

static bool decode_framed( const std::vector<uint8_t> &framed, ipc::EnvelopeT &env )
{
    return framed.size() > 4 &&
           decode_payload( framed.data() + 4, framed.size() - 4, env );
}

int main( int argc, char **argv )
{
    const std::string dir = argc > 1 ? argv[1] : "out";

    // ---- fixtures ----
    UiGridFrame grid;
    grid.cols = 8;
    grid.rows = 3;
    grid.menu_active = true;
    grid.cells.assign( 24, UiGridCell{} );
    grid.cells[0].codepoint = 'A';
    grid.cells[0].fg_rgb = 0xFFFFFF;
    grid.cells[0].bg_rgb = 0x000000;
    grid.cells[1].codepoint = 'B';
    grid.cells[1].fg_rgb = 0xFF0000;
    grid.cells[1].attrs = UiAttrBold;

    UiMenuData menu;
    menu.menu_id = "main-menu";
    menu.title = "Cataclysm";
    menu.footer = "harness fixture";
    menu.header_line = "F0 round-trip";
    menu.flags = { "fixture" };
    UiMenuRowData row;
    row.id = "new-game";
    row.label = "New Game";
    row.kind = UiRowKind::Row;
    row.selected = true;
    row.action_keys = { 0x1002 }; // Enter
    menu.rows.push_back( row );
    row.id = "quit";
    row.label = "Quit";
    row.selected = false;
    row.enabled = false;
    menu.rows.push_back( row );
    UiMenuRowData tab;
    tab.id = "tab-main";
    tab.label = "Main";
    tab.kind = UiRowKind::Button;
    menu.tabs.push_back( tab );
    // F1: detail pane (MOTD/credits shape) + side panel.
    menu.has_detail = true;
    menu.detail.title = "MOTD";
    menu.detail.description = "line one\nline two";
    UiLineData stat;
    stat.label = "Worlds";
    stat.value = "2";
    menu.detail.stats.push_back( stat );
    UiGroupData group;
    group.title = "Group";
    group.lines.push_back( stat );
    menu.detail.groups.push_back( group );
    UiMenuRowData btn;
    btn.id = "detail-ok";
    btn.label = "OK";
    btn.kind = UiRowKind::Button;
    btn.action_keys = { 0x1002 };
    menu.detail.buttons.push_back( btn );
    menu.detail.notes = { "a note" };
    menu.panels.push_back( group );

    UiHudData hud;
    UiLineData line;
    line.label = "HP";
    line.value = "100";
    line.ok = true;
    line.has_ok = true;
    hud.sidebar.push_back( line );
    hud.log = { "You see a harness." };
    UiHudLogEntryData entry;
    entry.category = UiMsgCategory::System;
    entry.text = "You see a harness.";
    UiHudLogSegmentData seg;
    seg.text = "harness";
    seg.kind = UiMsgSegKind::Item;
    entry.segments.push_back( seg );
    hud.log_entries.push_back( entry );

    // ---- change-hash semantics (plan §2.3) ----
    {
        const uint64_t h1 = ui_publish_hash( grid, &menu, &hud );
        const uint64_t h2 = ui_publish_hash( grid, &menu, &hud );
        UiGridFrame depth_wobble = grid;
        depth_wobble.adaptor_stack_depth = 7;
        UiGridFrame mutated = grid;
        mutated.cells[2].codepoint = 'Z';
        const bool ok = h1 == h2 &&
                        ui_publish_hash( depth_wobble, &menu, &hud ) == h1 &&
                        ui_publish_hash( mutated, &menu, &hud ) != h1 &&
                        ui_publish_hash( grid, nullptr, &hud ) != h1 &&
                        ui_publish_hash( grid, &menu, nullptr ) != h1;
        report( "UI-HASH", ok,
                "publish hash stable, adaptor-depth excluded, cell/menu/hud presence changes republish" );
    }

    // ---- rasterise + shm publish (two frames: seq + buffer flip) ----
    std::vector<uint8_t> rgba;
    uint32_t w = 0, h = 0;
    bool ok = rasterise_ui_grid( grid, rgba, w, h ) &&
              w == 8u * static_cast<uint32_t>( kUiCellW ) &&
              h == 3u * static_cast<uint32_t>( kUiCellH ) &&
              rgba.size() == static_cast<size_t>( w ) * h * 4;
    report( "UI-RASTER", ok, "grid rasterises to cols*cell_w x rows*cell_h RGBA8" );

    UiShmWriter writer;
    const std::string shm_path = dir + "/ui-test.ui-shm";
    UiShmFrameInfo info1, info2;
    ok = writer.open( shm_path, w, h ) &&
         writer.write_frame( rgba.data(), rgba.size(), 0, 0,
                             static_cast<int32_t>( w ), static_cast<int32_t>( h ), info1 );
    // Second publish: cell (0,0) background blue — Rust read_latest
    // must see THIS frame (seq 2, flipped buffer, blue corner).
    UiGridFrame grid2 = grid;
    grid2.cells[0].bg_rgb = 0x0000FF;
    std::vector<uint8_t> rgba2;
    uint32_t w2 = 0, h2 = 0;
    ok = ok && rasterise_ui_grid( grid2, rgba2, w2, h2 ) &&
         writer.write_frame( rgba2.data(), rgba2.size(), 0, 0,
                             static_cast<int32_t>( w ), static_cast<int32_t>( h ), info2 );
    writer.close();
    report( "UI-SHM-WRITE", ok && info1.seq == 1 && info2.seq == 2 &&
            info1.buffer_index != info2.buffer_index &&
            info2.width == w && info2.height == h && info2.stride == w * 4,
            "shm writer publishes twice: seq 1->2, buffer flips, geometry in frame info" );

    // ---- serialize triple in wire order, C++ decode check ----
    const std::vector<uint8_t> hud_frame = frame_ui_hud( hud );
    const std::vector<uint8_t> menu_frame = frame_ui_menu( menu );
    const std::vector<uint8_t> frame_frame = frame_ui_frame( info2, grid.menu_active );
    ipc::EnvelopeT env_hud, env_menu, env_frame;
    ok = decode_framed( hud_frame, env_hud ) &&
         env_hud.message.type == ipc::Message_HudView &&
         env_hud.message.AsHudView() != nullptr &&
         env_hud.message.AsHudView()->sidebar.size() == 1 &&
         env_hud.message.AsHudView()->sidebar[0]->label == "HP" &&
         env_hud.message.AsHudView()->log_entries.size() == 1;
    report( "UI-HUD", ok, "HudView serializes + C++ verify/unpack, sidebar/log survive" );

    ok = decode_framed( menu_frame, env_menu ) &&
         env_menu.message.type == ipc::Message_MenuView &&
         env_menu.message.AsMenuView() != nullptr &&
         env_menu.message.AsMenuView()->menu_id == "main-menu" &&
         env_menu.message.AsMenuView()->rows.size() == 2 &&
         env_menu.message.AsMenuView()->rows[0]->id == "new-game" &&
         env_menu.message.AsMenuView()->rows[0]->action_keys.size() == 1 &&
         env_menu.message.AsMenuView()->rows[0]->action_keys[0] == 0x1002 &&
         env_menu.message.AsMenuView()->rows[1]->enabled == false &&
         env_menu.message.AsMenuView()->tabs.size() == 1 &&
        env_menu.message.AsMenuView()->detail != nullptr &&
        env_menu.message.AsMenuView()->detail->title == "MOTD" &&
        env_menu.message.AsMenuView()->detail->description == "line one\nline two" &&
        env_menu.message.AsMenuView()->detail->stats.size() == 1 &&
        env_menu.message.AsMenuView()->detail->groups.size() == 1 &&
        env_menu.message.AsMenuView()->detail->buttons.size() == 1 &&
        env_menu.message.AsMenuView()->detail->buttons[0]->id == "detail-ok" &&
        env_menu.message.AsMenuView()->detail->notes.size() == 1 &&
        env_menu.message.AsMenuView()->panels.size() == 1 &&
        env_menu.message.AsMenuView()->panels[0]->title == "Group";
    report( "UI-MENU", ok, "MenuView serializes + C++ verify/unpack, rows/tabs/action_keys/detail/panels survive" );

    ok = decode_framed( frame_frame, env_frame ) &&
         env_frame.message.type == ipc::Message_UiFrame &&
         env_frame.message.AsUiFrame() != nullptr &&
         env_frame.message.AsUiFrame()->width == w &&
         env_frame.message.AsUiFrame()->height == h &&
         env_frame.message.AsUiFrame()->seq == info2.seq &&
         env_frame.message.AsUiFrame()->buffer_index == info2.buffer_index &&
         env_frame.message.AsUiFrame()->mode == ipc::UiMode_UiInput;
    report( "UI-FRAME", ok, "UiFrame serializes + C++ verify/unpack, geometry/seq/buffer/mode survive" );

    ok = write_payload( dir + "/ui-hud.bin", hud_frame ) &&
         write_payload( dir + "/ui-menu.bin", menu_frame ) &&
         write_payload( dir + "/ui-frame.bin", frame_frame );
    report( "UI-WRITE", ok, "payloads + shm file written for Rust proto/ui-share decode" );

    std::printf( "%s (%d failures)\n",
                 g_fail == 0 ? "ALL UI ROUND-TRIP TESTS PASS" : "FAILURES PRESENT", g_fail );
    return g_fail == 0 ? 0 : 1;
}
