// CDDA Voxel Frontend — Phase 3: REAL game adapter (fork-only).
//
// This translation unit compiles ONLY inside the CDDA fork build: it
// includes the game's own headers and reads state through the query APIs
// verified in docs/hook-points.md. It is deliberately NOT part of the
// standalone harness build (tools/fork-harness uses a mock adapter over
// the same IGameAdapter interface).
//
// Wire-id rule: TileDef.id is the registry int_id value, unique per
// TileKind (the protocol keeps terrain/furniture/trap/field/item arrays
// separate, exactly like the game does). Items have string ids upstream,
// so item wire ids are assigned in sorted string-id order at first use
// and kept in a map shared by tile_defs() and query_tile().
#pragma once

#include <map>
#include <string>

#include "voxel_adapter.h"
#include "voxel_refs.h"

class map;

namespace voxel_ipc
{

class RealAdapter : public IGameAdapter
{
    public:
        explicit RealAdapter( map &here ) : here_( here ) {}

        TileVal query_tile( int x, int y, int z ) override;
        void prepare_visibility( int z ) override;
        bool in_bubble( int x, int y, int z ) const override;
        std::vector<DefVal> tile_defs() override;
        bool defs_ready() const override;
        std::vector<std::string> connect_group_table() override;
        std::vector<EntVal> entities() override;
        std::vector<VehVal> vehicles() override;
        std::vector<MemVal> memory_tiles() override;
        EnvVal environment() override;
        std::vector<EmitterVal> emitters() override;
        std::string game_version() const override;
        std::string tileset_id() const override;

    private:
        uint32_t item_wire_id( const std::string &string_id );
        // mtype/vpart_info have no string_id<T>::id() specialization
        // upstream (it is opt-in per type; using it is a link error).
        // Their wire ids are the index into the factory get_all()
        // vector -- the same value an int_id would carry.
        uint32_t monster_wire_id( const std::string &string_id );
        uint32_t vpart_wire_id( const std::string &string_id );
        // The composed-config fg/bg table (lazy-loaded once from
        // the CDDA_VOXEL_FG_REFS env path; empty when unset).
        const FgBgRefs &fg_bg();
        map &here_;
        std::map<std::string, uint32_t> item_ids_;
        bool item_ids_built_ = false;
        std::map<std::string, uint32_t> monster_ids_;
        std::map<std::string, uint32_t> vpart_ids_;
        FgBgRefs fg_bg_;
        bool fg_bg_loaded_ = false;
};

} // namespace voxel_ipc

// Hook H3/H4 glue (global, one line at each hook site): build the
// ViewSpec from the avatar's bubble position and flush a send
// boundary. No-op unless --frontend=ipc was passed and the frontend
// was enabled. Defined in voxel_real_adapter.cpp (game headers).
void voxel_ipc_hook_send_boundary();
