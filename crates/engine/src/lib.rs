//! CDDA Voxel Frontend engine (Phase 2 MVP).
//!
//! All testable logic lives in the lib: camera, z-cutaway, fake-data
//! world building/meshing, debug-overlay state, frame pacing, resize
//! decisions, the shared wgpu renderer, and the headless capture mode.
//! The bin is a thin winit/wgpu shell over this lib, and the headless
//! capture path shares `render::Renderer` with the windowed path.

pub mod blend;
pub mod blitz_menu;
pub mod camera;
pub mod capture;
pub mod client;
pub mod crosshair;
pub mod cursor;
pub mod cutaway;
pub mod fog;
pub mod fp_effects;
pub mod fp_live;
pub mod frame;
pub mod fsr;
pub mod frustum;
pub mod fxwire;
pub mod gpu;
pub mod gtao;
pub mod hdr;
pub mod materials;
pub mod overlay;
pub mod render;
pub mod rt;
pub mod scene_policy;
pub mod scene_prep;
pub mod taa;
pub mod shore;
pub mod snapshot_world;
pub mod textures;
pub mod video;
pub mod viewmodel;
pub mod wasd;
pub mod wire;
pub mod world;

/// Every WGSL module the engine and its renderer crates hand
/// to wgpu, composed exactly as the pipelines compose them
/// (derived reactive/soft variants included). The naga gate
/// parses + validates all of them under naga 31
/// (readback-removal Step 1); the HW RT pipeline shader is
/// validated separately in hwrt's gate, and the vendored
/// menu stack's shaders are upstream's.
pub fn all_shader_sources() -> Vec<(&'static str, String)> {
    let mut sources = Vec::new();
    sources.extend(cursor::shader_sources());
    sources.extend(frame::shader_sources());
    sources.extend(fsr::shader_sources());
    sources.extend(fxwire::shader_sources());
    sources.extend(gtao::shader_sources());
    sources.extend(hdr::shader_sources());
    sources.extend(render::shader_sources());
    sources.extend(rt::shader_sources());
    sources.extend(taa::shader_sources());
    sources.extend(treebuild::render::shader_sources());
    sources.extend(fx::passes::shader_sources());
    sources.extend(billboard::render::shader_sources());
    sources.extend(ui_share::compositor::shader_sources());
    sources
}
