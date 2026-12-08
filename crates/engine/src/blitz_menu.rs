//! Slice 1B retry — Blitz menus in the engine (production home).
//!
//! The document half was proven headlessly in `blitz_options_doc.rs`
//! (step 1); this module is where it lives now that the render half
//! lands. The document builder, the hit-test → sim-input forwarding,
//! and the Vello render onto the engine's own wgpu device all live
//! here, so the test asserts on this code instead of on a copy of it.
//!
//! Device ownership (step 1, answered from the actual sources — see
//! `docs/blitz-slice-1b-go-no-go.md` §8): `anyrender_vello_gpu`'s
//! ready-made `VelloGpuWindowRenderer` always creates its OWN device
//! and cannot take the engine's, so the retry does not use it. The
//! composable pieces it is built from are public and DO take an
//! external device: `VelloGpuScenePainter` + `ImageManager` take
//! `&Device`/`&Queue` (via a `DeviceHandle`, whose fields are
//! public), and `vello_gpu::Renderer::new` + `render` take the
//! engine's device/queue and render into ANY texture view. This
//! module composes those pieces; there is no second device.
//!
//! Blitz is a renderer, not a second rules engine: a click or key
//! in the document drives the SAME sim input the grid menu's
//! equivalent key/click would have sent, on the same rules path,
//! at the same (zero) turn cost.

use blitz_dom::{Document, DocumentConfig};
use blitz_html::HtmlDocument;
use blitz_paint::paint_scene;
use blitz_traits::node_id::NodeId;
use blitz_traits::shell::Viewport;
use proto::{InputKind, InputT};
use sim::ui::{MenuId, MenuStyle, Ui};
use sim::{DefRegistry, World};
use vello_gpu::{RenderOptions, RenderTarget, RenderTargetConfig, Renderer as VelloRenderer};
use wgpu_context::DeviceHandle;

pub const OPTIONS_CSS: &str = include_str!("../assets/menus/options.css");

/// Build the Options document's HTML from the live `Ui` state.
/// Same model as `render_options`: two radios, three override rows,
/// cursor index 0..5 (0 = Modern radio, 1 = Classic radio,
/// 2..4 = Inventory / Crafting / Character overrides).
pub fn options_html(ui: &Ui) -> String {
    let global = ui.menu_style();
    let mark = |style: MenuStyle| if global == style { "(*)" } else { "( )" };
    let sel = |row: usize| if ui.cursor() == row { " selected" } else { "" };
    let overrides: Vec<String> = MenuId::ALL
        .iter()
        .enumerate()
        .map(|(i, menu)| {
            let line = match ui.menu_override(*menu) {
                Some(style) => format!("{}: {}", menu.name(), style.name()),
                None => format!("{}: Default ({})", menu.name(), global.name()),
            };
            format!(
                r#"<div class="override-row{}" id="ov-{}">{}</div>"#,
                sel(i + 2),
                menu.name().to_ascii_lowercase(),
                line
            )
        })
        .collect();
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{OPTIONS_CSS}</style></head>
<body><main id="options">
  <h1>Options / Interface</h1>
  <section id="menu-style"><h2>Menu style</h2>
    <div class="radio{}" id="modern-radio">{} Modern - search, tabs, preview, command palette</div>
    <p class="desc">Same actions as Classic. Nothing removed.</p>
    <div class="radio{}" id="classic-radio">{} Classic - menus exactly as in CDDA 0.I-1</div>
    <p class="desc">Parity layout, hotkeys and footers unchanged.</p>
    <p class="note">Applies immediately. No restart.</p>
  </section>
  <section id="overrides"><h2>Per-menu override:</h2>
{}
  </section>
  <footer>j/k move   Enter: select   t: Settings   Esc: back</footer>
</main></body></html>"#,
        sel(0),
        mark(MenuStyle::Modern),
        sel(1),
        mark(MenuStyle::Classic),
        overrides.join("\n"),
    )
}

/// Build the Options document from live `Ui` state, laid out for a
/// `width` x `height` viewport (the texture it will render into).
/// Styles and layout are resolved before returning.
pub fn build_options_document(ui: &Ui, width: u32, height: u32) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&options_html(ui), config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Drive a live sim world to the Options screen (main menu, `t`
/// Settings tab, Enter on the Options entry) from explicit defs /
/// scene paths. Used by the headless-capture `--blitz-menu` path;
/// the gate test drives the same path from `CARGO_MANIFEST_DIR`.
pub fn open_options_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let mut scene =
        sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.apply_input(&reg, &key_input('t'));
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Options {
        return Err("t + Enter did not open the Options screen".to_string());
    }
    Ok((world, reg))
}

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}

fn enter_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = 0x1002;
    input.pressed = true;
    input
}

/// Resolve the workspace root by walking up from the current exe
/// (then the working directory): the directory holding the
/// workspace `Cargo.toml` this repo belongs to. The headless
/// capture binary uses it to find the sim defs + scenes; the gate
/// test uses `CARGO_MANIFEST_DIR` instead.
pub fn workspace_root() -> Option<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        candidates.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    for start in candidates {
        let mut dir = Some(start.as_path());
        while let Some(d) = dir {
            let manifest = d.join("Cargo.toml");
            if let Ok(text) = std::fs::read_to_string(&manifest) {
                if text.contains("[workspace]") {
                    return Some(d.to_path_buf());
                }
            }
            dir = d.parent();
        }
    }
    None
}

/// Render the named Blitz menu (`"options"` only) from a live sim
/// world into an offscreen texture on `device`, sized `size`.
/// Returns the frame for `CaptureArgs::blitz_ui`.
pub fn render_menu_frame(
    instance: &wgpu::Instance,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    name: &str,
    size: (u32, u32),
) -> Result<crate::frame::BlitzUiFrame, String> {
    if name != "options" {
        return Err(format!("unknown Blitz menu {name:?} (only \"options\")"));
    }
    let root = workspace_root().ok_or("workspace root not found")?;
    let (world, _reg) = open_options_world(
        &root.join("tools/sim-defs/generated/defs.json"),
        &root.join("crates/sim/scenes/parity_lab.toml"),
    )?;
    let mut doc = build_options_document(&world.ui, size.0, size.1);
    let mut renderer = BlitzMenuRenderer::new(instance, adapter, device, queue, size.0, size.1)?;
    renderer.render(&mut doc)?;
    Ok(crate::frame::BlitzUiFrame {
        texture: renderer.texture().clone(),
        // The compositor samples the sRGB view, not the texture's
        // own (linear) format — see BLITZ_TEXTURE_FORMAT.
        view: renderer.srgb_view().clone(),
        size,
    })
}

// ---------------------------------------------------------------------
// Input forwarding: document hit -> the grid menu's own sim input.
// ---------------------------------------------------------------------

/// Document selectors for the five selectable Options rows, in cursor
/// order (0 = Modern radio, 1 = Classic radio, 2..4 = overrides).
pub const OPTIONS_ROW_SELECTORS: [&str; 5] = [
    "#modern-radio",
    "#classic-radio",
    "#ov-inventory",
    "#ov-crafting",
    "#ov-character",
];

/// The grid rows those five rows live on — must match
/// `Ui::OPTIONS_SELECT_ROWS` ([5, 8, 14, 15, 16]). The forwarding layer
/// translates a document hit into the grid click for that row.
pub const OPTIONS_GRID_ROWS: [usize; 5] = [5, 8, 14, 15, 16];

fn mouse_input(x: i32, y: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = x;
    input.mouse_y = y;
    input.pressed = true;
    input
}

/// Map a hit node to the Options row it belongs to. A hit can land on
/// a text node inside the row, so walk up to the row element.
pub fn row_for_node(doc: &HtmlDocument, mut node: NodeId) -> Option<usize> {
    for _ in 0..4 {
        for (i, sel) in OPTIONS_ROW_SELECTORS.iter().enumerate() {
            if doc.query_selector(sel).ok().flatten() == Some(node) {
                return Some(i);
            }
        }
        node = doc.get_node(node)?.parent_node()?.id;
    }
    None
}

/// Hit-test a document point: update `:hover` to the point, then
/// resolve the hit to an Options row index, if it hit one.
pub fn row_at_point(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<usize> {
    doc.set_hover_to(x, y);
    let hit = doc.hit(x, y)?;
    row_for_node(doc, hit.node_id)
}

/// The grid menu's click input for an Options row: the click the grid
/// menu's `apply_options_click` would have received for that row.
pub fn grid_click_input(world: &World, row: usize) -> InputT {
    let layout = world.ui.layout();
    let px = 5 * layout.cell_w as i32;
    let py = OPTIONS_GRID_ROWS[row] as i32 * layout.cell_h as i32 + layout.cell_h as i32 / 2;
    mouse_input(px, py)
}

/// Forward a Blitz click at document point (x, y) to the sim: hover
/// updates, the point hit-tests to an Options row, and the sim
/// receives the grid menu's click input for that row. Returns the
/// row index, or None if the point hit no row. Keyboard events need
/// no mapping — the Options document has no text inputs to consume
/// them, so keys fall through to the sim unchanged on the live path.
pub fn forward_blitz_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
) -> Option<usize> {
    let row = row_at_point(doc, x, y)?;
    let input = grid_click_input(world, row);
    world.apply_input(reg, &input);
    Some(row)
}

// ---------------------------------------------------------------------
// Rendering: the Options document onto the engine's own wgpu device.
// ---------------------------------------------------------------------

/// Format of the Blitz offscreen texture: `Rgba8Unorm` (LINEAR),
/// NOT `Rgba8UnormSrgb`. Vello encodes its scene colors as sRGB
/// 8-bit values and writes them directly (`vello_encoding`
/// `DrawColor`: `convert::<Srgb>().to_rgba8()`), so an sRGB target
/// would encode them a SECOND time — proven by the render test
/// before this fix: the #121218 panel came out (75,75,87), exactly
/// `sRGB_encode(#121218)`. The window renderer does the same
/// (`anyrender_vello_gpu` `DEFAULT_TEXTURE_FORMAT = Rgba8Unorm`).
/// Compositing still goes through the ui-share sRGB path: the
/// texture is created with an `Rgba8UnormSrgb` view format and the
/// compositor samples the sRGB view (`srgb_view`), so the bytes
/// decode exactly as the grid UI's do.
pub const BLITZ_TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The sRGB view format of the Blitz texture, for the compositor.
pub const BLITZ_TEXTURE_SRGB_FORMAT: wgpu::TextureFormat =
    wgpu::TextureFormat::Rgba8UnormSrgb;

/// Renders Blitz documents into an offscreen texture on the engine's
/// own wgpu device/queue. Owns the vello renderer + resources, the
/// recorded scene, the image cache, and the target texture; one
/// instance serves one menu size (rebuild on resize).
pub struct BlitzMenuRenderer {
    renderer: VelloRenderer,
    resources: vello_gpu::Resources,
    scene: vello_gpu::Scene,
    image_cache: anyrender_vello_gpu::ImageCache,
    texture_bindings: anyrender_vello_gpu::ExternalTextures,
    device_handle: DeviceHandle,
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::Texture,
    target_view: wgpu::TextureView,
    /// sRGB reinterpretation of the target, for the compositor:
    /// sampling this view decodes the stored sRGB bytes exactly
    /// as the grid UI's sRGB texture does. Created up front
    /// (the texture declares it in `view_formats`).
    target_srgb_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl BlitzMenuRenderer {
    /// Build on the engine's own device. The `Instance` and `Adapter`
    /// are needed only to fill the `DeviceHandle` the scene painter
    /// carries (it clones the handle out for custom widgets; the
    /// Options screen has none, but the handle is real anyway).
    /// The engine retains them in `GpuState` for this; the headless
    /// capture path has them in `run_capture_async`.
    pub fn new(
        instance: &wgpu::Instance,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 || width > u16::MAX as u32 || height > u16::MAX as u32 {
            return Err(format!("BlitzMenuRenderer: bad size {width}x{height}"));
        }
        let device_handle = DeviceHandle {
            instance: instance.clone(),
            adapter: adapter.clone(),
            device: device.clone(),
            queue: queue.clone(),
        };
        let (renderer, resources) = VelloRenderer::new(
            device,
            queue,
            &RenderTargetConfig {
                format: BLITZ_TEXTURE_FORMAT,
                width: width as u16,
                height: height as u16,
            },
        );
        let depth_view = renderer.create_depth_texture_view(&vello_gpu::RenderSize {
            width: width as u16,
            height: height as u16,
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blitz-menu-texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: BLITZ_TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            // The compositor samples the sRGB view of this linear
            // texture (see BLITZ_TEXTURE_FORMAT).
            view_formats: &[BLITZ_TEXTURE_SRGB_FORMAT],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let target_srgb_view = target.create_view(&wgpu::TextureViewDescriptor {
            label: Some("blitz-menu-texture-srgb-view"),
            format: Some(BLITZ_TEXTURE_SRGB_FORMAT),
            ..Default::default()
        });
        let scene = vello_gpu::Scene::new_with(
            width as u16,
            height as u16,
            vello_gpu::RenderSettings::default().level(),
        );
        Ok(Self {
            renderer,
            resources,
            scene,
            image_cache: anyrender_vello_gpu::ImageCache::default(),
            texture_bindings: anyrender_vello_gpu::ExternalTextures::default(),
            device_handle,
            device: device.clone(),
            queue: queue.clone(),
            target,
            target_view,
            target_srgb_view,
            depth_view,
            width,
            height,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.target
    }

    pub fn texture_view(&self) -> &wgpu::TextureView {
        &self.target_view
    }

    /// The sRGB view of the target, for the compositor (`UiPass`):
    /// sampling it decodes the stored sRGB bytes exactly as the
    /// grid UI's texture does. The linear view is for rendering
    /// and readback only.
    pub fn srgb_view(&self) -> &wgpu::TextureView {
        &self.target_srgb_view
    }

    /// Paint `doc` into the offscreen texture and return its view.
    /// The document's viewport must match this renderer's size (see
    /// `build_options_document`); layout is re-resolved here so a
    /// document rebuilt from flipped state paints flipped.
    pub fn render(
        &mut self,
        doc: &mut HtmlDocument,
    ) -> Result<&wgpu::TextureView, String> {
        doc.resolve_and_settle(0.0, None);
        self.scene.reset();
        {
            let image_manager = anyrender_vello_gpu::ImageManager::new(
                &mut self.resources,
                &self.device,
                &self.queue,
                &mut self.image_cache,
                &mut self.texture_bindings,
            );
            let mut painter = anyrender_vello_gpu::VelloGpuScenePainter::new(
                &mut self.scene,
                image_manager,
                &self.device_handle,
            );
            paint_scene(&mut painter, doc, 1.0, self.width, self.height, 0, 0);
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blitz-menu-encoder"),
            });
        self.renderer
            .render(
                &self.scene,
                &mut self.resources,
                &mut encoder,
                RenderTarget {
                    view: &self.target_view,
                    depth_view: Some(&self.depth_view),
                },
                self.texture_bindings.bindings(),
                RenderOptions::default(),
            )
            .map_err(|e| format!("vello render failed: {e:?}"))?;
        anyrender_vello_gpu::ImageManager::new(
            &mut self.resources,
            &self.device,
            &self.queue,
            &mut self.image_cache,
            &mut self.texture_bindings,
        )
        .finish_frame();
        self.queue.submit([encoder.finish()]);
        Ok(&self.target_view)
    }
}
