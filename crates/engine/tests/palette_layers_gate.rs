//! Texture-array palette gate (fix/texture-layers, 2026-11-30):
//! the PropColorSet synthetic-material scheme must NOT spend
//! one texture-array layer per prop colour. Colours are packed
//! as texels into a bounded number of palette layers (capacity
//! 4096 colours = a 64x64 palette, at most 4 layers at the
//! pack's 32px tile size), and each synthetic material /
//! stamped block carries a packed palette word instead of a
//! plain layer index:
//!
//!   bit  30     : palette flag (bit 31 stays the macro flag)
//!   bits 0..12  : palette first layer (the spec layer the
//!                 palette starts at)
//!   bits 12..30 : global palette slot (the colour's index in
//!                 the set, capped at the 4096 capacity)
//!
//! The sampled layer/texel derive from the slot and the
//! array's tile size: layer = first + slot / (tile*tile),
//! texel = slot % (tile*tile), row-major. Both renderers
//! `textureLoad` that texel at level 0 — a solid colour is
//! LOD-invariant, so the sampled value must be the colour
//! byte-exactly. Colours past the capacity get NO palette
//! entry: they shade through their stamped block's flat
//! colour, which is the same RGB byte-exactly.
//!
//! Pre-fix this gate fails: the old scheme appended one solid
//! layer per colour (3000 colours -> 3000 layers, past every
//! wgpu array-layer limit) and the material entries / block
//! tex_layers were plain layer indices with no palette flag.

use engine::snapshot_world::prop_block_for;
use engine::textures::{extend_texture_spec_with_props, prop_only_spec, PropColorSet};
use treebuild::render::TextureSpec;

const TILE: u32 = 32;
const TEXELS_PER_LAYER: u32 = TILE * TILE;
const CAPACITY: u32 = 4096;
const PALETTE_BIT: u32 = 1 << 30;

/// Deterministic distinct colours: a splitmix-style walk over
/// the RGB cube, deduped by the set itself.
fn colour_set(n: usize) -> PropColorSet {
    let mut set = PropColorSet::new();
    let mut state: u32 = 0x1234_5678;
    while set.len() < n {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let rgb = [
            (state >> 16) as u8,
            (state >> 8) as u8,
            state as u8,
        ];
        set.push(rgb);
    }
    set
}

fn dummy_spec(layers: usize, materials: usize) -> TextureSpec {
    TextureSpec {
        tile_size: TILE,
        layers: (0..layers)
            .map(|_| vec![7u8; (TILE * TILE * 4) as usize])
            .collect(),
        material_layers: vec![[0, 0, 0, 0]; materials],
        macro_size: 0,
        macro_layers: Vec::new(),
        material_macros: Vec::new(),
        material_blends: Vec::new(),
        // Brick-face fields (2026-12-01): the palette path
        // records no axis splits or multitile masks; readers
        // go through `side_split_for`'s fallback.
        material_side_split: Vec::new(),
        material_multitile: Vec::new(),
        material_mask_splits: Vec::new(),
    }
}

/// Decode a palette word the way the shaders do; `None` when
/// the word is not a palette word.
fn decode_word(word: u32) -> Option<(u32, u32)> {
    if word & PALETTE_BIT != 0 && word & (1 << 31) == 0 {
        Some((word & 0xFFF, (word >> 12) & 0x3_FFFF))
    } else {
        None
    }
}

/// The RGBA bytes a palette word samples, read back out of the
/// spec's layer stack — the CPU mirror of the shaders'
/// `textureLoad`.
fn sampled_bytes(spec: &TextureSpec, word: u32) -> [u8; 4] {
    let (first, slot) = decode_word(word).expect("palette word");
    let layer = (first + slot / TEXELS_PER_LAYER) as usize;
    let texel = (slot % TEXELS_PER_LAYER) as usize;
    let bytes = &spec.layers[layer];
    bytes[texel * 4..texel * 4 + 4].try_into().unwrap()
}

#[test]
fn palette_layers_bounded_and_exact_for_3000_colours() {
    let colors = colour_set(3000);
    assert_eq!(colors.len(), 3000);
    let base_id = 4u32;
    let mut spec = dummy_spec(2, base_id as usize);
    let first_layer = spec.layers.len() as u32;
    let n = extend_texture_spec_with_props(&mut spec, &colors, base_id);
    assert_eq!(n, 3000, "every colour under capacity gets an entry");
    // THE bound: 3000 colours pack into ceil(3000/1024) = 3
    // palette layers — not 3000 layers. Total stays far under
    // the 256-layer default wgpu limit.
    assert_eq!(
        spec.layers.len(),
        2 + 3,
        "3000 prop colours must cost 3 palette layers, got {} total layers",
        spec.layers.len()
    );
    assert!(spec.layers.len() <= 256);
    for (i, rgb) in colors.colors().iter().enumerate() {
        let id = base_id as usize + 1 + i;
        let entry = spec.material_layers[id];
        assert_eq!(entry[3], 1, "colour {i} material present");
        assert_eq!(
            entry[0], entry[1],
            "colour {i}: all faces carry the palette word"
        );
        assert_eq!(entry[1], entry[2], "colour {i}: all faces carry the palette word");
        let (first, slot) = decode_word(entry[0])
            .unwrap_or_else(|| panic!("colour {i}: entry {:#x} is not a palette word", entry[0]));
        assert_eq!(first, first_layer, "colour {i}: palette first layer");
        assert_eq!(slot, i as u32, "colour {i}: palette slot is its set index");
        assert_eq!(
            sampled_bytes(&spec, entry[0]),
            [rgb[0], rgb[1], rgb[2], 255],
            "colour {i} samples back byte-exactly"
        );
    }
    // Stamped blocks carry the same word on all four face
    // slots (top, side_x, side_y, bottom since brick-face P1).
    let block_fn = prop_block_for(&colors, base_id, first_layer);
    for (i, rgb) in colors.colors().iter().enumerate().step_by(997) {
        let b = block_fn(*rgb);
        let id = base_id as usize + 1 + i;
        assert_eq!(b.id, base_id + 1 + i as u32);
        assert_eq!(
            b.tex_layers,
            Some([spec.material_layers[id][0]; 4]),
            "colour {i}: block tex_layers are the palette word"
        );
        assert_eq!(
            sampled_bytes(&spec, b.tex_layers.unwrap()[0]),
            [rgb[0], rgb[1], rgb[2], 255],
            "colour {i}: block word samples back byte-exactly"
        );
    }
}

#[test]
fn prop_only_spec_is_palette_packed() {
    let colors = colour_set(3000);
    let spec = prop_only_spec(&colors, 1000);
    assert_eq!(
        spec.layers.len(),
        3,
        "prop-only spec: 3000 colours -> 3 palette layers, got {}",
        spec.layers.len()
    );
    for (i, rgb) in colors.colors().iter().enumerate().step_by(613) {
        let entry = spec.material_layers[1000 + 1 + i];
        assert_eq!(entry[3], 1);
        let (first, slot) = decode_word(entry[0]).expect("palette word");
        assert_eq!(first, 0, "prop-only palette starts at layer 0");
        assert_eq!(slot, i as u32);
        assert_eq!(
            sampled_bytes(&spec, entry[0]),
            [rgb[0], rgb[1], rgb[2], 255],
            "colour {i} samples back byte-exactly"
        );
    }
}

#[test]
fn colours_past_capacity_fall_back_to_exact_flat() {
    let colors = colour_set(5000);
    assert_eq!(colors.len(), 5000);
    let base_id = 4u32;
    let mut spec = dummy_spec(2, base_id as usize);
    let first_layer = spec.layers.len() as u32;
    extend_texture_spec_with_props(&mut spec, &colors, base_id);
    // The layer count is bounded by the CAPACITY, not the
    // colour count: ceil(4096/1024) = 4 palette layers max.
    assert_eq!(
        spec.layers.len(),
        2 + 4,
        "5000 colours must still cost at most 4 palette layers, got {}",
        spec.layers.len()
    );
    // Colour at the capacity edge keeps its palette entry...
    let edge = (CAPACITY - 1) as usize;
    let entry = spec.material_layers[base_id as usize + 1 + edge];
    assert_eq!(entry[3], 1, "colour {edge} (last in capacity) is present");
    assert_eq!(
        sampled_bytes(&spec, entry[0]),
        [
            colors.colors()[edge][0],
            colors.colors()[edge][1],
            colors.colors()[edge][2],
            255
        ],
        "colour {edge} samples back byte-exactly"
    );
    // ...and the first colour past it has NO entry but its
    // stamped block still carries the exact RGB as flat colour
    // under its synthetic id (the renderers' flat path is
    // byte-identical for a solid colour).
    let over = CAPACITY as usize;
    let rgb = colors.colors()[over];
    assert_eq!(
        spec.material_layers[base_id as usize + 1 + over],
        [0, 0, 0, 0],
        "colour {over} (past capacity) has no palette entry"
    );
    let block_fn = prop_block_for(&colors, base_id, first_layer);
    let b = block_fn(rgb);
    assert_eq!(b.id, base_id + 1 + over as u32, "overflow keeps its synthetic id");
    assert_eq!(b.tex_layers, None, "overflow shades flat");
    assert_eq!(
        b.color,
        [
            rgb[0] as f32 / 255.0,
            rgb[1] as f32 / 255.0,
            rgb[2] as f32 / 255.0,
            1.0
        ],
        "overflow flat colour is the exact RGB"
    );
}
