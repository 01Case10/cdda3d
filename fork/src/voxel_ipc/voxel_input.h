// CDDA Voxel Frontend — Phase 3: input injector.
//
// Engine Input messages (schema) are translated into the game's own
// input path: each queued event is converted by to_input_event() below
// into an `input_event` (src/input_enums.h — type + sequence +
// mouse_pos + text + modifiers) and returned from the same queue that
// `input_manager::get_input_event()` drains, so keybindings, contexts
// and menus work unchanged (recon test 0.7 shape).
//
// Wire key space (crates/ui-share/src/input.rs, the engine's contract):
// printable keys carry their Unicode scalar (shift already applied, so
// 'E' and '{' arrive as themselves); non-printable keys use the
// KEY_* constants >= 0x1000 mirrored below; modifiers are the schema
// bitmask (1 shift, 2 ctrl, 4 alt, 8 meta); mouse buttons are
// 0=left, 1=middle, 2=right; wheel_delta > 0 is scroll down; mouse
// coordinates are display-buffer pixels.
//
// Conversion target form: the game has two keyboard event forms and
// its default bindings split across both (0.I-1 data/raw/keybindings*:
// 499 keyboard_any, 296 keyboard_char-only — shifted symbols and
// uppercase, which only exist as characters — and 365
// keyboard_code-only — keypad keys and shift/ctrl combos). No single
// backend form matches all three, so convert_input() emits, per key,
// the form upstream defines bindings in for that key:
//   - printable scalars and named keys (ESC/RETURN/TAB/arrows/F-keys/
//     ...) -> keyboard_char with the curses code (input.h KEY_*),
//     modifiers empty, exactly as the SDL keychar backend
//     (sdl_keysym_to_curses) and the curses backend produce them.
//     Shift+Tab -> KEY_BTAB and Ctrl+letter -> control code 1..26,
//     again as sdl_keysym_to_curses does; both have keyboard_char
//     bindings (BACKTAB, CTRL+<letter>). Alt/meta have no binding
//     form upstream (no alt bindings exist; keymod_t has no meta)
//     and are dropped, matching the sim, which ignores modifiers
//     except shift-for-BackTab.
//   - keypad keys -> keyboard_code with the keycode::kp_* code and
//     shift/ctrl/alt mapped to keymod_t, as the SDL keycode backend
//     (sdl_keysym_to_keycode_evt) produces them; this is the only
//     form with KEYPAD_* bindings, and it preserves the wire's
//     numpad-vs-main-row distinction. input_context::input_to_action
//     matches type+modifiers+sequence against the binding list with
//     no mode filter, so these match even in a curses/keychar build.
//   - Text -> keyboard_char, sequence = first UTF-8 codepoint,
//     text = the whole string, as SDL_TEXTINPUT produces.
//   - mouse -> input_event_t::mouse with the MouseInput code;
//     mouse_pos passes through in display-buffer pixels, which is
//     what the SDL backend stores (SDL_GetMouseState window pixels;
//     cell conversion happens at consumption, e.g.
//     input_context::get_coordinates_text divides by the scaled font
//     size). NAMED GAP: a curses/TUI build expects mouse_pos in
//     cells (ncurses_def.cpp stores event.x/event.y), and converting
//     pixels to cells needs the display-buffer size and the terminal
//     cell count — the frontend currently discards the HelloAck
//     screen size, so that conversion cannot be done here yet.
//   - anything with no upstream form (Insert, middle button, key
//     release, unknown wire code, wheel_delta 0) -> the default
//     input_event (type error), which is what the SDL backend
//     returns for keys it does not handle; handle_input() loops past
//     it. Wheel magnitude collapses to one ScrollWheel step per
//     event, as upstream has no multi-step form.
#pragma once

#include <cstdint>
#include <deque>
#include <string>

// The game-dependent half (to_input_event) is compiled only when the
// game's headers are on the include path, i.e. inside the fork build.
// The standalone harness has no game headers and tests the
// game-agnostic convert_input() instead; the mirrored constants below
// are static_asserted against the real ones in voxel_input.cpp
// whenever the game headers are present, so they cannot drift.
//
// This header is included by a game TU (input_context.cpp, hook H6),
// so in the game build it must NOT include cdda_ipc_generated.h: the
// generated header needs flatbuffers 24.3.25, whose include guards
// collide with upstream's vendored 1.12.0 that game TUs reach via
// the PCH/units.h (tools/fork-apply/README.md A1). InputT is only
// forward-declared here; enqueue()'s definition includes the
// generated header in voxel_input.cpp, a module TU whose include
// path resolves flatbuffers to the staged 24.3.25 headers.
#if defined( __has_include ) && __has_include( "input_enums.h" )
#define VOXEL_IPC_HAVE_GAME_INPUT 1
#include "input_enums.h"
class input_manager; // input.h; only the H6 wrapper below needs it
namespace cdda::ipc
{
struct InputT;
} // namespace cdda::ipc
#else
#include "cdda_ipc_generated.h"
#endif

namespace voxel_ipc
{

// Game-API-agnostic queued event (convert_input maps it onward).
struct QueuedInput {
    enum class Kind { KeyCode, Char, Text, MouseButton, MouseMove, Wheel } kind = Kind::KeyCode;
    int code = 0;              // wire key code (scalar or kWireKey*) or char32 for Char
    std::string text;          // Text events (UTF-8)
    int mouse_x = 0, mouse_y = 0; // display-buffer pixels
    int button = -1;
    bool pressed = true;       // Key/MouseButton; release converts to error
    int wheel_delta = 0;
    uint32_t modifiers = 0;    // schema bitmask: 1 shift, 2 ctrl, 4 alt, 8 meta
};

// Wire non-printable key codes, mirrored from
// crates/ui-share/src/input.rs (KEY_* constants there).
constexpr int kWireKeyEscape = 0x1001;
constexpr int kWireKeyEnter = 0x1002;
constexpr int kWireKeyTab = 0x1003;
constexpr int kWireKeyBackspace = 0x1004;
constexpr int kWireKeyDelete = 0x1005;
constexpr int kWireKeyInsert = 0x1006;
constexpr int kWireKeyLeft = 0x1010;
constexpr int kWireKeyRight = 0x1011;
constexpr int kWireKeyUp = 0x1012;
constexpr int kWireKeyDown = 0x1013;
constexpr int kWireKeyHome = 0x1014;
constexpr int kWireKeyEnd = 0x1015;
constexpr int kWireKeyPageUp = 0x1016;
constexpr int kWireKeyPageDown = 0x1017;
constexpr int kWireKeyF1 = 0x1101; // F1..F12 are kWireKeyF1 + (n-1)
constexpr int kWireKeyKeypad0 = 0x1200; // keypad 0..9 are kWireKeyKeypad0 + n
constexpr int kWireKeyKeypadDivide = 0x1210;
constexpr int kWireKeyKeypadMultiply = 0x1211;
constexpr int kWireKeyKeypadMinus = 0x1212;
constexpr int kWireKeyKeypadPlus = 0x1213;
constexpr int kWireKeyKeypadPeriod = 0x1214;

// Schema modifier bits (Input.modifiers).
constexpr uint32_t kModShift = 1;
constexpr uint32_t kModCtrl = 2;
constexpr uint32_t kModAlt = 4;
constexpr uint32_t kModMeta = 8;

// Game-agnostic converted event: everything to_input_event() needs to
// build an input_event, with upstream code values mirrored as plain
// ints (curses KEY_* / keycode::kp_* / MouseInput; see the
// static_asserts in voxel_input.cpp).
struct ConvertedInput {
    enum class Type { Error, KeyboardChar, KeyboardCode, Mouse } type = Type::Error;
    int code = 0;          // sequence[0], valid when has_code
    bool has_code = false; // false only for empty Text (SDL shape)
    uint32_t modifiers = 0; // schema bits; nonzero only for KeyboardCode
    std::string text;      // Text events, verbatim UTF-8
    int mouse_x = 0, mouse_y = 0; // display-buffer pixels, Mouse only
};

ConvertedInput convert_input( const QueuedInput &q );

#if defined( VOXEL_IPC_HAVE_GAME_INPUT )
// Hook H6 entry point: build the game's input_event for one queued
// event. Fields the wire does not carry keep the defaults a backend
// leaves: edit empty, edit_refresh false, and mouse_pos (0,0) for
// non-mouse events (the SDL backend leaves the current cursor
// position there; the wire has no cursor position for key events).
input_event to_input_event( const QueuedInput &q );

// Hook H6 entry point, called from input_context::handle_input()'s
// loop in place of inp_mngr.get_input_event( preferred_keyboard_mode )
// (get_raw_input() only returns the next_action this loop sets, so
// this loop is the one site that feeds every menu/context). When the
// frontend is not requested this is exactly
// mgr.get_input_event( mode ). When it is, queued engine input is
// returned first; otherwise platform input is polled with a short
// timeout so engine input arriving while the game blocks in getch()
// still wakes it, preserving the caller's timeout semantics
// (timeout_ms < 0 waits indefinitely, as handle_input's does).
input_event get_input_event_or_platform( input_manager &mgr, keyboard_mode mode,
        int timeout_ms );
#endif

class InputInjector
{
    public:
        // Translate one wire Input into queued game events.
        void enqueue( const cdda::ipc::InputT &in );
        // Queue one already-formed event (F1 menu-action dispatch
        // key translation enqueues synthetic KeyCode events here;
        // they drain through H6 exactly like engine keys).
        void push( QueuedInput q ) { queue_.push_back( std::move( q ) ); }
        bool empty() const { return queue_.empty(); }
        size_t size() const { return queue_.size(); }
        // Pop the next event (the real get_input_event hook calls this).
        bool next( QueuedInput &out );
        void clear() { queue_.clear(); }
    private:
        std::deque<QueuedInput> queue_;
};

} // namespace voxel_ipc
