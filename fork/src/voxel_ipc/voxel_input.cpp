// CDDA Voxel Frontend — Phase 3 input injector. See voxel_input.h for
// the wire key space and the conversion-form rationale.
#include "voxel_input.h"

#include "cdda_ipc_generated.h" // InputT for enqueue (module TU; see voxel_input.h)

#if defined( VOXEL_IPC_HAVE_GAME_INPUT )
#include <algorithm>
#include <chrono>

#include "cata_imgui.h" // TUI macro + cataimgui::client (F2 text entry)
#if !defined( TUI )
#include "imgui/imgui.h" // AddInputCharactersUTF8 (SDL text path)
#endif
#include "input.h" // curses KEY_* constants + keycode::kp_* (game build only)
#include "ui_manager.h" // imclient
#include "voxel_hooks.h" // hook_poll_peer/hook_next_queued_input for the H6 wrapper
#endif

namespace voxel_ipc
{
namespace ipc = cdda::ipc;

namespace
{

// Upstream code values mirrored for the game-agnostic conversion.
// Char codes are the curses constants from src/input.h; keypad codes
// are keycode::kp_* from the same header; mouse codes are MouseInput
// from src/input_enums.h. All are static_asserted against the real
// constants below when building inside the game.
constexpr int kCharEscape = 27;        // KEY_ESCAPE
constexpr int kCharDown = 0x102;       // KEY_DOWN
constexpr int kCharUp = 0x103;         // KEY_UP
constexpr int kCharLeft = 0x104;       // KEY_LEFT
constexpr int kCharRight = 0x105;      // KEY_RIGHT
constexpr int kCharHome = 0x106;       // KEY_HOME
constexpr int kCharBackspace = 0x107;  // KEY_BACKSPACE
constexpr int kCharF0 = 0x108;         // KEY_F0; KEY_F(n) = kCharF0 + n
constexpr int kCharDelete = 0x14A;     // KEY_DC
constexpr int kCharPageDown = 0x152;   // KEY_NPAGE
constexpr int kCharPageUp = 0x153;     // KEY_PPAGE
constexpr int kCharEnd = 0x168;        // KEY_END
constexpr int kCharBackTab = 0x161;    // KEY_BTAB

constexpr int kCodeKeypadDivide = 0x40000054;   // keycode::kp_divide
constexpr int kCodeKeypadMultiply = 0x40000055; // keycode::kp_multiply
constexpr int kCodeKeypadMinus = 0x40000056;    // keycode::kp_minus
constexpr int kCodeKeypadPlus = 0x40000057;     // keycode::kp_plus
constexpr int kCodeKeypad1 = 0x40000059;        // keycode::kp_1 .. kp_9 sequential
constexpr int kCodeKeypad0 = 0x40000062;        // keycode::kp_0
constexpr int kCodeKeypadPeriod = 0x40000063;   // keycode::kp_period

constexpr int kMouseLeftPressed = 1;    // MouseInput::LeftButtonPressed
constexpr int kMouseLeftReleased = 2;   // MouseInput::LeftButtonReleased
constexpr int kMouseRightPressed = 3;   // MouseInput::RightButtonPressed
constexpr int kMouseRightReleased = 4;  // MouseInput::RightButtonReleased
constexpr int kMouseWheelUp = 5;        // MouseInput::ScrollWheelUp
constexpr int kMouseWheelDown = 6;      // MouseInput::ScrollWheelDown
constexpr int kMouseMove = 7;           // MouseInput::Move

#if defined( VOXEL_IPC_HAVE_GAME_INPUT )
static_assert( kCharEscape == KEY_ESCAPE && kCharDown == KEY_DOWN &&
               kCharUp == KEY_UP && kCharLeft == KEY_LEFT &&
               kCharRight == KEY_RIGHT && kCharHome == KEY_HOME &&
               kCharBackspace == KEY_BACKSPACE && kCharF0 == KEY_F0 &&
               kCharDelete == KEY_DC && kCharPageDown == KEY_NPAGE &&
               kCharPageUp == KEY_PPAGE && kCharEnd == KEY_END &&
               kCharBackTab == KEY_BTAB,
               "mirrored curses KEY_* codes drifted from src/input.h" );
static_assert( kCodeKeypadDivide == keycode::kp_divide &&
               kCodeKeypadMultiply == keycode::kp_multiply &&
               kCodeKeypadMinus == keycode::kp_minus &&
               kCodeKeypadPlus == keycode::kp_plus &&
               kCodeKeypad1 == keycode::kp_1 && kCodeKeypad0 == keycode::kp_0 &&
               kCodeKeypadPeriod == keycode::kp_period,
               "mirrored keycode::kp_* codes drifted from src/input.h" );
static_assert( kMouseLeftPressed == static_cast<int>( MouseInput::LeftButtonPressed ) &&
               kMouseLeftReleased == static_cast<int>( MouseInput::LeftButtonReleased ) &&
               kMouseRightPressed == static_cast<int>( MouseInput::RightButtonPressed ) &&
               kMouseRightReleased == static_cast<int>( MouseInput::RightButtonReleased ) &&
               kMouseWheelUp == static_cast<int>( MouseInput::ScrollWheelUp ) &&
               kMouseWheelDown == static_cast<int>( MouseInput::ScrollWheelDown ) &&
               kMouseMove == static_cast<int>( MouseInput::Move ),
               "mirrored MouseInput codes drifted from src/input_enums.h" );
#endif

ConvertedInput char_event( int code )
{
    ConvertedInput c;
    c.type = ConvertedInput::Type::KeyboardChar;
    c.code = code;
    c.has_code = true;
    return c;
}

ConvertedInput keypad_event( int code, uint32_t modifiers )
{
    ConvertedInput c;
    c.type = ConvertedInput::Type::KeyboardCode;
    c.code = code;
    c.has_code = true;
    // keymod_t has ctrl/alt/shift only; meta has no upstream form.
    c.modifiers = modifiers & ( kModShift | kModCtrl | kModAlt );
    return c;
}

ConvertedInput mouse_event( int code, const QueuedInput &q )
{
    ConvertedInput c;
    c.type = ConvertedInput::Type::Mouse;
    c.code = code;
    c.has_code = true;
    c.mouse_x = q.mouse_x;
    c.mouse_y = q.mouse_y;
    return c;
}

// First codepoint of a UTF-8 string, 0 when empty. Malformed lead
// bytes yield the byte itself rather than failing: the wire string
// comes from the engine's text input and is well-formed in practice,
// and SDL's UTF8_getch likewise never errors the event out.
int first_codepoint( const std::string &s )
{
    if( s.empty() ) { return 0; }
    const auto *p = reinterpret_cast<const unsigned char *>( s.data() );
    if( p[0] < 0x80 ) { return p[0]; }
    int len = ( p[0] & 0xE0 ) == 0xC0 ? 2 : ( p[0] & 0xF0 ) == 0xE0 ? 3 :
              ( p[0] & 0xF8 ) == 0xF0 ? 4 : 1;
    if( len == 1 || s.size() < static_cast<size_t>( len ) ) { return p[0]; }
    int cp = p[0] & ( 0x7F >> len );
    for( int i = 1; i < len; ++i ) {
        if( ( p[i] & 0xC0 ) != 0x80 ) { return p[0]; }
        cp = ( cp << 6 ) | ( p[i] & 0x3F );
    }
    return cp;
}

ConvertedInput convert_key( const QueuedInput &q )
{
    if( !q.pressed ) {
        return ConvertedInput{}; // backends emit no event on key release
    }
    const int code = q.code;
    if( code >= 0 && code < 0x1000 ) {
        // Printable scalar (shift already applied by the engine), or a
        // raw control code. Ctrl+letter becomes the control code, as
        // in sdl_keysym_to_curses; other modifiers have no char form.
        if( ( q.modifiers & kModCtrl ) &&
            ( ( code >= 'a' && code <= 'z' ) || ( code >= 'A' && code <= 'Z' ) ) ) {
            const int lower = code >= 'a' ? code : code - 'A' + 'a';
            return char_event( lower - 'a' + 1 );
        }
        ConvertedInput c = char_event( code );
        // F1 smoke root cause: upstream main-menu hotkeys match
        // sInput.text, which the curses/SDL backends fill for
        // printable keys. A text-less Key event never matched,
        // so engine tab clicks (action_keys) were dead live.
        if( code >= 0x20 && code != 0x7F ) {
            if( code < 0x80 ) {
                c.text.push_back( static_cast<char>( code ) );
            } else {
                c.text.push_back( static_cast<char>( 0xC0 | ( code >> 6 ) ) );
                c.text.push_back( static_cast<char>( 0x80 | ( code & 0x3F ) ) );
            }
        }
        return c;
    }
    switch( code ) {
        case kWireKeyEscape: return char_event( kCharEscape );
        case kWireKeyEnter: return char_event( '\n' );
        case kWireKeyTab:
            return char_event( ( q.modifiers & kModShift ) ? kCharBackTab : '\t' );
        case kWireKeyBackspace: return char_event( kCharBackspace );
        case kWireKeyDelete: return char_event( kCharDelete );
        case kWireKeyLeft: return char_event( kCharLeft );
        case kWireKeyRight: return char_event( kCharRight );
        case kWireKeyUp: return char_event( kCharUp );
        case kWireKeyDown: return char_event( kCharDown );
        case kWireKeyHome: return char_event( kCharHome );
        case kWireKeyEnd: return char_event( kCharEnd );
        case kWireKeyPageUp: return char_event( kCharPageUp );
        case kWireKeyPageDown: return char_event( kCharPageDown );
        case kWireKeyKeypadDivide: return keypad_event( kCodeKeypadDivide, q.modifiers );
        case kWireKeyKeypadMultiply: return keypad_event( kCodeKeypadMultiply, q.modifiers );
        case kWireKeyKeypadMinus: return keypad_event( kCodeKeypadMinus, q.modifiers );
        case kWireKeyKeypadPlus: return keypad_event( kCodeKeypadPlus, q.modifiers );
        case kWireKeyKeypadPeriod: return keypad_event( kCodeKeypadPeriod, q.modifiers );
        default: break;
    }
    if( code >= kWireKeyF1 && code < kWireKeyF1 + 12 ) {
        return char_event( kCharF0 + ( code - kWireKeyF1 + 1 ) );
    }
    if( code >= kWireKeyKeypad0 && code < kWireKeyKeypad0 + 10 ) {
        const int digit = code - kWireKeyKeypad0;
        return keypad_event( digit == 0 ? kCodeKeypad0 : kCodeKeypad1 + digit - 1,
                             q.modifiers );
    }
    // kWireKeyInsert and unknown codes: no upstream binding form.
    return ConvertedInput{};
}

} // namespace

ConvertedInput convert_input( const QueuedInput &q )
{
    switch( q.kind ) {
        case QueuedInput::Kind::KeyCode:
            return convert_key( q );
        case QueuedInput::Kind::Char:
            return char_event( q.code );
        case QueuedInput::Kind::Text: {
            ConvertedInput c;
            c.type = ConvertedInput::Type::KeyboardChar;
            c.text = q.text;
            c.code = first_codepoint( q.text );
            c.has_code = !q.text.empty();
            return c;
        }
        case QueuedInput::Kind::MouseButton:
            // Wire buttons: 0=left, 1=middle, 2=right. MouseInput has
            // no middle button (X1/X2 are side buttons), so middle and
            // anything else convert to error.
            if( q.button == 0 ) {
                return mouse_event( q.pressed ? kMouseLeftPressed : kMouseLeftReleased, q );
            }
            if( q.button == 2 ) {
                return mouse_event( q.pressed ? kMouseRightPressed : kMouseRightReleased, q );
            }
            return ConvertedInput{};
        case QueuedInput::Kind::MouseMove:
            return mouse_event( kMouseMove, q );
        case QueuedInput::Kind::Wheel:
            // Wire: positive delta is scroll down (engine convention).
            if( q.wheel_delta > 0 ) { return mouse_event( kMouseWheelDown, q ); }
            if( q.wheel_delta < 0 ) { return mouse_event( kMouseWheelUp, q ); }
            return ConvertedInput{};
    }
    return ConvertedInput{};
}

#if defined( VOXEL_IPC_HAVE_GAME_INPUT )
input_event to_input_event( const QueuedInput &q )
{
    const ConvertedInput c = convert_input( q );
    input_event evt;
    switch( c.type ) {
        case ConvertedInput::Type::Error:
            return evt; // type error, as the SDL backend returns
        case ConvertedInput::Type::KeyboardChar:
            evt.type = input_event_t::keyboard_char;
            break;
        case ConvertedInput::Type::KeyboardCode:
            evt.type = input_event_t::keyboard_code;
            break;
        case ConvertedInput::Type::Mouse:
            evt.type = input_event_t::mouse;
            evt.mouse_pos = point( c.mouse_x, c.mouse_y );
            break;
    }
    if( c.has_code ) {
        evt.sequence.push_back( c.code );
    }
    if( c.modifiers & kModShift ) { evt.modifiers.emplace( keymod_t::shift ); }
    if( c.modifiers & kModCtrl ) { evt.modifiers.emplace( keymod_t::ctrl ); }
    if( c.modifiers & kModAlt ) { evt.modifiers.emplace( keymod_t::alt ); }
    evt.text = c.text;
    return evt;
}

input_event get_input_event_or_platform( input_manager &mgr, keyboard_mode mode,
        int timeout_ms )
{
    if( !hook_frontend_active() ) {
        return mgr.get_input_event( mode );
    }
    const int saved_timeout = mgr.get_timeout();
    const auto deadline = std::chrono::steady_clock::now() +
                          std::chrono::milliseconds( timeout_ms );
    for( ;; ) {
        hook_poll_peer();
        // F0 idle-connect / style / resize / resync: a forced UI
        // republish became pending in the poll above (e.g. the
        // HelloAck just landed while this menu blocks) -- capture
        // the already-drawn grid from newscr and publish it now,
        // without waiting for a keypress redraw (plan §2.3).
        if( hook_ui_force_pending() ) {
            hook_ui_publish_current();
        }
        QueuedInput q;
        while( hook_next_queued_input( q ) ) {
            input_event evt = to_input_event( q );
            if( evt.type != input_event_t::error ) {
                // F2 root cause: platform input feeds ImGui inside
                // input_manager::get_input_event (ncurses_def.cpp
                // imclient->process_input; sdltiles.cpp
                // process_cata_input + SDL text events). Injected
                // events bypass that, so ImGui text fields
                // (string_input_popup_imgui world-name entry)
                // never saw typed characters -- handle_input
                // consumed them as unregistered keys and the
                // buffer never changed. Feed the same event to
                // ImGui exactly as the platform path does.
                if( imclient ) {
#if defined( TUI )
                    imclient->process_input( &evt );
#else
                    imclient->process_cata_input( evt );
                    if( !evt.text.empty() ) {
                        ImGui::GetIO().AddInputCharactersUTF8(
                            evt.text.c_str() );
                    }
#endif
                }
                mgr.set_timeout( saved_timeout );
                return evt;
            }
            // No upstream form (Insert, middle button, release, ...):
            // drop it here rather than returning an error event, which
            // ANY_INPUT contexts would read as a real keypress.
        }
        int slice_ms = 50;
        if( timeout_ms >= 0 ) {
            const auto remaining = std::chrono::duration_cast<std::chrono::milliseconds>(
                                       deadline - std::chrono::steady_clock::now() ).count();
            if( remaining <= 0 ) {
                mgr.set_timeout( saved_timeout );
                input_event evt;
                evt.type = input_event_t::timeout;
                return evt;
            }
            slice_ms = static_cast<int>( std::min<long long>( slice_ms, remaining ) );
        }
        mgr.set_timeout( slice_ms );
        input_event evt = mgr.get_input_event( mode );
        if( evt.type != input_event_t::timeout ) {
            mgr.set_timeout( saved_timeout );
            return evt;
        }
        if( !hook_frontend_active() ) {
            // Peer died while waiting: fall back to plain platform
            // input with the caller's original timeout restored.
            mgr.set_timeout( saved_timeout );
            return mgr.get_input_event( mode );
        }
    }
}
#endif

void InputInjector::enqueue( const ipc::InputT &in )
{
    QueuedInput q;
    q.modifiers = in.modifiers;
    switch( in.kind ) {
        case ipc::InputKind_Key:
            q.kind = QueuedInput::Kind::KeyCode;
            q.code = in.key_code;
            q.pressed = in.pressed;
            break;
        case ipc::InputKind_Text:
            q.kind = QueuedInput::Kind::Text;
            q.text = in.text;
            break;
        case ipc::InputKind_MouseButton:
            q.kind = QueuedInput::Kind::MouseButton;
            q.mouse_x = in.mouse_x;
            q.mouse_y = in.mouse_y;
            q.button = in.button;
            q.pressed = in.pressed;
            break;
        case ipc::InputKind_MouseMove:
            q.kind = QueuedInput::Kind::MouseMove;
            q.mouse_x = in.mouse_x;
            q.mouse_y = in.mouse_y;
            break;
        case ipc::InputKind_Wheel:
            q.kind = QueuedInput::Kind::Wheel;
            q.mouse_x = in.mouse_x;
            q.mouse_y = in.mouse_y;
            q.wheel_delta = in.wheel_delta;
            break;
        case ipc::InputKind_Focus:
            return; // focus is engine-local state; nothing enters the game queue
    }
    queue_.push_back( std::move( q ) );
}

bool InputInjector::next( QueuedInput &out )
{
    if( queue_.empty() ) { return false; }
    out = std::move( queue_.front() );
    queue_.pop_front();
    return true;
}

} // namespace voxel_ipc
