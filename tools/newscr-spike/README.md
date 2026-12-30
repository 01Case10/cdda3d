# newscr spike — F0 gate (MSYS2 ncursesw readback)

**Question:** on MSYS2/MinGW ncursesw (the PC build of the real CDDA
fork), does `mvwin_wch(newscr, …)` read back the composited screen —
glyph **and** colour pair — for overlapping windows staged with
`wnoutrefresh`, including **before** `doupdate()`?

This gates plan D2=A (fork captures the composited grid into the shm
store for the UiFrame pairing). The planned H9 publish hook sits at
the tail of `ui_adaptor::redraw_invalidated()`, after windows are
staged but possibly before the physical present — hence phase 1
reads back before `doupdate()`.

Three overlapping windows: `under` ('A', pair 1), `over` ('B',
pair 2), and a third ('C', pair 3) standing in for ImTui. The
stand-in is faithful for this question only: ImTui's ncurses backend
ultimately writes glyphs + colour pairs into an ncurses `WINDOW`
cell by cell and stages it with `wnoutrefresh`, which is exactly
what the stand-in does. It proves nothing about ImTui itself; that
is verified later by the same readback inside the applied fork at
the main menu. Phases: (1) stage all, read back pre-`doupdate`;
(2) `doupdate`, read back again; (3) mutate one cell, restage only
that window; (4) restage the under window last (last-staged must
win — the staging-order semantics H9 relies on).

## Run it (MSYS2, Joey's PC)

Open the **MSYS2 UCRT64** shell (the same environment that builds
the fork — ncursesw is already installed there from the CDDA curses
build), then:

```sh
cd <repo>/tools/newscr-spike
g++ -std=c++17 -O1 -Wall -Wextra newscr_spike.cpp -o newscr_spike.exe -lncursesw
./newscr_spike.exe
echo "exit: $?"
```

Run it in the mintty terminal itself, not redirected to a file —
ncurses needs a real tty, and the window must be at least
16 rows × 42 cols (default 80×24 is fine). The screen will flash
the A/B/C blocks briefly; the PASS/FAIL lines print after.

If the build fails with a missing ncurses header/library, install
it and retry (send back the error either way):

```sh
pacman -S mingw-w64-ucrt-x86_64-ncurses
```

## Pass / fail criteria

- **PASS** = final line `NEWSCR-SPIKE PASS (0 of 26 checks failed)`
  and exit code 0. Every region (under-only, overlaps, triple
  overlap, outside) reads back the top window's glyph and pair, in
  all four phases, including the wide-char cell (U+00E9).
- **FAIL** = any `[FAIL]` line, or a nonzero exit. The interesting
  failures: phase 1 wrong but phase 2 right (readback needs a
  present — H9 must move or force `doupdate`), glyph right but pair
  wrong/0 (grid capture loses colour), triple-overlap region wrong
  (ImTui-shaped window doesn't composite into `newscr`).

## What to send back

The full terminal output (all PASS/FAIL lines + summary), the exit
code, and:

```sh
g++ --version | head -1
pacman -Q mingw-w64-ucrt-x86_64-ncurses
```

(If that package name errors, send `pacman -Qs ncurses` output
instead.)

## Linux result (VM, 2026-12-29) — MSYS2 UNVERIFIED

Built with `g++ -std=c++17 -O1 -Wall -Wextra newscr_spike.cpp
-lncursesw` against the VM's ncursesw headers
(`/usr/include/ncursesw/curses.h`) and run under a pty
(`TERM=xterm-256color`, 24×80): **PASS, 0 of 26 checks failed,
exit 0** — including pre-`doupdate` readback, colour pairs, the
wide-char cell, single-window restage, and last-staged-wins.

This is Linux-only evidence. **MSYS2/MinGW ncursesw readback is
UNVERIFIED** until the run above happens on the PC; that run is the
F0 spike gate. Fallback if it fails: engine pairing change (plan
§7 D2 contingency).
