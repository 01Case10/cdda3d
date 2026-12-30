// newscr spike — F0 gate for fork Modern-UI publish (plan §2.3, D2=A).
//
// Question: on MSYS2/MinGW ncursesw (Joey's PC build of the real CDDA
// fork), does mvwin_wch(newscr, ...) read back the composited screen —
// glyph AND colour pair — for overlapping windows staged with
// wnoutrefresh, including BEFORE doupdate()?
//
// Why before doupdate matters: the planned H9 publish hook sits at the
// tail of ui_adaptor::redraw_invalidated(), after the ImGui frame ends
// and curses windows are staged with wnoutrefresh, but the physical
// present (refresh_display/doupdate) may not have run yet. newscr is
// ncurses' virtual composited screen; if readback only worked after
// doupdate, H9 would have to move or force a present.
//
// The third window stands in for ImTui: in the curses build, Dear
// ImGui renders through ImTui's ncurses backend, which ultimately
// writes glyphs + colour pairs into an ncurses WINDOW cell by cell
// and stages it with wnoutrefresh like any other window. For the
// compositing/readback question that is exactly what this window
// does, so it is a faithful stand-in for THAT question. It does not
// prove anything about ImTui itself (its own cell buffer, colour
// mapping, or when it stages its window) — that is verified later by
// the same readback inside the applied fork at the main menu.
//
// Layout (rows x cols, origin top-left):
//   under  10x40 at (0,0)   'A' pair 1   (a curses menu window)
//   over   10x30 at (3,10)  'B' pair 2   (a second curses window)
//   imtui   8x20 at (6,20)  'C' pair 3   (ImTui stand-in, on top)
// Plus one wide-char cell (U+00E9) in the under-only region.
//
// Phases:
//   1. wnoutrefresh all three in stacking order, NO doupdate, read back.
//   2. doupdate(), read back again (must be identical).
//   3. Mutate one imtui cell, restage ONLY that window, read back
//      before doupdate (incremental redraw, the per-menu-iteration
//      shape H9 will see).
//   4. Restage the UNDER window last (touchwin + wnoutrefresh): the
//      last-staged window must win in the overlap. This pins the
//      staging-order semantics H9 relies on (adaptor stack redraws
//      bottom-to-top, so the top adaptor stages last).
//
// Prints PASS/FAIL per check and a summary; exit 0 iff all pass.
// Needs a real terminal (tty) of at least 16 rows x 42 cols; output
// redirection will not work (ncurses needs the tty). See README.md.

#include <clocale>
#include <cstdio>
#include <cwchar>

// ncursesw wide-char API. On MSYS2/MinGW the header is <ncursesw/curses.h>
// in some installs and <curses.h> in others; __has_include picks whichever
// exists. _XOPEN_SOURCE_EXTENDED exposes the wide functions on glibc.
#if defined( __has_include )
#  if __has_include( <ncursesw/curses.h> )
#    include <ncursesw/curses.h>
#  else
#    include <curses.h>
#  endif
#else
#  include <curses.h>
#endif

namespace
{

int g_fail = 0;
int g_total = 0;

void check_cell( const char *phase, const char *region, int y, int x,
                 wchar_t want_glyph, short want_pair )
{
    ++g_total;
    cchar_t cc;
    const int rc = mvwin_wch( newscr, y, x, &cc );
    wchar_t wstr[8] = { 0 };
    attr_t attrs = 0;
    short pair = -1;
    const int grc = ( rc == OK ) ? getcchar( &cc, wstr, &attrs, &pair, nullptr ) : ERR;
    const bool ok = rc == OK && grc == OK && wstr[0] == want_glyph && pair == want_pair;
    std::printf( "[%s] %s %-28s (%2d,%2d) want U+%04X pair %d, got rc=%d glyph U+%04X pair %d\n",
                 ok ? "PASS" : "FAIL", phase, region, y, x,
                 static_cast<unsigned>( want_glyph ), static_cast<int>( want_pair ),
                 rc, static_cast<unsigned>( wstr[0] ), static_cast<int>( pair ) );
    if( !ok ) {
        ++g_fail;
    }
}

void check_true( const char *what, bool ok )
{
    ++g_total;
    std::printf( "[%s] %s\n", ok ? "PASS" : "FAIL", what );
    if( !ok ) {
        ++g_fail;
    }
}

WINDOW *make_filled( int h, int w, int y, int x, wchar_t glyph, short pair )
{
    WINDOW *win = newwin( h, w, y, x );
    if( win == nullptr ) {
        return nullptr;
    }
    cchar_t cc;
    const wchar_t s[2] = { glyph, 0 };
    setcchar( &cc, s, 0, pair, nullptr );
    for( int r = 0; r < h; ++r ) {
        for( int c = 0; c < w; ++c ) {
            mvwadd_wch( win, r, c, &cc );
        }
    }
    return win;
}

void readback_regions( const char *phase )
{
    check_cell( phase, "under-only",        1,  1, L'A', 1 );
    check_cell( phase, "under-only wide",   1,  5, static_cast<wchar_t>( 0x00E9 ), 1 );
    check_cell( phase, "under+over",        4, 12, L'B', 2 );
    check_cell( phase, "under+over+imtui",  7, 22, L'C', 3 );
    check_cell( phase, "over-only (below)", 11, 12, L'B', 2 );
    check_cell( phase, "imtui-only (below)", 13, 22, L'C', 3 );
    check_cell( phase, "outside all",       15,  1, L' ', 0 );
}

} // namespace

int main()
{
    std::setlocale( LC_ALL, "" );
    if( initscr() == nullptr ) {
        std::printf( "[FAIL] initscr (no tty? run in a real terminal, not redirected)\n" );
        return 1;
    }
    // Keep the checks readable after exit: no echo/cursor games needed,
    // we never read input.
    curs_set( 0 );

    check_true( "terminal at least 16x42", LINES >= 16 && COLS >= 42 );
    check_true( "has_colors", has_colors() != FALSE );
    if( has_colors() ) {
        start_color();
    }
    std::printf( "terminal %dx%d, has_colors=%d, COLORS=%d, COLOR_PAIRS=%d\n",
                 LINES, COLS, has_colors() ? 1 : 0, COLORS, COLOR_PAIRS );
    check_true( "init_pair 1 (red on black)",   init_pair( 1, COLOR_RED, COLOR_BLACK ) == OK );
    check_true( "init_pair 2 (green on black)", init_pair( 2, COLOR_GREEN, COLOR_BLACK ) == OK );
    check_true( "init_pair 3 (blue on white)",  init_pair( 3, COLOR_BLUE, COLOR_WHITE ) == OK );

    WINDOW *under = make_filled( 10, 40, 0, 0, L'A', 1 );
    WINDOW *over = make_filled( 10, 30, 3, 10, L'B', 2 );
    WINDOW *imtui = make_filled( 8, 20, 6, 20, L'C', 3 );
    check_true( "three windows created", under != nullptr && over != nullptr && imtui != nullptr );
    if( under == nullptr || over == nullptr || imtui == nullptr ) {
        endwin();
        std::printf( "NEWSCR-SPIKE FAIL (%d of %d checks failed)\n", g_fail, g_total );
        return 1;
    }

    // One wide-char cell in the under-only region.
    {
        cchar_t cc;
        const wchar_t s[2] = { static_cast<wchar_t>( 0x00E9 ), 0 };
        setcchar( &cc, s, 0, 1, nullptr );
        mvwadd_wch( under, 1, 5, &cc );
    }

    // Phase 1: stage in stacking order, read back BEFORE doupdate.
    // This is the H9 publish point.
    wnoutrefresh( under );
    wnoutrefresh( over );
    wnoutrefresh( imtui );
    readback_regions( "phase1 pre-doupdate" );

    // Phase 2: present, read back again.
    doupdate();
    readback_regions( "phase2 post-doupdate" );

    // Phase 3: mutate one imtui cell, restage only that window.
    {
        cchar_t cc;
        const wchar_t s[2] = { L'Z', 0 };
        setcchar( &cc, s, 0, 3, nullptr );
        mvwadd_wch( imtui, 1, 2, &cc ); // screen (7,22)
    }
    wnoutrefresh( imtui );
    check_cell( "phase3 restage-one", "mutated imtui cell", 7, 22, L'Z', 3 );
    check_cell( "phase3 restage-one", "under-only intact", 1, 1, L'A', 1 );
    check_cell( "phase3 restage-one", "under+over intact", 4, 12, L'B', 2 );

    // Phase 4: restage the under window LAST; last-staged wins.
    touchwin( under );
    wnoutrefresh( under );
    check_cell( "phase4 restage-under-last", "overlap now under", 4, 12, L'A', 1 );
    check_cell( "phase4 restage-under-last", "triple now under", 7, 22, L'A', 1 );
    check_cell( "phase4 restage-under-last", "imtui-only intact", 13, 22, L'C', 3 );

    delwin( imtui );
    delwin( over );
    delwin( under );
    endwin();

    std::printf( "NEWSCR-SPIKE %s (%d of %d checks failed)\n",
                 g_fail == 0 ? "PASS" : "FAIL", g_fail, g_total );
    return g_fail == 0 ? 0 : 1;
}
