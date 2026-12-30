// CDDA Voxel Frontend -- F0 UI serializer. See voxel_ui_exporter.h.
#include "voxel_ui_exporter.h"

#include <memory>
#include <utility>

#include "voxel_server.h" // frame_message

namespace voxel_ipc
{
namespace ipc = cdda::ipc;

// Plain-struct enums mirror the schema values; pin them so a schema
// renumber (which must never happen -- additive only) breaks here,
// not silently on the wire.
static_assert( static_cast<uint8_t>( UiMenuStyle::Classic ) ==
               static_cast<uint8_t>( ipc::MenuStyle_Classic ) );
static_assert( static_cast<uint8_t>( UiMenuStyle::Modern ) ==
               static_cast<uint8_t>( ipc::MenuStyle_Modern ) );
static_assert( static_cast<uint8_t>( UiRowKind::Radio ) ==
               static_cast<uint8_t>( ipc::MenuRowKind_Radio ) );
static_assert( static_cast<uint8_t>( UiRowKind::Text ) ==
               static_cast<uint8_t>( ipc::MenuRowKind_Text ) );
static_assert( static_cast<uint8_t>( UiMsgCategory::Item ) ==
               static_cast<uint8_t>( ipc::MsgCategory_Item ) );
static_assert( static_cast<uint8_t>( UiMsgSegKind::Ambient ) ==
               static_cast<uint8_t>( ipc::MsgSegKind_Ambient ) );

namespace
{

template<typename T, typename U>
std::vector<std::unique_ptr<T>> wire_vec( const std::vector<U> &in,
                                          T ( *conv )( const U & ) )
{
    std::vector<std::unique_ptr<T>> out;
    out.reserve( in.size() );
    for( const U &v : in ) {
        out.push_back( std::make_unique<T>( conv( v ) ) );
    }
    return out;
}

std::vector<std::unique_ptr<ipc::MenuRowT>> wire_rows(
    const std::vector<UiMenuRowData> &rows )
{
    return wire_vec<ipc::MenuRowT>( rows, &ui_row_to_wire );
}
std::vector<std::unique_ptr<ipc::MenuLineT>> wire_lines(
    const std::vector<UiLineData> &lines )
{
    return wire_vec<ipc::MenuLineT>( lines, &ui_line_to_wire );
}

} // namespace

ipc::MenuLineT ui_line_to_wire( const UiLineData &line )
{
    ipc::MenuLineT out;
    out.label = line.label;
    out.value = line.value;
    out.ok = line.ok;
    out.has_ok = line.has_ok;
    out.id = line.id;
    out.selected = line.selected;
    return out;
}

ipc::MenuRowT ui_row_to_wire( const UiMenuRowData &row )
{
    ipc::MenuRowT out;
    out.id = row.id;
    out.label = row.label;
    out.detail = row.detail;
    out.kind = static_cast<ipc::MenuRowKind>( row.kind );
    out.selected = row.selected;
    out.checked_text = row.checked_text;
    out.grid_row = row.grid_row;
    out.enabled = row.enabled;
    out.columns = row.columns;
    out.collapsed = row.collapsed;
    out.count = row.count;
    out.favorite = row.favorite;
    out.craftable = row.craftable;
    out.ordinal = row.ordinal;
    out.action_keys = row.action_keys;
    out.durability_pct = row.durability_pct;
    out.damage_label = row.damage_label;
    return out;
}

ipc::MenuGroupT ui_group_to_wire( const UiGroupData &group )
{
    ipc::MenuGroupT out;
    out.title = group.title;
    out.lines = wire_lines( group.lines );
    return out;
}

ipc::MenuDetailT ui_detail_to_wire( const UiDetailData &detail )
{
    ipc::MenuDetailT out;
    out.title = detail.title;
    out.description = detail.description;
    out.verdict = detail.verdict;
    out.verdict_ok = detail.verdict_ok;
    out.has_verdict = detail.has_verdict;
    out.stats = wire_lines( detail.stats );
    out.groups = wire_vec<ipc::MenuGroupT>( detail.groups, &ui_group_to_wire );
    out.buttons = wire_rows( detail.buttons );
    out.notes = detail.notes;
    return out;
}

ipc::MenuViewT ui_menu_to_wire( const UiMenuData &menu )
{
    ipc::MenuViewT out;
    out.menu_id = menu.menu_id;
    out.title = menu.title;
    out.rows = wire_rows( menu.rows );
    out.cursor = menu.cursor;
    out.footer = menu.footer;
    out.cell_w = menu.cell_w != 0 ? menu.cell_w : static_cast<uint32_t>( kUiCellW );
    out.cell_h = menu.cell_h != 0 ? menu.cell_h : static_cast<uint32_t>( kUiCellH );
    out.tabs = wire_rows( menu.tabs );
    out.subtabs = wire_rows( menu.subtabs );
    out.search_text = menu.search_text;
    out.match_count = menu.match_count;
    // requirements / equip_slots / grid / doll_sprite_ids:
    // F2+ remainder, left absent (voxel_ui_types.h).
    out.flags = menu.flags;
    out.header_line = menu.header_line;
    out.list_note = menu.list_note;
    out.rows_b = wire_rows( menu.rows_b );
    out.cursor_b = menu.cursor_b;
    out.source_a = menu.source_a;
    out.source_b = menu.source_b;
    if( menu.has_edit ) {
        out.edit_text = menu.edit_text;
        out.edit_prompt = menu.edit_prompt;
    }
    if( menu.has_detail ) {
        out.detail = std::make_unique<ipc::MenuDetailT>(
                         ui_detail_to_wire( menu.detail ) );
    }
    out.panels = wire_vec<ipc::MenuGroupT>( menu.panels, &ui_group_to_wire );
    return out;
}

ipc::HudViewT ui_hud_to_wire( const UiHudData &hud )
{
    ipc::HudViewT out;
    out.sidebar = wire_lines( hud.sidebar );
    out.body_parts = wire_lines( hud.body_parts );
    out.log = hud.log;
    out.cell_w = hud.cell_w != 0 ? hud.cell_w : static_cast<uint32_t>( kUiCellW );
    out.cell_h = hud.cell_h != 0 ? hud.cell_h : static_cast<uint32_t>( kUiCellH );
    out.log_entries.reserve( hud.log_entries.size() );
    for( const UiHudLogEntryData &e : hud.log_entries ) {
        auto entry = std::make_unique<ipc::HudLogEntryT>();
        entry->category = static_cast<ipc::MsgCategory>( e.category );
        entry->combat = e.combat;
        entry->text = e.text;
        entry->count = e.count;
        entry->segments.reserve( e.segments.size() );
        for( const UiHudLogSegmentData &s : e.segments ) {
            auto seg = std::make_unique<ipc::HudLogSegmentT>();
            seg->text = s.text;
            seg->kind = static_cast<ipc::MsgSegKind>( s.kind );
            entry->segments.push_back( std::move( seg ) );
        }
        out.log_entries.push_back( std::move( entry ) );
    }
    return out;
}

ipc::UiFrameT ui_frame_to_wire( const UiShmFrameInfo &info, bool menu_active )
{
    ipc::UiFrameT out;
    out.buffer_index = info.buffer_index;
    out.width = info.width;
    out.height = info.height;
    out.stride = info.stride;
    out.seq = info.seq;
    out.dirty_x = info.dirty_x;
    out.dirty_y = info.dirty_y;
    out.dirty_w = info.dirty_w;
    out.dirty_h = info.dirty_h;
    out.mode = menu_active ? ipc::UiMode_UiInput : ipc::UiMode_MapInput;
    // terrain_rect_* keep the schema -1 (unknown) defaults;
    // look_cursor_active stays false. F5/F12 remainder.
    return out;
}

std::vector<uint8_t> frame_ui_menu( const UiMenuData &menu )
{
    ipc::MessageUnion m;
    m.Set( ui_menu_to_wire( menu ) );
    return frame_message( m );
}

std::vector<uint8_t> frame_ui_hud( const UiHudData &hud )
{
    ipc::MessageUnion m;
    m.Set( ui_hud_to_wire( hud ) );
    return frame_message( m );
}

std::vector<uint8_t> frame_ui_frame( const UiShmFrameInfo &info, bool menu_active )
{
    ipc::MessageUnion m;
    m.Set( ui_frame_to_wire( info, menu_active ) );
    return frame_message( m );
}

std::vector<uint8_t> frame_ui_mode_only( bool menu_active )
{
    ipc::UiFrameT out;
    // Zero geometry/seq = mode-only sentinel (see header). Dirty
    // rect zero, terrain rect keeps the -1 unknown defaults,
    // look cursor inactive: only mode carries information.
    out.width = 0;
    out.height = 0;
    out.stride = 0;
    out.seq = 0;
    out.mode = menu_active ? ipc::UiMode_UiInput : ipc::UiMode_MapInput;
    ipc::MessageUnion m;
    m.Set( out );
    return frame_message( m );
}

} // namespace voxel_ipc
