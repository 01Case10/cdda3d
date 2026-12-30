// CDDA Voxel Frontend -- F0 grid capture. See voxel_ui_capture.h.
//
// Colour resolution: cchar attr -> PAIR_NUMBER -> pair_content(fg,
// bg colour indices) -> color_content(index, r,g,b in 0..1000) ->
// RGB888. color_content only reports meaningful values when the
// terminal can change colours / ncurses knows the palette; on a
// plain xterm-256 terminal it typically reports the default
// palette or fails, so any failure (or an all-zero non-black
// colour) falls back to the xterm-256 palette table below. CDDA's
// own base colours (cursesdef.h comments: white 196,196,196 etc.)
// are the first 8 palette entries' intent; the xterm values for
// indices 0..7 differ slightly (205 vs 196) -- [AD] the fallback
// uses CDDA's stated RGB for 0..7 and xterm-256 for 8..255, so
// the Classic fallback matches the game's colour definitions,
// not the terminal's approximation of them.
//
// Wide characters: mvwin_wch returns the full cchar; a wide glyph
// occupies its cell plus a continuation cell (codepoint 0 in
// ncurses readback). Continuation cells capture as space with the
// same colours -- the rasteriser has no wide glyphs in F0 (font
// coverage remainder), so a CJK name reads as '?' + blank, never
// as shifted columns.
#include "voxel_ui_capture.h"

#if defined(TILES) || defined(USE_PDCURSES)
// No ncurses newscr in the SDL/tiles build (cata_cursesport has no
// composited readback), and PDCurses aliases newscr to stdscr
// (cursesdef.h) with different wide-char semantics. F0 publish is
// a curses-build feature; capture reports unavailable and the
// frontend publishes nothing (toggle-on is inert, not broken).
namespace voxel_ipc
{
bool capture_ui_grid( UiGridFrame &, int )
{
    return false;
}
} // namespace voxel_ipc
#else

// input.h before the ncurses header (macro clashes), same order
// as ncurses_def.cpp.
#include "input.h"
#define NCURSES_NOMACROS
#if !defined(__APPLE__)
#define NCURSES_WIDECHAR 1
#endif
#if defined(__CYGWIN__)
#include <ncurses/curses.h>
#else
#include <curses.h>
#endif

#include <array>
#include <cstdint>

#include "cursesdef.h"

namespace voxel_ipc
{
namespace
{

// CDDA base colours 0..7 (cursesdef.h base_color comments), then
// xterm-256: 8..15 bright variants, 16..231 6x6x6 cube
// (levels 0,95,135,175,215,255), 232..255 greyscale (8+10n).
uint32_t palette_rgb( int index )
{
    static constexpr uint32_t kBase[8] = {
        0x000000, // black
        0xC40000, // red     196,0,0
        0x00C400, // green   0,196,0
        0xC4B41E, // yellow  196,180,30
        0x0000C4, // blue    0,0,196
        0xC400B4, // magenta 196,0,180
        0x00AAC8, // cyan    0,170,200
        0xC4C4C4, // white   196,196,196
    };
    static constexpr uint32_t kBright[8] = {
        0x808080, 0xFF0000, 0x00FF00, 0xFFFF00,
        0x0000FF, 0xFF00FF, 0x00FFFF, 0xFFFFFF,
    };
    if( index < 0 ) { return kBase[7]; } // default fg: CDDA white
    if( index < 8 ) { return kBase[index]; }
    if( index < 16 ) { return kBright[index - 8]; }
    if( index < 232 ) {
        static constexpr uint32_t kLevel[6] = { 0, 95, 135, 175, 215, 255 };
        const int n = index - 16;
        return ( kLevel[n / 36] << 16 ) | ( kLevel[( n / 6 ) % 6] << 8 ) |
               kLevel[n % 6];
    }
    if( index < 256 ) {
        const uint32_t v = static_cast<uint32_t>( 8 + 10 * ( index - 232 ) );
        return ( v << 16 ) | ( v << 8 ) | v;
    }
    return kBase[7];
}

// One colour index -> RGB888. pair_content/color_content first;
// palette fallback on failure. -1 (default colour, use_default_
// colors) resolves to CDDA white-on-black by context: caller
// passes the default for fg/bg separately.
uint32_t colour_rgb( short index, uint32_t default_rgb )
{
    if( index < 0 ) { return default_rgb; }
    short r = 0, g = 0, b = 0;
    if( ::color_content( index, &r, &g, &b ) == OK &&
        ( r != 0 || g != 0 || b != 0 || index == 0 ) ) {
        auto scale = []( short v ) -> uint32_t {
            // ncurses reports 0..1000.
            const int clamped = v < 0 ? 0 : ( v > 1000 ? 1000 : v );
            return static_cast<uint32_t>( ( clamped * 255 + 500 ) / 1000 );
        };
        return ( scale( r ) << 16 ) | ( scale( g ) << 8 ) | scale( b );
    }
    return palette_rgb( index );
}

} // namespace

bool capture_ui_grid( UiGridFrame &out, int adaptor_stack_depth )
{
    if( !catacurses::newscr ) { return false; }
    WINDOW *win = catacurses::newscr.get<WINDOW>();
    if( win == nullptr ) { return false; }
    // Geometry from newscr itself, not stdscr: newscr is the
    // composited virtual screen being read, and its size is the
    // size wnoutrefresh staged into. (They normally agree; if a
    // resize is mid-flight, newscr is the truthful readback size.)
    const int cols = ::getmaxx( win );
    const int rows = ::getmaxy( win );
    if( cols <= 0 || rows <= 0 ) { return false; }

    out.cols = cols;
    out.rows = rows;
    out.adaptor_stack_depth = adaptor_stack_depth;
    out.menu_active = adaptor_stack_depth > 1; // [AD] heuristic, see header
    out.cells.assign( static_cast<size_t>( cols ) * rows, UiGridCell{} );

    // Cache pair -> (fg,bg) RGB: a full-screen capture touches
    // few distinct pairs; pair_content/color_content per cell
    // would be the hot cost at animation redraw rates.
    std::array<int32_t, 512> pair_cache_fg;
    std::array<int32_t, 512> pair_cache_bg;
    pair_cache_fg.fill( -1 );
    pair_cache_bg.fill( -1 );

    for( int y = 0; y < rows; y++ ) {
        for( int x = 0; x < cols; x++ ) {
            cchar_t cchar;
            UiGridCell &cell = out.cells[static_cast<size_t>( y ) * cols + x];
            if( ::mvwin_wch( win, y, x, &cchar ) == ERR ) {
                continue; // default blank cell
            }
            const wchar_t wc = cchar.chars[0];
            cell.codepoint = wc == 0 ? static_cast<uint32_t>( ' ' )
                                     : static_cast<uint32_t>( wc );
            const attr_t attr = cchar.attr;
            if( attr & A_BOLD ) { cell.attrs |= UiAttrBold; }
            if( attr & A_UNDERLINE ) { cell.attrs |= UiAttrUnderline; }
            if( attr & A_REVERSE ) { cell.attrs |= UiAttrReverse; }
            if( attr & A_DIM ) { cell.attrs |= UiAttrDim; }
#ifdef A_ITALIC
            if( attr & A_ITALIC ) { cell.attrs |= UiAttrItalic; }
#endif
            // A_BLINK deliberately dropped (plan §2.3 [AD]).
            const int pair = PAIR_NUMBER( attr );
            if( pair >= 0 && pair < static_cast<int>( pair_cache_fg.size() ) &&
                pair_cache_fg[pair] >= 0 ) {
                cell.fg_rgb = static_cast<uint32_t>( pair_cache_fg[pair] );
                cell.bg_rgb = static_cast<uint32_t>( pair_cache_bg[pair] );
            } else {
                short fg_idx = -1, bg_idx = -1;
                if( pair > 0 ) {
                    ::pair_content( static_cast<short>( pair ), &fg_idx, &bg_idx );
                }
                // Pair 0 is the terminal default: CDDA white on black.
                cell.fg_rgb = colour_rgb( fg_idx, 0xC4C4C4 );
                cell.bg_rgb = colour_rgb( bg_idx, 0x000000 );
                if( pair >= 0 && pair < static_cast<int>( pair_cache_fg.size() ) ) {
                    pair_cache_fg[pair] = static_cast<int32_t>( cell.fg_rgb );
                    pair_cache_bg[pair] = static_cast<int32_t>( cell.bg_rgb );
                }
            }
        }
    }
    return true;
}

} // namespace voxel_ipc
#endif
