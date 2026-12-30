// CDDA Voxel Frontend -- F0 fork Modern-UI publish: plain UI structs.
//
// These are the ONLY currency between game-side UI builders / grid
// capture (game headers allowed, no FlatBuffers) and the module-side
// serializer + shm rasteriser (FlatBuffers 24.3.25, no game headers).
// Same A1 split as voxel_types.h / voxel_adapter.h: nothing here
// includes a CDDA header or the generated IPC header, so both sides
// may include it. Plan: fork-modern-ui-publish-plan-2026-12-29 §2.2.
//
// F0 scope is grid-only publish (D2=A newscr capture, D3=B Classic
// grid fallback): UiGridFrame is produced by voxel_ui_capture.cpp and
// published every change. UiMenuData / UiHudData mirror the wire
// MenuView / HudView payloads so F1+ surface builders have a stable
// plain-struct target and the serializer (voxel_ui_exporter) is
// harness-testable before any builder exists; no F0 game-side code
// fills them yet.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

namespace voxel_ipc
{

// Menu style, mirroring schema MenuStyle { Classic=0, Modern=1 }
// (UiStyleRequest.global_style / UiStyleOverride.style). Declared
// here so game-side builders and the frontend gating logic do not
// need the generated header; voxel_ui_exporter / voxel_frontend
// static_assert the values against the generated enum.
enum class UiMenuStyle : uint8_t { Classic = 0, Modern = 1 };

// Cell attributes, resolved game-side from curses attrs. Only the
// bits the rasteriser acts on are carried; blink is deliberately
// excluded (plan §2.3 [AD]: hash excludes blink phase, blink is
// engine-side or absent -- sim grid has no blink either).
enum UiCellAttr : uint8_t {
    UiAttrNone = 0,
    UiAttrBold = 1 << 0,
    UiAttrUnderline = 1 << 1,
    UiAttrReverse = 1 << 2,
    UiAttrDim = 1 << 3,
    UiAttrItalic = 1 << 4,
};

// One captured terminal cell. Colours are resolved game-side to
// RGB888 (pair_content/color_content, xterm-256 palette fallback --
// voxel_ui_capture.cpp) so the module side never needs curses colour
// tables. fg/bg are packed 0x00RRGGBB.
struct UiGridCell {
    uint32_t codepoint = ' '; // Unicode scalar; ' ' = blank cell
    uint32_t fg_rgb = 0xC4C4C4; // CDDA white (cursesdef base_color)
    uint32_t bg_rgb = 0x000000;
    uint8_t attrs = UiAttrNone; // UiCellAttr bitmask
    bool operator==( const UiGridCell &o ) const {
        return codepoint == o.codepoint && fg_rgb == o.fg_rgb &&
               bg_rgb == o.bg_rgb && attrs == o.attrs;
    }
    bool operator!=( const UiGridCell &o ) const { return !( *this == o ); }
};

// The composited terminal grid at one redraw (newscr readback).
// cells is row-major, exactly cols*rows entries when valid.
struct UiGridFrame {
    int cols = 0;
    int rows = 0;
    std::vector<UiGridCell> cells;
    // True when a menu/UI surface (not bare gameplay) owns input.
    // Drives UiFrame.mode (UiInput vs MapInput), set game-side by
    // menu_active_from_depth() below.
    bool menu_active = false;
    // Adaptor stack depth the capture observed (0 = unknown, e.g.
    // harness fixtures). Diagnostic / heuristic input only; not
    // published on the wire, excluded from the change hash so a
    // depth wobble with identical cells does not republish.
    int adaptor_stack_depth = 0;
    bool valid() const {
        return cols > 0 && rows > 0 &&
               cells.size() == static_cast<size_t>( cols ) * static_cast<size_t>( rows );
    }
};

// Menu-vs-map from the ui_adaptor stack depth (fp-review fix 1).
// Every ui_adaptor ctor pushes onto the file-static ui_stack and
// its dtor erases (0.I-1 src/ui_manager.cpp), so depth counts the
// live surfaces. Validated against the applied tree's source
// (runtime depths UNVERIFIED -- no fork run in this lane):
//   gameplay        depth 1: main() holds the single main
//                   adaptor across do_turn() (src/main.cpp,
//                   game::create_or_get_main_ui_adaptor);
//                   no background pane in gameplay.
//   main menu /     depth 2: background_pane (itself an adaptor)
//   pre-world       + the menu adaptor (src/main_menu.cpp);
//                   chargen / loading stack further.
//   inventory,      depth >= 2: a selector / show_window /
//   look, popup,    cataimgui adaptor over the main adaptor.
//   uilist, text
// So depth > 1 is exact for gameplay-vs-menu, not a guess at a
// baseline: the gameplay baseline IS 1 by construction, and a
// recorded-baseline variant would need a hook that can tell the
// do_turn boundary from the game::draw boundary (H3/H4 share one
// wrapper) to learn anything this does not already state.
// Named exceptions, both degrading safely to UiInput (pointer
// releases, raw arrows/hjkl still answer; only camera-relative
// translation is lost): direction prompts (choose_direction's
// static_popup, depth 2) and the wait/activity popup
// (g->wait_popup, depth 2 while an activity runs). Depth 0 =
// unknown (no H9 observation yet) reads as map: the engine's
// pre-signal default, corrected by the first redraw.
inline bool menu_active_from_depth( int adaptor_stack_depth )
{
    return adaptor_stack_depth > 1;
}

// --- Menu payload (wire MenuView / MenuRow mirror) ------------------
//
// Faithful subset of schema MenuRow/MenuView: every scalar/string/
// row-list field a generic F1-F4 builder needs. F1 added detail
// (MenuDetail) + panels ([MenuGroup]) -- the main-menu builder's
// MOTD/credits pane rides detail.description. OMITTED as F2+
// remainder (serializer leaves them absent/default; adding them is
// additive here + one mapping block in voxel_ui_exporter.cpp):
//   MenuView: requirements (CraftRequirementsView), equip_slots
//             ([MenuEquipSlot]), grid (MenuGrid), doll_sprite_ids.
//   MenuRow:  (none omitted -- all fields mirrored below)
//   MenuLine/MenuGroup are mirrored (UiLineData/UiGroupData) because
//             HudView needs them in F0's serializer surface.

enum class UiRowKind : uint8_t {
    Radio = 0,   // schema MenuRowKind
    Row = 1,
    Button = 2,
    Heading = 3,
    Text = 4,
};

struct UiLineData { // schema MenuLine
    std::string label;
    std::string value;
    bool ok = false;
    bool has_ok = false;
    std::string id; // empty = not clickable
    bool selected = false;
};

struct UiGroupData { // schema MenuGroup
    std::string title;
    std::vector<UiLineData> lines;
};

struct UiMenuRowData { // schema MenuRow, all fields
    std::string id;
    std::string label;
    std::string detail;
    UiRowKind kind = UiRowKind::Row;
    bool selected = false; // cursor row
    std::string checked_text;
    int32_t grid_row = -1;
    bool enabled = true;
    std::vector<std::string> columns;
    bool collapsed = false;
    int32_t count = 0;
    bool favorite = false;
    bool craftable = false;
    int32_t ordinal = -1;
    std::vector<int32_t> action_keys;
    int32_t durability_pct = -1;
    std::string damage_label;
};

struct UiDetailData { // schema MenuDetail, all fields
    std::string title;
    std::string description;
    std::string verdict;
    bool verdict_ok = false;
    bool has_verdict = false;
    std::vector<UiLineData> stats;
    std::vector<UiGroupData> groups;
    std::vector<UiMenuRowData> buttons;
    std::vector<std::string> notes;
};

struct UiMenuData { // schema MenuView subset (omissions above)
    std::string menu_id;
    std::string title;
    std::vector<UiMenuRowData> rows;
    int32_t cursor = 0;
    std::string footer;
    // Grid cell size in display-buffer pixels. 0 = serializer fills
    // the fork rasteriser's cell size (voxel_ui_shm kUiCellW/H),
    // which is what grid_row click synthesis must divide by.
    uint32_t cell_w = 0;
    uint32_t cell_h = 0;
    std::vector<UiMenuRowData> tabs;
    std::vector<UiMenuRowData> subtabs;
    std::string search_text;
    int32_t match_count = -1;
    std::vector<std::string> flags;
    std::string header_line;
    std::string list_note;
    std::vector<UiMenuRowData> rows_b;
    int32_t cursor_b = -1;
    std::string source_a;
    std::string source_b;
    // F2: has_edit distinguishes an absent edit field (wire
    // null -- sim builders set edit_text/edit_prompt only
    // while editing, and the engine template keys the edit
    // line off presence) from a present-but-empty buffer.
    bool has_edit = false;
    std::string edit_text;
    std::string edit_prompt;
    // F1: detail pane + side panels. has_detail distinguishes an
    // absent detail (wire null) from a present-but-empty one --
    // sim builders always set detail (possibly empty), and the
    // engine template keys off presence for some surfaces.
    bool has_detail = false;
    UiDetailData detail;
    std::vector<UiGroupData> panels;
};

// --- HUD payload (wire HudView mirror) ------------------------------

enum class UiMsgCategory : uint8_t { // schema MsgCategory
    Ambient = 0, System = 1, PlayerAction = 2, EnemyAction = 3,
    DamageDealt = 4, DamageTaken = 5, Kill = 6, Item = 7,
};
enum class UiMsgSegKind : uint8_t { // schema MsgSegKind
    Plain = 0, Player = 1, Enemy = 2, DamageDealt = 3,
    DamageTaken = 4, Kill = 5, Item = 6, Ambient = 7,
};
struct UiHudLogSegmentData { // schema HudLogSegment
    std::string text;
    UiMsgSegKind kind = UiMsgSegKind::Plain;
};
struct UiHudLogEntryData { // schema HudLogEntry
    UiMsgCategory category = UiMsgCategory::Ambient;
    bool combat = false;
    std::string text;
    int32_t count = 1;
    std::vector<UiHudLogSegmentData> segments;
};

struct UiHudData { // schema HudView, all fields
    std::vector<UiLineData> sidebar;
    std::vector<UiLineData> body_parts;
    std::vector<std::string> log;
    uint32_t cell_w = 0; // 0 = serializer fills rasteriser cell size
    uint32_t cell_h = 0;
    std::vector<UiHudLogEntryData> log_entries;
};

// --- Change detection ------------------------------------------------
//
// FNV-1a 64 (same constants as ui_share::store::frame_checksum).
// The frontend hashes the whole publish payload (grid + optional
// menu + optional hud + mode) and publishes only on change: redraw
// fires per menu iteration / animation frame, unchanged UI must
// produce no traffic and no shm rewrite (plan §2.3). Hash inputs
// are length-prefixed strings and fixed-width scalars in declaration
// order; adaptor_stack_depth is excluded (see UiGridFrame).

struct UiHasher {
    uint64_t h = 0xcbf29ce484222325ull;
    void bytes( const void *data, size_t len ) {
        const auto *p = static_cast<const uint8_t *>( data );
        for( size_t i = 0; i < len; i++ ) {
            h ^= p[i];
            h *= 0x100000001b3ull;
        }
    }
    void u8( uint8_t v ) { bytes( &v, 1 ); }
    void u32( uint32_t v ) { // little-endian, host-order independent
        uint8_t b[4] = { static_cast<uint8_t>( v ), static_cast<uint8_t>( v >> 8 ),
                         static_cast<uint8_t>( v >> 16 ), static_cast<uint8_t>( v >> 24 ) };
        bytes( b, 4 );
    }
    void i32( int32_t v ) { u32( static_cast<uint32_t>( v ) ); }
    void boolean( bool v ) { u8( v ? 1 : 0 ); }
    void str( const std::string &s ) {
        u32( static_cast<uint32_t>( s.size() ) );
        bytes( s.data(), s.size() );
    }
};

inline void ui_hash_grid( UiHasher &hs, const UiGridFrame &g )
{
    hs.i32( g.cols );
    hs.i32( g.rows );
    hs.boolean( g.menu_active );
    hs.u32( static_cast<uint32_t>( g.cells.size() ) );
    for( const UiGridCell &c : g.cells ) {
        hs.u32( c.codepoint );
        hs.u32( c.fg_rgb );
        hs.u32( c.bg_rgb );
        hs.u8( c.attrs );
    }
}

inline void ui_hash_line( UiHasher &hs, const UiLineData &l )
{
    hs.str( l.label ); hs.str( l.value ); hs.boolean( l.ok );
    hs.boolean( l.has_ok ); hs.str( l.id ); hs.boolean( l.selected );
}

inline void ui_hash_row( UiHasher &hs, const UiMenuRowData &r )
{
    hs.str( r.id ); hs.str( r.label ); hs.str( r.detail );
    hs.u8( static_cast<uint8_t>( r.kind ) ); hs.boolean( r.selected );
    hs.str( r.checked_text ); hs.i32( r.grid_row ); hs.boolean( r.enabled );
    hs.u32( static_cast<uint32_t>( r.columns.size() ) );
    for( const std::string &c : r.columns ) { hs.str( c ); }
    hs.boolean( r.collapsed ); hs.i32( r.count ); hs.boolean( r.favorite );
    hs.boolean( r.craftable ); hs.i32( r.ordinal );
    hs.u32( static_cast<uint32_t>( r.action_keys.size() ) );
    for( int32_t k : r.action_keys ) { hs.i32( k ); }
    hs.i32( r.durability_pct ); hs.str( r.damage_label );
}

inline void ui_hash_rows( UiHasher &hs, const std::vector<UiMenuRowData> &rows )
{
    hs.u32( static_cast<uint32_t>( rows.size() ) );
    for( const UiMenuRowData &r : rows ) { ui_hash_row( hs, r ); }
}

inline void ui_hash_group( UiHasher &hs, const UiGroupData &g )
{
    hs.str( g.title );
    hs.u32( static_cast<uint32_t>( g.lines.size() ) );
    for( const UiLineData &l : g.lines ) { ui_hash_line( hs, l ); }
}

inline void ui_hash_groups( UiHasher &hs, const std::vector<UiGroupData> &groups )
{
    hs.u32( static_cast<uint32_t>( groups.size() ) );
    for( const UiGroupData &g : groups ) { ui_hash_group( hs, g ); }
}

inline void ui_hash_detail( UiHasher &hs, const UiDetailData &d )
{
    hs.str( d.title ); hs.str( d.description ); hs.str( d.verdict );
    hs.boolean( d.verdict_ok ); hs.boolean( d.has_verdict );
    hs.u32( static_cast<uint32_t>( d.stats.size() ) );
    for( const UiLineData &l : d.stats ) { ui_hash_line( hs, l ); }
    ui_hash_groups( hs, d.groups );
    ui_hash_rows( hs, d.buttons );
    hs.u32( static_cast<uint32_t>( d.notes.size() ) );
    for( const std::string &n : d.notes ) { hs.str( n ); }
}

inline void ui_hash_menu( UiHasher &hs, const UiMenuData &m )
{
    hs.str( m.menu_id ); hs.str( m.title ); ui_hash_rows( hs, m.rows );
    hs.i32( m.cursor ); hs.str( m.footer ); hs.u32( m.cell_w ); hs.u32( m.cell_h );
    ui_hash_rows( hs, m.tabs ); ui_hash_rows( hs, m.subtabs );
    hs.str( m.search_text ); hs.i32( m.match_count );
    hs.u32( static_cast<uint32_t>( m.flags.size() ) );
    for( const std::string &f : m.flags ) { hs.str( f ); }
    hs.str( m.header_line ); hs.str( m.list_note );
    ui_hash_rows( hs, m.rows_b ); hs.i32( m.cursor_b );
    hs.str( m.source_a ); hs.str( m.source_b );
    hs.boolean( m.has_edit );
    hs.str( m.edit_text ); hs.str( m.edit_prompt );
    hs.boolean( m.has_detail );
    if( m.has_detail ) { ui_hash_detail( hs, m.detail ); }
    ui_hash_groups( hs, m.panels );
}

inline void ui_hash_hud( UiHasher &hs, const UiHudData &d )
{
    hs.u32( static_cast<uint32_t>( d.sidebar.size() ) );
    for( const UiLineData &l : d.sidebar ) { ui_hash_line( hs, l ); }
    hs.u32( static_cast<uint32_t>( d.body_parts.size() ) );
    for( const UiLineData &l : d.body_parts ) { ui_hash_line( hs, l ); }
    hs.u32( static_cast<uint32_t>( d.log.size() ) );
    for( const std::string &s : d.log ) { hs.str( s ); }
    hs.u32( d.cell_w ); hs.u32( d.cell_h );
    hs.u32( static_cast<uint32_t>( d.log_entries.size() ) );
    for( const UiHudLogEntryData &e : d.log_entries ) {
        hs.u8( static_cast<uint8_t>( e.category ) ); hs.boolean( e.combat );
        hs.str( e.text ); hs.i32( e.count );
        hs.u32( static_cast<uint32_t>( e.segments.size() ) );
        for( const UiHudLogSegmentData &s : e.segments ) {
            hs.str( s.text ); hs.u8( static_cast<uint8_t>( s.kind ) );
        }
    }
}

// One publish payload hash. menu/hud may be nullptr (F0 grid-only:
// both null). Presence is hashed, so seating/clearing a payload
// republishes even when the grid is unchanged (pairing invariant:
// a UiFrame with no preceding MenuView clears the engine slot).
inline uint64_t ui_publish_hash( const UiGridFrame &grid,
                                 const UiMenuData *menu,
                                 const UiHudData *hud )
{
    UiHasher hs;
    ui_hash_grid( hs, grid );
    hs.boolean( menu != nullptr );
    if( menu ) { ui_hash_menu( hs, *menu ); }
    hs.boolean( hud != nullptr );
    if( hud ) { ui_hash_hud( hs, *hud ); }
    return hs.h;
}

} // namespace voxel_ipc
