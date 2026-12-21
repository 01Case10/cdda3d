#include <algorithm>
// CDDA Voxel Frontend — Phase 3 server/framing. See voxel_server.h.
#include "voxel_server.h"

#include "voxel_types.h"

#include <cstddef>
#include <cstdio>
#include <cstring>

#if defined(_WIN32)
// Winsock AF_UNIX: the same filesystem socket path the engine's
// uds_windows::UnixStream connects to. winsock2.h must precede
// windows.h (and afunix.h needs winsock2.h first); LEAN_AND_MEAN +
// NOMINMAX keep this TU free of the legacy winsock.h and the min/max
// macros. Link: ws2_32 (tools/pc-build/patch_cmake.py wires it).
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <winsock2.h>
#include <afunix.h>
#include <windows.h>
#else
#include <cerrno>
#include <fcntl.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#endif

namespace voxel_ipc
{
namespace ipc = cdda::ipc;

std::vector<uint8_t> frame_message( const ipc::MessageUnion &msg )
{
    flatbuffers::FlatBufferBuilder b;
    ipc::EnvelopeT env;
    env.message = msg;
    auto off = ipc::Envelope::Pack( b, &env );
    ipc::FinishEnvelopeBuffer( b, off );
    const uint32_t len = b.GetSize();
    std::vector<uint8_t> out( 4 + len );
    out[0] = static_cast<uint8_t>( len & 0xff );
    out[1] = static_cast<uint8_t>( ( len >> 8 ) & 0xff );
    out[2] = static_cast<uint8_t>( ( len >> 16 ) & 0xff );
    out[3] = static_cast<uint8_t>( ( len >> 24 ) & 0xff );
    std::memcpy( out.data() + 4, b.GetBufferPointer(), len );
    return out;
}

bool decode_payload( const uint8_t *data, size_t len, ipc::EnvelopeT &out )
{
    if( len < 8 || len > kMaxFrame ) { return false; }
    // Stock verifier does not check the file identifier (Phase 1 finding).
    if( std::memcmp( data + 4, "CDDA", 4 ) != 0 ) { return false; }
    flatbuffers::Verifier v( data, len );
    if( !ipc::VerifyEnvelopeBuffer( v ) ) { return false; }
    const ipc::Envelope *env = ipc::GetEnvelope( data );
    if( env == nullptr || env->message_type() == ipc::Message_NONE ) { return false; }
    env->UnPackTo( &out );
    return true;
}

BoundedOutbox::Push BoundedOutbox::push( std::vector<uint8_t> frame, bool is_delta )
{
    // DroppedDelta means "at least one delta was lost by this push" —
    // either this frame itself, or an older queued delta evicted to make
    // room for it. Either way the receiver now has a seq gap and the
    // caller MUST force a resync (test 3.17 policy); the frame itself is
    // still queued whenever it fits after eviction.
    const uint64_t dropped_before = dropped_;
    if( frame.size() > cap_ ) {
        if( is_delta ) { dropped_++; return Push::DroppedDelta; }
        queue_.clear(); // an oversized control frame still must go out
        bytes_ = 0;
    }
    while( bytes_ + frame.size() > cap_ ) {
        // Evict the oldest delta first; non-deltas are never evicted.
        auto it = std::find_if( queue_.begin(), queue_.end(),
        []( const auto &p ) { return p.second; } );
        if( it == queue_.end() ) {
            if( is_delta ) { dropped_++; return Push::DroppedDelta; }
            break; // control frame: exceed cap rather than lose it
        }
        bytes_ -= it->first.size();
        dropped_++;
        queue_.erase( it );
    }
    bytes_ += frame.size();
    queue_.emplace_back( std::move( frame ), is_delta );
    return dropped_ > dropped_before ? Push::DroppedDelta : Push::Ok;
}

bool BoundedOutbox::pop( std::vector<uint8_t> &out )
{
    if( queue_.empty() ) { return false; }
    out = std::move( queue_.front().first );
    bytes_ -= out.size();
    queue_.pop_front();
    return true;
}

bool SeqTracker::accept_snapshot( uint64_t seq, uint64_t epoch )
{
    if( has_epoch_ && epoch < epoch_ ) { return false; }
    has_epoch_ = true;
    epoch_ = epoch;
    last_seq_ = seq;
    return true;
}

DeltaDecision SeqTracker::observe_delta( uint64_t seq, uint64_t epoch )
{
    if( !has_epoch_ ) { return DeltaDecision::NeedsSnapshot; }
    if( epoch < epoch_ ) { return DeltaDecision::Discard; }       // stale epoch (3.12)
    if( epoch > epoch_ ) { return DeltaDecision::NeedsSnapshot; }
    if( seq <= last_seq_ ) { return DeltaDecision::Discard; }     // duplicate (3.12)
    if( seq == last_seq_ + 1 ) {
        last_seq_ = seq;
        return DeltaDecision::Apply;
    }
    return DeltaDecision::NeedsSnapshot;                          // seq gap (3.11)
}

// ---------------------------------------------------------------------------
// Platform socket primitives: the ONLY platform-specific code in this
// file. Everything above (framing, outbox, SeqTracker) and the Server
// methods below (accept cadence, flush/partial-write policy, inbound
// frame reassembly, EOF semantics) are one shared implementation over
// these primitives, so POSIX and Winsock cannot drift apart.
//
// Primitive contract:
//  - handles are intptr_t; kInvalid (-1) is both POSIX's error fd and
//    Winsock's INVALID_SOCKET bit pattern;
//  - every fallible primitive reports the platform error code through
//    `err` (errno / WSAGetLastError) instead of hiding it;
//  - would_block(err) is the single "try again later" test
//    (EAGAIN/EWOULDBLOCK / WSAEWOULDBLOCK);
//  - sockets handed out by prim_listen/prim_accept are non-blocking.
// ---------------------------------------------------------------------------
namespace
{

constexpr intptr_t kInvalid = -1;

void log_error( const char *what, const std::string &path, int err )
{
    std::fprintf( stderr, "voxel_ipc: %s failed for socket path '%s' (error %d)\n",
                  what, path.c_str(), err );
}

#if defined(_WIN32)

bool prim_startup( int &err )
{
    WSADATA wsa;
    const int rc = ::WSAStartup( MAKEWORD( 2, 2 ), &wsa );
    if( rc != 0 ) {
        err = rc; // WSAStartup returns the error code itself
        return false;
    }
    return true;
}

void prim_shutdown()
{
    ::WSACleanup();
}

bool prim_would_block( int err )
{
    return err == WSAEWOULDBLOCK;
}

int prim_last_error()
{
    return ::WSAGetLastError();
}

void prim_close( intptr_t sock )
{
    ::closesocket( static_cast<SOCKET>( sock ) );
}

void prim_remove_socket_file( const std::string &path )
{
    // Stale socket file from a previous run: bind() refuses an
    // existing AF_UNIX path on Windows exactly as on POSIX. A missing
    // file is the normal case; any other failure is left for bind()
    // to report loudly rather than guessed at here.
    if( !::DeleteFileA( path.c_str() ) ) {
        const DWORD e = ::GetLastError();
        if( e != ERROR_FILE_NOT_FOUND && e != ERROR_PATH_NOT_FOUND ) {
            std::fprintf( stderr,
                          "voxel_ipc: could not remove stale socket file '%s' (error %lu); bind may fail\n",
                          path.c_str(), static_cast<unsigned long>( e ) );
        }
    }
}

bool prim_set_nonblocking( intptr_t sock, int &err )
{
    u_long nonblocking = 1;
    if( ::ioctlsocket( static_cast<SOCKET>( sock ), FIONBIO, &nonblocking ) == SOCKET_ERROR ) {
        err = prim_last_error();
        return false;
    }
    return true;
}

#else // POSIX

bool prim_startup( int & /*err*/ )
{
    return true; // no process-wide socket init on POSIX
}

void prim_shutdown() {}

bool prim_would_block( int err )
{
#if EAGAIN == EWOULDBLOCK
    return err == EAGAIN; // identical on Linux; -Wlogical-op rejects the or-form
#else
    return err == EAGAIN || err == EWOULDBLOCK;
#endif
}

int prim_last_error()
{
    return errno;
}

void prim_close( intptr_t sock )
{
    ::close( static_cast<int>( sock ) );
}

void prim_remove_socket_file( const std::string &path )
{
    ::unlink( path.c_str() );
}

bool prim_set_nonblocking( intptr_t sock, int &err )
{
    const int fd = static_cast<int>( sock );
    const int flags = ::fcntl( fd, F_GETFL, 0 );
    if( flags < 0 || ::fcntl( fd, F_SETFL, flags | O_NONBLOCK ) < 0 ) {
        err = prim_last_error();
        return false;
    }
    return true;
}

#endif

// Create a non-blocking AF_UNIX stream listener bound to `path`.
// Removes a stale socket file first. On failure returns kInvalid and
// sets `err`; a path that cannot fit sun_path is rejected loudly
// (never silently truncated -- a truncated path would bind a
// different socket than the engine connects to).
intptr_t prim_listen( const std::string &path, int &err )
{
    sockaddr_un addr{};
    if( path.empty() || path.size() >= sizeof( addr.sun_path ) ) {
        std::fprintf( stderr,
                      "voxel_ipc: socket path '%s' is %zu chars; AF_UNIX sun_path holds at most %zu -- refusing to truncate\n",
                      path.c_str(), path.size(), sizeof( addr.sun_path ) - 1 );
        err = 0;
        return kInvalid;
    }
    prim_remove_socket_file( path );
#if defined(_WIN32)
    const SOCKET raw = ::socket( AF_UNIX, SOCK_STREAM, 0 );
    if( raw == INVALID_SOCKET ) {
        err = prim_last_error();
        return kInvalid;
    }
    const intptr_t sock = static_cast<intptr_t>( raw );
#else
    const int raw = ::socket( AF_UNIX, SOCK_STREAM, 0 );
    if( raw < 0 ) {
        err = prim_last_error();
        return kInvalid;
    }
    const intptr_t sock = raw;
#endif
    addr.sun_family = AF_UNIX;
    std::memcpy( addr.sun_path, path.c_str(), path.size() + 1 );
#if defined(_WIN32)
    const int bind_rc = ::bind( raw, reinterpret_cast<const sockaddr *>( &addr ),
                                static_cast<int>( sizeof( addr ) ) );
    const int listen_rc = bind_rc == 0 ? ::listen( raw, 1 ) : SOCKET_ERROR;
    if( bind_rc == SOCKET_ERROR || listen_rc == SOCKET_ERROR ) {
#else
    if( ::bind( raw, reinterpret_cast<const sockaddr *>( &addr ), sizeof( addr ) ) < 0 ||
        ::listen( raw, 1 ) < 0 ) {
#endif
        err = prim_last_error();
        prim_close( sock );
        prim_remove_socket_file( path );
        return kInvalid;
    }
    if( !prim_set_nonblocking( sock, err ) ) {
        prim_close( sock );
        prim_remove_socket_file( path );
        return kInvalid;
    }
    return sock;
}

// Non-blocking accept. Returns kInvalid with err set; would_block(err)
// means "no client yet", anything else is a real failure.
intptr_t prim_accept( intptr_t listen_sock, int &err )
{
#if defined(_WIN32)
    const SOCKET raw = ::accept( static_cast<SOCKET>( listen_sock ), nullptr, nullptr );
    if( raw == INVALID_SOCKET ) {
        err = prim_last_error();
        return kInvalid;
    }
    const intptr_t sock = static_cast<intptr_t>( raw );
#else
    const int raw = ::accept( static_cast<int>( listen_sock ), nullptr, nullptr );
    if( raw < 0 ) {
        err = prim_last_error();
        return kInvalid;
    }
    const intptr_t sock = raw;
#endif
    // Do not rely on the accepted socket inheriting the listener's
    // non-blocking mode (Winsock inheritance rules differ from POSIX):
    // set it explicitly on both platforms.
    if( !prim_set_nonblocking( sock, err ) ) {
        prim_close( sock );
        return kInvalid;
    }
    return sock;
}

// Returns bytes sent (>0), or -1 with err set. Never blocks: the
// socket is non-blocking (plus MSG_DONTWAIT on POSIX, as before).
long long prim_send( intptr_t sock, const uint8_t *data, size_t len, int &err )
{
#if defined(_WIN32)
    // Winsock takes an int length; frames are capped at kMaxFrame
    // (32 MiB) by the protocol, so this cannot overflow in practice.
    const int n = ::send( static_cast<SOCKET>( sock ),
                          reinterpret_cast<const char *>( data ),
                          static_cast<int>( len ), 0 );
    if( n == SOCKET_ERROR ) {
        err = prim_last_error();
        return -1;
    }
    return n;
#else
    const ssize_t n = ::send( static_cast<int>( sock ), data, len,
                              MSG_NOSIGNAL | MSG_DONTWAIT );
    if( n < 0 ) {
        err = prim_last_error();
        return -1;
    }
    return static_cast<long long>( n );
#endif
}

// Returns bytes read (>0), 0 on clean EOF (peer closed), or -1 with
// err set (would_block(err) = nothing to read right now).
long long prim_recv( intptr_t sock, uint8_t *data, size_t len, int &err )
{
#if defined(_WIN32)
    const int n = ::recv( static_cast<SOCKET>( sock ),
                          reinterpret_cast<char *>( data ),
                          static_cast<int>( len ), 0 );
    if( n == SOCKET_ERROR ) {
        err = prim_last_error();
        return -1;
    }
    return n;
#else
    const ssize_t n = ::recv( static_cast<int>( sock ), data, len, MSG_DONTWAIT );
    if( n < 0 ) {
        err = prim_last_error();
        return -1;
    }
    return static_cast<long long>( n );
#endif
}

} // namespace

Server::~Server() { close(); }

bool Server::listen_on( const std::string &path )
{
    close(); // re-listen starts from a clean slate (no leaked handles)
    int err = 0;
    if( !prim_startup( err ) ) {
        log_error( "socket startup (WSAStartup)", path, err );
        return false;
    }
    platform_started_ = true;
    listen_sock_ = prim_listen( path, err );
    if( listen_sock_ == kInvalidSocket ) {
        if( err != 0 ) { // err==0: prim_listen already logged (bad path)
            log_error( "listen", path, err );
        }
        prim_shutdown();
        platform_started_ = false;
        return false;
    }
    path_ = path;
    return true;
}

bool Server::accept_client()
{
    if( client_sock_ != kInvalidSocket ) { return true; }
    int err = 0;
    client_sock_ = prim_accept( listen_sock_, err );
    if( client_sock_ == kInvalidSocket ) {
        if( !prim_would_block( err ) ) {
            log_error( "accept", path_, err );
        }
        return false;
    }
    return true;
}

bool Server::flush( BoundedOutbox &outbox )
{
    for( ;; ) {
        if( out_pending_.empty() ) {
            if( !outbox.pop( out_pending_ ) ) { return true; }
            out_sent_ = 0;
        }
        while( out_sent_ < out_pending_.size() ) {
            int err = 0;
            const long long w = prim_send( client_sock_,
                                           out_pending_.data() + out_sent_,
                                           out_pending_.size() - out_sent_, err );
            if( w < 0 ) {
                if( prim_would_block( err ) ) {
                    // Slow consumer: keep the unsent remainder in
                    // out_pending_; the next flush() (send boundary
                    // or input poll) resumes exactly here. The frame
                    // must never be truncated -- the peer's framing
                    // would desync on the partial length prefix.
                    return true;
                }
                return false; // peer gone
            }
            if( w == 0 ) { return false; } // no progress possible: peer gone
            out_sent_ += static_cast<size_t>( w );
        }
        out_pending_.clear();
        out_sent_ = 0;
    }
}

bool Server::poll_input( const std::function<void( const ipc::MessageUnion & )> &cb )
{
    uint8_t buf[16384];
    int err = 0;
    const long long r = prim_recv( client_sock_, buf, sizeof( buf ), err );
    if( r == 0 ) { return false; } // clean EOF == Shutdown (protocol.md)
    if( r < 0 ) { return prim_would_block( err ); }
    inbuf_.insert( inbuf_.end(), buf, buf + r );
    for( ;; ) {
        if( inbuf_.size() < 4 ) { break; }
        const uint32_t len = static_cast<uint32_t>( inbuf_[0] ) |
                             ( static_cast<uint32_t>( inbuf_[1] ) << 8 ) |
                             ( static_cast<uint32_t>( inbuf_[2] ) << 16 ) |
                             ( static_cast<uint32_t>( inbuf_[3] ) << 24 );
        if( len > kMaxFrame ) { return false; } // rejected from prefix alone
        if( inbuf_.size() < 4 + len ) { break; }
        ipc::EnvelopeT env;
        if( !decode_payload( inbuf_.data() + 4, len, env ) ) { return false; }
        cb( env.message );
        inbuf_.erase( inbuf_.begin(), inbuf_.begin() + 4 + len );
    }
    return true;
}

void Server::close()
{
    if( client_sock_ != kInvalidSocket ) {
        prim_close( client_sock_ );
        client_sock_ = kInvalidSocket;
    }
    if( listen_sock_ != kInvalidSocket ) {
        prim_close( listen_sock_ );
        listen_sock_ = kInvalidSocket;
    }
    // Remove the socket file only after closing: on Windows the file
    // is the rendezvous point and must not outlive the listener (the
    // next listen_on would delete it as stale anyway).
    if( !path_.empty() ) {
        prim_remove_socket_file( path_ );
        path_.clear();
    }
    inbuf_.clear();
    out_pending_.clear();
    out_sent_ = 0;
    if( platform_started_ ) {
        prim_shutdown(); // WSACleanup, paired with listen_on's startup
        platform_started_ = false;
    }
}

} // namespace voxel_ipc
