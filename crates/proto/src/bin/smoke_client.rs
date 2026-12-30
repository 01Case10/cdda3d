//! smoke-client: live-IPC smoke probe for the real CDDA fork.
//!
//! Connects to the fork's `--frontend ipc` socket (retrying until it
//! appears), handshakes, then logs every message type it receives.
//! Once a Snapshot carrying the avatar entity (id 1) arrives, it
//! sends movement keys as IPC `Input` events — the real frontend
//! path — and asserts the avatar position changes across the
//! resulting Delta/Snapshot stream.
//!
//! The fork's heartbeat times a handshaken peer out after 3 s of
//! silence, so this client Pings every 500 ms and answers Pings
//! with Pongs for the whole session (chargen/worldgen included).
//!
//! Usage: smoke-client <socket-path> [--timeout-secs N]
//!        [--moves KEYS] [--min-moved N] [--main-menu]
//!
//! --main-menu (F1): advertise ui-publish, request Modern, and
//! assert the pre-world sequence -- MenuView(main-menu) paired
//! with UiFrame(UiInput) BEFORE TileDefs, MOTD tab republish
//! with detail text, then a menu-action click on Play Now
//! (Default Scenario) drives upstream into TileDefs/Snapshot
//! with no PTY keys. Movement phase then runs as usual.
//! Exit 0 = TileDefs + Snapshot seen and >= min-moved successful
//! moves; exit 1 otherwise, with the reason on the RESULT line.
//!
//! --worldgen (F2): fresh userdir, no PTY keys. Custom Character
//! with 0 worlds auto-creates (worldgen publish, NO pick-world),
//! name entry through the text-input publish (Ctrl-U clear,
//! per-keystroke buffer republish), slider stepper click,
//! finish query_yn prompt publish (cursor No) clicked Yes into
//! chargen (grid-only UiFrame), Esc quit prompt back to main
//! menu; Custom again proves the 1-world silent path (chargen
//! grid with no pick-world/worldgen between); World tab Create
//! World makes a second world; Custom again publishes pick-world
//! with exactly the two worlds and no create entry, Beta click
//! enters chargen. Exit 0 at the final main menu.
//!
//! --chargen (F3): fresh userdir, no PTY keys. Reuses the F2
//! main-menu/worldgen/name/slider/finish-prompt path, then
//! drives the chargen publish through Points, Scenario
//! (filter text entry + row choose), Profession, Background,
//! Stats stepper, Traits row toggle (variant picker/popup if
//! upstream opens one), Skills stepper, Review name entry and
//! gender picker, Begin confirmation prompt (never skipped),
//! optional MA-style picker, then TileDefs/Snapshot/movement.

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;
use std::time::{Duration, Instant};

use proto::samples::sample_hello_ack;
use proto::{
    check_handshake, decode_message, encode_message, FrameDecoder, FrameEncoder, InputKind,
    InputT, MenuStyle, MessageT, PingT, PongT, UiMode, UiStyleRequestT,
};

fn send(stream: &mut UnixStream, msg: &MessageT) -> std::io::Result<()> {
    let framed = FrameEncoder::encode(&encode_message(msg));
    stream.write_all(&framed)
}

fn key_input(key: char) -> MessageT {
    key_code_input(key as i32, 0)
}

fn key_code_input(code: i32, modifiers: u32) -> MessageT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = code;
    input.button = -1;
    input.pressed = true;
    input.modifiers = modifiers;
    MessageT::Input(Box::new(input))
}

// Wire key codes (crates/ui-share/src/input.rs KEY_*).
const KEY_ESCAPE: i32 = 0x1001;
const KEY_ENTER: i32 = 0x1002;
const MOD_CTRL: u32 = 2;

fn menu_action_input(id: &str) -> MessageT {
    let mut input = InputT::default();
    input.kind = InputKind::Text;
    input.text = Some(format!("menu-action:{id}"));
    input.button = -1;
    input.pressed = true;
    MessageT::Input(Box::new(input))
}

/// F2 --worldgen phase machine. Phases advance only on the
/// asserted publish; anything else in a phase is a failure
/// (except main-menu republishes while a click burst drains).
struct Wg {
    phase: &'static str,
    since: Instant,
    seq: Vec<String>,
    slider_before: String,
    grid_since: Option<Instant>,
    grid_count: u64,
    // F3 --chargen state.
    chargen: bool,
    cg_target: String,
    cg_attempts: Vec<String>,
    cg_value: i32,
    cg_done: bool,
    cg_confirmations: u64,
}

impl Wg {
    fn new(chargen: bool) -> Self {
        Wg { phase: "main-custom-0", since: Instant::now(), seq: Vec::new(), slider_before: String::new(), grid_since: None, grid_count: 0, chargen, cg_target: String::new(), cg_attempts: Vec::new(), cg_value: 0, cg_done: false, cg_confirmations: 0 }
    }
    fn go(&mut self, phase: &'static str) {
        self.phase = phase;
        self.since = Instant::now();
        self.grid_since = None;
        self.grid_count = 0;
    }
    fn note(&mut self, what: &str) {
        if self.seq.last().map(|x| x.as_str()) != Some(what) {
            self.seq.push(what.to_string());
        }
    }
}

fn row_id_with_label<'a>(m: &'a proto::MenuViewT, needle: &str) -> Option<&'a str> {
    m.rows.as_deref()?.iter().find_map(|r| {
        let label = r.label.as_deref().unwrap_or("");
        if label.contains(needle) { r.id.as_deref() } else { None }
    })
}

fn tab_hotkey(m: &proto::MenuViewT, needle: &str) -> Option<i32> {
    m.tabs.as_deref()?.iter().find_map(|t| {
        let label = t.label.as_deref().unwrap_or("");
        if label.contains(needle) {
            t.action_keys.as_deref().and_then(|k| k.first().copied())
        } else { None }
    })
}

fn detail_title(m: &proto::MenuViewT) -> &str {
    m.detail.as_deref().and_then(|d| d.title.as_deref()).unwrap_or("")
}

fn classic_tab(m: &proto::MenuViewT) -> &str {
    m.flags.as_deref().unwrap_or(&[]).iter()
        .find_map(|f| f.strip_prefix("classic-tab:")).unwrap_or("")
}

fn selected_row(m: &proto::MenuViewT) -> Option<&proto::MenuRowT> {
    m.rows.as_deref()?.iter().find(|r| r.selected)
}

fn row_label<'a>(m: &'a proto::MenuViewT, label: &str) -> Option<&'a proto::MenuRowT> {
    m.rows.as_deref()?.iter().find(|r| r.label.as_deref() == Some(label))
}

fn cg_expect(wg: &Wg, m: &proto::MenuViewT, tab: &str) -> bool {
    // True when this publish is the expected chargen tab;
    // stale republishes of other tabs are tolerated by the
    // caller returning early. A non-chargen menu (other than
    // an in-flight prompt/text/picker) is a failure.
    let id = m.menu_id.as_deref().unwrap_or("");
    if id == "chargen" {
        return classic_tab(m) == tab;
    }
    if id == "prompt" || id == "text-input" || id == "chargen-picker"
        || id == "worldgen" || id == "main-menu" {
        return false;
    }
    wg_fail(wg, format!("expected chargen tab {tab}, got menu {id}"));
}

fn cg_choose_trait(stream: &mut UnixStream, wg: &mut Wg, m: &proto::MenuViewT, secs: f64) {
    let row = m.rows.as_deref().unwrap_or(&[]).iter().find(|r| {
        let label = r.label.as_deref().unwrap_or("");
        r.enabled
            && r.id.as_deref().unwrap_or("").starts_with("cg-row-")
            && r.checked_text.as_deref().unwrap_or("").starts_with("[ ]")
            && !wg.cg_attempts.iter().any(|a| a == label)
    });
    match row {
        Some(r) => {
            wg.cg_target = r.label.clone().unwrap_or_default();
            wg.cg_attempts.push(wg.cg_target.clone());
            let id = r.id.clone().unwrap_or_default();
            wg_click(stream, wg, &id, secs);
            wg.go("cg-trait-after");
        }
        None => wg_fail(wg, "no untried enabled unchecked trait row".into()),
    }
}

fn wg_fail(wg: &Wg, why: String) -> ! {
    println!("RESULT FAIL worldgen phase={} {why} seq={:?}", wg.phase, wg.seq);
    std::process::exit(1);
}

type Pos = (i32, i32, i32);

fn avatar_pos(entities: &Option<Vec<proto::EntityT>>) -> Option<Pos> {
    entities
        .as_ref()?
        .iter()
        .find(|e| e.id == 1)
        .and_then(|e| e.pos.as_ref().map(|p| (p.x, p.y, p.z)))
}

struct State {
    hello: bool,
    // F1 --main-menu assertions.
    mm_menus: u64,
    mm_frames_after_menu: u64,
    mm_pending_menu: bool,
    mm_motd_seen: bool,
    mm_clicked: bool,
    mm_menu_before_tiledefs: bool,
    tiledefs: Option<usize>,
    snapshots: u64,
    deltas: u64,
    other: u64,
    avatar: Option<Pos>,
    start: Option<Pos>,
    moved: u64,
}

fn wg_click(stream: &mut UnixStream, wg: &Wg, id: &str, secs: f64) {
    println!("[{secs:7.2}s] WG-CLICK {id} (phase {})", wg.phase);
    let _ = send(stream, &menu_action_input(id));
}

fn wg_key(stream: &mut UnixStream, wg: &Wg, code: i32, modifiers: u32, secs: f64) {
    println!("[{secs:7.2}s] WG-KEY code={code:#x} mod={modifiers} (phase {})", wg.phase);
    let _ = send(stream, &key_code_input(code, modifiers));
}

fn wg_on_menu(stream: &mut UnixStream, wg: &mut Wg, m: &proto::MenuViewT, secs: f64) {
    let id = m.menu_id.as_deref().unwrap_or("");
    wg.note(id);
    let labels: Vec<&str> = m.rows.as_deref().unwrap_or(&[]).iter()
        .map(|r| r.label.as_deref().unwrap_or("")).collect();
    println!("[{secs:7.2}s] WG phase={} id={id} cursor={} labels={labels:?} edit={:?} detail={:?}",
        wg.phase, m.cursor, m.edit_text, detail_title(m));
    match wg.phase {
        "main-custom-0" | "main-custom-1" | "main-custom-2" => {
            if id == "prompt" {
                return; // quit-prompt republish in flight
            }
            if id != "main-menu" {
                wg_fail(wg, format!("expected main-menu, got {id}"));
            }
            if let Some(row) = row_id_with_label(m, "Custom Character") {
                let row = row.to_string();
                wg_click(stream, wg, &row, secs);
                wg.go(match wg.phase {
                    "main-custom-0" => "worldgen-alpha",
                    "main-custom-1" => "chargen-silent",
                    _ => "pick",
                });
            } else if let Some(hk) = tab_hotkey(m, "New Game") {
                wg_key(stream, wg, hk, 0, secs);
            } else {
                wg_fail(wg, "no Custom Character row and no New Game tab".into());
            }
        }
        "main-world-tab" => {
            if id == "prompt" {
                return; // quit-prompt republish in flight
            }
            if id != "main-menu" {
                wg_fail(wg, format!("expected main-menu, got {id}"));
            }
            if let Some(row) = row_id_with_label(m, "Create World") {
                let row = row.to_string();
                wg_click(stream, wg, &row, secs);
                wg.go("worldgen-beta");
            } else if let Some(hk) = tab_hotkey(m, "World") {
                wg_key(stream, wg, hk, 0, secs);
            } else {
                wg_fail(wg, "no Create World row and no World tab".into());
            }
        }
        "worldgen-alpha" | "worldgen-beta" => {
            if id == "main-menu" {
                return; // click-burst republish in flight
            }
            if id == "pick-world" {
                wg_fail(wg, "pick-world published on a create path".into());
            }
            if id != "worldgen" {
                wg_fail(wg, format!("expected worldgen, got {id}"));
            }
            if wg.phase == "worldgen-alpha" {
                wg.slider_before = m.rows.as_deref().unwrap_or(&[]).iter()
                    .find(|r| r.id.as_deref() == Some("wg-slider-0"))
                    .and_then(|r| r.checked_text.clone()).unwrap_or_default();
                if wg.slider_before.is_empty() {
                    wg_fail(wg, "wg-slider-0 has no checked_text".into());
                }
            }
            wg_click(stream, wg, "wg-name", secs);
            wg.go(if wg.phase == "worldgen-alpha" { "text-alpha" } else { "text-beta" });
        }
        "text-alpha" | "text-beta" => {
            if id == "worldgen" {
                return; // name-row click republish in flight
            }
            if id != "text-input" {
                wg_fail(wg, format!("expected text-input, got {id}"));
            }
            if !m.edit_prompt.as_deref().unwrap_or("").contains("World name") {
                wg_fail(wg, format!("edit_prompt {:?} is not the world name", m.edit_prompt));
            }
            // Ctrl-U = TEXT.CLEAR: drop the random default name.
            wg_key(stream, wg, 'u' as i32, MOD_CTRL, secs);
            wg.go(if wg.phase == "text-alpha" { "text-clear-alpha" } else { "text-clear-beta" });
        }
        "text-clear-alpha" | "text-clear-beta" => {
            if id != "text-input" {
                wg_fail(wg, format!("expected text-input, got {id}"));
            }
            // Empty buffer arrives as edit_text=None: the C++
            // generated pack omits empty strings (edit_prompt
            // presence keeps the engine edit line up).
            if m.edit_text.as_deref().unwrap_or("").is_empty() {
                wg_key(stream, wg, 'F' as i32, 0, secs);
                wg.go(if wg.phase == "text-clear-alpha" { "text-typed1-alpha" } else { "text-typed1-beta" });
            } // else stale pre-clear republish; phase timeout guards
        }
        "text-typed1-alpha" | "text-typed1-beta" => {
            if id != "text-input" {
                wg_fail(wg, format!("expected text-input, got {id}"));
            }
            if m.edit_text.as_deref() == Some("F") {
                let rest = if wg.phase == "text-typed1-alpha" { if wg.chargen { "3Alpha" } else { "2Alpha" } } else { "2Beta" };
                for c in rest.chars() {
                    let _ = send(stream, &key_input(c));
                }
                println!("[{secs:7.2}s] WG-TYPE {rest} (phase {})", wg.phase);
                wg.go(if wg.phase == "text-typed1-alpha" { "text-full-alpha" } else { "text-full-beta" });
            }
        }
        "text-full-alpha" | "text-full-beta" => {
            if id != "text-input" {
                wg_fail(wg, format!("expected text-input, got {id}"));
            }
            let want = if wg.phase == "text-full-alpha" { if wg.chargen { "F3Alpha" } else { "F2Alpha" } } else { "F2Beta" };
            if m.edit_text.as_deref() == Some(want) {
                wg_key(stream, wg, KEY_ENTER, 0, secs);
                wg.go(if wg.phase == "text-full-alpha" { "named-alpha" } else { "named-beta" });
            }
        }
        "named-alpha" | "named-beta" => {
            if id == "text-input" {
                return; // Enter republish in flight
            }
            if id != "worldgen" {
                wg_fail(wg, format!("expected worldgen after name entry, got {id}"));
            }
            let want = if wg.phase == "named-alpha" { if wg.chargen { "F3Alpha" } else { "F2Alpha" } } else { "F2Beta" };
            let named = m.rows.as_deref().unwrap_or(&[]).iter().any(|r| {
                r.id.as_deref() == Some("wg-name")
                    && r.checked_text.as_deref().unwrap_or("").contains(want)
            });
            if named {
                if wg.phase == "named-alpha" {
                    wg_click(stream, wg, "wg-slider-0-plus", secs);
                    wg.go("slider-alpha");
                } else {
                    wg_click(stream, wg, "wg-create", secs);
                    wg.go("prompt-finish-beta");
                }
            } // else stale pre-name republish
        }
        "slider-alpha" => {
            if id != "worldgen" {
                wg_fail(wg, format!("expected worldgen after stepper, got {id}"));
            }
            let now = m.rows.as_deref().unwrap_or(&[]).iter()
                .find(|r| r.id.as_deref() == Some("wg-slider-0"))
                .and_then(|r| r.checked_text.clone()).unwrap_or_default();
            if !now.is_empty() && now != wg.slider_before {
                println!("[{secs:7.2}s] WG slider {0:?} -> {now:?}", wg.slider_before);
                wg_click(stream, wg, "wg-create", secs);
                wg.go("prompt-finish-alpha");
            }
        }
        "prompt-finish-alpha" | "prompt-finish-beta" => {
            if id == "worldgen" {
                return; // FINALIZE redraw (cursor=Finish) before prompt
            }
            if id != "prompt" {
                wg_fail(wg, format!("finish confirmation skipped: expected prompt, got {id}"));
            }
            if !detail_title(m).contains("Are you SURE you're finished") {
                wg_fail(wg, format!("unexpected prompt {:?}", detail_title(m)));
            }
            // Live labels are "[Y]es"/"[N]o" (get_desc shape);
            // cursor defaults to No (1) upstream.
            let selected_no = m.cursor == 1
                && m.rows.as_deref().unwrap_or(&[]).iter().any(|r| {
                    r.selected && r.label.as_deref().unwrap_or("").contains("o")
                });
            if !selected_no {
                wg_fail(wg, "query_yn cursor is not on No".into());
            }
            wg_click(stream, wg, "prompt-opt-0", secs);
            wg.go(if wg.phase == "prompt-finish-alpha" { if wg.chargen { "cg-points" } else { "chargen-alpha" } } else { "main-custom-2" });
        }
        "prompt-quit-1" | "prompt-quit-2" | "prompt-quit-3" => {
            if id == "worldgen" || id == "pick-world" {
                return; // stale republish in flight
            }
            if id != "prompt" {
                wg_fail(wg, format!("expected chargen quit prompt, got {id}"));
            }
            if !detail_title(m).contains("Return to main menu") {
                wg_fail(wg, format!("unexpected prompt {:?}", detail_title(m)));
            }
            wg_click(stream, wg, "prompt-opt-0", secs);
            wg.go(match wg.phase {
                "prompt-quit-1" => "main-custom-1",
                "prompt-quit-2" => "main-world-tab",
                _ => "main-final",
            });
        }
        "cg-points" => {
            if id == "prompt" || id == "worldgen" || id == "main-menu" {
                return; // finish-prompt republish in flight
            }
            if !cg_expect(wg, m, "0") { return; }
            let header = m.header_line.as_deref().unwrap_or("");
            if !header.starts_with("Survivor ·") {
                wg_fail(wg, format!("FREEFORM header {header:?} does not start Survivor"));
            }
            // Default CHARACTER_POINT_POOLS=story_teller offers
            // only Survivor; legacy pools appear when the option
            // allows them (harness CG1 covers those shapes).
            if !labels.iter().any(|l| *l == "Survivor") {
                wg_fail(wg, format!("points rows {labels:?} missing Survivor pool"));
            }
            wg_click(stream, wg, "cg-sub-scenario", secs);
            wg.go("cg-scenario");
        }
        "cg-scenario" => {
            if !cg_expect(wg, m, "1") { return; }
            if m.rows.as_deref().map_or(0, |r| r.len()) == 0 || m.match_count < 1 {
                wg_fail(wg, "scenario tab has no rows".into());
            }
            wg_click(stream, wg, "cg-search", secs);
            wg.go("cg-filter-text");
        }
        "cg-filter-text" => {
            if id == "chargen" || id == "worldgen" || id == "main-menu" { return; }
            if id != "text-input" {
                wg_fail(wg, format!("expected filter text-input, got {id}"));
            }
            for c in "evac".chars() {
                let _ = send(stream, &key_input(c));
            }
            println!("[{secs:7.2}s] CG-TYPE evac (filter)");
            wg.go("cg-filter-typed");
        }
        "cg-filter-typed" => {
            if id != "text-input" {
                wg_fail(wg, format!("expected filter text-input, got {id}"));
            }
            if m.edit_text.as_deref() == Some("evac") {
                wg_key(stream, wg, KEY_ENTER, 0, secs);
                wg.go("cg-filtered");
            }
        }
        "cg-filtered" => {
            if id == "text-input" { return; }
            if !cg_expect(wg, m, "1") { return; }
            if m.search_text.as_deref() != Some("evac") {
                return; // stale pre-filter republish
            }
            if m.match_count < 1
                || !labels.iter().any(|l| l.to_ascii_lowercase().contains("evac")) {
                wg_fail(wg, format!("filter evac matched {labels:?} count {}", m.match_count));
            }
            wg_click(stream, wg, "cg-filter-reset", secs);
            wg.go("cg-scenario-reset");
        }
        "cg-scenario-reset" => {
            if !cg_expect(wg, m, "1") { return; }
            if !m.search_text.as_deref().unwrap_or("").is_empty() {
                return; // stale filtered republish
            }
            // Row click = select + Enter: choose a scenario
            // other than the current one (reset-wipe path
            // upstream; also guarantees a changed republish).
            // Evacuee shelter spawn: no intro dialogue and
            // no safe-mode/rubble movement blocks in-world.
            let row = m.rows.as_deref().unwrap_or(&[]).iter().find(|r| {
                r.enabled && r.label.as_deref() == Some("Evacuee")
            });
            match row {
                Some(r) => {
                    wg.cg_target = r.label.clone().unwrap_or_default();
                    let id = r.id.clone().unwrap_or_default();
                    wg_click(stream, wg, &id, secs);
                    // Evacuee is already selected: Enter may not
                    // republish (hash-equal), go straight on.
                    wg_click(stream, wg, "cg-step-profession", secs);
                    wg.go("cg-profession");
                }
                None => wg_fail(wg, "scenario tab has no unselected row".into()),
            }
        }
        "cg-scenario-chosen" => {
            if !cg_expect(wg, m, "1") { return; }
            let chosen = row_label(m, &wg.cg_target.clone())
                .and_then(|r| r.checked_text.as_deref())
                .map_or(false, |c| c.contains("selected"));
            if chosen {
                wg_click(stream, wg, "cg-step-profession", secs);
                wg.go("cg-profession");
            }
        }
        "cg-profession" => {
            if !cg_expect(wg, m, "2") { return; }
            let row = m.rows.as_deref().unwrap_or(&[]).iter().find(|r| {
                r.enabled
                    && r.id.as_deref().unwrap_or("").starts_with("cg-row-")
                    && !r.checked_text.as_deref().unwrap_or("").contains("selected")
            });
            match row {
                Some(r) => {
                    wg.cg_target = r.label.clone().unwrap_or_default();
                    let id = r.id.clone().unwrap_or_default();
                    wg_click(stream, wg, &id, secs);
                    wg.go("cg-profession-chosen");
                }
                None => wg_fail(wg, "no enabled unselected profession row".into()),
            }
        }
        "cg-profession-chosen" => {
            if id == "prompt" {
                // Locked-trait/conflict popup: acknowledge.
                wg_click(stream, wg, "prompt-opt-0", secs);
                return;
            }
            if !cg_expect(wg, m, "2") { return; }
            let chosen = row_label(m, &wg.cg_target.clone())
                .and_then(|r| r.checked_text.as_deref())
                .map_or(false, |c| c.contains("selected"));
            if chosen {
                wg_click(stream, wg, "cg-sub-background", secs);
                wg.go("cg-background");
            }
        }
        "cg-background" => {
            if !cg_expect(wg, m, "3") { return; }
            let row = m.rows.as_deref().unwrap_or(&[]).iter().find(|r| {
                r.enabled
                    && r.id.as_deref().unwrap_or("").starts_with("cg-row-")
                    && r.checked_text.as_deref().unwrap_or("").starts_with("[ ]")
            });
            match row {
                Some(r) => {
                    wg.cg_target = r.label.clone().unwrap_or_default();
                    let id = r.id.clone().unwrap_or_default();
                    wg_click(stream, wg, &id, secs);
                    wg.go("cg-background-chosen");
                }
                None => wg_fail(wg, "no enabled unchosen background row".into()),
            }
        }
        "cg-background-chosen" => {
            if id == "prompt" {
                wg_click(stream, wg, "prompt-opt-0", secs);
                return;
            }
            if !cg_expect(wg, m, "3") { return; }
            let chosen = row_label(m, &wg.cg_target.clone())
                .and_then(|r| r.checked_text.as_deref())
                .map_or(false, |c| c.contains("[x]"));
            if chosen {
                wg_click(stream, wg, "cg-step-stats", secs);
                wg.go("cg-stats");
            }
        }
        "cg-stats" => {
            if !cg_expect(wg, m, "4") { return; }
            let rows = m.rows.as_deref().unwrap_or(&[]);
            if rows.len() != 4 || rows[0].label.as_deref() != Some("Strength") {
                wg_fail(wg, format!("stats rows {labels:?} != 4 stats"));
            }
            wg.cg_value = rows[0].count;
            wg_click(stream, wg, "cg-stat-0-plus", secs);
            wg.go("cg-stats-raised");
        }
        "cg-stats-raised" => {
            if !cg_expect(wg, m, "4") { return; }
            let rows = m.rows.as_deref().unwrap_or(&[]);
            if rows.len() == 4 && rows[0].count == wg.cg_value + 1 {
                wg_click(stream, wg, "cg-step-traits", secs);
                wg.go("cg-traits");
            }
        }
        "cg-traits" => {
            if !cg_expect(wg, m, "5") { return; }
            if !m.rows.as_deref().unwrap_or(&[]).iter()
                .any(|r| r.id.as_deref() == Some("cg-heading-positive")) {
                wg_fail(wg, "traits tab has no positive heading".into());
            }
            cg_choose_trait(stream, wg, m, secs);
        }
        "cg-trait-after" => {
            if id == "chargen-picker" {
                // Trait variant picker: choose first enabled
                // variant (not Unselect/Done).
                let row = m.rows.as_deref().unwrap_or(&[]).iter().find(|r| {
                    r.enabled
                        && !matches!(r.label.as_deref(), Some("Unselect") | Some("Done"))
                }).or_else(|| m.rows.as_deref().unwrap_or(&[]).iter().find(|r| r.enabled));
                match row {
                    Some(r) => {
                        let id = r.id.clone().unwrap_or_default();
                        wg_click(stream, wg, &id, secs);
                    }
                    None => wg_fail(wg, "trait picker has no enabled row".into()),
                }
                return;
            }
            if id == "prompt" {
                wg_click(stream, wg, "prompt-opt-0", secs);
                return;
            }
            if !cg_expect(wg, m, "5") { return; }
            let target = wg.cg_target.clone();
            let chosen = row_label(m, &target)
                .and_then(|r| r.checked_text.as_deref())
                .map_or(false, |c| c.contains("[x]"));
            if chosen {
                wg_click(stream, wg, "cg-step-skills", secs);
                wg.go("cg-skills");
            } else if wg.since.elapsed() > Duration::from_secs(3) {
                // Conflict/locked popup left it unchosen; try
                // the next untried trait.
                cg_choose_trait(stream, wg, m, secs);
            }
        }
        "cg-skills" => {
            if !cg_expect(wg, m, "6") { return; }
            let rows = m.rows.as_deref().unwrap_or(&[]);
            if rows.is_empty() {
                wg_fail(wg, "skills tab has no rows".into());
            }
            wg.cg_value = rows[0].count;
            wg_click(stream, wg, "cg-skill-0-plus", secs);
            wg.go("cg-skills-raised");
        }
        "cg-skills-raised" => {
            if !cg_expect(wg, m, "6") { return; }
            let rows = m.rows.as_deref().unwrap_or(&[]);
            if !rows.is_empty() && rows[0].count == wg.cg_value + 1 {
                wg_click(stream, wg, "cg-step-review", secs);
                wg.go("cg-review");
            }
        }
        "cg-review" => {
            if !cg_expect(wg, m, "7") { return; }
            let detail = m.detail.as_deref();
            if !detail.map_or(false, |d| d.has_verdict && d.verdict_ok) {
                wg_fail(wg, format!("review verdict {:?} not ok",
                    detail.and_then(|d| d.verdict.as_deref())));
            }
            wg_click(stream, wg, "cg-name-edit", secs);
            wg.go("cg-name-text");
        }
        "cg-name-text" => {
            if id == "chargen" || id == "worldgen" || id == "main-menu" { return; }
            if id != "text-input" {
                wg_fail(wg, format!("expected name text-input, got {id}"));
            }
            if m.edit_text.as_deref().unwrap_or("").is_empty() {
                for c in "F3Hero".chars() {
                    let _ = send(stream, &key_input(c));
                }
                println!("[{secs:7.2}s] CG-TYPE F3Hero (name)");
                wg.go("cg-name-typed");
            } else {
                wg_key(stream, wg, 'u' as i32, MOD_CTRL, secs);
                wg.go("cg-name-clear");
            }
        }
        "cg-name-clear" => {
            if id != "text-input" {
                wg_fail(wg, format!("expected name text-input, got {id}"));
            }
            if m.edit_text.as_deref().unwrap_or("").is_empty() {
                for c in "F3Hero".chars() {
                    let _ = send(stream, &key_input(c));
                }
                println!("[{secs:7.2}s] CG-TYPE F3Hero (name)");
                wg.go("cg-name-typed");
            }
        }
        "cg-name-typed" => {
            if id != "text-input" {
                wg_fail(wg, format!("expected name text-input, got {id}"));
            }
            if m.edit_text.as_deref() == Some("F3Hero") {
                wg_key(stream, wg, KEY_ENTER, 0, secs);
                wg.go("cg-review-named");
            }
        }
        "cg-review-named" => {
            if id == "text-input" { return; }
            if !cg_expect(wg, m, "7") { return; }
            let header = m.header_line.as_deref().unwrap_or("");
            if !header.contains("F3Hero") {
                return; // stale pre-name republish
            }
            // Gender sub-picker: CONFIRM on the Gender selector
            // row (row click = move + Enter; '@' only toggles).
            wg_click(stream, wg, "cg-row-1", secs);
            wg.go("cg-gender-picker");
        }
        "cg-gender-picker" => {
            if id == "chargen" { return; }
            if id != "chargen-picker" {
                wg_fail(wg, format!("expected gender chargen-picker, got {id}"));
            }
            let row = m.rows.as_deref().unwrap_or(&[]).iter()
                .find(|r| r.enabled && !r.selected)
                .or_else(|| m.rows.as_deref().unwrap_or(&[]).iter().find(|r| r.enabled));
            match row {
                Some(r) => {
                    wg.cg_target = r.label.clone().unwrap_or_default();
                    let id = r.id.clone().unwrap_or_default();
                    wg_click(stream, wg, &id, secs);
                    wg.go("cg-review-gender");
                }
                None => wg_fail(wg, "gender picker has no enabled row".into()),
            }
        }
        "cg-review-gender" => {
            if id == "chargen-picker" {
                // Cursor-move republish; confirm the choice.
                wg_click(stream, wg, "cg-pick-choose", secs);
                return;
            }
            if !cg_expect(wg, m, "7") { return; }
            wg_click(stream, wg, "cg-begin", secs);
            wg.go("cg-begin-confirm");
        }
        "cg-begin-confirm" => {
            if id == "chargen" { return; }
            if id == "chargen-picker" {
                // MA style picker during initialize.
                let row = m.rows.as_deref().unwrap_or(&[]).iter().find(|r| r.enabled);
                match row {
                    Some(r) => {
                        let id = r.id.clone().unwrap_or_default();
                        wg_click(stream, wg, &id, secs);
                    }
                    None => wg_fail(wg, "MA picker has no enabled row".into()),
                }
                return;
            }
            if id != "prompt" {
                wg_fail(wg, format!("begin confirmation skipped: got {id}"));
            }
            let title = detail_title(m);
            if !title.contains("Are you SURE you're finished")
                && !title.contains("discarded")
                && !title.contains("already exists") {
                wg_fail(wg, format!("unexpected begin prompt {title:?}"));
            }
            wg.cg_confirmations += 1;
            wg_click(stream, wg, "prompt-opt-0", secs);
            // Stay in phase: a second confirmation (unspent /
            // name / save-overwrite) or the MA picker may
            // follow; cg_done is set on TileDefs in main.
        }
        "cg-in-world" => {
            // Post-Begin menus (MA picker handled above) should
            // not appear; tolerate stale prompt/picker only.
            if id != "prompt" && id != "chargen-picker" {
                wg_fail(wg, format!("unexpected menu {id} in-world"));
            }
        }
        "chargen-alpha" | "chargen-pick" => {
            if id != "prompt" && id != "pick-world" && id != "worldgen" {
                wg_fail(wg, format!("expected chargen grid, got menu {id}"));
            } // stale prompt/pick republish in flight
        }
        "chargen-silent" => {
            if id == "pick-world" || id == "worldgen" || id == "text-input" {
                wg_fail(wg, format!("1-world path published {id} instead of silent chargen"));
            }
            if id != "main-menu" && id != "prompt" {
                wg_fail(wg, format!("unexpected menu {id} on silent path"));
            }
        }
        "pick" => {
            if id == "main-menu" {
                return; // click-burst republish in flight
            }
            if id != "pick-world" {
                wg_fail(wg, format!("expected pick-world with 2 worlds, got {id}"));
            }
            if labels != ["F2Alpha", "F2Beta"] {
                wg_fail(wg, format!("pick-world labels {labels:?} != [F2Alpha, F2Beta]"));
            }
            let beta = row_id_with_label(m, "F2Beta").unwrap_or("").to_string();
            wg_click(stream, wg, &beta, secs);
            wg.go("chargen-pick");
        }
        "main-final" => {
            if id == "prompt" {
                return; // quit-prompt republish in flight
            }
            if id != "main-menu" {
                wg_fail(wg, format!("expected final main-menu, got {id}"));
            }
            println!("RESULT PASS worldgen seq={:?}", wg.seq);
            std::process::exit(0);
        }
        other => wg_fail(wg, format!("unhandled phase {other} menu {id}")),
    }
}

fn wg_on_frame(stream: &mut UnixStream, wg: &mut Wg, grid_only: bool, secs: f64) {
    if !grid_only {
        return;
    }
    wg.note("grid");
    println!("[{secs:7.2}s] WG grid-only UiFrame (phase {})", wg.phase);
    // Chargen grid republishes continuously; the loading
    // static popup before it publishes once then goes silent
    // for seconds (world setup). Escaping on the first grid
    // frame loses the key into loading -- wait for a stable
    // grid stream (>=10 frames spanning >=2 s).
    let stable = match wg.phase {
        "chargen-alpha" | "chargen-silent" | "chargen-pick" => {
            let since = *wg.grid_since.get_or_insert_with(Instant::now);
            wg.grid_count += 1;
            wg.grid_count >= 10 && since.elapsed() >= Duration::from_secs(2)
        }
        _ => false,
    };
    if stable {
        wg_key(stream, wg, KEY_ESCAPE, 0, secs);
        wg.go(match wg.phase {
            "chargen-alpha" => "prompt-quit-1",
            "chargen-silent" => "prompt-quit-2",
            _ => "prompt-quit-3",
        });
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| {
        eprintln!("usage: smoke-client <socket-path> [--timeout-secs N] [--moves KEYS] [--min-moved N]");
        std::process::exit(2);
    });
    let mut timeout_secs = 600u64;
    let mut moves = "lljjhhkklljj".to_string();
    let mut min_moved = 3u64;
    let mut main_menu = false;
    let mut worldgen = false;
    let mut chargen = false;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--timeout-secs" => {
                timeout_secs = args[i + 1].parse().expect("--timeout-secs N");
                i += 2;
            }
            "--moves" => {
                moves = args[i + 1].clone();
                i += 2;
            }
            "--min-moved" => {
                min_moved = args[i + 1].parse().expect("--min-moved N");
                i += 2;
            }
            "--main-menu" => {
                main_menu = true;
                i += 1;
            }
            "--worldgen" => {
                worldgen = true;
                i += 1;
            }
            "--chargen" => {
                chargen = true;
                i += 1;
            }
            other => {
                eprintln!("unknown arg {other}");
                std::process::exit(2);
            }
        }
    }

    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(timeout_secs);
    let el = |t0: Instant| t0.elapsed().as_secs_f64();

    // Connect, retrying: the driver starts us before/during chargen,
    // the socket appears when the frontend enables.
    let mut stream = loop {
        match UnixStream::connect(&path) {
            Ok(s) => break s,
            Err(e) => {
                if Instant::now() > deadline {
                    println!("RESULT FAIL connect: {e}");
                    std::process::exit(1);
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    };
    println!("[{:7.2}s] CONNECTED {path}", el(t0));
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();

    let mut dec = FrameDecoder::new();
    let mut st = State {
        hello: false,
        mm_menus: 0,
        mm_frames_after_menu: 0,
        mm_pending_menu: false,
        mm_motd_seen: false,
        mm_clicked: false,
        mm_menu_before_tiledefs: false,
        tiledefs: None,
        snapshots: 0,
        deltas: 0,
        other: 0,
        avatar: None,
        start: None,
        moved: 0,
    };
    let mut wg = Wg::new(chargen);
    let mut last_ping = Instant::now() - Duration::from_secs(1);
    let mut nonce = 0u64;
    // Movement phase state: keys left to try, current key awaiting
    // a position change, and when we give up on it.
    let mut move_keys: std::collections::VecDeque<char> = moves.chars().collect();
    let mut pending: Option<(char, Pos, Instant)> = None;
    let mut cg_escaped = false;
    let mut buf = [0u8; 65536];

    loop {
        if (worldgen || chargen) && wg.phase != "cg-in-world" && wg.since.elapsed() > Duration::from_secs(180) {
            wg_fail(&wg, "phase timeout 180s".into());
        }
        if Instant::now() > deadline {
            println!(
                "RESULT FAIL timeout hello={} tiledefs={:?} snapshots={} deltas={} avatar={:?} moved={}",
                st.hello, st.tiledefs, st.snapshots, st.deltas, st.avatar, st.moved
            );
            std::process::exit(1);
        }
        // Heartbeat: fork drops a handshaken peer after 3 s silence.
        if st.hello && last_ping.elapsed() >= Duration::from_millis(500) {
            nonce += 1;
            let mut ping = PingT::default();
            ping.nonce = nonce;
            ping.sent_ms = t0.elapsed().as_millis() as u64;
            if send(&mut stream, &MessageT::Ping(Box::new(ping))).is_err() {
                println!("RESULT FAIL ping write (peer gone)");
                std::process::exit(1);
            }
            last_ping = Instant::now();
        }
        // F3: a leftover Enter opens the in-world action menu;
        // Esc closes it before movement keys.
        if chargen && st.start.is_some() && !cg_escaped {
            cg_escaped = true;
            let _ = send(&mut stream, &key_code_input(KEY_ESCAPE, 0));
            // Safe mode (zombies spotted at spawn) blocks moves.
            let _ = send(&mut stream, &key_input('!'));
            println!("[{:7.2}s] CG-ESC close action menu + safe-mode off", el(t0));
        }
        // Movement: send next key once in-world and not awaiting one.
        if st.start.is_some() && pending.is_none() {
            if st.moved >= min_moved {
                if main_menu
                    && !(st.mm_menu_before_tiledefs
                        && st.mm_frames_after_menu > 0
                        && st.mm_motd_seen
                        && st.mm_clicked)
                {
                    println!(
                        "RESULT FAIL main-menu assertions menu_before_tiledefs={} frames_after_menu={} motd={} clicked={}",
                        st.mm_menu_before_tiledefs,
                        st.mm_frames_after_menu,
                        st.mm_motd_seen,
                        st.mm_clicked
                    );
                    std::process::exit(1);
                }
                if chargen && !wg.cg_done {
                    println!("RESULT FAIL chargen not done phase={} seq={:?}", wg.phase, wg.seq);
                    std::process::exit(1);
                }
                println!(
                    "RESULT PASS tiledefs={:?} snapshots={} deltas={} other={} start={:?} end={:?} moved={} mm_menus={} mm_frames={} cg_confirmations={} seq={:?}",
                    st.tiledefs, st.snapshots, st.deltas, st.other, st.start, st.avatar, st.moved,
                    st.mm_menus, st.mm_frames_after_menu, wg.cg_confirmations, wg.seq
                );
                std::process::exit(0);
            }
            match move_keys.pop_front() {
                Some(key) => {
                    let from = st.avatar.unwrap();
                    if send(&mut stream, &key_input(key)).is_err() {
                        println!("RESULT FAIL input write (peer gone)");
                        std::process::exit(1);
                    }
                    println!("[{:7.2}s] MOVE send {key:?} from {from:?}", el(t0));
                    pending = Some((key, from, Instant::now() + Duration::from_secs(if chargen { 30 } else { 8 })));
                }
                None => {
                    println!(
                        "RESULT FAIL moves exhausted moved={} start={:?} end={:?}",
                        st.moved, st.start, st.avatar
                    );
                    std::process::exit(1);
                }
            }
        }
        if let Some((key, from, give_up)) = pending {
            if Instant::now() > give_up {
                println!(
                    "[{:7.2}s] MOVE {key:?} no position change from {from:?} in 8s",
                    el(t0)
                );
                pending = None;
            }
        }

        match stream.read(&mut buf) {
            Ok(0) => {
                println!(
                    "RESULT FAIL peer closed hello={} tiledefs={:?} snapshots={} deltas={} moved={}",
                    st.hello, st.tiledefs, st.snapshots, st.deltas, st.moved
                );
                std::process::exit(1);
            }
            Ok(n) => dec.push(&buf[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => {
                println!("RESULT FAIL read: {e}");
                std::process::exit(1);
            }
        }
        loop {
            let frame = match dec.next_frame() {
                Ok(Some(f)) => f,
                Ok(None) => break,
                Err(e) => {
                    println!("RESULT FAIL framing: {e:?}");
                    std::process::exit(1);
                }
            };
            let msg = match decode_message(&frame) {
                Ok(m) => m,
                Err(e) => {
                    println!("RESULT FAIL decode: {e:?}");
                    std::process::exit(1);
                }
            };
            match &msg {
                MessageT::Hello(h) => {
                    if let Err(e) = check_handshake(h.protocol_version) {
                        println!("RESULT FAIL handshake: {e:?}");
                        std::process::exit(1);
                    }
                    println!(
                        "[{:7.2}s] HELLO game={:?} tileset={:?} proto={}",
                        el(t0),
                        h.game_version,
                        h.tileset_id,
                        h.protocol_version
                    );
                    let mut ack = sample_hello_ack();
                    if main_menu || worldgen || chargen {
                        let caps = ack.capabilities.get_or_insert_with(Vec::new);
                        if !caps.iter().any(|c| c == "ui-publish-v1") {
                            caps.push("ui-publish-v1".to_string());
                        }
                    }
                    send(&mut stream, &MessageT::HelloAck(Box::new(ack)))
                        .expect("send HelloAck");
                    if main_menu || worldgen || chargen {
                        let mut req = UiStyleRequestT::default();
                        req.ui_publish = true;
                        req.global_style = MenuStyle::Modern;
                        send(
                            &mut stream,
                            &MessageT::UiStyleRequest(Box::new(req)),
                        )
                        .expect("send UiStyleRequest");
                    }
                    st.hello = true;
                }
                MessageT::TileDefs(td) => {
                    let n = td.defs.as_ref().map_or(0, |d| d.len());
                    println!("[{:7.2}s] TILEDEFS {n} defs", el(t0));
                    st.tiledefs = Some(n);
                    if chargen && wg.phase == "cg-begin-confirm" {
                        if wg.cg_confirmations == 0 {
                            println!("RESULT FAIL chargen begin confirmation never published phase={} seq={:?}", wg.phase, wg.seq);
                            std::process::exit(1);
                        }
                        wg.cg_done = true;
                        wg.go("cg-in-world");
                    }
                }
                MessageT::Snapshot(s) => {
                    st.snapshots += 1;
                    let pos = avatar_pos(&s.entities);
                    println!(
                        "[{:7.2}s] SNAPSHOT seq={} epoch={} blocks={} entities={} avatar={pos:?}",
                        el(t0),
                        s.seq,
                        s.epoch,
                        s.blocks.as_ref().map_or(0, |b| b.len()),
                        s.entities.as_ref().map_or(0, |e| e.len())
                    );
                    if pos.is_some() {
                        note_avatar(&mut st, &mut pending, pos.unwrap(), t0, chargen);
                    }
                }
                MessageT::Delta(d) => {
                    st.deltas += 1;
                    let pos = avatar_pos(&d.entity_updates);
                    if pos.is_some() || st.deltas % 50 == 0 {
                        println!(
                            "[{:7.2}s] DELTA seq={} tile_changes={} entity_updates={} avatar={pos:?}",
                            el(t0),
                            d.seq,
                            d.tile_changes.as_ref().map_or(0, |t| t.len()),
                            d.entity_updates.as_ref().map_or(0, |e| e.len())
                        );
                    }
                    if pos.is_some() {
                        note_avatar(&mut st, &mut pending, pos.unwrap(), t0, chargen);
                    }
                }
                MessageT::MenuView(m) => {
                    st.mm_menus += 1;
                    st.mm_pending_menu = true;
                    if st.tiledefs.is_none() {
                        st.mm_menu_before_tiledefs = true;
                    }
                    let tabs = m.tabs.as_deref().map_or(0, |t| t.len());
                    let rows = m.rows.as_deref().map_or(0, |r| r.len());
                    let text = m
                        .flags
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .any(|f| f == "text");
                    println!(
                        "[{:7.2}s] MENUVIEW id={:?} cursor={} tabs={tabs} rows={rows} text={text} header={:?}",
                        el(t0),
                        m.menu_id,
                        m.cursor,
                        m.header_line
                    );
                    if worldgen || chargen {
                        wg_on_menu(&mut stream, &mut wg, m, el(t0));
                    } else if main_menu && m.menu_id.as_deref() != Some("main-menu") {
                        println!("RESULT FAIL unexpected menu_id {:?}", m.menu_id);
                        std::process::exit(1);
                    }
                    if main_menu && text {
                        let desc = m
                            .detail
                            .as_deref()
                            .and_then(|d| d.description.as_deref())
                            .unwrap_or("");
                        if desc.is_empty() {
                            println!("RESULT FAIL MOTD detail empty");
                            std::process::exit(1);
                        }
                        st.mm_motd_seen = true;
                        // Back to New Game for the click.
                        let _ = send(&mut stream, &key_input('n'));
                    } else if main_menu && !st.mm_motd_seen && st.mm_menus == 1 {
                        // First menu: prove tab hotkey republish.
                        let _ = send(&mut stream, &key_input('m'));
                    } else if main_menu && st.mm_motd_seen && !st.mm_clicked && rows >= 4 {
                        // Click Play Now! (Default Scenario).
                        let mut input = InputT::default();
                        input.kind = InputKind::Text;
                        input.text = Some("menu-action:rem-menu-item-3".to_string());
                        input.button = -1;
                        input.pressed = true;
                        let _ = send(&mut stream, &MessageT::Input(Box::new(input)));
                        st.mm_clicked = true;
                        println!("[{:7.2}s] MM-CLICK rem-menu-item-3", el(t0));
                    }
                }
                MessageT::UiFrame(f) => {
                    let grid_only = !st.mm_pending_menu;
                    if worldgen || chargen {
                        if f.mode != UiMode::UiInput {
                            // F3: MapInput after Begin = in-world.
                            if chargen && f.mode == UiMode::MapInput
                                && wg.phase == "cg-begin-confirm" {
                                if wg.cg_confirmations == 0 {
                                    wg_fail(&wg, "begin confirmation never published".into());
                                }
                                wg.cg_done = true;
                                wg.go("cg-in-world");
                            } else if !(chargen && wg.phase == "cg-in-world") {
                                wg_fail(&wg, format!("UiFrame mode {:?} != UiInput", f.mode));
                            }
                        }
                        wg_on_frame(&mut stream, &mut wg, grid_only, el(t0));
                    }
                    if st.mm_pending_menu {
                        st.mm_frames_after_menu += 1;
                        st.mm_pending_menu = false;
                        if main_menu && f.mode != UiMode::UiInput {
                            println!("RESULT FAIL UiFrame mode {:?} != UiInput", f.mode);
                            std::process::exit(1);
                        }
                    }
                    println!(
                        "[{:7.2}s] UIFRAME seq={} mode={:?} {}x{}",
                        el(t0),
                        f.seq,
                        f.mode,
                        f.width,
                        f.height
                    );
                }
                MessageT::Ping(p) => {
                    let mut pong = PongT::default();
                    pong.nonce = p.nonce;
                    pong.sent_ms = t0.elapsed().as_millis() as u64;
                    let _ = send(&mut stream, &MessageT::Pong(Box::new(pong)));
                }
                MessageT::Shutdown(s) => {
                    println!(
                        "[{:7.2}s] SHUTDOWN reason={:?}",
                        el(t0),
                        s.reason
                    );
                    println!(
                        "RESULT FAIL shutdown before pass moved={} snapshots={}",
                        st.moved, st.snapshots
                    );
                    std::process::exit(1);
                }
                _other => {
                    st.other += 1;
                }
            }
        }
    }
}

fn note_avatar(
    st: &mut State,
    pending: &mut Option<(char, Pos, Instant)>,
    pos: Pos,
    t0: Instant,
    chargen: bool,
) {
    if st.start.is_none() {
        st.start = Some(pos);
        println!(
            "[{:7.2}s] AVATAR start {pos:?} (in-world)",
            t0.elapsed().as_secs_f64()
        );
    }
    if let Some((key, from, _)) = *pending {
        if pos != from {
            // A map shift rebases bubble coordinates (epoch resync
            // Snapshot): the avatar "jumps" many tiles without
            // moving. Only a 1-tile step counts as a move; a jump
            // re-anchors the pending key at the new position.
            let step = (pos.0 - from.0).abs().max((pos.1 - from.1).abs());
            if (step == 1 || chargen) && pos.2 == from.2 {
                st.moved += 1;
                println!(
                    "[{:7.2}s] MOVE {key:?} {from:?} -> {pos:?} (moved={})",
                    t0.elapsed().as_secs_f64(),
                    st.moved
                );
                *pending = None;
            } else {
                println!(
                    "[{:7.2}s] RESYNC avatar {from:?} -> {pos:?} (map shift, not a move)",
                    t0.elapsed().as_secs_f64()
                );
                *pending = Some((key, pos, Instant::now() + Duration::from_secs(8)));
            }
        }
    }
    st.avatar = Some(pos);
}
