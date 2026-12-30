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
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::node_id::NodeId;
use blitz_traits::shell::Viewport;
use proto::{
    CraftRequirementKind, CraftRequirementsViewT, HudViewT, InputKind, InputT, MenuDetailT,
    MenuLineT, MenuRowKind, MenuRowT, MenuViewT, VideoResolutionT, VideoStateT, WindowMode,
};
use sim::ui::{
    CharacterTab, CraftDisplayRow, ItemVerb, MenuStyle, TransferSide, Ui, INVENTORY_TABS,
};
use sim::{DefRegistry, World};
use vello_gpu::{RenderOptions, RenderTarget, RenderTargetConfig, Renderer as VelloRenderer};
use wgpu_context::DeviceHandle;

pub const OPTIONS_CSS: &str = include_str!("../assets/menus/options.css");
pub const INVENTORY_CSS: &str = include_str!("../assets/menus/inventory.css");
pub const CRAFTING_CSS: &str = include_str!("../assets/menus/crafting.css");
pub const CHARACTER_CSS: &str = include_str!("../assets/menus/character.css");
pub const HUD_CSS: &str = include_str!("../assets/menus/hud.css");
pub const SELECTORS_CSS: &str = include_str!("../assets/menus/selectors.css");
pub const PALETTE_CSS: &str = include_str!("../assets/menus/palette.css");
pub const EQUIPMENT_CSS: &str = include_str!("../assets/menus/equipment.css");
pub const VEHICLE_CSS: &str = include_str!("../assets/menus/vehicle.css");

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

/// Payload text field as `&str` (absent = empty).
fn pstr(field: &Option<String>) -> &str {
    field.as_deref().unwrap_or("")
}

/// Payload footer/header text for the document: raw data,
/// escaped, with the payload's U+00A0 separators and '\n'
/// line breaks rendered as the in-process templates'
/// `&nbsp;` / `<br>` (slice 8 payload convention).
fn rich_text(text: &str) -> String {
    escape_html(text)
        .replace('\u{a0}', "&nbsp;")
        .replace('\n', "<br>")
}

/// One `<div>{label} <span class="stat-value">{value}</span></div>`
/// detail-stat line, from a payload line.
fn stat_line(line: &MenuLineT) -> String {
    format!(
        r#"<div>{} <span class="stat-value">{}</span></div>"#,
        escape_html(pstr(&line.label)),
        escape_html(pstr(&line.value))
    )
}

/// Build a menu document's HTML from its `MenuView` payload
/// alone — the live loop's builder (no `sim::World` in
/// scope). The Options template carries the section
/// headings and the "Applies immediately" note; every row's
/// text, mark, detail and selection comes from the payload.
/// Slice 8 adds the Inventory / Crafting / Character
/// templates: the same document structure, element ids,
/// classes and CSS the in-process builders produced, fed
/// only by the payload (the in-process builders now
/// delegate here through the sim's payload builders, so
/// the two documents are byte-identical by construction —
/// menu_view_gate asserts it). Slice 8b adds the remaining
/// menus (transfer/selector/item-action/palette/look/
/// targeting/extended-desc/wait/message-log/main-menu/
/// context) the same way. Unknown menu ids render
/// title + rows + footer generically (a menu the engine
/// cannot template still shows its real rows, never a
/// blank).
pub fn menu_view_html(view: &MenuViewT) -> String {
    match view.menu_id.as_deref() {
        Some("inventory") => {
            // M2 unified screen: one menu_id, mode flags
            // pick the layout (browse/verb/transfer/
            // two-source/repair/container).
            let flags = view.flags.as_deref().unwrap_or(&[]);
            if flags.iter().any(|f| f == "mode:transfer" || f == "mode:two-source") {
                return transfer_view_html(view);
            }
            if flags.iter().any(|f| f == "mode:verb") {
                return selector_view_html(view);
            }
            return inventory_view_html(view);
        }
        Some("crafting") => return crafting_view_html(view),
        Some("character") => return character_view_html(view),
        // M2b Equipment: payload-only render is slot
        // boxes only; the doll composites when an atlas
        // is seated (menu_view_html_with_atlas).
        Some("equipment") => return equipment_view_html(view, None),
        // Slice 8b: the remaining Modern menus.
        Some("transfer") => return transfer_view_html(view),
        Some("selector") => return selector_view_html(view),
        Some("item-action") => return item_action_view_html(view),
        Some("palette") => return palette_view_html(view),
        Some("look") | Some("targeting") => return look_view_html(view),
        Some("extended-desc") => return extended_desc_view_html(view),
        Some("wait") => return wait_view_html(view),
        Some("message-log") => return log_view_html(view),
        Some("main-menu") => return main_menu_view_html(view),
        Some("context") => return context_view_html(view),
        // M1: Help + List items (mockups 12/11).
        Some("help") => return help_view_html(view),
        Some("list-items") => return list_view_html(view),
        // M3 Character family (mockups 05/06/07).
        Some("bionics") => return bionics_view_html(view),
        Some("mutations") => return mutations_view_html(view),
        Some("medical") => return medical_view_html(view),
        // M4 Construction / Zones (mockups 09/10).
        Some("construction") => return construction_view_html(view),
        Some("zones") => return zones_view_html(view, None),
        // M5 Overmap (mockup 01): glyph fallback without
        // an atlas; sprites via menu_view_html_with_atlas.
        Some("overmap") => return overmap_view_html(view, None),
        // M6 Society (mockups 03/04/22).
        Some("missions") => return missions_view_html(view),
        Some("factions") => return factions_view_html(view),
        Some("chat") | Some("chat-select") | Some("npc-menu") => {
            return chat_view_html(view)
        }
        Some("dialogue") => return dialogue_view_html(view),
        Some("trade") => return trade_view_html(view),
        // M7 Managers hub + Diary (mockups 13/14).
        Some("managers") => return managers_view_html(view),
        Some("diary") => return diary_view_html(view),
        // M8 Chargen + worldgen (mockups 20/21).
        Some("chargen") => return chargen_view_html(view),
        Some("worldgen") => return worldgen_view_html(view),
        Some("templates") | Some("world-manage") => {
            return m8_list_view_html(view)
        }
        // F2 fork-only surfaces (real-game publish): pick-world
        // list, generic query_popup prompt, string/number
        // text entry. Templates reuse the M8 list/detail/edit
        // components; payloads are fork-built (voxel_ui_world).
        Some("pick-world") => return pick_world_view_html(view),
        Some("chargen-picker") => return pick_world_view_html(view),
        Some("prompt") => return prompt_view_html(view),
        Some("text-input") => return text_input_view_html(view),
        // M9 Debug/editmap/wish + minigames + ActionMenu
        // (mockups 23-26); editmap sprites via atlas path.
        Some("action-menu") => return action_menu_view_html(view),
        Some("debug") => return debug_view_html(view, None),
        Some("minigame") => return minigame_view_html(view),
        Some("vehicle-interact") => return vehicle_view_html(view),
        _ => {}
    }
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
        // by id so the Video section keeps its three rows.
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


// ---------------------------------------------------------------------
// Slice 8b templates: the remaining Modern menus from
// their `MenuView` payload alone. Same document
// structure, element ids, classes and CSS the in-process
// builders produced; those builders now delegate here
// through the sim payload builders, so payload and
// in-process documents are byte-identical by construction
// (menu_view_gate asserts it per menu).
// ---------------------------------------------------------------------

/// A detail button by id (footer/prompt/controls/panel
/// buttons ride in `detail.buttons`, slice 8b).
fn detail_button<'a>(view: &'a MenuViewT, id: &str) -> Option<&'a MenuRowT> {
    view.detail
        .as_deref()?
        .buttons
        .as_deref()?
        .iter()
        .find(|b| pstr(&b.id) == id)
}

fn button_label(view: &MenuViewT, id: &str) -> String {
    detail_button(view, id)
        .map(|b| escape_html(pstr(&b.label)))
        .unwrap_or_default()
}

/// A panel line's value by label (transfer category/foot,
/// prompt fields, selector quantity).
fn panel_line<'a>(panel: &'a proto::MenuGroupT, label: &str) -> &'a str {
    panel
        .lines
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|l| pstr(&l.label) == label)
        .map(|l| pstr(&l.value))
        .unwrap_or("")
}

/// M2 durability bar+% for an item row (amber <75,
/// red <40; absent when the row has no condition model).
fn durability_html(row: &MenuRowT) -> String {
    if row.durability_pct < 0 {
        return String::new();
    }
    let pct = row.durability_pct.clamp(0, 100);
    let class = if pct < 40 {
        "durability critical"
    } else if pct < 75 {
        "durability damaged"
    } else {
        "durability"
    };
    format!(
        r#"<span class="{class}" title="{}"><span class="durability-fill" style="width: {pct}%"></span></span><span class="durability-pct">{pct}%</span>"#,
        escape_html(pstr(&row.damage_label))
    )
}

/// M2 source picker (subtabs) as a nav row; M4 all six
/// sources live.
fn source_picker_html(view: &MenuViewT) -> String {
    let subs = view.subtabs.as_deref().unwrap_or(&[]);
    if subs.is_empty() {
        return String::new();
    }
    let items: Vec<String> = subs
        .iter()
        .map(|tab| {
            let sel = if tab.selected { " selected" } else { "" };
            let dis = if tab.enabled { "" } else { " disabled" };
            format!(
                r#"<div class="tab source-tab{sel}{dis}" id="{}" title="{}">{}</div>"#,
                escape_html(pstr(&tab.id)),
                escape_html(pstr(&tab.detail)),
                escape_html(pstr(&tab.label))
            )
        })
        .collect();
    format!(r#"<nav id="uni-sources">{}</nav>"#, items.join("\n"))
}

/// M2 detail groups (PROPERTIES / COMPARE / BATCH /
/// RELATED) as titled stat blocks.
fn detail_groups_html(detail: &MenuDetailT) -> String {
    let mut out = String::new();
    for group in detail.groups.as_deref().unwrap_or(&[]) {
        out.push_str(&format!(
            "<h2>{}</h2><div class=\"detail-stats\">",
            escape_html(pstr(&group.title))
        ));
        for line in group.lines.as_deref().unwrap_or(&[]) {
            out.push_str(&stat_line(line));
        }
        out.push_str("</div>");
    }
    out
}

/// The FO4 transfer document from its payload alone.
fn transfer_view_html(view: &MenuViewT) -> String {
    let panels = view.panels.as_deref().unwrap_or(&[]);
    let focus_left = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "focus-left");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    let mut panels_html = String::new();
    for (idx, slug) in [(0usize, "left"), (1usize, "right")] {
        let panel = panels.get(idx);
        let title = panel.map(|p| pstr(&p.title)).unwrap_or("");
        let cat = panel.map(|p| panel_line(p, "category")).unwrap_or("");
        let foot = panel.map(|p| panel_line(p, "foot")).unwrap_or("");
        let focused = if (idx == 0) == focus_left {
            " focused"
        } else {
            ""
        };
        // M2: rows = left pane, rows_b = right pane;
        // legacy flat encoding (prefix filter) fallback.
        let rows_b = view.rows_b.as_deref().unwrap_or(&[]);
        let side_rows: Vec<&MenuRowT> = if !rows_b.is_empty() || idx == 0 {
            if idx == 0 {
                rows.iter().collect()
            } else {
                rows_b.iter().collect()
            }
        } else {
            let prefix = format!("tr-row-{slug}-");
            rows.iter()
                .filter(|r| pstr(&r.id).starts_with(&prefix))
                .collect()
        };
        let mut rows_html = String::new();
        if side_rows.is_empty() {
            rows_html.push_str(r#"<div class="tr-empty">(empty)</div>"#);
        }
        for row in side_rows {
            if row.kind == MenuRowKind::Heading {
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="{}">{}</h3>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label))
                ));
                continue;
            }
            let sel = if row.selected { " selected" } else { "" };
            let count = if row.count > 1 {
                format!(" ({})", row.count)
            } else {
                String::new()
            };
            let tags_text = pstr(&row.checked_text);
            let tags = format!(
                "{}{}",
                if tags_text.split_whitespace().any(|t| t == "worn") {
                    r#" <span class="tr-tag">[worn]</span>"#
                } else {
                    ""
                },
                if tags_text.split_whitespace().any(|t| t == "wielded") {
                    r#" <span class="tr-tag">[wielded]</span>"#
                } else {
                    ""
                },
            );
            let weight = row
                .columns
                .as_deref()
                .and_then(|c| c.first())
                .map(|c| c.as_str())
                .unwrap_or("");
            let star = if row.favorite { "★ " } else { "" };
            rows_html.push_str(&format!(
                r#"<div class="tr-row{sel}" id="{}"><span class="tr-name">{star}{}{count}{tags}</span>{}<span class="tr-weight">{weight}</span></div>"#,
                escape_html(pstr(&row.id)),
                escape_html(pstr(&row.label)),
                durability_html(row),
            ));
        }
        panels_html.push_str(&format!(
            r#"<section id="tr-panel-{slug}" class="panel tr-panel{focused}">
  <div class="tr-title"><span class="tr-cat-arrow" id="tr-cat-{slug}-prev">&lt;</span> {title}: {cat} <span class="tr-cat-arrow" id="tr-cat-{slug}-next">&gt;</span></div>
  <div class="tr-rows">{rows_html}</div>
  <div class="tr-capacity">{}</div>
</section>"#,
            escape_html(foot)
        ));
    }
    let detail = view.detail.as_deref();
    // M4: detail notes (adv notice / refusals) render in
    // the transfer detail pane.
    let notes_html: String = detail
        .and_then(|d| d.notes.as_deref())
        .unwrap_or(&[])
        .iter()
        .map(|n| format!(r#"<p class="tr-note">{}</p>"#, esc(n)))
        .collect();
    let detail_html = match detail {
        Some(d) if d.description.is_some() => {
            let stats = d.stats.as_deref().unwrap_or(&[]);
            let stat = |label: &str| {
                stats
                    .iter()
                    .find(|l| pstr(&l.label) == label)
                    .map(stat_line)
                    .unwrap_or_default()
            };
            let amount_option = match detail_button(view, "tr-amount-option") {
                Some(b) => format!(
                    r#"<div class="verb-button primary" id="tr-amount-option">{}</div>"#,
                    escape_html(pstr(&b.label))
                ),
                None => String::new(),
            };
            format!(
                r#"<h1>{}</h1>
<p id="tr-description">{}</p>
<div class="detail-stats">{}
{}{}{}</div>{amount_option}{notes_html}"#,
                escape_html(pstr(&d.title)),
                escape_html(pstr(&d.description)),
                stat("Weight"),
                stat("Volume"),
                stat("Value"),
                stat("Durability"),
            )
        }
        Some(d) => format!("<h1>{}</h1>{notes_html}", escape_html(pstr(&d.title))),
        None => "<h1>(nothing selected)</h1>".to_string(),
    };
    let prompt_html = match panels.iter().find(|p| pstr(&p.title) == "prompt") {
        Some(prompt) => format!(
            r#"<div id="tr-prompt-backdrop"><div id="tr-prompt"><div class="tr-prompt-title">{} amount: {}</div>
<div class="tr-prompt-qty"><span class="qty-button" id="tr-prompt-minus">-</span><span class="tr-prompt-amount">{} / {}</span><span class="qty-button" id="tr-prompt-plus">+</span></div>
<div class="tr-prompt-buttons"><span class="verb-button" id="tr-prompt-one">1</span><span class="verb-button" id="tr-prompt-half">Half</span><span class="verb-button" id="tr-prompt-all">All</span></div>
<div class="tr-prompt-buttons"><span class="verb-button primary" id="tr-prompt-confirm">{}</span><span class="verb-button" id="tr-prompt-cancel">Cancel</span></div></div></div>"#,
            escape_html(panel_line(prompt, "verb")),
            escape_html(panel_line(prompt, "name")),
            escape_html(panel_line(prompt, "qty")),
            escape_html(panel_line(prompt, "count")),
            button_label(view, "tr-prompt-confirm"),
        ),
        None => String::new(),
    };
    let amount_foot = match detail_button(view, "tr-amount") {
        Some(b) => format!(
            r#"<span class="tr-foot" id="tr-amount">{}</span>"#,
            escape_html(pstr(&b.label))
        ),
        None => String::new(),
    };
    // M2 extra buttons: move one/stack/all/some,
    // destination picker, two-source source pickers.
    let extra_buttons: String = view
        .detail
        .as_deref()
        .and_then(|d| d.buttons.as_deref())
        .unwrap_or(&[])
        .iter()
        .filter(|b| {
            let id = pstr(&b.id);
            id.starts_with("uni-move-")
                || id.starts_with("uni-dest-")
                || id.starts_with("uni-adv-")
        })
        .map(|b| {
            let dis = if b.enabled { "" } else { " disabled" };
            format!(
                r#"<span class="tr-foot{dis}" id="{}">{}</span>"#,
                escape_html(pstr(&b.id)),
                escape_html(pstr(&b.label))
            )
        })
        .collect();
    let dest_armed = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "destination-armed");
    let dest_note = if dest_armed {
        r#"<div id="uni-destination">Drop where? Choose a direction.</div>"#
    } else {
        ""
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{SELECTORS_CSS}</style></head>
<body><main id="transfer">
  {}
  {dest_note}
  <div id="tr-panels">{panels_html}</div>
  <aside id="tr-detail" class="panel">{detail_html}</aside>
  <footer id="tr-footer"><span class="tr-foot" id="tr-transfer">{}</span>{amount_foot}<span class="tr-foot" id="tr-take-all">{}</span><span class="tr-foot" id="tr-sort">{}</span><span class="tr-foot" id="tr-exit">{}</span>{extra_buttons}</footer>
  {prompt_html}
</main></body></html>"#,
        source_picker_html(view),
        button_label(view, "tr-transfer"),
        button_label(view, "tr-take-all"),
        button_label(view, "tr-sort"),
        button_label(view, "tr-exit"),
    )
}

/// The mockup-06 selector document from its payload alone.
fn selector_view_html(view: &MenuViewT) -> String {
    let selector = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "selector");
    let matches = view.match_count;
    let match_word = if matches == 1 { "match" } else { "matches" };
    let search = pstr(&view.search_text);
    let search_inner = if search.is_empty() {
        r#"<span class="placeholder">type to filter</span>"#.to_string()
    } else {
        escape_html(search)
    };
    let mut rows_html = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        match row.kind {
            MenuRowKind::Heading => {
                let glyph = if row.collapsed { "[+]" } else { "[-]" };
                let count_txt = if row.collapsed {
                    format!(" ({})", row.count)
                } else {
                    String::new()
                };
                let slug = pstr(&row.id)
                    .strip_prefix("sel-heading-")
                    .unwrap_or("");
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="sel-heading-{slug}"><span class="section-toggle" id="sel-toggle-{slug}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(pstr(&row.label))
                ));
            }
            _ => {
                let sel = if row.selected { " selected" } else { "" };
                let count = if row.count > 1 {
                    format!(" x{}", row.count)
                } else {
                    String::new()
                };
                let check = if selector {
                    format!(
                        r#"<span class="item-check">{}</span>"#,
                        escape_html(pstr(&row.checked_text))
                    )
                } else {
                    String::new()
                };
                let take = pstr(&row.detail);
                let columns = row.columns.as_deref().unwrap_or(&[]);
                let weight = columns.first().map(|c| c.as_str()).unwrap_or("");
                let volume = columns.get(1).map(|c| c.as_str()).unwrap_or("");
                let star = if row.favorite { "★ " } else { "" };
                rows_html.push_str(&format!(
                    r#"<div class="item-row{sel}" id="{}">{check}<span class="item-name">{star}{}{count}{take}</span>{}<span class="item-weight">{weight}</span><span class="item-volume">{volume}</span></div>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label)),
                    durability_html(row),
                ));
            }
        }
    }
    if matches == 0 {
        rows_html.push_str(r#"<div class="worn-empty">(no matches)</div>"#);
    }
    let qty_controls = if selector {
        let panel = view.panels.as_deref().and_then(|p| p.first());
        let qty = panel.map(|p| panel_line(p, "qty")).unwrap_or("0");
        let count = panel.map(|p| panel_line(p, "count")).unwrap_or("0");
        format!(
            r#"<div class="control-button" id="sel-mark-all">Mark all</div><span class="qty-prompt">Quantity: [ {qty} / {count} ]</span><div class="qty-button" id="sel-qty-minus">-</div><div class="qty-button" id="sel-qty-plus">+</div>"#
        )
    } else {
        r#"<span class="qty-prompt">Only eligible items are listed.</span>"#.to_string()
    };
    let detail = view.detail.as_deref();
    let detail_html = match detail {
        Some(d) if d.description.is_some() => {
            let stats = d.stats.as_deref().unwrap_or(&[]);
            let stat = |label: &str| {
                stats
                    .iter()
                    .find(|l| pstr(&l.label) == label)
                    .map(stat_line)
                    .unwrap_or_default()
            };
            format!(
                r#"<h1>{}</h1>
<p id="sel-description">{}</p>
<div class="detail-stats">{}
{}</div>
<div class="verb-button primary" id="sel-confirm">{}</div>
<div class="verb-button" id="sel-mark-all-2">Mark all</div>
<p class="verb-note">{}</p>"#,
                escape_html(pstr(&d.title)),
                escape_html(pstr(&d.description)),
                stat("Weight"),
                stat("Volume"),
                button_label(view, "sel-confirm"),
                escape_html(
                    d.notes
                        .as_deref()
                        .and_then(|n| n.first())
                        .map(|n| n.as_str())
                        .unwrap_or("")
                ),
            )
        }
        Some(d) => format!(
            r#"<h1>{}</h1>
<div class="verb-button primary" id="sel-confirm">{}</div>"#,
            escape_html(pstr(&d.title)),
            button_label(view, "sel-confirm"),
        ),
        None => String::new(),
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{SELECTORS_CSS}</style></head>
<body><main id="selector">
  <section id="sel-list-panel" class="panel">
    <h1>{}</h1>
    <div class="search-row"><span class="search-label">Search</span><div id="sel-search">{search_inner}<span id="sel-match-count">{matches} {match_word}</span></div></div>
    {}
    <div class="controls-row">{qty_controls}</div>
    <div class="capacity-line">{}</div>
    <div id="sel-rows">{rows_html}</div>
    <footer>{}</footer>
  </section>
  <aside id="sel-detail" class="panel">{detail_html}</aside>
</main></body></html>"#,
        escape_html(pstr(&view.title)),
        source_picker_html(view),
        rich_text(pstr(&view.header_line)),
        rich_text(pstr(&view.footer)),
    )
}

/// The item-action document from its payload alone.
fn item_action_view_html(view: &MenuViewT) -> String {
    let mut verbs = String::new();
    for (i, row) in view.rows.as_deref().unwrap_or(&[]).iter().enumerate() {
        let primary = if i == 0 { " primary" } else { "" };
        let sel = if row.selected { " selected" } else { "" };
        verbs.push_str(&format!(
            r#"<div class="verb-button{primary}{sel}" id="{}">{}</div>"#,
            escape_html(pstr(&row.id)),
            escape_html(pstr(&row.label)),
        ));
    }
    let detail = view.detail.as_deref();
    let title = detail.map(|d| pstr(&d.title)).unwrap_or("");
    let note = detail
        .and_then(|d| d.notes.as_deref())
        .and_then(|n| n.first())
        .map(|n| n.as_str())
        .unwrap_or("");
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{SELECTORS_CSS}</style></head>
<body><main id="selector">
  <section id="sel-detail" class="panel">
    <h1>{}</h1>
    <div id="sel-verbs">{verbs}</div>
    <p class="verb-note">{}</p>
  </section>
</main></body></html>"#,
        escape_html(title),
        escape_html(note),
    )
}

/// The command palette document from its payload alone.
fn palette_view_html(view: &MenuViewT) -> String {
    let query = pstr(&view.search_text);
    let query_inner = if query.is_empty() {
        r#"<span class="placeholder">type what you want to do</span>"#.to_string()
    } else {
        escape_html(query)
    };
    let rows = view.rows.as_deref().unwrap_or(&[]);
    let mut rows_html = String::new();
    if rows.is_empty() {
        rows_html.push_str(r#"<div class="pal-empty">(no matching commands)</div>"#);
    }
    for row in rows {
        let sel = if row.selected { " selected" } else { "" };
        rows_html.push_str(&format!(
            r#"<div class="pal-row{sel}" id="{}"><span class="pal-label">{}</span><span class="pal-detail">&nbsp;- {}</span><span class="pal-key">{}</span></div>"#,
            escape_html(pstr(&row.id)),
            escape_html(pstr(&row.label)),
            escape_html(pstr(&row.detail)),
            escape_html(pstr(&row.checked_text)),
        ));
    }
    let footer = pstr(&view.footer);
    let (accent, rest) = footer.split_once('\n').unwrap_or((footer, ""));
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{PALETTE_CSS}</style></head>
<body><main id="palette">
  <section id="pal-panel">
    <div id="pal-query">&gt; {query_inner}</div>
    <div id="pal-rows">{rows_html}</div>
    <footer><span class="accent">{}</span><br>{}</footer>
  </section>
</main></body></html>"#,
        escape_html(accent),
        escape_html(rest),
    )
}

/// The direction pad (fixed template furniture; the pad
/// buttons' vi keys ride in the payload's `tabs` for
/// click routing).


/// The look / targeting side panel from its payload alone.
fn look_view_html(view: &MenuViewT) -> String {
    let mut info = String::new();
    if let Some(panel) = view.panels.as_deref().and_then(|p| p.first()) {
        for line in panel.lines.as_deref().unwrap_or(&[]) {
            info.push_str(&format!(
                r#"<div class="rem-line {}">{}</div>"#,
                escape_html(pstr(&line.label)),
                esc(pstr(&line.value))
            ));
        }
    }
    let mut lines = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        lines.push_str(&format!(
            r#"<div class="rem-line {}">{}</div>"#,
            escape_html(pstr(&row.detail)),
            esc(pstr(&row.label))
        ));
    }
    let buttons = view
        .detail
        .as_deref()
        .and_then(|d| d.buttons.as_deref())
        .unwrap_or(&[]);
    let btn = |b: &MenuRowT| {
        let primary = if matches!(pstr(&b.id), "rem-confirm" | "rem-extended") {
            " primary"
        } else {
            ""
        };
        format!(
            r#"<div class="rem-btn{primary}" id="{}">{}</div>"#,
            escape_html(pstr(&b.id)),
            escape_html(pstr(&b.label))
        )
    };
    let buttons_html = if buttons.iter().any(|b| pstr(&b.id) == "rem-extended") {
        format!(
            r#"<div class="rem-btns">{}{}</div><div class="rem-btns">{}{}</div>"#,
            buttons.first().map(&btn).unwrap_or_default(),
            buttons.get(1).map(&btn).unwrap_or_default(),
            buttons.get(2).map(&btn).unwrap_or_default(),
            buttons.get(3).map(&btn).unwrap_or_default(),
        )
    } else {
        format!(
            r#"<div class="rem-btns">{}</div>"#,
            buttons.iter().map(&btn).collect::<String>()
        )
    };
    let pad = rem_pad_html();
    rem_doc(&format!(
        r#"<main class="rem-side"><section class="rem-panel">
<div class="rem-title">{}</div>
{info}{lines}{buttons_html}{pad}
<div class="rem-footer">{}</div>
</section></main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.footer)),
    ))
}

/// The extended-description document from its payload alone.
fn extended_desc_view_html(view: &MenuViewT) -> String {
    let mut tabs = String::new();
    for tab in view.tabs.as_deref().unwrap_or(&[]) {
        let sel = if tab.selected { " selected" } else { "" };
        tabs.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="{}">{}</div>"#,
            escape_html(pstr(&tab.id)),
            esc(pstr(&tab.label))
        ));
    }
    let body: String = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|row| {
            format!(
                r#"<div class="rem-line {}">{}</div>"#,
                escape_html(pstr(&row.detail)),
                esc(pstr(&row.label))
            )
        })
        .collect();
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-wide">
<div class="rem-title">{}</div>
<div class="rem-tabs">{tabs}</div>
{body}
<div class="rem-btns"><div class="rem-btn" id="rem-close">{}</div></div>
</section></main>"#,
        escape_html(pstr(&view.title)),
        button_label(view, "rem-close"),
    ))
}

/// The wait/sleep picker document from its payload alone.
fn wait_view_html(view: &MenuViewT) -> String {
    let mut rows = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        let sel = if row.selected { " selected" } else { "" };
        rows.push_str(&format!(
            r#"<div class="rem-row{sel}" id="{}"><span class="grow">{}</span></div>"#,
            escape_html(pstr(&row.id)),
            esc(pstr(&row.label))
        ));
    }
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-narrow">
<div class="rem-title">{}</div>
{rows}
<div class="rem-footer">{}</div>
</section></main>"#,
        escape_html(pstr(&view.title)),
        escape_html(pstr(&view.footer)),
    ))
}

/// The message-log document from its payload alone.
fn log_view_html(view: &MenuViewT) -> String {
    let matches = view.match_count;
    let editing = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "editing");
    let mut rows = String::new();
    if matches == 0 {
        rows.push_str(r#"<div class="rem-line rem-dim">(no messages yet)</div>"#);
    }
    for row in view.rows.as_deref().unwrap_or(&[]) {
        rows.push_str(&format!(
            r#"<div class="rem-msg"><span class="rem-time">{}</span><span>{}</span></div>"#,
            esc(pstr(&row.detail)),
            esc(pstr(&row.label))
        ));
    }
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-wide">
<div class="rem-title">{}</div>
<div class="rem-search" id="rem-log-search">Search: {}{} <span class="rem-dim">({matches} matches)</span></div>
{rows}
<div class="rem-btns"><div class="rem-btn" id="rem-log-clear">{}</div><div class="rem-btn" id="rem-log-up">{}</div><div class="rem-btn" id="rem-log-down">{}</div><div class="rem-btn" id="rem-close">{}</div></div>
<div class="rem-footer">{}</div>
</section></main>"#,
        escape_html(pstr(&view.title)),
        esc(pstr(&view.search_text)),
        if editing { "▌" } else { "" },
        button_label(view, "rem-log-clear"),
        button_label(view, "rem-log-up"),
        button_label(view, "rem-log-down"),
        button_label(view, "rem-close"),
        escape_html(pstr(&view.footer)),
    ))
}

/// The main-menu document from its payload alone.
fn main_menu_view_html(view: &MenuViewT) -> String {
    let mut tabs = String::new();
    for tab in view.tabs.as_deref().unwrap_or(&[]) {
        let sel = if tab.selected { " selected" } else { "" };
        tabs.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="{}">{}</div>"#,
            escape_html(pstr(&tab.id)),
            esc(pstr(&tab.label))
        ));
    }
    let is_text = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "text");
    let list_note = pstr(&view.list_note);
    let content = if is_text {
        let text = view
            .detail
            .as_deref()
            .map(|d| pstr(&d.description))
            .unwrap_or("");
        format!(r#"<div class="rem-text">{}</div>"#, esc(text))
    } else if !list_note.is_empty() {
        format!(
            r#"<div class="rem-line rem-dim">{}</div>"#,
            esc(list_note)
        )
    } else {
        let mut rows = String::new();
        for row in view.rows.as_deref().unwrap_or(&[]) {
            let sel = if row.selected { " selected" } else { "" };
            rows.push_str(&format!(
                r#"<div class="rem-row{sel}" id="{}"><span class="grow">{}</span></div>"#,
                escape_html(pstr(&row.id)),
                esc(pstr(&row.label))
            ));
        }
        rows
    };
    let footer = pstr(&view.footer);
    let tip = if footer.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="rem-footer">{}</div>"#, esc(footer))
    };
    rem_doc(&format!(
        r#"<main class="rem-centre"><section class="rem-panel rem-wide">
<div class="rem-title">{}</div>
<div class="rem-sub">{}</div>
<div class="rem-tabs">{tabs}</div>
{content}{tip}
</section></main>"#,
        escape_html(pstr(&view.title)),
        esc(pstr(&view.header_line)),
    ))
}

/// F1 E3 immediate shell [AD]: the Modern main menu the engine
/// seats on launch before any peer publish, populated/replaced
/// by the fork's (or sim's) real main-menu MenuView on pairing.
/// Same menu_id/template/ids as the real payload so the swap is
/// a content change, not a layout change; tabs carry no
/// action_keys and flag "shell" makes clicks inert-consumed
/// (menu_click_inputs), rows are the waiting note. Only seated
/// when UI publish is effectively on and style is Modern --
/// toggle-off/Classic launch is byte-identical to before.
pub fn main_menu_shell_view() -> MenuViewT {
    const TABS: [&str; 9] = [
        "MOTD",
        "New Game",
        "Load",
        "World",
        "Tutorial Game",
        "Settings",
        "Help",
        "Credits",
        "Quit",
    ];
    let mut view = MenuViewT::default();
    view.menu_id = Some("main-menu".to_string());
    view.title = Some("Cataclysm: Dark Days Ahead".to_string());
    view.header_line = Some("Version: 0.I-1 (Ito-1) Stable Release".to_string());
    view.tabs = Some(
        TABS.iter()
            .enumerate()
            .map(|(i, label)| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("rem-menu-tab-{i}"));
                r.label = Some(label.to_string());
                r.kind = MenuRowKind::Button;
                r.selected = i == 1;
                r.ordinal = i as i32;
                r.enabled = false;
                r
            })
            .collect(),
    );
    view.cursor = 1;
    view.list_note = Some("Waiting for the game\u{2026}".to_string());
    view.flags = Some(vec!["shell".to_string()]);
    view.detail = Some(Box::new(proto::MenuDetailT::default()));
    view
}

/// Capture fixture: the fork F1 builder's New Game payload
/// shape (real upstream labels/hotkeys, sel2=1 on a fresh
/// userdir), for --blitz-menu main-menu-fork sign-off captures.
/// Not a live payload -- the smoke client proves the wire one.
pub fn main_menu_fork_fixture_view() -> MenuViewT {
    const TABS: [(&str, &str); 9] = [
        ("MOTD", "m"),
        ("New Game", "n"),
        ("Load", "a"),
        ("World", "w"),
        ("Tutorial Game", "u"),
        ("Settings", "t"),
        ("Help", "e"),
        ("Credits", "c"),
        ("Quit", "q"),
    ];
    const ROWS: [&str; 5] = [
        "Custom Character",
        "Preset Character",
        "Random Character",
        "Play Now! (Default Scenario)",
        "Play Now!",
    ];
    let mut view = main_menu_shell_view();
    view.tabs = Some(
        TABS.iter()
            .enumerate()
            .map(|(i, (label, key))| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("rem-menu-tab-{i}"));
                r.label = Some(label.to_string());
                r.kind = MenuRowKind::Button;
                r.selected = i == 1;
                r.ordinal = i as i32;
                r.enabled = true;
                r.action_keys = Some(vec![key.chars().next().unwrap() as i32]);
                r
            })
            .collect(),
    );
    view.rows = Some(
        ROWS.iter()
            .enumerate()
            .map(|(i, label)| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("rem-menu-item-{i}"));
                r.label = Some(label.to_string());
                r.kind = MenuRowKind::Row;
                r.selected = i == 1;
                r.ordinal = i as i32;
                r.enabled = true;
                r
            })
            .collect(),
    );
    view.list_note = None;
    view.footer = Some(
        "Tip of the day: Press ? for help.".to_string(),
    );
    view.flags = Some(Vec::new());
    view
}


/// Capture fixtures: the fork F2 builders' payload shapes
/// (worldgen basic / pick-world / query_yn prompt / world
/// name text entry, real upstream labels), for
/// --blitz-menu worldgen-fork|pick-world|prompt|text-input
/// sign-off captures. Not live payloads -- the smoke client
/// proves the wire ones.
pub fn fork_f2_fixture_view(name: &str) -> Option<MenuViewT> {
    fn row(id: &str, label: &str, ordinal: i32, selected: bool) -> MenuRowT {
        let mut r = MenuRowT::default();
        r.id = Some(id.to_string());
        r.label = Some(label.to_string());
        r.kind = MenuRowKind::Row;
        r.ordinal = ordinal;
        r.selected = selected;
        r.enabled = true;
        r
    }
    fn btn(id: &str, label: &str, keys: &[i32], selected: bool) -> MenuRowT {
        let mut r = row(id, label, -1, selected);
        r.kind = MenuRowKind::Button;
        if !keys.is_empty() {
            r.action_keys = Some(keys.to_vec());
        }
        r
    }
    fn line(label: &str, value: &str) -> proto::MenuLineT {
        let mut l = proto::MenuLineT::default();
        l.label = Some(label.to_string());
        l.value = Some(value.to_string());
        l
    }
    let mut view = MenuViewT::default();
    view.cell_w = 10;
    view.cell_h = 19;
    match name {
        "worldgen-fork" => {
            view.menu_id = Some("worldgen".to_string());
            view.title = Some("World options".to_string());
            view.header_line = Some("World: Alpha".to_string());
            view.footer = Some(
                "Up/Down select   Left/Right slider   Enter edit/activate   f finish   r reset   a randomize   Esc abort"
                    .to_string(),
            );
            view.tabs = Some(
                ["World", "Cities", "Monsters", "Items", "Mods"]
                    .iter()
                    .enumerate()
                    .map(|(i, label)| {
                        let mut t = btn(
                            &format!("wg-tab-{}", label.to_ascii_lowercase()),
                            label,
                            &[],
                            i == 0,
                        );
                        t.ordinal = i as i32;
                        t
                    })
                    .collect(),
            );
            let mut name_row = row("wg-name", "World name", 0, false);
            name_row.checked_text = Some("Alpha".to_string());
            name_row.columns = Some(vec!["Alpha".to_string()]);
            let slider = |i: i32, label: &str, level: &str, desc: &str| {
                let mut r = row(&format!("wg-slider-{i}"), label, i + 1, i == 0);
                r.detail = Some(desc.to_string());
                r.checked_text = Some(level.to_string());
                r.columns = Some(vec![level.to_string(), "0".to_string(), "3".to_string()]);
                r
            };
            view.rows = Some(vec![
                name_row,
                // Live 0.I-1 sliders (world_option_sliders.json,
                // smoke-verified): Cities/Difficulty/Random NPCs.
                slider(0, "Cities", "Suburbia", "Cities use default size and distances, with small to large cities separated by large rural areas."),
                slider(1, "Difficulty", "Cataclysm", "The default monster hunting and item collecting experience."),
                slider(2, "Random NPCs", "Lonely", "The default: NPCs are rare, but as expected in this ruined world."),
                row("wg-action-finish", "Create world (f)", 4, false),
                row("wg-action-reset", "Reset (r)", 5, false),
                row("wg-action-randomize", "Randomize (a)", 6, false),
            ]);
            view.cursor = 1;
            view.match_count = 17;
            view.flags = Some(vec!["state:basic".to_string(), "tab:world".to_string()]);
            let mut detail = proto::MenuDetailT::default();
            detail.title = Some("Cities: Suburbia".to_string());
            detail.description = Some(
                "Cities use default size and distances, with small to large cities separated by large rural areas."
                    .to_string(),
            );
            detail.stats = Some(vec![
                line("Level", "1 of 3"),
                line("Range", "Suburbia / Cityscape / Megacity"),
            ]);
            detail.buttons = Some(vec![
                btn("wg-slider-minus", "[-] Previous level", &[], false),
                btn("wg-slider-plus", "[+] Next level", &[], false),
                btn("wg-create", "Create world (f)", &[], true),
                btn("wg-reset", "Reset to defaults (r)", &[], false),
                btn("wg-randomize", "Randomize sliders (a)", &['a' as i32], false),
                btn("wg-advanced", "Advanced options (s)", &['s' as i32], false),
                btn("wg-mods", "Open mod manager (m)", &['m' as i32], false),
                btn("wg-abort", "Abort world generation (Esc)", &[0x1001], false),
            ]);
            view.detail = Some(Box::new(detail));
        }
        "pick-world" => {
            view.menu_id = Some("pick-world".to_string());
            view.title = Some("World selection".to_string());
            view.header_line = Some("2 world(s)".to_string());
            view.footer = Some(
                "Pick a world to enter game   Up/Down select   Enter confirm   Tab page   Esc back"
                    .to_string(),
            );
            let mut alpha = row("wg-pick-row-0", "Alpha", 0, false);
            alpha.checked_text = Some("(1)".to_string());
            let mut beta = row("wg-pick-row-1", "Beta", 1, true);
            beta.checked_text = Some("(0)".to_string());
            view.rows = Some(vec![alpha, beta]);
            view.cursor = 1;
            view.match_count = 2;
            view.flags = Some(vec!["state:pick-world".to_string(), "page:0".to_string()]);
            let mut detail = proto::MenuDetailT::default();
            detail.title = Some("Beta".to_string());
            detail.description = Some(
                "Enter this world. New worlds are created from the World tab of the main menu."
                    .to_string(),
            );
            detail.stats = Some(vec![line("Saved characters", "0")]);
            detail.buttons = Some(vec![
                btn("wg-pick-choose", "Enter world (Enter)", &[0x1002], false),
                btn("wg-pick-back", "Back (Esc)", &[0x1001], false),
            ]);
            view.detail = Some(Box::new(detail));
        }
        "prompt" => {
            view.menu_id = Some("prompt".to_string());
            view.title = Some("Prompt".to_string());
            view.header_line = Some("YESNO".to_string());
            view.footer = Some("Left/Right select   Enter confirm".to_string());
            view.rows = Some(vec![
                row("prompt-opt-0", "[Y]es", 0, false),
                row("prompt-opt-1", "[N]o", 1, true),
            ]);
            view.cursor = 1;
            view.match_count = 2;
            view.flags = Some(vec!["state:prompt".to_string()]);
            let mut detail = proto::MenuDetailT::default();
            detail.title = Some("Are you SURE you're finished? (Case Sensitive)".to_string());
            view.detail = Some(Box::new(detail));
        }
        "text-input" => {
            view.menu_id = Some("text-input".to_string());
            view.title = Some("World name:".to_string());
            view.footer = Some("Type, Enter confirms, Esc cancels".to_string());
            view.edit_prompt = Some("World name:".to_string());
            view.edit_text = Some("Alpha".to_string());
            view.flags = Some(vec!["state:text-input".to_string(), "editing".to_string()]);
            let mut detail = proto::MenuDetailT::default();
            detail.title = Some("World name:".to_string());
            detail.description =
                Some("Press [*] to randomize the world name.".to_string());
            detail.buttons = Some(vec![
                btn("text-edit-confirm", "Confirm (Enter)", &[0x1002], false),
                btn("text-edit-cancel", "Cancel (Esc)", &[0x1001], false),
            ]);
            view.detail = Some(Box::new(detail));
        }
        _ => return None,
    }
    Some(view)
}


/// Capture fixtures: the fork F3 chargen builder's payload
/// shapes (6 Modern steps + gender picker, real upstream
/// labels), for --blitz-menu chargen-fork-<step> |
/// chargen-picker sign-off captures. Not live payloads --
/// the smoke client proves the wire ones.
pub fn fork_f3_fixture_view(name: &str) -> Option<MenuViewT> {
    fn row(id: &str, label: &str, ordinal: i32, selected: bool) -> MenuRowT {
        let mut r = MenuRowT::default();
        r.id = Some(id.to_string());
        r.label = Some(label.to_string());
        r.kind = MenuRowKind::Row;
        r.ordinal = ordinal;
        r.selected = selected;
        r.enabled = true;
        r
    }
    fn btn(id: &str, label: &str, keys: &[i32], selected: bool) -> MenuRowT {
        let mut r = row(id, label, -1, selected);
        r.kind = MenuRowKind::Button;
        if !keys.is_empty() {
            r.action_keys = Some(keys.to_vec());
        }
        r
    }
    fn line(label: &str, value: &str) -> proto::MenuLineT {
        let mut l = proto::MenuLineT::default();
        l.label = Some(label.to_string());
        l.value = Some(value.to_string());
        l
    }
    fn heading(id: &str, label: &str, count: i32) -> MenuRowT {
        let mut r = row(id, label, -1, false);
        r.kind = MenuRowKind::Heading;
        r.count = count;
        r
    }
    let mut view = MenuViewT::default();
    view.cell_w = 10;
    view.cell_h = 19;
    if name == "chargen-picker" {
        view.menu_id = Some("chargen-picker".to_string());
        view.title = Some("Select gender".to_string());
        view.footer = Some("Up/Down select   Enter confirm   Esc cancel".to_string());
        view.rows = Some(vec![
            row("cg-pick-row-0", "Female", 0, true),
            row("cg-pick-row-1", "Male", 1, false),
            row("cg-pick-row-2", "Random", 2, false),
        ]);
        view.cursor = 0;
        view.match_count = 3;
        view.flags = Some(vec!["state:chargen-picker".to_string()]);
        let mut detail = proto::MenuDetailT::default();
        detail.title = Some("Female".to_string());
        detail.buttons = Some(vec![
            btn("cg-pick-choose", "Choose (Enter)", &[0x1002], true),
            btn("cg-pick-cancel", "Cancel (Esc)", &[0x1001], false),
        ]);
        view.detail = Some(Box::new(detail));
        return Some(view);
    }
    // (step index, classic tab, flags step slug)
    let (step, tab, slug) = match name {
        "chargen-fork-scenario" => (0, 1, "scenario"),
        "chargen-fork-profession" => (1, 2, "profession"),
        "chargen-fork-stats" => (2, 4, "stats"),
        "chargen-fork-traits" => (3, 5, "traits"),
        "chargen-fork-skills" => (4, 6, "skills"),
        "chargen-fork-review" => (5, 7, "review"),
        _ => return None,
    };
    view.menu_id = Some("chargen".to_string());
    view.title = Some("New character".to_string());
    view.header_line = Some("Survivor · F3Hero / Unemployed".to_string());
    view.flags = Some(vec![
        format!("step:{slug}"),
        format!("classic-tab:{tab}"),
    ]);
    let steps = ["1 Scenario", "2 Profession", "3 Stats", "4 Traits", "5 Skills", "6 Review"];
    let slugs = ["scenario", "profession", "stats", "traits", "skills", "review"];
    view.tabs = Some(
        steps.iter().enumerate().map(|(i, label)| {
            let mut t = btn(&format!("cg-step-{}", slugs[i]), label, &[], i == step);
            t.ordinal = i as i32;
            t
        }).collect(),
    );
    if step == 0 {
        view.subtabs = Some(vec![
            btn("cg-sub-scenario", "Scenario", &[], true),
            btn("cg-sub-points", "Points (pool)", &[], false),
        ]);
    } else if step == 1 {
        view.subtabs = Some(vec![
            btn("cg-sub-profession", "Profession", &[], true),
            btn("cg-sub-background", "Background", &[], false),
        ]);
    }
    let mut detail = proto::MenuDetailT::default();
    match step {
        0 => {
            view.footer = Some("Tab/click step   Enter choose   f filter   r reset filter   s sort   * random   Esc quit".to_string());
            view.match_count = 3;
            let mut a = row("cg-row-0", "Evacuee", 0, true);
            a.detail = Some("Evacuee shelter".to_string());
            a.checked_text = Some("0 pts · selected".to_string());
            let mut b = row("cg-row-1", "Missed", 1, false);
            b.detail = Some("Your home".to_string());
            b.checked_text = Some("-1 pts".to_string());
            let mut c = row("cg-row-2", "Challenge - Lab Patient", 2, false);
            c.detail = Some("Lab".to_string());
            c.checked_text = Some("4 pts".to_string());
            view.rows = Some(vec![a, b, c]);
            view.cursor = 0;
            detail.title = Some("Evacuee".to_string());
            detail.description = Some("You were evacuated to a shelter when the Cataclysm hit.".to_string());
            detail.stats = Some(vec![line("Points", "0"), line("Start", "Evacuee shelter"), line("Selected", "yes")]);
            detail.buttons = Some(vec![
                btn("cg-choose", "Choose scenario (Enter)", &[0x1002], true),
                btn("cg-sort", "Sort (s)", &['s' as i32], false),
                btn("cg-gender", "Change gender (@)", &['@' as i32], false),
                btn("cg-next", "Next: PROFESSION (Tab)", &[0x1003], false),
                btn("cg-quit", "Quit to main menu (Esc)", &[0x1001], false),
            ]);
        }
        1 => {
            view.footer = Some("Tab/click step   Enter choose   f filter   r reset filter   s sort   * random   Esc quit".to_string());
            view.match_count = 3;
            let mut a = row("cg-row-0", "Unemployed", 0, true);
            a.checked_text = Some("0 pts · selected".to_string());
            let mut b = row("cg-row-1", "Firefighter", 1, false);
            b.checked_text = Some("3 pts".to_string());
            let mut c = row("cg-row-2", "Bionic Prepper", 2, false);
            c.checked_text = Some("5 pts".to_string());
            view.rows = Some(vec![a, b, c]);
            view.cursor = 0;
            detail.title = Some("Unemployed".to_string());
            detail.description = Some("You were unemployed before the Cataclysm.".to_string());
            detail.stats = Some(vec![line("Points", "0"), line("Selected", "yes")]);
            detail.buttons = Some(vec![
                btn("cg-choose", "Choose profession (Enter)", &[0x1002], true),
                btn("cg-randomize", "Randomize (*)", &[], false),
                btn("cg-next", "Next: BACKGROUND (Tab)", &[0x1003], false),
                btn("cg-quit", "Quit to main menu (Esc)", &[0x1001], false),
            ]);
        }
        2 => {
            view.footer = Some("Tab/click step   arrows adjust   Enter next   Esc quit".to_string());
            view.match_count = -1;
            let stats = [("Strength", 9, "31"), ("Dexterity", 8, "25"), ("Intelligence", 8, "25"), ("Perception", 8, "25")];
            view.rows = Some(stats.iter().enumerate().map(|(i, (label, v, pct))| {
                let mut r = row(&format!("cg-row-{i}"), label, i as i32, i == 0);
                r.checked_text = Some(v.to_string());
                r.columns = Some(vec![v.to_string(), pct.to_string(), "above average".to_string()]);
                r.count = *v;
                r
            }).collect());
            view.cursor = 0;
            detail.title = Some("Strength 9".to_string());
            detail.description = Some("Stats range 4..20 in this pool.".to_string());
            detail.stats = Some(vec![line("Value", "9"), line("Points", "Survivor")]);
            detail.buttons = Some(vec![
                btn("cg-stat-minus", "[-] Lower stat", &[], false),
                btn("cg-stat-plus", "[+] Raise stat", &[], false),
                btn("cg-next", "Next: TRAITS (Tab)", &[0x1003], false),
                btn("cg-quit", "Quit to main menu (Esc)", &[0x1001], false),
            ]);
        }
        3 => {
            view.footer = Some("Tab/click step   Enter choose   f filter   r reset filter   s sort   * random   Esc quit".to_string());
            view.match_count = 4;
            let mut a = row("cg-row-0", "Fleet-Footed", 0, true);
            a.checked_text = Some("[x] +2 pts".to_string());
            let mut b = row("cg-row-1", "Night Vision", 1, false);
            b.checked_text = Some("[ ] +1 pts".to_string());
            let mut c = row("cg-row-2", "Weak Stomach", 2, false);
            c.checked_text = Some("[ ] -2 pts".to_string());
            let mut d = row("cg-row-3", "Albino", 3, false);
            d.checked_text = Some("[ ] 0 pts".to_string());
            view.rows = Some(vec![
                heading("cg-heading-positive", "Positive traits", 2), a, b,
                heading("cg-heading-negative", "Negative traits", 1), c,
                heading("cg-heading-neutral", "Neutral traits", 1), d,
            ]);
            view.cursor = 0;
            detail.title = Some("Fleet-Footed".to_string());
            detail.description = Some("You move faster than most.".to_string());
            detail.stats = Some(vec![line("Points", "+2"), line("State", "chosen")]);
            detail.buttons = Some(vec![
                btn("cg-choose", "Toggle trait (Enter)", &[0x1002], true),
                btn("cg-randomize", "Randomize (*)", &[], false),
                btn("cg-next", "Next: SKILLS (Tab)", &[0x1003], false),
                btn("cg-quit", "Quit to main menu (Esc)", &[0x1001], false),
            ]);
        }
        4 => {
            view.footer = Some("Tab/click step   Left/Right allocate   Esc quit".to_string());
            view.match_count = 3;
            let skills = [("Melee", 1), ("Dodging", 0), ("First aid", 0)];
            view.rows = Some(skills.iter().enumerate().map(|(i, (label, v))| {
                let mut r = row(&format!("cg-row-{i}"), label, i as i32, i == 0);
                r.checked_text = Some(v.to_string());
                r.columns = Some(vec![v.to_string(), "0".to_string(), v.to_string()]);
                r.count = *v;
                r
            }).collect());
            view.cursor = 0;
            detail.title = Some("Melee".to_string());
            detail.description = Some("Skill at fighting with melee weapons.".to_string());
            detail.stats = Some(vec![line("Allocated", "1"), line("Points", "Survivor")]);
            detail.buttons = Some(vec![
                btn("cg-skill-minus", "[-] Lower skill", &[], false),
                btn("cg-skill-plus", "[+] Raise skill", &[], false),
                btn("cg-next", "Next: DESCRIPTION (Tab)", &[0x1003], false),
                btn("cg-quit", "Quit to main menu (Esc)", &[0x1001], false),
            ]);
        }
        _ => {
            view.footer = Some("Enter edit   @ gender   $ outfit   ! template   n name   Tab Begin   Esc quit".to_string());
            view.match_count = -1;
            let fields = [("Name", "F3Hero"), ("Gender", "Female"), ("Outfit", "Female"), ("Height", "170 cm"), ("Age", "30"), ("Blood", "O+"), ("Location", "Random location")];
            view.rows = Some(fields.iter().enumerate().map(|(i, (label, v))| {
                let mut r = row(&format!("cg-row-{i}"), label, i as i32, i == 0);
                r.checked_text = Some(v.to_string());
                r.columns = Some(vec![v.to_string()]);
                r
            }).collect());
            view.cursor = 0;
            detail.title = Some("Review".to_string());
            detail.description = Some("Begin starts the game with this character.".to_string());
            detail.verdict = Some("Valid build.".to_string());
            detail.verdict_ok = true;
            detail.has_verdict = true;
            detail.stats = Some(vec![
                line("Name", "F3Hero"), line("Scenario", "Evacuee"),
                line("Profession", "Unemployed"), line("Points", "Survivor"),
                line("World", "F3Alpha"),
            ]);
            detail.buttons = Some(vec![
                btn("cg-begin", "Begin (Tab)", &[0x1003], true),
                btn("cg-name-edit", "Edit name…", &[], false),
                btn("cg-location", "Choose location (/)", &['/' as i32], false),
                btn("cg-quit", "Quit to main menu (Esc)", &[0x1001], false),
            ]);
        }
    }
    view.detail = Some(Box::new(detail));
    Some(view)
}

/// The contextual-dropdown document from its payload alone.
fn context_view_html(view: &MenuViewT) -> String {
    let (left, top) = pstr(&view.header_line)
        .split_once(',')
        .unwrap_or(("0", "0"));
    let mut rows = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        let sel = if row.selected { " selected" } else { "" };
        rows.push_str(&format!(
            r#"<div class="ctx-row{sel}" id="{}">{}</div>"#,
            escape_html(pstr(&row.id)),
            esc(pstr(&row.label))
        ));
    }
    format!(
        "<!DOCTYPE html>\n<html><head><style>{CONTEXT_CSS}</style></head>\n<body>\
         <section class=\"ctx-panel\" style=\"left:{left}px;top:{top}px\">\
         <div class=\"ctx-title\">{}</div>{rows}\
         <div class=\"ctx-footer\">{}</div>\
         </section></body></html>",
        esc(pstr(&view.title)),
        esc(pstr(&view.footer)),
    )
}

/// Shared M1 detail pane (Help mockup 12 / List mockup
/// 11): title, description, stat lines, buttons
/// (disabled = honest refusal), notes.
fn m1_detail_html(view: &MenuViewT) -> String {
    m1_detail_html_class(view, "")
}

fn m1_detail_html_class(view: &MenuViewT, extra_class: &str) -> String {
    let Some(detail) = view.detail.as_deref() else {
        return String::new();
    };
    let mut stats = String::new();
    for line in detail.stats.as_deref().unwrap_or(&[]) {
        stats.push_str(&format!(
            r#"<div class="m1-stat"><span class="grow">{}</span><span>{}</span></div>"#,
            esc(pstr(&line.label)),
            esc(pstr(&line.value))
        ));
    }
    let mut buttons = String::new();
    for b in detail.buttons.as_deref().unwrap_or(&[]) {
        let primary = if (matches!(pstr(&b.id), "help-open" | "list-examine")
            || b.selected)
            && b.enabled
        {
            " primary"
        } else {
            ""
        };
        let disabled = if b.enabled { "" } else { " disabled" };
        buttons.push_str(&format!(
            r#"<div class="rem-btn{primary}{disabled}" id="{}">{}</div>"#,
            escape_html(pstr(&b.id)),
            esc(pstr(&b.label))
        ));
    }
    let mut notes = String::new();
    for note in detail.notes.as_deref().unwrap_or(&[]) {
        notes.push_str(&format!(r#"<div class="m1-note">{}</div>"#, esc(note)));
    }
    // M4: requirements verdict + detail groups (construction
    // stages / zone options) render in the shared pane.
    let verdict = if detail.has_verdict {
        let class = if detail.verdict_ok {
            "m4-verdict m4-verdict-ok"
        } else {
            "m4-verdict m4-verdict-bad"
        };
        format!(
            r#"<div class="{class}">{}</div>"#,
            esc(pstr(&detail.verdict))
        )
    } else {
        String::new()
    };
    let mut groups = String::new();
    for group in detail.groups.as_deref().unwrap_or(&[]) {
        groups.push_str(&format!(
            r#"<div class="m1-heading">{}</div>"#,
            esc(pstr(&group.title))
        ));
        for line in group.lines.as_deref().unwrap_or(&[]) {
            let mark = if line.has_ok {
                if line.ok { "+ " } else { "- " }
            } else {
                ""
            };
            let class = if line.has_ok && !line.ok {
                "m1-stat rem-warn"
            } else {
                "m1-stat"
            };
            let label = pstr(&line.label);
            let value = pstr(&line.value);
            if label.is_empty() {
                groups.push_str(&format!(
                    r#"<div class="{class}"><span class="grow">{mark}{}</span></div>"#,
                    esc(value)
                ));
            } else {
                groups.push_str(&format!(
                    r#"<div class="{class}"><span class="grow">{mark}{}</span><span>{}</span></div>"#,
                    esc(label),
                    esc(value)
                ));
            }
        }
    }
    let btns_style = if extra_class.is_empty() {
        ""
    } else {
        r#" style="flex-direction: row; flex-wrap: wrap; width: 100%""#
    };
    format!(
        r#"<section class="rem-panel m1-detail {extra_class}">
<div class="m1-detail-title">{}</div>
<div class="m1-detail-desc">{}</div>
{verdict}
{stats}
{groups}
<div class="m1-btns"{btns_style}>{buttons}</div>
{notes}
</section>"#,
        esc(pstr(&detail.title)),
        esc(pstr(&detail.description))
    )
}

/// Shared M1 search + tabs header. `search_id` is the
/// template-fixed search box id (menu-action dispatch
/// opens filter entry, the log shape).
fn m1_header_html(view: &MenuViewT, search_id: &str, placeholder: &str) -> String {
    let editing = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "editing");
    let search = pstr(&view.search_text);
    let shown = if search.is_empty() && !editing {
        format!(r#"<span class="rem-dim">{placeholder}</span>"#)
    } else {
        format!("{}{}", esc(search), if editing { "▌" } else { "" })
    };
    let mut tabs = String::new();
    for tab in view.tabs.as_deref().unwrap_or(&[]) {
        let sel = if tab.selected { " selected" } else { "" };
        let count = if tab.count > 0 {
            format!(" ({})", tab.count)
        } else {
            String::new()
        };
        tabs.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="{}">{}{count}</div>"#,
            escape_html(pstr(&tab.id)),
            esc(pstr(&tab.label))
        ));
    }
    format!(
        r#"<div class="rem-search" id="{search_id}">Search: {shown} <span class="rem-dim">({} matches)</span></div>
<div class="rem-tabs">{tabs}</div>"#,
        view.match_count
    )
}

/// The Help document from its payload alone (M1,
/// mockup 12): search + context tabs, collapsible
/// context headings, match rows with their key at the
/// right, detail pane with "open that menu".
fn help_view_html(view: &MenuViewT) -> String {
    let mut rows = String::new();
    let note = pstr(&view.list_note);
    if !note.is_empty() {
        rows.push_str(&format!(
            r#"<div class="rem-line rem-dim">{}</div>"#,
            esc(note)
        ));
    }
    for row in view.rows.as_deref().unwrap_or(&[]) {
        if row.kind == MenuRowKind::Heading {
            let mark = if row.collapsed { "[+]" } else { "[-]" };
            rows.push_str(&format!(
                r#"<div class="m1-heading" id="{}">{mark} {} ({})</div>"#,
                escape_html(pstr(&row.id)),
                esc(pstr(&row.label)),
                row.count
            ));
        } else {
            let sel = if row.selected { " selected" } else { "" };
            let disabled = if row.enabled { "" } else { " m1-row-disabled" };
            let suffix = if row.enabled { "" } else { " (not yet in sim)" };
            rows.push_str(&format!(
                r#"<div class="rem-row{sel}{disabled}" id="{}"><span class="grow">{}{suffix}</span><span class="m1-key">{}</span></div>"#,
                escape_html(pstr(&row.id)),
                esc(pstr(&row.label)),
                esc(pstr(&row.checked_text))
            ));
        }
    }
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{}</div>
{}{rows}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        m1_header_html(view, "help-search", "keybindings..."),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The List items document from its payload alone (M1,
/// mockup 11): search + Items/Monsters/Both tabs,
/// section headings on Both, distance columns, detail
/// pane with Examine/Compare/Walk-to/Sort.
fn list_view_html(view: &MenuViewT) -> String {
    let mut rows = String::new();
    let note = pstr(&view.list_note);
    if !note.is_empty() {
        rows.push_str(&format!(
            r#"<div class="rem-line rem-dim">{}</div>"#,
            esc(note)
        ));
    }
    for row in view.rows.as_deref().unwrap_or(&[]) {
        if row.kind == MenuRowKind::Heading {
            let mark = if row.collapsed { "[+]" } else { "[-]" };
            rows.push_str(&format!(
                r#"<div class="m1-heading" id="{}">{mark} {} ({})</div>"#,
                escape_html(pstr(&row.id)),
                esc(pstr(&row.label)),
                row.count
            ));
        } else {
            let sel = if row.selected { " selected" } else { "" };
            let monster = pstr(&row.detail) == "monster";
            let name_class = if monster { " rem-warn" } else { "" };
            let col = row
                .columns
                .as_deref()
                .and_then(|c| c.first())
                .map(|c| c.as_str())
                .unwrap_or("");
            rows.push_str(&format!(
                r#"<div class="rem-row{sel}" id="{}"><span class="grow{name_class}">{}</span><span class="m1-col">{}</span></div>"#,
                escape_html(pstr(&row.id)),
                esc(pstr(&row.label)),
                esc(col)
            ));
        }
    }
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">({})</span></div>
{}{rows}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "list-search", "nearby..."),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// Shared M3 row rendering (Bionics/Mutations/Medical):
/// collapsible headings, status at the right
/// (`checked_text`), columns, and HP/power bars whose
/// width is the payload row `count` percent (part HP /
/// power pct, sim-computed — the template invents no
/// numbers).
fn m3_rows_html(view: &MenuViewT) -> String {
    let mut rows = String::new();
    let note = pstr(&view.list_note);
    if !note.is_empty() {
        rows.push_str(&format!(
            r#"<div class="rem-line rem-dim">{}</div>"#,
            esc(note)
        ));
    }
    for row in view.rows.as_deref().unwrap_or(&[]) {
        let id = pstr(&row.id);
        if row.kind == MenuRowKind::Heading {
            let mark = if row.collapsed { "[+]" } else { "[-]" };
            rows.push_str(&format!(
                r#"<div class="m1-heading" id="{}">{mark} {} ({})</div>"#,
                escape_html(id),
                esc(pstr(&row.label)),
                row.count
            ));
            continue;
        }
        let sel = if row.selected { " selected" } else { "" };
        let disabled = if row.enabled { "" } else { " m1-row-disabled" };
        let status = pstr(&row.checked_text);
        let status_class = match status {
            "active" | "can build" | "enabled" => "m3-status m3-on",
            "faulty" | "negative" | "missing" | "disabled" => {
                "m3-status m3-bad"
            }
            "positive" | "activatable" => "m3-status m3-good",
            _ => "m3-status",
        };
        let col = row
            .columns
            .as_deref()
            .and_then(|c| c.first())
            .map(|c| c.as_str())
            .unwrap_or("");
        // Bars: body-part HP and the bionic power row.
        let bar = if id.starts_with("med-part-") || id == "bio-power-row" {
            let pct = row.count.clamp(0, 100);
            let class = if id == "bio-power-row" {
                "m3-bar m3-bar-power"
            } else if pct <= 25 {
                "m3-bar m3-bar-low"
            } else if pct <= 55 {
                "m3-bar m3-bar-mid"
            } else {
                "m3-bar"
            };
            format!(
                r#"<span class="m3-bar-track"><span class="{class}" style="width:{pct}%"></span></span>"#
            )
        } else {
            String::new()
        };
        let detail = pstr(&row.detail);
        let detail_html = if detail.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="m3-row-detail">{}</span>"#, esc(detail))
        };
        rows.push_str(&format!(
            r#"<div class="rem-row{sel}{disabled}" id="{}"><span class="grow">{} {detail_html}</span>{bar}<span class="m1-col">{}</span><span class="{status_class}">{}</span></div>"#,
            escape_html(id),
            esc(pstr(&row.label)),
            esc(col),
            esc(status)
        ));
    }
    rows
}

/// M3 tabs-only header (Medical: no search box in the
/// mockup; vitals ride `header_line`).
fn m3_tabs_html(view: &MenuViewT) -> String {
    let mut tabs = String::new();
    for tab in view.tabs.as_deref().unwrap_or(&[]) {
        let sel = if tab.selected { " selected" } else { "" };
        tabs.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="{}">{}</div>"#,
            escape_html(pstr(&tab.id)),
            esc(pstr(&tab.label))
        ));
    }
    format!(r#"<div class="rem-tabs">{tabs}</div>"#)
}

/// The Bionics document from its payload alone (M3,
/// mockup 05): search + All/Active/Passive/Faulty tabs,
/// INSTALLED/POWER sections, power header, detail with
/// applicable-only verbs.
fn bionics_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "bio-search", "bionics..."),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The Mutations document from its payload alone (M3,
/// mockup 06): search + All/Positive/Negative/
/// Activatable tabs, TRAITS/CATEGORIES sections,
/// detail with Activate only when activatable.
fn mutations_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{}</div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        m1_header_html(view, "mut-search", "mutations..."),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The Medical/body document from its payload alone
/// (M3, mockup 07): Body/Medical tabs, part HP bars +
/// CONDITIONS (Body) or EFFECTS/STATS (Medical),
/// vitals header, detail + treatment buttons.
fn medical_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_tabs_html(view),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The Construction document from its payload alone (M4,
/// mockup 09): search + category tabs, CAN BUILD NOW /
/// MISSING sections, detail verdict + stage requirement
/// groups + Build button.
fn construction_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "con-search", "construction..."),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// M6 society row rendering: label + detail, deadline/
/// standing at the right (`checked_text` / first column).
fn m6_rows_html(rows: &[proto::MenuRowT], note: &str) -> String {
    let mut out = String::new();
    if !note.is_empty() {
        out.push_str(&format!(
            r#"<div class="rem-line rem-dim m6-empty">{}</div>"#,
            esc(note)
        ));
    }
    for row in rows {
        let sel = if row.selected { " selected" } else { "" };
        let disabled = if row.enabled { "" } else { " m1-row-disabled" };
        let detail = pstr(&row.detail);
        let detail_html = if detail.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="m3-row-detail">{}</span>"#, esc(detail))
        };
        let col = row
            .columns
            .as_deref()
            .and_then(|c| c.first())
            .map(|c| c.as_str())
            .unwrap_or("");
        let right = if !pstr(&row.checked_text).is_empty() {
            pstr(&row.checked_text)
        } else {
            col
        };
        out.push_str(&format!(
            r#"<div class="rem-row{sel}{disabled}" id="{}"><span class="grow">{} {detail_html}</span><span class="m1-col">{}</span></div>"#,
            escape_html(pstr(&row.id)),
            esc(pstr(&row.label)),
            esc(right)
        ));
    }
    out
}

/// The Missions document from its payload alone (M6,
/// mockup 03): Active/Completed/Failed tabs + search,
/// mission list with deadline at the right, detail
/// giver/objective/deadline/reward, Track live only on
/// Active, Abandon grey (no Classic verb).
fn missions_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} (M) <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "mis-search", "missions..."),
        m6_rows_html(view.rows.as_deref().unwrap_or(&[]), pstr(&view.list_note)),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The Factions document from its payload alone (M6,
/// mockup 04): Classic's five tabs + search, known list
/// with standing at the right, detail description +
/// standing, verb grey (unmodelled Classic CONFIRM).
fn factions_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} (#) <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "fac-search", "factions..."),
        m6_rows_html(view.rows.as_deref().unwrap_or(&[]), pstr(&view.list_note)),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// M7 hub/diary row rendering: label + detail, verdict/
/// state at the right, colors swatch from the payload
/// rgb column. Long lists window around the selected
/// row (colors 32 rows; palette_top shape).
fn m7_rows_html(view: &MenuViewT) -> String {
    let rows = view.rows.as_deref().unwrap_or(&[]);
    let note = pstr(&view.list_note);
    let mut out = String::new();
    if !note.is_empty() {
        out.push_str(&format!(
            r#"<div class="rem-line rem-dim m6-empty">{}</div>"#,
            esc(note)
        ));
    }
    let page = 18usize;
    let sel_pos = rows.iter().position(|r| r.selected).unwrap_or(0);
    let top = if sel_pos >= page { sel_pos + 1 - page } else { 0 };
    for row in rows.iter().skip(top).take(page) {
        let sel = if row.selected { " selected" } else { "" };
        let disabled = if row.enabled { "" } else { " m1-row-disabled" };
        let detail = pstr(&row.detail);
        let detail_html = if detail.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="m3-row-detail">{}</span>"#, esc(detail))
        };
        let swatch = row
            .columns
            .as_deref()
            .and_then(|c| c.first())
            .filter(|c| c.starts_with("rgb("))
            .map(|c| {
                format!(
                    r#"<span class="m7-swatch" style="background:{}"></span>"#,
                    esc(c)
                )
            })
            .unwrap_or_default();
        out.push_str(&format!(
            r#"<div class="rem-row{sel}{disabled}" id="{}">{swatch}<span class="grow">{} {detail_html}</span><span class="m1-col">{}</span></div>"#,
            escape_html(pstr(&row.id)),
            esc(pstr(&row.label)),
            esc(pstr(&row.checked_text))
        ));
    }
    out
}

/// M7 scope subtabs (Global/Character) under the hub tabs.
fn m7_subtabs_html(view: &MenuViewT) -> String {
    let subs = view.subtabs.as_deref().unwrap_or(&[]);
    if subs.is_empty() {
        return String::new();
    }
    let mut out = String::from(r#"<div class="rem-tabs m7-subtabs">"#);
    for tab in subs {
        let sel = if tab.selected { " selected" } else { "" };
        let count = if tab.count > 0 {
            format!(" ({})", tab.count)
        } else {
            String::new()
        };
        out.push_str(&format!(
            r#"<div class="rem-tab{sel}" id="{}">{}{count}</div>"#,
            escape_html(pstr(&tab.id)),
            esc(pstr(&tab.label))
        ));
    }
    out.push_str("</div>");
    out
}

fn m7_edit_html(view: &MenuViewT) -> String {
    if view.edit_prompt.is_some() || view.edit_text.is_some() {
        format!(
            r#"<div class="rem-search">{} {}▌</div>"#,
            esc(pstr(&view.edit_prompt)),
            esc(pstr(&view.edit_text))
        )
    } else {
        String::new()
    }
}

/// The Managers hub document from its payload alone
/// (M7, mockup 13): five manager tabs, scope subtabs,
/// search + rule list, detail editor with applicable
/// Classic verbs; rule edit rides edit_text.
fn managers_view_html(view: &MenuViewT) -> String {
    let heading = match view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find_map(|f| f.strip_prefix("tab:"))
    {
        Some("safemode") => "SAFE MODE RULES",
        Some("autonotes") => "AUTO-NOTE CATEGORIES",
        Some("distraction") => "DISTRACTIONS",
        Some("colors") => "COLORS",
        _ => "AUTO-PICKUP RULES",
    };
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}<div class="m7-heading">[-] {heading}</div>{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "mgr-search", "rules..."),
        m7_subtabs_html(view),
        m7_edit_html(view),
        m7_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m7-mgr-detail")
    ))
}

/// The Diary document from its payload alone (M7,
/// mockup 14): Diary/Scores/Kills tabs, entry list +
/// detail (text, changes, recent events), Classic
/// verbs (new/edit/delete/export) as buttons.
fn diary_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_tabs_html(view),
        m7_edit_html(view),
        m7_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m7-diary-detail")
    ))
}

/// M8 row rendering: headings with collapse marks,
/// inline [-]/[+] steppers (derived ids the hit-test
/// knows: cg-stat-{i}-minus/plus, cg-skill-{i}-minus/
/// plus, wg-slider-{i}-minus/plus, wg-opt-{row}-minus/
/// plus, wg-seed-minus/plus) and stat bars from the
/// payload columns. `steppers` names the row family.
fn m8_rows_html(view: &MenuViewT) -> String {
    let rows = view.rows.as_deref().unwrap_or(&[]);
    let note = pstr(&view.list_note);
    let mut out = String::new();
    if !note.is_empty() {
        out.push_str(&format!(
            r#"<div class="rem-line rem-dim m6-empty">{}</div>"#,
            esc(note)
        ));
    }
    let flags = view.flags.as_deref().unwrap_or(&[]);
    let has_flag = |f: &str| flags.iter().any(|x| x == f);
    for row in rows {
        if row.kind == MenuRowKind::Heading {
            let mark = if row.collapsed { "[+]" } else { "[-]" };
            let count = if row.count > 0 {
                format!(" ({})", row.count)
            } else {
                String::new()
            };
            out.push_str(&format!(
                r#"<div class="m1-heading" id="{}">{mark} {}{count}</div>"#,
                escape_html(pstr(&row.id)),
                esc(pstr(&row.label))
            ));
            continue;
        }
        let sel = if row.selected { " selected" } else { "" };
        let disabled = if row.enabled { "" } else { " m1-row-disabled" };
        let detail = pstr(&row.detail);
        let detail_html = if detail.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="m3-row-detail">{}</span>"#, esc(detail))
        };
        let cols = row.columns.as_deref().unwrap_or(&[]);
        let col = |i: usize| cols.get(i).map(|s| s.as_str()).unwrap_or("");
        let id = pstr(&row.id);
        // Inline stepper + bar/value cell per family.
        let right = if has_flag("step:stats") && id.starts_with("cg-row-") {
            let pct: i32 = col(1).parse().unwrap_or(0);
            format!(
                r#"<span class="m8-stepper" id="cg-stat-{0}-minus">[-]</span><span class="m8-value">{1}</span><span class="m8-stepper" id="cg-stat-{0}-plus">[+]</span><span class="m8-bar"><span class="m8-bar-fill" style="width:{pct}%"></span></span>"#,
                row.ordinal,
                esc(col(0))
            )
        } else if has_flag("step:skills") && id.starts_with("cg-row-") {
            format!(
                r#"<span class="m8-stepper" id="cg-skill-{0}-minus">[-]</span><span class="m8-value">{1}</span><span class="m8-stepper" id="cg-skill-{0}-plus">[+]</span>"#,
                row.ordinal,
                esc(pstr(&row.checked_text))
            )
        } else if id.starts_with("wg-slider-") {
            let slider = row.ordinal - 1;
            format!(
                r#"<span class="m8-stepper" id="wg-slider-{slider}-minus">[-]</span><span class="m8-value">{}</span><span class="m8-stepper" id="wg-slider-{slider}-plus">[+]</span>"#,
                esc(pstr(&row.checked_text))
            )
        } else if id == "wg-seed" {
            format!(
                r#"<span class="m8-stepper" id="wg-seed-minus">[-]</span><span class="m8-value">{}</span><span class="m8-stepper" id="wg-seed-plus">[+]</span>"#,
                esc(pstr(&row.checked_text))
            )
        } else if id.starts_with("wg-opt-") {
            format!(
                r#"<span class="m8-stepper" id="wg-opt-{0}-minus">[-]</span><span class="m8-value">{1}</span><span class="m8-stepper" id="wg-opt-{0}-plus">[+]</span>"#,
                row.ordinal,
                esc(pstr(&row.checked_text))
            )
        } else {
            format!(
                r#"<span class="m1-col">{}</span>"#,
                esc(pstr(&row.checked_text))
            )
        };
        out.push_str(&format!(
            r#"<div class="rem-row{sel}{disabled}" id="{}"><span class="grow">{} {detail_html}</span>{right}</div>"#,
            escape_html(id),
            esc(pstr(&row.label))
        ));
    }
    out
}

/// M8 search box (chargen list steps / worldgen
/// options): fixed template id, match count.
fn m8_search_html(view: &MenuViewT, search_id: &str, placeholder: &str) -> String {
    let editing = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "editing");
    let search = pstr(&view.search_text);
    let shown = if search.is_empty() && !editing {
        format!(r#"<span class="rem-dim">{placeholder}</span>"#)
    } else {
        format!("{}{}", esc(search), if editing { "▌" } else { "" })
    };
    format!(
        r#"<div class="rem-search" id="{search_id}">Search: {shown} <span class="rem-dim">({} matches)</span></div>"#,
        view.match_count
    )
}

/// The Chargen document from its payload alone (M8,
/// mockup 20, D5): six step tabs (+ Classic subtabs),
/// points header always visible, search on list steps,
/// stat/skill steppers + bars, traits collapse
/// headings, detail with applicable verbs, Review
/// verdict. Name/modal text entry rides edit_text.
fn chargen_view_html(view: &MenuViewT) -> String {
    let flags = view.flags.as_deref().unwrap_or(&[]);
    let classic_tab = flags
        .iter()
        .find_map(|f| f.strip_prefix("classic-tab:"))
        .unwrap_or("");
    let search = if matches!(classic_tab, "1" | "2" | "3" | "5") {
        m8_search_html(view, "cg-search", "filter...")
    } else {
        String::new()
    };
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="m8-points">{}</span></div>
{}{}{}{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_tabs_html(view),
        m7_subtabs_html(view),
        search,
        m7_edit_html(view),
        m8_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m8-detail")
    ))
}

/// The Worldgen document from its payload alone (M8,
/// mockup 21): World/Cities/Monsters/Items/Mods tabs,
/// search across options, slider/option steppers,
/// detail description + range, reset defaults +
/// Create world buttons.
fn worldgen_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_tabs_html(view),
        m8_search_html(view, "wg-search", "options..."),
        m7_edit_html(view),
        m8_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m8-detail")
    ))
}

/// M8 Preset Character / World manage documents:
/// clickable entry list + detail (Classic verbs).
fn m8_list_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m7_edit_html(view),
        m8_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m8-detail")
    ))
}


/// F2 pick-world document: page tabs (when >1 page) + world
/// rows windowed to the upstream page + detail. No create
/// entry (upstream >=2-world semantics).
fn pick_world_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_tabs_html(view),
        m8_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m8-detail")
    ))
}

/// F2 generic prompt document (query_popup/query_yn): the
/// message is the detail title, options are the rows
/// (click = Left/Right cursor moves + Enter upstream).
fn prompt_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m8_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m8-detail")
    ))
}

/// F2 text-input document (string popups both impls +
/// number popup): live buffer on the edit line, detail
/// description + Confirm/Cancel buttons.
fn text_input_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{}</div>
{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        m7_edit_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m8-detail")
    ))
}

/// M6 Chat / ChatSelect / NPC-menu documents: clickable
/// entry list (no invlet letters) + detail pane; chat
/// text entry rides edit_text/edit_prompt.
fn chat_view_html(view: &MenuViewT) -> String {
    let edit = if view.edit_prompt.is_some() || view.edit_text.is_some() {
        format!(
            r#"<div class="rem-search">{} {}▌</div>"#,
            esc(pstr(&view.edit_prompt)),
            esc(pstr(&view.edit_text))
        )
    } else {
        String::new()
    };
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{}</div>
{edit}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        m6_rows_html(view.rows.as_deref().unwrap_or(&[]), pstr(&view.list_note)),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The NPC dialogue document from its payload alone
/// (M6, mockup 22, D7): speech panel (history) +
/// clickable responses left, side panel NPC/faction/
/// attitude/health + Trade/Ask/Follow/Wait/Give buttons
/// greyed when the topic does not offer them.
fn dialogue_view_html(view: &MenuViewT) -> String {
    let mut speech = String::new();
    for panel in view.panels.as_deref().unwrap_or(&[]) {
        speech.push_str(&format!(
            r#"<div class="m1-heading">{}</div>"#,
            esc(pstr(&panel.title))
        ));
        for line in panel.lines.as_deref().unwrap_or(&[]) {
            speech.push_str(&format!(
                r#"<div class="m6-speech"><span class="rem-name">{}:</span> {}</div>"#,
                esc(pstr(&line.label)),
                esc(pstr(&line.value))
            ));
        }
    }
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
<div class="m6-speech-panel">{speech}</div>
<div class="m1-heading">Your response:</div>
{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m6_rows_html(view.rows.as_deref().unwrap_or(&[]), pstr(&view.list_note)),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The Trade document from its payload alone (M6):
/// NPC pane + You pane (rows / rows_b), marks + prices,
/// Classic balance/credit in the detail, confirm query
/// as notes + Accept/Decline buttons.
fn trade_view_html(view: &MenuViewT) -> String {
    let flags = view.flags.as_deref().unwrap_or(&[]);
    let focus_npc = flags.iter().any(|f| f == "focus:npc");
    let pane = |title: &str, rows: &[proto::MenuRowT], focused: bool, note: &str| {
        let focus = if focused { " m6-pane-focused" } else { "" };
        format!(
            r#"<section class="rem-panel m6-trade-pane{focus}"><div class="m1-heading">{}</div>{}</section>"#,
            esc(title),
            m6_rows_html(rows, note)
        )
    };
    let npc_rows = view.rows.as_deref().unwrap_or(&[]);
    let you_rows = view.rows_b.as_deref().unwrap_or(&[]);
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m6-trade">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
<div class="m6-trade-panes">{}{}</div>
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        pane(
            pstr(&view.source_a),
            npc_rows,
            focus_npc,
            if npc_rows.is_empty() { "Nothing for sale." } else { "" }
        ),
        pane(
            pstr(&view.source_b),
            you_rows,
            !focus_npc,
            if you_rows.is_empty() { "Nothing carried." } else { "" }
        ),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// M5 MenuGrid cell composite (engine sprite layer):
/// resolve tile_id (then fallback_id) through the
/// atlas layers (bg + fg multitile/rotation variant,
/// looks_like baked into the pack tables), composite
/// overlays over it in order, 32x32 tile cell. None =
/// no tileset / no sprite: glyph fallback renders.
pub fn menu_grid_cell_image(
    atlas: &billboard::atlas::SpriteAtlas,
    cell: &proto::MenuGridCellT,
) -> Option<image::RgbaImage> {
    // Base may be unresolved (unexplored) while an
    // overlay sprite (danger/destination/cursor) still
    // draws over the glyph cell.
    let mut layers = atlas
        .resolve_cell_layers(
            pstr(&cell.tile_id),
            cell.fallback_id.as_deref(),
            cell.neighbors,
        )
        .unwrap_or_default();
    for overlay in cell.overlays.as_deref().unwrap_or(&[]) {
        if overlay.starts_with("glyph:") {
            continue;
        }
        if let Some(names) = atlas.resolve_cell_layers(overlay, None, -1) {
            layers.extend(names);
        }
    }
    if layers.is_empty() {
        return None;
    }
    Some(billboard::composite::compose_tile_cell(atlas, &layers))
}

fn png_data_uri(img: &image::RgbaImage) -> Option<String> {
    let mut png: Vec<u8> = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png);
    image::ImageEncoder::write_image(
        encoder,
        img.as_raw(),
        img.width(),
        img.height(),
        image::ExtendedColorType::Rgba8,
    )
    .ok()?;
    Some(format!("data:image/png;base64,{}", base64_encode(&png)))
}

/// M5 MenuGrid document fragment: rows of cells, each
/// a composited UltiCa sprite image when an atlas is
/// seated and the id resolves, else the Classic glyph
/// (no-tileset / no-sprite fallback only). Zone/danger
/// tints ride the cell class; glyph-badge overlays
/// (note/zone markers) render as text over the sprite.
/// Identical cells share one data URI.
fn menu_grid_html(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
    cell_px: u32,
) -> String {
    let Some(grid) = view.grid.as_deref() else {
        return String::new();
    };
    let width = grid.width.max(0) as usize;
    let cells = grid.cells.as_deref().unwrap_or(&[]);
    let mut cache: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    let mut out = String::new();
    if !pstr(&grid.title).is_empty() {
        out.push_str(&format!(
            r#"<div class="m1-heading">{}</div>"#,
            esc(pstr(&grid.title))
        ));
    }
    out.push_str(r#"<div class="m5-grid">"#);
    for (i, cell) in cells.iter().enumerate() {
        if width > 0 && i % width == 0 {
            if i > 0 {
                out.push_str("</div>");
            }
            out.push_str(r#"<div class="m5-grid-row">"#);
        }
        let class = pstr(&cell.class);
        let sel = if cell.selected { " selected" } else { "" };
        let key = format!(
            "{}|{}|{}|{}",
            pstr(&cell.tile_id),
            pstr(&cell.fallback_id),
            cell.neighbors,
            cell.overlays.as_deref().unwrap_or(&[]).join(",")
        );
        let uri = cache.entry(key).or_insert_with(|| {
            atlas.and_then(|atlas| {
                menu_grid_cell_image(atlas, cell)
                    .and_then(|img| png_data_uri(&img))
            })
        });
        let badge: String = cell
            .overlays
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter_map(|o| o.strip_prefix("glyph:"))
            .map(|g| {
                format!(
                    r#"<span class="m5-badge">{}</span>"#,
                    esc(g)
                )
            })
            .collect();
        let inner = match uri {
            Some(uri) => format!(
                r#"<img class="m5-cell-img" src="{uri}" style="width:{cell_px}px;height:{cell_px}px">{badge}"#
            ),
            None => format!(
                r#"<span class="m5-glyph">{}</span>{badge}"#,
                esc(pstr(&cell.glyph))
            ),
        };
        out.push_str(&format!(
            r#"<div class="m5-cell {}{sel}" id="{}" title="{}" style="width:{cell_px}px;height:{cell_px}px">{inner}</div>"#,
            escape_html(class),
            escape_html(pstr(&cell.id)),
            escape_html(pstr(&cell.tile_id)),
        ));
    }
    if !cells.is_empty() {
        out.push_str("</div>");
    }
    out.push_str("</div>");
    if !pstr(&grid.note).is_empty() {
        out.push_str(&format!(
            r#"<div class="rem-line rem-dim">{}</div>"#,
            esc(pstr(&grid.note))
        ));
    }
    out
}

/// Legend sprite swatches (M5): panel LEGEND lines are
/// (sprite id, name); the swatch composites that id
/// over a field bg when an atlas is seated (cursor /
/// danger / highlight read over terrain), else a
/// glyph box. OVERLAYS panel lines are clickable
/// toggles (ids dispatch in the sim).
fn overmap_panels_html(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
    want_legend: bool,
) -> String {
    let mut out = String::new();
    for panel in view.panels.as_deref().unwrap_or(&[]) {
        let title = pstr(&panel.title);
        if (title == "LEGEND") != want_legend {
            continue;
        }
        // Overlays tab lists the toggles as rows; the
        // panel would duplicate their element ids.
        if title == "OVERLAYS"
            && view
                .flags
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|f| f == "tab:overlays")
        {
            continue;
        }
        out.push_str(&format!(
            r#"<div class="m1-heading">[-] {}</div>"#,
            esc(title)
        ));
        out.push_str(if title == "LEGEND" {
            r#"<div class="m5-legend">"#
        } else {
            r#"<div class="m5-toggles">"#
        });
        for line in panel.lines.as_deref().unwrap_or(&[]) {
            if title == "LEGEND" {
                let sprite_id = pstr(&line.label);
                let uri = atlas.and_then(|atlas| {
                    let mut layers: Vec<String> = Vec::new();
                    if sprite_id != "field" {
                        if let Some(bg) =
                            atlas.resolve_cell_layers("field", None, -1)
                        {
                            layers.extend(bg);
                        }
                    }
                    layers.extend(
                        atlas.resolve_cell_layers(sprite_id, None, -1)?,
                    );
                    png_data_uri(&billboard::composite::compose_tile_cell(
                        atlas, &layers,
                    ))
                });
                let swatch = match uri {
                    Some(uri) => format!(
                        r#"<img class="m5-swatch" src="{uri}">"#
                    ),
                    None => r#"<span class="m5-swatch m5-swatch-glyph">#</span>"#
                        .to_string(),
                };
                out.push_str(&format!(
                    r#"<div class="m5-legend-row" id="{}">{swatch}<span>{}</span></div>"#,
                    escape_html(pstr(&line.id)),
                    esc(pstr(&line.value))
                ));
            } else {
                out.push_str(&format!(
                    r#"<div class="rem-row m5-toggle" id="{}"><span class="grow">{}</span><span class="m1-col">{}</span></div>"#,
                    escape_html(pstr(&line.id)),
                    esc(pstr(&line.label)),
                    esc(pstr(&line.value))
                ));
            }
        }
        out.push_str("</div>");
    }
    out
}

/// The Overmap document from its payload alone (M5,
/// mockup 01): tabs + MenuGrid map left (UltiCa sprites
/// when an atlas is seated, glyph fallback otherwise),
/// cursor-tile detail + buttons + legend/overlay
/// panels right; Notes/Danger/Overlays tabs list rows
/// under the grid. Modal text entry shows the
/// edit_prompt + live buffer.
fn overmap_view_html(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    let zoom = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find_map(|f| f.strip_prefix("zoom:"))
        .and_then(|z| z.parse::<usize>().ok())
        .unwrap_or(0);
    let cell_px = match zoom {
        0 => 32,
        1 => 44,
        _ => 64,
    };
    let edit = match (&view.edit_prompt, &view.edit_text) {
        (Some(prompt), Some(text)) => format!(
            r#"<div class="rem-search">{} {}▌</div>"#,
            esc(prompt),
            esc(text)
        ),
        _ => String::new(),
    };
    let search = if pstr(&view.search_text).is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="rem-search">Search: {}</div>"#,
            esc(pstr(&view.search_text))
        )
    };
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m5-map-panel">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}{}{}{}
<div class="rem-footer">{}</div>
</section><div class="m5-side">
{}<section class="rem-panel m5-panels">{}</section>
</div></main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_tabs_html(view),
        edit,
        search,
        menu_grid_html(view, atlas, cell_px),
        m3_rows_html(view),
        overmap_panels_html(view, atlas, true),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m5-detail-inner"),
        overmap_panels_html(view, atlas, false),
    ))
}

/// The Zones document from its payload alone (M4,
/// mockup 10; M5 footprint MenuGrid): Zones/Zone types
/// tabs, zone list + footprint sprite grid under it
/// (terrain sprites under the zone tint, glyph
/// fallback), detail with edit/rename/enable/delete/
/// new buttons. Modal modes publish on the same
/// document (type picker gets the search header).
fn zones_view_html(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    let type_pick = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "mode:type-pick");
    let header = if type_pick {
        m1_header_html(view, "zone-search", "zone types...")
    } else {
        m3_tabs_html(view)
    };
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        header,
        m3_rows_html(view),
        menu_grid_html(view, atlas, 20),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m4-zones-detail")
    ))
}

/// The Modern Inventory document from its payload alone
/// (slice 8): search + match count, category tabs, grouped
/// rows with weight/volume columns, the pinned worn pane,
/// the capacity header line, and the cursor item's detail
/// pane with its applicable verbs. Byte-identical to the
/// pre-slice-8 in-process `inventory_html` for the same
/// state (that builder now delegates through the payload).
fn inventory_view_html(view: &MenuViewT) -> String {
    let matches = view.match_count;
    let match_word = if matches == 1 { "match" } else { "matches" };
    let search = pstr(&view.search_text);
    let search_inner = if search.is_empty() {
        r#"<span class="placeholder">type to filter</span>"#.to_string()
    } else {
        escape_html(search)
    };
    let tabs: Vec<String> = view
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|tab| {
            let sel = if tab.selected { " selected" } else { "" };
            format!(
                r#"<div class="tab{sel}" id="{}">{}</div>"#,
                escape_html(pstr(&tab.id)),
                escape_html(pstr(&tab.label))
            )
        })
        .collect();
    let mut rows_html = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        match row.kind {
            MenuRowKind::Heading => {
                // Collapsible section heading (Joey,
                // 2026-12-08): clickable [-] when expanded,
                // [+] when collapsed; a collapsed heading
                // carries its stack count.
                let glyph = if row.collapsed { "[+]" } else { "[-]" };
                let count_txt = if row.collapsed {
                    format!(" ({})", row.count)
                } else {
                    String::new()
                };
                let toggle_id = pstr(&row.id).replacen("inv-heading-", "inv-toggle-", 1);
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="{}"><span class="section-toggle" id="{}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(&toggle_id),
                    escape_html(pstr(&row.label))
                ));
            }
            _ => {
                let sel = if row.selected { " selected" } else { "" };
                // No invlet letters in Modern (Joey,
                // 2026-12-08): mouse-navigated, items are
                // selected by clicking them.
                let count = if row.count > 1 {
                    format!(" x{}", row.count)
                } else {
                    String::new()
                };
                let columns = row.columns.as_deref().unwrap_or(&[]);
                let star = if row.favorite { "★ " } else { "" };
                rows_html.push_str(&format!(
                    r#"<div class="item-row{sel}" id="{}"><span class="item-name">{star}{}{count}</span>{}<span class="item-weight">{}</span><span class="item-volume">{}</span></div>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label)),
                    durability_html(row),
                    escape_html(columns.first().map(String::as_str).unwrap_or("")),
                    escape_html(columns.get(1).map(String::as_str).unwrap_or("")),
                ));
            }
        }
    }
    if matches == 0 {
        rows_html.push_str(r#"<div class="worn-empty">(no matches)</div>"#);
    }
    let worn_panel = view.panels.as_deref().and_then(|p| p.first());
    let worn_title = worn_panel.map(|p| pstr(&p.title)).unwrap_or("");
    let worn_lines = worn_panel.and_then(|p| p.lines.as_deref()).unwrap_or(&[]);
    let worn_html = if worn_lines.len() == 1 && pstr(&worn_lines[0].label) == "(none worn)" {
        r#"<div class="worn-empty">(none worn)</div>"#.to_string()
    } else {
        worn_lines
            .iter()
            .map(|line| {
                format!(
                    r#"<div class="worn-row">++ {}</div>"#,
                    escape_html(pstr(&line.label))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let capacity = rich_text(pstr(&view.header_line));
    let detail_html = inventory_detail_html(view.detail.as_deref());
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{INVENTORY_CSS}</style></head>
<body><main id="inventory">
  <section id="inv-list-panel" class="panel">
    <div class="search-row"><span class="search-label">Search</span><div id="inv-search">{search_inner}<span id="inv-match-count">{matches} {match_word}</span></div></div>
    {}
    <nav id="inv-tabs">{}</nav>
    <div id="inv-rows">{rows_html}</div>
    <section id="inv-worn"><h3>{}</h3>{worn_html}</section>
    <div id="inv-capacity">{capacity}</div>
    <footer>{}</footer>
  </section>
  <aside id="inv-detail" class="panel">{detail_html}</aside>
</main></body></html>"#,
        source_picker_html(view),
        tabs.join("\n"),
        escape_html(worn_title),
        rich_text(pstr(&view.footer)),
    )
}

/// The inventory detail pane from the payload detail: the
/// cursor item, its real description, its stats, and
/// exactly its applicable verbs (the first is `primary`;
/// Examine is inert — the pane IS the examination). No
/// buttons = no item selected.
fn inventory_detail_html(detail: Option<&MenuDetailT>) -> String {
    let Some(detail) = detail else {
        return "<h1>(no item selected)</h1>".to_string();
    };
    let buttons = detail.buttons.as_deref().unwrap_or(&[]);
    if buttons.is_empty() {
        return format!("<h1>{}</h1>", escape_html(pstr(&detail.title)));
    }
    // Stat lines: the in-process template put a newline
    // between the Weight and Volume lines only.
    let mut stats = String::new();
    for (i, line) in detail.stats.as_deref().unwrap_or(&[]).iter().enumerate() {
        if i == 1 {
            stats.push('\n');
        }
        stats.push_str(&stat_line(line));
    }
    let mut verbs = String::new();
    for button in buttons {
        let primary = if button.selected { " primary" } else { "" };
        let disabled = if button.enabled { "" } else { " disabled" };
        verbs.push_str(&format!(
            r#"<div class="verb-button{primary}{disabled}" id="{}">{}</div>"#,
            escape_html(pstr(&button.id)),
            escape_html(pstr(&button.label))
        ));
    }
    let notes: Vec<String> = detail
        .notes
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|n| format!(r#"<p class="verb-note">{}</p>"#, escape_html(n)))
        .collect();
    format!(
        r#"<h1>{}</h1>
<p id="inv-description">{}</p>
<div class="detail-stats">{stats}</div>
{}
<div id="inv-verbs">{verbs}</div>
{}"#,
        escape_html(pstr(&detail.title)),
        escape_html(pstr(&detail.description)),
        detail_groups_html(detail),
        notes.join("\n"),
    )
}

/// The Modern vehicle-interact document from its payload
/// alone (vehicle editing slice 5; Joey-approved mockups
/// 2026-12-15): overview strip, clickable mount diagram
/// front-up with real UltiCa sprites (HP-coloured border
/// + %, broken crack overlay, footprint-only with the
/// cursor padding cell appearing when stepped into),
/// centre parts/install/confirm/contents/shape/text pane
/// with collapsible [-]/[+] sections and durability bars,
/// right detail + applicable-only actions (rename/label
/// combined row, crew footnote). The sim publishes data,
/// the engine draws; clicks resolve through payload ids /
/// action_keys to the same sim dispatch as the keys.
fn vehicle_view_html(view: &MenuViewT) -> String {
    let flags = view.flags.as_deref().unwrap_or(&[]);
    let flag_val = |prefix: &str| -> Option<&str> {
        flags.iter().find_map(|f| f.strip_prefix(prefix))
    };
    let mode = flag_val("veh-mode:").unwrap_or("browse");
    let collapsed = |key: &str| {
        flags
            .iter()
            .any(|f| f.strip_prefix("veh-collapsed:") == Some(key))
    };
    let hp_class = |pct: i32| {
        if pct >= 90 {
            "hp-good"
        } else if pct >= 50 {
            "hp-mid"
        } else {
            "hp-low"
        }
    };
    // Diagram: panels[0] lines, footprint from flags.
    // Front is +mount-x and draws UP (Q2): rows run from
    // max mount-x (front) to min (rear), columns mount-y.
    let footprint: Vec<i32> = flag_val("veh-footprint:")
        .unwrap_or("0,0,0,0")
        .split(',')
        .filter_map(|n| n.parse().ok())
        .collect();
    let (fp_min, fp_max) = if footprint.len() == 4 {
        ([footprint[0], footprint[1]], [footprint[2], footprint[3]])
    } else {
        ([0, 0], [0, 0])
    };
    let cursor_xy: Vec<i32> = flag_val("veh-cursor:")
        .unwrap_or("0,0")
        .split(',')
        .filter_map(|n| n.parse().ok())
        .collect();
    let (cursor_x, cursor_y) = if cursor_xy.len() == 2 {
        (cursor_xy[0], cursor_xy[1])
    } else {
        (0, 0)
    };
    let diagram_lines = view
        .panels
        .as_deref()
        .and_then(|p| p.first())
        .and_then(|p| p.lines.as_deref())
        .unwrap_or(&[]);
    let cell_html = |x: i32, y: i32| -> String {
        let id = format!("veh-cell-{x}-{y}");
        let line = diagram_lines.iter().find(|l| pstr(&l.id) == id);
        let Some(line) = line else {
            return format!(r#"<div class="veh-cell empty" id="{id}"></div>"#);
        };
        // label = "<sprite_id>|<part_id>",
        // value = "<hp_pct>|<broken>|<glyph>|<count>|<name>".
        let (sprite_id, part_id) = pstr(&line.label)
            .split_once('|')
            .unwrap_or((pstr(&line.label), ""));
        let fields: Vec<&str> = pstr(&line.value).split('|').collect();
        let pct: i32 = fields.first().and_then(|n| n.parse().ok()).unwrap_or(-1);
        let broken = fields.get(1) == Some(&"1");
        let glyph = fields.get(2).copied().unwrap_or("+");
        let name = fields.get(4).copied().unwrap_or("");
        let cursor = if line.selected { " cursor" } else { "" };
        if pct < 0 {
            return format!(
                r#"<div class="veh-cell empty{cursor}" id="{id}"><div class="veh-glyph">+</div><div class="veh-cell-hp">empty</div></div>"#
            );
        }
        let art = match veh_sprite_data_uri(sprite_id, part_id, broken) {
            Some(uri) => format!(
                r#"<img src="{uri}" alt="{}">"#,
                escape_html(name)
            ),
            None => format!(
                r#"<div class="veh-glyph">{}</div>"#,
                escape_html(glyph)
            ),
        };
        let hp_text = if broken {
            "broken".to_string()
        } else {
            format!("{pct}%")
        };
        format!(
            r#"<div class="veh-cell {}{cursor}" id="{id}">{art}<div class="veh-cell-hp">{hp_text}</div></div>"#,
            hp_class(pct)
        )
    };
    // Row range covers the footprint plus the cursor
    // padding cell when stepped into (Q4).
    let row_max = fp_max[0].max(cursor_x);
    let row_min = fp_min[0].min(cursor_x);
    let col_min = fp_min[1].min(cursor_y);
    let col_max = fp_max[1].max(cursor_y);
    let mut diagram = String::new();
    for x in (row_min..=row_max).rev() {
        diagram.push_str(r#"<div class="veh-diagram-row">"#);
        for y in col_min..=col_max {
            if x >= fp_min[0] && x <= fp_max[0] && y >= fp_min[1] && y <= fp_max[1]
                || (x == cursor_x && y == cursor_y)
            {
                diagram.push_str(&cell_html(x, y));
            } else {
                diagram.push_str(r#"<div class="veh-cell empty"></div>"#);
            }
        }
        diagram.push_str("</div>");
    }
    // Centre pane rows.
    let mut centre = String::new();
    if mode == "install" {
        let matches = view.match_count.max(0);
        let match_word = if matches == 1 { "match" } else { "matches" };
        let search = pstr(&view.search_text);
        let search_inner = if search.is_empty() {
            r#"<span class="placeholder">Search installable (carried items)...</span>"#.to_string()
        } else {
            escape_html(search)
        };
        centre.push_str(&format!(
            r#"<div class="search-row"><span class="search-label">Search</span><div id="veh-search">{search_inner}<span id="veh-match-count">{matches} {match_word}</span></div></div>"#
        ));
    }
    for row in view.rows.as_deref().unwrap_or(&[]) {
        match row.kind {
            MenuRowKind::Heading => {
                let glyph = if row.collapsed { "[+]" } else { "[-]" };
                let count_txt = if row.collapsed {
                    format!(" ({})", row.count)
                } else {
                    String::new()
                };
                let toggle_id =
                    pstr(&row.id).replacen("veh-heading-", "veh-toggle-", 1);
                centre.push_str(&format!(
                    r#"<h3 class="veh-heading" id="{}"><span class="section-toggle" id="{}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(&toggle_id),
                    escape_html(pstr(&row.label))
                ));
            }
            MenuRowKind::Text => {
                let sel = if row.selected { " selected" } else { "" };
                centre.push_str(&format!(
                    r#"<div class="veh-text-row{sel}" id="{}">{}</div>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label))
                ));
            }
            _ => {
                let sel = if row.selected { " selected" } else { "" };
                let disabled = if row.enabled { "" } else { " disabled" };
                let columns = row.columns.as_deref().unwrap_or(&[]);
                // Browse part rows carry [pct, "hp / dur"]:
                // the durability bar + % every row shows
                // (mockup). Other modes show plain columns.
                let right = if mode == "browse" && columns.len() >= 2 {
                    let pct: i32 =
                        columns[0].parse().unwrap_or(100).clamp(0, 100);
                    format!(
                        r#"<div class="veh-bar"><div class="veh-bar-fill {}" style="width:{}%"></div></div><span class="veh-row-hp">{}%<br>{}</span>"#,
                        hp_class(pct),
                        pct,
                        pct,
                        escape_html(&columns[1])
                    )
                } else if columns.is_empty() {
                    String::new()
                } else {
                    format!(
                        r#"<span class="veh-row-cols">{}</span>"#,
                        escape_html(&columns.join(" · "))
                    )
                };
                centre.push_str(&format!(
                    r#"<div class="veh-row{sel}{disabled}" id="{}"><div class="veh-row-main"><div class="veh-row-name">{}</div><div class="veh-row-detail">{}</div></div>{right}</div>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label)),
                    escape_html(pstr(&row.detail))
                ));
            }
        }
    }
    // Mount summary under the centre list (browse mockup),
    // collapsible like every Modern section.
    if mode == "browse" {
        let summary = view.panels.as_deref().and_then(|p| p.get(1));
        if let Some(summary) = summary {
            let is_collapsed = collapsed("summary");
            let glyph = if is_collapsed { "[+]" } else { "[-]" };
            centre.push_str(&format!(
                r#"<section id="veh-summary"><h3 class="veh-heading" id="veh-heading-summary"><span class="section-toggle" id="veh-toggle-summary">{glyph}</span> {}</h3>"#,
                escape_html(pstr(&summary.title))
            ));
            if !is_collapsed {
                for line in summary.lines.as_deref().unwrap_or(&[]) {
                    centre.push_str(&format!(
                        r#"<div class="veh-summary-line">{}: <span class="stat-value">{}</span></div>"#,
                        escape_html(pstr(&line.label)),
                        escape_html(pstr(&line.value))
                    ));
                }
            }
            centre.push_str("</section>");
        }
    }
    // Detail pane.
    let detail_html = vehicle_detail_html(view.detail.as_deref());
    let centre_title = match mode {
        "install" => "INSTALL AT CURSOR MOUNT",
        "confirm" => "CONFIRM",
        "contents-list" | "contents-amount" => "CONTENTS",
        "shape" => "SHAPE",
        "text" => "TEXT ENTRY",
        _ => "PARTS AT CURSOR",
    };
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{VEHICLE_CSS}</style></head>
<body><main id="vehicle">
  <div id="veh-overview">{}</div>
  <div id="veh-panes">
    <section id="veh-diagram-panel" class="panel">
      <h2 class="veh-pane-title">MOUNT DIAGRAM</h2>
      <div class="veh-front">^ FRONT</div>
      <div id="veh-diagram">{diagram}</div>
      <div class="veh-rear">REAR</div>
      <div class="veh-diagram-note">Click a mount. Border = worst part HP at mount. Empty mounts are install targets.</div>
    </section>
    <section id="veh-centre-panel" class="panel">
      <h2 class="veh-pane-title">{centre_title}</h2>
      {centre}
      <footer class="veh-footer">{}</footer>
    </section>
    <aside id="veh-detail-panel" class="panel">{detail_html}</aside>
  </div>
</main></body></html>"#,
        escape_html(pstr(&view.header_line)),
        escape_html(pstr(&view.footer)),
    )
}

/// The vehicle detail pane from the payload detail:
/// description, PROPERTIES stats, requirement groups,
/// verdict, applicable-only action buttons (rename/label
/// render as one combined row, Q3), and notes (crew
/// footnote). Buttons carry their CDDA keys in the
/// payload; the document only draws them.
fn vehicle_detail_html(detail: Option<&MenuDetailT>) -> String {
    let Some(detail) = detail else {
        return "<h1>(no part selected)</h1>".to_string();
    };
    let mut html = format!(
        "<h1>{}</h1>",
        escape_html(pstr(&detail.title))
    );
    if !pstr(&detail.description).is_empty() {
        html.push_str(&format!(
            r#"<p id="veh-description">{}</p>"#,
            escape_html(pstr(&detail.description))
        ));
    }
    if detail.has_verdict {
        let class = if detail.verdict_ok { "ok" } else { "missing" };
        html.push_str(&format!(
            r#"<div class="veh-verdict {class}">{}</div>"#,
            escape_html(pstr(&detail.verdict))
        ));
    }
    let stats: String = detail
        .stats
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(stat_line)
        .collect();
    if !stats.is_empty() {
        html.push_str(&format!(
            r#"<div class="veh-group-title">PROPERTIES</div><div class="detail-stats">{stats}</div>"#
        ));
    }
    for group in detail.groups.as_deref().unwrap_or(&[]) {
        html.push_str(&format!(
            r#"<div class="veh-group-title">{}</div>"#,
            escape_html(pstr(&group.title))
        ));
        for line in group.lines.as_deref().unwrap_or(&[]) {
            let class = if line.has_ok && !line.ok {
                "veh-req-line missing"
            } else {
                "veh-req-line"
            };
            let text = if pstr(&line.label).is_empty() {
                pstr(&line.value).to_string()
            } else {
                format!("{}: {}", pstr(&line.label), pstr(&line.value))
            };
            html.push_str(&format!(
                r#"<div class="{class}">{}</div>"#,
                escape_html(&text)
            ));
        }
    }
    let buttons = detail.buttons.as_deref().unwrap_or(&[]);
    if !buttons.is_empty() {
        html.push_str(r#"<div class="veh-group-title">ACTIONS (applicable only)</div><div id="veh-actions">"#);
        let mut i = 0;
        while i < buttons.len() {
            let button = &buttons[i];
            // Rename + Label: one combined row (Q3), each
            // half its own click target with its own key.
            if pstr(&button.id) == "veh-verb-rename"
                && buttons
                    .get(i + 1)
                    .is_some_and(|b| pstr(&b.id) == "veh-verb-label")
            {
                html.push_str(r#"<div class="veh-action-combined">"#);
                html.push_str(&veh_action_html(button));
                html.push_str(&veh_action_html(&buttons[i + 1]));
                html.push_str("</div>");
                i += 2;
                continue;
            }
            html.push_str(&veh_action_html(button));
            i += 1;
        }
        html.push_str("</div>");
    }
    for note in detail.notes.as_deref().unwrap_or(&[]) {
        html.push_str(&format!(
            r#"<p class="veh-note">{}</p>"#,
            escape_html(note)
        ));
    }
    html
}

fn veh_action_html(button: &MenuRowT) -> String {
    let disabled = if button.enabled { "" } else { " disabled" };
    let detail = if pstr(&button.detail).is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="veh-action-detail">{}</div>"#,
            escape_html(pstr(&button.detail))
        )
    };
    format!(
        r#"<div class="veh-action{disabled}" id="{}"><div class="veh-action-name">{}</div>{detail}</div>"#,
        escape_html(pstr(&button.id)),
        escape_html(pstr(&button.label))
    )
}

/// Resolve a diagram cell's sprite to a PNG data URI from
/// the generated UltiCa pack (`assets/ultica_run1`, the
/// same pack the voxelizer materials come from), trying
/// the variant sprite first, then the composer's own
/// candidate order (`voxelizer::resolve_part_sprite`:
/// `vp_<part>`, wheel/turret shapes, fallback map, bare
/// name last). Broken cells composite the tileset's crack
/// overlay. `None` (pack absent / no sprite) = the
/// document draws the Classic glyph instead — declared
/// fallback, never invented art. Pack dir:
/// `$CDDA_VOXEL_ULTICA_DIR`, else `assets/ultica_run1`
/// beside the workspace root / cwd ancestors.
fn veh_sprite_data_uri(
    sprite_id: &str,
    part_id: &str,
    broken: bool,
) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> =
        OnceLock::new();
    let key = format!("{sprite_id}|{part_id}|{broken}");
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&key) {
            return hit.clone();
        }
    }
    let resolved = veh_sprite_data_uri_uncached(sprite_id, part_id, broken);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, resolved.clone());
    }
    resolved
}

fn veh_sprite_data_uri_uncached(
    sprite_id: &str,
    part_id: &str,
    broken: bool,
) -> Option<String> {
    // Lookup order: decomposed tileset PNGs by file stem
    // (fork-src UltimateCataclysm: vp_wheel.png etc.),
    // then the generated pack's sprites.json sheet crop
    // when sheets are present.
    let lookup = |name: &str| -> Option<image::RgbaImage> {
        if let Some(path) = veh_tileset_sprite_file(name) {
            if let Ok(img) = image::open(&path) {
                return Some(img.to_rgba8());
            }
        }
        let pack = veh_ultica_pack_dir()?;
        let sprites = veh_pack_sprites(&pack)?;
        let entry = sprites.get(name)?;
        let sheet = veh_pack_sheet(&pack, &entry.4)?;
        let (x, y, w, h) = (entry.0, entry.1, entry.2, entry.3);
        if x + w > sheet.width() || y + h > sheet.height() || w == 0 || h == 0 {
            return None;
        }
        Some(image::imageops::crop_imm(&*sheet, x, y, w, h).to_image())
    };
    let mut img = lookup(sprite_id).or_else(|| {
        voxelizer::vehicle::resolve_part_sprite(part_id, &lookup)
            .map(|(_, img)| img)
    })?;
    if broken {
        if let Some(crack) = lookup("crack_metal_center") {
            let crack = image::imageops::resize(
                &crack,
                img.width(),
                img.height(),
                image::imageops::FilterType::Nearest,
            );
            image::imageops::overlay(&mut img, &crack, 0, 0);
        }
    }
    let mut png: Vec<u8> = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut png),
        image::ImageFormat::Png,
    )
    .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        veh_base64(&png)
    ))
}

/// Decomposed tileset sprite file by stem, indexed once
/// per process. Tileset dir: `$CDDA_VOXEL_TILESET_DIR`,
/// else `fork-src/tilesets/gfx/UltimateCataclysm` under
/// a workspace ancestor (exe/cwd/manifest). The live
/// bundle ships the tileset beside the game data; when
/// absent the diagram falls back to glyphs (declared).
fn veh_tileset_sprite_file(name: &str) -> Option<std::path::PathBuf> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static INDEX: OnceLock<Mutex<Option<HashMap<String, std::path::PathBuf>>>> =
        OnceLock::new();
    let cell = INDEX.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().ok()?;
    if guard.is_none() {
        let mut index = HashMap::new();
        if let Some(root) = veh_tileset_dir() {
            let mut stack = vec![root];
            while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.extension().is_some_and(|e| e == "png") {
                        if let Some(stem) =
                            path.file_stem().and_then(|s| s.to_str())
                        {
                            index
                                .entry(stem.to_string())
                                .or_insert(path);
                        }
                    }
                }
            }
        }
        *guard = Some(index);
    }
    guard.as_ref()?.get(name).cloned()
}

fn veh_tileset_dir() -> Option<std::path::PathBuf> {
    if let Ok(dir) = std::env::var("CDDA_VOXEL_TILESET_DIR") {
        let path = std::path::PathBuf::from(dir);
        if path.is_dir() {
            return Some(path);
        }
    }
    let mut starts: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    starts.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    for start in starts {
        let mut dir = Some(start.as_path());
        while let Some(d) = dir {
            let candidate =
                d.join("fork-src/tilesets/gfx/UltimateCataclysm");
            if candidate.is_dir() {
                return Some(candidate);
            }
            dir = d.parent();
        }
    }
    None
}

fn veh_ultica_pack_dir() -> Option<std::path::PathBuf> {
    if let Ok(dir) = std::env::var("CDDA_VOXEL_ULTICA_DIR") {
        let path = std::path::PathBuf::from(dir);
        if path.join("sprites.json").exists() {
            return Some(path);
        }
    }
    let mut starts: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    starts.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    for start in starts {
        let mut dir = Some(start.as_path());
        while let Some(d) = dir {
            let candidate = d.join("assets/ultica_run1");
            if candidate.join("sprites.json").exists() {
                return Some(candidate);
            }
            dir = d.parent();
        }
    }
    None
}

/// sprites.json index: name -> (x, y, w, h, sheet).
#[allow(clippy::type_complexity)]
fn veh_pack_sprites(
    pack: &std::path::Path,
) -> Option<
    std::sync::Arc<
        std::collections::HashMap<String, (u32, u32, u32, u32, String)>,
    >,
> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static INDEX: OnceLock<
        Mutex<
            Option<(
                std::path::PathBuf,
                std::sync::Arc<HashMap<String, (u32, u32, u32, u32, String)>>,
            )>,
        >,
    > = OnceLock::new();
    let cell = INDEX.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().ok()?;
    if let Some((dir, index)) = guard.as_ref() {
        if dir == pack {
            return Some(index.clone());
        }
    }
    let text = std::fs::read_to_string(pack.join("sprites.json")).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut index = HashMap::new();
    for entry in parsed.as_array()? {
        let name = entry.get("name")?.as_str()?.to_string();
        let num = |k: &str| entry.get(k).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let sheet = entry
            .get("sheet")
            .and_then(|v| v.as_str())
            .unwrap_or("normal.png")
            .to_string();
        index.insert(
            name,
            (num("x"), num("y"), num("width"), num("height"), sheet),
        );
    }
    let index = std::sync::Arc::new(index);
    *guard = Some((pack.to_path_buf(), index.clone()));
    Some(index)
}

fn veh_pack_sheet(
    pack: &std::path::Path,
    sheet: &str,
) -> Option<std::sync::Arc<image::RgbaImage>> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static SHEETS: OnceLock<
        Mutex<HashMap<std::path::PathBuf, std::sync::Arc<image::RgbaImage>>>,
    > = OnceLock::new();
    let path = pack.join(sheet);
    let cell = SHEETS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cell.lock() {
        if let Some(hit) = guard.get(&path) {
            return Some(hit.clone());
        }
    }
    let img = std::sync::Arc::new(image::open(&path).ok()?.to_rgba8());
    if let Ok(mut guard) = cell.lock() {
        guard.insert(path, img.clone());
    }
    Some(img)
}

fn veh_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The Modern Crafting document from its payload alone
/// (slice 8): search + match count, category +
/// subcategory tabs, the can-craft checkbox, recipe rows
/// under collapsible headings with status dots and
/// favourite stars, the selected recipe's detail, the
/// Craft button and the requirements overlay — the last
/// two rendered from the payload's `requirements` verdict
/// through the same `craft_button_html` /
/// `requirements_overlay_html` the wire verdict always
/// fed. Byte-identical to the pre-slice-8 in-process
/// `crafting_html` for the same state.
fn crafting_view_html(view: &MenuViewT) -> String {
    let matches = view.match_count;
    let match_word = if matches == 1 { "match" } else { "matches" };
    let search = pstr(&view.search_text);
    let search_inner = if search.is_empty() {
        r#"<span class="placeholder">type to filter</span>"#.to_string()
    } else {
        escape_html(search)
    };
    let tabs: Vec<String> = view
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|tab| {
            let sel = if tab.selected { " selected" } else { "" };
            format!(
                r#"<div class="tab{sel}" id="{}">{}</div>"#,
                escape_html(pstr(&tab.id)),
                escape_html(pstr(&tab.label))
            )
        })
        .collect();
    let subs: Vec<String> = view
        .subtabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|sub| {
            let sel = if sub.selected { " selected" } else { "" };
            format!(
                r#"<div class="subtab{sel}" id="{}">{}</div>"#,
                escape_html(pstr(&sub.id)),
                escape_html(pstr(&sub.label))
            )
        })
        .collect();
    let can_craft_only = view
        .flags
        .as_deref()
        .is_some_and(|f| f.iter().any(|flag| flag == "can_craft_only"));
    let checkbox = if can_craft_only { "[x]" } else { "[ ]" };
    let mut rows_html = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        match row.kind {
            MenuRowKind::Heading => {
                let glyph = if row.collapsed { "[+]" } else { "[-]" };
                let count_txt = if row.collapsed {
                    format!(" ({})", row.count)
                } else {
                    String::new()
                };
                let toggle_id = pstr(&row.id).replacen("craft-heading-", "craft-toggle-", 1);
                rows_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="{}"><span class="section-toggle" id="{}">{glyph}</span> {}{count_txt}</h3>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(&toggle_id),
                    escape_html(pstr(&row.label))
                ));
            }
            MenuRowKind::Text => {
                // The empty-list message when a window note
                // also rides in `list_note` (payload rule).
                rows_html.push_str(&format!(
                    r#"<div class="craft-empty">{}</div>"#,
                    escape_html(pstr(&row.label))
                ));
            }
            _ => {
                let sel = if row.selected { " selected" } else { "" };
                let craftable = if row.craftable { " craftable" } else { "" };
                let star = if row.favorite { "★" } else { "☆" };
                rows_html.push_str(&format!(
                    r#"<div class="recipe-row{sel}{craftable}" id="{}"><span class="status-dot">●</span><span class="recipe-main"><span class="recipe-name">{}</span><span class="recipe-sub">{}</span></span><span class="fav-star" id="craft-fav-{}">{star}</span></div>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label)),
                    escape_html(pstr(&row.detail)),
                    row.ordinal,
                ));
            }
        }
    }
    // `list_note` is the window note or the empty-list
    // message (payload rule): the window note sits under
    // the rows in its own div, the empty message inside
    // the rows as `.craft-empty` — where the in-process
    // template put each.
    let list_note = pstr(&view.list_note);
    let window_note = if list_note.starts_with("Showing part of ") {
        format!(
            r#"<div id="craft-window-note">{}</div>"#,
            escape_html(list_note)
        )
    } else {
        if !list_note.is_empty() {
            rows_html.push_str(&format!(
                r#"<div class="craft-empty">{}</div>"#,
                escape_html(list_note)
            ));
        }
        String::new()
    };
    let detail_html = crafting_detail_html(view);
    let overlay = view
        .requirements
        .as_deref()
        .map(requirements_overlay_html)
        .unwrap_or_default();
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{CRAFTING_CSS}</style></head>
<body><main id="crafting">
  <section id="craft-list-panel" class="panel">
    <div class="search-row"><span class="search-label">Search</span><div id="craft-search">{search_inner}<span id="craft-match-count">{matches} {match_word}</span></div></div>
    <nav id="craft-tabs">{}</nav>
    <nav id="craft-subs">{}</nav>
    <div id="craft-filters"><div id="craft-can-craft">{checkbox} Can craft now only</div></div>
    <div id="craft-rows">{rows_html}</div>
    {window_note}
    <footer>{}</footer>
  </section>
  <aside id="craft-detail" class="panel">{detail_html}</aside>
</main>{overlay}</body></html>"#,
        tabs.join("\n"),
        subs.join("\n"),
        rich_text(pstr(&view.footer)),
    )
}

/// The crafting detail pane from the payload detail:
/// verdict, favourite, stats, SKILLS/COMPONENTS/TOOLS
/// have-vs-need groups, RESULT (description + result
/// stats), the Craft button from the requirements
/// verdict, and the notes. No verdict = no recipe
/// selected.
fn crafting_detail_html(view: &MenuViewT) -> String {
    let Some(detail) = view.detail.as_deref() else {
        return "<h1>(no recipe selected)</h1>".to_string();
    };
    if !detail.has_verdict {
        return format!("<h1>{}</h1>", escape_html(pstr(&detail.title)));
    }
    let verdict_class = if detail.verdict_ok { "ok" } else { "missing" };
    let buttons = detail.buttons.as_deref().unwrap_or(&[]);
    let favorite_label = buttons
        .iter()
        .find(|b| pstr(&b.id) == "craft-favorite")
        .map(|b| pstr(&b.label))
        .unwrap_or("");
    // Stat lines: the in-process template put newlines
    // before the dark/Nearby lines only.
    let mut stats = String::new();
    for line in detail.stats.as_deref().unwrap_or(&[]) {
        if matches!(pstr(&line.label), "Craftable in the dark?" | "Nearby") {
            stats.push('\n');
        }
        stats.push_str(&stat_line(line));
    }
    let groups = detail.groups.as_deref().unwrap_or(&[]);
    let req_rows = |title: &str| -> String {
        groups
            .iter()
            .find(|g| pstr(&g.title) == title)
            .and_then(|g| g.lines.as_deref())
            .unwrap_or(&[])
            .iter()
            .map(|line| {
                let class = if line.ok { "ok" } else { "missing" };
                let mark = if line.ok { "✓" } else { "✗" };
                // Requirement text rides in `value`
                // (menu_ok_line); label is empty.
                let text = if pstr(&line.value).is_empty() {
                    pstr(&line.label)
                } else {
                    pstr(&line.value)
                };
                format!(
                    r#"<div class="req-row {class}">{mark} {}</div>"#,
                    escape_html(text)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let result_stats: String = groups
        .iter()
        .find(|g| pstr(&g.title) == "RESULT")
        .and_then(|g| g.lines.as_deref())
        .unwrap_or(&[])
        .iter()
        .map(stat_line)
        .collect();
    // Button state from the verdict structure — the same
    // payload the wire carries standalone. Without a
    // verdict in the payload, fall back to the button
    // row's label + the detail verdict class.
    let button = match view.requirements.as_deref() {
        Some(req) => craft_button_html(req),
        None => {
            let class = if detail.verdict_ok {
                "craft-button"
            } else {
                "craft-button disabled"
            };
            let label = buttons
                .iter()
                .find(|b| pstr(&b.id) == "craft-button")
                .map(|b| pstr(&b.label))
                .unwrap_or("");
            format!(
                r#"<div id="craft-button" class="{class}">[ Enter ] Craft {}</div>"#,
                escape_html(label)
            )
        }
    };
    let notes: Vec<String> = detail
        .notes
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|note| format!(r#"<p class="craft-note">{}</p>"#, escape_html(note)))
        .collect();
    // M2 batch stepper + totals + related panel.
    let batch_group: String = groups
        .iter()
        .find(|g| pstr(&g.title) == "BATCH")
        .map(|g| {
            let lines: String = g
                .lines
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .map(stat_line)
                .collect();
            format!(
                r#"<h2>BATCH</h2><div class="detail-stats">{lines}</div><div class="craft-batch-stepper"><span class="qty-button" id="craft-batch-minus">[-]</span><span class="qty-button" id="craft-batch-plus">{}</span></div>"#,
                escape_html(
                    buttons
                        .iter()
                        .find(|b| pstr(&b.id) == "craft-batch-plus")
                        .map(|b| pstr(&b.label))
                        .unwrap_or("Batch x1 [+]")
                )
            )
        })
        .unwrap_or_default();
    let related_group: String = groups
        .iter()
        .find(|g| pstr(&g.title).contains("RELATED"))
        .map(|g| {
            // Section headers only; items are the jump
            // buttons below (no duplicate lines).
            let lines: String = g
                .lines
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|l| pstr(&l.value).is_empty())
                .map(stat_line)
                .collect();
            let jumps: String = buttons
                .iter()
                .filter(|b| pstr(&b.id).starts_with("craft-related-"))
                .map(|b| {
                    format!(
                        r#"<div class="verb-button" id="{}">{}</div>"#,
                        escape_html(pstr(&b.id)),
                        escape_html(pstr(&b.label))
                    )
                })
                .collect();
            format!(
                "<h2>{}</h2><div class=\"detail-stats\">{lines}</div>{jumps}",
                escape_html(pstr(&g.title))
            )
        })
        .unwrap_or_default();
    format!(
        r#"<h1>{}</h1>
<div id="craft-verdict" class="{verdict_class}">{}</div>
<div id="craft-favorite">{}</div>
<div class="detail-stats">{stats}</div>
{batch_group}
{related_group}
<h2>SKILLS</h2>
{}
<h2>COMPONENTS</h2>
{}
<h2>TOOLS</h2>
{}
<h2>RESULT</h2>
<p id="craft-description">{}</p>
<div class="detail-stats">{result_stats}</div>
{button}
{}"#,
        escape_html(pstr(&detail.title)),
        escape_html(pstr(&detail.verdict)),
        escape_html(favorite_label),
        req_rows("SKILLS"),
        req_rows("COMPONENTS"),
        req_rows("TOOLS"),
        escape_html(pstr(&detail.description)),
        notes.join("\n"),
    )
}

/// The Modern Character document from its payload alone
/// (slice 8): the seven tabs, the clickable body map on
/// Stats/Encumbrance (the `body_map` flag; panel lines
/// arrive in map layout order), the collapsible sections,
/// and the selected part's detail pane. Byte-identical to
/// the pre-slice-8 in-process `character_html`.

/// M2b Equipment document from its payload alone
/// (mockup 29): slot boxes around the centre paper-doll,
/// switch/equip candidates with deltas, selected
/// durability + properties + applicable-only actions.
/// `doll` is the engine-composited UltiCa composite as a
/// PNG data URI (from `doll_sprite_ids`); None (no
/// tileset) renders slot boxes only, per plan §3d.
fn equipment_view_html(view: &MenuViewT, doll: Option<&str>) -> String {
    let slots = view.equip_slots.as_deref().unwrap_or(&[]);
    let slot_html = |idx: usize| -> String {
        let Some(slot) = slots.get(idx) else {
            return String::new();
        };
        let sel = if slot.selected { " selected" } else { "" };
        let hp = if slot.hp_pct >= 0 {
            let pct = slot.hp_pct.clamp(0, 100);
            let class = if pct <= 25 {
                " critical"
            } else if pct <= 50 {
                " hurt"
            } else {
                ""
            };
            format!(
                r#"<span class="eq-hp-bar"><span class="eq-hp-fill{class}" style="width: {pct}%"></span></span><span class="eq-hp-pct">{pct}%</span>"#
            )
        } else {
            String::new()
        };
        let rows = slot.rows.as_deref().unwrap_or(&[]);
        let items = if rows.is_empty() {
            r#"<div class="eq-empty">(empty - click to equip)</div>"#.to_string()
        } else {
            rows.iter()
                .map(|row| {
                    let rsel = if row.selected { " selected" } else { "" };
                    format!(
                        r#"<div class="eq-item{rsel}" id="{}"><span class="eq-item-name">{}</span>{}</div>"#,
                        escape_html(pstr(&row.id)),
                        escape_html(pstr(&row.label)),
                        durability_html(row),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        format!(
            r#"<section class="eq-slot{sel}" id="eq-slot-{}">
<div class="eq-slot-head"><span class="eq-slot-name">{}</span>{hp}</div>
<div class="eq-slot-summary">{}</div>
{items}
</section>"#,
            escape_html(pstr(&slot.slot_id)),
            escape_html(pstr(&slot.label)),
            escape_html(pstr(&slot.summary)),
        )
    };
    // Mockup 29 layout: Head/Torso/L arm/L leg left of the
    // doll, Wielded/R arm/R leg right of it.
    let left = [0usize, 1, 2, 4]
        .iter()
        .map(|&i| slot_html(i))
        .collect::<Vec<_>>()
        .join("\n");
    let right = [6usize, 3, 5]
        .iter()
        .map(|&i| slot_html(i))
        .collect::<Vec<_>>()
        .join("\n");
    let doll_html = match doll {
        Some(uri) => format!(
            r#"<div id="eq-doll"><img id="eq-doll-img" src="{uri}"><div class="eq-doll-note">you - UltiCa composite:<br>player_male + worn overlays<br>in worn order, wielded last</div></div>"#
        ),
        None => r#"<div id="eq-doll"><div class="eq-doll-note">no tileset -<br>slot boxes only</div></div>"#
            .to_string(),
    };
    let detail = view.detail.as_deref();
    let switch_title = detail.map(|d| pstr(&d.title)).unwrap_or("");
    let switch_sub = detail.map(|d| pstr(&d.description)).unwrap_or("");
    let candidates = view.rows.as_deref().unwrap_or(&[]);
    let cand_html = if candidates.is_empty() {
        format!(
            r#"<div id="eq-empty-fit">{}</div>"#,
            escape_html(pstr(&view.list_note))
        )
    } else {
        candidates
            .iter()
            .map(|row| {
                let sel = if row.selected { " selected" } else { "" };
                let delta = row
                    .columns
                    .as_deref()
                    .and_then(|c| c.first())
                    .map(String::as_str)
                    .unwrap_or("");
                format!(
                    r#"<div class="eq-candidate{sel}" id="{}">
<div class="eq-cand-top"><span class="eq-cand-name">{}</span>{}<span class="eq-cand-delta">{}</span></div>
<div class="eq-cand-sub">{}</div>
</div>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(pstr(&row.label)),
                    durability_html(row),
                    escape_html(delta),
                    escape_html(pstr(&row.detail)),
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let groups_html = detail.map(detail_groups_html).unwrap_or_default();
    let buttons_html = detail
        .and_then(|d| d.buttons.as_deref())
        .unwrap_or(&[])
        .iter()
        .map(|button| {
            let primary = if button.selected { " primary" } else { "" };
            let disabled = if button.enabled { "" } else { " disabled" };
            format!(
                r#"<div class="verb-button{primary}{disabled}" id="{}">{}</div>"#,
                escape_html(pstr(&button.id)),
                escape_html(pstr(&button.label))
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let notes_html = detail
        .and_then(|d| d.notes.as_deref())
        .unwrap_or(&[])
        .iter()
        .map(|n| format!(r#"<p class="verb-note">{}</p>"#, escape_html(n)))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{EQUIPMENT_CSS}</style></head>
<body><main id="equipment">
  <section id="eq-main-panel" class="panel">
    <h1>{}</h1>
    <div id="eq-header">{}</div>
    <div id="eq-body">
      <div class="eq-column">{left}</div>
      {doll_html}
      <div class="eq-column">{right}</div>
    </div>
    <footer>{}</footer>
  </section>
  <aside id="eq-side-panel" class="panel">
    <div id="eq-switch-title">{}</div>
    <div id="eq-switch-sub">{}</div>
    <div id="eq-candidates">{cand_html}</div>
    {groups_html}
    <div id="eq-actions">{buttons_html}</div>
    {notes_html}
  </aside>
</main></body></html>"#,
        escape_html(pstr(&view.title)),
        rich_text(pstr(&view.header_line)),
        rich_text(pstr(&view.footer)),
        escape_html(switch_title),
        escape_html(switch_sub),
    )
}

/// Composite the published doll sprite ids from the
/// tileset atlas (base + worn overlays inner-first +
/// wielded last, per-sprite offsets from tile_info via
/// the atlas — overlays sit +8y against the base) and
/// encode as a PNG data URI for the document. None when
/// no atlas / no ids / the base sprite is missing
/// (no-tileset fallback: slot boxes only).
pub fn doll_data_uri(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> Option<String> {
    let atlas = atlas?;
    let ids = view.doll_sprite_ids.as_deref()?;
    if ids.is_empty() {
        return None;
    }
    let (composite, missing) =
        billboard::composite::compose(atlas, ids, billboard::composite::Facing::None);
    if missing.iter().any(|m| Some(m) == ids.first()) {
        return None;
    }
    // Scale 4x nearest so the doll reads at capture size
    // (32x48 base -> 128x192, the CSS box).
    let scaled = image::imageops::resize(
        &composite.image,
        composite.image.width() * 4,
        composite.image.height() * 4,
        image::imageops::FilterType::Nearest,
    );
    let mut png: Vec<u8> = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png);
    image::ImageEncoder::write_image(
        encoder,
        scaled.as_raw(),
        scaled.width(),
        scaled.height(),
        image::ExtendedColorType::Rgba8,
    )
    .ok()?;
    Some(format!("data:image/png;base64,{}", base64_encode(&png)))
}

/// Minimal base64 (standard alphabet, padded) for the
/// doll data URI — no new dependency for one image.
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}


/// Blitz loads `<img>` resources through the document's
/// NetProvider (none seated = image never arrives). The
/// doll rides as a `data:image/png;base64` URI in the
/// document; this provider decodes exactly that and
/// refuses everything else (menus fetch nothing).
struct DollNetProvider;

impl NetProvider for DollNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        match url
            .strip_prefix("data:image/png;base64,")
            .and_then(base64_decode)
        {
            Some(bytes) => handler.bytes(url, Bytes::from(bytes)),
            None => handler.error(url, "menus fetch no resources".to_string()),
        }
    }
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let mut n = 0u32;
        let mut pad = 0;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                pad += 1;
            } else {
                n |= val(c)? << (18 - 6 * i);
            }
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// Equipment document with the doll composited from the
/// atlas when one is seated (live loop / capture); the
/// payload-only `menu_view_html` renders slot boxes only.

/// M9 edit prompt line (wish count / text entry /
/// custom minesweeper), when the payload carries one.
fn m9_edit_html(view: &MenuViewT) -> String {
    match (&view.edit_prompt, &view.edit_text) {
        (Some(prompt), Some(text)) => format!(
            r#"<div class="rem-search m9-edit">{} {}▌</div>"#,
            esc(prompt),
            esc(text)
        ),
        _ => String::new(),
    }
}

/// The Action menu document (M9 final sweep): rows +
/// detail, no search (Classic action list is short).
fn action_menu_view_html(view: &MenuViewT) -> String {
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html(view)
    ))
}

/// The Debug document (M9, mockup 23): Debug/Edit map/
/// Wish tabs; search + categorized rows (unavailable
/// grey with named reason) or the editmap MenuGrid
/// (UltiCa sprites when an atlas is seated, glyph
/// fallback); detail pane with applicable verbs.
fn debug_view_html(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    if view.grid.is_some() {
        let width = view.grid.as_deref().map(|g| g.width).unwrap_or(25).max(1);
        let cell_px = (600 / width as u32).clamp(16, 32);
        return rem_doc(&format!(
            r#"<main class="m1-wrap"><section class="rem-panel m5-map-panel">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
            esc(pstr(&view.title)),
            esc(pstr(&view.header_line)),
            m3_tabs_html(view),
            m9_edit_html(view),
            menu_grid_html(view, atlas, cell_px),
            esc(pstr(&view.footer)),
            m1_detail_html_class(view, "m9-detail")
        ));
    }
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m1_header_html(view, "dbg-search", "debug actions..."),
        m9_edit_html(view),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m9-detail")
    ))
}

/// The Minigame document (M9, mockups 24-26): choice /
/// difficulty rows, or a MenuGrid board (glyph/class
/// cells) with the detail pane carrying moves/pushes/
/// mines, direction pad, size picker and quit.
fn minigame_view_html(view: &MenuViewT) -> String {
    if let Some(grid) = view.grid.as_deref() {
        let w = grid.width.max(1) as u32;
        let h = grid.height.max(1) as u32;
        let cell_px = (600 / w).min(520 / h).clamp(18, 96);
        return rem_doc(&format!(
            r#"<main class="m1-wrap"><section class="rem-panel m5-map-panel m9-board-panel">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
            esc(pstr(&view.title)),
            esc(pstr(&view.header_line)),
            m9_edit_html(view),
            menu_grid_html(view, None, cell_px),
            esc(pstr(&view.footer)),
            m1_detail_html_class(view, "m9-detail")
        ));
    }
    rem_doc(&format!(
        r#"<main class="m1-wrap"><section class="rem-panel m1-list">
<div class="rem-title">{} <span class="rem-dim">{}</span></div>
{}{}
<div class="rem-footer">{}</div>
</section>{}</main>"#,
        esc(pstr(&view.title)),
        esc(pstr(&view.header_line)),
        m9_edit_html(view),
        m3_rows_html(view),
        esc(pstr(&view.footer)),
        m1_detail_html_class(view, "m9-detail")
    ))
}

/// In-process M9 documents (doc-gate shape): sim payload
/// builder + payload template, byte-identical to live.
pub fn action_menu_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.action_menu_view(&view))
}

pub fn debug_html(
    world: &World,
    reg: &DefRegistry,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    let view = world.ui_view(reg);
    menu_view_html_with_atlas(&world.ui.debug_menu_view(&view), atlas)
}

pub fn minigame_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.minigame_menu_view(&view))
}

pub fn build_action_menu_document(
    world: &World,
    reg: &DefRegistry,
    w: u32,
    h: u32,
) -> HtmlDocument {
    build_remaining_document(&action_menu_html(world, reg), w, h)
}

pub fn build_debug_document(
    world: &World,
    reg: &DefRegistry,
    w: u32,
    h: u32,
) -> HtmlDocument {
    build_remaining_document(&debug_html(world, reg, None), w, h)
}

pub fn build_minigame_document(
    world: &World,
    reg: &DefRegistry,
    w: u32,
    h: u32,
) -> HtmlDocument {
    build_remaining_document(&minigame_html(world, reg), w, h)
}


pub fn menu_view_html_with_atlas(
    view: &MenuViewT,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    match view.menu_id.as_deref() {
        Some("equipment") => {
            let doll = doll_data_uri(view, atlas);
            equipment_view_html(view, doll.as_deref())
        }
        // M5: MenuGrid surfaces composite UltiCa sprites
        // from the seated atlas (glyph fallback per cell
        // when an id has no sprite).
        Some("overmap") => overmap_view_html(view, atlas),
        Some("zones") => zones_view_html(view, atlas),
        // M9 editmap MenuGrid sprites (glyph fallback).
        Some("debug") => debug_view_html(view, atlas),
        _ => menu_view_html(view),
    }
}

/// In-process Equipment document (doc-gate shape): the
/// sim payload builder + payload template, doll from the
/// atlas when given — byte-identical to the live document
/// for the same state and atlas.
pub fn equipment_html(
    world: &mut World,
    reg: &DefRegistry,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    let view = world.ui_view(reg);
    menu_view_html_with_atlas(&world.ui.equipment_menu_view(&view), atlas)
}

fn character_view_html(view: &MenuViewT) -> String {
    let tabs: Vec<String> = view
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|tab| {
            let sel = if tab.selected { " selected" } else { "" };
            format!(
                r#"<div class="tab{sel}" id="{}">{}</div>"#,
                escape_html(pstr(&tab.id)),
                escape_html(pstr(&tab.label))
            )
        })
        .collect();
    let body_lines = view
        .panels
        .as_deref()
        .and_then(|p| p.first())
        .and_then(|p| p.lines.as_deref())
        .unwrap_or(&[]);
    let body_map_flag = view
        .flags
        .as_deref()
        .is_some_and(|f| f.iter().any(|flag| flag == "body_map"));
    let part_box = |line: &MenuLineT, class: &str| {
        let sel = if line.selected { " selected" } else { "" };
        format!(
            r#"<div class="body-part {class}{sel}" id="{}">{}<span class="part-hp">{}</span></div>"#,
            escape_html(pstr(&line.id)),
            escape_html(pstr(&line.label)),
            escape_html(pstr(&line.value))
        )
    };
    // Layout order: head / l-arm, torso, r-arm / l-leg, r-leg.
    let body_map = if body_map_flag && body_lines.len() >= 6 {
        format!(
            r#"<div id="char-body-map">
<div class="body-row">{}</div>
<div class="body-row">{}{}{}</div>
<div class="body-row">{}{}</div>
</div>"#,
            part_box(&body_lines[0], "head"),
            part_box(&body_lines[1], "arm"),
            part_box(&body_lines[2], "torso"),
            part_box(&body_lines[3], "arm"),
            part_box(&body_lines[4], "leg"),
            part_box(&body_lines[5], "leg"),
        )
    } else {
        String::new()
    };
    let mut sections_html = String::new();
    for row in view.rows.as_deref().unwrap_or(&[]) {
        match row.kind {
            MenuRowKind::Heading => {
                let glyph = if row.collapsed { "[+]" } else { "[-]" };
                let count = if row.collapsed {
                    format!(" ({})", row.count)
                } else {
                    String::new()
                };
                let toggle_id = pstr(&row.id).replacen("char-heading-", "char-toggle-", 1);
                sections_html.push_str(&format!(
                    r#"<h3 class="category-heading" id="{}"><span class="section-toggle" id="{}">{glyph}</span> {}{count}</h3>"#,
                    escape_html(pstr(&row.id)),
                    escape_html(&toggle_id),
                    escape_html(pstr(&row.label))
                ));
            }
            _ => {
                let id = pstr(&row.id);
                if id.is_empty() {
                    sections_html.push_str(&format!(
                        r#"<div class="char-row">{}</div>"#,
                        escape_html(pstr(&row.label))
                    ));
                } else {
                    let sel = if row.selected { " selected" } else { "" };
                    sections_html.push_str(&format!(
                        r#"<div class="char-row part-row{sel}" id="{}">{}</div>"#,
                        escape_html(id),
                        escape_html(pstr(&row.label))
                    ));
                }
            }
        }
    }
    let detail_html = character_detail_html(view, body_lines);
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{CHARACTER_CSS}</style></head>
<body><main id="character">
  <section id="char-main-panel" class="panel">
    <h1>{}</h1>
    <nav id="char-tabs">{}</nav>
    {body_map}
    <div id="char-sections">{sections_html}</div>
    <footer>{}</footer>
  </section>
  <aside id="char-detail" class="panel">{detail_html}</aside>
</main></body></html>"#,
        escape_html(pstr(&view.title)),
        tabs.join("\n"),
        rich_text(pstr(&view.footer)),
    )
}

/// The character detail pane from the payload detail:
/// selected part + HP bar, stats (payload lines regrouped
/// onto the in-process template's lines), armor worn on
/// the part, effects.
fn character_detail_html(view: &MenuViewT, body_lines: &[MenuLineT]) -> String {
    let Some(detail) = view.detail.as_deref() else {
        return String::new();
    };
    // HP from the selected body-panel line ("{hp}%").
    let hp: i32 = body_lines
        .iter()
        .find(|line| line.selected)
        .map(|line| pstr(&line.value).trim_end_matches('%'))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let fill_class = if hp > 50 {
        ""
    } else if hp > 25 {
        " hurt"
    } else {
        " critical"
    };
    let stats = detail.stats.as_deref().unwrap_or(&[]);
    let stat = |label: &str| -> Option<&MenuLineT> {
        stats.iter().find(|line| pstr(&line.label) == label)
    };
    // The in-process template's stat lines: attributes on
    // one line, vitals grouped. Payload stats are
    // individual label/value lines; regroup by label.
    let groups: [&[&str]; 5] = [
        &["Str", "Dex", "Int", "Per"],
        &["Speed"],
        &["Encumbrance (def range)"],
        &["Focus", "Mood", "Pain"],
        &["Thirst", "Hunger", "Weariness"],
    ];
    let mut stat_lines: Vec<String> = Vec::new();
    let mut grouped: Vec<&str> = Vec::new();
    for group in groups {
        let parts: Vec<String> = group
            .iter()
            .filter_map(|label| {
                stat(label).map(|line| {
                    grouped.push(*label);
                    format!(
                        r#"{} <span class="stat-value">{}</span>"#,
                        escape_html(pstr(&line.label)),
                        escape_html(pstr(&line.value))
                    )
                })
            })
            .collect();
        if !parts.is_empty() {
            stat_lines.push(format!("<div>{}</div>", parts.join(" ")));
        }
    }
    // Any stat the template does not group still shows.
    for line in stats {
        if !grouped.contains(&pstr(&line.label)) {
            stat_lines.push(stat_line(line));
        }
    }
    let group_rows = |title: &str| -> String {
        detail
            .groups
            .as_deref()
            .and_then(|g| g.iter().find(|g| pstr(&g.title) == title))
            .and_then(|g| g.lines.as_deref())
            .unwrap_or(&[])
            .iter()
            .map(|line| {
                format!(
                    r#"<div class="char-row">{}</div>"#,
                    escape_html(pstr(&line.value))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    // M2b: Equipment entry on the encumbrance tab.
    let equip_button = detail_button(view, "char-equipment")
        .map(|b| {
            format!(
                r#"<div class="verb-button" id="char-equipment">{}</div>"#,
                escape_html(pstr(&b.label))
            )
        })
        .unwrap_or_default();
    format!(
        r#"<h1>{}</h1>
<div class="hp-bar"><div class="hp-fill{fill_class}" style="width: {}%"></div></div>
<div class="detail-stats">
{}
</div>
<h2>ARMOR ON THIS PART</h2>
{}
<h2>EFFECTS</h2>
{}
{equip_button}"#,
        escape_html(pstr(&detail.title)),
        hp.clamp(0, 100),
        stat_lines.join("\n"),
        group_rows("ARMOR ON THIS PART"),
        group_rows("EFFECTS"),
    )
}

/// Which combat-log tab is showing (mockup 03 header).
/// Dialogue has no CDDA message source yet: the tab
/// renders disabled and cannot be selected (marked
/// decision — it becomes real when the sim categorises
/// dialogue, not before).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogTab {
    All,
    Combat,
    Dialogue,
}

/// One HUD window's rectangle in viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudWindow {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HudWindow {
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    fn clamp_inside(&mut self, viewport: (u32, u32), min_w: f32, min_h: f32) {
        let (vw, vh) = (viewport.0 as f32, viewport.1 as f32);
        self.w = self.w.clamp(min_w.min(vw), vw);
        self.h = self.h.clamp(min_h.min(vh), vh);
        self.x = self.x.clamp(0.0, (vw - self.w).max(0.0));
        self.y = self.y.clamp(0.0, (vh - self.h).max(0.0));
    }
}

/// What a press on the HUD resolved to (mockup 03
/// windows are movable/resizable by mouse — Joey
/// 2026-12-14; mouse-only, no invented keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudHit {
    StatusMove,
    StatusResize,
    LogMove,
    LogResize,
}

/// The outcome of a left press against the HUD layout:
/// a drag to start, a header control, a press the HUD
/// swallows (inside a window — never a camera drag,
/// never a game input), or a press outside both windows
/// (gameplay/camera path proceeds exactly as today).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudPress {
    Drag(HudHit),
    Tab(LogTab),
    Expand,
    Reset,
    Inside,
    Outside,
}

/// Engine-side HUD layout state (session-only for now,
/// D5 — the settings file is the video lane's; marked
/// decision, persistence rides it later). Default =
/// mockup 03: essentials status panel 164px top-right,
/// BG3 combat log 452x205 bottom-left.
#[derive(Debug, Clone, PartialEq)]
pub struct HudLayout {
    pub status: HudWindow,
    pub log: HudWindow,
    pub log_tab: LogTab,
    pub log_expanded: bool,
    /// Log rect before expanding, restored on collapse.
    pre_expand: Option<HudWindow>,
}

pub const HUD_STATUS_MIN: (f32, f32) = (130.0, 150.0);
pub const HUD_LOG_MIN: (f32, f32) = (240.0, 110.0);
const HUD_LOG_HEADER_H: f32 = 28.0;
const HUD_RESIZE_GRIP: f32 = 16.0;

impl HudLayout {
    pub fn default_for(viewport: (u32, u32)) -> Self {
        let (vw, vh) = (viewport.0 as f32, viewport.1 as f32);
        let mut layout = Self {
            status: HudWindow {
                x: vw - 10.0 - 164.0,
                y: 10.0,
                w: 164.0,
                h: 276.0,
            },
            log: HudWindow {
                x: 10.0,
                y: vh - 10.0 - 205.0,
                w: 452.0,
                h: 205.0,
            },
            log_tab: LogTab::All,
            log_expanded: false,
            pre_expand: None,
        };
        layout.clamp(viewport);
        layout
    }

    pub fn clamp(&mut self, viewport: (u32, u32)) {
        self.status
            .clamp_inside(viewport, HUD_STATUS_MIN.0, HUD_STATUS_MIN.1);
        self.log
            .clamp_inside(viewport, HUD_LOG_MIN.0, HUD_LOG_MIN.1);
    }

    pub fn reset(&mut self, viewport: (u32, u32)) {
        *self = Self::default_for(viewport);
    }

    /// Expand chevron: grow the log upward (bottom edge
    /// pinned) to show more history; collapse restores
    /// the exact pre-expand rect.
    pub fn toggle_expand(&mut self, viewport: (u32, u32)) {
        if self.log_expanded {
            if let Some(prev) = self.pre_expand.take() {
                self.log = prev;
            }
            self.log_expanded = false;
        } else {
            self.pre_expand = Some(self.log);
            let bottom = self.log.y + self.log.h;
            let target_h = (self.log.h * 1.9).max(380.0);
            self.log.h = target_h.min(viewport.1 as f32 - 20.0).max(self.log.h);
            self.log.y = bottom - self.log.h;
            self.log_expanded = true;
        }
        self.clamp(viewport);
    }

    /// Apply a drag: `from` is the grab point, `to` the
    /// current cursor. Callers keep the layout as it was
    /// at grab time and re-apply from that base on each
    /// move, so deltas never accumulate.
    pub fn drag_to(
        &mut self,
        press: HudPress,
        from: (f32, f32),
        to: (f32, f32),
        viewport: (u32, u32),
    ) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        match press {
            HudPress::Drag(HudHit::StatusMove) => {
                self.status.x += dx;
                self.status.y += dy;
            }
            HudPress::Drag(HudHit::StatusResize) => {
                self.status.w += dx;
                self.status.h += dy;
            }
            HudPress::Drag(HudHit::LogMove) => {
                self.log.x += dx;
                self.log.y += dy;
                // A moved log's pre-expand rect moves too,
                // so collapse lands where the user put it.
                if let Some(prev) = &mut self.pre_expand {
                    prev.x += dx;
                    prev.y += dy;
                }
            }
            HudPress::Drag(HudHit::LogResize) => {
                self.log.w += dx;
                self.log.h += dy;
                self.log_expanded = false;
                self.pre_expand = None;
            }
            _ => {}
        }
        self.clamp(viewport);
    }
}

/// Resolve a left press at `cursor` against the HUD
/// layout. Log first (it carries the controls), then
/// status. Header zones match hud.css geometry: tabs
/// left, Reset + expand chevron right, drag elsewhere
/// in the header; resize grip bottom-right of each
/// window; status drags by its whole body (it has no
/// controls).
pub fn hud_press(layout: &HudLayout, cursor: (f32, f32), _viewport: (u32, u32)) -> HudPress {
    let (px, py) = cursor;
    let log = &layout.log;
    if log.contains(px, py) {
        let lx = px - log.x;
        let ly = py - log.y;
        if lx >= log.w - HUD_RESIZE_GRIP && ly >= log.h - HUD_RESIZE_GRIP {
            return HudPress::Drag(HudHit::LogResize);
        }
        if ly < HUD_LOG_HEADER_H {
            if lx < 48.0 {
                return HudPress::Tab(LogTab::All);
            }
            if lx < 118.0 {
                return HudPress::Tab(LogTab::Combat);
            }
            if lx < 196.0 {
                // DIALOGUE: disabled, no CDDA source yet.
                return HudPress::Inside;
            }
            if lx >= log.w - 30.0 {
                return HudPress::Expand;
            }
            if lx >= log.w - 76.0 {
                return HudPress::Reset;
            }
            return HudPress::Drag(HudHit::LogMove);
        }
        return HudPress::Inside;
    }
    let status = &layout.status;
    if status.contains(px, py) {
        let sx = px - status.x;
        let sy = py - status.y;
        if sx >= status.w - HUD_RESIZE_GRIP && sy >= status.h - HUD_RESIZE_GRIP {
            return HudPress::Drag(HudHit::StatusResize);
        }
        return HudPress::Drag(HudHit::StatusMove);
    }
    HudPress::Outside
}

/// Segment kind -> CSS class (mockup 03 colours).
fn seg_class(kind: proto::MsgSegKind) -> &'static str {
    use proto::MsgSegKind as K;
    match kind {
        K::Plain => "seg-plain",
        K::Player => "seg-player",
        K::Enemy => "seg-enemy",
        K::DamageDealt => "seg-damage-dealt",
        K::DamageTaken => "seg-damage-taken",
        K::Kill => "seg-kill",
        K::Item => "seg-item",
        K::Ambient => "seg-ambient",
        _ => "seg-plain",
    }
}

fn hud_entry_html(entry: &proto::HudLogEntryT) -> String {
    let segments: String = entry
        .segments
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|s| {
            format!(
                r#"<span class="{}">{}</span>"#,
                seg_class(s.kind),
                escape_html(pstr(&s.text))
            )
        })
        .collect();
    let body = if segments.is_empty() {
        escape_html(pstr(&entry.text))
    } else {
        segments
    };
    let count = if entry.count > 1 {
        format!(r#" <span class="seg-count">(x{})</span>"#, entry.count)
    } else {
        String::new()
    };
    let cat = format!("{:?}", entry.category).to_lowercase();
    format!(r#"<div class="hud-log-entry cat-{cat}">{body}{count}</div>"#)
}

/// The Modern gameplay HUD document from its `HudView`
/// payload alone, at the mockup-03 default layout for a
/// 1280x720 viewport. Live code uses
/// `hud_html_with_layout` with the session layout.
pub fn hud_html(view: &HudViewT) -> String {
    hud_html_with_layout(view, &HudLayout::default_for((1280, 720)))
}

/// The Modern gameplay HUD document (HUD redesign,
/// mockup 03, Joey-approved): essentials status panel
/// (body-part HP bars, wielding, stam, move, weight,
/// place, time — the dropped Classic fields live on
/// Character/Look) and the BG3 combat log (ALL/COMBAT/
/// DIALOGUE tabs, expand chevron, scrollbar, inline
/// segment highlighting from sim-published segments).
/// Window geometry comes from the engine-side layout
/// state (movable/resizable); content from the payload
/// alone. Nothing sim-drawn composites under Modern.
pub fn hud_html_with_layout(view: &HudViewT, layout: &HudLayout) -> String {
    // Body-part HP rows in body-part index order.
    let parts: Vec<String> = view
        .body_parts
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|line| {
            let hp: i32 = pstr(&line.value).parse().unwrap_or(0);
            let fill_class = if hp > 50 {
                ""
            } else if hp > 25 {
                " hurt"
            } else {
                " critical"
            };
            format!(
                r#"<div class="hud-part"><span class="hud-part-name">{}</span><span class="hud-bar"><span class="hud-fill{fill_class}" style="width: {}%"></span></span><span class="hud-part-hp">{}</span></div>"#,
                escape_html(pstr(&line.label)),
                hp.clamp(0, 100),
                escape_html(pstr(&line.value))
            )
        })
        .collect();
    // Essentials only (mockup 03): the payload still
    // publishes every Classic sidebar fact (gated vs
    // Classic); the engine selects what the status
    // window shows. Date+Time combine into one Time row.
    let sidebar = view.sidebar.as_deref().unwrap_or(&[]);
    let fact = |label: &str| {
        sidebar
            .iter()
            .find(|l| pstr(&l.label) == label)
            .map(|l| pstr(&l.value).to_string())
    };
    let mut stats = String::new();
    if let Some(wielding) = fact("Wielding") {
        stats.push_str(&format!(
            r#"<div class="hud-wielding"><span class="hud-label">Wielding</span><span class="hud-wielding-name">{}</span></div>"#,
            escape_html(&wielding)
        ));
    }
    for label in ["Stam", "Move", "Weight", "Place"] {
        if let Some(value) = fact(label) {
            stats.push_str(&format!(
                r#"<div class="hud-line"><span class="hud-label">{label}</span><span class="hud-value">{}</span></div>"#,
                escape_html(&value)
            ));
        }
    }
    let time = match (fact("Date"), fact("Time")) {
        (Some(d), Some(t)) => Some(format!("{d} {t}")),
        (None, Some(t)) => Some(t),
        (Some(d), None) => Some(d),
        (None, None) => None,
    };
    if let Some(time) = time {
        stats.push_str(&format!(
            r#"<div class="hud-line"><span class="hud-label">Time</span><span class="hud-value">{}</span></div>"#,
            escape_html(&time)
        ));
    }
    // Combat log entries, filtered by the active tab.
    // Structured entries when published; plain strings
    // from an older payload render uncoloured.
    let entries: Vec<String> = match &view.log_entries {
        Some(entries) => entries
            .iter()
            .filter(|e| layout.log_tab != LogTab::Combat || e.combat)
            .map(hud_entry_html)
            .collect(),
        None => view
            .log
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|msg| format!(r#"<div class="hud-log-entry">{}</div>"#, escape_html(msg)))
            .collect(),
    };
    // Decorative scrollbar thumb: fraction of history
    // visible at the current window height (entries
    // anchor to the bottom, newest last).
    let capacity = ((layout.log.h - HUD_LOG_HEADER_H) / 18.0).max(1.0);
    let total = entries.len().max(1) as f32;
    let thumb_pct = (capacity / total).clamp(0.08, 1.0) * 100.0;
    let tab_class = |tab: LogTab| {
        if layout.log_tab == tab {
            "hud-tab active"
        } else {
            "hud-tab"
        }
    };
    let chevron = if layout.log_expanded { "v" } else { "^" };
    let s = &layout.status;
    let l = &layout.log;
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{HUD_CSS}</style></head>
<body><main id="hud">
  <aside id="hud-sidebar" class="panel hud-window" style="left:{sx}px;top:{sy}px;width:{sw}px;height:{sh}px">
    <section id="hud-body">{parts}</section>
    <section id="hud-stats">{stats}</section>
    <div class="hud-resize-grip"></div>
  </aside>
  <section id="hud-log" class="panel hud-window" style="left:{lx}px;top:{ly}px;width:{lw}px;height:{lh}px">
    <header id="hud-log-header">
      <span class="{all_class}">ALL</span><span class="{combat_class}">COMBAT</span><span class="hud-tab disabled">DIALOGUE</span>
      <span class="hud-log-reset">Reset</span><span class="hud-log-expand">{chevron}</span>
    </header>
    <div id="hud-log-entries">{entries}</div>
    <div class="hud-log-scrollbar"><div class="hud-log-thumb" style="height:{thumb_pct:.0}%;top:{thumb_top:.0}%"></div></div>
    <div class="hud-resize-grip"></div>
  </section>
</main></body></html>"#,
        sx = s.x as i32,
        sy = s.y as i32,
        sw = s.w as i32,
        sh = s.h as i32,
        lx = l.x as i32,
        ly = l.y as i32,
        lw = l.w as i32,
        lh = l.h as i32,
        parts = parts.join("\n"),
        entries = entries.join("\n"),
        all_class = tab_class(LogTab::All),
        combat_class = tab_class(LogTab::Combat),
        thumb_top = 100.0 - thumb_pct,
    )
}

/// Build the HUD document from its `HudView` payload at
/// the default layout, laid out for a `width` x
/// `height` viewport.
pub fn build_hud_document(view: &HudViewT, width: u32, height: u32) -> HtmlDocument {
    build_hud_document_with_layout(
        view,
        &HudLayout::default_for((width, height)),
        width,
        height,
    )
}

/// Build the HUD document at a session layout (moved /
/// resized windows, active tab, expanded log).
pub fn build_hud_document_with_layout(
    view: &HudViewT,
    layout: &HudLayout,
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
    let mut doc = HtmlDocument::from_html(&hud_html_with_layout(view, layout), config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Build a menu document from its `MenuView` payload, laid
/// out for a `width` x `height` viewport (the texture it
/// will render into). Styles and layout are resolved before
/// returning. The live loop's builder: no sim in scope.

/// Net provider serving only `data:` URLs (slice 5
/// diagram sprites ride as PNG data URIs; Blitz's default
/// DummyNetProvider never delivers, so without this the
/// <img> cells stay blank). Synchronous: the bytes are
/// already in the document. Every other scheme errors —
/// menu documents fetch nothing from the network/filesystem.
struct DataUriNetProvider;

impl blitz_traits::net::NetProvider for DataUriNetProvider {
    fn fetch(
        &self,
        _doc_id: usize,
        request: blitz_traits::net::Request,
        handler: Box<dyn blitz_traits::net::NetHandler>,
    ) {
        let url = request.url.to_string();
        let decoded = url
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
            .and_then(|(_, b64)| veh_base64_decode(b64));
        match decoded {
            Some(bytes) => handler.bytes(
                url,
                blitz_traits::net::Bytes::from(bytes),
            ),
            None => handler.error(url, "unsupported menu resource".to_string()),
        }
    }
}

fn veh_base64_decode(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let mut n: u32 = 0;
        let mut pad = 0;
        for i in 0..4 {
            n <<= 6;
            match chunk.get(i) {
                Some(b'=') => pad += 1,
                Some(&c) => n |= val(c)?,
                None => pad += 1,
            }
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

pub fn build_menu_document(view: &MenuViewT, width: u32, height: u32) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        net_provider: Some(std::sync::Arc::new(DataUriNetProvider)),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&menu_view_html(view), config);
    doc.resolve_and_settle(0.0, None);
    doc
}

/// Build a menu document with the tileset atlas seated
/// (M2b: the Equipment doll composites from it; every
/// other menu ignores it).
pub fn build_menu_document_with_atlas(
    view: &MenuViewT,
    width: u32,
    height: u32,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> HtmlDocument {
    let config = DocumentConfig {
        viewport: Some(Viewport {
            window_size: (width, height),
            hidpi_scale: 1.0,
            zoom: 1.0,
            ..Default::default()
        }),
        // M2b: serves the doll data URI; nothing else.
        net_provider: Some(std::sync::Arc::new(DollNetProvider)),
        ..Default::default()
    };
    let mut doc =
        HtmlDocument::from_html(&menu_view_html_with_atlas(view, atlas), config);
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
    let mut view = world.ui_view(reg);
    // Verb entries for the cursor item, after the display
    // model settles (the payload builder re-ensures;
    // cursor_source must read the settled model) — the
    // same sequence the sim's publish path uses.
    world.ui.sel_ensure(&view);
    // M2: mirror publish — ground source has no carried
    // verbs; repair offer on the settled cursor.
    let ground = world.ui.uni_source() == sim::ui::InvSource::Ground;
    let entries = if ground {
        Vec::new()
    } else {
        match world.ui.cursor_source() {
            Some(src) => world.item_action_entries(reg, src),
            None => Vec::new(),
        }
    };
    view.repair_offer = if ground {
        None
    } else {
        world
            .ui
            .cursor_source()
            .and_then(|src| world.carried_items().get(src).copied())
            .and_then(|(id, _)| world.repair_offer_for(reg, id))
    };
    menu_view_html(&world.ui.inventory_menu_view(&view, &entries))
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
pub fn crafting_hit_at(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<CraftingHit> {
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
            if let Some(tab) = display.tabs.iter().position(|t| &craft_slug(&t.id) == slug) {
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
                format!(
                    r#"<div class="req-row missing">✗ {}</div>"#,
                    escape_html(&text)
                )
            })
            .collect();
        if entries.is_empty() {
            continue;
        }
        groups.push_str(&format!("<h2>{label}</h2>\n{}\n", entries.join("\n")));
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
///
/// Slice 8: delegates through `Ui::crafting_menu_view` +
/// `menu_view_html` (the options_html pattern), so the
/// in-process and live-loop documents are byte-identical.
pub fn crafting_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.crafting_menu_view(&view))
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
///
/// Slice 8: delegates through `Ui::character_menu_view` +
/// `menu_view_html` (the options_html pattern), so the
/// in-process and live-loop documents are byte-identical.
pub fn character_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.character_menu_view(&view))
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
    let mut scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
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
    // AO-modes lane: the staging echo confirms the
    // Ray-traced default, as a live engine would.
    state.ao = proto::AoMode::RayTraced;
    // TAA lane: the staging echo confirms the Off
    // default, as a live engine would.
    state.aa = proto::AaMode::Off;
    // Options-row lane: the staging echo confirms the
    // On default, as a live engine would.
    state.live_emitters = proto::LiveEmittersMode::On;
    // Wall-line menu lane: the staging echo confirms
    // the Off default, as a live engine would.
    state.wall_panels = proto::WallPanelsMode::Off;
    // First-person Phase 3: the staging echo confirms
    // the Off default, as a live engine would.
    state.first_person = proto::FirstPersonMode::Off;
    // Held-item Options row: the staging echo confirms
    // the On default, as a live engine would.
    state.show_held_item = proto::HeldItemMode::On;
    // First-person Phase 3b: the staging echo confirms
    // the Classic default, as a live engine would.
    state.control_scheme = proto::ControlSchemeMode::Classic;
    world.ui.apply_video_state(&state);
    // F0: the staging UiStyleRequest confirms the
    // publish-Off default + Modern global (the style
    // this capture seats), as a live engine would.
    let mut style_req = proto::UiStyleRequestT::default();
    style_req.ui_publish = false;
    style_req.global_style = proto::MenuStyle::Modern;
    world.ui.apply_ui_style_request(&style_req);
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

/// Drive a live sim world to Modern gameplay for the HUD
/// capture (slice 8): the inventory staging (Modern style,
/// t-shirt + backpack worn by real inputs, so the sidebar
/// facts and message log have real content), then Esc back
/// to gameplay. Everything displayed is sim state.
pub fn open_hud_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_inventory_world(defs_path, scene_path)?;
    world.apply_input(&reg, &key_code_input(0x1001)); // KEY_ESCAPE
    if world.ui_state() != sim::ui::UiState::Gameplay || world.ui.menu_style() != MenuStyle::Modern
    {
        return Err("staging did not leave Modern gameplay open".to_string());
    }
    Ok((world, reg))
}

/// HUD redesign staging (mockup 03): Modern gameplay
/// with a real combat log — wear (item entries), wield
/// the Glock, step beside the parity_lab zombie, bump
/// it (damage dealt; it hits back on the turn flush:
/// damage taken), then fire into it (fire + hit lines).
/// Every log entry is sim state from real inputs; the
/// teleport beside the zombie is staging placement, the
/// same kind open_look_world's walk performs by keys.
pub fn open_hud_combat_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_hud_world(defs_path, scene_path)?;
    // Wield the Glock (selector: Nothing row, then Glock).
    world.apply_input(&reg, &key_input('w'));
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &enter_input());
    // Beside the zombie (it wanders on world turns, so
    // read its live position), bump east into it.
    let zombie = world
        .entities
        .iter()
        .find(|e| Some(e.id) != world.player_id)
        .and_then(|e| e.pos.as_ref().map(|p| [p.x, p.y, p.z]))
        .ok_or("staging zombie missing")?;
    world.set_player_pos([zombie[0] - 1, zombie[1], zombie[2]]);
    world.apply_input(&reg, &key_input('l'));
    // Fire east into it: targeting, cursor east, confirm.
    world.apply_input(&reg, &key_input('f'));
    world.apply_input(&reg, &key_input('l'));
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Gameplay {
        return Err("staging did not return to gameplay".to_string());
    }
    Ok((world, reg))
}


/// Drive a live sim world to the Modern vehicle-interact
/// screen for the headless capture (vehicle editing
/// slice 5): driving_yard car, Modern style, mechanics 3
/// and installable part items carried (staging fixture,
/// named here), examine east onto the trunk tile, cursor
/// to the engine mount. `install` then opens the install
/// list with `i`. Every state shown is the sim's own.
pub fn open_vehicle_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    install: bool,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.set_player_skill("mechanics", 3);
    for item in ["car_headlight", "wheel", "seat", "battery_car", "solar_panel"] {
        let id = reg.id_of(sim::defs::Kind::Item, item);
        if id == 0 {
            return Err(format!("{item} def missing"));
        }
        world.carried_add(id);
    }
    // Examine east (trunk tile), then cursor +x twice to
    // the engine mount (frame/headlight/engine_inline4).
    world.apply_input(&reg, &key_input('e'));
    world.apply_input(&reg, &key_input('l'));
    if world.ui_state() != sim::ui::UiState::VehicleInteract {
        return Err("staging did not open vehicle interact".to_string());
    }
    world.apply_input(&reg, &key_input('l'));
    world.apply_input(&reg, &key_input('l'));
    if install {
        world.apply_input(&reg, &key_input('i'));
    }
    if world.ui_state() != sim::ui::UiState::VehicleInteract {
        return Err("staging did not leave vehicle interact open".to_string());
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

/// Render the named Blitz menu from a live sim world
/// into offscreen textures on `device`, sized `size`.
/// Returns `(menu, hud)` frames for
/// `CaptureArgs::blitz_ui` / `blitz_hud`, built through
/// the live publish path (slice 8b).

/// M9 capture staging: debug via ActionMenu click,
/// editmap via tab + armed furniture brush, minigames
/// via Apply portable_game (real inputs throughout).
fn open_m9_lab_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    Ok((world, reg))
}

pub fn open_debug_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_m9_lab_world(defs_path, scene_path)?;
    world.apply_input(&reg, &enter_input());
    let idx = world
        .ui
        .action_menu_rows()
        .iter()
        .position(|e| e.label.starts_with("Debug"))
        .ok_or("no Debug action row")?;
    world.apply_input(&reg, &menu_action_input(&format!("act-row-{idx}")));
    if world.ui_state() != sim::ui::UiState::DebugMenu {
        return Err("staging did not leave DebugMenu open".to_string());
    }
    Ok((world, reg))
}

pub fn open_editmap_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_debug_world(defs_path, scene_path)?;
    world.apply_input(&reg, &menu_action_input("dbg-tab-editmap"));
    world.apply_input(&reg, &menu_action_input("edit-brush-furniture"));
    for c in "/f_table".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    for _ in 0..80 {
        let view = world.ui_view(&reg);
        let rows = world.ui.pick_display_rows(&view);
        if rows
            .get(world.ui.cursor())
            .is_some_and(|r| r.detail == "f_table")
        {
            break;
        }
        world.apply_input(&reg, &key_input('j'));
    }
    world.apply_input(&reg, &menu_action_input("dbg-pick-choose"));
    if world.ui_state() != sim::ui::UiState::EditMap {
        return Err("staging did not leave EditMap open".to_string());
    }
    Ok((world, reg))
}

pub fn open_minigame_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    choice_row: usize,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_m9_lab_world(defs_path, scene_path)?;
    let id = reg.id_of(sim::Kind::Item, "portable_game");
    world.carried_add(id);
    world.apply_input(&reg, &key_input('a'));
    for _ in 0..40 {
        if world
            .ui_grid()
            .row_strings()
            .iter()
            .any(|r| r.contains("> handheld game system"))
        {
            break;
        }
        world.apply_input(&reg, &key_input('j'));
    }
    world.apply_input(&reg, &enter_input());
    world.apply_input(
        &reg,
        &menu_action_input(&format!("game-row-{choice_row}")),
    );
    Ok((world, reg))
}

pub fn open_sokoban_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_minigame_world(defs_path, scene_path, 2)?;
    world.apply_input(&reg, &menu_action_input("game-pad-right"));
    if world.ui_state() != sim::ui::UiState::Sokoban {
        return Err("staging did not leave Sokoban open".to_string());
    }
    Ok((world, reg))
}

pub fn open_minesweeper_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_minigame_world(defs_path, scene_path, 3)?;
    world.apply_input(&reg, &menu_action_input("game-row-0"));
    world.apply_input(&reg, &menu_action_input("game-flag-0-0"));
    if world.ui_state() != sim::ui::UiState::Minesweeper {
        return Err("staging did not leave Minesweeper open".to_string());
    }
    Ok((world, reg))
}

pub fn open_lights_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_minigame_world(defs_path, scene_path, 4)?;
    world.apply_input(&reg, &menu_action_input("game-cell-0-0"));
    if world.ui_state() != sim::ui::UiState::LightsOn {
        return Err("staging did not leave LightsOn open".to_string());
    }
    Ok((world, reg))
}


pub fn render_menu_frame(
    instance: &wgpu::Instance,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    name: &str,
    size: (u32, u32),
) -> Result<
    (
        Option<crate::frame::BlitzUiFrame>,
        Option<crate::frame::BlitzUiFrame>,
    ),
    String,
> {
    // F1 capture fixtures: payload-only, no sim world.
    if name == "main-menu-shell" || name == "main-menu-fork"
        || fork_f2_fixture_view(name).is_some()
        || fork_f3_fixture_view(name).is_some()
    {
        let view = if name == "main-menu-shell" {
            main_menu_shell_view()
        } else if name == "main-menu-fork" {
            main_menu_fork_fixture_view()
        } else {
            fork_f2_fixture_view(name)
                .or_else(|| fork_f3_fixture_view(name))
                .expect("checked above")
        };
        let mut doc = build_menu_document(&view, size.0, size.1);
        let mut renderer =
            BlitzMenuRenderer::new(instance, adapter, device, queue, size.0, size.1)?;
        renderer.render(&mut doc)?;
        return Ok((
            Some(crate::frame::BlitzUiFrame {
                texture: renderer.texture().clone(),
                view: renderer.srgb_view().clone(),
                size,
            }),
            None,
        ));
    }
    let root = workspace_root().ok_or("workspace root not found")?;
    let defs = root.join("tools/sim-defs/generated/defs.json");
    let scene = root.join("crates/sim/scenes/parity_lab.toml");
    // Stage the named state in a live sim world. Slice 8b:
    // the capture then goes through the live publish path
    // (`ui_messages` -> HudView + MenuView payloads ->
    // documents from the payloads alone), seating HUD and
    // menu exactly as the live loop does. The one
    // exception is "options", staged Classic with the
    // cursor on the Modern radio: no payload publishes,
    // so its document builds from the Options payload
    // builder directly, menu only, as before.
    let mut hud_layout: Option<HudLayout> = None;
    let (mut world, reg) = match name {
        "options" => open_options_world(&defs, &scene)?,
        // Video-section sign-off staging (slice 3): Modern
        // Options with an engine echo applied, so the Video
        // rows show confirmed values at the capture size.
        "options-video" => open_options_video_world(&defs, &scene, size)?,
        // Pending-confirm staging (video slice 4): exclusive
        // echo with Keep/Revert rows up, cursor on Keep.
        "options-video-confirm" => {
            open_options_video_confirm_world(&defs, &scene, size)?
        }
        "inventory" => open_inventory_world(&defs, &scene)?,
        "inventory-repair" => open_inventory_repair_world(&defs, &scene)?,
        "equipment" => open_equipment_world(&defs, &scene)?,
        "equipment-empty" => open_equipment_empty_world(&defs, &scene)?,
        "crafting-batch" => open_crafting_batch_world(&defs, &scene)?,
        "inventory-collapsed" => {
            let (mut world, reg) = open_inventory_world(&defs, &scene)?;
            world.ui.toggle_inventory_section("spare_parts");
            (world, reg)
        }
        "crafting" => open_crafting_world(&defs, &scene)?,
        "crafting-req-materials" => {
            open_crafting_requirements_world(&defs, &scene, "materials")?
        }
        "crafting-req-skill" => {
            open_crafting_requirements_world(&defs, &scene, "skill")?
        }
        "character" => open_character_world(&defs, &scene)?,
        "hud" => open_hud_combat_world(&defs, &scene)?,
        "hud-moved" => {
            // Movable/resizable proof: both windows
            // dragged/resized from default through the
            // real layout drag path.
            let world_reg = open_hud_combat_world(&defs, &scene)?;
            let mut layout = HudLayout::default_for(size);
            let base = layout.clone();
            let grab = (base.log.x + 200.0, base.log.y + 8.0);
            let press = hud_press(&base, grab, size);
            layout.drag_to(press, grab, (grab.0 + 260.0, grab.1 - 190.0), size);
            let base = layout.clone();
            let corner = (
                base.log.x + base.log.w - 4.0,
                base.log.y + base.log.h - 4.0,
            );
            let press = hud_press(&base, corner, size);
            layout.drag_to(press, corner, (corner.0 + 130.0, corner.1 + 70.0), size);
            let base = layout.clone();
            let grab = (base.status.x + 40.0, base.status.y + 40.0);
            let press = hud_press(&base, grab, size);
            layout.drag_to(press, grab, (grab.0 - 330.0, grab.1 + 210.0), size);
            hud_layout = Some(layout);
            world_reg
        }
        "pickup" | "transfer" => open_pickup_world(&defs, &scene)?,
        // Amount-popup staging: transfer screen on the rock
        // pile, amount popup opened through the mouse path,
        // amount lowered to 3 of 5.
        "transfer-amount" => open_transfer_amount_world(&defs, &scene)?,
        "selector" => open_selector_world(&defs, &scene)?,
        "item-action" => open_item_action_world(&defs, &scene)?,
        "palette" => open_palette_world(&defs, &scene)?,
        "look" => open_look_world(&defs, &scene)?,
        "extended-desc" => open_extended_desc_world(&defs, &scene)?,
        "targeting" => open_targeting_world(&defs, &scene)?,
        "wait" => open_wait_world(&defs, &scene)?,
        "log" => open_log_world(&defs, &scene)?,
        "main-menu" => open_main_menu_world(&defs, &scene)?,
        "context" => open_context_world(&defs, &scene)?,
        "help" => open_help_world(&defs, &scene)?,
        "list-items" => open_list_world(&defs, &scene)?,
        "bionics" => open_bionics_world(&defs, &scene)?,
        "mutations" => open_mutations_world(&defs, &scene)?,
        "medical" => open_medical_world(&defs, &scene)?,
        "construction" => open_construction_world(&defs, &scene)?,
        "zones" => open_zones_world(&defs, &scene)?,
        "overmap" => open_overmap_world(&defs, &scene)?,
        "missions" => open_missions_world(&defs, &scene, false)?,
        "missions-populated" => open_missions_world(&defs, &scene, true)?,
        "factions" => open_factions_world(&defs, &scene)?,
        "dialogue" => open_dialogue_world(&defs, &scene)?,
        "trade" => open_trade_world(&defs, &scene)?,
        "managers" => open_managers_world(&defs, &scene, false)?,
        "managers-safemode" => open_managers_world(&defs, &scene, true)?,
        "diary" => open_diary_world(&defs, &scene)?,
        "chargen-stats" => open_chargen_world(&defs, &scene, "stats")?,
        "chargen-traits" => open_chargen_world(&defs, &scene, "traits")?,
        "worldgen" => open_worldgen_world(&defs, &scene)?,
        "two-source-adjacent" => open_two_source_world(&defs, &scene, false)?,
        "two-source-vehicle" => open_two_source_world(&defs, &scene, true)?,
        // M9 Debug/editmap/minigames (mockups 23-26).
        "debug" => open_debug_world(&defs, &scene)?,
        "editmap" => open_editmap_world(&defs, &scene)?,
        "sokoban" => open_sokoban_world(&defs, &scene)?,
        "minesweeper" => open_minesweeper_world(&defs, &scene)?,
        "lights-on" => open_lights_world(&defs, &scene)?,
        "vehicle" | "vehicle-install" => open_vehicle_world(
            &defs,
            &root.join("crates/sim/scenes/driving_yard.toml"),
            name == "vehicle-install",
        )?,
        other => {
            return Err(format!(
                "unknown Blitz menu {other:?} (\"options\", \"options-video\", \"options-video-confirm\", \"inventory\", \"inventory-repair\", \"inventory-collapsed\", \"crafting\", \"crafting-batch\", \"crafting-req-materials\", \"crafting-req-skill\", \"character\", \"hud\", \"hud-moved\", \"pickup\", \"transfer\", \"transfer-amount\", \"selector\", \"item-action\", \"palette\", \"look\", \"extended-desc\", \"targeting\", \"wait\", \"log\", \"main-menu\", \"context\", \"help\", \"list-items\", \"bionics\", \"mutations\", \"medical\", \"construction\", \"zones\", \"overmap\", \"missions\", \"missions-populated\", \"factions\", \"dialogue\", \"trade\", \"managers\", \"managers-safemode\", \"diary\", \"chargen-stats\", \"chargen-traits\", \"worldgen\", \"two-source-adjacent\", \"two-source-vehicle\", \"equipment\", \"equipment-empty\", \"debug\", \"editmap\", \"sokoban\", \"minesweeper\", \"lights-on\", \"vehicle\" or \"vehicle-install\")"
            ))
        }
    };
    let render_doc = |doc: &mut HtmlDocument| -> Result<crate::frame::BlitzUiFrame, String> {
        let mut renderer =
            BlitzMenuRenderer::new(instance, adapter, device, queue, size.0, size.1)?;
        renderer.render(doc)?;
        Ok(crate::frame::BlitzUiFrame {
            texture: renderer.texture().clone(),
            // The compositor samples the sRGB view, not the
            // texture's own (linear) format — see
            // BLITZ_TEXTURE_FORMAT.
            view: renderer.srgb_view().clone(),
            size,
        })
    };
    if name == "options" {
        let mut doc = build_options_document(&world.ui, size.0, size.1);
        return Ok((Some(render_doc(&mut doc)?), None));
    }
    // The live publish path: HudView + MenuView payloads
    // off the wire messages, documents from payloads alone.
    let mut hud_payload: Option<HudViewT> = None;
    let mut menu_payload: Option<MenuViewT> = None;
    for msg in world.ui_messages(&reg) {
        match msg {
            proto::MessageT::HudView(v) => hud_payload = Some(*v),
            proto::MessageT::MenuView(v) => menu_payload = Some(*v),
            _ => {}
        }
    }
    let hud_frame = match &hud_payload {
        Some(payload) => {
            let mut doc = match &hud_layout {
                Some(layout) => {
                    build_hud_document_with_layout(payload, layout, size.0, size.1)
                }
                None => build_hud_document(payload, size.0, size.1),
            };
            Some(render_doc(&mut doc)?)
        }
        None => None,
    };
    // M2b: seat the UltiCa atlas for the doll composite
    // (repo pack, $CDDA_ULTICA_DIR, or the sibling main
    // checkout's pack for worktree captures).
    let atlas = [
        std::env::var_os("CDDA_ULTICA_DIR").map(std::path::PathBuf::from),
        Some(root.join("assets/ultica_run1")),
        Some(root.join("../cdda-voxel/assets/ultica_run1")),
    ]
    .into_iter()
    .flatten()
    .find_map(|dir| billboard::atlas::SpriteAtlas::load(&dir).ok());
    let menu_frame = match &menu_payload {
        Some(payload) => {
            let mut doc =
                build_menu_document_with_atlas(payload, size.0, size.1, atlas.as_ref());
            Some(render_doc(&mut doc)?)
        }
        None => None,
    };
    if hud_frame.is_none() && menu_frame.is_none() {
        return Err(format!(
            "Blitz menu {name:?} published neither HudView nor MenuView"
        ));
    }
    Ok((menu_frame, hud_frame))
}

// ---------------------------------------------------------------------
// Input forwarding: document hit -> the grid menu's own sim input.
// ---------------------------------------------------------------------

/// Document selectors for the selectable Options rows, in cursor
/// order (0 = Modern radio, 1 = Classic radio, 2..4 = overrides,
/// 5..13 = video rows, slice 2 + AO-modes + TAA + live-emitters
/// + wall-panels + first-person + show-held-item +
/// control-scheme Options-row lanes; 14 = Modern UI
/// (real game), F0; 15..16 = Keep/Revert, slice 4 —
/// present in the document only while a confirm is
/// pending).
pub const OPTIONS_ROW_SELECTORS: [&str; 17] = [
    "#modern-radio",
    "#classic-radio",
    "#ov-inventory",
    "#ov-crafting",
    "#ov-character",
    "#video-mode",
    "#video-resolution",
    "#video-ao",
    "#video-aa",
    "#video-live-emitters",
    "#video-wall-panels",
    "#video-first-person",
    "#video-show-held-item",
    "#video-control-scheme",
    "#ui-publish",
    "#video-keep",
    "#video-revert",
];

/// The grid rows those rows live on — must match
/// `Ui::OPTIONS_SELECT_ROWS`
/// ([5, 8, 14, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 29, 30]).
/// The forwarding layer translates a document hit into the grid
/// click for that row.
pub const OPTIONS_GRID_ROWS: [usize; 17] =
    [5, 8, 14, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 29, 30];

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
            let Some(id) = row.id.as_deref() else {
                continue;
            };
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
pub fn row_at_point_in(doc: &mut HtmlDocument, view: &MenuViewT, x: f32, y: f32) -> Option<usize> {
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

/// Every clickable payload element (tabs, subtabs, rows,
/// detail buttons) of a `MenuView`.
fn payload_elements(view: &MenuViewT) -> Vec<&MenuRowT> {
    let mut out: Vec<&MenuRowT> = Vec::new();
    out.extend(view.tabs.as_deref().unwrap_or(&[]));
    out.extend(view.subtabs.as_deref().unwrap_or(&[]));
    out.extend(view.rows.as_deref().unwrap_or(&[]));
    out.extend(view.rows_b.as_deref().unwrap_or(&[]));
    // M2b: worn/wielded rows inside the slot boxes.
    for slot in view.equip_slots.as_deref().unwrap_or(&[]) {
        out.extend(slot.rows.as_deref().unwrap_or(&[]));
    }
    if let Some(detail) = view.detail.as_deref() {
        out.extend(detail.buttons.as_deref().unwrap_or(&[]));
    }
    out
}

/// Is `id` a clickable element of this payload's document?
/// Payload elements and panel lines by id, plus the
/// template's fixed/derived ids: search boxes, the
/// can-craft checkbox, the requirements overlay, section
/// toggles (derived from their heading ids) and recipe
/// favourite stars (derived from row ordinals).
fn known_element_id(view: &MenuViewT, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    if payload_elements(view).iter().any(|el| pstr(&el.id) == id) {
        return true;
    }
    // M5 MenuGrid cells (overmap inspect clicks; zones
    // footprint cells are inert preview).
    if (id.starts_with("ovm-cell_")
        || id.starts_with("edit-cell_")
        || id.starts_with("game-cell-"))
        && view
            .grid
            .as_deref()
            .and_then(|g| g.cells.as_deref())
            .unwrap_or(&[])
            .iter()
            .any(|cell| pstr(&cell.id) == id)
    {
        return true;
    }
    if view.panels.as_deref().unwrap_or(&[]).iter().any(|panel| {
        panel
            .lines
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|line| pstr(&line.id) == id)
    }) {
        return true;
    }
    match id {
        "inv-search" | "inv-match-count" | "craft-search" | "craft-match-count"
        | "craft-can-craft" | "craft-req-close" | "craft-req-backdrop" | "craft-req-menu"
        // Slice 8b fixed template ids: selector search,
        // the amount popup (modal backdrop), log search.
        | "sel-search" | "sel-match-count" | "tr-prompt-backdrop" | "tr-prompt"
        | "rem-log-search"
        // M1 fixed template ids: Help/List search boxes.
        | "help-search" | "list-search"
        // M3 fixed template ids: Bionics/Mutations search.
        | "bio-search" | "mut-search"
        // M4 fixed template ids: Construction/Zones search.
        | "con-search" | "zone-search"
        // M6 fixed template ids: Missions/Factions search.
        | "mis-search" | "fac-search"
        // M7 fixed template ids: Managers hub search.
        | "mgr-search"
        // M8 fixed template ids: chargen/worldgen search.
        | "cg-search" | "wg-search"
        // M9 fixed template id: debug search box.
        | "dbg-search" | "veh-search" | "veh-match-count" => {
            return true
        }
        _ => {}
    }
    // Section toggles: inv-toggle-X for heading inv-heading-X
    // (craft-/char- likewise).
    for (toggle, heading) in [
        ("inv-toggle-", "inv-heading-"),
        ("craft-toggle-", "craft-heading-"),
        ("char-toggle-", "char-heading-"),
        ("sel-toggle-", "sel-heading-"),
        ("veh-toggle-", "veh-heading-"),
    ] {
        if let Some(slug) = id.strip_prefix(toggle) {
            let heading_id = format!("{heading}{slug}");
            return view
                .rows
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|row| pstr(&row.id) == heading_id);
        }
    }
    // M2b slot boxes: eq-slot-<slot_id>.
    if let Some(slug) = id.strip_prefix("eq-slot-") {
        return view
            .equip_slots
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|slot| pstr(&slot.slot_id) == slug);
    }
    // M8 inline steppers: cg-stat-{i}-minus/plus and
    // cg-skill-{i}-minus/plus ride their rows;
    // wg-slider-{i}-minus/plus, wg-opt-{row}-minus/plus
    // and wg-seed-minus/plus likewise.
    if matches!(id, "wg-seed-minus" | "wg-seed-plus") {
        return view
            .rows
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|row| pstr(&row.id) == "wg-seed");
    }
    for (prefix, row_prefix) in [
        ("cg-stat-", "cg-row-"),
        ("cg-skill-", "cg-row-"),
        ("wg-opt-", "wg-opt-"),
    ] {
        if let Some(rest) = id.strip_prefix(prefix) {
            let n = rest
                .strip_suffix("-minus")
                .or_else(|| rest.strip_suffix("-plus"))
                .and_then(|n| n.parse::<i32>().ok());
            return match n {
                Some(n) => view
                    .rows
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .any(|row| {
                        row.ordinal == n
                            && pstr(&row.id).starts_with(row_prefix)
                    }),
                None => false,
            };
        }
    }
    if let Some(rest) = id.strip_prefix("wg-slider-") {
        let n = rest
            .strip_suffix("-minus")
            .or_else(|| rest.strip_suffix("-plus"))
            .and_then(|n| n.parse::<i32>().ok());
        return match n {
            Some(n) => view
                .rows
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|row| pstr(&row.id) == format!("wg-slider-{n}")),
            None => false,
        };
    }
    if id == "veh-toggle-summary" || id == "veh-heading-summary" {
        return view.menu_id.as_deref() == Some("vehicle-interact");
    }
    // Recipe favourite stars: craft-fav-{ordinal}.
    if let Some(n) = id
        .strip_prefix("craft-fav-")
        .and_then(|n| n.parse::<i32>().ok())
    {
        return view
            .rows
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|row| row.kind == MenuRowKind::Row && row.ordinal == n);
    }
    false
}

/// Hit-test a document point against a `MenuView`: update
/// `:hover`, then resolve to the innermost known element
/// id (tabs/rows/buttons/panel lines/template ids), if it
/// hit one. The hover generalization of `row_at_point_in`:
/// any payload element can be the hovered one.
pub fn element_at_point_in(
    doc: &mut HtmlDocument,
    view: &MenuViewT,
    x: f32,
    y: f32,
) -> Option<String> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..8 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if known_element_id(view, id) {
                return Some(id.to_string());
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Is the point on a menu PANEL surface (Joey 2026-12-14:
/// right clicks must not reach the ground behind the
/// menu)? True when the hit node or an ancestor is a
/// `.panel`, the Options sheet (`#options`), or the
/// requirements overlay/backdrop. This distinguishes
/// empty panel area (the menu's — right-click backs out)
/// from HUD windows behind the menu and from bare world,
/// neither of which resolves a known element either.
pub fn point_on_menu_panel(doc: &mut HtmlDocument, x: f32, y: f32) -> bool {
    doc.set_hover_to(x, y);
    let Some(hit) = doc.hit(x, y) else {
        return false;
    };
    let mut node = hit.node_id;
    for _ in 0..16 {
        let Some(current) = doc.get_node(node) else {
            return false;
        };
        if let Some(id) = current.attr("id".into()) {
            if matches!(
                id,
                "options"
                    | "craft-req-backdrop"
                    | "craft-req-menu"
                    // Slice 8b panels without a panel class:
                    // palette sheet, amount-popup backdrop.
                    | "pal-panel"
                    | "tr-prompt-backdrop"
                    | "tr-prompt"
            ) {
                return true;
            }
        }
        if let Some(class) = current.attr("class".into()) {
            if class
                .split_whitespace()
                .any(|c| matches!(c, "panel" | "rem-panel" | "ctx-panel"))
            {
                return true;
            }
        }
        let Some(parent) = current.parent_node() else {
            return false;
        };
        node = parent.id;
    }
    false
}

/// A mouse-only document click as a wire input: Text
/// `menu-action:<element-id>` (the sim's slice-8 dispatch
/// for clicks with no CDDA key).
fn menu_action_input(id: &str) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Text;
    input.text = Some(format!("menu-action:{id}"));
    input.pressed = true;
    input
}

/// Resolve a click in a live Blitz menu document to the
/// sim inputs it sends (slice 8), from the payload alone:
/// - an element with `action_keys` sends those keys, in
///   order (verb buttons Enter+hotkey, Craft Enter,
///   favourite `*`);
/// - an element with a `grid_row` (Options) sends the
///   synthesised grid click, as `menu_click_input` did;
/// - anything else (tabs, headings/toggles, rows, body
///   parts, can-craft, favourite stars, requirements
///   close/backdrop) sends `menu-action:<id>`;
/// - Examine and the requirements panel are inert:
///   `Some(vec![])` — the click is consumed, no input;
/// - search boxes send `menu-action:inv-search` /
///   `menu-action:craft-search`, NOT the `/` key: the
///   engine cannot know whether filter entry is already
///   open, and `/` while editing types `/` into the
///   filter (checked in the sim: sel/craft edit handlers
///   take printable keys as text). The sim does not yet
///   dispatch those two ids — a named sim-lane follow-up
///   (dispatch them to open filter entry when not
///   editing), not guessed at here.
/// Right-click (`button` 2) on an Inventory row is the
/// row's action + Enter (mockup 01: right-click =
/// actions); every other right-click returns `None` so
/// the caller's grid right-button path (back out, as
/// Escape) stands. `None` also = hit no known element:
/// the click is the menu's, never a camera drag.
pub fn menu_click_inputs(
    doc: &mut HtmlDocument,
    view: &MenuViewT,
    x: f32,
    y: f32,
    button: u8,
) -> Option<Vec<InputT>> {
    let id = element_at_point_in(doc, view, x, y)?;
    // The match-count span lives inside the search box.
    let id = match id.as_str() {
        "inv-match-count" => "inv-search".to_string(),
        "craft-match-count" => "craft-search".to_string(),
        "sel-match-count" => "sel-search".to_string(),
        _ => id,
    };
    let element = payload_elements(view)
        .into_iter()
        .find(|el| pstr(&el.id) == id);
    if button == 2 {
        // M9 Minesweeper: right-click a board cell flags
        // it (mockup 25) instead of backing out.
        if view.menu_id.as_deref() == Some("minigame") {
            if let Some(rest) = id.strip_prefix("game-cell-") {
                return Some(vec![menu_action_input(&format!(
                    "game-flag-{rest}"
                ))]);
            }
        }
        let is_inventory_row = view.menu_id.as_deref() == Some("inventory")
            && view
                .rows
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|row| row.kind == MenuRowKind::Row && pstr(&row.id) == id);
        if !is_inventory_row {
            return None;
        }
        return Some(vec![menu_action_input(&id), enter_input()]);
    }
    if button != 0 {
        return None;
    }
    // F1 E3 shell: inert-consumed until the peer publishes the
    // real menu (no keys, no menu-action traffic).
    if view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "shell")
    {
        return Some(Vec::new());
    }
    if id == "verb-examine" || id == "craft-req-menu" {
        // Inert by design (the detail pane IS the
        // examination; the requirements panel is modal and
        // swallows its clicks) — consumed, no input.
        return Some(Vec::new());
    }
    if let Some(element) = element {
        let keys = element.action_keys.as_deref().unwrap_or(&[]);
        if !keys.is_empty() {
            // M2: verb buttons carry [Enter, hotkey]; when
            // detail verbs are already focused, Enter would
            // execute the first verb — send hotkey only.
            let focused = view
                .flags
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|f| f == "verbs-focused");
            let keys = if focused && keys.len() > 1 && keys[0] == 0x1002 {
                &keys[1..]
            } else {
                keys
            };
            return Some(keys.iter().map(|&code| key_code_input(code)).collect());
        }
        if element.grid_row >= 0 && view.cell_w > 0 && view.cell_h > 0 {
            let px = 5 * view.cell_w as i32;
            let py = element.grid_row * view.cell_h as i32 + view.cell_h as i32 / 2;
            return Some(vec![mouse_input(px, py)]);
        }
    }
    Some(vec![menu_action_input(&id)])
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
pub fn inventory_hit_at_point(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<InventoryHit> {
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
                (target + INVENTORY_TABS.len() - world.ui.inventory_tab()) % INVENTORY_TABS.len();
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
            if !world.ui.uni_verbs_focused() {
                world.apply_input(reg, &enter_input());
            }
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
    // Slice 8b: delegate through the sim payload builder
    // so the in-process and live-loop documents are
    // byte-identical by construction.
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.transfer_menu_view(&view))
}

/// Modern selector document (Pickup / Drop / DropAdjacent /
/// VerbSelect, mockup 06): search + match count, Mark all,
/// quantity prompt, collapsible category sections, checkbox
/// rows (no invlet letters), detail/actions pane. Built
/// from the same display model the grid fallback mirrors.
pub fn selector_html(world: &mut World, reg: &DefRegistry) -> String {
    // Pickup/Drop/DropAdjacent in Modern are the FO4
    // transfer screen; VerbSelect keeps mockup 06.
    // Slice 8b: delegate through the payload builders.
    if world.ui.is_transfer() {
        return transfer_html(world, reg);
    }
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.selector_menu_view(&view))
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
    menu_view_html(&world.ui.item_action_menu_view(&view))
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
        "tr-cat-right-next" => return Some(SelectorHit::TransferCategory(TransferSide::Ground, 1)),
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

pub fn selector_hit_at(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<SelectorHit> {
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
    menu_view_html(&world.ui.palette_menu_view())
}

pub fn build_palette_document(world: &World, width: u32, height: u32) -> HtmlDocument {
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

/// Capture staging: transfer screen on the rock pile,
/// amount popup opened, amount lowered to 3 of 5. The
/// popup opens through the same call the mouse path uses
/// (`SelectorHit::AmountOption`): keyboard = CDDA only
/// (Joey 2026-12-09), so there is no amount key — the
/// old staging sent "a--" and silently captured the
/// plain transfer screen. The '-' stepper keys are the
/// popup's own CDDA prompt keys.
pub fn open_transfer_amount_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_pickup_world(defs_path, scene_path)?;
    let view = world.ui_view(&reg);
    if !world.ui.open_transfer_prompt(&view) {
        return Err("staging did not open the transfer amount popup".to_string());
    }
    for c in "--".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    match world.ui.transfer_prompt() {
        Some(prompt) if prompt.qty == 3 && prompt.count == 5 => Ok((world, reg)),
        Some(prompt) => Err(format!(
            "staging left amount at {} of {}, expected 3 of 5",
            prompt.qty, prompt.count
        )),
        None => Err("staging closed the transfer amount popup".to_string()),
    }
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
        (-1, -1, "↖"),
        (0, -1, "↑"),
        (1, -1, "↗"),
        (-1, 0, "←"),
        (0, 0, "·"),
        (1, 0, "→"),
        (-1, 1, "↙"),
        (0, 1, "↓"),
        (1, 1, "↘"),
    ];
    let mut out = String::from(r#"<div class="rem-pad">"#);
    for row in 0..3 {
        out.push_str(r#"<div class="rem-pad-row">"#);
        for (dx, dy, glyph) in &cells[row * 3..row * 3 + 3] {
            if *dx == 0 && *dy == 0 {
                out.push_str(&format!(
                    r#"<div class="rem-pad-btn rem-dim">{glyph}</div>"#
                ));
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
    menu_view_html(&world.ui.look_menu_view(&view))
}

pub fn build_look_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&look_html(world, reg), w, h)
}

/// Extended description: plain clickable tabs, tab text.
pub fn extended_desc_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.extended_desc_menu_view(&view))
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
    menu_view_html(&world.ui.wait_menu_view(&view))
}

pub fn build_wait_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&wait_html(world, reg), w, h)
}

/// Message log: search box over the filtered, coalesced,
/// timestamped messages; scroll buttons; Esc back.
pub fn log_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.log_menu_view(&view))
}

pub fn build_log_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&log_html(world, reg), w, h)
}

/// M1 Help: search + context tabs + detail pane.
pub fn help_html(world: &World, _reg: &DefRegistry) -> String {
    menu_view_html(&world.ui.help_menu_view())
}

pub fn build_help_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&help_html(world, reg), w, h)
}

/// M1 List items: search + tabs + distance columns +
/// detail pane.
pub fn list_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.list_menu_view(&view))
}

pub fn build_list_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&list_html(world, reg), w, h)
}

/// M3 Bionics: search + tabs + sections + detail.
pub fn bionics_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.bionics_menu_view(&view))
}

pub fn build_bionics_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&bionics_html(world, reg), w, h)
}

/// M3 Mutations: search + tabs + sections + detail.
pub fn mutations_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.mutations_menu_view(&view))
}

pub fn build_mutations_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&mutations_html(world, reg), w, h)
}

/// M3 Medical/body: tabs + HP bars + detail/treatment.
pub fn medical_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.medical_menu_view(&view))
}

pub fn build_medical_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&medical_html(world, reg), w, h)
}

/// M4 Construction: search + category tabs + sections.
pub fn construction_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.construction_menu_view(&view))
}

pub fn build_construction_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&construction_html(world, reg), w, h)
}

/// M4 Zones: tabs + list + footprint + detail.
pub fn zones_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.zones_menu_view(&view))
}

/// M5 Zones with the footprint sprites composited.
pub fn zones_html_with_atlas(
    world: &World,
    reg: &DefRegistry,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    let view = world.ui_view(reg);
    menu_view_html_with_atlas(&world.ui.zones_menu_view(&view), atlas)
}

/// M5 Overmap: tabs + MenuGrid + detail/panels.
pub fn overmap_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.overmap_menu_view(&view))
}

/// M5 Overmap with UltiCa sprites composited.
pub fn overmap_html_with_atlas(
    world: &World,
    reg: &DefRegistry,
    atlas: Option<&billboard::atlas::SpriteAtlas>,
) -> String {
    let view = world.ui_view(reg);
    menu_view_html_with_atlas(&world.ui.overmap_menu_view(&view), atlas)
}

pub fn build_overmap_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&overmap_html(world, reg), w, h)
}

/// M6 Missions: tabs + search + detail.
pub fn missions_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.missions_menu_view(&view))
}

pub fn build_missions_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&missions_html(world, reg), w, h)
}

/// M6 Factions: five tabs + search + standing detail.
pub fn factions_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.factions_menu_view(&view))
}

pub fn build_factions_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&factions_html(world, reg), w, h)
}

/// M6 Chat menu.
pub fn chat_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.chat_menu_view(&view))
}

/// M6 NPC dialogue: speech + responses + side panel.
pub fn dialogue_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.dialogue_menu_view(&view))
}

pub fn build_dialogue_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&dialogue_html(world, reg), w, h)
}

/// M6 Trade: two panes + Classic balance detail. The
/// builder ensures marks, so it takes `&mut World`.
pub fn trade_html(world: &mut World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.trade_menu_view(&view))
}

pub fn build_trade_document(world: &mut World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&trade_html(world, reg), w, h)
}

/// M6 examine-NPC menu.
pub fn npc_menu_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.npc_menu_menu_view(&view))
}

/// M7 Managers hub: five tabs + search + detail editor.
pub fn managers_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.managers_menu_view(&view))
}

pub fn build_managers_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&managers_html(world, reg), w, h)
}

/// M7 Diary: Diary/Scores/Kills tabs + entry detail.
pub fn diary_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.diary_menu_view(&view))
}

pub fn build_diary_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&diary_html(world, reg), w, h)
}

/// M8 Chargen: step tabs + points + steppers.
pub fn chargen_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.chargen_menu_view(&view))
}

pub fn build_chargen_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&chargen_html(world, reg), w, h)
}

/// M8 Worldgen: category tabs + option steppers.
pub fn worldgen_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.worldgen_menu_view(&view))
}

pub fn build_worldgen_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&worldgen_html(world, reg), w, h)
}

pub fn build_zones_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
    build_remaining_document(&zones_html(world, reg), w, h)
}



/// Main menu: same tabs/sub-items/text as Classic,
/// mouse-first; Settings > Options reaches Options.
/// Other entries stay display-only, as the sim models
/// them (no invented New Game/Load/Quit execution).
pub fn main_menu_html(world: &World, reg: &DefRegistry) -> String {
    let view = world.ui_view(reg);
    menu_view_html(&world.ui.main_menu_menu_view(&view))
}

pub fn build_main_menu_document(world: &World, reg: &DefRegistry, w: u32, h: u32) -> HtmlDocument {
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

/// Capture staging (M1): Modern Help, searched for
/// "drop" so the match rows + detail pane show real
/// filtered content (mockup 12 shape).
pub fn open_help_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in "?/drop".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Help {
        return Err("staging did not leave Help open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M1): Modern List items on the Both
/// tab with the cursor entry examined (mockup 11
/// shape); the Both tab goes through the real
/// menu-action path, examine through its key.
pub fn open_list_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('V'));
    let mut both = InputT::default();
    both.kind = InputKind::Text;
    both.text = Some("menu-action:list-tab-both".to_string());
    both.pressed = true;
    world.apply_input(&reg, &both);
    world.apply_input(&reg, &key_input('e'));
    if world.ui_state() != sim::ui::UiState::ListItems {
        return Err("staging did not leave ListItems open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M3): Modern Bionics with real defs
/// seeded (toggled ADS activated through Enter, passive
/// storage, fueled battery system + carried batteries,
/// faulty Taste Fouler), power partially spent.
pub fn open_bionics_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for id in [
        "bio_ads",
        "bio_adrenaline",
        "bio_batteries",
        "bio_power_storage",
        "bio_faulty_grossfood",
    ] {
        world.add_player_bionic(id);
    }
    world.set_player_power(6_500, 10_000);
    let battery = reg.id_of(sim::defs::Kind::Item, "battery");
    for _ in 0..3 {
        world.carried_add(battery);
    }
    world.apply_input(&reg, &key_input('p'));
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Bionics {
        return Err("staging did not leave Bionics open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M3): Modern Mutations with real
/// traits seeded (activatable photophore selected,
/// powered night vision, passive tough, negative
/// near-sighted).
pub fn open_mutations_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for id in ["BIOLUM1", "NIGHTVISION", "TOUGH", "MYOPIC"] {
        world.add_player_trait(id);
    }
    world.player_traits[1].powered = true;
    world.apply_input(&reg, &key_input('['));
    if world.ui_state() != sim::ui::UiState::Mutations {
        return Err("staging did not leave Mutations open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M3): Modern Medical on the Body tab
/// (`{`): varied part HP, a bleed effect, worn Kevlar,
/// carried bandages + disinfectant for the treatment
/// buttons, torso selected.
pub fn open_medical_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.player_parts = [82, 40, 100, 64, 78, 100];
    world.player_vitals.pain = 12;
    world.add_player_effect(sim::world::EffectEntry {
        id: "bleed".to_string(),
        name: "bleed".to_string(),
        intensity: 3,
        duration_seconds: None,
    });
    let kevlar = reg.id_of(sim::defs::Kind::Item, "kevlar");
    world.carried_add(kevlar);
    world.set_worn(kevlar, true);
    for id in ["bandages", "disinfectant"] {
        world.carried_add(reg.id_of(sim::defs::Kind::Item, id));
    }
    world.apply_input(&reg, &key_input('{'));
    if world.ui_state() != sim::ui::UiState::BodyStatus {
        return Err("staging did not leave BodyStatus open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M4): Modern Construction searched
/// for "chair" with a carried chair_wood, so CAN BUILD
/// NOW + MISSING sections and the requirements detail
/// show real evaluated state (mockup 09 shape).
pub fn open_construction_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.carried_add(reg.id_of(sim::defs::Kind::Item, "chair_wood"));
    for c in "*/chair".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Construction {
        return Err("staging did not leave Construction open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M4): Modern Zones with two real zones
/// created through the manager flow (No Auto Pickup rect
/// east of the player, personal Loot: Ammo), footprint
/// preview + detail buttons up (mockup 10 shape).
pub fn open_zones_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in "Ya/No Auto Pickup".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input()); // commit picker filter
    world.apply_input(&reg, &enter_input()); // pick type
    world.apply_input(&reg, &enter_input()); // name
    world.apply_input(&reg, &enter_input()); // first point
    for c in "llj".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input()); // second point
    for c in "p/Loot: Ammo".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &key_input('l'));
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Zones {
        return Err("staging did not leave Zones open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M5): Modern Overmap with a danger
/// note + destination marker placed through the Classic
/// key paths, cursor back on the player, zoomed in one
/// step (mockup 01 shape: sprite grid, cursor detail,
/// legend/overlays). Loads the city scene (6x6 explored
/// omt) beside the given scene: parity_lab is a single
/// omt, so its overmap is one explored cell in a field
/// of unexplored glyphs.
pub fn open_overmap_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let city = scene_path.with_file_name("city.toml");
    let scene = sim::Scene::load_file(&city).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    // Cursor north into the explored block first (the
    // player starts on its south edge), then note/danger
    // east, destination further east, cursor back west.
    for c in "mkllNdanger".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    for c in "R1".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    for c in "llWhhhhz".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Overmap {
        return Err("staging did not leave Overmap open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M6): Modern Missions, empty (fresh
/// world) or populated with real bounded missions seeded
/// through `add_mission` (active tracked + completed),
/// mockup 03 shape.
pub fn open_missions_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    populated: bool,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    if populated {
        world.add_mission(sim::missions::MissionSpec {
            name: "A bite to eat".to_string(),
            description: "Bring me a cracker and I will trade you apples for it."
                .to_string(),
            origin: "Mara Voss".to_string(),
            faction: "free_merchants".to_string(),
            target: "crackers x1".to_string(),
            reward: "apple x2".to_string(),
            deadline_turn: Some(world.game_turn + 86_400),
            ..Default::default()
        });
        let done = world.add_mission(sim::missions::MissionSpec {
            name: "Old errand".to_string(),
            origin: "Mara Voss".to_string(),
            ..Default::default()
        });
        world.complete_mission(done);
    }
    world.apply_input(&reg, &key_input('M'));
    if populated {
        world.apply_input(&reg, &enter_input()); // track objective
    }
    if world.ui_state() != sim::ui::UiState::Missions {
        return Err("staging did not leave Missions open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M6): Modern Factions on Other
/// Factions with Free Merchants marked known (real
/// faction state) beside the seeded Prisoners, mockup
/// 04 shape.
pub fn open_factions_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.set_faction_known("free_merchants", true);
    for c in "#ll".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Factions {
        return Err("staging did not leave Factions open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M6): Modern NPC dialogue with Mara
/// Voss (npc_lab beside the given scene), greeting topic
/// up — Trade/Ask/Follow live, Wait/Give grey (mockup
/// 22 shape).
pub fn open_dialogue_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let npc_lab = scene_path.with_file_name("npc_lab.toml");
    let scene = sim::Scene::load_file(&npc_lab).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in "Ct".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    if world.ui_state() != sim::ui::UiState::Dialogue {
        return Err("staging did not leave Dialogue open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M6): Modern Trade with Mara Voss,
/// an apple marked on her pane so the Classic balance
/// shows a debt.
pub fn open_trade_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_dialogue_world(defs_path, scene_path)?;
    world.apply_input(&reg, &key_input('d')); // Care to trade?
    world.apply_input(&reg, &key_input('l')); // mark first NPC row
    if world.ui_state() != sim::ui::UiState::Trade {
        return Err("staging did not leave Trade open".to_string());
    }
    Ok((world, reg))
}


/// Capture staging (M7): Modern managers hub. Default
/// tab Auto-pickup populated through the Classic add
/// keys (bandage/9x19mm pick up, rock ignore — mockup
/// 13 shape); `safemode` lands on the Safemode tab
/// with the default ruleset added (~).
pub fn open_managers_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    safemode: bool,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    // Palette entry, as a player reaches it in Modern.
    world.apply_input(&reg, &key_code_input(0x1101 + 3));
    for c in "auto pickup".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::AutoPickup {
        return Err("staging did not leave AutoPickup open".to_string());
    }
    if safemode {
        // Hub tab click, then the default ruleset key.
        let mut input = InputT::default();
        input.kind = InputKind::Text;
        input.text = Some("menu-action:mgr-tab-safemode".to_string());
        input.pressed = true;
        world.apply_input(&reg, &input);
        world.apply_input(&reg, &key_input('~'));
        if world.ui_state() != sim::ui::UiState::Safemode {
            return Err("staging did not leave Safemode open".to_string());
        }
        return Ok((world, reg));
    }
    for rule in ["bandage", "9x19mm ammo", "rock"] {
        world.apply_input(&reg, &key_input('a'));
        for c in rule.chars() {
            world.apply_input(&reg, &key_input(c));
        }
        world.apply_input(&reg, &enter_input());
    }
    // rock -> ignore (column Enter), cursor back to top.
    world.apply_input(&reg, &key_input('l'));
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &key_input('h'));
    world.apply_input(&reg, &key_input('k'));
    world.apply_input(&reg, &key_input('k'));
    Ok((world, reg))
}

/// Capture staging (M7): Modern Diary with one real
/// page written through the Classic n/Enter edit keys
/// (mockup 14 populated shape).
pub fn open_diary_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input(')'));
    world.apply_input(&reg, &key_input('n'));
    world.apply_input(&reg, &enter_input());
    for c in "Woke up in the shelter. Found a hammer and a backpack.".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Diary {
        return Err("staging did not leave Diary open".to_string());
    }
    Ok((world, reg))
}


/// Capture staging (M8): Modern chargen on the Stats
/// or Traits step, reached through the MainMenu New
/// Game click path (menu-action item, worldgen Create
/// confirm, step tab click, stat steppers for the
/// mockup-20 shape).
pub fn open_chargen_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    step: &str,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let mut scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    let action = |world: &mut World, id: &str| {
        let mut input = InputT::default();
        input.kind = InputKind::Text;
        input.text = Some(format!("menu-action:{id}"));
        input.pressed = true;
        world.apply_input(&reg, &input);
    };
    world.apply_input(&reg, &key_input('n'));
    action(&mut world, "rem-menu-item-0");
    action(&mut world, "wg-create");
    action(&mut world, "wg-confirm-yes");
    if world.ui_state() != sim::ui::UiState::CharGen {
        return Err("staging did not leave CharGen open".to_string());
    }
    action(&mut world, &format!("cg-step-{step}"));
    if step == "stats" {
        action(&mut world, "cg-stat-0-plus");
        action(&mut world, "cg-stat-0-plus");
        action(&mut world, "cg-stat-1-plus");
        action(&mut world, "cg-stat-1-plus");
    }
    Ok((world, reg))
}

/// Capture staging (M8): Modern worldgen on the
/// Monsters tab (advanced options + steppers, mockup
/// 21 shape), via the MainMenu World click path.
pub fn open_worldgen_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let mut scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    let action = |world: &mut World, id: &str| {
        let mut input = InputT::default();
        input.kind = InputKind::Text;
        input.text = Some(format!("menu-action:{id}"));
        input.pressed = true;
        world.apply_input(&reg, &input);
    };
    world.apply_input(&reg, &key_input('w'));
    action(&mut world, "rem-menu-item-0");
    if world.ui_state() != sim::ui::UiState::WorldGen {
        return Err("staging did not leave WorldGen open".to_string());
    }
    action(&mut world, "wg-slider-0-plus");
    action(&mut world, "wg-tab-monsters");
    if world.ui_state() != sim::ui::UiState::WorldGenOptions {
        return Err("staging did not leave advanced options open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging (M4): Modern two-source mode with the
/// Adjacent source live on the right pane (surrounding
/// stacks), or the Vehicle source clicked so its Classic
/// refusal notice shows (mockup 27b shape).
pub fn open_two_source_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
    vehicle: bool,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('/'));
    world.apply_input(&reg, &key_input('l')); // focus right pane
    let mut input = InputT::default();
    input.kind = InputKind::Text;
    input.text = Some(
        if vehicle {
            "menu-action:uni-adv-src-vehicle"
        } else {
            "menu-action:uni-adv-src-adjacent"
        }
        .to_string(),
    );
    input.pressed = true;
    world.apply_input(&reg, &input);
    if world.ui_state() != sim::ui::UiState::AdvancedInventory {
        return Err("staging did not leave two-source open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern main menu (Settings tab).
pub fn open_main_menu_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let mut scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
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
// Slice 9 — right-click contextual dropdown in Blitz.
// Tile-name header, one button per valid action (the sim's
// valid-actions query), panel at the click anchor. Clicking
// an entry executes through the same sim path as its key /
// menu equivalent; click elsewhere or Esc closes, no turn.
// Mouse-first, no key letters; j/k + Enter also work in the
// sim state (CDDA menu navigation). Global style only.
// ---------------------------------------------------------------------

pub const CONTEXT_CSS: &str = include_str!("../assets/menus/context.css");

pub fn context_html(world: &World, _reg: &DefRegistry) -> String {
    menu_view_html(&world.ui.context_menu_view())
}

pub fn build_context_document(
    world: &World,
    reg: &DefRegistry,
    w: u32,
    h: u32,
) -> HtmlDocument {
    build_remaining_document(&context_html(world, reg), w, h)
}

pub fn context_hit_at(doc: &mut HtmlDocument, x: f32, y: f32) -> Option<usize> {
    doc.set_hover_to(x, y);
    let mut node = doc.hit(x, y)?.node_id;
    for _ in 0..6 {
        let current = doc.get_node(node)?;
        if let Some(id) = current.attr("id".into()) {
            if let Some(rest) = id.strip_prefix("ctx-") {
                return rest.parse().ok();
            }
        }
        node = current.parent_node()?.id;
    }
    None
}

/// Forward a dropdown click: an entry executes through the
/// sim's tile-action path; a click hitting no entry closes
/// the dropdown (Esc's path), no turn either way.
pub fn forward_context_click(
    world: &mut World,
    reg: &DefRegistry,
    doc: &mut HtmlDocument,
    x: f32,
    y: f32,
    button: u8,
) -> Option<usize> {
    if button != 0 {
        return None;
    }
    match context_hit_at(doc, x, y) {
        Some(idx) => {
            world.execute_context_entry(reg, idx);
            Some(idx)
        }
        None => {
            world.apply_input(reg, &key_code_input(0x1001));
            None
        }
    }
}

/// Capture staging: Modern dropdown on the hammer pile
/// (wield the Glock first so Fire at joins the entries).
pub fn open_context_world(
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
    // The live right-click flow: button-2 anchor + pick.
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = 500;
    input.mouse_y = 320;
    input.button = 2;
    input.pressed = true;
    world.apply_input(&reg, &input);
    let mut pick = proto::PickResultT::default();
    pick.request_id = 1;
    pick.hit = true;
    pick.pos = Some(proto::Vec3iT { x: 7, y: 8, z: 0 });
    world.apply_pick_result(&reg, &pick);
    if world.ui_state() != sim::ui::UiState::ContextMenu {
        return Err("staging did not leave the dropdown open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern verb selector (wield, `w`).
pub fn open_selector_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('w'));
    if world.ui_state() != sim::ui::UiState::VerbSelect {
        return Err("staging did not leave VerbSelect open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern item-action menu (Inventory,
/// Enter on the cursor item).
pub fn open_item_action_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_inventory_world(defs_path, scene_path)?;
    world.apply_input(&reg, &enter_input());
    // M2: Enter focuses detail verbs on the unified
    // screen (no separate ItemAction state in Modern).
    if world.ui_state() != sim::ui::UiState::Inventory || !world.ui.uni_verbs_focused() {
        return Err("staging did not leave unified verbs focused".to_string());
    }
    Ok((world, reg))
}

/// M2 capture staging: unified browse with a damaged
/// repairable t-shirt (durability/properties/repair
/// visible), sewing kit + patches carried, tailor skill.
pub fn open_inventory_repair_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    let tshirt = reg.id_of(sim::Kind::Item, "tshirt");
    world.carried_add(reg.id_of(sim::Kind::Item, "sewing_kit"));
    world.carried_add(reg.id_of(sim::Kind::Item, "cotton_patchwork"));
    world.carried_add(reg.id_of(sim::Kind::Item, "cotton_patchwork"));
    world.set_item_damage(tshirt, 2000);
    world.set_player_skill("tailor", 10);
    world.apply_input(&reg, &key_input('i'));
    for c in "/t-shirt".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    if world.ui_state() != sim::ui::UiState::Inventory {
        return Err(format!("staging did not leave Inventory open: {:?}", world.ui_state()));
    }
    Ok((world, reg))
}

/// M2 capture staging: crafting batch x3 + related panel.
/// M2b capture staging: Equipment switch state (mockup 29
/// fixture gear, real defs): worn dress shirt / Kevlar vest
/// (61%) / backpack / jeans / sneakers, stone hammer
/// wielded, leather vest + trenchcoat candidates, Kevlar
/// clicked so the switch panel + repair button show.
pub fn open_equipment_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    let id = |s: &str| reg.id_of(sim::Kind::Item, s);
    for s in [
        "kevlar", "vest_leather", "trenchcoat", "jeans", "sneakers",
        "dress_shirt", "primitive_hammer", "crowbar", "sewing_kit",
        "nylon",
    ] {
        world.carried_add(id(s));
    }
    world.carried_add(id("nylon"));
    for s in ["dress_shirt", "kevlar", "backpack", "jeans", "sneakers"] {
        world.set_worn(id(s), true);
    }
    world.set_wielded(Some(id("primitive_hammer")));
    world.set_item_damage(id("kevlar"), 1560);
    world.set_item_damage(id("sneakers"), 2120);
    world.set_player_skill("tailor", 10);
    // Entry through the real path: inventory Worn source ->
    // Equipment button, then click the worn Kevlar vest.
    world.apply_input(&reg, &key_input('i'));
    world.apply_input(&reg, &menu_action_input("uni-src-worn"));
    world.apply_input(&reg, &menu_action_input("uni-equipment"));
    let kevlar_src = world
        .carried_items()
        .iter()
        .position(|&(i, _)| i == id("kevlar"))
        .ok_or("kevlar not carried")?;
    world.apply_input(
        &reg,
        &menu_action_input(&format!("eq-item-torso-{kevlar_src}")),
    );
    if world.ui_state() != sim::ui::UiState::Equipment {
        return Err(format!(
            "staging did not leave Equipment open: {:?}",
            world.ui_state()
        ));
    }
    Ok((world, reg))
}

/// M2b capture staging: Equipment empty-slot state
/// (mockup 29b): same gear plus head candidates, Head
/// slot clicked so the equip panel shows.
pub fn open_equipment_empty_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_equipment_world(defs_path, scene_path)?;
    for s in ["helmet_motor", "hat_hard", "hat_wool", "hat_ball"] {
        let item = reg.id_of(sim::Kind::Item, s);
        if item != 0 {
            world.carried_add(item);
        }
    }
    world.apply_input(&reg, &menu_action_input("eq-slot-head"));
    if world.ui_state() != sim::ui::UiState::Equipment {
        return Err("staging did not leave Equipment open".to_string());
    }
    Ok((world, reg))
}

pub fn open_crafting_batch_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_crafting_world(defs_path, scene_path)?;
    world.apply_input(&reg, &key_input('b'));
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &key_input('j'));
    if world.ui_state() != sim::ui::UiState::Crafting || world.ui.craft_batch_size() != 3 {
        return Err("staging did not leave batch x3 open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern extended description (look
/// panel, `e`).
pub fn open_extended_desc_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let (mut world, reg) = open_look_world(defs_path, scene_path)?;
    world.apply_input(&reg, &key_input('e'));
    if world.ui_state() != sim::ui::UiState::ExtendedDesc {
        return Err("staging did not leave ExtendedDesc open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern wait picker (`|`).
pub fn open_wait_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('|'));
    if world.ui_state() != sim::ui::UiState::WaitMenu {
        return Err("staging did not leave WaitMenu open".to_string());
    }
    Ok((world, reg))
}

/// Capture staging: Modern message log (pick up the
/// hammer first so the log has a real entry, then `P`).
pub fn open_log_world(
    defs_path: &std::path::Path,
    scene_path: &std::path::Path,
) -> Result<(World, DefRegistry), String> {
    let reg = DefRegistry::load(defs_path).map_err(|e| format!("defs load: {e}"))?;
    let scene = sim::Scene::load_file(scene_path).map_err(|e| format!("scene load: {e}"))?;
    let mut world = World::from_scene(&reg, &scene).map_err(|e| format!("world: {e}"))?;
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in "hg".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &key_code_input(0x1001)); // KEY_ESCAPE
    world.apply_input(&reg, &key_input('P'));
    if world.ui_state() != sim::ui::UiState::MessageLog {
        return Err("staging did not leave MessageLog open".to_string());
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
pub const BLITZ_TEXTURE_SRGB_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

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
            texture_binding_view_dimension: None,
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
    pub fn render(&mut self, doc: &mut HtmlDocument) -> Result<&wgpu::TextureView, String> {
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
