//! Block / tile types, flat colors and render-pass classification.

/// Render pass a block belongs to. Meshes are produced separately per pass
/// so the renderer can use different pipeline state (opaque, alpha-tested
/// cutout, blended transparent) per pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pass {
    Opaque = 0,
    Cutout = 1,
    Transparent = 2,
}

impl Pass {
    pub const ALL: [Pass; 3] = [Pass::Opaque, Pass::Cutout, Pass::Transparent];
    pub fn index(self) -> usize {
        self as usize
    }
}

/// One voxel block. `id == 0` is air (no geometry).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub id: u32,
    pub color: [f32; 4],
    pub pass: Pass,
    /// Phase 2f: compact texture-array layer indices
    /// `[top, side_x, side_y, bottom]` for this block's material,
    /// stamped by the engine from the shared texture spec builder
    /// when a scene is textured. `None` = flat color only (the
    /// pre-2f behavior). Because this field is part of `Block`
    /// equality, the greedy mesher's merge key never merges faces
    /// across different layers (gate 2f.1).
    ///
    /// Brick-face plan (2026-12-01): the side entry is split by
    /// face axis — `side_x` for faces whose normal is ±x,
    /// `side_y` for ±y — so a wall face samples the depiction
    /// matching its own orientation (the RT spec carries the
    /// same split in `TextureSpec::material_side_split`).
    /// Non-multitile stamps duplicate one side layer into both.
    pub tex_layers: Option<[u32; 4]>,
}

pub const AIR_ID: u32 = 0;

/// Water-surface marker (terrain item 2 follow-up,
/// 2026-11-23): an opaque block whose colour alpha is
/// exactly this value is a water-surface cell -- the
/// engine stamps it on the top cells of a model whose
/// v2 `models` entry records `surface: "water"`
/// (puddles), and both renderers shade its up faces
/// with the water treatment (specular + fresnel sky
/// sheen) instead of plain diffuse. Alpha is otherwise
/// unused for opaque blocks (flat shading writes 1.0),
/// and the value sits far from 1.0 and from the
/// transparent pass's range, so no existing block can
/// collide with it. The raster shader tests the range
/// (0.30, 0.40); keep the three in sync.
pub const WATER_ALPHA: f32 = 0.35;

/// Wall-cutaway stub marker (Joey 2026-12-24): an opaque
/// block whose colour alpha is exactly this value is the
/// surviving bottom block of a stubbed foreground wall.
/// Both renderers darken its up face (the cut face) so the
/// stub reads as cut wall, not floor slab; the raster stamp
/// also gives its top face the wall's side depiction. Same
/// alpha-marker shape as `WATER_ALPHA`; sky-exposure alpha
/// stamping must skip these blocks or the marker is lost.
pub const CUT_STUB_ALPHA: f32 = 0.55;

/// Card-reader emissive markers (Joey 2026-12-25, B
/// medium glow + true emissive): an opaque block whose
/// colour alpha is exactly one of these is a powered
/// badge-window (1.75) or slot-light (1.85) cell of a
/// card-reader model. Both renderers add an emissive
/// term (albedo x strength, ignoring tile light) so
/// readers pop in dark labs; no halo/bloom. Same
/// alpha-marker shape as `WATER_ALPHA`; sky-exposure
/// alpha stamping must skip these blocks or the marker
/// is lost. Raster shader tests the range (1.70, 1.90)
/// with strength split at 1.80; keep in sync.
// >1 so the sky-factor alpha (0..=1, stamped on plain
// cells) can never collide with the marker.
pub const EMISSIVE_ALPHA: f32 = 1.75;
pub const EMISSIVE_SLOT_ALPHA: f32 = 1.85;

/// Dormant light-source marker (Joey 2026-12-26, live
/// emitters: "It should be emitted from the model. We
/// shouldn't just have a random square"): an opaque
/// block whose colour alpha is exactly this is a
/// depicted light-source voxel (lamp head, shade, lens;
/// voxelizer emissive code 3) whose source is OFF — it
/// shades as ordinary paint in both renderers. When a
/// live emitter seats at its tile, the engine recolours
/// exactly these blocks to the emitter colour at
/// [`SOURCE_ACTIVE_ALPHA`] (x2.2 unlit, the strong
/// emissive strength — assistant default, Joey's call),
/// so the glow is the model's own voxels and a dead lamp
/// stays dark. Sky-exposure alpha stamping and the
/// sky-factor refine must skip this marker or the
/// dormant state is lost.
pub const SOURCE_POTENTIAL_ALPHA: f32 = 1.65;
/// Active light-source marker: the same depicted source
/// voxel recoloured to the emitter colour by
/// `apply_emitter_source_glow`. Distinct from the
/// card-reader slot marker so RT can shade the flat
/// emitter colour instead of the model's palette texel
/// (the depicted glass colour is not the light colour).
/// Raster treats it as the strong emissive strength.
pub const SOURCE_ACTIVE_ALPHA: f32 = 1.95;

/// Translucent model-voxel opacities (flat-quality
/// pass 2 lane A, Joey 2026-12-28): per-palette voxel
/// codes 5/6 in a prop model's `emissive_palette`
/// channel (the code channel, cf. dormant-source code
/// 3) stamp as `Pass::Transparent` cells whose colour
/// alpha is REAL opacity -- the raster transparent
/// pipeline alpha-blends with depth-write off, and
/// treebuild maps the pass to FLAG_TRANSPARENT with
/// this alpha for both RT paths. Code 5 is a water
/// volume (sunken-helicopter WATER_CUBE shell +
/// surface over the opaque wreck); code 6 is glass
/// (windshield panes). Assistant defaults, Joey's
/// call. The raster opaque-marker branches (water
/// 0.30-0.40, cut-stub 0.50-0.60) exclude the
/// transparent pass, so real opacity may sit in
/// those ranges; RT keys on FLAG_TRANSPARENT.
pub const TRANSLUCENT_VOLUME_ALPHA: f32 = 0.34;
pub const TRANSLUCENT_GLASS_ALPHA: f32 = 0.42;

impl Block {
    pub const AIR: Block = Block {
        id: AIR_ID,
        color: [0.0, 0.0, 0.0, 0.0],
        pass: Pass::Transparent,
        tex_layers: None,
    };

    pub fn is_air(self) -> bool {
        self.id == AIR_ID
    }

    /// True for a water-surface cell (see
    /// [`WATER_ALPHA`]).
    pub fn is_cut_stub(self) -> bool {
        self.pass == Pass::Opaque && (self.color[3] - CUT_STUB_ALPHA).abs() < 0.01
    }

    /// Emissive code: 0 none, 1 badge window, 2 slot
    /// light (see [`EMISSIVE_ALPHA`]), 3 dormant light
    /// source, 4 active light source (see
    /// [`SOURCE_POTENTIAL_ALPHA`]).
    pub fn emissive_code(self) -> u8 {
        if self.pass != Pass::Opaque {
            0
        } else if (self.color[3] - EMISSIVE_ALPHA).abs() < 0.01 {
            1
        } else if (self.color[3] - EMISSIVE_SLOT_ALPHA).abs() < 0.01 {
            2
        } else if (self.color[3] - SOURCE_POTENTIAL_ALPHA).abs() < 0.01 {
            3
        } else if (self.color[3] - SOURCE_ACTIVE_ALPHA).abs() < 0.01 {
            4
        } else {
            0
        }
    }

    pub fn is_water_surface(self) -> bool {
        self.pass == Pass::Opaque && (self.color[3] - WATER_ALPHA).abs() < 0.01
    }
}

/// How a game tile fills the blocks of its z-level (see `WorldScale`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileShape {
    /// Fills every block of the z-level (walls, doors, windows).
    Full,
    /// Fills only the bottom slab of the z-level (floors, ground).
    FloorSlab,
    /// Fills only the top slab of the z-level (roofs / ceilings).
    RoofSlab,
}

// Fake-data tile ids used by Phase 2 (the engine's fake house and the
// mesher tests). Real ids arrive with the Phase 1/3 tile-def table; the
// proto adapter will map them onto this same Block representation.
pub const TILE_FLOOR_WOOD: u32 = 1;
pub const TILE_WALL: u32 = 2;
pub const TILE_DOOR: u32 = 3;
pub const TILE_WINDOW: u32 = 4;
pub const TILE_ROOF: u32 = 5;
pub const TILE_GROUND: u32 = 6;
pub const TILE_FENCE: u32 = 7;
pub const TILE_WATER: u32 = 8;
pub const TILE_FOLIAGE: u32 = 9;

/// Flat color + pass for a fake-data tile id. Unknown ids get the classic
/// magenta placeholder (plan §8 fallback) in the opaque pass.
pub fn block_for_tile(id: u32) -> Block {
    let (color, pass) = match id {
        AIR_ID => return Block::AIR,
        TILE_FLOOR_WOOD => ([0.55, 0.38, 0.22, 1.0], Pass::Opaque),
        TILE_WALL => ([0.70, 0.68, 0.62, 1.0], Pass::Opaque),
        TILE_DOOR => ([0.40, 0.25, 0.12, 1.0], Pass::Opaque),
        TILE_WINDOW => ([0.60, 0.80, 0.90, 0.35], Pass::Transparent),
        TILE_ROOF => ([0.50, 0.20, 0.15, 1.0], Pass::Opaque),
        TILE_GROUND => ([0.35, 0.50, 0.25, 1.0], Pass::Opaque),
        TILE_FENCE => ([0.45, 0.33, 0.20, 1.0], Pass::Cutout),
        TILE_WATER => ([0.20, 0.40, 0.80, 0.60], Pass::Transparent),
        TILE_FOLIAGE => ([0.20, 0.45, 0.20, 1.0], Pass::Cutout),
        _ => ([1.0, 0.0, 1.0, 1.0], Pass::Opaque), // unknown id placeholder
    };
    Block {
        id,
        color,
        pass,
        tex_layers: None,
    }
}

/// Shape for a fake-data tile id.
pub fn tile_shape(id: u32) -> TileShape {
    match id {
        // Water is a floor slab: its surface sits at the
        // floor line of its level (matching the real
        // snapshot path, where t_water_dp's voxelizer
        // height is 1). As a full-height tile it stood
        // two blocks proud of the grass -- a fish tank,
        // not a pond (Joey, 2026-11-17).
        TILE_FLOOR_WOOD | TILE_GROUND | TILE_WATER => TileShape::FloorSlab,
        TILE_ROOF => TileShape::RoofSlab,
        _ => TileShape::Full,
    }
}
