//! Z-level cutaway selection (gate test 2.8).
//!
//! Game z-levels run `GAME_Z_MIN..=GAME_Z_MAX` (-10..=+10, 21 levels,
//! plan Appendix A). The cutaway decides which game z-levels are drawn for
//! a given player z. Selection is pure data — no indices into fixed-size
//! arrays — so the extremes cannot go out of range.
//!
//! On top of the level selection sits the CONDITIONAL cutaway
//! (Joey's rule, 2026-11-30, decisions D1–D5 all A): within the
//! levels the selection keeps, a building's roof is cut only if
//! the player can see inside that building or is inside it —
//! see [`roof_cut_columns`]. The level selection itself (and
//! explicit capture cutaways, D5=A) is unchanged.

use std::collections::{HashSet, VecDeque};

pub const GAME_Z_MIN: i32 = -10;
pub const GAME_Z_MAX: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutawayMode {
    /// Hide everything above `player_z + extra` (extra >= 0).
    HideAbove(i32),
    /// Show only the player's floor and the one above it.
    FloorPlusOne,
    /// Fade roofs: same layer selection as HideAbove(0) for walls/floors;
    /// roof slabs on the player's own level are rendered faded by the
    /// renderer (a material choice, not a layer choice).
    FadeRoof,
    /// Show every level (spectator / map overview).
    All,
}

impl CutawayMode {
    /// The set of visible game z-levels for `player_z`, always clamped to
    /// the valid game range and sorted ascending. `player_z` itself is
    /// clamped first, so out-of-range input is safe.
    pub fn visible_levels(&self, player_z: i32) -> Vec<i32> {
        let pz = player_z.clamp(GAME_Z_MIN, GAME_Z_MAX);
        let top = match *self {
            CutawayMode::HideAbove(extra) => pz.saturating_add(extra.max(0)),
            CutawayMode::FloorPlusOne => pz.saturating_add(1),
            CutawayMode::FadeRoof => pz,
            CutawayMode::All => GAME_Z_MAX,
        }
        .min(GAME_Z_MAX);
        (GAME_Z_MIN..=top).collect()
    }

    pub fn is_visible(&self, player_z: i32, level_z: i32) -> bool {
        level_z >= GAME_Z_MIN
            && level_z <= GAME_Z_MAX
            && self.visible_levels(player_z).contains(&level_z)
    }
}

/// The conditional cutaway (Joey's rule, 2026-11-30, D1=A /
/// D2=A / D4=A; sight mechanism revised to option A on
/// Joey's call later the same day — see below): the `(x, y)`
/// tile columns whose roof — the level directly above the
/// player's z — is cut this frame.
///
/// A "building" is a 4-connected component of enclosed tiles
/// at the player's z: tiles the game marks NOT outside
/// (`TileLight.outside == false` — the `is_outside &&
/// !is_roofed` conjunction the wire carries, judged by the
/// game, D4=A). A component qualifies when
///
/// - the player's own tile is in it (the player is inside), or
/// - any of its INTERIOR-DEEP tiles is in `seen_interior`:
///   the set of enclosed tiles the player can currently see
///   INTO, supplied by the caller.
///
/// Interior-deep is what "inside" means, precisely: the
/// enclosed set includes the building's shell (the wall
/// ring, windows, doors), and seeing the shell — a wall's
/// or a window's outer face — is not seeing inside. A
/// qualifying tile must be enclosed and surrounded on all
/// four sides by enclosed tiles: a tile of the room itself
/// (its floor).
///
/// The sight set's mechanism (option A, Joey 2026-11-30):
/// D1=A originally read "the game's own lit/seen grid
/// decides". The sign-off captures proved that grid cannot
/// carry the distinction on real snapshots — measured
/// identical (interior lit=LOW, seen=255) with the player
/// behind the house, at its window, and inside it, because
/// the sim's `seen` follows its lightmap/flood, not a
/// directional line-of-sight; and the grid's `occluding`
/// flag is a fake-id default predicate that reads all-true
/// on real def ids. So the caller computes the sight set by
/// player line-of-sight over the defs' own transparency
/// flags (the game's mapdata: TRANSPARENT/TRANSLUCENT —
/// the same flags the sim's own visibility uses), through
/// openings, at the player's z. Remembered tiles play no
/// part: the set is computed from the player's current
/// position only.
///
/// The whole qualifying component's columns are returned
/// (D2=A: a footprint's roof comes off as a unit, the vehicle
/// roof rule's shape). The caller clears the roof level's
/// blocks over exactly these columns. Walls at the player's
/// own level are the wall cutaway's separate derivation
/// ([`wall_cut_columns`], Joey 2026-12-24, superseding the
/// 2026-11-25 roof-only rule). Tiles the grid does not cover
/// at the player's z are not enclosed, so a grid with no data
/// at that z qualifies nothing here; the wire scene's
/// no-`outside[]` fallback lives with its caller, not here.
pub fn roof_cut_columns(
    grid: &lighting::LightGrid,
    player: [i32; 3],
    seen_interior: &HashSet<[i32; 2]>,
) -> HashSet<[i32; 2]> {
    let pz = player[2];
    let mut interior: HashSet<[i32; 2]> = HashSet::new();
    for (pos, t) in grid.iter_tiles() {
        if pos[2] != pz || t.outside {
            continue;
        }
        interior.insert([pos[0], pos[1]]);
    }
    // Interior-deep filter over the caller's sight set: a
    // seen tile on the shell's inner edge (a window, a floor
    // tile in a breached wall's opening) is not yet "inside"
    // — keep only seen tiles surrounded on all four sides by
    // enclosed tiles.
    let mut visible: HashSet<[i32; 2]> = seen_interior
        .iter()
        .copied()
        .filter(|xy| interior.contains(xy))
        .collect();
    visible.retain(|xy| {
        [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .iter()
            .all(|d| interior.contains(&[xy[0] + d[0], xy[1] + d[1]]))
    });
    let mut cuts = HashSet::new();
    let mut assigned: HashSet<[i32; 2]> = HashSet::new();
    for start in interior.iter().copied() {
        if assigned.contains(&start) {
            continue;
        }
        // Flood one building component (4-connectivity: a
        // diagonal touch through a wall corner is not a
        // connection).
        let mut comp: Vec<[i32; 2]> = Vec::new();
        let mut queue = VecDeque::from([start]);
        assigned.insert(start);
        let mut qualifies = false;
        while let Some(xy) = queue.pop_front() {
            comp.push(xy);
            if xy == [player[0], player[1]] || visible.contains(&xy) {
                qualifies = true;
            }
            for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let n = [xy[0] + d[0], xy[1] + d[1]];
                if interior.contains(&n) && assigned.insert(n) {
                    queue.push_back(n);
                }
            }
        }
        if qualifies {
            cuts.extend(comp);
        }
    }
    cuts
}

/// Mutable cutaway state for the windowed app: current mode + player z,
/// stepped with PgUp/PgDn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutawayState {
    pub mode: CutawayMode,
    pub player_z: i32,
}

impl Default for CutawayState {
    fn default() -> Self {
        Self {
            mode: CutawayMode::HideAbove(1),
            player_z: 0,
        }
    }
}

impl CutawayState {
    pub fn step_up(&mut self) {
        self.player_z = (self.player_z + 1).min(GAME_Z_MAX);
    }
    pub fn step_down(&mut self) {
        self.player_z = (self.player_z - 1).max(GAME_Z_MIN);
    }
    pub fn visible_levels(&self) -> Vec<i32> {
        self.mode.visible_levels(self.player_z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_2_8_hide_above() {
        let vis = CutawayMode::HideAbove(1).visible_levels(0);
        assert_eq!(vis.first(), Some(&GAME_Z_MIN));
        assert_eq!(vis.last(), Some(&1));
        assert_eq!(vis.len(), 12); // -10..=1
        assert!(!CutawayMode::HideAbove(0).is_visible(0, 1));
        assert!(CutawayMode::HideAbove(0).is_visible(0, 0));
        assert!(CutawayMode::HideAbove(0).is_visible(0, -10));
    }

    #[test]
    fn test_2_8_extremes_no_index_errors() {
        for mode in [
            CutawayMode::HideAbove(0),
            CutawayMode::HideAbove(5),
            CutawayMode::FloorPlusOne,
            CutawayMode::FadeRoof,
            CutawayMode::All,
        ] {
            for pz in [GAME_Z_MIN, GAME_Z_MAX, -100, 100, 0] {
                let vis = mode.visible_levels(pz);
                assert!(!vis.is_empty(), "{mode:?} at {pz}");
                assert!(vis.iter().all(|z| (GAME_Z_MIN..=GAME_Z_MAX).contains(z)));
                let mut sorted = vis.clone();
                sorted.sort_unstable();
                assert_eq!(vis, sorted);
            }
        }
        // At the very bottom, HideAbove(0) shows exactly one level.
        assert_eq!(
            CutawayMode::HideAbove(0).visible_levels(GAME_Z_MIN),
            vec![GAME_Z_MIN]
        );
        // At the very top, everything is at or below the player.
        assert_eq!(
            CutawayMode::HideAbove(0).visible_levels(GAME_Z_MAX).len(),
            21
        );
        assert_eq!(CutawayMode::All.visible_levels(-3).len(), 21);
        assert_eq!(
            CutawayMode::FloorPlusOne.visible_levels(GAME_Z_MAX).len(),
            21
        );
        assert_eq!(CutawayMode::FloorPlusOne.visible_levels(0).last(), Some(&1));
    }

    /// Two 3x3 enclosed blobs at (0..=2, 0..=2) and
    /// (6..=8, 0..=2) in a 10x4 grid at z 0; everything else
    /// outside. Each blob is a building: its perimeter is the
    /// shell — occluding and Visible from the street (seeing
    /// a wall is not seeing inside) — and its centre tile is
    /// the room's floor, unseen (BLANK) unless a mark says
    /// otherwise. `marks` overrides individual tiles.
    fn two_building_grid(marks: &[([i32; 3], lighting::TileLight)]) -> lighting::LightGrid {
        let mut g = lighting::LightGrid::filled(
            [0, 0, 0],
            [10, 4, 1],
            lighting::TileLight::new(proto::LitLevel::LIT, 255).outside(true),
        );
        for y in 0..=2 {
            for x in (0..=2).chain(6..=8) {
                let centre = (x == 1 || x == 7) && y == 1;
                let t = if centre {
                    lighting::TileLight::new(proto::LitLevel::BLANK, 0).outside(false)
                } else {
                    lighting::TileLight::new(proto::LitLevel::LIT, 255)
                        .outside(false)
                        .occluding(true)
                };
                g.set(x, y, 0, t);
            }
        }
        for (pos, t) in marks {
            g.set(pos[0], pos[1], pos[2], *t);
        }
        g
    }

    #[test]
    fn conditional_cut_inside_and_visible_only() {
        use std::collections::HashSet;
        let g = two_building_grid(&[]);
        let none: HashSet<[i32; 2]> = HashSet::new();

        // Player inside building 1: only its columns are cut,
        // no sight set needed.
        let cuts = roof_cut_columns(&g, [1, 1, 0], &none);
        assert_eq!(cuts.len(), 9);
        assert!(cuts.contains(&[0, 0]) && cuts.contains(&[2, 2]));
        assert!(!cuts.contains(&[6, 0]));

        // Player outside both, sight set empty: no cut — the
        // grid's own Visible marks (both shells are lit
        // Visible in this fixture) do NOT qualify a building;
        // sight is the caller's LOS set, nothing else.
        let cuts = roof_cut_columns(&g, [4, 3, 0], &none);
        assert!(cuts.is_empty(), "no sight, no cut: {cuts:?}");

        // The caller sees into building 2's centre tile (its
        // room's floor, interior-deep): building 2 is cut
        // whole, from outside (D1=A / D2=A).
        let seen: HashSet<[i32; 2]> = [[7, 1]].into_iter().collect();
        let cuts = roof_cut_columns(&g, [4, 3, 0], &seen);
        assert_eq!(cuts.len(), 9);
        assert!(cuts.contains(&[6, 0]) && cuts.contains(&[8, 2]));
        assert!(!cuts.contains(&[0, 0]));

        // A seen SHELL tile (building 2's corner) is not
        // interior-deep: no cut. Seeing the shell is not
        // seeing inside.
        let seen: HashSet<[i32; 2]> = [[6, 0]].into_iter().collect();
        assert!(roof_cut_columns(&g, [4, 3, 0], &seen).is_empty());

        // A sight set at another z does not count.
        let seen: HashSet<[i32; 2]> = [[7, 1]].into_iter().collect();
        assert!(roof_cut_columns(&g, [4, 3, 1], &seen).is_empty());
    }

    #[test]
    fn test_2_8_state_stepping_clamps() {
        let mut s = CutawayState {
            mode: CutawayMode::HideAbove(0),
            player_z: GAME_Z_MAX,
        };
        s.step_up();
        assert_eq!(s.player_z, GAME_Z_MAX);
        s.player_z = GAME_Z_MIN;
        s.step_down();
        assert_eq!(s.player_z, GAME_Z_MIN);
        s.step_up();
        assert_eq!(s.visible_levels(), vec![GAME_Z_MIN, GAME_Z_MIN + 1]);
    }
}

/// Wall cutaway (Joey, 2026-12-24, D1–D7 all A): the
/// camera-facing walls of the room(s) the player is in (or
/// peeks into from adjacent) stub to their bottom block, the
/// far walls stand — Project Zomboid's room shape (§8 of the
/// plan), camera-relative because our camera orbits (D1).
///
/// Inputs are tile sets at the player's z, derived by the
/// caller from the snapshot + defs (the same split as
/// [`roof_cut_columns`]' sight set):
/// - `enclosed`: not-outside tiles (the component space);
/// - `boundary`: wall/door/window terrain tiles — room
///   segmentation boundaries (an open door is boundary, so it
///   does not merge rooms);
/// - `opaque`: boundary tiles whose terrain is not
///   TRANSPARENT/TRANSLUCENT — used for the exposed-face
///   test. Cut candidates are ALL boundary
///   tiles: windows/glass/open doors in a cut run stub with
///   the wall (Joey 2026-12-24 — a full-height window in a
///   stubbed run reads as a broken wall, not as glass);
///   D5: furniture never cuts, it is not terrain boundary;
/// - `seen_interior`: enclosed tiles the player's LOS reaches
///   (the roof rule's sight set).
#[derive(Debug, Clone, Default)]
pub struct WallCutInputs {
    pub enclosed: HashSet<[i32; 2]>,
    pub boundary: HashSet<[i32; 2]>,
    pub opaque: HashSet<[i32; 2]>,
    pub seen_interior: HashSet<[i32; 2]>,
    pub player: [i32; 3],
}

/// Grid-space direction from the follow target toward the
/// camera eye, as cardinal signs, for an orbit yaw. Grid is
/// x east / y south, world is (x, z, -y), eye offset is
/// (sin yaw, ·, cos yaw) in world — so grid eye direction is
/// (sin yaw, -cos yaw): yaw 45 = NE [1, -1] (the default
/// view's foreground is the north+east runs), yaw 225 = SW.
pub fn eye_dir_for_yaw(yaw_deg: f32) -> [i32; 2] {
    let yaw = if yaw_deg.is_finite() { yaw_deg } else { 45.0 }.to_radians();
    let sign = |v: f32| {
        if v > 1e-6 {
            1
        } else if v < -1e-6 {
            -1
        } else {
            0
        }
    };
    [sign(yaw.sin()), sign(-yaw.cos())]
}

/// [`eye_dir_for_yaw`] with quadrant hysteresis: a component
/// keeps its previous sign until the yaw is ~5 degrees past
/// the cardinal boundary, so orbiting across a boundary does
/// not flip the cut set back and forth (each flip is a scene
/// rebuild). A zero previous component takes the raw sign.
pub fn eye_dir_hysteresis(yaw_deg: f32, prev: [i32; 2]) -> [i32; 2] {
    let yaw = if yaw_deg.is_finite() { yaw_deg } else { 45.0 }.to_radians();
    let raw = [yaw.sin(), -yaw.cos()];
    let deadband = 5.0f32.to_radians().sin();
    let mut out = [0; 2];
    for i in 0..2 {
        out[i] = if raw[i].abs() < deadband && prev[i] != 0 {
            prev[i]
        } else if raw[i] > 1e-6 {
            1
        } else if raw[i] < -1e-6 {
            -1
        } else {
            0
        };
    }
    out
}

/// The wall columns to stub for eye direction `eye` (cardinal
/// signs toward the camera). A component (4-connected
/// enclosed tiles, as the roof rule) qualifies when the
/// player is inside it, or adjacent to it (Chebyshev <= 1)
/// with LOS into it — the PZ peek (D3); sight from farther
/// away cuts the roof only, never walls, and the cursor
/// plays no part. Inside a qualifying component, rooms are
/// flood-filled over enclosed non-boundary tiles; marked
/// rooms are the player's room (rooms adjacent to the player
/// tile when they stand in a doorway) plus rooms containing
/// a seen-interior tile. Classification is by ROOM SIDE,
/// not by a plane through the player (Joey 2026-12-24,
/// PZ whole runs): a boundary tile adjacent to a marked
/// room cuts iff it sits on a camera-facing side of that
/// room — the direction from the room tile to the wall
/// aligns with the eye quadrant (NE eye: the room's north
/// and east sides stub corner to corner, south and west
/// stand) — wherever the player stands in the room. The
/// previous player-diagonal plane truncated a run's far
/// end when the player stood off-centre. Junction corners
/// (diagonal to the room, where a cut run meets a standing
/// run) stub with the cut run; no corner posts. A boundary
/// tile NOT adjacent to a marked room is an intervening
/// wall: it cuts only with an exposed face toward the
/// camera and a marked room tile within three intervening
/// tiles behind it away from the camera (the PZ depth
/// rule — cuts through a shallow intervening room, not a
/// deep one; D4). Standing-side walls are adjacent to the
/// marked room, so the depth path can never take them via
/// their camera-exposed inner face.
pub fn wall_cut_columns(inputs: &WallCutInputs, eye: [i32; 2]) -> HashSet<[i32; 2]> {
    let player_xy = [inputs.player[0], inputs.player[1]];
    let mut cuts = HashSet::new();
    if eye == [0, 0] || inputs.enclosed.is_empty() {
        return cuts;
    }
    // Components of enclosed tiles.
    let mut assigned: HashSet<[i32; 2]> = HashSet::new();
    for start in inputs.enclosed.iter().copied() {
        if assigned.contains(&start) {
            continue;
        }
        let mut comp: HashSet<[i32; 2]> = HashSet::new();
        let mut queue = VecDeque::from([start]);
        assigned.insert(start);
        while let Some(xy) = queue.pop_front() {
            comp.insert(xy);
            for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let n = [xy[0] + d[0], xy[1] + d[1]];
                if inputs.enclosed.contains(&n) && assigned.insert(n) {
                    queue.push_back(n);
                }
            }
        }
        let inside = comp.contains(&player_xy);
        let seen_here: Vec<[i32; 2]> = inputs
            .seen_interior
            .iter()
            .copied()
            .filter(|xy| comp.contains(xy) && !inputs.boundary.contains(xy))
            .collect();
        let adjacent = comp.iter().any(|xy| {
            (xy[0] - player_xy[0]).abs() <= 1 && (xy[1] - player_xy[1]).abs() <= 1
        });
        if !inside && !(adjacent && !seen_here.is_empty()) {
            continue;
        }
        // Rooms: flood enclosed non-boundary tiles.
        let room_tiles: HashSet<[i32; 2]> = comp
            .iter()
            .copied()
            .filter(|xy| !inputs.boundary.contains(xy))
            .collect();
        let mut room_of: std::collections::HashMap<[i32; 2], usize> =
            std::collections::HashMap::new();
        let mut rooms: Vec<HashSet<[i32; 2]>> = Vec::new();
        for start in room_tiles.iter().copied() {
            if room_of.contains_key(&start) {
                continue;
            }
            let id = rooms.len();
            let mut room = HashSet::new();
            let mut queue = VecDeque::from([start]);
            room_of.insert(start, id);
            while let Some(xy) = queue.pop_front() {
                room.insert(xy);
                for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                    let n = [xy[0] + d[0], xy[1] + d[1]];
                    if room_tiles.contains(&n) && !room_of.contains_key(&n) {
                        room_of.insert(n, id);
                        queue.push_back(n);
                    }
                }
            }
            rooms.push(room);
        }
        let mut marked: HashSet<usize> = HashSet::new();
        if inside {
            // Player's room, or the rooms around a doorway tile.
            for d in [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]] {
                if let Some(id) = room_of.get(&[player_xy[0] + d[0], player_xy[1] + d[1]]) {
                    marked.insert(*id);
                }
            }
        }
        for xy in &seen_here {
            if let Some(id) = room_of.get(xy) {
                marked.insert(*id);
            }
        }
        if marked.is_empty() {
            continue;
        }
        let marked_tiles: HashSet<[i32; 2]> = marked
            .iter()
            .flat_map(|id| rooms[*id].iter().copied())
            .collect();
        let mut comp_cuts: HashSet<[i32; 2]> = HashSet::new();
        for wall in comp.iter().copied() {
            if !inputs.boundary.contains(&wall) {
                continue;
            }
            // Room-side classification: sides of a marked
            // room this wall sits on (direction room -> wall
            // for each marked neighbour). Camera-facing side
            // cuts whole-run; standing side never cuts.
            let mut adjacent_marked = false;
            let mut camera_side = false;
            for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                if marked_tiles.contains(&[wall[0] - d[0], wall[1] - d[1]]) {
                    adjacent_marked = true;
                    if d[0] * eye[0] > 0 || d[1] * eye[1] > 0 {
                        camera_side = true;
                    }
                }
            }
            if camera_side {
                comp_cuts.insert(wall);
                continue;
            }
            if adjacent_marked {
                // Standing side of a marked room: stands,
                // even though its inner face is exposed to
                // the camera and the room is right behind it.
                continue;
            }
            // Intervening wall (not a marked room's own
            // side): PZ depth rule. Exposed face toward the
            // camera: stepping toward the eye reaches a tile
            // that is not opaque wall. This also keeps
            // partition end tiles standing — they are
            // side-wall tiles whose camera-side neighbour is
            // opaque side wall (T-junction, not a corner).
            let exposed = [[eye[0], 0], [0, eye[1]]].iter().any(|d| {
                (d[0] != 0 || d[1] != 0)
                    && !inputs.opaque.contains(&[wall[0] + d[0], wall[1] + d[1]])
            });
            if !exposed {
                continue;
            }
            // Marked room within 3 tiles behind the wall, in
            // the anti-camera quadrant. Junction corners
            // qualify here: the room lies diagonally inward
            // (one tile of lateral tolerance), so the band
            // runs corner to corner with no posts.
            let behind = marked_tiles.iter().any(|m| {
                let dx = m[0] - wall[0];
                let dy = m[1] - wall[1];
                dx.abs() <= 4
                    && dy.abs() <= 4
                    && (dx != 0 || dy != 0)
                    && (eye[0] == 0 || dx * eye[0] <= 1)
                    && (eye[1] == 0 || dy * eye[1] <= 1)
            });
            if behind {
                comp_cuts.insert(wall);
            }
        }
        // No corner-post exemption (Joey 2026-12-24, reversed
        // same day): junction tiles stub with the run. Posts
        // meant to terminate standing runs read in captures
        // as leftover pieces of the chopped wall at both
        // junctions; the band runs clean corner to corner and
        // standing runs end abruptly (PZ-like).
        cuts.extend(comp_cuts);
    }
    cuts
}
