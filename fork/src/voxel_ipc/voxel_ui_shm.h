// CDDA Voxel Frontend -- F0 UI shared-memory store writer + grid
// rasteriser (module TU: no game headers, no FlatBuffers needed).
//
// Byte-exact mirror of the Rust store the engine reads:
//   crates/proto/src/shm.rs        48-byte UiShmHeader, magic
//                                  0x43444155 ("CDAU" LE), fields at
//                                  fixed offsets (see below).
//   crates/ui-share/src/store.rs   double-buffer slots after the
//                                  header: slot = 32-byte slot header
//                                  + stride*height RGBA8 pixels;
//                                  writer fills the inactive slot
//                                  (pixels, then slot header), then
//                                  publishes by rewriting the main
//                                  header (seq bump, buffer flip,
//                                  dirty rect); FNV-1a checksum over
//                                  width/height/stride LE + pixels.
// Any drift here is a torn-frame / checksum rejection engine-side,
// never a silent misread -- keep the two implementations in lockstep.
//
// Backing [AD]: a plain file at <socket>.ui-shm, memory-mapped
// (POSIX mmap / Windows CreateFileMapping+MapViewOfFile behind
// prim-style #ifdefs, mirroring voxel_server.cpp). The Rust store
// itself is positioned file I/O, not mmap, so the file format is
// the contract, not the mapping mechanism. MSYS2/MinGW mapping is
// UNVERIFIED until Joey's PC run (plan §2.2: riskiest portability
// item); POSIX path is exercised by the harness on this VM.
// Writes go through the mapping and are msync/FlushViewOfFile'd on
// publish, mirroring the Rust writer's sync_data() per frame.
//
// Rasteriser [AD -- plan glossed pixel format]: UiGridFrame cells
// -> RGBA8, cell 10x19 px (sim LiberationMono 16px metrics,
// voxel_ui_font.h), image size exactly cols*10 x rows*19 (NOT the
// engine screen size: the grid is the terminal's size, the engine
// scales/composites; UiFrame carries the true dimensions). Every
// cell background is opaque (alpha 255) -- faithful to the curses
// screen, which is the D3=B Classic fallback; terrain-rect
// transparency is F5 HUD work, so with publish on, gameplay frames
// cover the world until then (default OFF; F0 acceptance is the
// main menu). Reverse swaps fg/bg, dim halves fg, bold
// double-strikes, underline draws at cell_h-2 -- sim rasterise_grid
// semantics.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

#include "voxel_ui_font.h"
#include "voxel_ui_types.h"

namespace voxel_ipc
{

inline constexpr uint32_t kUiShmMagic = 0x43444155u; // "CDAU" LE
inline constexpr size_t kUiShmHeaderSize = 48;
inline constexpr size_t kUiSlotHeaderSize = 32;
inline constexpr int kUiCellW = ui_font::kCellW; // 10
inline constexpr int kUiCellH = ui_font::kCellH; // 19

// FNV-1a 64 over width/height/stride (LE u32 each) then pixels --
// crates/ui-share/src/store.rs frame_checksum, byte for byte.
uint64_t ui_frame_checksum( uint32_t width, uint32_t height, uint32_t stride,
                            const uint8_t *pixels, size_t pixel_len );

// Rasterise a grid into tightly-packed RGBA8 (stride = width*4).
// Returns false (out untouched) for an invalid grid. width/height
// receive cols*kUiCellW / rows*kUiCellH.
bool rasterise_ui_grid( const UiGridFrame &grid, std::vector<uint8_t> &out_rgba,
                        uint32_t &width, uint32_t &height );

// One published frame's identity, for the UiFrame notification.
struct UiShmFrameInfo {
    uint8_t buffer_index = 0;
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t stride = 0;
    uint64_t seq = 0;
    int32_t dirty_x = 0;
    int32_t dirty_y = 0;
    int32_t dirty_w = 0;
    int32_t dirty_h = 0;
};

// File-backed double-buffer writer. Geometry is fixed per open();
// a geometry change (terminal resize / engine Resize) is close +
// open at the new size, exactly the Rust store's recreate-on-resize
// (the file is truncated and re-headed, seq restarts at 1 on the
// first write -- the engine reopens on UiFrame geometry change).
class UiShmWriter
{
    public:
        UiShmWriter() = default;
        ~UiShmWriter();
        UiShmWriter( const UiShmWriter & ) = delete;
        UiShmWriter &operator=( const UiShmWriter & ) = delete;

        // Create/truncate `path` and map it at width x height.
        // False on any OS failure (logged to stderr); the caller
        // drops the whole publish triple, mirroring sim world.rs.
        bool open( const std::string &path, uint32_t width, uint32_t height );
        void close();
        bool is_open() const { return map_ != nullptr; }
        uint32_t width() const { return width_; }
        uint32_t height() const { return height_; }
        uint32_t stride() const { return width_ * 4; }
        const std::string &path() const { return path_; }
        uint64_t seq() const { return seq_; }

        // Publish one RGBA8 frame (tight, width*height*4 bytes) as
        // the inactive slot; dirty rect is clamped to the frame.
        // False = nothing published (caller drops the triple and
        // must not send the UiFrame).
        bool write_frame( const uint8_t *rgba, size_t len,
                          int32_t dirty_x, int32_t dirty_y,
                          int32_t dirty_w, int32_t dirty_h,
                          UiShmFrameInfo &info );

    private:
        std::string path_;
        uint32_t width_ = 0;
        uint32_t height_ = 0;
        uint64_t seq_ = 0;
        uint8_t buffer_index_ = 0;
        bool has_frame_ = false;
        size_t map_len_ = 0;
        uint8_t *map_ = nullptr;
        // Opaque OS handles (POSIX fd / Windows HANDLEs as intptr_t,
        // same trick as voxel_server.h keeping windows.h out).
        intptr_t file_handle_ = -1;
        intptr_t mapping_handle_ = -1;
};

} // namespace voxel_ipc
