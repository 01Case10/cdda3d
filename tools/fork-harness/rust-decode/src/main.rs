// Decodes a harness-produced Snapshot payload with the REAL Phase 1 Rust
// proto crate (crates/proto) — cross-language proof for Phase 3 output.
//
// `--ui <dir>` mode (F0 fork Modern-UI publish): decodes the
// ui_roundtrip.cpp payloads (ui-hud.bin / ui-menu.bin / ui-frame.bin,
// wire order HudView -> MenuView -> UiFrame) with proto, then opens
// ui-test.ui-shm with the real ui-share store reader and asserts the
// latest frame (seq 2, blue corner cell) — the C++ shm writer
// checked by the exact code the engine reads with.
use std::path::Path;
use std::process::exit;

fn fail(msg: String) -> ! {
    eprintln!("UI RUST-DECODE FAIL: {msg}");
    exit(1);
}

fn decode_ui(dir: &Path) {
    let read = |name: &str| {
        std::fs::read(dir.join(name))
            .unwrap_or_else(|e| fail(format!("read {name}: {e}")))
    };
    match proto::decode_message(&read("ui-hud.bin")) {
        Ok(proto::MessageT::HudView(h)) => {
            let sidebar = h.sidebar.as_deref().unwrap_or(&[]);
            if sidebar.len() != 1 || sidebar[0].label.as_deref() != Some("HP") {
                fail(format!("HudView sidebar mismatch: {sidebar:?}"));
            }
            if h.log_entries.as_deref().map_or(0, |v| v.len()) != 1 {
                fail("HudView log_entries != 1".into());
            }
        }
        Ok(other) => fail(format!("ui-hud.bin: unexpected message {other:?}")),
        Err(e) => fail(format!("ui-hud.bin: {e}")),
    }
    match proto::decode_message(&read("ui-menu.bin")) {
        Ok(proto::MessageT::MenuView(m)) => {
            let rows = m.rows.as_deref().unwrap_or(&[]);
            if m.menu_id.as_deref() != Some("main-menu")
                || rows.len() != 2
                || rows[0].id.as_deref() != Some("new-game")
                || rows[0].action_keys.as_deref() != Some(&[0x1002][..])
                || rows[1].enabled
                || m.tabs.as_deref().map_or(0, |v| v.len()) != 1
                || m.detail.as_deref().map_or(true, |d| {
                    d.title.as_deref() != Some("MOTD")
                        || d.description.as_deref() != Some("line one\nline two")
                        || d.stats.as_deref().map_or(0, |v| v.len()) != 1
                        || d.groups.as_deref().map_or(0, |v| v.len()) != 1
                        || d.buttons.as_deref().map_or(0, |v| v.len()) != 1
                        || d.notes.as_deref().map_or(0, |v| v.len()) != 1
                })
                || m.panels.as_deref().map_or(0, |v| v.len()) != 1
            {
                fail(format!("MenuView mismatch: menu_id={:?} rows={rows:?}", m.menu_id));
            }
        }
        Ok(other) => fail(format!("ui-menu.bin: unexpected message {other:?}")),
        Err(e) => fail(format!("ui-menu.bin: {e}")),
    }
    let (mut fw, mut fh, mut fseq): (u32, u32, u64);
    match proto::decode_message(&read("ui-frame.bin")) {
        Ok(proto::MessageT::UiFrame(f)) => {
            if f.mode != proto::UiMode::UiInput || f.seq != 2 {
                fail(format!("UiFrame mismatch: mode={:?} seq={}", f.mode, f.seq));
            }
            fw = f.width;
            fh = f.height;
            fseq = f.seq;
        }
        Ok(other) => fail(format!("ui-frame.bin: unexpected message {other:?}")),
        Err(e) => fail(format!("ui-frame.bin: {e}")),
    }
    let store = ui_share::UiShmStore::open_file(&dir.join("ui-test.ui-shm"))
        .unwrap_or_else(|e| fail(format!("open ui-test.ui-shm: {e:?}")));
    let snap = store
        .read_latest()
        .unwrap_or_else(|e| fail(format!("read_latest: {e:?}")));
    if snap.width != fw || snap.height != fh || snap.seq != fseq {
        fail(format!(
            "shm/UiFrame geometry mismatch: shm {}x{} seq {} vs frame {fw}x{fh} seq {fseq}",
            snap.width, snap.height, snap.seq
        ));
    }
    // Second C++ publish set cell (0,0) bg blue; corner pixel proves
    // read_latest returned frame 2, not frame 1.
    if snap.pixel(0, 0) != [0, 0, 255, 255] {
        fail(format!("shm corner pixel {:?} != blue frame-2 cell", snap.pixel(0, 0)));
    }
    println!(
        "UI RUST-DECODE PASS hud+menu+frame proto-decoded; shm {}x{} seq={} buffer={} corner=blue",
        snap.width, snap.height, snap.seq, snap.buffer_index
    );
}

fn main() {
    let arg1 = std::env::args().nth(1).expect("usage: decode <snapshot.bin> | --ui <dir>");
    if arg1 == "--ui" {
        let dir = std::env::args().nth(2).expect("usage: decode --ui <dir>");
        decode_ui(Path::new(&dir));
        return;
    }
    let path = arg1;
    let bytes = std::fs::read(&path).expect("read snapshot payload");
    match proto::decode_message(&bytes) {
        Ok(proto::MessageT::Snapshot(s)) => {
            let blocks = s.blocks.as_deref().unwrap_or(&[]);
            let tiles: usize = blocks
                .iter()
                .map(|b| b.terrain.as_ref().map_or(0, |t| t.len()))
                .sum();
            println!(
                "RUST-DECODE PASS snapshot seq={} epoch={} blocks={} tiles={} entities={} vehicles={} memory_blocks={}",
                s.seq,
                s.epoch,
                blocks.len(),
                tiles,
                s.entities.as_ref().map_or(0, |v| v.len()),
                s.vehicles.as_ref().map_or(0, |v| v.len()),
                s.memory_blocks.as_ref().map_or(0, |v| v.len())
            );
        }
        Ok(other) => {
            eprintln!("RUST-DECODE FAIL: unexpected message {other:?}");
            exit(1);
        }
        Err(e) => {
            eprintln!("RUST-DECODE FAIL: {e}");
            exit(1);
        }
    }
}
