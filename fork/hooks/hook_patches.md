# Fork hook patches — Phase 3 (ready to apply on the `voxel-frontend` branch)

All logic lives in `src/voxel_ipc/` (see `docs/phase3-fork.md` for the
file map). Every hook below is additive and a no-op unless
`--frontend=ipc` was passed: one or two lines at a verified call site
(CDDA `master` @ `6a3e59e0`; line numbers from `docs/hook-points.md`).
Apply order: H1 (flag) → H2 (adapter construction) → H3–H6 (hooks) →
H7 (trap accessor the real adapter needs) → H8 (connect-group name
mirror the real adapter reads).

**Base change (2026-11-23, plan.md Addendum 12):** the fork base is
now CDDA `0.I-1` (tag `0.I-1`, commit
`7b2efa5cea38e4d4d97dd0e63b28b9148623da59`), not the master snapshot
above. The line numbers in H1–H8 are still the master-pin numbers —
the re-verification (`~/workspace/cdda-stable/reverify/REPORT.md`)
found H1, H2, H4–H8 unchanged in substance on the new base, with
targets moved only — **except H3, which is updated below** (on
0.I-1 the send boundary is a free function, not a `game` member).
Additionally, the backports in `backport_patches.md` (B1–B4:
public def factories, `map::is_roofed`, moonlight, weather tints —
master APIs the stable branch never got) **must be applied for the
real adapter to compile on the new base**.

## H1 — `src/main.cpp`: `--frontend=ipc` flag

In `cli_opts` (main.cpp:276) add two fields:

```cpp
bool frontend_ipc = false;
std::string ipc_path;
```

In `first_pass_arguments` (near `--seed`, main.cpp:294) add:

```cpp
{
    "--frontend", "<ipc>",
    "Run with a frontend over IPC: --frontend=ipc --ipc-path=<path>",
    section_default, 1,
    [&result]( int, const char **params ) -> int {
        if( std::string( params[0] ) == "ipc" ) {
            result.frontend_ipc = true;
            voxel_ipc::set_frontend_requested( "" );
        }
        return 1;
    }
},
{
    "--ipc-path", "<path>",
    "Unix socket path for --frontend=ipc",
    section_default, 1,
    [&result]( int, const char **params ) -> int {
        result.ipc_path = params[0];
        voxel_ipc::set_frontend_requested( params[0] );
        return 1;
    }
},
```

And where the game object is initialised (after options load), once:

```cpp
if( cli.frontend_ipc ) {
    static voxel_ipc::RealAdapter voxel_adapter( get_map() );
    voxel_ipc::Frontend::instance().enable(
        voxel_adapter,
        cli.ipc_path.empty() ? voxel_ipc::frontend_ipc_path() : cli.ipc_path );
}
```

Frontend mode keeps UI drawing (Phase 4 redirects it); native map
drawing is suppressed in H4. The original tiles/curses behaviour is
untouched when the flag is absent.

## H2 — build system

Makefile/CMake: add `src/voxel_ipc/*.cpp` to the game sources and the
vendored FlatBuffers headers + `cdda_ipc_generated.h` to the include
path (same vendoring as `tools/stub-server/third_party`). Exact lines
are in `docs/phase3-fork.md`.

## H3 — `src/do_turn.cpp`: send boundary (PRIMARY)

**Updated for the 0.I-1 base (2026-11-23).** On 0.I-1 the send
boundary is the **free function** `bool do_turn()` — defined at
do_turn.cpp:455, declared in do_turn.h:6, a `friend` of `game`
(game.h:192), and called from the main loop at main.cpp:864
(`while( !do_turn() ) {}`). It is NOT a `game` member on this base.
(For the record: on the old master pin it was `game::do_turn()`,
defined at do_turn.cpp:536 (master) — NOT game.cpp, the original
Phase 0 finding.)

At every `return` point of `do_turn()` — in practice: wrap the
body end and the early `turn_handler::cleanup_at_end()` returns
(do_turn.cpp:458 and do_turn.cpp:594 on 0.I-1; the final
`return false;` is at do_turn.cpp:779) — call:

```cpp
voxel_ipc_hook_send_boundary(); // -> Frontend::on_send_boundary(view of u)
```

Implemented as a tiny free function in `voxel_real_adapter.cpp`'s fork
glue (declared in voxel_real_adapter.h; it builds the `ViewSpec` from
`get_avatar().pos_bub( get_map() )`, radius/z-window at ViewSpec
defaults) so the hook site stays one line. Hook TUs include
`voxel_ipc/voxel_real_adapter.h`. This is the boundary test 0.3 verified:
every state change is flushed before the next input is consumed.

## H4 — `src/game.cpp`: redraw-point flush + map-draw suppression

At the end of `game::draw(ui_adaptor&)` (game.cpp:3364), after
`draw_panels(true)` (:3404):

```cpp
voxel_ipc_hook_send_boundary();
```

And in frontend mode only, skip the terrain draw (the engine renders
the world; UI panels/menus still draw — Phase 4 captures them):

```cpp
if( !voxel_ipc::frontend_requested() ) {
    draw_ter(); // game.cpp:3387, unchanged otherwise
}
```

## H5 — `src/map.cpp` / `src/map.h`: dirty-submap collection

These hooks only ADD the submap/z to the exporter's dirty set; the diff
at the send boundary is the mechanism (no per-tile hook exists).

- `map::invalidate_map_cache(const int zlev)` (map.cpp:550), at entry:
  ```cpp
  voxel_ipc::Frontend::instance().on_invalidate_map_cache( zlev );
  ```
- `map::set_seen_cache_dirty(const tripoint_bub_ms&)` (map.h:526):
  ```cpp
  voxel_ipc::Frontend::instance().on_seen_dirty( change_location.x(), change_location.y(), change_location.z() );
  ```
- `map::set_transparency_cache_dirty(int zlev)` (map.h:517) and the
  `tripoint_bub_ms` overload (map.h:525):
  ```cpp
  voxel_ipc::Frontend::instance().on_transparency_dirty( zlev );
  ```
- `map::shift(const point_rel_sm&)` (map.cpp:9170), at exit:
  ```cpp
  voxel_ipc::Frontend::instance().on_map_shift(); // epoch bump + resync
  ```
- Creature/vehicle change points: `creature_tracker::add/remove/
  update_pos` and `vehicle` part install/remove call
  `on_creatures_changed()` / `on_vehicles_changed()` respectively.
  (Entity/vehicle diffs are also cheap enough to run unconditionally at
  a boundary; the flags exist so the common no-change turn skips them.)

## H6 — `src/input_context.cpp`: input injection

**Corrected 2026-12-16 during first application.** The original site,
`input_context::get_raw_input()`, is wrong on 0.I-1: it only returns
`next_action` (input_context.cpp:1127), so injecting there feeds
nothing. The one site that feeds every context/menu (they all read
`next_action` or the action `handle_input` resolves from it) is the
`handle_input( int timeout )` loop. Replace its platform call
(input_context.cpp ~444):

```cpp
next_action = inp_mngr.get_input_event( preferred_keyboard_mode );
```
with
```cpp
next_action = voxel_ipc::get_input_event_or_platform( inp_mngr, preferred_keyboard_mode, timeout );
```

plus `#include "voxel_ipc/voxel_input.h"` at the top of
input_context.cpp. The wrapper (voxel_input.cpp, game-header-guarded)
is exactly `mgr.get_input_event( mode )` when the frontend is not
requested; when it is, queued engine input returns first and platform
input is polled in 50 ms slices (caller timeout semantics preserved)
so engine input wakes a game blocked in `getch()`. Conversion is
`to_input_event` (voxel_input.h documents the wire key space and why
printable/named keys emit `keyboard_char` while keypad keys emit
`keyboard_code`; mouse_pos passes through in display-buffer pixels,
as the SDL backend stores them — curses cell conversion is a named
gap there). Direct `inp_mngr.get_input_event()` callers
(animation.cpp, debug.cpp, keybindings UI in input.cpp) bypass the
hook — named gap.

## H7 — `src/trap.cpp`: trap registry accessor (3 lines)

`trap_factory` is file-local to trap.cpp and upstream exposes no public
`get_all()` for traps in the pinned source (verified 2026-11-15). The
real adapter's trap TileDefs need one, so the fork adds, next to
`trap_factory` in trap.cpp + a declaration in trap.h:

```cpp
const std::vector<trap> &get_all_traps_for_voxel() { return trap_factory.get_all(); }
```

This is the ONLY upstream-file logic addition beyond one-line hooks,
and it exists because the alternative (inventing an accessor that
already exists) was checked and does not.

## H8 — `src/mapdata.cpp`: connect-group name mirror (1 line + include)

`connect_group::load` (mapdata.cpp:355 in the pinned source) is the
one place where a group's name and its bitset index are both known:
`get_connect_group` maps name -> group, and upstream has no
index -> name lookup (verified 2026-11-15). The real adapter's
`connect_group_table()` needs the names, so the fork mirrors them
at load. Add the include at the top of mapdata.cpp:

```cpp
#include "voxel_ipc/voxel_refs.h"
```

and one line in `connect_group::load`, after the NUM_TERCONN
overflow check, before `ter_connects_map[...] = result;`:

```cpp
voxel_ipc::record_connect_group_name( static_cast<int>( result.index ), result.id.str() );
```

Unlike H3–H6 this line is NOT gated on `--frontend=ipc`: group
loading happens during data init, and the mirror is inert data
(a name table nothing reads unless the frontend runs). An index
the mirror never recorded still exports as the stable placeholder
`group_<index>` — the indices themselves come from the game's own
bitsets and are exact with or without H8.

## H9 — `src/ui_manager.cpp`: UI publish at redraw tail (1 line + include)

F0 fork Modern-UI publish (plan 2026-12-29 §2.3, D2=A grid capture,
D3=B Classic fallback). The tail of `ui_adaptor::redraw_invalidated()`,
after `imclient->end_frame()`, is the one point every adaptor redraw
passes through — menus, chargen tabs, and the text/number popups that
call `redraw_invalidated()` directly and would bypass a
`ui_manager::redraw()` hook. At that point curses cells are staged
into `newscr` and the ImGui frame has ended into its ncurses windows,
so the composited grid capture (`voxel_ui_capture.cpp`, `mvwin_wch`
readback) reads the finished frame. Add the include at the top of
ui_manager.cpp:

```cpp
#include "voxel_ipc/voxel_hooks.h"
```

and one line after `imgui_frame_started = false;` at the tail of
`redraw_invalidated()` (ui_manager.cpp:473-474 on 0.I-1):

```cpp
voxel_ipc::hook_ui_redraw( static_cast<int>( ui_stack.size() ) ); // cdda-voxel H9
```

`ui_stack` is file-static in ui_manager.cpp, so its depth rides along
(menu_active input; F1's surface registry + phase replaced the F0
depth>1 heuristic for the pre-world phase, in-world keeps it until F5).
No-op unless UI publish is enabled (HelloAck capabilities
`ui-publish-v1` + `ui-shm-v1` and `UiStyleRequest.ui_publish`, or
`CDDA_VOXEL_UI_PUBLISH=1`): capture never runs while the toggle is
off (default OFF). Applied by `tools/fork-apply/apply_fork.py` as the
H9 include + H9 redraw tail anchored edits.

## H10 — `src/main_menu.h` + `src/main_menu.cpp`: main-menu snapshot (declaration + 1 line)

F1 fork Modern-UI publish (plan 2026-12-29 §5 F1). The plan budgeted
F1 **zero** new hooks; this is the justified overrun, named in the F1
report: `sel1`/`sel2`/`sel_line`, the tab/sub-item vectors, MOTD/
credits and the tip are private members of a `main_menu` object local
to `main.cpp`, and upstream exposes no accessor — the builder state is
unreachable from our TUs without a hook (shadowing input events to
reconstruct it would duplicate upstream's transition logic and drift
silently). The smallest legitimate seam is a member function defined
in our TU:

```cpp
// src/main_menu.h, after opening_screen() declaration:
// cdda-voxel H10: register the Modern main-menu snapshot
// (defined in voxel_ipc/voxel_ui_main_menu_game.cpp).
void voxel_publish_snapshot( int sel_line ) const;

// src/main_menu.cpp, first line of print_menu():
voxel_publish_snapshot( sel_line ); // cdda-voxel H10
```

`print_menu` runs on every main-menu redraw (including beneath a
sub-flow, where the registry's depth gate keeps it unpublished), so
the registered snapshot is always current when H9 publishes at the
redraw tail. The member early-outs unless `--frontend ipc` was
requested; with UI publish toggled off it registers an internal
snapshot only (no wire traffic, no shm), so idle-connect and
toggle-on seat the Modern menu without a keypress redraw. Applied by
`tools/fork-apply/apply_fork.py` as the H10 declaration + H10
print_menu call anchored edits.

## H11 — `src/worldfactory.h` + `src/worldfactory.cpp`: world snapshots (declarations + 2 lines)

F2 fork Modern-UI publish (plan 2026-12-29 §5 F2). The plan
assumed `pick_world` was uilist-shaped and budgeted F2's
hooks for prompts only; on 0.I-1 both `pick_world` and
`show_worldgen_basic` are bespoke curses loops with state in
function locals (`sel`/`selpage`/`world_names`;
`sel_opt`/`worldname`/`wg_sliders`/`wg_slevels`/
`custom_opts`) and no accessor — the H10 shape again, and
the justified F2 hook-budget overrun named in the F2 report.
F4 still owns the generic uilist choke point; it would not
have covered either surface.

```cpp
// src/worldfactory.h, private section after show_worldgen_basic:
// cdda-voxel H11: register the Modern pick-world /
// worldgen snapshots (defined in
// voxel_ipc/voxel_ui_world_game.cpp).
void voxel_publish_pick_world( int sel, int selpage,
                               const std::vector<std::string> &world_names,
                               int page_size ) const;
void voxel_publish_worldgen_basic( const WORLD *world, int sel_opt,
                                   const std::string &worldname,
                                   const std::vector<option_slider_id> &wg_sliders,
                                   const std::vector<int> &wg_slevels,
                                   bool custom_opts, bool noname ) const;

// src/worldfactory.cpp, end of pick_world's on_redraw lambda:
voxel_publish_pick_world( sel, static_cast<int>( selpage ),
                          world_names, iContentHeight ); // cdda-voxel H11
// end of show_worldgen_basic's on_redraw lambda:
voxel_publish_worldgen_basic( world, sel_opt, worldname, wg_sliders,
                              wg_slevels, custom_opts, noname ); // cdda-voxel H11
```

Registration inside `on_redraw` lands before the H9 redraw
tail publishes the same frame. Members early-out unless
`--frontend ipc` was requested; toggle-off registration is
internal only. Applied by `tools/fork-apply/apply_fork.py`
as the H11 declarations + two call anchored edits.

## H12 — `src/popup.h` + `src/popup.cpp`: query_popup snapshot (declaration + 1 line)

F2 generic prompt publish. **Renumbering:** the plan called
this H10 and the string popup H11; F1 took H10 for the
main-menu snapshot and H11 above is the world surfaces, so
plan H10 → H12, plan H11 → H13, and downstream plan hooks
shift by the same +2 (F3 point-pool accessor plan H12 →
H14; F4 uilist plan H13 → H15). `query_yn`/`query_ynq`/
`popup` all funnel through `query_popup::query_once`, so
one seam publishes every generic prompt:

```cpp
// src/popup.h, after query() declaration:
// cdda-voxel H12: register the Modern prompt snapshot
// (defined in voxel_ipc/voxel_ui_prompt_game.cpp).
void voxel_publish_snapshot( int keyboard_cursor ) const;

// src/popup.cpp, first line of query_once's loop:
voxel_publish_snapshot( impl->keyboard_selected_option ); // cdda-voxel H12
```

The impl keyboard cursor rides along because
`query_popup_impl` is popup.cpp-local and `cur` goes stale
after Left/Right. `static_popup` never calls `query_once`
(loading/wait popups stay grid fallback, named remainder).

## H13 — string/number popup snapshots (2 declarations + 3 lines)

F2 text-entry publish (plan H11, renumbered per H12).
Both string impls plus the number popup, which shares the
`input_popup` base member; `query_int` rides the curses
string popup with `only_digits`. One call in each query
loop before redraw, so the buffer republishes per
keystroke at the H9 tail:

```cpp
// src/string_input_popup.h, after query_string declaration:
void voxel_publish_snapshot( const std::string &buffer, bool modal ) const;
// src/string_input_popup.cpp, query_string loop before redraw:
voxel_publish_snapshot( ret.str(), ui != nullptr ); // cdda-voxel H13
// src/input_popup.h, after cancelled() declaration:
void voxel_publish_snapshot( const std::string &text, bool numeric ) const;
// src/input_popup.cpp, string_input_popup_imgui::query loop:
voxel_publish_snapshot( text, false ); // cdda-voxel H13
// src/input_popup.cpp, number_input_popup<T>::query loop:
voxel_publish_snapshot( std::to_string( value ), true ); // cdda-voxel H13
```

Only modal curses popups publish (`ui != nullptr`);
embedded custom-window editors stay grid fallback (named
remainder). Totals after F2: H1–H13 + B1–B4, 58 anchored
edits / 30 upstream files (recounted in the F2 report).

### H6 amendment (F2, module TU only — no new anchored edit)

Injected engine input must also feed ImGui: platform input
does so inside `input_manager::get_input_event`
(`ncurses_def.cpp`: `imclient->process_input`; SDL:
`process_cata_input` + SDL text events), which the H6
wrapper bypasses. Without it, ImGui text fields
(`string_input_popup_imgui`, e.g. world-name entry) never
see typed characters — `handle_input` consumes them as
unregistered keys and the buffer never changes. The H6
wrapper in `voxel_input.cpp` now feeds each injected event
to `imclient` exactly as the platform path does
(`process_input` on TUI; `process_cata_input` +
`AddInputCharactersUTF8` otherwise).

## H14 — chargen snapshots + point-pool accessor (13 edits)

F3 chargen publish (plan §5 F3; plan H12, renumbered per
H10–H13). Chargen state is `set_*` function locals
(cursor, filtered/sorted display lists, filter string)
over the live avatar + scenario global, and the point
pools are file-static free functions in
`newcharacter.cpp` — neither is reachable without a hook.
Edits, all anchored exact-string via `tools/fork-apply`:

- `src/avatar.h`: `avatar::voxel_publish_chargen(...)`
  member declaration (definition in
  `voxel_ui_chargen_game.cpp`, which is what grants
  legitimate access to avatar/scenario/defs) plus free
  `voxel_chargen_pool_facts` / `voxel_chargen_skill_cost`
  accessor declarations.
- `src/newcharacter.cpp`: accessor definitions over the
  file-static pool functions (`pools_to_string`,
  `multi_pool`, `point_pool_total`, `points_used_total`,
  `has_unspent_points`, `skill_increment_cost`) — fork
  code never recomputes pool arithmetic (plan AD:
  recomputation drifts silently, accessor fails loudly);
  plus one snapshot call at the head of each tab's
  `on_redraw` lambda (POINTS/SCENARIO/PROFESSION/
  BACKGROUND/STATS/TRAITS/SKILLS/DESCRIPTION), passing
  the tab's display-list ids verbatim so ordering/filter/
  sort cannot drift from the curses list. Registration
  lands before the H9 redraw tail publishes.
- `src/uilist.h` + `src/uilist.cpp`: scoped sub-picker
  snapshot in the `uilist::query` loop. The definition
  registers the `chargen-picker` surface ONLY while a
  chargen surface is registered (trait variants, gender/
  outfit/blood/start-location/city pickers, and MA style
  in `avatar::initialize`); every other uilist stays
  Classic grid fallback until F4 generic uilist.

Members early-out unless `--frontend ipc` was requested;
with publish toggled off snapshots only register
internally (no wire traffic, no shm). Totals after F3:
H1–H14 + B1–B4, 71 anchored edits / 34 upstream files
(recounted in the F3 report).
