// CDDA Voxel Frontend -- F0 UI shm writer + rasteriser.
// See voxel_ui_shm.h for the byte-layout contract.
#include "voxel_ui_shm.h"

#include <algorithm>
#include <cstdio>
#include <cstring>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <cerrno>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

namespace voxel_ipc
{
namespace
{

// Little-endian field writes at fixed offsets: the layout is the
// contract (proto::shm), never a struct image, so host endianness
// and padding cannot drift it. Offsets: magic 0, width 4, height 8,
// stride 12, seq 16, dirty_x 24, dirty_y 28, dirty_w 32,
// dirty_h 36, buffer_index 40, pad 41..47.
void put_u32( uint8_t *p, uint32_t v )
{
    p[0] = static_cast<uint8_t>( v );
    p[1] = static_cast<uint8_t>( v >> 8 );
    p[2] = static_cast<uint8_t>( v >> 16 );
    p[3] = static_cast<uint8_t>( v >> 24 );
}
void put_u64( uint8_t *p, uint64_t v )
{
    put_u32( p, static_cast<uint32_t>( v ) );
    put_u32( p + 4, static_cast<uint32_t>( v >> 32 ) );
}
void put_i32( uint8_t *p, int32_t v ) { put_u32( p, static_cast<uint32_t>( v ) ); }

void write_main_header( uint8_t *map, uint32_t w, uint32_t h, uint32_t stride,
                        uint64_t seq, uint8_t buffer_index,
                        int32_t dx, int32_t dy, int32_t dw, int32_t dh )
{
    std::memset( map, 0, kUiShmHeaderSize );
    put_u32( map + 0, kUiShmMagic );
    put_u32( map + 4, w );
    put_u32( map + 8, h );
    put_u32( map + 12, stride );
    put_u64( map + 16, seq );
    put_i32( map + 24, dx );
    put_i32( map + 28, dy );
    put_i32( map + 32, dw );
    put_i32( map + 36, dh );
    map[40] = buffer_index;
}

// Slot header (store.rs slot_header_bytes): seq 0, checksum 8,
// width 16, height 20, stride 24, pad 28..31.
void write_slot_header( uint8_t *p, uint64_t seq, uint64_t checksum,
                        uint32_t w, uint32_t h, uint32_t stride )
{
    std::memset( p, 0, kUiSlotHeaderSize );
    put_u64( p + 0, seq );
    put_u64( p + 8, checksum );
    put_u32( p + 16, w );
    put_u32( p + 20, h );
    put_u32( p + 24, stride );
}

const ui_font::Glyph *find_glyph( uint32_t codepoint )
{
    const ui_font::Glyph *lo = ui_font::kGlyphs;
    const ui_font::Glyph *hi = ui_font::kGlyphs + ui_font::kGlyphCount;
    const ui_font::Glyph *it = std::lower_bound(
        lo, hi, codepoint,
        []( const ui_font::Glyph & g, uint32_t cp ) { return g.codepoint < cp; } );
    if( it != hi && it->codepoint == codepoint ) { return it; }
    return nullptr;
}

uint8_t glyph_coverage( const ui_font::Glyph &g, int x, int y )
{
    const int idx = y * kUiCellW + x;
    const uint8_t packed = g.coverage[idx / 2];
    const uint8_t nibble = ( idx % 2 == 0 ) ? ( packed >> 4 ) : ( packed & 0x0f );
    return static_cast<uint8_t>( nibble * 17 ); // 0..15 -> 0..255
}

void log_error( const char *what, const std::string &path, long long err )
{
    std::fprintf( stderr, "voxel_ipc: ui-shm %s failed for '%s' (error %lld)\n",
                  what, path.c_str(), err );
}

} // namespace

uint64_t ui_frame_checksum( uint32_t width, uint32_t height, uint32_t stride,
                            const uint8_t *pixels, size_t pixel_len )
{
    uint64_t hash = 0xcbf29ce484222325ull;
    auto mix = [&hash]( const uint8_t *p, size_t n ) {
        for( size_t i = 0; i < n; i++ ) {
            hash ^= p[i];
            hash *= 0x100000001b3ull;
        }
    };
    uint8_t b[4];
    put_u32( b, width );  mix( b, 4 );
    put_u32( b, height ); mix( b, 4 );
    put_u32( b, stride ); mix( b, 4 );
    mix( pixels, pixel_len );
    return hash;
}

bool rasterise_ui_grid( const UiGridFrame &grid, std::vector<uint8_t> &out_rgba,
                        uint32_t &width, uint32_t &height )
{
    if( !grid.valid() ) { return false; }
    width = static_cast<uint32_t>( grid.cols * kUiCellW );
    height = static_cast<uint32_t>( grid.rows * kUiCellH );
    out_rgba.assign( static_cast<size_t>( width ) * height * 4, 0 );

    auto pixel = [&]( uint32_t x, uint32_t y ) -> uint8_t * {
        return out_rgba.data() + ( static_cast<size_t>( y ) * width + x ) * 4;
    };

    for( int gy = 0; gy < grid.rows; gy++ ) {
        for( int gx = 0; gx < grid.cols; gx++ ) {
            const UiGridCell &cell =
                grid.cells[static_cast<size_t>( gy ) * grid.cols + gx];
            uint32_t fg = cell.fg_rgb & 0xffffffu;
            uint32_t bg = cell.bg_rgb & 0xffffffu;
            if( cell.attrs & UiAttrReverse ) { std::swap( fg, bg ); }
            if( cell.attrs & UiAttrDim ) {
                fg = ( ( ( fg >> 16 ) & 0xff ) / 2 ) << 16 |
                     ( ( ( fg >> 8 ) & 0xff ) / 2 ) << 8 | ( fg & 0xff ) / 2;
            }
            const uint32_t x0 = static_cast<uint32_t>( gx * kUiCellW );
            const uint32_t y0 = static_cast<uint32_t>( gy * kUiCellH );
            // Pass 1: opaque background.
            for( int yy = 0; yy < kUiCellH; yy++ ) {
                for( int xx = 0; xx < kUiCellW; xx++ ) {
                    uint8_t *p = pixel( x0 + xx, y0 + yy );
                    p[0] = static_cast<uint8_t>( bg >> 16 );
                    p[1] = static_cast<uint8_t>( bg >> 8 );
                    p[2] = static_cast<uint8_t>( bg );
                    p[3] = 255;
                }
            }
            // Underline at cell_h-2, fg, full cell width (sim rule).
            if( cell.attrs & UiAttrUnderline ) {
                const uint32_t uy = y0 + kUiCellH - 2;
                for( int xx = 0; xx < kUiCellW; xx++ ) {
                    uint8_t *p = pixel( x0 + xx, uy );
                    p[0] = static_cast<uint8_t>( fg >> 16 );
                    p[1] = static_cast<uint8_t>( fg >> 8 );
                    p[2] = static_cast<uint8_t>( fg );
                    p[3] = 255;
                }
            }
            if( cell.codepoint == ' ' || cell.codepoint == 0 ) { continue; }
            const ui_font::Glyph *glyph = find_glyph( cell.codepoint );
            if( glyph == nullptr ) { glyph = find_glyph( '?' ); }
            if( glyph == nullptr ) { continue; }
            const bool bold = ( cell.attrs & UiAttrBold ) != 0;
            for( int yy = 0; yy < kUiCellH; yy++ ) {
                for( int xx = 0; xx < kUiCellW; xx++ ) {
                    uint32_t cov = glyph_coverage( *glyph, xx, yy );
                    if( bold && xx > 0 ) {
                        // Double-strike: OR with the bitmap shifted
                        // 1px right (sim FontSet::glyph bold rule).
                        cov = std::max( cov, static_cast<uint32_t>(
                                                 glyph_coverage( *glyph, xx - 1, yy ) ) );
                    }
                    if( cov == 0 ) { continue; }
                    uint8_t *p = pixel( x0 + xx, y0 + yy );
                    const uint32_t fg_ch[3] = { ( fg >> 16 ) & 0xff,
                                                ( fg >> 8 ) & 0xff, fg & 0xff };
                    for( int ch = 0; ch < 3; ch++ ) {
                        p[ch] = static_cast<uint8_t>(
                            ( fg_ch[ch] * cov + p[ch] * ( 255 - cov ) ) / 255 );
                    }
                    p[3] = 255;
                }
            }
        }
    }
    return true;
}

// --- platform mapping primitives (prim-style, voxel_server shape) ---

UiShmWriter::~UiShmWriter() { close(); }

bool UiShmWriter::open( const std::string &path, uint32_t width, uint32_t height )
{
    close();
    if( path.empty() || width == 0 || height == 0 ) { return false; }
    const uint32_t stride = width * 4;
    const size_t total = kUiShmHeaderSize +
                         2 * ( kUiSlotHeaderSize + static_cast<size_t>( stride ) * height );
#if defined(_WIN32)
    // UNVERIFIED on MSYS2/MinGW until the F0 PC spike (plan §5):
    // file-backed mapping, same file the Rust reader opens with
    // positioned I/O. CreateFileA truncates like create_file().
    HANDLE file = ::CreateFileA( path.c_str(), GENERIC_READ | GENERIC_WRITE,
                                 FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                                 CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr );
    if( file == INVALID_HANDLE_VALUE ) {
        log_error( "CreateFileA", path, static_cast<long long>( ::GetLastError() ) );
        return false;
    }
    LARGE_INTEGER size;
    size.QuadPart = static_cast<LONGLONG>( total );
    if( !::SetFilePointerEx( file, size, nullptr, FILE_BEGIN ) ||
        !::SetEndOfFile( file ) ) {
        log_error( "SetEndOfFile", path, static_cast<long long>( ::GetLastError() ) );
        ::CloseHandle( file );
        return false;
    }
    HANDLE mapping = ::CreateFileMappingA( file, nullptr, PAGE_READWRITE,
                                           size.HighPart, size.LowPart, nullptr );
    if( mapping == nullptr ) {
        log_error( "CreateFileMappingA", path, static_cast<long long>( ::GetLastError() ) );
        ::CloseHandle( file );
        return false;
    }
    void *view = ::MapViewOfFile( mapping, FILE_MAP_ALL_ACCESS, 0, 0, total );
    if( view == nullptr ) {
        log_error( "MapViewOfFile", path, static_cast<long long>( ::GetLastError() ) );
        ::CloseHandle( mapping );
        ::CloseHandle( file );
        return false;
    }
    file_handle_ = reinterpret_cast<intptr_t>( file );
    mapping_handle_ = reinterpret_cast<intptr_t>( mapping );
    map_ = static_cast<uint8_t *>( view );
#else
    const int fd = ::open( path.c_str(), O_RDWR | O_CREAT | O_TRUNC, 0644 );
    if( fd < 0 ) {
        log_error( "open", path, errno );
        return false;
    }
    if( ::ftruncate( fd, static_cast<off_t>( total ) ) != 0 ) {
        log_error( "ftruncate", path, errno );
        ::close( fd );
        return false;
    }
    void *view = ::mmap( nullptr, total, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0 );
    if( view == MAP_FAILED ) {
        log_error( "mmap", path, errno );
        ::close( fd );
        return false;
    }
    file_handle_ = fd;
    map_ = static_cast<uint8_t *>( view );
#endif
    path_ = path;
    width_ = width;
    height_ = height;
    map_len_ = total;
    seq_ = 0;
    buffer_index_ = 0;
    has_frame_ = false;
    // Initial header exactly as UiShmHeader::new + create_file:
    // seq 0 (no frame yet), dirty = full frame, buffer 0.
    std::memset( map_, 0, map_len_ );
    write_main_header( map_, width, height, stride, 0, 0,
                       0, 0, static_cast<int32_t>( width ),
                       static_cast<int32_t>( height ) );
#if defined(_WIN32)
    ::FlushViewOfFile( map_, map_len_ );
#else
    ::msync( map_, map_len_, MS_SYNC );
#endif
    return true;
}

void UiShmWriter::close()
{
    if( map_ != nullptr ) {
#if defined(_WIN32)
        ::UnmapViewOfFile( map_ );
#else
        ::munmap( map_, map_len_ );
#endif
        map_ = nullptr;
    }
#if defined(_WIN32)
    if( mapping_handle_ != -1 ) {
        ::CloseHandle( reinterpret_cast<HANDLE>( mapping_handle_ ) );
        mapping_handle_ = -1;
    }
    if( file_handle_ != -1 ) {
        ::CloseHandle( reinterpret_cast<HANDLE>( file_handle_ ) );
        file_handle_ = -1;
    }
#else
    if( file_handle_ != -1 ) {
        ::close( static_cast<int>( file_handle_ ) );
        file_handle_ = -1;
    }
#endif
    map_len_ = 0;
    width_ = height_ = 0;
    seq_ = 0;
    has_frame_ = false;
    // The file itself is left in place (Rust create_file semantics:
    // the next open truncates). Deleting it here would race an
    // engine that still has it open on Windows.
}

bool UiShmWriter::write_frame( const uint8_t *rgba, size_t len,
                               int32_t dirty_x, int32_t dirty_y,
                               int32_t dirty_w, int32_t dirty_h,
                               UiShmFrameInfo &info )
{
    if( map_ == nullptr || rgba == nullptr ) { return false; }
    const uint32_t stride = width_ * 4;
    const size_t needed = static_cast<size_t>( stride ) * height_;
    if( len < needed ) { return false; }
    // store.rs write_frame_with_stride: first frame -> slot 0,
    // afterwards the inactive slot; seq = max(next, header)+1.
    // Single writer, so our seq_ is the header seq.
    const uint8_t target = has_frame_ ? static_cast<uint8_t>( 1 - ( buffer_index_ & 1 ) )
                                      : static_cast<uint8_t>( 0 );
    const uint64_t seq = seq_ + 1;
    const uint64_t checksum = ui_frame_checksum( width_, height_, stride, rgba, needed );
    const size_t slot_size = kUiSlotHeaderSize + needed;
    uint8_t *slot = map_ + kUiShmHeaderSize + static_cast<size_t>( target ) * slot_size;
    // 1) pixels, 2) slot header, 3) main header publishes.
    std::memcpy( slot + kUiSlotHeaderSize, rgba, needed );
    write_slot_header( slot, seq, checksum, width_, height_, stride );
    // DirtyRect::clamped
    int32_t dx = 0, dy = 0, dw = 0, dh = 0;
    if( dirty_w > 0 && dirty_h > 0 ) {
        const int32_t x0 = std::clamp( dirty_x, 0, static_cast<int32_t>( width_ ) );
        const int32_t y0 = std::clamp( dirty_y, 0, static_cast<int32_t>( height_ ) );
        const int32_t x1 = std::clamp( dirty_x + dirty_w, 0, static_cast<int32_t>( width_ ) );
        const int32_t y1 = std::clamp( dirty_y + dirty_h, 0, static_cast<int32_t>( height_ ) );
        dx = x0; dy = y0;
        dw = std::max( x1 - x0, 0 );
        dh = std::max( y1 - y0, 0 );
    }
    write_main_header( map_, width_, height_, stride, seq, target, dx, dy, dw, dh );
#if defined(_WIN32)
    if( !::FlushViewOfFile( map_, map_len_ ) ) {
        log_error( "FlushViewOfFile", path_, static_cast<long long>( ::GetLastError() ) );
        return false;
    }
#else
    if( ::msync( map_, map_len_, MS_SYNC ) != 0 ) {
        log_error( "msync", path_, errno );
        return false;
    }
#endif
    seq_ = seq;
    buffer_index_ = target;
    has_frame_ = true;
    info.buffer_index = target;
    info.width = width_;
    info.height = height_;
    info.stride = stride;
    info.seq = seq;
    info.dirty_x = dx;
    info.dirty_y = dy;
    info.dirty_w = dw;
    info.dirty_h = dh;
    return true;
}

} // namespace voxel_ipc
