//! Slice 9 — right-click contextual dropdown: the
//! valid-actions query and its execution.
//!
//! Joey (2026-12-09): "right click a tile and open up a
//! drop down with contextual buttons like look pick up bash
//! etc (any action that would be valid for that tile)".
//!
//! `World::tile_actions` is the single source of truth for
//! "valid for that tile": applicable-verbs-only, reusing the
//! sim's existing applicability logic (examine target set,
//! verb eligibility, the fire gate, def transforms) rather
//! than duplicating rules. Only actions the sim actually
//! supports today are listed; what is missing is named in
//! the slice report, never faked (no walk-to/pathfinding
//! entry, no container contents). Vehicle editing slice 6
//! adds Edit vehicle on a vehicle tile in reach — examine
//! `e`'s exact path, cursor on the clicked mount.
//!
//! `World::execute_tile_action` runs each entry through the
//! same rules path and turn cost as its key/menu equivalent:
//! Bash/Open/Close/Attack/Descend/Ascend replay the exact
//! gameplay keys from Gameplay (the palette's shape), Pick
//! up/Drop open the transfer screen preset to the tile,
//! Throw at opens the throw selector preset to the tile
//! (blind-throw shape), Fire at opens targeting with the
//! cursor on the tile, Look opens LookAround on the tile,
//! Examine runs the examine rule. Opening/closing the
//! dropdown itself costs no turn.
//!
//! Modern only: the dropdown opens only when the global
//! style is Modern (same rule as selectors/palette/slice-6
//! menus — no per-menu override row). Classic right-click
//! behaviour is unchanged: the engine's button-2 press and
//! terrain pick are ignored by the sim in Classic Gameplay,
//! exactly as before this slice.

use proto::MessageT;

use crate::defs::{DefRegistry, Kind};
use crate::rules::TARGET_MAX_RANGE;
use crate::ui::{ItemVerb, TileAction, TransferSide, UiState};
use crate::world::World;

impl World {
    /// Every action valid for `tile` right now, in dropdown
    /// order. Empty when the tile does not exist.
    pub fn tile_actions(&self, reg: &DefRegistry, tile: [i32; 3]) -> Vec<TileAction> {
        let Some(player) = self.player_pos() else {
            return Vec::new();
        };
        if self.tile_at(tile).is_none() {
            return Vec::new();
        }
        let dx = tile[0] - player[0];
        let dy = tile[1] - player[1];
        let same_z = tile[2] == player[2];
        let cheb = dx.abs().max(dy.abs());
        let adjacent = same_z && cheb == 1;
        let reach = same_z && cheb <= 1;
        let in_range = same_z && dx * dx + dy * dy <= TARGET_MAX_RANGE * TARGET_MAX_RANGE;
        let own = tile == player;

        let terrain = self.terrain_at(tile).unwrap_or(0);
        let furniture = self.furniture_at(tile).unwrap_or(0);
        let ter_def = reg.def_by_id(Kind::Terrain, terrain);
        let furn_def = if furniture != 0 {
            reg.def_by_id(Kind::Furniture, furniture)
        } else {
            None
        };
        let has_transform = |get: fn(&crate::defs::Def) -> &Option<String>| {
            ter_def.is_some_and(|d| get(d).as_deref().is_some_and(|s| !s.is_empty()))
        };
        let has_flag = |flag: &str| {
            [ter_def, furn_def].into_iter().flatten().any(|d| {
                d.flags.iter().any(|f| f == flag)
            })
        };

        let mut out = vec![TileAction::Look];
        if reach && self.can_examine_at(reg, tile) {
            out.push(TileAction::Examine);
        }
        // Vehicle editing slice 6: a vehicle tile in reach
        // offers Edit vehicle (the seam slice 1 left:
        // `can_examine_at` excludes vehicle tiles, so
        // Examine never appeared for them).
        if reach && self.vehicle_part_at(tile).is_some() {
            out.push(TileAction::EditVehicle);
        }
        if reach && !self.tile_stacks(tile).is_empty() {
            out.push(TileAction::PickUp);
        }
        if reach && !self.carried_items().is_empty() {
            out.push(TileAction::Drop);
        }
        if adjacent && has_transform(|d| &d.open_result) {
            out.push(TileAction::Open);
        }
        if adjacent && has_transform(|d| &d.close_result) {
            out.push(TileAction::Close);
        }
        // Bash validity mirrors `bash_tile` exactly: no
        // creature/vehicle scope, any furniture is a bash
        // target, terrain needs a bash_result.
        if adjacent
            && self.creature_id_at(tile).is_none()
            && self.vehicle_part_at(tile).is_none()
            && (furniture != 0 || has_transform(|d| &d.bash_result))
        {
            out.push(TileAction::Bash);
        }
        if adjacent && self.creature_id_at(tile).is_some() {
            out.push(TileAction::Attack);
        }
        if in_range && !own && !self.verb_eligible(reg, ItemVerb::Throw).is_empty() {
            out.push(TileAction::ThrowAt);
        }
        if in_range && !own && self.wielded_gun_ammo(reg).is_ok() {
            out.push(TileAction::FireAt);
        }
        if own && has_flag("GOES_DOWN") {
            out.push(TileAction::Descend);
        }
        if own && has_flag("GOES_UP") {
            out.push(TileAction::Ascend);
        }
        out
    }

    /// The dropdown header: what the tile is — creature,
    /// else furniture, else terrain (map::name's order, as
    /// examine). Real def names only.
    pub fn tile_title(&self, reg: &DefRegistry, tile: [i32; 3]) -> String {
        if let Some(cid) = self.creature_id_at(tile) {
            if let Some(e) = self.entities.iter().find(|e| e.id == cid) {
                if let Some(d) = reg.def_by_id(Kind::Monster, e.type_def) {
                    if !d.name.is_empty() {
                        return d.name.clone();
                    }
                    return d.string_id.clone();
                }
            }
        }
        // Vehicle editing slice 6: a vehicle tile's header
        // is the vehicle's name (the Edit vehicle entry's
        // target), before furniture/terrain.
        if let Some((vehicle_id, _)) = self.vehicle_part_at(tile) {
            if let Some(v) = self.vehicles.iter().find(|v| v.id == vehicle_id) {
                if !v.name.is_empty() {
                    return v.name.clone();
                }
            }
        }
        let furniture = self.furniture_at(tile).unwrap_or(0);
        if furniture != 0 {
            if let Some(d) = reg.def_by_id(Kind::Furniture, furniture) {
                return if d.name.is_empty() {
                    d.string_id.clone()
                } else {
                    d.name.clone()
                };
            }
        }
        let terrain = self.terrain_at(tile).unwrap_or(0);
        if let Some(d) = reg.def_by_id(Kind::Terrain, terrain) {
            return if d.name.is_empty() {
                d.string_id.clone()
            } else {
                d.name.clone()
            };
        }
        "Tile".to_string()
    }

    /// Open the dropdown on `tile` (Modern Gameplay only —
    /// the caller gates). No turn; one UiFrame.
    pub fn open_context_menu(&mut self, reg: &DefRegistry, tile: [i32; 3]) -> Vec<MessageT> {
        let entries = self.tile_actions(reg, tile);
        if entries.is_empty() {
            return Vec::new();
        }
        let title = self.tile_title(reg, tile);
        let anchor = self.ui.take_pending_context_anchor().unwrap_or((0, 0));
        self.ui.open_context_menu(tile, title, entries, anchor);
        self.ui_flush(reg)
    }

    /// Execute dropdown entry `idx` (grid click / Blitz
    /// click / Enter on the cursor row all land here).
    pub fn execute_context_entry(&mut self, reg: &DefRegistry, idx: usize) -> Vec<MessageT> {
        let Some(&action) = self.ui.context_entries().get(idx) else {
            return Vec::new();
        };
        let tile = self.ui.context_tile();
        self.execute_tile_action(reg, action, tile)
    }

    /// Execute one valid action on `tile` through its key /
    /// menu equivalent's exact path.
    pub fn execute_tile_action(
        &mut self,
        reg: &DefRegistry,
        action: TileAction,
        tile: [i32; 3],
    ) -> Vec<MessageT> {
        let player = self.player_pos();
        // Direction key from the player to an adjacent tile,
        // for the key-replay entries.
        let dir_key = player.and_then(|p| {
            match (tile[0] - p[0], tile[1] - p[1]) {
                (-1, -1) => Some('y'),
                (0, -1) => Some('k'),
                (1, -1) => Some('u'),
                (-1, 0) => Some('h'),
                (1, 0) => Some('l'),
                (-1, 1) => Some('b'),
                (0, 1) => Some('j'),
                (1, 1) => Some('n'),
                _ => None,
            }
        });
        // Replay gameplay keys from Gameplay, exactly as if
        // pressed on the map (the palette's execution shape).
        let replay = |world: &mut World, keys: &[char]| -> Vec<MessageT> {
            world.ui.open(UiState::Gameplay, world.player_pos());
            let mut msgs = Vec::new();
            for &k in keys {
                msgs.extend(world.apply_key(reg, k as i32, 0));
            }
            msgs
        };
        match action {
            TileAction::Look => {
                self.ui.open(UiState::LookAround, player);
                let (lo, hi) = self.look_bounds();
                self.ui.set_look_cursor([
                    tile[0].clamp(lo[0], hi[0]),
                    tile[1].clamp(lo[1], hi[1]),
                    tile[2].clamp(lo[2], hi[2]),
                ]);
                self.ui_flush(reg)
            }
            // Edit vehicle is examine `e` on the vehicle
            // tile: apply_examine's vehicle branch opens
            // VEH_INTERACT with the cursor on that mount.
            // One dispatch path, no duplicated session
            // construction.
            TileAction::Examine | TileAction::EditVehicle => {
                self.ui.open(UiState::Gameplay, player);
                self.apply_examine(reg, tile);
                self.ui_flush(reg)
            }
            TileAction::PickUp => {
                if Some(tile) == player {
                    self.ui.open(UiState::Pickup, player);
                } else {
                    self.ui.open_transfer_at(tile, player, TransferSide::Ground);
                }
                self.ui_flush(reg)
            }
            TileAction::Drop => {
                if Some(tile) == player {
                    self.ui.open(UiState::Drop, player);
                } else {
                    self.ui.open_transfer_at(tile, player, TransferSide::Inventory);
                }
                self.ui_flush(reg)
            }
            TileAction::Open => match dir_key {
                Some(d) => replay(self, &['o', d]),
                None => Vec::new(),
            },
            TileAction::Close => match dir_key {
                Some(d) => replay(self, &['c', d]),
                None => Vec::new(),
            },
            TileAction::Bash => match dir_key {
                Some(d) => replay(self, &['s', d]),
                None => Vec::new(),
            },
            // Bump attack: stepping into the creature's tile.
            TileAction::Attack => match dir_key {
                Some(d) => replay(self, &[d]),
                None => Vec::new(),
            },
            TileAction::ThrowAt => {
                if self.verb_eligible(reg, ItemVerb::Throw).is_empty() {
                    self.ui.open(UiState::Gameplay, player);
                    self.log(ItemVerb::Throw.empty_message());
                    return self.ui_flush(reg);
                }
                self.ui.open_blind_throw(tile, player);
                self.ui_flush(reg)
            }
            TileAction::FireAt => match self.wielded_gun_ammo(reg) {
                Ok(_) => {
                    self.begin_targeting(None, player);
                    self.ui.set_look_cursor(tile);
                    self.ui_flush(reg)
                }
                Err(msg) => {
                    self.ui.open(UiState::Gameplay, player);
                    self.log(msg);
                    self.ui_flush(reg)
                }
            },
            TileAction::Descend => replay(self, &['>']),
            TileAction::Ascend => replay(self, &['<']),
        }
    }
}
