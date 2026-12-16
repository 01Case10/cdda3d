//! Menu slice 8 gate (sim half): live-loop publish +
//! Modern HUD payloads and `menu-action:` click
//! dispatch.
//!
//! The sim publishes DATA, never pixels: in Modern the
//! engine draws via Blitz from these payloads, so this
//! gate asserts the payloads carry the facts the
//! in-process documents read (tabs, rows, detail,
//! buttons with action keys, HUD sidebar) and the
//! publish order HudView -> MenuView ->
//! CraftRequirementsView -> UiFrame. Classic publishes
//! exactly what it always did (UiFrame, plus the
//! crafting verdict exception) and ignores
//! menu-actions.

use std::path::PathBuf;

use proto::{HudViewT, InputKind, InputT, MenuRowKind, MenuViewT, MessageT};
use sim::ui::{MenuId, MenuStyle};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const KEY_F4: i32 = 0x1101 + 3;

fn key_input(c: char) -> InputT {
    key_code_input(c as i32)
}

fn key_code_input(code: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = code;
    input.pressed = true;
    input
}

fn text_input(text: &str) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Text;
    input.text = Some(text.to_string());
    input
}

fn menu_action(id: &str) -> InputT {
    text_input(&format!("menu-action:{id}"))
}

fn build_lab(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

fn kinds(msgs: &[MessageT]) -> Vec<&'static str> {
    msgs.iter()
        .map(|m| match m {
            MessageT::HudView(_) => "HudView",
            MessageT::MenuView(_) => "MenuView",
            MessageT::CraftRequirementsView(_) => "CraftRequirementsView",
            MessageT::UiFrame(_) => "UiFrame",
            _ => "Other",
        })
        .collect()
}

fn menu(msgs: &[MessageT]) -> &MenuViewT {
    msgs.iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(&**v),
            _ => None,
        })
        .expect("MenuView in flush")
}

fn hud(msgs: &[MessageT]) -> &HudViewT {
    msgs.iter()
        .find_map(|m| match m {
            MessageT::HudView(h) => Some(&**h),
            _ => None,
        })
        .expect("HudView in flush")
}

#[test]
fn modern_publish_payloads_and_menu_action_dispatch() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);

    // Gameplay: HudView + UiFrame, sidebar facts as data.
    let msgs = world.ui_messages(&reg);
    assert_eq!(kinds(&msgs), ["HudView", "UiFrame"]);
    let h = hud(&msgs);
    let labels: Vec<&str> = h
        .sidebar
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|l| l.label.as_deref())
        .collect();
    for want in [
        "Stam", "Speed", "Move", "Str", "Dex", "Power", "Int", "Per", "Safe",
        "Focus", "Mood", "Weariness", "Activity", "Pain", "Thirst", "Rest",
        "Hunger", "Weary Malus", "Place", "Lighting", "Weather", "Moon",
        "Date", "Time", "Weight",
    ] {
        assert!(labels.contains(&want), "HUD sidebar missing {want}: {labels:?}");
    }
    assert_eq!(h.body_parts.as_deref().map_or(0, |v| v.len()), 6);
    assert!(h.log.as_deref().map_or(0, |v| v.len()) <= 20);
    assert!(h.cell_w > 0 && h.cell_h > 0);

    // Inventory: HudView + MenuView + UiFrame.
    let msgs = world.apply_input(&reg, &key_input('i'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let v = menu(&msgs);
    assert_eq!(v.menu_id.as_deref(), Some("inventory"));
    assert_eq!(v.tabs.as_deref().map_or(0, |t| t.len()), 7);
    assert_eq!(v.tabs.as_deref().unwrap()[0].id.as_deref(), Some("tab-all"));
    assert!(v.tabs.as_deref().unwrap()[0].selected);
    assert_eq!(v.search_text.as_deref(), Some(""));
    assert_eq!(v.match_count, 8, "parity_lab carried stacks");
    let rows = v.rows.as_deref().unwrap_or(&[]);
    assert!(rows.iter().any(|r| r.kind == MenuRowKind::Heading));
    let items: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == MenuRowKind::Row)
        .collect();
    assert_eq!(items.len(), 8);
    assert!(items[0].selected);
    assert_eq!(items[0].ordinal, 0);
    assert_eq!(
        items[0].columns.as_deref().map_or(0, |c| c.len()),
        2,
        "weight/volume columns"
    );
    assert!(v.header_line.as_deref().unwrap_or("").contains("Weight"));
    let panels = v.panels.as_deref().unwrap_or(&[]);
    assert_eq!(panels.len(), 1);
    assert_eq!(
        panels[0].title.as_deref(),
        Some("WORN - pinned, always visible")
    );
    let detail = v.detail.as_deref().expect("detail pane");
    assert!(!detail.title.as_deref().unwrap_or("").is_empty());
    let buttons = detail.buttons.as_deref().unwrap_or(&[]);
    assert!(buttons.len() >= 2, "verbs + Examine: {buttons:?}");
    // M2: favorite/pin buttons follow Examine.
    let examine = buttons.iter().find(|b| b.id.as_deref() == Some("verb-examine")).expect("Examine");
    assert!(examine.action_keys.is_none());
    assert!(buttons.iter().any(|b| b.id.as_deref() == Some("uni-favorite")));
    assert!(buttons.iter().any(|b| b.id.as_deref() == Some("uni-pin")));
    for b in buttons.iter().filter(|b| b.id.as_deref().unwrap_or("").starts_with("verb-") && b.id.as_deref() != Some("verb-examine")) {
        let keys = b.action_keys.as_deref().unwrap_or(&[]);
        assert_eq!(keys.len(), 2, "verb button keys: {b:?}");
        assert_eq!(keys[0], KEY_ENTER);
    }
    assert!(buttons[0].selected, "primary verb marked");

    // Row selection via menu-action.
    let msgs = world.apply_input(&reg, &menu_action("inv-row-1"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).cursor, 1);

    // Tab selection via menu-action.
    let msgs = world.apply_input(&reg, &menu_action("tab-weapons"));
    let v = menu(&msgs);
    assert!(v.tabs.as_deref().unwrap()[1].selected);
    assert_eq!(v.match_count, 1, "only the glock is a weapon");
    let msgs = world.apply_input(&reg, &menu_action("tab-all"));
    assert_eq!(menu(&msgs).match_count, 8);

    // Section toggle via menu-action (heading id from
    // the payload itself).
    let heading_id = menu(&msgs)
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.kind == MenuRowKind::Heading)
        .and_then(|r| r.id.clone())
        .expect("a heading row");
    let msgs = world.apply_input(&reg, &menu_action(&heading_id));
    let collapsed = menu(&msgs)
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.id.as_deref() == Some(heading_id.as_str()))
        .expect("heading still present");
    assert!(collapsed.collapsed, "section collapsed: {collapsed:?}");
    assert!(collapsed.count > 0);
    let msgs = world.apply_input(&reg, &menu_action(&heading_id));
    let expanded = menu(&msgs)
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.id.as_deref() == Some(heading_id.as_str()))
        .expect("heading still present");
    assert!(!expanded.collapsed);

    // Unknown ids and non-menu-action Text publish nothing.
    assert!(world
        .apply_input(&reg, &menu_action("inv-row-999"))
        .is_empty());
    assert!(world.apply_input(&reg, &text_input("hello")).is_empty());

    // Crafting opens on the wildcard tab's FAVORITE
    // subtab (empty: no recipe selected, so no verdict
    // yet — the pre-slice-8 rule). Selecting the NESTED
    // subtab by menu-action publishes the full order:
    // HudView + MenuView + verdict + UiFrame.
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('&'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(
        menu(&msgs)
            .detail
            .as_deref()
            .expect("detail")
            .title
            .as_deref(),
        Some("(no recipe selected)")
    );
    let nested_sub = menu(&msgs)
        .subtabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|t| t.label.as_deref() == Some("NESTED"))
        .and_then(|t| t.id.clone())
        .expect("NESTED subtab");
    let msgs = world.apply_input(&reg, &menu_action(&nested_sub));
    assert_eq!(
        kinds(&msgs),
        ["HudView", "MenuView", "CraftRequirementsView", "UiFrame"]
    );
    let v = menu(&msgs);
    assert_eq!(v.menu_id.as_deref(), Some("crafting"));
    let tabs = v.tabs.as_deref().unwrap_or(&[]);
    assert!(!tabs.is_empty(), "category tabs");
    assert!(!v.subtabs.as_deref().unwrap_or(&[]).is_empty());
    let rows = v.rows.as_deref().unwrap_or(&[]);
    assert!(rows.len() <= 34, "windowed to PAGE: {}", rows.len());
    assert!(v.match_count > 0);
    let detail = v.detail.as_deref().expect("detail pane");
    assert!(detail.has_verdict);
    let groups: Vec<&str> = detail
        .groups
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|g| g.title.as_deref())
        .collect();
    assert_eq!(groups, ["BATCH", "SKILLS", "COMPONENTS", "TOOLS", "RESULT", "[-] RELATED RECIPES"]);
    let buttons = detail.buttons.as_deref().unwrap_or(&[]);
    // M2: favorite + craft + batch stepper + related jumps.
    assert!(buttons.len() >= 4, "{buttons:?}");
    assert_eq!(buttons[0].id.as_deref(), Some("craft-favorite"));
    assert_eq!(buttons[0].action_keys.as_deref(), Some(&['*' as i32][..]));
    assert_eq!(buttons[1].id.as_deref(), Some("craft-button"));
    assert_eq!(buttons[1].action_keys.as_deref(), Some(&[KEY_ENTER][..]));
    assert!(buttons.iter().any(|b| b.id.as_deref() == Some("craft-batch-plus")));
    // The payload verdict is the standalone verdict.
    let standalone = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::CraftRequirementsView(c) => Some(&**c),
            _ => None,
        })
        .expect("standalone verdict");
    let riding = v.requirements.as_deref().expect("payload verdict");
    assert_eq!(riding.recipe_id, standalone.recipe_id);
    assert_eq!(riding.met, standalone.met);

    // Can-craft checkbox via menu-action, on and off.
    let msgs = world.apply_input(&reg, &menu_action("craft-can-craft"));
    assert!(menu(&msgs)
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "can_craft_only"));
    let msgs = world.apply_input(&reg, &menu_action("craft-can-craft"));
    assert!(!menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "can_craft_only"));

    // Row + favourite-star via menu-action.
    let msgs = world.apply_input(&reg, &menu_action("craft-row-1"));
    assert_eq!(menu(&msgs).cursor, 1);
    let msgs = world.apply_input(&reg, &menu_action("craft-fav-0"));
    let row0 = menu(&msgs)
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.ordinal == 0)
        .expect("row 0");
    assert!(row0.favorite, "star toggled on: {row0:?}");
    assert_eq!(menu(&msgs).cursor, 0, "fav click selects its row");

    // Tab + subtab via menu-action (ids from payload).
    let second_tab = tabs[1].id.clone().expect("second tab id");
    let msgs = world.apply_input(&reg, &menu_action(&second_tab));
    assert!(menu(&msgs)
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|t| t.id.as_deref() == Some(second_tab.as_str()) && t.selected));
    if menu(&msgs).subtabs.as_deref().map_or(0, |s| s.len()) > 1 {
        let msgs = world.apply_input(&reg, &menu_action("craft-sub-1"));
        assert!(menu(&msgs).subtabs.as_deref().unwrap()[1].selected);
        world.apply_input(&reg, &menu_action("craft-sub-0"));
    }
    let first_tab = tabs[0].id.clone().expect("first tab id");
    world.apply_input(&reg, &menu_action(&first_tab));

    // Requirements menu: search an unmet recipe, attempt
    // it (Enter), the modal opens; menu-actions under it
    // are swallowed; backdrop closes it.
    for c in "/bandage".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_code_input(KEY_ENTER)); // commit filter
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER)); // attempt
    let v = menu(&msgs);
    let req = v.requirements.as_deref().expect("payload verdict");
    assert!(!req.met, "bandage is unmet from the lab set");
    assert!(req.requirements_open, "attempt opened the menu");
    assert!(world
        .apply_input(&reg, &menu_action("craft-row-0"))
        .is_empty());
    let msgs = world.apply_input(&reg, &menu_action("craft-req-backdrop"));
    assert_eq!(
        kinds(&msgs),
        ["HudView", "MenuView", "CraftRequirementsView", "UiFrame"]
    );
    assert!(
        !menu(&msgs)
            .requirements
            .as_deref()
            .expect("payload verdict")
            .requirements_open
    );

    // Character: HudView + MenuView + UiFrame.
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('@'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let v = menu(&msgs);
    assert_eq!(v.menu_id.as_deref(), Some("character"));
    assert_eq!(v.tabs.as_deref().map_or(0, |t| t.len()), 7);
    assert!(v
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|f| f == "body_map"));
    let body = &v.panels.as_deref().unwrap_or(&[])[0];
    let body_lines = body.lines.as_deref().unwrap_or(&[]);
    assert_eq!(body_lines.len(), 6);
    assert!(body_lines
        .iter()
        .all(|l| l.id.as_deref().unwrap_or("").starts_with("char-part-")));
    assert!(v
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|r| r.kind == MenuRowKind::Heading));
    let detail = v.detail.as_deref().expect("detail pane");
    assert!(detail.title.as_deref().unwrap_or("").contains('%'));
    let groups: Vec<&str> = detail
        .groups
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|g| g.title.as_deref())
        .collect();
    assert_eq!(groups, ["ARMOR ON THIS PART", "EFFECTS"]);

    // Tab / part / section via menu-action.
    let msgs = world.apply_input(&reg, &menu_action("char-tab-skills"));
    let v = menu(&msgs);
    assert!(v.tabs.as_deref().unwrap()[2].selected);
    assert!(
        !v.flags
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|f| f == "body_map"),
        "no body map on Skills"
    );
    let msgs = world.apply_input(&reg, &menu_action("char-part-0"));
    assert!(menu(&msgs)
        .detail
        .as_deref()
        .expect("detail")
        .title
        .as_deref()
        .unwrap_or("")
        .starts_with("HEAD"));
    let msgs = world.apply_input(
        &reg,
        &menu_action("char-heading-skills-trained"),
    );
    assert!(menu(&msgs)
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|r| r.id.as_deref() == Some("char-heading-skills-trained")
            && r.collapsed));
}

#[test]
fn classic_publish_unchanged_and_menu_action_ignored() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);

    // Gameplay + Inventory + Character: exactly UiFrame.
    assert_eq!(kinds(&world.ui_messages(&reg)), ["UiFrame"]);
    let msgs = world.apply_input(&reg, &key_input('i'));
    assert_eq!(kinds(&msgs), ["UiFrame"]);
    // Classic ignores menu-actions entirely.
    assert!(world
        .apply_input(&reg, &menu_action("tab-weapons"))
        .is_empty());
    assert!(world
        .apply_input(&reg, &menu_action("inv-row-1"))
        .is_empty());
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Crafting keeps only the pre-slice-8 verdict
    // exception (it opens on the empty FAVORITE subtab,
    // so the verdict appears once a recipe is selected
    // via the filter).
    let msgs = world.apply_input(&reg, &key_input('&'));
    assert_eq!(kinds(&msgs), ["UiFrame"]);
    for c in "/bandage".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(kinds(&msgs), ["CraftRequirementsView", "UiFrame"]);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('@'));
    assert_eq!(kinds(&msgs), ["UiFrame"]);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Per-menu Modern override under Classic global:
    // MenuView without HudView, dispatch live.
    world
        .ui
        .set_menu_override(MenuId::Inventory, Some(MenuStyle::Modern));
    let msgs = world.apply_input(&reg, &key_input('i'));
    assert_eq!(kinds(&msgs), ["MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("inventory"));
    let msgs = world.apply_input(&reg, &menu_action("tab-weapons"));
    assert_eq!(kinds(&msgs), ["MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).match_count, 1);
}

/// Slice 8b: every remaining Modern menu publishes
/// HudView + MenuView + UiFrame (interim guard gone);
/// mouse-only dispatch executes; Classic twins publish a
/// single UiFrame and ignore menu-actions.
#[test]
fn modern_8b_publish_and_dispatch_classic_unchanged() {
    // Transfer: publish, amount popup dispatch, take-all.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    for c in "hhhhg".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let msgs = world.ui_messages(&reg);
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("inventory"));
    let msgs = world.apply_input(&reg, &menu_action("tr-amount-option"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(
        menu(&msgs).panels.as_deref().map_or(0, |p| p.len()),
        3,
        "amount popup rides as third panel group"
    );
    // Modal: a row action behind the popup is ignored.
    let msgs = world.apply_input(&reg, &menu_action("tr-row-right-0"));
    assert!(msgs.is_empty(), "popup is modal: {msgs:?}");
    let msgs = world.apply_input(&reg, &menu_action("tr-prompt-half"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert!(world.ui.transfer_prompt().is_none(), "Esc cancels popup");
    let msgs = world.apply_input(&reg, &menu_action("tr-take-all"));
    // World-change messages ride ahead of the UI tail.
    assert_eq!(
        &kinds(&msgs)[kinds(&msgs).len() - 3..],
        ["HudView", "MenuView", "UiFrame"]
    );
    assert!(
        world.tile_stacks([4, 8, 0]).is_empty(),
        "take-all emptied the pile"
    );
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Palette (F4), look, wait, log: publish + menu ids.
    let msgs = world.apply_input(&reg, &key_code_input(0x1104));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("palette"));
    let msgs = world.apply_input(&reg, &menu_action("pal-row-0"));
    assert_eq!(world.ui_state(), sim::ui::UiState::VerbSelect);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("inventory"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input(';'));
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("look"));
    let msgs = world.apply_input(&reg, &key_input('e'));
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("extended-desc"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('|'));
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("wait"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('P'));
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("message-log"));
    let msgs = world.apply_input(&reg, &menu_action("rem-log-search"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Classic twins: single UiFrame; menu-action ignored;
    // F4 does nothing (no palette in Classic).
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    for c in "hhhhg".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let msgs = world.ui_messages(&reg);
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic pickup grid stands");
    let msgs = world.apply_input(&reg, &menu_action("tr-take-all"));
    assert!(msgs.is_empty(), "Classic ignores menu-action: {msgs:?}");
    assert_eq!(
        world.tile_items([4, 8, 0]).map(|t| t.1),
        Some(5),
        "nothing moved in Classic"
    );
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_code_input(0x1104));
    assert!(msgs.is_empty(), "Classic F4 is unbound: {msgs:?}");
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);
    let msgs = world.apply_input(&reg, &key_input(';'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic look grid stands");
}

/// M1: Help + List items publish HudView + MenuView +
/// UiFrame under global Modern (born live-published,
/// HUD seated, no Classic grid composite), dispatch
/// their mouse-only actions, and publish exactly one
/// UiFrame in Classic where menu-actions are ignored.
/// In-game Options via the palette publishes over
/// gameplay and Esc returns to the game.
#[test]
fn modern_m1_help_list_options_publish_and_dispatch() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_input('?'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let v = menu(&msgs);
    assert_eq!(v.menu_id.as_deref(), Some("help"));
    assert_eq!(v.tabs.as_deref().map_or(0, |t| t.len()), 3);
    assert!(v.match_count > 100);
    assert!(
        v.rows
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|r| r.kind == MenuRowKind::Heading),
        "context headings ride the payload"
    );
    let msgs = world.apply_input(&reg, &menu_action("help-tab-gameplay"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert!(menu(&msgs).tabs.as_deref().unwrap()[1].selected);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    let msgs = world.apply_input(&reg, &key_input('V'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let v = menu(&msgs);
    assert_eq!(v.menu_id.as_deref(), Some("list-items"));
    assert_eq!(v.tabs.as_deref().map_or(0, |t| t.len()), 3);
    assert!(
        v.flags
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|f| f.starts_with("highlight:")),
        "selected tile highlight flag: {:?}",
        v.flags
    );
    let msgs = world.apply_input(&reg, &menu_action("list-tab-both"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert!(menu(&msgs).tabs.as_deref().unwrap()[2].selected);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Palette Options over gameplay; Esc back to game.
    world.apply_input(&reg, &key_code_input(0x1104));
    for c in "options".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(world.ui_state(), sim::ui::UiState::Options);
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("options"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Classic twins: single UiFrame, menu-action ignored.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let msgs = world.apply_input(&reg, &key_input('?'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic Help grid stands");
    assert!(world
        .apply_input(&reg, &menu_action("help-tab-menus"))
        .is_empty());
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('V'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic list grid stands");
    assert!(world
        .apply_input(&reg, &menu_action("list-tab-both"))
        .is_empty());
}

/// M2: unified states publish HudView+MenuView+UiFrame
/// (no Classic grid interim): two-source `/`, drop-
/// adjacent `D` picker, compare-pin `I`, verb `W`.
#[test]
fn m2_unified_states_publish_hud_and_menu() {
    for (key, mode) in [
        ('/', "mode:two-source"),
        ('D', "mode:transfer"),
        ('I', "compare-pin"),
        ('W', "mode:verb"),
        ('i', "mode:browse"),
        ('g', "mode:transfer"),
        ('d', "mode:transfer"),
    ] {
        let (mut world, reg) = build_lab(MenuStyle::Modern);
        let msgs = world.apply_input(&reg, &key_input(key));
        assert_eq!(
            kinds(&msgs),
            ["HudView", "MenuView", "UiFrame"],
            "{key} publish shape"
        );
        let view = menu(&msgs);
        assert_eq!(view.menu_id.as_deref(), Some("inventory"), "{key} one screen");
        assert!(
            view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == mode),
            "{key} flag {mode}: {:?}", view.flags
        );
    }
}

/// M2b: Equipment publishes HudView -> MenuView -> UiFrame
/// with the doll id list + slot identity on the wire, and
/// menu-action dispatch (slot click, candidate swap) goes
/// through the live path. Classic never publishes it.
#[test]
fn m2b_equipment_publish_and_dispatch() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let id = |s: &str| reg.id_of(sim::defs::Kind::Item, s);
    world.carried_add(id("kevlar"));
    world.carried_add(id("vest_leather"));
    world.set_worn(id("kevlar"), true);
    world.apply_input(&reg, &key_input('i'));
    world.apply_input(&reg, &menu_action("uni-src-worn"));
    let msgs = world.apply_input(&reg, &menu_action("uni-equipment"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("equipment"));
    assert_eq!(
        view.doll_sprite_ids.as_deref().unwrap_or(&[]),
        ["player_male", "overlay_male_worn_kevlar"],
        "doll ids on the wire"
    );
    let slots = view.equip_slots.as_deref().unwrap_or(&[]);
    assert_eq!(slots.len(), 7, "seven slots");
    assert_eq!(slots[1].slot_id.as_deref(), Some("torso"));
    assert!(slots[1].selected, "Torso default selected");
    // Candidate click swaps through the live dispatch.
    let cand = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.label.as_deref().unwrap_or("").contains("leather vest"))
        .expect("leather vest candidate")
        .id
        .clone()
        .expect("candidate id");
    let msgs = world.apply_input(&reg, &menu_action(&cand));
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("equipment"), "stays open");
    assert!(world.is_worn(id("vest_leather")), "swap applied");
    assert!(!world.is_worn(id("kevlar")), "old item taken off");
}

/// M3: Bionics/Mutations/Medical/Body publish
/// HudView -> MenuView -> UiFrame with tabs/rows/detail
/// on the wire; menu-action dispatch (tabs, search,
/// headings, rows, treatment) goes through the live
/// path; Modern `+` publishes Equipment. Classic p/[/N/
/// {/+ publish the single UiFrame and ignore menu-actions.
#[test]
fn m3_character_family_publish_and_dispatch() {
    // Bionics.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.add_player_bionic("bio_ads");
    world.add_player_bionic("bio_faulty_grossfood");
    world.set_player_power(5_000, 10_000);
    let msgs = world.apply_input(&reg, &key_input('p'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let _ = hud(&msgs);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("bionics"));
    let tab_labels: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .map(|t| t.label.as_deref().unwrap_or("")).collect();
    assert_eq!(tab_labels, ["All", "Active", "Passive", "Faulty"]);
    assert!(view.header_line.as_deref().unwrap_or("").contains("Bionic Power:"));
    assert!(view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[])
        .iter().any(|b| b.id.as_deref() == Some("bio-activate")));
    let msgs = world.apply_input(&reg, &menu_action("bio-tab-faulty"));
    let view = menu(&msgs);
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some("Taste Fouler")));
    assert!(!view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some("Active Defense System")));
    // Search dispatch: click + type narrows, Esc clears.
    world.apply_input(&reg, &menu_action("bio-tab-all"));
    world.apply_input(&reg, &menu_action("bio-search"));
    let mut msgs = Vec::new();
    for c in "taste".chars() {
        msgs = world.apply_input(&reg, &key_input(c));
    }
    let view = menu(&msgs);
    assert_eq!(view.search_text.as_deref(), Some("taste"));
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "editing"));
    // Mutations.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.add_player_trait("BIOLUM1");
    world.add_player_trait("MYOPIC");
    let msgs = world.apply_input(&reg, &key_input('['));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("mutations"));
    let tab_labels: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .map(|t| t.label.as_deref().unwrap_or("")).collect();
    assert_eq!(tab_labels, ["All", "Positive", "Negative", "Activatable"]);
    let msgs = world.apply_input(&reg, &menu_action("mut-tab-negative"));
    let view = menu(&msgs);
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some("Near-Sighted")));
    // Medical + Body: one menu_id, tab flag flips.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.player_parts[1] = 40;
    world.carried_add(reg.id_of(sim::defs::Kind::Item, "bandages"));
    let msgs = world.apply_input(&reg, &key_input('N'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("medical"));
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:medical"));
    let msgs = world.apply_input(&reg, &menu_action("med-tab-body"));
    let view = menu(&msgs);
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:body"));
    let torso = view.rows.as_deref().unwrap_or(&[]).iter()
        .find(|r| r.id.as_deref() == Some("med-part-1")).expect("torso row");
    assert_eq!(torso.count, 40, "HP for the bar on the wire");
    // Treatment dispatch through Apply/heal.
    let msgs = world.apply_input(&reg, &menu_action("med-part-1"));
    let view = menu(&msgs);
    let treat = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[])
        .iter().find(|b| b.id.as_deref().unwrap_or("").starts_with("med-treat-"))
        .expect("treatment button").id.clone().unwrap();
    world.apply_input(&reg, &menu_action(&treat));
    assert!(world.player_effects.iter().any(|e| e.id == "bandaged"));
    // Modern + publishes Equipment.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_input('+'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("equipment"));
    // Classic: single UiFrame, menu-actions ignored.
    for opener in ['p', '[', 'N', '{', '+'] {
        let (mut world, reg) = build_lab(MenuStyle::Classic);
        let msgs = world.apply_input(&reg, &key_input(opener));
        assert_eq!(kinds(&msgs), ["UiFrame"], "Classic {opener} single frame");
        let state = world.ui_state();
        let msgs = world.apply_input(&reg, &menu_action("bio-tab-faulty"));
        assert!(msgs.is_empty(), "Classic ignores menu-action {opener}");
        assert_eq!(world.ui_state(), state);
    }
}

/// M4: Construction/Zones publish HudView -> MenuView ->
/// UiFrame with tabs/sections/detail on the wire;
/// menu-action dispatch (tabs, headings, search, type
/// tab) goes through the live path; unified sources
/// Adjacent/Vehicle/Container dispatch live. Classic
/// */Y publish the single UiFrame and ignore menu-actions.
#[test]
fn m4_construction_zones_publish_and_dispatch() {
    // Construction.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.carried_add(reg.id_of(sim::defs::Kind::Item, "chair_wood"));
    let msgs = world.apply_input(&reg, &key_input('*'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let _ = hud(&msgs);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("construction"));
    assert!(view.tabs.as_deref().unwrap_or(&[]).iter()
        .any(|t| t.label.as_deref() == Some("Furniture")));
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.id.as_deref() == Some("con-head-can")));
    assert!(view.requirements.is_some(), "requirements payload on the wire");
    let msgs = world.apply_input(&reg, &menu_action("con-search"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "editing"));
    let mut msgs = Vec::new();
    for c in "wooden chair".chars() {
        msgs = world.apply_input(&reg, &key_input(c));
    }
    let view = menu(&msgs);
    assert_eq!(view.search_text.as_deref(), Some("wooden chair"));
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some("Place a wooden chair")));
    assert!(view.requirements.as_ref().unwrap().met);
    // Target prompt still publishes MenuView + HUD.
    world.apply_input(&reg, &key_code_input(0x1002)); // commit filter
    let msgs = world.apply_input(&reg, &key_code_input(0x1002)); // build
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "target"));
    world.apply_input(&reg, &key_code_input(0x1001)); // cancel target
    world.apply_input(&reg, &key_code_input(0x1001)); // close

    // Zones.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_input('Y'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("zones"));
    let tab_labels: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .map(|t| t.label.as_deref().unwrap_or("")).collect();
    assert_eq!(tab_labels, ["Zones", "Zone types"]);
    let msgs = world.apply_input(&reg, &menu_action("zone-tab-types"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:types"));
    // Modal flow publishes too (type picker via `a`).
    world.apply_input(&reg, &menu_action("zone-tab-zones"));
    let msgs = world.apply_input(&reg, &key_input('a'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "mode:type-pick"));
    world.apply_input(&reg, &key_code_input(0x1001));
    world.apply_input(&reg, &key_code_input(0x1001));

    // Unified sources dispatch live (browse + two-source).
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('i'));
    for slug in ["adjacent", "vehicle", "container"] {
        let msgs = world.apply_input(&reg, &menu_action(&format!("uni-src-{slug}")));
        assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"], "{slug}");
        assert!(
            menu(&msgs).flags.as_deref().unwrap_or(&[])
                .iter().any(|f| f == &format!("source-a:{slug}")),
            "{slug} source flag"
        );
    }
    world.apply_input(&reg, &key_code_input(0x1001));
    world.apply_input(&reg, &key_input('/'));
    let msgs = world.apply_input(&reg, &menu_action("uni-adv-src-adjacent"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[])
        .iter().any(|f| f == "source-a:adjacent"));
    let msgs = world.apply_input(&reg, &menu_action("uni-adv-src-vehicle"));
    let notes = format!("{:?}", menu(&msgs).detail.as_ref().unwrap().notes);
    assert!(notes.contains("dragging a vehicle"), "vehicle refusal: {notes}");

    // Classic: single UiFrame, menu-actions ignored.
    for opener in ['*', 'Y'] {
        let (mut world, reg) = build_lab(MenuStyle::Classic);
        let msgs = world.apply_input(&reg, &key_input(opener));
        assert_eq!(kinds(&msgs), ["UiFrame"], "Classic {opener} single frame");
        let state = world.ui_state();
        let msgs = world.apply_input(&reg, &menu_action("con-head-missing"));
        assert!(msgs.is_empty(), "Classic ignores menu-action {opener}");
        assert_eq!(world.ui_state(), state);
    }
}

/// M5: Overmap publishes HudView -> MenuView -> UiFrame
/// with MenuGrid sprite cells + tabs/detail/buttons;
/// menu-action dispatch (cell inspect, tabs, note rows,
/// overlay toggles) goes through the live path; Zones
/// footprint is MenuGrid (no panel-lines interim).
/// Classic `m` publishes the single UiFrame and ignores
/// menu-actions (glyph grid parity unchanged).
#[test]
fn m5_overmap_grid_publish_and_dispatch() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_input('m'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let _ = hud(&msgs);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("overmap"));
    let grid = view.grid.as_deref().expect("MenuGrid on the wire");
    assert!(grid.width >= 9 && grid.height >= 7, "grid window {}x{}", grid.width, grid.height);
    let cells = grid.cells.as_deref().unwrap_or(&[]);
    assert_eq!(cells.len(), (grid.width * grid.height) as usize);
    assert!(cells.iter().any(|c| c.selected));
    assert!(
        view.panels
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|p| p.title.as_deref() == Some("LEGEND")),
        "legend panel with sprite swatches"
    );
    // Cell click inspects.
    let msgs = world.apply_input(&reg, &menu_action("ovm-cell_2_0"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(world.overmap_view(&reg).cursor, [2, 0, 0]);
    // Notes tab (empty), Danger tab, Overlays tab + toggle.
    let msgs = world.apply_input(&reg, &menu_action("ovm-tab-notes"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:notes"));
    let msgs = world.apply_input(&reg, &menu_action("ovm-tab-map"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:map"));
    // Add a danger note at the cursor via Classic keys.
    for c in "0Ncache".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    for c in "R2".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    let msgs = world.apply_input(&reg, &menu_action("ovm-tab-danger"));
    let view = menu(&msgs);
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:danger"));
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter().any(|r| {
            r.label.as_deref().unwrap_or("").contains("cache")
        }),
        "danger tab lists the danger note"
    );
    let msgs = world.apply_input(&reg, &menu_action("ovm-tab-overlays"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:overlays"));
    // Toggle overlays off/on through the Classic O key path
    // (button action_keys in the document; menu-action row
    // here drives the same toggle dispatch).
    let before = world.ui.overmap_toggles().overlays;
    world.apply_input(&reg, &menu_action("ovm-toggle-overlays"));
    assert_ne!(world.ui.overmap_toggles().overlays, before, "overlay toggle flips");
    world.apply_input(&reg, &menu_action("ovm-toggle-overlays"));
    // Search entry publishes edit_text/search_text.
    world.apply_input(&reg, &menu_action("ovm-tab-map"));
    world.apply_input(&reg, &key_input('/'));
    let mut msgs = Vec::new();
    for c in "cache".chars() {
        msgs = world.apply_input(&reg, &key_input(c));
    }
    let view = menu(&msgs);
    assert_eq!(view.search_text.as_deref(), Some("cache"));
    assert_eq!(view.edit_text.as_deref(), Some("cache"));
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    world.apply_input(&reg, &key_code_input(KEY_ENTER)); // confirm search results
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Zones footprint is MenuGrid now.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    // Create one zone through the manager flow (M4 staging).
    for c in "Ya/No Auto Pickup".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    for c in "llj".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    let msgs = world.ui_messages(&reg);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("zones"));
    let grid = view.grid.as_deref().expect("zones footprint MenuGrid");
    assert!(grid.width > 0 && grid.height > 0);
    let cells = grid.cells.as_deref().unwrap_or(&[]);
    assert_eq!(cells.len(), (grid.width * grid.height) as usize);
    assert!(
        cells.iter().any(|c| c.class.as_deref().unwrap_or("").contains("zone")),
        "zone-tinted footprint cells"
    );
    assert!(
        cells.iter().any(|c| c.tile_id.as_deref().unwrap_or("").starts_with("t_")),
        "terrain sprite ids in footprint cells"
    );
    assert!(
        !view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f.contains("panel-lines")),
        "panel-lines interim retired"
    );

    // Classic: single UiFrame, menu-actions ignored.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let msgs = world.apply_input(&reg, &key_input('m'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic m single frame");
    let msgs = world.apply_input(&reg, &menu_action("ovm-cell_1_0"));
    assert!(msgs.is_empty(), "Classic ignores menu-action");
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 0]);
}

fn build_npc_lab(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("npc_lab")).expect("npc_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

/// M6 Society publish: Missions/Factions/Chat/Dialogue/
/// Trade publish HudView + MenuView + UiFrame in order,
/// menu-action dispatch routes tabs/search/rows/side
/// buttons through the centralized executors, Classic
/// publishes one UiFrame and ignores menu-actions.
#[test]
fn m6_society_publish_and_dispatch() {
    // Missions empty + populated dispatch.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_input('M'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("missions"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 3);
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty());
    assert!(view.list_note.as_deref().unwrap_or("").contains("no active"));
    let msgs = world.apply_input(&reg, &menu_action("mis-tab-completed"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:completed"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));

    // Factions: five tabs, other list, search dispatch.
    let msgs = world.apply_input(&reg, &key_input('#'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("factions"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 5);
    let msgs = world.apply_input(&reg, &menu_action("fac-tab-other"));
    let view = menu(&msgs);
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some("Prisoners")));
    world.apply_input(&reg, &menu_action("fac-search"));
    let mut msgs = Vec::new();
    for c in "pris".chars() {
        msgs = world.apply_input(&reg, &key_input(c));
    }
    let view = menu(&msgs);
    assert_eq!(view.search_text.as_deref(), Some("pris"));
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "editing"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE)); // clear
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE)); // close
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Chat -> Dialogue -> Trade via menu-actions.
    let (mut world, reg) = build_npc_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_input('C'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("chat"));
    let msgs = world.apply_input(&reg, &menu_action("chat-row-0"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("dialogue"));
    assert!(view.panels.as_deref().unwrap_or(&[]).iter()
        .any(|p| p.title.as_deref() == Some("SPEECH")));
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    let enabled = |id: &str| buttons.iter()
        .find(|b| b.id.as_deref() == Some(id)).unwrap().enabled;
    assert!(enabled("dlg-act-trade") && enabled("dlg-act-ask") && enabled("dlg-act-follow"));
    assert!(!enabled("dlg-act-wait") && !enabled("dlg-act-give"));
    // Forged grey-button click: no-op, still dialogue.
    let msgs = world.apply_input(&reg, &menu_action("dlg-act-give"));
    assert!(msgs.is_empty(), "grey Give click publishes nothing");
    assert_eq!(world.ui_state(), sim::ui::UiState::Dialogue);
    let msgs = world.apply_input(&reg, &menu_action("dlg-act-trade"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("trade"));
    assert!(!view.rows.as_deref().unwrap_or(&[]).is_empty(), "NPC pane");
    assert!(!view.rows_b.as_deref().unwrap_or(&[]).is_empty(), "player pane");
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "focus:npc"));
    // Clicking the selected focused row marks it
    // (Classic grid click shape).
    let msgs = world.apply_input(&reg, &menu_action("trd-npc-0"));
    let view = menu(&msgs);
    assert!(view.rows.as_deref().unwrap_or(&[])[0]
        .checked_text.as_deref().unwrap_or("").contains("[1]"), "marked");
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Classic: single UiFrame, menu-actions ignored.
    let (mut world, reg) = build_npc_lab(MenuStyle::Classic);
    let msgs = world.apply_input(&reg, &key_input('M'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic M single frame");
    let msgs = world.apply_input(&reg, &menu_action("mis-tab-completed"));
    assert!(msgs.is_empty(), "Classic ignores menu-action");
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &key_input('C'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic C single frame");
}

/// M7 Managers hub + Diary publish: HudView + MenuView
/// + UiFrame in order, tab/search/row/detail dispatch
/// through the centralized executors, Classic publishes
/// one UiFrame and ignores menu-actions.
#[test]
fn m7_managers_diary_publish_and_dispatch() {
    // Hub via palette entry (path preserved), empty leg.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.apply_input(&reg, &key_code_input(KEY_F4));
    for c in "safe mode".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(world.ui_state(), sim::ui::UiState::Safemode);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("managers"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 5);
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:safemode"));
    assert!(view.list_note.as_deref().unwrap_or("").contains("inactive"));
    // Tab click to Distraction (clean switch, no prompt).
    let msgs = world.apply_input(&reg, &menu_action("mgr-tab-distraction"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(world.ui_state(), sim::ui::UiState::Distraction);
    assert_eq!(menu(&msgs).rows.as_deref().map_or(0, |r| r.len()), 16);
    // Search dispatch narrows the 15 rows.
    world.apply_input(&reg, &menu_action("mgr-search"));
    let mut msgs = Vec::new();
    for c in "noise".chars() {
        msgs = world.apply_input(&reg, &key_input(c));
    }
    let view = menu(&msgs);
    assert_eq!(view.search_text.as_deref(), Some("noise"));
    assert_eq!(view.rows.as_deref().map_or(0, |r| r.len()), 1);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE)); // clear
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE)); // close
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Diary empty -> page -> scores/kills tabs.
    let msgs = world.apply_input(&reg, &key_input(')'));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("diary"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 3);
    assert!(view.list_note.as_deref().unwrap_or("").contains("No diary entries"));
    let msgs = world.apply_input(&reg, &menu_action("dia-new"));
    assert_eq!(menu(&msgs).rows.as_deref().map_or(0, |r| r.len()), 1);
    let msgs = world.apply_input(&reg, &menu_action("dia-tab-kills"));
    assert_eq!(world.ui_state(), sim::ui::UiState::Scores);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:kills"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE)); // back to Diary
    assert_eq!(world.ui_state(), sim::ui::UiState::Diary);
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Classic: single UiFrame, menu-actions ignored.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let msgs = world.apply_input(&reg, &key_input(')'));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic diary single frame");
    let msgs = world.apply_input(&reg, &menu_action("dia-tab-kills"));
    assert!(msgs.is_empty(), "Classic ignores menu-action");
    assert_eq!(world.ui_state(), sim::ui::UiState::Diary);
}

/// M8 Chargen + worldgen publish: HudView + MenuView
/// + UiFrame in order from the MainMenu New Game /
/// World entries, step/category tab + stepper/search
/// dispatch through the centralized executor, Classic
/// publishes one UiFrame and ignores menu-actions.
/// (No sim grid in Modern: the engine draws the
/// document from this payload — menu_view_gate.)
#[test]
fn m8_chargen_worldgen_publish_and_dispatch() {
    let build_menu = |style: MenuStyle| {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let mut scene =
            Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
        scene.ui_start = Some("main-menu".to_string());
        let mut world = World::from_scene(&reg, &scene).expect("world builds");
        world.snapshot(&reg);
        world.ui.set_menu_style(style);
        (world, reg)
    };
    // World entry -> worldgen document -> Monsters tab
    // -> search -> Mods tab -> back -> create.
    let (mut world, reg) = build_menu(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('w'));
    let msgs = world.apply_input(&reg, &menu_action("rem-menu-item-0"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGen);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("worldgen"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 5);
    let msgs = world.apply_input(&reg, &menu_action("wg-tab-monsters"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGenOptions);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[])
        .iter().any(|f| f == "tab:monsters"));
    world.apply_input(&reg, &menu_action("wg-search"));
    let mut msgs = Vec::new();
    for c in "seed".chars() {
        msgs = world.apply_input(&reg, &key_input(c));
    }
    assert_eq!(menu(&msgs).search_text.as_deref(), Some("seed"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let msgs = world.apply_input(&reg, &menu_action("wg-tab-mods"));
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGenMods);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[])
        .iter().any(|f| f == "tab:mods"));
    world.apply_input(&reg, &menu_action("wg-tab-world"));
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGen);
    world.apply_input(&reg, &menu_action("wg-create"));
    let msgs = world.apply_input(&reg, &menu_action("wg-confirm-yes"));
    assert_eq!(world.ui_state(), sim::ui::UiState::MainMenu);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("main-menu"));

    // New Game entry -> worldgen -> chargen steps ->
    // stat stepper dispatch.
    world.apply_input(&reg, &key_input('n'));
    world.apply_input(&reg, &menu_action("rem-menu-item-0"));
    world.apply_input(&reg, &menu_action("wg-create"));
    let msgs = world.apply_input(&reg, &menu_action("wg-confirm-yes"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(world.ui_state(), sim::ui::UiState::CharGen);
    let view = menu(&msgs);
    assert_eq!(view.menu_id.as_deref(), Some("chargen"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 6);
    let msgs = world.apply_input(&reg, &menu_action("cg-step-stats"));
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[])
        .iter().any(|f| f == "step:stats"));
    let msgs = world.apply_input(&reg, &menu_action("cg-stat-0-plus"));
    let view = menu(&msgs);
    assert_eq!(
        view.rows.as_deref().unwrap_or(&[])[0]
            .columns.as_deref().unwrap_or(&[])[0],
        "9",
        "stepper dispatch raises STR"
    );
    // Templates + world-manage documents publish too.
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    world.apply_input(&reg, &key_input('y'));
    assert_eq!(world.ui_state(), sim::ui::UiState::MainMenu);
    world.apply_input(&reg, &key_input('n'));
    let msgs = world.apply_input(&reg, &menu_action("rem-menu-item-1"));
    assert_eq!(world.ui_state(), sim::ui::UiState::TemplateSelect);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("templates"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    world.apply_input(&reg, &key_input('w'));
    let msgs = world.apply_input(&reg, &menu_action("rem-menu-item-1"));
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldManage);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("world-manage"));

    // Classic: single UiFrame, menu-actions ignored.
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    world.apply_input(&reg, &key_input('n'));
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic worldgen single frame");
    let msgs = world.apply_input(&reg, &menu_action("wg-tab-monsters"));
    assert!(msgs.is_empty(), "Classic ignores menu-action");
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGen);
}

/// M9 live publish: ActionMenu -> debug tabs ->
/// wish/editmap and minigames publish HudView+MenuView+
/// UiFrame and dispatch menu-actions; Classic single
/// frame, menu-actions ignored.
#[test]
fn m9_debug_editmap_minigames_publish_and_dispatch() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("action-menu"));
    let idx = world.ui.action_menu_rows().iter()
        .position(|e| e.label.starts_with("Debug")).expect("Debug row");
    let msgs = world.apply_input(&reg, &menu_action(&format!("act-row-{idx}")));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("debug"));
    assert_eq!(menu(&msgs).tabs.as_deref().map_or(0, |t| t.len()), 3);
    let msgs = world.apply_input(&reg, &menu_action("dbg-tab-editmap"));
    assert_eq!(world.ui_state(), sim::ui::UiState::EditMap);
    assert!(menu(&msgs).grid.is_some(), "editmap MenuGrid");
    let msgs = world.apply_input(&reg, &menu_action("dbg-tab-wish"));
    assert_eq!(world.ui_state(), sim::ui::UiState::DebugPick);
    assert!(menu(&msgs).flags.as_deref().unwrap_or(&[])
        .iter().any(|f| f == "tab:wish"));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Minigames publish + dispatch.
    let id = reg.id_of(sim::Kind::Item, "portable_game");
    world.carried_add(id);
    world.apply_input(&reg, &key_input('a'));
    for _ in 0..40 {
        if world.ui_grid().row_strings().iter()
            .any(|r| r.contains("> handheld game system")) { break; }
        world.apply_input(&reg, &key_input('j'));
    }
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(menu(&msgs).menu_id.as_deref(), Some("minigame"));
    let msgs = world.apply_input(&reg, &menu_action("game-row-2"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    assert!(menu(&msgs).grid.is_some(), "sokoban board grid");
    let msgs = world.apply_input(&reg, &menu_action("game-pad-right"));
    assert_eq!(kinds(&msgs), ["HudView", "MenuView", "UiFrame"]);
    world.apply_input(&reg, &menu_action("game-quit"));
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Classic twin: single frame, menu-action ignored.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let msgs = world.apply_input(&reg, &key_code_input(KEY_ENTER));
    assert_eq!(kinds(&msgs), ["UiFrame"], "Classic action menu single frame");
    let msgs = world.apply_input(&reg, &menu_action("act-row-0"));
    assert!(msgs.is_empty(), "Classic ignores menu-action");
}
