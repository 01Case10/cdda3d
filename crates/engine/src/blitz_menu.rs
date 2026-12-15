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
use proto::{
    CraftRequirementKind, CraftRequirementsViewT, InputKind, InputT, MenuViewT,
    VideoResolutionT, VideoStateT, WindowMode,
};
use sim::ui::{
    character_encumbrance, body_part_index, CharacterTab, CraftDisplayRow, ItemVerb,
    MenuStyle, SelRow, TransferSide, Ui, INVENTORY_TABS,
};
use sim::{DefRegistry, World};
use vello_gpu::{RenderOptions, RenderTarget, RenderTargetConfig, Renderer as VelloRenderer};
use wgpu_context::DeviceHandle;

pub const OPTIONS_CSS: &str = include_str!("../assets/menus/options.css");
pub const INVENTORY_CSS: &str = include_str!("../assets/menus/inventory.css");
pub const CRAFTING_CSS: &str = include_str!("../assets/menus/crafting.css");
pub const CHARACTER_CSS: &str = include_str!("../assets/menus/character.css");
pub const SELECTORS_CSS: &str = include_str!("../assets/menus/selectors.css");
pub const PALETTE_CSS: &str = include_str!("../assets/menus/palette.css");

/// Escape wire text for the document. Menu labels are sim
/// data, not markup — a label containing `<` must render as
/// text, never as an element.
fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A row label for display: the wire label is the grid line
/// verbatim (the Options radios pad the dash with two
/// spaces for the monospace grid); the document sets it
/// with ordinary typographic spacing, as the in-process
/// template always did.
fn display_label(text: &str) -> String {
    esc(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Build the Options document's HTML from the live `Ui` state.
/// Delegates to the wire form so there is exactly one row
/// model and one template: the in-process document and the
/// live-loop document (built from a decoded `MenuView`, no
/// sim in scope) are byte-identical for the same state —
/// the menu_view_gate asserts it.
pub fn options_html(ui: &Ui) -> String {
    menu_view_html(&ui.options_menu_view())
}

/// Build a menu document's HTML from its `MenuView` payload
/// alone — the live loop's builder (no `sim::World` in
/// scope). The Options template carries the section
/// headings and the "Applies immediately" note; every row's
/// text, mark, detail and selection comes from the payload.
/// Unknown menu ids render title + rows + footer generically
/// (later slices add their templates; a menu the engine
/// cannot template still shows its real rows, never a blank).
pub fn menu_view_html(view: &MenuViewT) -> String {
    let rows = view.rows.as_deref().unwrap_or(&[]);
    let sel = |row: &proto::MenuRowT| if row.selected { " selected" } else { "" };
    let title = esc(view.title.as_deref().unwrap_or(""));
    let footer = esc(view.footer.as_deref().unwrap_or(""));
    // Options template: Menu style radios, per-menu
    // overrides, then the Video section (video options
    // slices 2-3: video-mode / video-resolution after the
    // overrides). Video rows render label + value pill from
    // the payload — checked_text is the engine-confirmed
    // value, `enabled` drives the disabled styling — and
    // clicks resolve through the payload's id/grid_row to
    // the same grid click, so the sim rules path (cycle,
    // request, echo) is shared with Classic. Sections here
    // do not collapse (Menu style / overrides never did),
    // so Video matches them rather than inventing a pattern.
    if view.menu_id.as_deref() == Some("options") && rows.len() >= 5 {
        let row_div = |row: &proto::MenuRowT| {
            format!(
                r#"<div class="override-row{}" id="{}">{}</div>"#,
                sel(row),
                esc(row.id.as_deref().unwrap_or("")),
                display_label(row.label.as_deref().unwrap_or(""))
            )
        };
        let overrides: Vec<String> = rows[2..5].iter().map(row_div).collect();
        // Keep/Revert rows (slice 4) ride after the video
        // rows while a confirm is pending; split them out
        // by id so the Video section keeps its two rows.
        let is_confirm = |row: &proto::MenuRowT| {
            matches!(row.id.as_deref(), Some("video-keep") | Some("video-revert"))
        };
        let video: Vec<String> = rows[5..]
            .iter()
            .filter(|row| !is_confirm(row))
            .map(|row| {
                // The wire label is "Window mode: Windowed";
                // the document sets name and value apart, as
                // it does the radio dash. checked_text is the
                // value half, verbatim from the payload.
                let label = row.label.as_deref().unwrap_or("");
                let name = label.split(": ").next().unwrap_or(label);
                let disabled = if row.enabled { "" } else { " disabled" };
                let detail = row
                    .detail
                    .as_deref()
                    .map(|d| format!(r#"<p class="desc video-desc">{}</p>"#, esc(d)))
                    .unwrap_or_default();
                format!(
                    r#"<div class="video-row{}{}" id="{}"><span class="video-label">{}</span><span class="video-value">{}</span></div>{detail}"#,
                    sel(row),
                    disabled,
                    esc(row.id.as_deref().unwrap_or("")),
                    display_label(name),
                    esc(row.checked_text.as_deref().unwrap_or(""))
                )
            })
            .collect();
        let video_section = if video.is_empty() {
            String::new()
        } else {
            format!(
                "  <section id=\"video\"><h2>Video</h2>\n{}\n  </section>\n",
                video.join("\n")
            )
        };
        // Confirm section (slice 4): the prompt + countdown
        // from the Keep row's detail, then Keep/Revert as
        // button rows. Clicks resolve through id/grid_row
        // to the same grid click, so the sim answers on
        // the shared rules path. No invlet letters
        // (Modern is mouse-navigated).
        let confirm_rows: Vec<&proto::MenuRowT> =
            rows[5..].iter().filter(|row| is_confirm(row)).collect();
        let confirm_section = if confirm_rows.is_empty() {
            String::new()
        } else {
            let prompt = confirm_rows
                .iter()
                .find_map(|row| row.detail.as_deref())
                .unwrap_or("Keep this display mode?");
            let buttons: Vec<String> = confirm_rows
                .iter()
                .map(|row| {
                    format!(
                        r#"<div class="confirm-row{}" id="{}">{}</div>"#,
                        sel(row),
                        esc(row.id.as_deref().unwrap_or("")),
                        display_label(row.label.as_deref().unwrap_or(""))
                    )
                })
                .collect();
            format!(
                "  <section id=\"video-confirm\"><p class=\"confirm-prompt\">{}</p>\n{}\n  </section>\n",
                esc(prompt),
                buttons.join("\n")
            )
        };
        return format!(
            r#"<!DOCTYPE html>
<html><head><style>{OPTIONS_CSS}</style></head>
<body><main id="options">
  <h1>{title}</h1>
  <section id="menu-style"><h2>Menu style</h2>
    <div class="radio{}" id="{}">{}</div>
    <p class="desc">{}</p>
    <div class="radio{}" id="{}">{}</div>
    <p class="desc">{}</p>
    <p class="note">Applies immediately. No restart.</p>
  </section>
  <section id="overrides"><h2>Per-menu override:</h2>
{}
  </section>
{video_section}{confirm_section}  <footer>{footer}</footer>
</main></body></html>"#,
            sel(&rows[0]),
            esc(rows[0].id.as_deref().unwrap_or("")),
            display_label(rows[0].label.as_deref().unwrap_or("")),
            esc(rows[0].detail.as_deref().unwrap_or("")),
            sel(&rows[1]),
            esc(rows[1].id.as_deref().unwrap_or("")),
            display_label(rows[1].label.as_deref().unwrap_or("")),
            esc(rows[1].detail.as_deref().unwrap_or("")),
            overrides.join("\n"),
        );
    }
    let body: Vec<String> = rows
        .iter()
        .map(|row| {
            let class = match row.kind {
                proto::MenuRowKind::Radio => "radio",
                _ => "override-row",
            };
            let detail = row
                .detail
                .as_deref()
                .map(|d| format!(r#"<p class="desc">{}</p>"#, esc(d)))
                .unwrap_or_default();
            format!(
                r#"<div class="{class}{}" id="{}">{}</div>{detail}"#,
                sel(row),
                esc(row.id.as_deref().unwrap_or("")),
                display_label(row.label.as_deref().unwrap_or(""))
            )
        })
        .collect();
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{OPTIONS_CSS}</style></head>
<body><main id="options">
  <h1>{title}</h1>
{}
  <footer>{footer}</footer>
</main></body></html>"#,
        body.join("\n")
    )
}

/// Build a menu document from its `MenuView` payload, laid
/// out for a `width` x `height` viewport (the texture it
/// will render into). Styles and layout are resolved before
/// returning. The live loop's builder: no sim in scope.
pub fn build_menu_document(view: &MenuViewT, width: u32, height: u32) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&menu_view_html(view), config);
    doc.resolve_and_settle(0.0, None);
    doc
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn kg(grams: u64) -> f64 {
    grams as f64 / 1000.0
}

fn lbs(grams: u64) -> f64 {
    grams as f64 / 453.59237
}

/// Slice 2 — build the Modern Inventory document's HTML from
/// live sim state (mockup 01 look): search box with match
/// count, category tabs, grouped rows with weight/volume
/// columns, worn pane pinned below the carried list, capacity
/// header, and a detail pane for the cursor item with the
/// def's real description and only its applicable verbs.
///
/// Everything shown is read from the world/view — no item text
/// is written here. Two honest gaps, both declared in the
/// pane rather than papered over: item melee damage is not
/// in the defs data (no bash/cut/to-hit fields on items), and
/// there is no volume capacity (no worn-container model), so
/// the capacity line carries no volume denominator.
pub fn inventory_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    world.ui.sel_ensure(&view);
    let cursor = world.ui.cursor();
    // Matches before collapse hides rows: collapsing a
    // section never changes the search count.
    let matches = world.ui.sel_match_count();
    let match_word = if matches == 1 { "match" } else { "matches" };
    let search = world.ui.sel_filter_text().to_string();
    let search_inner = if search.is_empty() {
        r#"<span class="placeholder">type to filter</span>"#.to_string()
    } else {
        escape_html(&search)
    };
    let active_tab = world.ui.inventory_tab();
    let tabs: Vec<String> = INVENTORY_TABS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let sel = if i == active_tab { " selected" } else { "" };
            format!(
                r#"<div class="tab{sel}" id="tab-{}">{name}</div>"#,
                name.to_ascii_lowercase()
            )
        })
        .collect();
    // Grouped rows from the shared selector display model —
    // the same rows Classic and the grid fallback walk, so
    // cursor, Enter and verbs agree across renderers.
    let display: Vec<SelRow> = world.ui.sel_display_rows().to_vec();
    let mut rows_html = String::new();
    let mut ordinal = 0usize;
    for row in &display {
        match row {
            SelRow::Heading {
                name,
                category,
                collapsed,
                count,
            } => {
                // Collapsible section heading (Joey,
                // 2026-12-08): a clickable [-] button when
                // expanded, [+] when collapsed, next to the
                // heading; the whole heading is the click
                // target. A collapsed heading carries its
                // stack count. The worn pane below is
                // pinned and has no toggle.
                let glyph = if *collapsed { "[+]" } else { "[-]" };
                let count_txt = if *collapsed {
                    format!(" ({count})")
                } else {
                    String::new()
                };
                let slug = category.to_ascii_lowercase();
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="inv-heading-{slug}"><span class="section-toggle" id="inv-toggle-{slug}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(name)
                ));
            }
            SelRow::Item(src) => {
                if let Some(item) = view.carried_rows.get(*src) {
                    let sel = if ordinal == cursor { " selected" } else { "" };
                    // No invlet letters in Modern (Joey,
                    // 2026-12-08): the menu is mouse-
                    // navigated and items are selected by
                    // clicking them. Classic keeps CDDA's
                    // invlets; the invlet key jump still
                    // works invisibly in Modern.
                    let count = if item.count > 1 {
                        format!(" x{}", item.count)
                    } else {
                        String::new()
                    };
                    rows_html.push_str(&format!(
                        r#"<div class="item-row{sel}" id="inv-row-{ordinal}"><span class="item-name">{}{count}</span><span class="item-weight">{:.2} kg</span><span class="item-volume">{:.2} L</span></div>"#,
                        escape_html(&item.name),
                        kg(item.weight_g * item.count as u64),
                        item.volume_ml as f64 * item.count as f64 / 1000.0,
                    ));
                }
                ordinal += 1;
            }
        }
    }
    if matches == 0 {
        rows_html.push_str(r#"<div class="worn-empty">(no matches)</div>"#);
    }
    let worn_html = if view.worn_names.is_empty() {
        r#"<div class="worn-empty">(none worn)</div>"#.to_string()
    } else {
        view.worn_names
            .iter()
            .map(|name| {
                format!(
                    r#"<div class="worn-row">++ {}</div>"#,
                    escape_html(name)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let vol_ml: u64 = view
        .carried_rows
        .iter()
        .map(|x| x.volume_ml * x.count as u64)
        .sum();
    let longest_mm = view
        .carried_rows
        .iter()
        .map(|x| x.length_mm)
        .max()
        .unwrap_or(0);
    let capacity = format!(
        "Weight {:.1} / {:.1} lbs&nbsp;&nbsp;&nbsp;Volume {:.2} L&nbsp;&nbsp;&nbsp;Longest {} in",
        lbs(view.carried_weight_g),
        lbs(view.weight_capacity_g),
        vol_ml as f64 / 1000.0,
        (longest_mm as f64 / 25.4).round() as i64
    );
    // Detail pane: the cursor item, its real description,
    // and exactly the verbs `item_action_entries` offers —
    // the same set Enter's item-action menu shows.
    let detail_html = match world.ui.cursor_source() {
        Some(src) => match view.carried_rows.get(src) {
            Some(item) => {
                let count = if item.count > 1 {
                    format!(" x{}", item.count)
                } else {
                    String::new()
                };
                let description = if item.description.is_empty() {
                    "(no description in defs)".to_string()
                } else {
                    escape_html(&item.description)
                };
                let category = view
                    .item_categories
                    .iter()
                    .find(|(id, _, _)| id == &item.category)
                    .map(|c| c.1.clone())
                    .unwrap_or_else(|| item.category.clone());
                let mut stats = format!(
                    r#"<div>Weight <span class="stat-value">{:.2} kg each, {:.2} kg total</span></div>
<div>Volume <span class="stat-value">{:.2} L each, {:.2} L total</span></div>"#,
                    kg(item.weight_g),
                    kg(item.weight_g * item.count as u64),
                    item.volume_ml as f64 / 1000.0,
                    item.volume_ml as f64 * item.count as f64 / 1000.0,
                );
                if item.length_mm > 0 {
                    stats.push_str(&format!(
                        r#"<div>Length <span class="stat-value">{:.1} in</span></div>"#,
                        item.length_mm as f64 / 25.4
                    ));
                }
                stats.push_str(&format!(
                    r#"<div>Category <span class="stat-value">{}</span></div>"#,
                    escape_html(&category)
                ));
                // Data gap, declared: item melee damage is
                // not in the defs (monster melee fields only).
                stats.push_str(
                    r#"<div>Damage <span class="stat-value">not in def data</span></div>"#,
                );
                if view.wielded_name.as_deref() == Some(item.name.as_str()) {
                    stats.push_str(
                        r#"<div>Status <span class="stat-value">wielded</span></div>"#,
                    );
                }
                if view.worn_names.iter().any(|n| n == &item.name) {
                    stats.push_str(
                        r#"<div>Status <span class="stat-value">worn</span></div>"#,
                    );
                }
                let entries = world.item_action_entries(reg, src);
                let mut verbs = String::new();
                for (i, entry) in entries.iter().enumerate() {
                    let label = entry.verb.menu_label();
                    let mut label = label.to_string();
                    if let Some(first) = label.get_mut(0..1) {
                        first.make_ascii_uppercase();
                    }
                    let slug = entry.verb.menu_label().replace(' ', "-");
                    let primary = if i == 0 { " primary" } else { "" };
                    verbs.push_str(&format!(
                        r#"<div class="verb-button{primary}" id="verb-{slug}">{label} ({})</div>"#,
                        entry.key
                    ));
                }
                // Examine (mockup 01): the detail pane IS the
                // examination — INV-09 has no Classic path for
                // a carried item. The button carries no sim
                // input and costs no turn; it names what the
                // pane already shows.
                verbs.push_str(
                    r#"<div class="verb-button" id="verb-examine">Examine</div>"#,
                );
                format!(
                    r#"<h1>{}{count}</h1>
<p id="inv-description">{description}</p>
<div class="detail-stats">{stats}</div>
<div id="inv-verbs">{verbs}</div>
<p class="verb-note">Only verbs that apply to {} are listed.</p>"#,
                    escape_html(&item.name),
                    escape_html(&item.name),
                )
            }
            None => "<h1>(no item selected)</h1>".to_string(),
        },
        None => "<h1>(no item selected)</h1>".to_string(),
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{INVENTORY_CSS}</style></head>
<body><main id="inventory">
  <section id="inv-list-panel" class="panel">
    <div class="search-row"><span class="search-label">Search</span><div id="inv-search">{search_inner}<span id="inv-match-count">{matches} {match_word}</span></div></div>
    <nav id="inv-tabs">{}</nav>
    <div id="inv-rows">{rows_html}</div>
    <section id="inv-worn"><h3>WORN - pinned, always visible</h3>{worn_html}</section>
    <div id="inv-capacity">{capacity}</div>
    <footer>j/k move&nbsp;&nbsp;/ search&nbsp;&nbsp;Enter: actions&nbsp;&nbsp;Esc: back&nbsp;&nbsp;Right-click: actions</footer>
  </section>
  <aside id="inv-detail" class="panel">{detail_html}</aside>
</main></body></html>"#,
        tabs.join("\n")
    )
}

/// What a click in the Modern Crafting document hit.
/// Tab carries the category slug, SectionToggle the
/// section slug, Row the recipe ordinal, Favorite the
/// row ordinal (`None` for the detail-pane button).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CraftingHit {
    Tab(String),
    Sub(usize),
    SectionToggle(String),
    Row(usize),
    Search,
    CanCraftOnly,
    Favorite(Option<usize>),
    Craft,
    /// The requirements menu's Close button or its
    /// backdrop (click-outside): dismiss back to crafting.
    RequirementsClose,
    /// Inside the requirements panel (not Close): inert.
    RequirementsPanel,
}

fn crafting_hit_from_id(id: &str) -> Option<CraftingHit> {
    if id == "craft-search" || id == "craft-match-count" {
        return Some(CraftingHit::Search);
    }
    if id == "craft-can-craft" {
        return Some(CraftingHit::CanCraftOnly);
    }
    if id == "craft-favorite" {
        return Some(CraftingHit::Favorite(None));
    }
    if id == "craft-button" {
        return Some(CraftingHit::Craft);
    }
    if id == "craft-req-close" || id == "craft-req-backdrop" {
        return Some(CraftingHit::RequirementsClose);
    }
    if id == "craft-req-menu" {
        return Some(CraftingHit::RequirementsPanel);
    }
    if let Some(slug) = id.strip_prefix("craft-tab-") {
        return Some(CraftingHit::Tab(slug.to_string()));
    }
    if let Some(rest) = id.strip_prefix("craft-sub-") {
        return rest.parse().ok().map(CraftingHit::Sub);
    }
    if let Some(slug) = id
        .strip_prefix("craft-heading-")
        .or_else(|| id.strip_prefix("craft-toggle-"))
    {
        return Some(CraftingHit::SectionToggle(slug.to_string()));
    }
    if let Some(rest) = id.strip_prefix("craft-fav-") {
        return rest.parse().ok().map(|n| CraftingHit::Favorite(Some(n)));
    }
    if let Some(rest) = id.strip_prefix("craft-row-") {
        return rest.parse().ok().map(CraftingHit::Row);
    }
    None
}

/// Hit-test the Modern Crafting document at `(x, y)`:
/// update `:hover`, then walk up from the hit node to
/// the element carrying a known crafting id (same
/// pattern as `inventory_hit_at_point`).
pub fn crafting_hit_at(
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
) -> Option<CraftingHit> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(hit) = crafting_hit_from_id(id) {
                return Some(hit);
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Forward a click in the Modern Crafting document to
/// the sim: tab/subtab/section/row selection and the
/// can-craft checkbox go through the sim's display-model
/// methods; search, favourite and Craft go through the
/// same key inputs the keyboard path uses — the Craft
/// button sends Enter, so button and keyboard execute
/// through the one rules path (`confirm_craft`), exactly
/// once per click, refusing with the same message when
/// requirements are unmet (the button is visibly
/// disabled then, and the click still explains why).
/// Left button only; right-click back-out stays with the
/// engine's menu handling, as in inventory.
pub fn forward_crafting_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<CraftingHit> {
    if button != 0 {
        return None;
    }
    let hit = crafting_hit_at(doc, x, y)?;
    // The requirements menu is modal: Close/backdrop
    // dismisses, panel clicks are inert, and every other
    // hit is swallowed so nothing moves underneath it.
    if world.ui.craft_requirements_open() {
        if hit == CraftingHit::RequirementsClose {
            world.ui.close_craft_requirements();
        }
        return Some(hit);
    }
    let view = world.ui_view(reg);
    match &hit {
        CraftingHit::Tab(slug) => {
            let display = world.ui.craft_display(&view);
            if let Some(tab) = display
                .tabs
                .iter()
                .position(|t| &craft_slug(&t.id) == slug)
            {
                world.ui.select_craft_tab(tab);
            }
        }
        CraftingHit::Sub(sub) => {
            world.ui.select_craft_sub(*sub);
        }
        CraftingHit::SectionToggle(slug) => {
            let display = world.ui.craft_display(&view);
            let key = display.rows.iter().find_map(|row| match row {
                CraftDisplayRow::Heading { key, .. } if &craft_slug(key) == slug => {
                    Some(key.clone())
                }
                _ => None,
            });
            if let Some(key) = key {
                world.ui.toggle_craft_section(&key, &view);
            }
        }
        CraftingHit::Row(ordinal) => {
            world.ui.select_craft_row(*ordinal, &view);
        }
        CraftingHit::Search => {
            if !world.ui.craft_editing() {
                world.apply_input(reg, &key_input('/'));
            }
        }
        CraftingHit::CanCraftOnly => {
            world.ui.toggle_craft_can_craft_only(&view);
        }
        CraftingHit::Favorite(ordinal) => {
            if let Some(ordinal) = ordinal {
                world.ui.select_craft_row(*ordinal, &view);
            }
            world.apply_input(reg, &key_input('*'));
        }
        CraftingHit::Craft => {
            world.apply_input(reg, &enter_input());
        }
        CraftingHit::RequirementsClose | CraftingHit::RequirementsPanel => {}
    }
    Some(hit)
}

/// Build the Modern Inventory document from live sim state,
/// laid out for a `width` x `height` viewport.
pub fn build_inventory_document(
    world: &mut World,
    reg: &DefRegistry,
    width: u32,
    height: u32,
) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&inventory_html(world, reg), config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Slug for a document id: lowercase, non-alphanumerics
/// to `-` (the wildcard category `CC_*` slugs to
/// `cc-star` via the explicit `*` handling).
fn craft_slug(id: &str) -> String {
    let mut out = String::new();
    for c in id.chars() {
        match c {
            '*' => out.push_str("star"),
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            _ => out.push('-'),
        }
    }
    out.trim_matches('-').to_string()
}

/// The requirements menu overlay, rendered from the wire
/// verdict alone (Joey 2026-12-08: "just send over the
/// wire requirements met or not") — a peer with no sim
/// state produces exactly this. Empty when the verdict is
/// met or the menu is not open. Groups list only what is
/// missing: Skills / Materials / Tools (/ Light), each
/// entry have-vs-need as the sim evaluated it. No
/// requirement logic lives engine-side.
pub fn requirements_overlay_html(view: &CraftRequirementsViewT) -> String {
    if view.met || !view.requirements_open {
        return String::new();
    }
    let missing = view.missing.as_deref().unwrap_or(&[]);
    let mut groups = String::new();
    for (kind, label) in [
        (CraftRequirementKind::Skill, "SKILLS"),
        (CraftRequirementKind::Material, "MATERIALS"),
        (CraftRequirementKind::Tool, "TOOLS"),
        (CraftRequirementKind::Light, "LIGHT"),
    ] {
        let entries: Vec<String> = missing
            .iter()
            .filter(|m| m.kind == kind)
            .map(|m| {
                let text = m
                    .text
                    .clone()
                    .unwrap_or_else(|| m.label.clone().unwrap_or_default());
                format!(r#"<div class="req-row missing">✗ {}</div>"#, escape_html(&text))
            })
            .collect();
        if entries.is_empty() {
            continue;
        }
        groups.push_str(&format!(
            "<h2>{label}</h2>\n{}\n",
            entries.join("\n")
        ));
    }
    format!(
        r#"<div id="craft-req-backdrop"><section id="craft-req-menu" class="panel">
<h1>Requirements not met</h1>
<div class="req-recipe">{}</div>
<div id="craft-req-verdict" class="missing">{}</div>
{groups}<div id="craft-req-close">[ Close ]</div>
<p class="craft-note">Esc: back</p>
</section></div>"#,
        escape_html(view.recipe_name.as_deref().unwrap_or("")),
        escape_html(view.verdict.as_deref().unwrap_or("")),
    )
}

/// The Craft button, rendered from the wire verdict alone:
/// enabled exactly when `met`, visibly disabled otherwise
/// (clicking it still attempts — the sim opens the
/// requirements menu and logs the refusal).
pub fn craft_button_html(view: &CraftRequirementsViewT) -> String {
    let class = if view.met {
        "craft-button"
    } else {
        "craft-button disabled"
    };
    format!(
        r#"<div id="craft-button" class="{class}">[ Enter ] Craft {}</div>"#,
        escape_html(view.recipe_name.as_deref().unwrap_or(""))
    )
}

/// Slice 3 — build the Modern Crafting document's HTML
/// from live sim state (mockup 02 look; Joey 2026-12-08:
/// the Craft button is real and executes — D2=A
/// display-only reversed): search box with match count,
/// CDDA's category tabs + subcategory tabs, the
/// can-craft checkbox, recipe rows grouped under
/// collapsible [-]/[+] headings with status dots, and a
/// detail pane with components/tools have-vs-need, the
/// result description, and a Craft button enabled
/// exactly when the sim's one execution path would
/// accept. Mouse-first: no letter keys next to recipes;
/// rows, tabs, headings, checkbox, favourite stars and
/// the button are all clickable.
///
/// Everything shown is read from the sim's display model
/// (`Ui::craft_display`) — no recipe text is written
/// here. The skill model is real (Joey 2026-12-08):
/// the pane shows skill have-vs-need, and the button +
/// requirements menu render from the sim's verdict
/// structure — the same `CraftRequirementsView` the wire
/// carries (`requirements_overlay_html` /
/// `craft_button_html` consume the payload form). Named
/// gaps declared in the pane: failure chance and
/// learned/unread state are not simulated/tracked. No
/// batch control (CRA-08 stays a GAP).
pub fn crafting_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let display = world.ui.craft_display(&view);
    let match_word = if display.match_count == 1 { "match" } else { "matches" };
    let search_inner = if display.filter.is_empty() {
        r#"<span class="placeholder">type to filter</span>"#.to_string()
    } else {
        escape_html(&display.filter)
    };
    let tabs: Vec<String> = display
        .tabs
        .iter()
        .enumerate()
        .map(|(i, tab)| {
            let sel = if i == display.tab { " selected" } else { "" };
            format!(
                r#"<div class="tab{sel}" id="craft-tab-{}">{}</div>"#,
                craft_slug(&tab.id),
                escape_html(&tab.label)
            )
        })
        .collect();
    let subs: Vec<String> = display
        .tabs
        .get(display.tab)
        .map(|tab| {
            tab.subs
                .iter()
                .enumerate()
                .map(|(i, (_, label))| {
                    let sel = if i == display.sub { " selected" } else { "" };
                    format!(
                        r#"<div class="subtab{sel}" id="craft-sub-{i}">{}</div>"#,
                        escape_html(label)
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let checkbox = if display.can_craft_only { "[x]" } else { "[ ]" };
    // Window the display rows around the cursor (the full
    // corpus list can run to thousands of rows; the
    // document carries a page, like the grid fallback).
    const PAGE: usize = 34;
    let cursor_line = display
        .rows
        .iter()
        .position(|row| matches!(row, CraftDisplayRow::Recipe(r) if r.ordinal == display.cursor))
        .unwrap_or(0);
    let mut start = cursor_line.saturating_sub(PAGE / 3);
    if start + PAGE > display.rows.len() {
        start = display.rows.len().saturating_sub(PAGE);
    }
    // Keep the section heading with its first windowed row.
    if start > 0 && matches!(display.rows.get(start), Some(CraftDisplayRow::Recipe(_))) {
        if let Some(h) = display.rows[..start]
            .iter()
            .rposition(|row| matches!(row, CraftDisplayRow::Heading { .. }))
        {
            start = h;
        }
    }
    let end = (start + PAGE).min(display.rows.len());
    let mut rows_html = String::new();
    for row in &display.rows[start..end] {
        match row {
            CraftDisplayRow::Heading {
                key,
                label,
                collapsed,
                count,
            } => {
                let glyph = if *collapsed { "[+]" } else { "[-]" };
                let count_txt = if *collapsed {
                    format!(" ({count})")
                } else {
                    String::new()
                };
                let slug = craft_slug(key);
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="craft-heading-{slug}"><span class="section-toggle" id="craft-toggle-{slug}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(label)
                ));
            }
            CraftDisplayRow::Recipe(r) => {
                let sel = if r.ordinal == display.cursor { " selected" } else { "" };
                let craftable = if r.can_craft { " craftable" } else { "" };
                let star = if r.favorite { "★" } else { "☆" };
                let mut sub_parts: Vec<String> = Vec::new();
                match (&r.skill_used, r.difficulty) {
                    (Some(skill), Some(diff)) => {
                        sub_parts.push(format!("{} {diff}", escape_html(skill)))
                    }
                    (Some(skill), None) => sub_parts.push(escape_html(skill)),
                    _ => sub_parts.push("no skill".to_string()),
                }
                if let Some(t) = &r.time_text {
                    sub_parts.push(escape_html(t));
                }
                sub_parts.push(r.verdict.to_string());
                rows_html.push_str(&format!(
                    r#"<div class="recipe-row{sel}{craftable}" id="craft-row-{}"><span class="status-dot">●</span><span class="recipe-main"><span class="recipe-name">{}</span><span class="recipe-sub">{}</span></span><span class="fav-star" id="craft-fav-{}">{star}</span></div>"#,
                    r.ordinal,
                    escape_html(&r.name),
                    sub_parts.join(" · "),
                    r.ordinal,
                ));
            }
        }
    }
    if let Some(msg) = &display.empty_message {
        rows_html.push_str(&format!(
            r#"<div class="craft-empty">{}</div>"#,
            escape_html(msg)
        ));
    }
    let window_note = if display.rows.len() > end - start {
        format!(
            r#"<div id="craft-window-note">Showing part of {} matches — search, tabs or collapse sections to narrow.</div>"#,
            display.match_count
        )
    } else {
        String::new()
    };
    let detail_html = match &display.selected {
        Some(d) => {
            let verdict_class = if d.can_craft { "ok" } else { "missing" };
            let fav_star = if d.favorite { "★" } else { "☆" };
            let mut stats = String::new();
            let skill = match (&d.skill_used, d.difficulty) {
                (Some(s), Some(diff)) => format!("{} {diff}", escape_html(s)),
                (Some(s), None) => escape_html(s),
                _ => "none".to_string(),
            };
            stats.push_str(&format!(
                r#"<div>Skill <span class="stat-value">{skill}</span></div>"#
            ));
            if let Some(t) = &d.time_text {
                stats.push_str(&format!(
                    r#"<div>Time <span class="stat-value">{}</span></div>"#,
                    escape_html(t)
                ));
            }
            stats.push_str(&format!(
                r#"<div>Craftable in the dark? <span class="stat-value">{}</span></div>
<div>Nearby <span class="stat-value">{}</span></div>"#,
                d.dark_text, d.nearby
            ));
            let req_rows = |reqs: &[sim::ui::CraftRequirement]| -> String {
                reqs.iter()
                    .map(|r| {
                        let class = if r.ok { "ok" } else { "missing" };
                        let mark = if r.ok { "✓" } else { "✗" };
                        format!(
                            r#"<div class="req-row {class}">{mark} {}</div>"#,
                            escape_html(&r.text)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let skills = if d.skills.is_empty() {
                r#"<div class="req-row ok">✓ none required</div>"#.to_string()
            } else {
                req_rows(&d.skills)
            };
            let components = if d.components.is_empty() {
                r#"<div class="req-row ok">✓ none required</div>"#.to_string()
            } else {
                req_rows(&d.components)
            };
            let tools = if d.tools.is_empty() {
                r#"<div class="req-row ok">✓ none required</div>"#.to_string()
            } else {
                req_rows(&d.tools)
            };
            let description = if d.description.is_empty() {
                "(no description in defs)".to_string()
            } else {
                escape_html(&d.description)
            };
            let mut result_stats = String::new();
            if !d.materials.is_empty() {
                result_stats.push_str(&format!(
                    r#"<div>Material <span class="stat-value">{}</span></div>"#,
                    escape_html(&d.materials.join(", "))
                ));
            }
            for (label, value) in [
                ("Volume", &d.volume_text),
                ("Weight", &d.weight_text),
                ("Length", &d.length_text),
                ("Category", &d.category),
                ("Price", &d.price_text),
            ] {
                if let Some(v) = value {
                    result_stats.push_str(&format!(
                        r#"<div>{label} <span class="stat-value">{}</span></div>"#,
                        escape_html(v)
                    ));
                }
            }
            // Button state from the verdict structure — the
            // same payload the wire carries.
            let button = craft_button_html(&d.verdict_view.to_proto());
            let note = if d.can_craft {
                "Requirements met. Crafting takes the recipe time.".to_string()
            } else {
                format!(
                    "Missing: {}. Attempting the craft lists what is missing.",
                    escape_html(&d.missing.join(", "))
                )
            };
            format!(
                r#"<h1>{}</h1>
<div id="craft-verdict" class="{verdict_class}">{}</div>
<div id="craft-favorite">{fav_star} Favorite</div>
<div class="detail-stats">{stats}</div>
<h2>SKILLS</h2>
{skills}
<h2>COMPONENTS</h2>
{components}
<h2>TOOLS</h2>
{tools}
<h2>RESULT</h2>
<p id="craft-description">{description}</p>
<div class="detail-stats">{result_stats}</div>
{button}
<p class="craft-note">{note}</p>
<p class="craft-note">Failure chance and learned state are not simulated.</p>"#,
                escape_html(&d.name),
                d.verdict,
            )
        }
        None => "<h1>(no recipe selected)</h1>".to_string(),
    };
    let overlay = match &display.selected {
        Some(d) => requirements_overlay_html(&d.verdict_view.to_proto()),
        None => String::new(),
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{CRAFTING_CSS}</style></head>
<body><main id="crafting">
  <section id="craft-list-panel" class="panel">
    <div class="search-row"><span class="search-label">Search</span><div id="craft-search">{search_inner}<span id="craft-match-count">{} {match_word}</span></div></div>
    <nav id="craft-tabs">{}</nav>
    <nav id="craft-subs">{}</nav>
    <div id="craft-filters"><div id="craft-can-craft">{checkbox} Can craft now only</div></div>
    <div id="craft-rows">{rows_html}</div>
    {window_note}
    <footer>j/k move&nbsp;&nbsp;/ search&nbsp;&nbsp;* favorite&nbsp;&nbsp;Tab: category&nbsp;&nbsp;Left/Right: subcategory<br>Enter: craft&nbsp;&nbsp;Esc: back</footer>
  </section>
  <aside id="craft-detail" class="panel">{detail_html}</aside>
</main>{overlay}</body></html>"#,
        display.match_count,
        tabs.join("\n"),
        subs.join("\n"),
    )
}

/// Build the Modern Crafting document from live sim
/// state, laid out for a `width` x `height` viewport.
pub fn build_crafting_document(
    world: &mut World,
    reg: &DefRegistry,
    width: u32,
    height: u32,
) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&crafting_html(world, reg), config);
    doc.resolve_and_settle(0.0, None);
    doc
}


/// What a click in the Modern Character document hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CharacterHit {
    Tab(CharacterTab),
    SectionToggle(String),
    Part(usize),
}

fn character_hit_from_id(id: &str) -> Option<CharacterHit> {
    if let Some(slug) = id.strip_prefix("char-tab-") {
        return CharacterTab::ALL
            .iter()
            .find(|t| t.slug() == slug)
            .map(|t| CharacterHit::Tab(*t));
    }
    if let Some(key) = id
        .strip_prefix("char-heading-")
        .or_else(|| id.strip_prefix("char-toggle-"))
    {
        return Some(CharacterHit::SectionToggle(key.to_string()));
    }
    if let Some(rest) = id
        .strip_prefix("char-part-")
        .or_else(|| id.strip_prefix("char-row-part-"))
    {
        return rest.parse().ok().map(CharacterHit::Part);
    }
    None
}

pub fn character_hit_at(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<CharacterHit> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(hit) = character_hit_from_id(id) {
                return Some(hit);
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Forward a Character document click to the sim display
/// state (tab / section collapse / body-part selection).
/// Display-only screen: no turn, no world change.
pub fn forward_character_click(
    world: &mut World,
    _reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<CharacterHit> {
    if button != 0 {
        return None;
    }
    let hit = character_hit_at(doc, x, y)?;
    match &hit {
        CharacterHit::Tab(tab) => {
            world.ui.set_character_tab(*tab);
        }
        CharacterHit::SectionToggle(key) => {
            world.ui.toggle_character_section(key);
        }
        CharacterHit::Part(part) => {
            world.ui.select_character_part(*part);
        }
    }
    Some(hit)
}

/// Slice 4 — Modern Character document (mockup 03
/// corrected to CDDA's 7 tabs): clickable tabs, clickable
/// body map on Stats/Encumbrance, collapsible sections
/// from the shared sim display model
/// (`Ui::character_sections`), and a detail pane for the
/// selected body part. Every value is real sim state —
/// stats, per-part HP, skills (skill model), worn armor
/// encumbrance ranges from defs, traits/bionics/effects/
/// proficiencies/vitals/power state added in this slice
/// (Joey: "Anything the sim does not have should be
/// added"). Empty lists display as empty. No search box:
/// tabs are the navigation (marked decision).
pub fn character_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let tab = world.ui.character_tab();
    let selected_part = world.ui.character_part();
    let parts = view.body_parts.unwrap_or([0; 6]);
    let tabs: Vec<String> = CharacterTab::ALL
        .iter()
        .map(|t| {
            let sel = if *t == tab { " selected" } else { "" };
            format!(
                r#"<div class="tab{sel}" id="char-tab-{}">{}</div>"#,
                t.slug(),
                t.name()
            )
        })
        .collect();
    let part_box = |part: usize, class: &str| {
        let sel = if part == selected_part { " selected" } else { "" };
        format!(
            r#"<div class="body-part {class}{sel}" id="char-part-{part}">{}<span class="part-hp">{}%</span></div>"#,
            sim::world::BODY_PART_NAMES[part], parts[part]
        )
    };
    let body_map = if matches!(tab, CharacterTab::Stats | CharacterTab::Encumbrance) {
        format!(
            r#"<div id="char-body-map">
<div class="body-row">{}</div>
<div class="body-row">{}{}{}</div>
<div class="body-row">{}{}</div>
</div>"#,
            part_box(sim::world::BP_HEAD, "head"),
            part_box(sim::world::BP_L_ARM, "arm"),
            part_box(sim::world::BP_TORSO, "torso"),
            part_box(sim::world::BP_R_ARM, "arm"),
            part_box(sim::world::BP_L_LEG, "leg"),
            part_box(sim::world::BP_R_LEG, "leg"),
        )
    } else {
        String::new()
    };
    let mut sections_html = String::new();
    for sec in world.ui.character_sections(&view) {
        let collapsed = world.ui.character_section_collapsed(&sec.key);
        let glyph = if collapsed { "[+]" } else { "[-]" };
        let count = if collapsed {
            format!(" ({})", sec.lines.len())
        } else {
            String::new()
        };
        sections_html.push_str(&format!(
            r#"<h3 class="category-heading" id="char-heading-{}"><span class="section-toggle" id="char-toggle-{}">{glyph}</span> {}{count}</h3>"#,
            sec.key,
            sec.key,
            escape_html(&sec.title)
        ));
        if !collapsed {
            for line in &sec.lines {
                match line.part {
                    Some(part) => {
                        let sel = if part == selected_part { " selected" } else { "" };
                        sections_html.push_str(&format!(
                            r#"<div class="char-row part-row{sel}" id="char-row-part-{part}">{}</div>"#,
                            escape_html(&line.text)
                        ));
                    }
                    None => sections_html.push_str(&format!(
                        r#"<div class="char-row">{}</div>"#,
                        escape_html(&line.text)
                    )),
                }
            }
        }
    }
    // Detail pane: selected part, exact HP + bar, stats,
    // armor worn on the part, encumbrance range, effects.
    let hp = parts[selected_part];
    let fill_class = if hp > 50 { "" } else if hp > 25 { " hurt" } else { " critical" };
    let enc = character_encumbrance(&view)[selected_part];
    let mut armor_lines = String::new();
    for item in &view.character.worn_armor {
        for portion in &item.portions {
            if portion.covers.iter().any(|c| body_part_index(c) == Some(selected_part)) {
                let cov = portion
                    .coverage
                    .map(|c| format!("coverage {c}%"))
                    .unwrap_or_else(|| "coverage not in defs".to_string());
                let enc_txt = match (portion.encumbrance_min, portion.encumbrance_max) {
                    (Some(lo), Some(hi)) => format!("encumbrance {lo}-{hi}"),
                    (Some(v), None) | (None, Some(v)) => format!("encumbrance {v}"),
                    (None, None) => "encumbrance not in defs".to_string(),
                };
                armor_lines.push_str(&format!(
                    r#"<div class="char-row">{} - {cov}, {enc_txt}</div>"#,
                    escape_html(&item.name)
                ));
            }
        }
    }
    if armor_lines.is_empty() {
        armor_lines.push_str(r#"<div class="char-row">No armor worn on this part</div>"#);
    }
    let effects_html = if view.character.effects.is_empty() {
        r#"<div class="char-row">No active effects</div>"#.to_string()
    } else {
        view.character
            .effects
            .iter()
            .map(|e| {
                format!(
                    r#"<div class="char-row">{} - intensity {}</div>"#,
                    escape_html(&e.name),
                    e.intensity
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let st = view.stats;
    let v = view.character.vitals;
    let detail_html = format!(
        r#"<h1>{} - {}%</h1>
<div class="hp-bar"><div class="hp-fill{fill_class}" style="width: {}%"></div></div>
<div class="detail-stats">
<div>Str <span class="stat-value">{}</span> Dex <span class="stat-value">{}</span> Int <span class="stat-value">{}</span> Per <span class="stat-value">{}</span></div>
<div>Speed <span class="stat-value">{}</span></div>
<div>Encumbrance (def range) <span class="stat-value">{}-{}</span></div>
<div>Focus <span class="stat-value">{}</span> Mood <span class="stat-value">{}</span> Pain <span class="stat-value">{}</span></div>
<div>Thirst <span class="stat-value">{}</span> Hunger <span class="stat-value">{}</span> Weariness <span class="stat-value">{}</span></div>
</div>
<h2>ARMOR ON THIS PART</h2>
{armor_lines}
<h2>EFFECTS</h2>
{effects_html}"#,
        sim::world::BODY_PART_NAMES[selected_part],
        hp,
        hp.clamp(0, 100),
        st.strength,
        st.dexterity,
        st.intelligence,
        st.perception,
        view.speed,
        enc.min,
        enc.max,
        v.focus,
        v.mood,
        v.pain,
        v.thirst,
        v.hunger,
        v.weariness,
    );
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{CHARACTER_CSS}</style></head>
<body><main id="character">
  <section id="char-main-panel" class="panel">
    <h1>Character</h1>
    <nav id="char-tabs">{}</nav>
    {body_map}
    <div id="char-sections">{sections_html}</div>
    <footer>Tab: next tab&nbsp;&nbsp;j/k: body part&nbsp;&nbsp;Esc: back</footer>
  </section>
  <aside id="char-detail" class="panel">{detail_html}</aside>
</main></body></html>"#,
        tabs.join("\n")
    )
}

pub fn build_character_document(
    world: &mut World,
    reg: &DefRegistry,
    width: u32,
    height: u32,
) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&character_html(world, reg), config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Drive a live sim world to Modern Character (Skills
/// tab) for the headless capture. Staging, named: wear
/// t-shirt + backpack by real inputs (armor/encumbrance
/// content), fixture skill levels fabrication 2 /
/// survival 1 (skill-model state), open `@`, switch to
/// Skills with `r`. Everything displayed is sim state.
pub fn open_character_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for _ in 0..2 {
        world.apply_input(&reg, &key_input('W'));
        world.apply_input(&reg, &enter_input());
    }
    world.set_player_skill("fabrication", 2);
    world.set_player_skill("survival", 1);
    world.apply_input(&reg, &key_input('@'));
    world.apply_input(&reg, &key_input('r'));
    if world.ui_state() != sim::ui::UiState::Character
        || world.ui.character_tab() != CharacterTab::Skills
    {
        return Err("staging did not leave Character/Skills open".to_string());
    }
    Ok((world, reg))
}

/// Drive a live sim world to the Modern Crafting screen
/// for the headless capture, staged to mockup 02's
/// composition by real inputs only, with the Craft
/// button ENABLED (Joey's revised capture spec): Modern
/// style, Crafting open on the wildcard tab's NESTED
/// subtab, search "pebble" committed — pebble is
/// craftable from the parity lab set (rock carried +
/// nearby, hammering from the nearby hammer), so the
/// detail pane shows requirements met and the button
/// live. Every state shown is the sim's own.
pub fn open_crafting_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('&'));
    // Wildcard tab (index 0), NESTED subtab: find it in
    // the display model rather than assuming its index.
    let view = world.ui_view(&reg);
    let display = world.ui.craft_display(&view);
    if let Some(sub) = display
        .tabs
        .first()
        .and_then(|t| t.subs.iter().position(|(id, _)| id == "CSC_*_NESTED"))
    {
        world.ui.select_craft_sub(sub);
    }
    for c in "/pebble".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Crafting {
        return Err("staging did not leave the Crafting screen open".to_string());
    }
    Ok((world, reg))
}

/// Drive a live sim world to the Modern requirements
/// menu over Crafting for the headless captures (Joey
/// 2026-12-08). Two stagings, both ending with a real
/// Enter attempt that opens the menu:
/// - "materials": adhesive bandage with the skill and
///   tool requirements met by fixture state (firstaid
///   set to 1, scissors added to carried for CUT 2), so
///   the menu lists the missing MATERIALS only.
/// - "skill": steel awl (using file) with materials and
///   tools present (screwdriver in the lab set, metal
///   fileset added for FILE 1) at baseline fabrication 0
///   against difficulty 1, so the menu lists the SKILL
///   shortfall only.
/// Fixture state is named here, never hidden: no recipe
/// in the corpus is materials/tools-met but skill-unmet
/// from the parity lab set alone.
pub fn open_crafting_requirements_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    kind: &str,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    let search = match kind {
        "materials" => {
            world.set_player_skill("firstaid", 1);
            let scissors = reg.id_of(sim::defs::Kind::Item, "scissors");
            if scissors == 0 {
                return Err("scissors def missing".to_string());
            }
            world.carried_add(scissors);
            "bandage"
        }
        "skill" => {
            let file = reg.id_of(sim::defs::Kind::Item, "metal_file");
            if file == 0 {
                return Err("metal_file def missing".to_string());
            }
            world.carried_add(file);
            "awl_steel_using_file"
        }
        other => return Err(format!("unknown requirements staging {other:?}")),
    };
    world.apply_input(&reg, &key_input('&'));
    for c in format!("/{search}").chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input()); // commit filter
    world.apply_input(&reg, &enter_input()); // attempt: opens the menu
    if world.ui_state() != sim::ui::UiState::Crafting || !world.ui.craft_requirements_open() {
        return Err("staging did not open the requirements menu".to_string());
    }
    Ok((world, reg))
}

/// Build the Options document from live `Ui` state, laid out
/// for a `width` x `height` viewport. Delegates to the wire
/// form (see `options_html`).
pub fn build_options_document(ui: &Ui, width: u32, height: u32) -> HtmlDocument {
    build_menu_document(&ui.options_menu_view(), width, height)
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
    key_code_input(0x1002)
}

fn key_code_input(code: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = code;
    input.pressed = true;
    input
}

/// Drive a live sim world to the Modern Options screen
/// staged for the Video-section capture (video options
/// slice 3): Modern style, cursor on the Window mode row,
/// and a VideoState echo applied exactly as the engine's
/// post-handshake echo would land — Windowed at the capture
/// size on a 2560x1440 monitor — so the rows show confirmed
/// values instead of the fixture session's disabled
/// "not available in this session". The echo is staging
/// data (no monitor exists headlessly); everything rendered
/// from it goes through the sim holder + MenuView payload,
/// same as live.
pub fn open_options_video_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    size: (u32, u32),
) -> Result<(World, DefRegistry), String> {
    open_options_video_world_staged(defs_path, scene_path, size, false)
}

/// The pending-confirm staging (slice 4): like
/// `open_options_video_world`, but the echo is an exclusive
/// mode at the capture size with the keep/revert confirm
/// pending (15 s left), so the capture shows the prompt +
/// Keep/Revert rows with the cursor on Keep (the echo
/// transition focuses it, as live). Staging data, same
/// caveat as slice 3.
pub fn open_options_video_confirm_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    size: (u32, u32),
) -> Result<(World, DefRegistry), String> {
    open_options_video_world_staged(defs_path, scene_path, size, true)
}

fn open_options_video_world_staged(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    size: (u32, u32),
    pending_confirm: bool,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_options_world(defs_path, scene_path)?;
    world.ui.set_menu_style(MenuStyle::Modern);
    let res = |width: u32, height: u32, refresh_millihertz: u32| {
        let mut r = VideoResolutionT::default();
        r.width = width;
        r.height = height;
        r.refresh_millihertz = refresh_millihertz;
        r
    };
    let modes = [
        (2560, 1440, 144_000),
        (1920, 1080, 144_000),
        (1600, 900, 60_000),
        (1280, 720, 60_000),
        (800, 600, 60_000),
    ];
    let refresh = modes
        .iter()
        .find(|&&(w, h, _)| (w, h) == size)
        .map(|&(_, _, hz)| hz)
        .unwrap_or(60_000);
    let mut state = VideoStateT::default();
    state.mode = if pending_confirm {
        WindowMode::Fullscreen
    } else {
        WindowMode::Windowed
    };
    state.resolution = Some(Box::new(res(size.0, size.1, refresh)));
    state.resolutions = Some(modes.iter().map(|&(w, h, hz)| res(w, h, hz)).collect());
    state.native_resolution = Some(Box::new(res(2560, 1440, 144_000)));
    state.pending_confirm = pending_confirm;
    state.confirm_remaining_ms = if pending_confirm { 15_000 } else { 0 };
    world.ui.apply_video_state(&state);
    if !pending_confirm {
        // Cursor to the Window mode row (row 5) by real
        // inputs. (Pending: the echo transition already
        // focused Keep.)
        for _ in 0..5 {
            world.apply_input(&reg, &key_input('j'));
        }
    }
    if world.ui_state() != sim::ui::UiState::Options {
        return Err("staging did not leave the Options screen open".to_string());
    }
    Ok((world, reg))
}

/// Drive a live sim world to the Modern Inventory screen for
/// the headless capture, staged to mockup 01's composition by
/// real inputs only: wear the t-shirt and backpack (so the
/// pinned worn pane has content), open Inventory in Modern
/// style, and move the cursor to the rock (detail pane shows
/// the rock, as in the mockup) with the full grouped list
/// visible. Every state shown is the sim's own after those
/// inputs.
pub fn open_inventory_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    // Wear selector: first eligible is the t-shirt, then the
    // backpack (worn stacks leave the eligible set).
    for _ in 0..2 {
        world.apply_input(&reg, &key_input('W'));
        world.apply_input(&reg, &enter_input());
    }
    world.apply_input(&reg, &key_input('i'));
    // Cursor to the rock (grouped order: Glock, 9mm,
    // screwdriver, cracker, book, rock, ...).
    for _ in 0..5 {
        world.apply_input(&reg, &key_input('j'));
    }
    if world.ui_state() != sim::ui::UiState::Inventory {
        return Err("staging did not leave the Inventory screen open".to_string());
    }
    Ok((world, reg))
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

/// Render the named Blitz menu (`"options"`, `"inventory"`,
/// `"inventory-collapsed"`, or `"crafting"`)
/// from a live sim world into an offscreen texture on
/// `device`, sized `size`. Returns the frame for
/// `CaptureArgs::blitz_ui`.
pub fn render_menu_frame(
    instance: &wgpu::Instance,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    name: &str,
    size: (u32, u32),
) -> Result<crate::frame::BlitzUiFrame, String> {
    let root = workspace_root().ok_or("workspace root not found")?;
    let defs = root.join("tools/sim-defs/generated/defs.json");
    let scene = root.join("crates/sim/scenes/parity_lab.toml");
    let mut doc = match name {
        "options" => {
            let (world, _reg) = open_options_world(&defs, &scene)?;
            build_options_document(&world.ui, size.0, size.1)
        }
        // Video-section sign-off staging (slice 3): Modern
        // Options with an engine echo applied, so the Video
        // rows show confirmed values at the capture size.
        "options-video" => {
            let (world, _reg) = open_options_video_world(&defs, &scene, size)?;
            build_options_document(&world.ui, size.0, size.1)
        }
        // Pending-confirm staging (slice 4): exclusive echo
        // with Keep/Revert rows up, cursor on Keep.
        "options-video-confirm" => {
            let (world, _reg) = open_options_video_confirm_world(&defs, &scene, size)?;
            build_options_document(&world.ui, size.0, size.1)
        }
        "inventory" => {
            let (mut world, reg) = open_inventory_world(&defs, &scene)?;
            build_inventory_document(&mut world, &reg, size.0, size.1)
        }
        // Collapsible-sections proof staging: the same
        // world with SPARE PARTS collapsed (cursor was on
        // the rock, so it lands on the next visible row).
        "inventory-collapsed" => {
            let (mut world, reg) = open_inventory_world(&defs, &scene)?;
            world.ui.toggle_inventory_section("spare_parts");
            build_inventory_document(&mut world, &reg, size.0, size.1)
        }
        "crafting" => {
            let (mut world, reg) = open_crafting_world(&defs, &scene)?;
            build_crafting_document(&mut world, &reg, size.0, size.1)
        }
        "crafting-req-materials" => {
            let (mut world, reg) =
                open_crafting_requirements_world(&defs, &scene, "materials")?;
            build_crafting_document(&mut world, &reg, size.0, size.1)
        }
        "crafting-req-skill" => {
            let (mut world, reg) = open_crafting_requirements_world(&defs, &scene, "skill")?;
            build_crafting_document(&mut world, &reg, size.0, size.1)
        }
        "character" => {
            let (mut world, reg) = open_character_world(&defs, &scene)?;
            build_character_document(&mut world, &reg, size.0, size.1)
        }
        "pickup" | "transfer" => {
            let (mut world, reg) = open_pickup_world(&defs, &scene)?;
            build_selector_document(&mut world, &reg, size.0, size.1)
        }
        // Amount-popup staging: transfer screen on the rock
        // pile, explicit amount option opened (`a`), amount
        // lowered to 3 of 5.
        "transfer-amount" => {
            let (mut world, reg) = open_pickup_world(&defs, &scene)?;
            for c in "a--".chars() {
                world.apply_input(&reg, &key_input(c));
            }
            build_selector_document(&mut world, &reg, size.0, size.1)
        }
        "palette" => {
            let (world, _reg) = open_palette_world(&defs, &scene)?;
            build_palette_document(&world, size.0, size.1)
        }
        "look" => {
            let (world, reg) = open_look_world(&defs, &scene)?;
            build_look_document(&world, &reg, size.0, size.1)
        }
        "targeting" => {
            let (world, reg) = open_targeting_world(&defs, &scene)?;
            build_look_document(&world, &reg, size.0, size.1)
        }
        "main-menu" => {
            let (world, reg) = open_main_menu_world(&defs, &scene)?;
            build_main_menu_document(&world, &reg, size.0, size.1)
        }
        other => {
            return Err(format!(
                "unknown Blitz menu {other:?} (\"options\", \"inventory\", \"inventory-collapsed\", \"crafting\", \"crafting-req-materials\", \"crafting-req-skill\", \"character\", \"pickup\" or \"palette\")"
            ))
        }
    };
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

/// Document selectors for the selectable Options rows, in cursor
/// order (0 = Modern radio, 1 = Classic radio, 2..4 = overrides,
/// 5..6 = video rows, slice 2; 7..8 = Keep/Revert, slice 4 —
/// present in the document only while a confirm is pending).
pub const OPTIONS_ROW_SELECTORS: [&str; 9] = [
    "#modern-radio",
    "#classic-radio",
    "#ov-inventory",
    "#ov-crafting",
    "#ov-character",
    "#video-mode",
    "#video-resolution",
    "#video-keep",
    "#video-revert",
];

/// The grid rows those rows live on — must match
/// `Ui::OPTIONS_SELECT_ROWS` ([5, 8, 14, 15, 16, 19, 20, 22, 23]).
/// The forwarding layer translates a document hit into the grid
/// click for that row.
pub const OPTIONS_GRID_ROWS: [usize; 9] = [5, 8, 14, 15, 16, 19, 20, 22, 23];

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

/// Map a hit node to a `MenuView` row index, by element id
/// (the live loop's resolver: row ids come from the payload,
/// not from a hardcoded selector table). Walks up from text
/// nodes to the row element, like `row_for_node`.
pub fn row_for_node_in(doc: &HtmlDocument, view: &MenuViewT, mut node: NodeId) -> Option<usize> {
    let rows = view.rows.as_deref()?;
    for _ in 0..4 {
        for (i, row) in rows.iter().enumerate() {
            let Some(id) = row.id.as_deref() else { continue };
            if doc.query_selector(&format!("#{id}")).ok().flatten() == Some(node) {
                return Some(i);
            }
        }
        node = doc.get_node(node)?.parent_node()?.id;
    }
    None
}

/// Hit-test a document point against a `MenuView`: update
/// `:hover`, then resolve to a row index, if it hit one.
pub fn row_at_point_in(
    doc: &mut HtmlDocument,
    view: &MenuViewT,
    x: f32,
    y: f32,
) -> Option<usize> {
    doc.set_hover_to(x, y);
    let hit = doc.hit(x, y)?;
    row_for_node_in(doc, view, hit.node_id)
}

/// Synthesise the grid click input for a document click,
/// from the `MenuView` payload alone (the live loop has no
/// sim): hover updates, the point hit-tests to a row, and
/// the returned input is exactly the grid menu's click for
/// that row (`grid_row`/`cell_w`/`cell_h` ride the wire for
/// this). The caller forwards it on the live input channel;
/// the sim applies it on the same rules path, at the same
/// zero turn cost, as a grid click. `None` = the point hit
/// no row (or a row with no grid row): the click is the
/// menu's, never a camera drag.
pub fn menu_click_input(
    doc: &mut HtmlDocument,
    view: &MenuViewT,
    x: f32,
    y: f32,
) -> Option<(usize, InputT)> {
    let row = row_at_point_in(doc, view, x, y)?;
    let grid_row = view.rows.as_deref()?.get(row)?.grid_row;
    if grid_row < 0 || view.cell_w == 0 || view.cell_h == 0 {
        return None;
    }
    let px = 5 * view.cell_w as i32;
    let py = grid_row * view.cell_h as i32 + view.cell_h as i32 / 2;
    Some((row, mouse_input(px, py)))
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
// Slice 2 input forwarding: Modern Inventory document hits ->
// the same sim inputs the keys send. Section-heading clicks
// toggle collapse in the sim display state (view state
// only, no turn; inert while a search filter overrides
// collapse). Tab clicks cycle Tab
// keys to the target tab, row clicks walk j/k to the row,
// verb clicks send Enter + the verb's menu hotkey (the
// item-action confirm path — same rules, same turn cost),
// search clicks send `/`. Right-click on a row selects it
// and opens item-action (mockup 01's footer); Classic's
// grid right-click (back out) is a different renderer and
// is untouched. Keyboard events fall through unchanged:
// j/k and arrows move, `/` + typing filters live (Enter
// opens item-action, it never commits the filter — INV-07),
// Enter opens item-action, Esc backs out.
// ---------------------------------------------------------------------

/// What an Inventory document hit resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InventoryHit {
    /// Category tab index (into `INVENTORY_TABS`).
    Tab(usize),
    /// A category heading's [-]/[+] toggle, carrying the
    /// lowercased category id (the sim's collapse key).
    SectionToggle(String),
    /// Item-row ordinal in the display model.
    Row(usize),
    /// An applicable verb of the cursor item.
    Verb(ItemVerb),
    /// The Examine button (detail pane is the examination;
    /// no sim input, no turn).
    Examine,
    /// The search box.
    Search,
}

fn inventory_hit_for_id(id: &str) -> Option<InventoryHit> {
    if id == "inv-search" || id == "inv-match-count" {
        return Some(InventoryHit::Search);
    }
    if let Some(slug) = id
        .strip_prefix("inv-toggle-")
        .or_else(|| id.strip_prefix("inv-heading-"))
    {
        return Some(InventoryHit::SectionToggle(slug.to_string()));
    }
    if let Some(name) = id.strip_prefix("tab-") {
        return INVENTORY_TABS
            .iter()
            .position(|t| t.to_ascii_lowercase() == name)
            .map(InventoryHit::Tab);
    }
    if let Some(n) = id.strip_prefix("inv-row-") {
        return n.parse::<usize>().ok().map(InventoryHit::Row);
    }
    if let Some(slug) = id.strip_prefix("verb-") {
        if slug == "examine" {
            return Some(InventoryHit::Examine);
        }
        return [
            ItemVerb::Wield,
            ItemVerb::Wear,
            ItemVerb::TakeOff,
            ItemVerb::Consume,
            ItemVerb::Apply,
            ItemVerb::Read,
            ItemVerb::Disassemble,
            ItemVerb::Throw,
            ItemVerb::Drop,
        ]
        .into_iter()
        .find(|v| v.menu_label().replace(' ', "-") == slug)
        .map(InventoryHit::Verb);
    }
    None
}

/// Hit-test an Inventory document point: update `:hover`,
/// then walk up from the hit node to the element carrying a
/// known inventory id.
pub fn inventory_hit_at_point(
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
) -> Option<InventoryHit> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(hit) = inventory_hit_for_id(id) {
                return Some(hit);
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

fn select_row(world: &mut World, reg: &DefRegistry, ordinal: usize) {
    let view = world.ui_view(reg);
    world.ui.sel_ensure(&view);
    let cursor = world.ui.cursor();
    let (key, steps) = if ordinal >= cursor {
        ('j', ordinal - cursor)
    } else {
        ('k', cursor - ordinal)
    };
    for _ in 0..steps {
        world.apply_input(reg, &key_input(key));
    }
}

/// Forward an Inventory document click at (x, y) to the sim
/// as the equivalent key inputs. `button` is the mouse
/// button (0 = left, 2 = right, matching the sim's
/// MouseButton convention). Returns the resolved hit, or
/// None if the point hit no inventory control.
pub fn forward_inventory_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<InventoryHit> {
    let hit = inventory_hit_at_point(doc, x, y)?;
    match hit.clone() {
        InventoryHit::SectionToggle(category) => {
            if button != 0 {
                return None;
            }
            // View state only, no turn. Inert during an
            // active search filter (search overrides
            // collapse; the sim enforces it).
            world.ui.toggle_inventory_section(&category);
        }
        InventoryHit::Tab(target) => {
            if button != 0 {
                return None;
            }
            let steps =
                (target + INVENTORY_TABS.len() - world.ui.inventory_tab())
                    % INVENTORY_TABS.len();
            for _ in 0..steps {
                world.apply_input(reg, &key_code_input(0x1003)); // KEY_TAB
            }
        }
        InventoryHit::Row(ordinal) => {
            select_row(world, reg, ordinal);
            if button == 2 {
                // Right-click: actions (mockup 01 footer).
                world.apply_input(reg, &enter_input());
            } else if button != 0 {
                return None;
            }
        }
        InventoryHit::Verb(verb) => {
            if button != 0 {
                return None;
            }
            // Enter opens item-action for the cursor item;
            // the verb's menu hotkey confirms it — exactly
            // the Classic key path, same turn cost. Only
            // verbs the detail pane offered reach here, and
            // those are `item_action_entries` verbatim.
            let view = world.ui_view(reg);
            world.ui.sel_ensure(&view);
            let src = world.ui.cursor_source()?;
            let entry = world
                .item_action_entries(reg, src)
                .into_iter()
                .find(|e| e.verb == verb)?;
            world.apply_input(reg, &enter_input());
            world.apply_input(reg, &key_input(entry.key));
        }
        InventoryHit::Examine => {
            if button != 0 {
                return None;
            }
            // No sim input: the detail pane already shows
            // the examination (INV-09, no Classic path).
        }
        InventoryHit::Search => {
            if button != 0 {
                return None;
            }
            if !world.ui.sel_editing() {
                world.apply_input(reg, &key_input('/'));
            }
        }
    }
    Some(hit)
}

// ---------------------------------------------------------------------
// Slice 5: selectors + command palette documents.
// ---------------------------------------------------------------------

/// Modern transfer document (FO4 rework, Joey 2026-12-08:
/// "Copy the interaction from fallout 4"): MY INVENTORY
/// left, GROUND right, flat alphabetical lists with
/// category arrows at the titles, selected-item detail
/// between/below the panels, FO4 footer (TRANSFER / TAKE
/// ALL / SORT / EXIT). Clicking a row moves the whole
/// stack at once — no marks, no confirm step, no search
/// box. A stack also shows an explicit "Take amount…" /
/// "Drop amount…" option (detail pane + footer, Joey
/// 2026-12-09) opening the popup amount chooser.
pub fn transfer_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let focus = world.ui.transfer_focus();
    let mut panels = String::new();
    for side in [TransferSide::Inventory, TransferSide::Ground] {
        let (slug, title) = match side {
            TransferSide::Inventory => ("left", "MY INVENTORY"),
            TransferSide::Ground => ("right", "GROUND"),
        };
        let cat = INVENTORY_TABS[world.ui.transfer_category(side)];
        let rows = world.ui.transfer_rows(&view, side);
        let src = world.ui.transfer_source(&view, side);
        let cursor = world.ui.transfer_cursor(side);
        let focused = if focus == side { " focused" } else { "" };
        let mut rows_html = String::new();
        if rows.is_empty() {
            rows_html.push_str(r#"<div class="tr-empty">(empty)</div>"#);
        }
        for (ordinal, &src_i) in rows.iter().enumerate() {
            let Some(item) = src.get(src_i) else { continue };
            let sel = if ordinal == cursor { " selected" } else { "" };
            let count = if item.count > 1 {
                format!(" ({})", item.count)
            } else {
                String::new()
            };
            let tags = format!(
                "{}{}",
                if item.worn { r#" <span class="tr-tag">[worn]</span>"# } else { "" },
                if item.wielded { r#" <span class="tr-tag">[wielded]</span>"# } else { "" },
            );
            rows_html.push_str(&format!(
                r#"<div class="tr-row{sel}" id="tr-row-{slug}-{ordinal}"><span class="tr-name">{}{count}{tags}</span><span class="tr-weight">{:.2} kg</span></div>"#,
                escape_html(&item.name),
                kg(item.weight_g * item.count as u64),
            ));
        }
        let foot = match side {
            TransferSide::Inventory => format!(
                r#"<div class="tr-capacity">Weight {:.1}/{:.1} lbs</div>"#,
                lbs(view.carried_weight_g),
                lbs(view.weight_capacity_g)
            ),
            TransferSide::Ground => format!(
                r#"<div class="tr-capacity">Sort: {}</div>"#,
                world.ui.transfer_sort().name()
            ),
        };
        panels.push_str(&format!(
            r#"<section id="tr-panel-{slug}" class="panel tr-panel{focused}">
  <div class="tr-title"><span class="tr-cat-arrow" id="tr-cat-{slug}-prev">&lt;</span> {title}: {cat} <span class="tr-cat-arrow" id="tr-cat-{slug}-next">&gt;</span></div>
  <div class="tr-rows">{rows_html}</div>
  {foot}
</section>"#
        ));
    }
    let detail_html = match world.ui.transfer_selected(&view) {
        Some((side, _src, item)) => {
            let count = if item.count > 1 {
                format!(" ({})", item.count)
            } else {
                String::new()
            };
            let description = if item.description.is_empty() {
                "(no description in defs)".to_string()
            } else {
                escape_html(&item.description)
            };
            let value = match item.price_cents {
                Some(price) => format!(
                    r#"<div>Value <span class="stat-value">${}.{:02}</span></div>"#,
                    price.abs() / 100,
                    price.abs() % 100
                ),
                None => String::new(),
            };
            // Explicit amount option (Joey 2026-12-09):
            // visible for a stack before any transfer
            // click; opens the popup amount chooser.
            let amount_option = if item.count > 1 {
                let verb = match side {
                    TransferSide::Ground => "Take",
                    TransferSide::Inventory => "Drop",
                };
                format!(
                    r#"<div class="verb-button primary" id="tr-amount-option">{verb} amount…</div>"#
                )
            } else {
                String::new()
            };
            format!(
                r#"<h1>{}{count}</h1>
<p id="tr-description">{description}</p>
<div class="detail-stats"><div>Weight <span class="stat-value">{:.2} kg</span></div>
<div>Volume <span class="stat-value">{:.2} L</span></div>{value}</div>{amount_option}"#,
                escape_html(&item.name),
                kg(item.weight_g),
                item.volume_ml as f64 / 1000.0,
            )
        }
        None => "<h1>(nothing selected)</h1>".to_string(),
    };
    let prompt_html = match world.ui.transfer_prompt() {
        Some(prompt) => format!(
            r#"<div id="tr-prompt-backdrop"><div id="tr-prompt"><div class="tr-prompt-title">{} amount: {}</div>
<div class="tr-prompt-qty"><span class="qty-button" id="tr-prompt-minus">-</span><span class="tr-prompt-amount">{} / {}</span><span class="qty-button" id="tr-prompt-plus">+</span></div>
<div class="tr-prompt-buttons"><span class="verb-button" id="tr-prompt-one">1</span><span class="verb-button" id="tr-prompt-half">Half</span><span class="verb-button" id="tr-prompt-all">All</span></div>
<div class="tr-prompt-buttons"><span class="verb-button primary" id="tr-prompt-confirm">{} {}</span><span class="verb-button" id="tr-prompt-cancel">Cancel</span></div></div></div>"#,
            prompt.verb(),
            escape_html(&prompt.name),
            prompt.qty,
            prompt.count,
            prompt.verb(),
            prompt.qty,
        ),
        None => String::new(),
    };
    // Footer amount option, stacks only (mirrors the grid).
    let amount_foot = match world.ui.transfer_selected(&view) {
        Some((side, _src, item)) if item.count > 1 => {
            let verb = match side {
                TransferSide::Ground => "TAKE",
                TransferSide::Inventory => "DROP",
            };
            format!(r#"<span class="tr-foot" id="tr-amount">{verb} AMOUNT…</span>"#)
        }
        _ => String::new(),
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{SELECTORS_CSS}</style></head>
<body><main id="transfer">
  <div id="tr-panels">{panels}</div>
  <aside id="tr-detail" class="panel">{detail_html}</aside>
  <footer id="tr-footer"><span class="tr-foot" id="tr-transfer">TRANSFER</span>{amount_foot}<span class="tr-foot" id="tr-take-all">TAKE ALL</span><span class="tr-foot" id="tr-sort">SORT</span><span class="tr-foot" id="tr-exit">EXIT</span></footer>
  {prompt_html}
</main></body></html>"#
    )
}

/// Modern selector document (Pickup / Drop / DropAdjacent /
/// VerbSelect, mockup 06): search + match count, Mark all,
/// quantity prompt, collapsible category sections, checkbox
/// rows (no invlet letters), detail/actions pane. Built
/// from the same display model the grid fallback mirrors.
pub fn selector_html(world: &mut World, reg: &DefRegistry) -> String {
    // Pickup/Drop/DropAdjacent in Modern are the FO4
    // transfer screen; VerbSelect keeps mockup 06 below.
    if world.ui.is_transfer() {
        return transfer_html(world, reg);
    }
    let view = world.ui_view(reg);
    world.ui.sel_ensure(&view);
    let state = world.ui.state();
    let selector = state.is_selector();
    let title = match state {
        sim::ui::UiState::Pickup => "Pick up".to_string(),
        sim::ui::UiState::Drop => "Drop".to_string(),
        sim::ui::UiState::DropAdjacent => "Drop adjacent".to_string(),
        _ => world.ui.verb().title().to_string(),
    };
    let src: &[sim::ui::UiItemRow] = match state {
        sim::ui::UiState::Pickup => &view.ground_rows,
        sim::ui::UiState::VerbSelect => &view.verb_rows,
        _ => &view.carried_rows,
    };
    let cursor = world.ui.cursor();
    let matches = world.ui.sel_match_count();
    let match_word = if matches == 1 { "match" } else { "matches" };
    let search = world.ui.sel_filter_text().to_string();
    let search_inner = if search.is_empty() {
        r#"<span class="placeholder">type to filter</span>"#.to_string()
    } else {
        escape_html(&search)
    };
    let display: Vec<SelRow> = world.ui.sel_display_rows().to_vec();
    let mut rows_html = String::new();
    let mut ordinal = 0usize;
    for row in &display {
        match row {
            SelRow::Heading { name, category, collapsed, count } => {
                let glyph = if *collapsed { "[+]" } else { "[-]" };
                let count_txt = if *collapsed {
                    format!(" ({count})")
                } else {
                    String::new()
                };
                let slug = category.to_ascii_lowercase();
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="sel-heading-{slug}"><span class="section-toggle" id="sel-toggle-{slug}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(name)
                ));
            }
            SelRow::Item(src_i) => {
                if let Some(item) = src.get(*src_i) {
                    let sel = if ordinal == cursor { " selected" } else { "" };
                    let count = if item.count > 1 {
                        format!(" x{}", item.count)
                    } else {
                        String::new()
                    };
                    let check = if selector {
                        format!(
                            r#"<span class="item-check">[{}]</span>"#,
                            if world.ui.is_marked(*src_i) { "x" } else { " " }
                        )
                    } else {
                        String::new()
                    };
                    let take = if selector && world.ui.sel_quantity(*src_i) > 1 {
                        format!(" (take {})", world.ui.sel_quantity(*src_i))
                    } else {
                        String::new()
                    };
                    rows_html.push_str(&format!(
                        r#"<div class="item-row{sel}" id="sel-row-{ordinal}">{check}<span class="item-name">{}{count}{take}</span><span class="item-weight">{:.2} kg</span><span class="item-volume">{:.2} L</span></div>"#,
                        escape_html(&item.name),
                        kg(item.weight_g * item.count as u64),
                        item.volume_ml as f64 * item.count as f64 / 1000.0,
                    ));
                }
                ordinal += 1;
            }
        }
    }
    if matches == 0 {
        rows_html.push_str(r#"<div class="worn-empty">(no matches)</div>"#);
    }
    let cursor_src = world.ui.cursor_source();
    let qty_controls = if selector {
        let (qty, count) = match cursor_src.and_then(|s| src.get(s).map(|r| (s, r))) {
            Some((s, row)) => (world.ui.sel_quantity(s), row.count),
            None => (0, 0),
        };
        format!(
            r#"<div class="control-button" id="sel-mark-all">Mark all</div><span class="qty-prompt">Quantity: [ {qty} / {count} ]</span><div class="qty-button" id="sel-qty-minus">-</div><div class="qty-button" id="sel-qty-plus">+</div>"#
        )
    } else {
        r#"<span class="qty-prompt">Only eligible items are listed.</span>"#.to_string()
    };
    let vol_ml: u64 = view
        .carried_rows
        .iter()
        .map(|x| x.volume_ml * x.count as u64)
        .sum();
    let capacity = format!(
        "Capacity: {:.1} / {:.1} lbs&nbsp;&nbsp;&nbsp;Volume: {:.2} L",
        lbs(view.carried_weight_g),
        lbs(view.weight_capacity_g),
        vol_ml as f64 / 1000.0
    );
    let confirm_label = match state {
        sim::ui::UiState::Pickup => "Take (pick up)".to_string(),
        sim::ui::UiState::Drop => "Drop".to_string(),
        sim::ui::UiState::DropAdjacent => "Drop adjacent...".to_string(),
        _ => {
            let mut label = world.ui.verb().menu_label().to_string();
            if let Some(first) = label.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            label
        }
    };
    let detail_html = match cursor_src.and_then(|s| src.get(s)) {
        Some(item) => {
            let count = if item.count > 1 {
                format!(" x{}", item.count)
            } else {
                String::new()
            };
            let description = if item.description.is_empty() {
                "(no description in defs)".to_string()
            } else {
                escape_html(&item.description)
            };
            format!(
                r#"<h1>{}{count} - actions</h1>
<p id="sel-description">{description}</p>
<div class="detail-stats"><div>Weight <span class="stat-value">{:.2} kg each</span></div>
<div>Volume <span class="stat-value">{:.2} L each</span></div></div>
<div class="verb-button primary" id="sel-confirm">{confirm_label}</div>
<div class="verb-button" id="sel-mark-all-2">Mark all</div>
<p class="verb-note">{} marked. Enter confirms; quantity costs a turn per unit beyond the first stack.</p>"#,
                escape_html(&item.name),
                kg(item.weight_g),
                item.volume_ml as f64 / 1000.0,
                world.ui.marked_count(),
            )
        }
        None => format!(
            r#"<h1>(nothing selected)</h1>
<div class="verb-button primary" id="sel-confirm">{confirm_label}</div>"#
        ),
    };
    let footer = if selector {
        "Click: mark&nbsp;&nbsp;, mark all&nbsp;&nbsp;+/- quantity&nbsp;&nbsp;/ search&nbsp;&nbsp;Enter: confirm&nbsp;&nbsp;Esc: back"
    } else {
        "Click: select&nbsp;&nbsp;/ search&nbsp;&nbsp;Enter: confirm&nbsp;&nbsp;Esc: back"
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{SELECTORS_CSS}</style></head>
<body><main id="selector">
  <section id="sel-list-panel" class="panel">
    <h1>{title}</h1>
    <div class="search-row"><span class="search-label">Search</span><div id="sel-search">{search_inner}<span id="sel-match-count">{matches} {match_word}</span></div></div>
    <div class="controls-row">{qty_controls}</div>
    <div class="capacity-line">{capacity}</div>
    <div id="sel-rows">{rows_html}</div>
    <footer>{footer}</footer>
  </section>
  <aside id="sel-detail" class="panel">{detail_html}</aside>
</main></body></html>"#
    )
}

pub fn build_selector_document(
    world: &mut World,
    reg: &DefRegistry,
    width: u32,
    height: u32,
) -> HtmlDocument {
    let html = selector_html(world, reg);
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&html, config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Modern item-action document (mockup 06 right panel):
/// the cursor item and exactly its applicable verbs.
pub fn item_action_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let item_name = world
        .ui
        .action_source()
        .and_then(|s| view.carried_rows.get(s))
        .map(|r| r.name.clone())
        .unwrap_or_default();
    let mut verbs = String::new();
    for (i, entry) in view.action_entries.iter().enumerate() {
        let mut label = entry.verb.menu_label().to_string();
        if let Some(first) = label.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let slug = entry.verb.menu_label().replace(' ', "-");
        let primary = if i == 0 { " primary" } else { "" };
        let sel = if i == world.ui.action_cursor() { " selected" } else { "" };
        verbs.push_str(&format!(
            r#"<div class="verb-button{primary}{sel}" id="sel-verb-{slug}">{label} ({})</div>"#,
            entry.key
        ));
    }
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{SELECTORS_CSS}</style></head>
<body><main id="selector">
  <section id="sel-detail" class="panel">
    <h1>{} - actions</h1>
    <div id="sel-verbs">{verbs}</div>
    <p class="verb-note">Only verbs that apply to {} are listed. Esc: back</p>
  </section>
</main></body></html>"#,
        escape_html(&item_name),
        escape_html(&item_name),
    )
}

pub fn build_item_action_document(
    world: &mut World,
    reg: &DefRegistry,
    width: u32,
    height: u32,
) -> HtmlDocument {
    let html = item_action_html(world, reg);
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&html, config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// What a click in a Modern selector document hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectorHit {
    Row(usize),
    SectionToggle(String),
    Search,
    MarkAll,
    QtyMinus,
    QtyPlus,
    Confirm,
    Verb(ItemVerb),
    /// Transfer row: (side, ordinal in that panel's list).
    TransferRow(TransferSide, usize),
    /// Category arrow: (side, delta).
    TransferCategory(TransferSide, i32),
    TakeAll,
    TransferSort,
    TransferExit,
    PromptMinus,
    PromptPlus,
    PromptConfirm,
    PromptCancel,
    /// Explicit "Take/Drop amount…" option (Joey
    /// 2026-12-09): opens the popup amount chooser.
    AmountOption,
    /// Popup quick choice: set amount to 1 / half / all
    /// (encoded as the target quantity's kind).
    PromptQuick(PromptQuick),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptQuick {
    One,
    Half,
    All,
}

fn selector_hit_from_id(id: &str) -> Option<SelectorHit> {
    match id {
        "tr-take-all" => return Some(SelectorHit::TakeAll),
        "tr-sort" => return Some(SelectorHit::TransferSort),
        "tr-exit" => return Some(SelectorHit::TransferExit),
        "tr-transfer" => return Some(SelectorHit::Confirm),
        "tr-prompt-minus" => return Some(SelectorHit::PromptMinus),
        "tr-prompt-plus" => return Some(SelectorHit::PromptPlus),
        "tr-prompt-confirm" => return Some(SelectorHit::PromptConfirm),
        "tr-prompt-cancel" => return Some(SelectorHit::PromptCancel),
        "tr-amount-option" | "tr-amount" => return Some(SelectorHit::AmountOption),
        "tr-prompt-one" => return Some(SelectorHit::PromptQuick(PromptQuick::One)),
        "tr-prompt-half" => return Some(SelectorHit::PromptQuick(PromptQuick::Half)),
        "tr-prompt-all" => return Some(SelectorHit::PromptQuick(PromptQuick::All)),
        "tr-cat-left-prev" => {
            return Some(SelectorHit::TransferCategory(TransferSide::Inventory, -1))
        }
        "tr-cat-left-next" => {
            return Some(SelectorHit::TransferCategory(TransferSide::Inventory, 1))
        }
        "tr-cat-right-prev" => {
            return Some(SelectorHit::TransferCategory(TransferSide::Ground, -1))
        }
        "tr-cat-right-next" => {
            return Some(SelectorHit::TransferCategory(TransferSide::Ground, 1))
        }
        _ => {}
    }
    if let Some(rest) = id.strip_prefix("tr-row-") {
        if let Some(n) = rest.strip_prefix("left-") {
            return n
                .parse::<usize>()
                .ok()
                .map(|o| SelectorHit::TransferRow(TransferSide::Inventory, o));
        }
        if let Some(n) = rest.strip_prefix("right-") {
            return n
                .parse::<usize>()
                .ok()
                .map(|o| SelectorHit::TransferRow(TransferSide::Ground, o));
        }
        return None;
    }
    match id {
        "sel-search" | "sel-match-count" => return Some(SelectorHit::Search),
        "sel-mark-all" | "sel-mark-all-2" => return Some(SelectorHit::MarkAll),
        "sel-qty-minus" => return Some(SelectorHit::QtyMinus),
        "sel-qty-plus" => return Some(SelectorHit::QtyPlus),
        "sel-confirm" => return Some(SelectorHit::Confirm),
        _ => {}
    }
    if let Some(slug) = id
        .strip_prefix("sel-toggle-")
        .or_else(|| id.strip_prefix("sel-heading-"))
    {
        return Some(SelectorHit::SectionToggle(slug.to_string()));
    }
    if let Some(n) = id.strip_prefix("sel-row-") {
        return n.parse::<usize>().ok().map(SelectorHit::Row);
    }
    if let Some(slug) = id.strip_prefix("sel-verb-") {
        return [
            ItemVerb::Wield,
            ItemVerb::Wear,
            ItemVerb::TakeOff,
            ItemVerb::Consume,
            ItemVerb::Apply,
            ItemVerb::Read,
            ItemVerb::Disassemble,
            ItemVerb::Throw,
            ItemVerb::Drop,
        ]
        .into_iter()
        .find(|v| v.menu_label().replace(' ', "-") == slug)
        .map(SelectorHit::Verb);
    }
    None
}

pub fn selector_hit_at(
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
) -> Option<SelectorHit> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(hit) = selector_hit_from_id(id) {
                return Some(hit);
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Forward a selector document click as the equivalent sim
/// inputs: row click selects and toggles the mark (Space),
/// Mark all is `,`, quantity buttons are `+`/`-`, Confirm
/// is Enter (the world executes), a verb button is its
/// item-action hotkey.
pub fn forward_selector_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<SelectorHit> {
    if button != 0 {
        return None;
    }
    let hit = selector_hit_at(doc, x, y)?;
    match hit.clone() {
        SelectorHit::Row(ordinal) => {
            select_row(world, reg, ordinal);
            if world.ui.state().is_selector() {
                world.apply_input(reg, &key_input(' '));
            }
        }
        SelectorHit::SectionToggle(category) => {
            world.ui.toggle_selector_section(&category);
        }
        SelectorHit::Search => {
            if !world.ui.sel_editing() {
                world.apply_input(reg, &key_input('/'));
            }
        }
        SelectorHit::MarkAll => {
            world.apply_input(reg, &key_input(','));
        }
        SelectorHit::QtyMinus => {
            world.apply_input(reg, &key_input('-'));
        }
        SelectorHit::QtyPlus => {
            world.apply_input(reg, &key_input('+'));
        }
        SelectorHit::Confirm => {
            world.apply_input(reg, &enter_input());
        }
        SelectorHit::TransferRow(side, ordinal) => {
            // FO4: click moves the item — whole stack at
            // once. Select it, then Enter (the world's
            // transfer path). Partial amounts go through
            // the explicit amount option's popup.
            let view = world.ui_view(reg);
            world.ui.set_transfer_cursor(&view, side, ordinal);
            world.apply_input(reg, &enter_input());
        }
        SelectorHit::TransferCategory(side, delta) => {
            let view = world.ui_view(reg);
            world.ui.cycle_transfer_category(&view, side, delta);
        }
        SelectorHit::TakeAll => {
            // Mouse-only action (FO4's R key removed
            // 2026-12-09): call the world path directly,
            // same rules/turn cost as the grid click.
            world.transfer_take_all(reg);
        }
        SelectorHit::TransferSort => {
            let view = world.ui_view(reg);
            world.ui.cycle_transfer_sort(&view);
        }
        SelectorHit::TransferExit => {
            world.apply_input(reg, &key_code_input(0x1001));
        }
        SelectorHit::PromptMinus => {
            world.apply_input(reg, &key_input('-'));
        }
        SelectorHit::PromptPlus => {
            world.apply_input(reg, &key_input('+'));
        }
        SelectorHit::PromptConfirm => {
            world.apply_input(reg, &enter_input());
        }
        SelectorHit::PromptCancel => {
            world.apply_input(reg, &key_code_input(0x1001));
        }
        SelectorHit::AmountOption => {
            // Open the popup amount chooser for the
            // selected stack; no turn, nothing moves.
            let view = world.ui_view(reg);
            world.ui.open_transfer_prompt(&view);
        }
        SelectorHit::PromptQuick(quick) => {
            if let Some(prompt) = world.ui.transfer_prompt() {
                let qty = match quick {
                    PromptQuick::One => 1,
                    PromptQuick::Half => (prompt.count / 2).max(1),
                    PromptQuick::All => prompt.count,
                };
                world.ui.set_transfer_prompt_qty(qty);
            }
        }
        SelectorHit::Verb(verb) => {
            let src = world.ui.action_source()?;
            let entry = world
                .item_action_entries(reg, src)
                .into_iter()
                .find(|e| e.verb == verb)?;
            world.apply_input(reg, &key_input(entry.key));
        }
    }
    Some(hit)
}

/// Command palette document (mockup 04): query line,
/// filtered entries with key hints, over the world.
pub fn palette_html(world: &World) -> String {
    let query = world.ui.palette_query().to_string();
    let query_inner = if query.is_empty() {
        r#"<span class="placeholder">type what you want to do</span>"#.to_string()
    } else {
        escape_html(&query)
    };
    let entries = world.ui.palette_entries();
    let cursor = world.ui.palette_cursor();
    // Window around the cursor (the document shows a page;
    // the sim list is the whole filtered set).
    let page = 14usize;
    let top = if cursor >= page { cursor + 1 - page } else { 0 };
    let mut rows = String::new();
    if entries.is_empty() {
        rows.push_str(r#"<div class="pal-empty">(no matching commands)</div>"#);
    }
    for (i, entry) in entries.iter().enumerate().skip(top).take(page) {
        let sel = if i == cursor { " selected" } else { "" };
        rows.push_str(&format!(
            r#"<div class="pal-row{sel}" id="pal-row-{i}"><span class="pal-label">{}</span><span class="pal-detail">&nbsp;- {}</span><span class="pal-key">{}</span></div>"#,
            escape_html(&entry.label),
            escape_html(&entry.detail),
            escape_html(&entry.key_hint),
        ));
    }
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{PALETTE_CSS}</style></head>
<body><main id="palette">
  <section id="pal-panel">
    <div id="pal-query">&gt; {query_inner}</div>
    <div id="pal-rows">{rows}</div>
    <footer><span class="accent">Type what you want to do. No hotkey to memorize.</span><br>Every palette entry runs the same action as its key. F4 or Esc: back</footer>
  </section>
</main></body></html>"#
    )
}

pub fn build_palette_document(
    world: &World,
    width: u32,
    height: u32,
) -> HtmlDocument {
    let html = palette_html(world);
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&html, config);
    doc.resolve_and_settle(0.0, None);
    doc
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteHit {
    Row(usize),
}

pub fn palette_hit_at(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<PaletteHit> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(n) = id.strip_prefix("pal-row-") {
                return n.parse::<usize>().ok().map(PaletteHit::Row);
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Forward a palette row click: select the entry, then
/// Enter — the world executes it through its key's path.
pub fn forward_palette_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<PaletteHit> {
    if button != 0 {
        return None;
    }
    let hit = palette_hit_at(doc, x, y)?;
    let PaletteHit::Row(idx) = hit;
    world.ui.set_palette_cursor(idx);
    world.apply_input(reg, &enter_input());
    Some(hit)
}

/// Capture staging: the FO4 transfer screen on the rock
/// tile (wear t-shirt + backpack so the left panel marks
/// worn rows, hhhh west, g) — inventory left, rock pile
/// right, rock selected with its detail. Real inputs only.
pub fn open_pickup_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for _ in 0..2 {
        world.apply_input(&reg, &key_input('W'));
        world.apply_input(&reg, &enter_input());
    }
    for c in "hhhhg".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Pickup {
        return Err("staging did not leave Pickup open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern command palette, query "eat"
/// typed (mockup 04's composition).
pub fn open_palette_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_code_input(0x1104)); // F4 = KEY_F1+3
    for c in "eat".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Palette {
        return Err("staging did not leave the palette open".to_string());
    }
    Ok((world, reg))
}

// ---------------------------------------------------------------------
// Slice 6 — remaining menus in Blitz: LookAround /
// ExtendedDesc / Targeting, WaitMenu, MessageLog,
// MainMenu. Mouse-first, no key letters next to items;
// every click forwards the same sim input the key path
// sends (same rules, same turn cost). These menus follow
// the global style only (no per-menu override rows —
// decision, marked; same as selectors/palette).
// ---------------------------------------------------------------------

pub const REMAINING_CSS: &str = include_str!("../assets/menus/remaining.css");

fn rem_doc(body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html><head><style>{REMAINING_CSS}</style></head>\n<body>{body}</body></html>"
    )
}

fn build_remaining_document(html: &str, width: u32, height: u32) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(html, config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Direction pad (mouse equivalent of the vi/arrow look
/// cursor keys; clicking a world tile also moves the
/// cursor through the engine picker, as Classic).
fn rem_pad_html() -> String {
    let cells = [
        (-1, -1, "↖"), (0, -1, "↑"), (1, -1, "↗"),
        (-1, 0, "←"), (0, 0, "·"), (1, 0, "→"),
        (-1, 1, "↙"), (0, 1, "↓"), (1, 1, "↘"),
    ];
    let mut out = String::from(r#"<div class="rem-pad">"#);
    for row in 0..3 {
        out.push_str(r#"<div class="rem-pad-row">"#);
        for (dx, dy, glyph) in &cells[row * 3..row * 3 + 3] {
            if *dx == 0 && *dy == 0 {
                out.push_str(&format!(r#"<div class="rem-pad-btn rem-dim">{glyph}</div>"#));
            } else {
                out.push_str(&format!(
                    r#"<div class="rem-pad-btn" id="rem-dir-{dx}-{dy}">{glyph}</div>"#
                ));
            }
        }
        out.push_str("</div>");
    }
    out.push_str("</div>");
    out
}

/// Look / targeting side panel: the tile's real info
/// lines (terrain/furniture/items/creatures with def
/// descriptions), plus targeting facts and buttons.
pub fn look_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let state = world.ui.state();
    let targeting = state == sim::ui::UiState::Targeting;
    let throw = world.ui.target_throw().is_some();
    let title = if targeting && throw {
        "Throw"
    } else if targeting {
        "Fire"
    } else {
        "Look around"
    };
    let mut info = String::new();
    if targeting {
        if let Some(t) = &view.target {
            if let Some(item) = &t.throw_item {
                info.push_str(&format!(
                    r#"<div class="rem-line rem-accent">Throwing: {}</div>"#,
                    esc(item)
                ));
            }
            if let Some(gun) = &t.gun_name {
                info.push_str(&format!(
                    r#"<div class="rem-line rem-accent">Weapon: {}</div>"#,
                    esc(gun)
                ));
                for (name, n, sel) in &t.ammo {
                    info.push_str(&format!(
                        r#"<div class="rem-line{}">Ammo: {} x{}{}</div>"#,
                        if *sel { " rem-accent" } else { " rem-dim" },
                        esc(name),
                        n,
                        if *sel { " (selected)" } else { "" }
                    ));
                }
                info.push_str(&format!(
                    r#"<div class="rem-line rem-accent">Mode: {}</div>"#,
                    esc(&t.mode)
                ));
            }
            info.push_str(&format!(
                r#"<div class="rem-line {}">Distance: {}.{} / {} tiles{}</div>"#,
                if t.in_range { "rem-accent" } else { "rem-warn" },
                t.distance_tenths / 10,
                (t.distance_tenths % 10).abs(),
                t.max_range,
                if t.in_range { "" } else { " (out of range)" }
            ));
        }
    }
    let mut lines = String::new();
    for line in &view.look_lines {
        let class = match line.kind {
            sim::ui::LookLineKind::Area => "rem-area",
            sim::ui::LookLineKind::Name => "rem-name",
            sim::ui::LookLineKind::Body => "rem-body",
            sim::ui::LookLineKind::Warn => "rem-warn",
        };
        lines.push_str(&format!(
            r#"<div class="rem-line {class}">{}</div>"#,
            esc(&line.text)
        ));
    }
    let buttons = if targeting && throw {
        r#"<div class="rem-btns"><div class="rem-btn primary" id="rem-confirm">Confirm throw</div><div class="rem-btn" id="rem-close">Cancel</div></div>"#.to_string()
    } else if targeting {
        r#"<div class="rem-btns"><div class="rem-btn primary" id="rem-confirm">Confirm target</div><div class="rem-btn" id="rem-ammo">Switch ammo</div><div class="rem-btn" id="rem-mode">Switch mode</div><div class="rem-btn" id="rem-close">Cancel</div></div>"#.to_string()
    } else {
        let fs = if world.ui.look_fast_scroll() { "on" } else { "off" };
        format!(
            r#"<div class="rem-btns"><div class="rem-btn primary" id="rem-extended">Extended description</div><div class="rem-btn" id="rem-blind">Blind throw</div></div><div class="rem-btns"><div class="rem-btn" id="rem-fast">Fast scroll: {fs}</div><div class="rem-btn" id="rem-close">Close</div></div>"#
        )
    };
    let pad = rem_pad_html();
    rem_doc(&format!(
        r#"<main class="rem-side"><section class="rem-panel">
<div class="rem-title">{title}</div>
{info}{lines}{buttons}{pad}
<div class="rem-footer">Movement keys, click a direction or a tile to move the cursor. Esc: {}</div>
</section></main>"#,
        if targeting { "cancel" } else { "close" }
    ))
}

pub fn build_look_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&look_html(world, reg), w, h)
}

/// Extended description: plain clickable tabs, tab text.
pub fn extended_desc_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let active = world.ui.desc_tab();
    let mut tabs = String::new();
    for tab in sim::ui::DescTab::ALL {
        let sel = if tab == active { " selected" } else { "" };
        tabs.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="rem-desc-{}">{}</div>"#,
            tab.key(),
            esc(tab.name())
        ));
    }
    let lines = active.lines(&view.look_desc);
    let body = if lines.is_empty() {
        format!(r#"<div class="rem-line rem-dim">{}</div>"#, esc(active.empty_text()))
    } else {
        lines
            .iter()
            .map(|l| {
                if l == "--" {
                    r#"<div class="rem-line rem-dim">———</div>"#.to_string()
                } else {
                    format!(r#"<div class="rem-line rem-body">{}</div>"#, esc(l))
                }
            })
            .collect()
    };
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-wide">
<div class="rem-title">Extended description</div>
<div class="rem-tabs">{tabs}</div>
{body}
<div class="rem-btns"><div class="rem-btn" id="rem-close">Back to look</div></div>
</section></main>"#
    ))
}

pub fn build_extended_desc_document(
    world: &World,
    reg: &DefRegistry,
    w: u32,
    h: u32,
) -> HtmlDocument {
    build_remaining_document(&extended_desc_html(world, reg), w, h)
}

/// Wait / sleep picker: clickable durations, no hotkey
/// letters; click executes through the entry's key path.
pub fn wait_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let title = if world.ui.wait_sleep() {
        "Sleep for how long?"
    } else {
        "Wait for how long?"
    };
    let cursor = world.ui.cursor();
    let mut rows = String::new();
    for (i, e) in view.wait_entries.iter().enumerate() {
        let sel = if i == cursor { " selected" } else { "" };
        rows.push_str(&format!(
            r#"<div class="rem-row{sel}" id="rem-wait-{i}"><span class="grow">{}</span></div>"#,
            esc(&e.label)
        ));
    }
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-narrow">
<div class="rem-title">{title}</div>
{rows}
<div class="rem-footer">Click a duration. Esc: cancel</div>
</section></main>"#
    ))
}

pub fn build_wait_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&wait_html(world, reg), w, h)
}

/// Message log: search box over the filtered, coalesced,
/// timestamped messages; scroll buttons; Esc back.
pub fn log_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let shown = world
        .ui
        .log_filter_edit()
        .unwrap_or_else(|| world.ui.log_filter())
        .to_string();
    let editing = world.ui.log_filter_edit().is_some();
    let filtered = world.ui.log_filtered_messages(&view);
    let matches = filtered.len();
    // Page: newest at the bottom, scroll_up pages back.
    let page = 26usize;
    let max_up = matches.saturating_sub(page);
    let up = world.ui.log_scroll_up().min(max_up);
    let end = matches - up;
    let start = end.saturating_sub(page);
    let mut rows = String::new();
    if matches == 0 {
        rows.push_str(r#"<div class="rem-line rem-dim">(no messages yet)</div>"#);
    }
    for m in &filtered[start..end] {
        rows.push_str(&format!(
            r#"<div class="rem-msg"><span class="rem-time">{}</span><span>{}</span></div>"#,
            esc(&m.time),
            esc(&m.with_count())
        ));
    }
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-wide">
<div class="rem-title">Message log</div>
<div class="rem-search" id="rem-log-search">Search: {}{} <span class="rem-dim">({matches} matches)</span></div>
{rows}
<div class="rem-btns"><div class="rem-btn" id="rem-log-clear">Clear search</div><div class="rem-btn" id="rem-log-up">Scroll up</div><div class="rem-btn" id="rem-log-down">Scroll down</div><div class="rem-btn" id="rem-close">Close</div></div>
<div class="rem-footer">Filter syntax matches Classic, including type: prefixes (e.g. good:). Esc: close</div>
</section></main>"#,
        esc(&shown),
        if editing { "▌" } else { "" }
    ))
}

pub fn build_log_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&log_html(world, reg), w, h)
}

fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Main menu: same tabs/sub-items/text as Classic,
/// mouse-first; Settings > Options reaches Options.
/// Other entries stay display-only, as the sim models
/// them (no invented New Game/Load/Quit execution).
pub fn main_menu_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    let cursor = world.ui.cursor();
    let mut tabs = String::new();
    for (i, (label, _)) in sim::ui::MENU_TABS.iter().enumerate() {
        let sel = if i == cursor { " selected" } else { "" };
        tabs.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="rem-menu-tab-{i}">{}</div>"#,
            esc(label)
        ));
    }
    let content = match cursor {
        0 | 7 => {
            let text = if cursor == 0 { view.motd.as_deref() } else { view.credits.as_deref() };
            match text {
                None => r#"<div class="rem-line rem-dim">(not imported in this defs build)</div>"#.to_string(),
                Some(text) => {
                    let plain = strip_tags(text);
                    let scroll = world.ui.menu_scroll();
                    let shown: Vec<&str> = plain.lines().skip(scroll).take(24).collect();
                    format!(r#"<div class="rem-text">{}</div>"#, esc(&shown.join("\n")))
                }
            }
        }
        _ => {
            let items = world.ui.menu_sub_items(&view);
            let sub = world.ui.sub_cursor();
            let mut rows = String::new();
            for (i, item) in items.iter().enumerate() {
                let sel = if i == sub { " selected" } else { "" };
                rows.push_str(&format!(
                    r#"<div class="rem-row{sel}" id="rem-menu-item-{i}"><span class="grow">{}</span></div>"#,
                    esc(item)
                ));
            }
            if items.is_empty() {
                rows.push_str(r#"<div class="rem-line rem-dim">(nothing here yet)</div>"#);
            }
            rows
        }
    };
    let tip = view
        .tip
        .as_ref()
        .map(|t| format!(r#"<div class="rem-footer">Tip of the day: {}</div>"#, esc(t)))
        .unwrap_or_default();
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-wide">
<div class="rem-title">Cataclysm: Dark Days Ahead</div>
<div class="rem-sub">{}</div>
<div class="rem-tabs">{tabs}</div>
{content}{tip}
</section></main>"#,
        esc(sim::ui::MENU_VERSION)
    ))
}

pub fn build_main_menu_document(
    world: &World,
    reg: &DefRegistry,
    w: u32,
    h: u32,
) -> HtmlDocument {
    build_remaining_document(&main_menu_html(world, reg), w, h)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemainingHit {
    Dir(i32, i32),
    Extended,
    BlindThrow,
    FastScroll,
    Close,
    Confirm,
    SwitchAmmo,
    SwitchMode,
    DescTab(char),
    WaitRow(usize),
    LogSearch,
    LogClear,
    LogScrollUp,
    LogScrollDown,
    MenuTab(usize),
    MenuItem(usize),
}

fn remaining_hit_from_id(id: &str) -> Option<RemainingHit> {
    match id {
        "rem-extended" => return Some(RemainingHit::Extended),
        "rem-blind" => return Some(RemainingHit::BlindThrow),
        "rem-fast" => return Some(RemainingHit::FastScroll),
        "rem-close" => return Some(RemainingHit::Close),
        "rem-confirm" => return Some(RemainingHit::Confirm),
        "rem-ammo" => return Some(RemainingHit::SwitchAmmo),
        "rem-mode" => return Some(RemainingHit::SwitchMode),
        "rem-log-search" => return Some(RemainingHit::LogSearch),
        "rem-log-clear" => return Some(RemainingHit::LogClear),
        "rem-log-up" => return Some(RemainingHit::LogScrollUp),
        "rem-log-down" => return Some(RemainingHit::LogScrollDown),
        _ => {}
    }
    if let Some(rest) = id.strip_prefix("rem-dir-") {
        let mut parts = rest.split('-');
        // ids are rem-dir-{dx}-{dy} with signed values, so
        // split carefully: "-1--1" etc.
        let _ = &mut parts;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if rest == format!("{dx}-{dy}") {
                    return Some(RemainingHit::Dir(dx, dy));
                }
            }
        }
        return None;
    }
    if let Some(rest) = id.strip_prefix("rem-desc-") {
        return rest.chars().next().map(RemainingHit::DescTab);
    }
    if let Some(rest) = id.strip_prefix("rem-wait-") {
        return rest.parse().ok().map(RemainingHit::WaitRow);
    }
    if let Some(rest) = id.strip_prefix("rem-menu-tab-") {
        return rest.parse().ok().map(RemainingHit::MenuTab);
    }
    if let Some(rest) = id.strip_prefix("rem-menu-item-") {
        return rest.parse().ok().map(RemainingHit::MenuItem);
    }
    None
}

pub fn remaining_hit_at(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<RemainingHit> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(hit) = remaining_hit_from_id(id) {
                return Some(hit);
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Forward a remaining-menu click as the same sim input
/// its key equivalent sends.
pub fn forward_remaining_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<RemainingHit> {
    if button != 0 {
        return None;
    }
    let hit = remaining_hit_at(doc, x, y)?;
    let esc_input = || key_code_input(0x1001);
    match &hit {
        RemainingHit::Dir(dx, dy) => {
            let key = match (dx, dy) {
                (-1, -1) => 'y',
                (0, -1) => 'k',
                (1, -1) => 'u',
                (-1, 0) => 'h',
                (1, 0) => 'l',
                (-1, 1) => 'b',
                (0, 1) => 'j',
                (1, 1) => 'n',
                _ => return Some(hit),
            };
            world.apply_input(reg, &key_input(key));
        }
        RemainingHit::Extended => {
            world.apply_input(reg, &key_input('e'));
        }
        RemainingHit::BlindThrow => {
            world.apply_input(reg, &key_input('t'));
        }
        RemainingHit::FastScroll => {
            world.apply_input(reg, &key_input('f'));
        }
        RemainingHit::Close => {
            world.apply_input(reg, &esc_input());
        }
        RemainingHit::Confirm => {
            world.apply_input(reg, &enter_input());
        }
        RemainingHit::SwitchAmmo => {
            world.apply_input(reg, &key_input('o'));
        }
        RemainingHit::SwitchMode => {
            world.apply_input(reg, &key_input('s'));
        }
        RemainingHit::DescTab(key) => {
            world.apply_input(reg, &key_input(*key));
        }
        RemainingHit::WaitRow(idx) => {
            // Execute through the entry's own hotkey path.
            let view = world.ui_view(reg);
            if let Some(entry) = view.wait_entries.get(*idx) {
                let key = entry.key;
                world.apply_input(reg, &key_input(key));
            }
        }
        RemainingHit::LogSearch => {
            world.apply_input(reg, &key_input('/'));
        }
        RemainingHit::LogClear => {
            world.apply_input(reg, &key_input('r'));
        }
        RemainingHit::LogScrollUp => {
            world.apply_input(reg, &key_code_input(0x1012));
        }
        RemainingHit::LogScrollDown => {
            world.apply_input(reg, &key_code_input(0x1013));
        }
        RemainingHit::MenuTab(idx) => {
            if let Some((_, hot)) = sim::ui::MENU_TABS.get(*idx) {
                let hot = *hot;
                world.apply_input(reg, &key_input(hot));
            }
        }
        RemainingHit::MenuItem(idx) => {
            world.ui.set_sub_cursor(*idx);
            // Settings > Options opens on click (Enter's
            // path); other entries select only.
            if world.ui.cursor() == sim::ui::TAB_SETTINGS && *idx == 0 {
                world.apply_input(reg, &enter_input());
            } else {
                world.snapshot(reg);
            }
        }
    }
    Some(hit)
}

/// Capture staging: Modern look panel on the table tile
/// (walk to (5,5), `;`, cursor north onto f_table).
pub fn open_look_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in "hhhkkk;k".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::LookAround {
        return Err("staging did not leave LookAround open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern fire targeting (wield Glock,
/// `f`, cursor east) with weapon/ammo/mode panel.
pub fn open_targeting_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('w'));
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &enter_input());
    for c in "flll".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Targeting {
        return Err("staging did not leave Targeting open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern main menu (Settings tab).
pub fn open_main_menu_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let mut scene =
        sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('t'));
    if world.ui_state() != sim::ui::UiState::MainMenu {
        return Err("staging did not leave MainMenu open".to_string());
    }
    Ok((world, reg))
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
