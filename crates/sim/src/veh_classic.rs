//! Vehicle editing slice 3: the Classic CDDA-exact
//! screen (plan 2026-12-14 §2.8), rendering the shared
//! `VehEditView` into the sim cell grid. Layout, pane
//! geometry, mode bar, and scroll hints mirror 0.I-1
//! `veh_interact.cpp` (allocate_windows / display_grid /
//! display_mode / display_veh / display_overview /
//! display_list / display_details / display_name /
//! display_stats) and `vehicle_display.cpp`
//! (print_part_list / print_vparts_descs), read at build
//! time. Kept in its own module so ui.rs carries only the
//! dispatch call (merge containment vs the classic-menus
//! lane).
//!
//! Declared deviations / gaps (never faked):
//! - Diagram glyphs: the displayed part's variant symbol
//!   (shape slice imported variants[].symbols; upstream
//!   get_symbol_curses(0_degrees, broken)). Colour
//!   is the def's imported CDDA colour name; broken
//!   parts use dark gray (broken_color not imported).
//! - Displayed-part choice approximates z_order by
//!   location priority (see veh_edit::build_view).
//! - Stats pane: upstream speed/acceleration/mass/drag/
//!   offroad/draft and engine-kW/battery-W headers need
//!   the power/mass model (not imported); the pane shows
//!   the honest subset in upstream's slot order (status
//!   band is upstream count_durability verbatim).
//! - Parts list colours names by upstream damage bands
//!   (plan §2.8 HP visibility; print_part_list itself is
//!   flat light_gray) and appends hp/durability.
//! - Name line omits the owner faction (no ownership
//!   model); Interior/Exterior tag omitted (no inside
//!   model); details window omits damage-mod/weight/
//!   epower/battery-capacity (not imported).
//! - Confirm mode is slice 2's requirement summary
//!   seated in upstream's msg pane + details window
//!   (upstream confirms inside its choose-part sub-loops;
//!   verb semantics are frozen).

use crate::ui::{
    CellGrid, COL_BG, COL_BLUE, COL_BROWN, COL_CYAN, COL_DIM, COL_FG, COL_GREEN, COL_HILITE_BG,
    COL_LIGHT_BLUE, COL_LIGHT_CYAN, COL_LIGHT_GRAY, COL_LIGHT_GREEN, COL_LIGHT_RED, COL_PINK,
    COL_RED, COL_WHITE, COL_YELLOW,
};
use crate::veh_edit::{
    CantDoReason, ConfirmSummary, InstallCandidate, VehEditMode, VehEditView, INSTALL_TABS,
};

const COL_MAGENTA: [u8; 4] = [220, 110, 220, 255];
const COL_DARK_GREEN: [u8; 4] = [60, 160, 60, 255];
const COL_BLACK: [u8; 4] = [40, 40, 48, 255];

/// CDDA colour name -> sim palette (approximation of the
/// curses palette, as elsewhere in ui.rs). Compound
/// fg_bg names take the foreground token; `black_*`
/// (black on colour upstream) takes the colour so the
/// glyph stays visible on the panel bg — declared.
pub fn cdda_color(name: Option<&str>) -> [u8; 4] {
    let Some(name) = name else { return COL_LIGHT_GRAY };
    let token = if let Some(rest) = name.strip_prefix("black_") {
        rest
    } else if let Some((fg, _)) = name.split_once('_') {
        // dark_gray / light_* are single colours, not fg_bg.
        if name.starts_with("dark_") || name.starts_with("light_") {
            name
        } else {
            fg
        }
    } else {
        name
    };
    match token {
        "black" => COL_BLACK,
        "blue" => COL_BLUE,
        "brown" => COL_BROWN,
        "cyan" => COL_CYAN,
        "dark_gray" => COL_DIM,
        "green" => COL_GREEN,
        "light_blue" => COL_LIGHT_BLUE,
        "light_cyan" => COL_LIGHT_CYAN,
        "light_gray" => COL_LIGHT_GRAY,
        "light_green" => COL_LIGHT_GREEN,
        "light_red" => COL_LIGHT_RED,
        "magenta" | "pink" => COL_PINK,
        "red" => COL_RED,
        "white" => COL_WHITE,
        "yellow" => COL_YELLOW,
        _ => COL_LIGHT_GRAY,
    }
}

/// Upstream count_durability bands, per part.
fn condition_color(hp: i32, durability: i32) -> [u8; 4] {
    if hp <= 0 {
        return COL_DIM;
    }
    let pct = if durability > 0 {
        100 * (durability - hp).max(0) / durability
    } else {
        0
    };
    if pct < 5 {
        COL_LIGHT_GREEN
    } else if pct < 33 {
        COL_YELLOW
    } else if pct < 66 {
        COL_MAGENTA
    } else {
        COL_RED
    }
}

fn status_color(text: &str) -> [u8; 4] {
    match text {
        "like new" => COL_LIGHT_GREEN,
        "dented" => COL_YELLOW,
        "battered" => COL_MAGENTA,
        "wrecked" => COL_RED,
        _ => COL_DIM,
    }
}

/// Pane geometry, upstream allocate_windows with
/// TERMX/TERMY = grid cols/rows, stats_h = 8.
struct Geom {
    grid_w: usize,
    page_size: usize,
    pane_w: usize,
    disp_w: usize,
    disp_h: usize,
    parts_h: usize,
    pane_y: usize,
    list_x: usize,
    msg_x: usize,
    name_y: usize,
    stats_y: usize,
}

fn geom(cols: usize, rows: usize) -> Option<Geom> {
    if cols < 60 || rows < 24 {
        return None;
    }
    let grid_w = cols - 2;
    let grid_h = rows - 2;
    let page_size = grid_h.saturating_sub(1 + 8 + 1 + 2);
    let pane_w = grid_w / 3 - 1;
    let disp_w = grid_w - pane_w * 2 - 2;
    let disp_h = page_size * 45 / 100;
    let parts_h = page_size - disp_h;
    let pane_y = 3;
    let list_x = 1 + disp_w + 1;
    let msg_x = list_x + pane_w + 1;
    let name_y = pane_y + page_size + 1;
    Some(Geom {
        grid_w,
        page_size,
        pane_w,
        disp_w,
        disp_h,
        parts_h,
        pane_y,
        list_x,
        msg_x,
        name_y,
        stats_y: name_y + 1,
    })
}

fn clip(g: &mut CellGrid, x: usize, y: usize, w: usize, s: &str, fg: [u8; 4], bg: [u8; 4]) {
    let t: String = s.chars().take(w).collect();
    g.text(x, y, &t, fg, bg);
}

fn right(g: &mut CellGrid, x_end: usize, y: usize, s: &str, fg: [u8; 4], bg: [u8; 4]) {
    let w = s.chars().count();
    if x_end >= w {
        g.text(x_end - w, y, s, fg, bg);
    }
}

fn wrap(s: &str, w: usize) -> Vec<String> {
    if w == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if line.is_empty() {
                line = word.to_string();
            } else if line.chars().count() + 1 + word.chars().count() <= w {
                line.push(' ');
                line.push_str(word);
            } else {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            }
            while line.chars().count() > w {
                let head: String = line.chars().take(w).collect();
                out.push(head);
                line = line.chars().skip(w).collect();
            }
        }
        out.push(line);
    }
    out
}

/// A coloured msg-pane line.
struct MsgLine {
    text: String,
    fg: [u8; 4],
}

fn msg_lines_push(lines: &mut Vec<MsgLine>, text: &str, fg: [u8; 4], w: usize) {
    for l in wrap(text, w) {
        lines.push(MsgLine { text: l, fg });
    }
}

/// Upstream format_reqs shape: Time required / Skills
/// required / components / tools, `> ` prefixed entries,
/// green/red skill verdicts (status_color).
#[allow(clippy::too_many_arguments)]
fn req_msg(
    lines: &mut Vec<MsgLine>,
    w: usize,
    time_seconds: i64,
    skills: &[(String, i32, i32)],
    components: &[String],
    tools: &[String],
    qualities: &[String],
) {
    msg_lines_push(lines, "Time required:", COL_WHITE, w);
    msg_lines_push(lines, &format!("> {}", approx_time(time_seconds)), COL_LIGHT_GRAY, w);
    msg_lines_push(lines, "Skills required:", COL_WHITE, w);
    if skills.is_empty() {
        msg_lines_push(lines, "> NONE", COL_GREEN, w);
    }
    for (skill, yours, need) in skills {
        let fg = if yours >= need { COL_GREEN } else { COL_RED };
        msg_lines_push(lines, &format!("> {skill} {need}"), fg, w);
    }
    if !components.is_empty() {
        msg_lines_push(lines, "Components required:", COL_WHITE, w);
        for c in components {
            msg_lines_push(lines, &format!("> {c}"), COL_LIGHT_GRAY, w);
        }
    }
    if !tools.is_empty() || !qualities.is_empty() {
        msg_lines_push(lines, "Tools required:", COL_WHITE, w);
        for t in tools {
            msg_lines_push(lines, &format!("> {t}"), COL_LIGHT_GRAY, w);
        }
        for q in qualities {
            msg_lines_push(lines, &format!("> tool with {q}"), COL_LIGHT_GRAY, w);
        }
    }
}

/// Upstream to_string_approx, bounded.
fn approx_time(seconds: i64) -> String {
    if seconds < 60 {
        format!("{seconds} seconds")
    } else if seconds < 3600 {
        let m = seconds / 60;
        if m == 1 {
            "1 minute".into()
        } else {
            format!("{m} minutes")
        }
    } else {
        let h = seconds / 3600;
        let m = (seconds % 3600) / 60;
        if m == 0 {
            format!("{h} hours")
        } else {
            format!("{h} hours {m} minutes")
        }
    }
}

pub fn render(g: &mut CellGrid, v: Option<&VehEditView>) {
    g.clear(COL_BG);
    let Some(v) = v else {
        g.text(2, 1, "Vehicle", COL_LIGHT_CYAN, COL_BG);
        g.text(2, 3, "q/Esc: back", COL_FG, COL_BG);
        return;
    };
    let Some(ge) = geom(g.cols, g.rows) else {
        // Below upstream's usable terminal size: honest
        // minimal seating rather than a broken layout.
        g.text(2, 1, &format!("Name: {}", v.name), COL_LIGHT_GRAY, COL_BG);
        g.text(2, 3, "Terminal too small for vehicle screen. q/Esc: back", COL_FG, COL_BG);
        return;
    };
    draw_grid(g, &ge);
    draw_mode(g, &ge, v);
    draw_diagram(g, &ge, v);
    draw_parts(g, &ge, v);
    match v.mode {
        VehEditMode::InstallList => draw_install_list(g, &ge, v),
        _ => draw_overview(g, &ge, v),
    }
    draw_msg(g, &ge, v);
    draw_name(g, &ge, v);
    draw_stats(g, &ge, v);
    if matches!(v.mode, VehEditMode::InstallList | VehEditMode::Confirm) {
        draw_details(g, &ge, v);
    }
}

/// display_grid: outer border + pane dividers.
fn draw_grid(g: &mut CellGrid, ge: &Geom) {
    let (cols, rows) = (g.cols, g.rows);
    g.border(0, 0, cols, rows, COL_DIM, COL_BG);
    let y_mode = 2;
    let y_list = ge.pane_y + ge.page_size;
    for x in 1..=ge.grid_w {
        g.put(x, y_mode, '─', COL_DIM, COL_BG);
        g.put(x, y_list, '─', COL_DIM, COL_BG);
    }
    for y in ge.pane_y..ge.pane_y + ge.page_size {
        g.put(ge.list_x - 1, y, '│', COL_DIM, COL_BG);
        g.put(ge.msg_x - 1, y, '│', COL_DIM, COL_BG);
    }
    g.put(0, y_mode, '├', COL_DIM, COL_BG);
    g.put(cols - 1, y_mode, '┤', COL_DIM, COL_BG);
    g.put(0, y_list, '├', COL_DIM, COL_BG);
    g.put(cols - 1, y_list, '┤', COL_DIM, COL_BG);
    g.put(ge.list_x - 1, y_mode, '┬', COL_DIM, COL_BG);
    g.put(ge.msg_x - 1, y_mode, '┬', COL_DIM, COL_BG);
    g.put(ge.list_x - 1, y_list, '┴', COL_DIM, COL_BG);
    g.put(ge.msg_x - 1, y_list, '┴', COL_DIM, COL_BG);
}

/// display_mode: title in sub-modes, else the 12-verb
/// bar with inline hotkeys (veh_act_desc colours:
/// enabled light_gray + light_green key, disabled
/// dark_gray + green key; separate `q-back` form when
/// the key is not in the label).
fn draw_mode(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let title: Option<String> = match v.mode {
        VehEditMode::InstallList => Some("Choose new part to install here:".into()),
        VehEditMode::Confirm => v.confirm.as_ref().map(|c| c.title.clone()),
        VehEditMode::TextEntry => v.text_prompt.as_ref().map(|(p, _)| p.clone()),
        VehEditMode::ContentsList | VehEditMode::ContentsAmount => {
            v.contents.as_ref().map(|c| c.title.clone())
        }
        VehEditMode::ShapeList => Some("Choose cosmetic variant:".into()),
        VehEditMode::Browse => None,
    };
    if let Some(title) = title {
        clip(g, 2, 1, ge.grid_w - 1, &title, COL_LIGHT_GRAY, COL_BG);
        return;
    }
    let labels: Vec<String> = v
        .verbs
        .iter()
        .map(|verdict| {
            let label = verdict.verb.label();
            if label.contains(verdict.verb.key()) {
                label.to_string()
            } else {
                format!("{}-{label}", verdict.verb.key())
            }
        })
        .collect();
    let mut pos = vec![0usize];
    for l in &labels {
        pos.push(pos.last().unwrap() + l.chars().count());
    }
    let space = (ge.grid_w).saturating_sub(*pos.last().unwrap()).max(13);
    for (i, verdict) in v.verbs.iter().enumerate() {
        let x = 1 + pos[i] + space * (i + 1) / 13;
        let enabled = verdict.reason == CantDoReason::CanDo;
        let (fg, key_fg) = if enabled {
            (COL_LIGHT_GRAY, COL_LIGHT_GREEN)
        } else {
            (COL_DIM, COL_DARK_GREEN)
        };
        let label = &labels[i];
        let key = verdict.verb.key();
        for (j, ch) in label.chars().enumerate() {
            let c = if ch == key && label[j..].starts_with(key) && {
                // highlight the first matching letter only
                label[..j].find(key).is_none()
            } {
                key_fg
            } else {
                fg
            };
            if x + j < g.cols - 1 {
                g.put(x + j, 1, ch, c, COL_BG);
            }
        }
    }
}

/// display_veh: guidelines through the centre, vehicle
/// centred on the cursor, front up (mount x is
/// longitudinal, front = smaller x, so screen row grows
/// with mount x; mount y is lateral). Cursor cell
/// highlighted (hilite).
fn draw_diagram(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let cx = 1 + ge.disp_w / 2;
    let cy = ge.pane_y + ge.disp_h / 2;
    for y in ge.pane_y..ge.pane_y + ge.disp_h {
        g.put(cx, y, '│', COL_DIM, COL_BG);
    }
    for x in 1..1 + ge.disp_w {
        g.put(x, cy, '─', COL_DIM, COL_BG);
    }
    for cell in &v.cells {
        let sx = cx as i32 + (cell.mount_xy[1] - v.cursor_mount[1]);
        let sy = cy as i32 + (cell.mount_xy[0] - v.cursor_mount[0]);
        if sx < 1 || sx >= 1 + ge.disp_w as i32 || sy < ge.pane_y as i32 {
            continue;
        }
        if sy >= (ge.pane_y + ge.disp_h) as i32 {
            continue;
        }
        let fg = if cell.broken {
            COL_DIM
        } else {
            cdda_color(cell.color.as_deref())
        };
        let bg = if cell.is_cursor { COL_HILITE_BG } else { COL_BG };
        g.put(sx as usize, sy as usize, cell.glyph, fg, bg);
    }
    // Cursor on an empty mount: highlighted blank.
    if !v.cells.iter().any(|c| c.is_cursor) {
        g.put(cx, cy, ' ', COL_LIGHT_GRAY, COL_HILITE_BG);
    }
}

/// print_part_list: bracketed part names at the cursor
/// mount ([structure] (armor) -other-), contents
/// annotations, label line in light_red. Selected part
/// highlighted (upstream highlight_part).
fn draw_parts(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let y0 = ge.pane_y + ge.disp_h;
    let max_y = y0 + ge.parts_h;
    let mut y = y0;
    for (i, p) in v.parts_at_cursor.iter().enumerate() {
        if y >= max_y - 1 && i + 1 < v.parts_at_cursor.len() {
            clip(g, 2, y, ge.disp_w - 1, "More parts here…", COL_YELLOW, COL_BG);
            y += 1;
            break;
        }
        if y >= max_y {
            break;
        }
        let (l, r) = if p.flags.iter().any(|f| f == "ARMOR") {
            ('(', ')')
        } else if p.location.as_deref() == Some("structure") {
            ('[', ']')
        } else {
            ('-', '-')
        };
        let mut name = p.name.clone();
        if let Some(f) = &p.contents.fuel {
            name += &format!(" ({} {})", f.charges, f.item);
        }
        if let Some(a) = &p.contents.ammo {
            name += &format!(" ({} {})", a.charges, a.item);
        }
        if p.flags.iter().any(|f| f == "CARGO") {
            let stacks: u32 = p.contents.cargo.iter().map(|(_, n)| *n as u32).sum();
            name += &format!(" (cargo: {stacks})");
        }
        name += &format!(" {}/{}", p.hp, p.durability);
        if p.broken {
            name += " (broken)";
        }
        let bg = if i == v.selected { COL_HILITE_BG } else { COL_BG };
        let fg = condition_color(p.hp, p.durability);
        g.put(2, y, l, COL_LIGHT_GRAY, bg);
        clip(g, 3, y, ge.disp_w.saturating_sub(4), &name, fg, bg);
        let rx = 3 + name.chars().count().min(ge.disp_w.saturating_sub(4));
        if rx < 1 + ge.disp_w {
            g.put(rx, y, r, COL_LIGHT_GRAY, bg);
        }
        y += 1;
    }
    if let Some(label) = v
        .parts_at_cursor
        .iter()
        .find_map(|p| p.label.as_ref())
    {
        if y < max_y {
            clip(
                g,
                2,
                y,
                ge.disp_w - 1,
                &format!("Label: {label}"),
                COL_LIGHT_RED,
                COL_BG,
            );
        }
    }
}

/// display_overview: sections with headers, scroll
/// hints, '{' / '}' scrolling (overview_scroll is a row
/// offset into the flattened section lines — bounded
/// form of upstream's option offset).
fn draw_overview(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let x = ge.list_x;
    let w = ge.pane_w;
    let mut lines: Vec<(String, String, [u8; 4])> = Vec::new();
    for (si, sec) in v.overview.sections.iter().enumerate() {
        if si > 0 {
            lines.push((String::new(), String::new(), COL_LIGHT_GRAY));
        }
        lines.push((sec.header.clone(), sec.header_right.clone(), COL_LIGHT_GRAY));
        lines.push((String::new(), String::new(), COL_LIGHT_GRAY));
        for row in &sec.rows {
            lines.push((format!("  {}", row.name), row.detail.clone(), COL_DIM));
        }
    }
    let page = ge.page_size;
    let max_off = lines.len().saturating_sub(page.saturating_sub(1));
    let off = v.overview_scroll.min(max_off);
    let mut y = ge.pane_y;
    if off > 0 {
        clip(g, x + 1, y, w - 1, "'{' to scroll up", COL_YELLOW, COL_BG);
        y += 1;
    }
    for (left, right_text, fg) in lines.iter().skip(off) {
        if y >= ge.pane_y + page - 1 && lines.len() - off > page - 1 {
            clip(g, x + 1, y, w - 1, "'}' to scroll down", COL_YELLOW, COL_BG);
            break;
        }
        if y >= ge.pane_y + page {
            break;
        }
        clip(g, x + 1, y, w - 1, left, *fg, COL_BG);
        if !right_text.is_empty() {
            right(g, x + w - 1, y, right_text, COL_LIGHT_GRAY, COL_BG);
        }
        y += 1;
    }
}

/// display_list + tab row (draw_subtab): active tab
/// full name in <>, others short names; rows symbol +
/// name, white when installable, dark_gray when not,
/// selected highlighted. Header occupies 2 rows.
fn draw_install_list(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let x = ge.list_x;
    let w = ge.pane_w;
    // Tab row.
    // Upstream display_list tab walk + draw_subtab:
    // active tab gets a space before it and <> around
    // the full name; inactive tabs show short names.
    let mut tx = 0usize;
    for (i, (_, name, short)) in INSTALL_TABS.iter().enumerate() {
        let active = i == v.install_tab;
        let text = if active { *name } else { *short };
        tx += active as usize;
        if x + tx + text.chars().count() + 2 < x + w {
            if active {
                g.put(x + tx, ge.pane_y, '<', COL_WHITE, COL_BG);
                g.put(
                    x + tx + text.chars().count() + 1,
                    ge.pane_y,
                    '>',
                    COL_WHITE,
                    COL_BG,
                );
            }
            clip(
                g,
                x + tx + 1,
                ge.pane_y,
                w,
                text,
                if active { COL_WHITE } else { COL_LIGHT_GRAY },
                COL_BG,
            );
        }
        tx += 1 + text.chars().count() + active as usize;
    }
    if v.install_filter_editing || !v.install_filter.is_empty() {
        clip(
            g,
            x + 1,
            ge.pane_y + 1,
            w - 1,
            &format!(
                "Filter: {}{}",
                v.install_filter,
                if v.install_filter_editing { "_" } else { "" }
            ),
            COL_YELLOW,
            COL_BG,
        );
    }
    let header = 2;
    let lines_per_page = ge.page_size.saturating_sub(header).max(1);
    let page = v.install_cursor / lines_per_page;
    for i in page * lines_per_page..((page + 1) * lines_per_page).min(v.install_candidates.len()) {
        let c = &v.install_candidates[i];
        let y = ge.pane_y + header + (i - page * lines_per_page);
        let bg = if i == v.install_cursor {
            COL_HILITE_BG
        } else {
            COL_BG
        };
        g.put(
            x + 1,
            y,
            c.name.chars().next().unwrap_or('?'),
            cdda_color(c.color.as_deref()),
            bg,
        );
        let fg = if c.reason == CantDoReason::CanDo {
            COL_WHITE
        } else {
            COL_DIM
        };
        clip(g, x + 3, y, w - 3, &c.name, fg, bg);
    }
}

/// w_msg: browse = part descriptions (print_vparts_descs
/// with DESC_LIST scrolling); install/confirm =
/// requirements + refusal + description; text entry =
/// the string input.
fn draw_msg(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let x = ge.msg_x;
    let w = ge.pane_w.saturating_sub(2);
    let mut lines: Vec<MsgLine> = Vec::new();
    match v.mode {
        VehEditMode::Browse => {
            let start = v.desc_scroll.min(v.parts_at_cursor.len().saturating_sub(1));
            if start > 0 {
                lines.push(MsgLine {
                    text: "<  More parts here…".into(),
                    fg: COL_YELLOW,
                });
            }
            for p in v.parts_at_cursor.iter().skip(start) {
                lines.push(MsgLine {
                    text: p.name.clone(),
                    fg: if p.broken { COL_DIM } else { COL_LIGHT_GREEN },
                });
                if let Some(desc) = &p.description {
                    msg_lines_push(
                        &mut lines,
                        &format!("> {desc}"),
                        if p.broken { COL_DIM } else { COL_LIGHT_GRAY },
                        w,
                    );
                }
                lines.push(MsgLine {
                    text: String::new(),
                    fg: COL_LIGHT_GRAY,
                });
            }
            if v.parts_at_cursor.is_empty() {
                // Upstream msg pane is empty off-vehicle;
                // the verdict detail is the honest filler
                // (declared): why verbs refuse here.
                if let Some(verdict) = v
                    .verbs
                    .iter()
                    .find(|x| x.reason != CantDoReason::CanDo && !x.detail.is_empty())
                {
                    msg_lines_push(&mut lines, &verdict.detail, COL_LIGHT_GRAY, w);
                }
            }
        }
        VehEditMode::InstallList => {
            if let Some(c) = v.install_candidates.get(v.install_cursor) {
                install_msg(&mut lines, w, c);
            }
        }
        VehEditMode::Confirm => {
            if let Some(c) = &v.confirm {
                confirm_msg(&mut lines, w, c);
            }
        }
        VehEditMode::TextEntry => {
            if let Some((prompt, buffer)) = &v.text_prompt {
                msg_lines_push(&mut lines, prompt, COL_WHITE, w);
                msg_lines_push(&mut lines, &format!("{buffer}_"), COL_LIGHT_GREEN, w);
            }
        }
        VehEditMode::ShapeList => {
            // Shape slice: variant chooser in the msg pane
            // (upstream veh_menu: symbol + label, current
            // light_green, cursor white; "Confirm to save
            // or exit to revert").
            if let Some(sh) = &v.shape {
                msg_lines_push(
                    &mut lines,
                    &format!("{} — Confirm to save or exit to revert", sh.part_name),
                    COL_YELLOW,
                    w,
                );
                for (i, o) in sh.options.iter().enumerate() {
                    let marker = if i == sh.cursor { "> " } else { "  " };
                    let fg = if i == sh.cursor {
                        COL_WHITE
                    } else if o.current {
                        COL_LIGHT_GREEN
                    } else {
                        COL_LIGHT_GRAY
                    };
                    msg_lines_push(
                        &mut lines,
                        &format!("{marker}{} {}{}", o.symbol, o.label,
                                 if o.current { " (current)" } else { "" }),
                        fg,
                        w,
                    );
                }
            }
        }
        VehEditMode::ContentsList | VehEditMode::ContentsAmount => {
            // Slice 4: option list + amount prompt in the
            // msg pane (upstream overview-select / liquid
            // handler seating, bounded to the sim grid).
            if let Some(c) = &v.contents {
                for (i, o) in c.options.iter().enumerate() {
                    let marker = if i == c.cursor { "> " } else { "  " };
                    msg_lines_push(
                        &mut lines,
                        &format!("{marker}{} (max {}) — {}", o.name, o.max_amount, o.detail),
                        if i == c.cursor { COL_WHITE } else { COL_LIGHT_GRAY },
                        w,
                    );
                }
                if let Some((prompt, buffer, _max)) = &c.amount {
                    lines.push(MsgLine {
                        text: String::new(),
                        fg: COL_LIGHT_GRAY,
                    });
                    msg_lines_push(&mut lines, prompt, COL_WHITE, w);
                    msg_lines_push(
                        &mut lines,
                        &format!("{}_", if buffer.is_empty() { "max" } else { buffer }),
                        COL_LIGHT_GREEN,
                        w,
                    );
                } else {
                    msg_lines_push(
                        &mut lines,
                        "Enter to choose, q/Esc to cancel.",
                        COL_YELLOW,
                        w,
                    );
                }
            }
        }
    }
    let page = ge.page_size;
    let off = v.msg_scroll.min(lines.len().saturating_sub(page));
    for (i, line) in lines.iter().skip(off).take(page).enumerate() {
        clip(g, x + 1, ge.pane_y + i, w, &line.text, line.fg, COL_BG);
    }
}

fn install_msg(lines: &mut Vec<MsgLine>, w: usize, c: &InstallCandidate) {
    req_msg(
        lines,
        w,
        c.time_seconds,
        &c.skills,
        &c.component_lines,
        &c.tool_lines,
        &c.quality_lines,
    );
    if c.reason != CantDoReason::CanDo && !c.detail.is_empty() {
        msg_lines_push(lines, "Cannot install due to:", COL_WHITE, w);
        msg_lines_push(lines, &format!("> {}", c.detail), COL_RED, w);
    }
    if let Some(desc) = &c.description {
        lines.push(MsgLine {
            text: String::new(),
            fg: COL_LIGHT_GRAY,
        });
        msg_lines_push(lines, desc, COL_LIGHT_GRAY, w);
    }
}

fn confirm_msg(lines: &mut Vec<MsgLine>, w: usize, c: &ConfirmSummary) {
    req_msg(
        lines,
        w,
        c.time_seconds,
        &c.skills,
        &c.component_lines,
        &c.tool_lines,
        &c.quality_lines,
    );
    if !c.yield_lines.is_empty() {
        msg_lines_push(lines, "Yields:", COL_WHITE, w);
        for y in &c.yield_lines {
            msg_lines_push(lines, &format!("> {y}"), COL_LIGHT_GRAY, w);
        }
    }
    if c.reason != CantDoReason::CanDo && !c.detail.is_empty() {
        msg_lines_push(lines, "Cannot do due to:", COL_WHITE, w);
        msg_lines_push(lines, &format!("> {}", c.detail), COL_RED, w);
    } else {
        msg_lines_push(lines, "Enter to confirm, q/Esc to cancel.", COL_YELLOW, w);
    }
    if let Some(desc) = &c.description {
        lines.push(MsgLine {
            text: String::new(),
            fg: COL_LIGHT_GRAY,
        });
        msg_lines_push(lines, desc, COL_LIGHT_GRAY, w);
    }
}

/// display_name (owner omitted — declared).
fn draw_name(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let name = if v.name.is_empty() { "vehicle" } else { &v.name };
    clip(g, 2, ge.name_y, 6, "Name: ", COL_LIGHT_GRAY, COL_BG);
    clip(
        g,
        8,
        ge.name_y,
        ge.grid_w.saturating_sub(8),
        name,
        COL_LIGHT_GREEN,
        COL_BG,
    );
}

/// display_stats bounded subset, upstream 3-column slots.
fn draw_stats(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let o = &v.overview;
    let col1_x = 2;
    let col2_x = 1 + ge.disp_w + 2;
    let col3_x = 1 + ge.disp_w + ge.pane_w + 3;
    let col1: Vec<(String, [u8; 4])> = vec![
        (format!("Parts: {}", o.part_count), COL_LIGHT_GRAY),
        (format!("Broken: {}", o.broken_count), COL_LIGHT_GRAY),
        (format!("Cargo stacks: {}", o.cargo_stacks), COL_LIGHT_GRAY),
        (format!("Status: {}", o.status_text), status_color(&o.status_text)),
        (
            format!("Engine: {}", if o.engine_on { "on" } else { "off" }),
            COL_LIGHT_GRAY,
        ),
        (format!("Velocity: {}", o.velocity), COL_LIGHT_GRAY),
        (format!("Cruise: {}", o.cruise_velocity), COL_LIGHT_GRAY),
    ];
    for (i, (text, fg)) in col1.iter().enumerate() {
        clip(g, col1_x, ge.stats_y + i, ge.disp_w - 2, text, *fg, COL_BG);
    }
    if !matches!(v.mode, VehEditMode::InstallList | VehEditMode::Confirm) {
        // Upstream skips columns 2-3 when w_details is up.
        let mut y = ge.stats_y;
        if let Some(name) = &o.most_damaged {
            clip(
                g,
                col2_x,
                y,
                ge.pane_w - 2,
                &format!("Most damaged: {name}"),
                COL_LIGHT_GRAY,
                COL_BG,
            );
        }
        y += 1;
        if let Some(name) = &o.needs_repair {
            if Some(name) != o.most_damaged.as_ref() {
                clip(
                    g,
                    col2_x,
                    y,
                    ge.pane_w - 2,
                    &format!("Needs repair: {name}"),
                    COL_LIGHT_GRAY,
                    COL_BG,
                );
            }
        }
        // Fuel indicators (print_fuel_indicators bounded:
        // item + charges; [/] scrolls).
        let fuels = &o.fuel_totals;
        let off = v.fuel_scroll.min(fuels.len().saturating_sub(5));
        for (i, (item, charges)) in fuels.iter().skip(off).take(5).enumerate() {
            clip(
                g,
                col3_x,
                ge.stats_y + i,
                ge.pane_w - 2,
                &format!("{item} {charges}"),
                COL_LIGHT_GRAY,
                COL_BG,
            );
        }
    }
}

/// display_details bounded to imported fields.
fn draw_details(g: &mut CellGrid, ge: &Geom, v: &VehEditView) {
    let x = ge.list_x;
    let y = ge.name_y;
    let w = 1 + ge.grid_w - x;
    let h = 7usize.min(g.rows.saturating_sub(y + 1));
    if h < 3 || w < 10 {
        return;
    }
    g.border(x, y, w, h, COL_DIM, COL_BG);
    let (name, durability, size_ml, fuel_type, flags) = match v.mode {
        VehEditMode::InstallList => match v.install_candidates.get(v.install_cursor) {
            Some(c) => (
                c.name.clone(),
                c.durability,
                c.size_ml,
                c.fuel_type.clone(),
                c.flags.clone(),
            ),
            None => return,
        },
        VehEditMode::Confirm => match &v.confirm {
            Some(c) => (
                c.part_name.clone(),
                c.durability,
                c.size_ml,
                c.fuel_type.clone(),
                c.flags.clone(),
            ),
            None => return,
        },
        _ => return,
    };
    let col_w = w / 2;
    clip(g, x + 2, y, w - 3, &name, COL_LIGHT_GREEN, COL_BG);
    if let Some(d) = durability {
        clip(
            g,
            x + 2,
            y + 1,
            col_w,
            &format!("Durability: {d}"),
            COL_WHITE,
            COL_BG,
        );
    }
    if let Some(size) = size_ml {
        if flags.iter().any(|f| f == "CARGO") {
            clip(
                g,
                x + 2,
                y + 3,
                col_w,
                &format!("Capacity: {:.1} L", size as f64 / 1000.0),
                COL_WHITE,
                COL_BG,
            );
        }
    }
    if let Some(fuel) = &fuel_type {
        clip(
            g,
            x + 2,
            y + 4,
            col_w,
            &format!("Charge: {fuel}"),
            COL_WHITE,
            COL_BG,
        );
    }
    let mut label = String::new();
    for (flag, text) in [
        ("OPAQUE", "opaque"),
        ("OPENABLE", "openable"),
        ("BOARDABLE", "boardable"),
    ] {
        if flags.iter().any(|f| f == flag) {
            if !label.is_empty() {
                label.push(' ');
            }
            label.push_str(text);
        }
    }
    if !label.is_empty() && h > 6 {
        clip(g, x + 2, y + 5, w - 3, &label, COL_YELLOW, COL_BG);
    }
}
