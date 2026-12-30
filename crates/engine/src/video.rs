//! Video settings (video-options plan, slice 1): window mode +
//! resolution, owned by the engine — only the engine can see
//! monitors, apply a mode, or know the size before any sim
//! connects. Decisions D1-D8 all A (Joey, 2026-12-14): Windowed
//! 1280x720 default, borderless = native-resolution borderless
//! fullscreen, no refresh-rate row (exclusive picks the highest
//! refresh at the chosen size), resolution list from the
//! monitor's modes at >=800x600, settings in the platform config
//! dir, dragged windowed size remembered (not position), no
//! Alt+Enter. Slice 4 adds the keep/revert confirm (D7): an
//! exclusive-fullscreen change applies at once but persists
//! only on Keep, auto-reverting after 15 s — the pure
//! decision/deadline logic lives here, the window/timer work
//! in `App`. The Options rows are slices 2-3.
//!
//! Sizes are physical pixels end to end (what the surface
//! renders), matching the plan's §2.3.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::wasd::{ControlScheme, WasdRemaps, WASD_CHORD_WINDOW_DEFAULT_MS, WASD_CHORD_WINDOW_MAX_MS};

/// Smallest resolution the Options list offers (D4): below this
/// the grid menus stop fitting.
pub const MIN_RESOLUTION: (u32, u32) = (800, 600);

/// Sanity cap for a size read from the settings file or CLI: far
/// above any real display, low enough that a hand-edited file
/// cannot ask the surface for an absurd allocation.
const MAX_DIMENSION: u32 = 16384;

/// Settings-file format version written by `save`.
const SETTINGS_VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    Windowed,
    /// Borderless fullscreen at the monitor's native resolution
    /// (D2): no resolution of its own.
    Borderless,
    /// Exclusive fullscreen at the chosen resolution (D3:
    /// highest refresh the monitor offers at that size).
    Fullscreen,
}

impl WindowMode {
    /// The CLI / settings-file spelling.
    pub fn name(self) -> &'static str {
        match self {
            WindowMode::Windowed => "windowed",
            WindowMode::Borderless => "borderless",
            WindowMode::Fullscreen => "fullscreen",
        }
    }

    pub fn parse(s: &str) -> Option<WindowMode> {
        match s {
            "windowed" => Some(WindowMode::Windowed),
            "borderless" => Some(WindowMode::Borderless),
            "fullscreen" => Some(WindowMode::Fullscreen),
            _ => None,
        }
    }
}

/// Ambient-occlusion mode (AO-modes lane, Joey
/// 2026-12-15: "the option to use gtao and the base ao we
/// had before in the video menu"). One three-way Video
/// row; semantics, with no double AO:
///
/// - `Base`: pre-RTAO behaviour — 4-cell occupancy AO in
///   the SW + hwrt shade, per-corner mesher AO on raster,
///   no post pass (today's `CDDA_VOXEL_RTAO=0` path).
/// - `Gtao`: a depth-only GTAO (ground-truth ambient
///   occlusion: horizon integration over the depth
///   buffer, normals from depth derivatives, no G-buffer)
///   post pass over world colour+depth for both renderer
///   families, before billboards/fx; RT shade AO (RTAO
///   and occupancy) off entirely. Raster per-corner
///   fine-prop mesher AO stays — a declared gap.
/// - `RayTraced`: the merged RTAO (8 cosine-weighted
///   hemisphere rays, SW + hwrt parity); raster falls
///   back to `Base`.
///
/// Assistant default (Joey's to flip): the default stays
/// `RayTraced`, so goldens do not move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AoMode {
    Base,
    Gtao,
    #[default]
    #[serde(rename = "ray-traced")]
    RayTraced,
}

impl AoMode {
    /// The settings-file / env spelling.
    pub fn name(self) -> &'static str {
        match self {
            AoMode::Base => "base",
            AoMode::Gtao => "gtao",
            AoMode::RayTraced => "ray-traced",
        }
    }

    /// The Options row label.
    pub fn label(self) -> &'static str {
        match self {
            AoMode::Base => "Base",
            AoMode::Gtao => "GTAO",
            AoMode::RayTraced => "Ray-traced",
        }
    }

    pub fn parse(s: &str) -> Option<AoMode> {
        match s {
            "base" => Some(AoMode::Base),
            "gtao" => Some(AoMode::Gtao),
            "ray-traced" | "rt" | "rtao" => Some(AoMode::RayTraced),
            _ => None,
        }
    }
}

/// Anti-aliasing mode (TAA lane, Joey 2026-12-16: "add
/// taa to the video options menu"). One two-way Video
/// row after Ambient occlusion:
///
/// - `Off`: no anti-aliasing — the pre-lane frame,
///   byte-identical (no jitter, no resolve pass).
/// - `Taa`: temporal anti-aliasing — sub-pixel Halton
///   jitter in every renderer path (HW RT / SW RT /
///   raster) plus a history-accumulation resolve over
///   the composed world frame, before UI/HUD/menu
///   compositing, so text is never touched
///   (`crate::taa`). No-ops at `render_scale > 1`
///   (the deliberate pixel look) and, once FSR dispatch
///   is live, under FSR (FSR's own temporal accumulation
///   wins; today dispatch is a stub falling back to
///   native, so TAA still runs).
///
/// Assistant default (Joey's to flip): `Off` — temporal
/// feel/perf are unverifiable on this VM, so it ships
/// default-off behind the row (Joey's default-off rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AaMode {
    #[default]
    Off,
    Taa,
}

impl AaMode {
    /// The settings-file / CLI spelling.
    pub fn name(self) -> &'static str {
        match self {
            AaMode::Off => "off",
            AaMode::Taa => "taa",
        }
    }

    /// The Options row label.
    pub fn label(self) -> &'static str {
        match self {
            AaMode::Off => "Off",
            AaMode::Taa => "TAA",
        }
    }

    pub fn parse(s: &str) -> Option<AaMode> {
        match s {
            "off" => Some(AaMode::Off),
            "taa" => Some(AaMode::Taa),
            _ => None,
        }
    }
}

/// Does the TAA resolve actually run for this frame?
/// The effective-AA decision, in one place: the row
/// says TAA, the frame renders at native scale
/// (`render_scale > 1` is the deliberate pixel look —
/// TAA no-ops there, assistant default), and FSR
/// dispatch is not live (when it is, FSR's temporal
/// accumulation owns the frame and TAA stands down;
/// today `crate::fsr::dispatch_live()` is false, so
/// TAA runs even with an FSR mode env-selected).
pub fn taa_effective(aa: AaMode, render_scale: u32, fsr_dispatch_live: bool) -> bool {
    aa == AaMode::Taa && render_scale <= 1 && !fsr_dispatch_live
}

/// Menu presentation style (fork Modern-UI publish plan
/// §2.4, F0 2026-12-29): the engine-owned copy of the
/// sim's `MenuStyle`. Classic is the default — sim
/// parity, adding the setting changes nothing until the
/// Options radios move it. Serialised lowercase in the
/// settings file ("classic" / "modern").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UiMenuStyle {
    #[default]
    Classic,
    Modern,
}

impl UiMenuStyle {
    /// The settings-file spelling.
    pub fn name(self) -> &'static str {
        match self {
            UiMenuStyle::Classic => "classic",
            UiMenuStyle::Modern => "modern",
        }
    }

    pub fn parse(s: &str) -> Option<UiMenuStyle> {
        match s {
            "classic" => Some(UiMenuStyle::Classic),
            "modern" => Some(UiMenuStyle::Modern),
            _ => None,
        }
    }

    /// The wire form (`proto::MenuStyle`).
    pub fn to_wire(self) -> proto::MenuStyle {
        match self {
            UiMenuStyle::Classic => proto::MenuStyle::Classic,
            UiMenuStyle::Modern => proto::MenuStyle::Modern,
        }
    }

    /// A wire style: `Some` for Classic/Modern, `None`
    /// for an unknown future value (open enum) — the
    /// caller then keeps its current style, never a
    /// panic.
    pub fn from_wire(style: proto::MenuStyle) -> Option<UiMenuStyle> {
        match style {
            proto::MenuStyle::Classic => Some(UiMenuStyle::Classic),
            proto::MenuStyle::Modern => Some(UiMenuStyle::Modern),
            _ => None,
        }
    }
}

/// The three menus that can carry a per-menu style
/// override (plan §2.4 [AD]: mirror the sim's three
/// override rows — Inventory / Crafting / Character —
/// no more until equivalence demands it), in
/// `menu_style_overrides` slot order. The spellings are
/// the MenuView `menu_id`s the wire override carries.
pub const UI_STYLE_OVERRIDE_IDS: [&str; 3] = ["inventory", "crafting", "character"];

/// The engine's video settings: what the window opens as, and
/// what the Options screen (slice 2) will edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSettings {
    pub mode: WindowMode,
    /// Chosen resolution, physical pixels. Drives exclusive
    /// fullscreen and, until a drag says otherwise, the windowed
    /// size. Ignored in borderless (native resolution, D2).
    pub resolution: (u32, u32),
    /// Last dragged windowed size (D6: size remembered, position
    /// not). `None` = the windowed size is `resolution`.
    pub windowed_size: Option<(u32, u32)>,
    /// Ambient-occlusion mode (AO-modes lane, 2026-12-15).
    pub ao: AoMode,
    /// Anti-aliasing mode (TAA lane, 2026-12-16).
    pub aa: AaMode,
    /// Wall cutaway toggle (Joey, 2026-12-24, D7=A):
    /// camera-facing room walls stub down. Default ON.
    pub wall_cutaway: bool,
    /// Live emitters toggle (Addendum 11 live wiring, Joey
    /// option C 2026-12-26): declared lamps/headlights/
    /// flashlights transport real light. DEFAULT ON —
    /// Joey's explicit exception 2026-12-26 to his
    /// default-off rule for PC-unverified work (same shape
    /// as hw RT default-on); PC frame-time at MAX_EMITTERS
    /// shadow rays remains his acceptance. Env/CLI off
    /// still wins.
    pub live_emitters: bool,
    /// Wall panels (fine walls) toggle (wall-line menu
    /// lane, Joey 2026-12-29): W1 wall-line seating
    /// (inset fine panels for house-core walls/doors/
    /// windows). DEFAULT OFF — D8 stands, the menu row
    /// does not flip it (dense-city fine meshing stays
    /// expensive until greedy/LOD lands; PC frame-time
    /// is Joey's acceptance). Env
    /// `CDDA_VOXEL_WALL_LINE` above it wins both ways.
    pub wall_panels: bool,
    /// First-person camera toggle (first-person plan
    /// Phase 3, Joey 2026-12-29): eye-level camera with
    /// pointer-lock mouse-look and camera-relative
    /// arrows/numpad in MapInput. DEFAULT OFF — live FP
    /// is PC-unverified (pointer lock, frame time), so
    /// the default-off rule applies with no exception;
    /// the F6 toggle key flips this same setting. Env
    /// `CDDA_VOXEL_FIRST_PERSON` above it wins both ways.
    pub first_person: bool,
    /// Show held item toggle (held-item plan Version 1
    /// item 6, 2026-12-30): the wielded item's sprite
    /// at the bottom of the first-person view (orbit
    /// never draws it). DEFAULT ON [AD: plan intent —
    /// shown in FP unless turned off; the viewmodel
    /// only exists inside FP, which is itself default
    /// off, so no separate default-off exception is
    /// needed]. Env `CDDA_VOXEL_SHOW_HELD_ITEM` above
    /// it wins both ways.
    pub show_held_item: bool,
    /// Control scheme (first-person plan Phase 3b, Joey
    /// 2026-12-29): Classic keys (default — adding the
    /// row changes nothing) or the WASD scheme
    /// (camera-relative WASD + diagonal chords,
    /// wield/apply/smash/drop on the rebindable keys
    /// below; MapInput only, menus raw). Env
    /// `CDDA_VOXEL_CONTROL_SCHEME` above it wins both
    /// ways. This settings file is also the fork's
    /// config entry (the fork has no engine menu).
    pub control_scheme: ControlScheme,
    /// The WASD scheme's four rebindable keys (Phase
    /// 3b): defaults h/j/k/l. Settings-file only until
    /// a rebind UI is mockup-approved; a conflicting or
    /// invalid set in the file falls back to the
    /// defaults wholesale (field fallback, like every
    /// other field here).
    pub wasd_remaps: WasdRemaps,
    /// The WASD chord window in milliseconds (Phase
    /// 3b, plan: 60 ms tunable): how long the first
    /// WASD press waits for a perpendicular key.
    /// Settings-file only; clamped to
    /// `WASD_CHORD_WINDOW_MAX_MS` on load.
    pub wasd_chord_window_ms: u64,
    /// Modern UI (real game) publish toggle (fork
    /// Modern-UI publish plan §2.4, F0 2026-12-29):
    /// whether the real fork may publish
    /// MenuView/HudView/UiFrame to this engine.
    /// DEFAULT OFF — publish is PC-unverified (Windows
    /// shm, ncurses grid capture), so Joey's default-off
    /// rule applies with no exception; the Options row
    /// "Modern UI (real game)" flips it. Env
    /// `CDDA_VOXEL_UI_PUBLISH` above it wins both ways
    /// (developer override, plan §2.4).
    pub ui_publish: bool,
    /// Global menu style (plan §2.4, E2): the engine is
    /// the single style owner for both peers (sim +
    /// fork); it sends this in `UiStyleRequest` after
    /// HelloAck and on every change. Default Classic —
    /// sim parity.
    pub menu_style: UiMenuStyle,
    /// Per-menu style overrides (plan §2.4 [AD]: the
    /// sim's three — inventory/crafting/character, in
    /// `UI_STYLE_OVERRIDE_IDS` order). `None` = follow
    /// the global style.
    pub menu_style_overrides: [Option<UiMenuStyle>; 3],
}

impl Default for VideoSettings {
    /// D1: first run opens Windowed at 1280x720, explicitly —
    /// not the platform-default window size.
    fn default() -> Self {
        VideoSettings {
            mode: WindowMode::Windowed,
            resolution: (1280, 720),
            windowed_size: None,
            // Assistant default: Ray-traced (goldens do
            // not move; Joey's to flip).
            ao: AoMode::RayTraced,
            // Assistant default: Off (see AaMode docs).
            aa: AaMode::Off,
            wall_cutaway: true,
            live_emitters: true,
            wall_panels: false,
            first_person: false,
            show_held_item: true,
            control_scheme: ControlScheme::Classic,
            wasd_remaps: WasdRemaps::default(),
            wasd_chord_window_ms: WASD_CHORD_WINDOW_DEFAULT_MS,
            ui_publish: false,
            menu_style: UiMenuStyle::Classic,
            menu_style_overrides: [None; 3],
        }
    }
}

impl VideoSettings {
    /// The size a Windowed window opens / returns to: the
    /// remembered drag size if there is one, else the chosen
    /// resolution.
    pub fn effective_windowed_size(&self) -> (u32, u32) {
        self.windowed_size.unwrap_or(self.resolution)
    }

    /// Parse settings-file JSON. Field-by-field fallback: a
    /// corrupt file, a non-object root, an unknown version, or a
    /// missing/wrong-typed/invalid field yields defaults for the
    /// affected fields — a hand-edited file must never stop the
    /// game opening (plan §2.4).
    pub fn from_json(text: &str) -> VideoSettings {
        let default = VideoSettings::default();
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return default;
        };
        let Some(obj) = value.as_object() else {
            return default;
        };
        // A version this build does not understand may give the
        // fields different meanings; fall back wholesale rather
        // than guess. A missing version reads as version 1 (the
        // fields are self-describing).
        if let Some(version) = obj.get("version") {
            if version.as_u64() != Some(SETTINGS_VERSION) {
                return default;
            }
        }
        VideoSettings {
            mode: obj
                .get("window_mode")
                .and_then(|v| v.as_str())
                .and_then(WindowMode::parse)
                .unwrap_or(default.mode),
            resolution: obj
                .get("resolution")
                .and_then(parse_size_value)
                .unwrap_or(default.resolution),
            windowed_size: match obj.get("windowed_size") {
                // Absent or explicit null: no remembered drag.
                None => None,
                Some(v) if v.is_null() => None,
                Some(v) => parse_size_value(v),
            },
            // Absent (a settings file predating the AO row)
            // or invalid: the Ray-traced default.
            ao: obj
                .get("ao")
                .and_then(|v| v.as_str())
                .and_then(AoMode::parse)
                .unwrap_or(default.ao),
            // Absent (a settings file predating the AA
            // row) or invalid: the Off default. Field
            // fallback, no version bump.
            aa: obj
                .get("aa")
                .and_then(|v| v.as_str())
                .and_then(AaMode::parse)
                .unwrap_or(default.aa),
            wall_cutaway: obj
                .get("wall_cutaway")
                .and_then(|v| v.as_bool())
                .unwrap_or(default.wall_cutaway),
            live_emitters: obj
                .get("live_emitters")
                .and_then(|v| v.as_bool())
                .unwrap_or(default.live_emitters),
            wall_panels: obj
                .get("wall_panels")
                .and_then(|v| v.as_bool())
                .unwrap_or(default.wall_panels),
            first_person: obj
                .get("first_person")
                .and_then(|v| v.as_bool())
                .unwrap_or(default.first_person),
            // Absent (a settings file predating the row)
            // or wrong-typed: the default-ON toggle.
            show_held_item: obj
                .get("show_held_item")
                .and_then(|v| v.as_bool())
                .unwrap_or(default.show_held_item),
            // Absent (a settings file predating the row)
            // or invalid: the Classic default.
            control_scheme: obj
                .get("control_scheme")
                .and_then(|v| v.as_str())
                .and_then(ControlScheme::parse)
                .unwrap_or(default.control_scheme),
            wasd_remaps: parse_wasd_remaps(obj.get("wasd_remaps"))
                .unwrap_or(default.wasd_remaps),
            wasd_chord_window_ms: obj
                .get("wasd_chord_window_ms")
                .and_then(|v| v.as_u64())
                .map(|ms| ms.min(WASD_CHORD_WINDOW_MAX_MS))
                .unwrap_or(default.wasd_chord_window_ms),
            // Absent (a settings file predating F0) or
            // wrong-typed: the default-OFF toggle.
            ui_publish: obj
                .get("ui_publish")
                .and_then(|v| v.as_bool())
                .unwrap_or(default.ui_publish),
            menu_style: obj
                .get("menu_style")
                .and_then(|v| v.as_str())
                .and_then(UiMenuStyle::parse)
                .unwrap_or(default.menu_style),
            menu_style_overrides: parse_menu_style_overrides(
                obj.get("menu_style_overrides"),
            ),
        }
    }

    fn to_json(&self) -> String {
        #[derive(Serialize)]
        struct SettingsFile {
            version: u64,
            window_mode: WindowMode,
            resolution: [u32; 2],
            windowed_size: Option<[u32; 2]>,
            ao: AoMode,
            aa: AaMode,
            wall_cutaway: bool,
            live_emitters: bool,
            wall_panels: bool,
            first_person: bool,
            show_held_item: bool,
            control_scheme: ControlScheme,
            wasd_remaps: RemapsFile,
            wasd_chord_window_ms: u64,
            ui_publish: bool,
            menu_style: UiMenuStyle,
            menu_style_overrides: OverridesFile,
        }
        #[derive(Serialize)]
        struct OverridesFile {
            inventory: Option<UiMenuStyle>,
            crafting: Option<UiMenuStyle>,
            character: Option<UiMenuStyle>,
        }
        #[derive(Serialize)]
        struct RemapsFile {
            wield: String,
            apply: String,
            smash: String,
            drop: String,
        }
        let file = SettingsFile {
            version: SETTINGS_VERSION,
            window_mode: self.mode,
            resolution: [self.resolution.0, self.resolution.1],
            windowed_size: self.windowed_size.map(|(w, h)| [w, h]),
            ao: self.ao,
            aa: self.aa,
            wall_cutaway: self.wall_cutaway,
            live_emitters: self.live_emitters,
            wall_panels: self.wall_panels,
            first_person: self.first_person,
            show_held_item: self.show_held_item,
            control_scheme: self.control_scheme,
            wasd_remaps: RemapsFile {
                wield: self.wasd_remaps.wield.to_string(),
                apply: self.wasd_remaps.apply.to_string(),
                smash: self.wasd_remaps.smash.to_string(),
                drop: self.wasd_remaps.drop.to_string(),
            },
            wasd_chord_window_ms: self.wasd_chord_window_ms,
            ui_publish: self.ui_publish,
            menu_style: self.menu_style,
            menu_style_overrides: OverridesFile {
                inventory: self.menu_style_overrides[0],
                crafting: self.menu_style_overrides[1],
                character: self.menu_style_overrides[2],
            },
        };
        // Serializing this fixed shape cannot fail; the fallback
        // is unreachable and only avoids an unwrap in a save path.
        serde_json::to_string_pretty(&file).unwrap_or_else(|_| "{}".to_string())
    }
}

/// A `[width, height]` JSON pair of sane physical-pixel sizes.
fn parse_size_value(value: &serde_json::Value) -> Option<(u32, u32)> {
    let pair = value.as_array()?;
    if pair.len() != 2 {
        return None;
    }
    let dim = |v: &serde_json::Value| -> Option<u32> {
        let n = v.as_u64()?;
        if n == 0 || n > MAX_DIMENSION as u64 {
            return None;
        }
        Some(n as u32)
    };
    Some((dim(&pair[0])?, dim(&pair[1])?))
}

/// The `wasd_remaps` settings object: all four keys
/// present as single-character strings and the set
/// conflict-free (`WasdRemaps::validate`), else `None`
/// and the caller falls back to the h/j/k/l defaults —
/// a hand-edited conflict must not seat a binding set
/// where a command is unreachable.
fn parse_wasd_remaps(value: Option<&serde_json::Value>) -> Option<WasdRemaps> {
    let obj = value?.as_object()?;
    let key = |name: &str| -> Option<char> {
        let text = obj.get(name)?.as_str()?;
        let mut chars = text.chars();
        let ch = chars.next()?;
        chars.next().is_none().then_some(ch)
    };
    let remaps = WasdRemaps {
        wield: key("wield")?,
        apply: key("apply")?,
        smash: key("smash")?,
        drop: key("drop")?,
    };
    remaps.validate().ok().map(|()| remaps)
}

/// The `menu_style_overrides` settings object: one
/// optional "classic"/"modern" per override menu.
/// Field-by-field fallback like every other setting —
/// a missing object, a missing key, or an invalid
/// value reads as `None` (follow the global style) for
/// that slot only.
fn parse_menu_style_overrides(
    value: Option<&serde_json::Value>,
) -> [Option<UiMenuStyle>; 3] {
    let Some(obj) = value.and_then(|v| v.as_object()) else {
        return [None; 3];
    };
    UI_STYLE_OVERRIDE_IDS.map(|id| {
        obj.get(id)
            .and_then(|v| v.as_str())
            .and_then(UiMenuStyle::parse)
    })
}

/// Where the settings file lives (D5), as a pure function of an
/// environment lookup so both platform shapes are testable on
/// either OS. `None` when the needed variable is absent/empty —
/// then there is no persistence and defaults rule.
///
/// - Windows: `%APPDATA%\CDDAVoxel\settings.json`
/// - Linux: `$XDG_CONFIG_HOME/cdda-voxel/settings.json`, else
///   `$HOME/.config/cdda-voxel/settings.json`. A relative
///   `XDG_CONFIG_HOME` is ignored (the XDG spec says relative
///   paths are invalid there), falling back to `$HOME`.
pub fn settings_path_from_env(
    windows: bool,
    env: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let nonempty = |name: &str| env(name).filter(|v| !v.is_empty());
    if windows {
        let appdata = nonempty("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("CDDAVoxel")
                .join("settings.json"),
        )
    } else if let Some(xdg) = nonempty("XDG_CONFIG_HOME").filter(|v| Path::new(v).is_absolute()) {
        Some(PathBuf::from(xdg).join("cdda-voxel").join("settings.json"))
    } else {
        let home = nonempty("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("cdda-voxel")
                .join("settings.json"),
        )
    }
}

/// This platform's settings path, from the real environment.
pub fn settings_path() -> Option<PathBuf> {
    settings_path_from_env(cfg!(windows), |name| std::env::var(name).ok())
}

/// Load settings from `path`. Missing file = defaults (first
/// run). Unreadable/corrupt = defaults with a log line; loading
/// never fails startup.
pub fn load(path: Option<&Path>) -> VideoSettings {
    let Some(path) = path else {
        return VideoSettings::default();
    };
    match std::fs::read_to_string(path) {
        Ok(text) => {
            if !text.trim().is_empty() && serde_json::from_str::<serde_json::Value>(&text).is_err()
            {
                eprintln!(
                    "voxel-engine: settings file {} is not valid JSON; using defaults",
                    path.display()
                );
            }
            VideoSettings::from_json(&text)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => VideoSettings::default(),
        Err(e) => {
            eprintln!(
                "voxel-engine: cannot read settings file {} ({e}); using defaults",
                path.display()
            );
            VideoSettings::default()
        }
    }
}

/// Save settings atomically-ish (plan §2.4): create the parent
/// dir, write a temp file beside the target, rename over it —
/// a crash mid-save leaves the old file, never a half-written
/// one.
pub fn save(path: &Path, settings: &VideoSettings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let result =
        std::fs::write(&tmp, settings.to_json() + "\n").and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// CLI overrides (`--window-mode`, `--resolution`). Precedence:
/// CLI > settings file > default (plan §2.4). Any override
/// suppresses settings-file writes for the whole run, so a
/// testing launch never rewrites the player's file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CliOverrides {
    pub mode: Option<WindowMode>,
    pub resolution: Option<(u32, u32)>,
}

impl CliOverrides {
    pub fn is_overridden(&self) -> bool {
        self.mode.is_some() || self.resolution.is_some()
    }

    /// Apply over file/default settings. A CLI resolution also
    /// clears the remembered drag size, so the window actually
    /// opens at the size the flag named.
    pub fn apply(&self, mut settings: VideoSettings) -> VideoSettings {
        if let Some(mode) = self.mode {
            settings.mode = mode;
        }
        if let Some(resolution) = self.resolution {
            settings.resolution = resolution;
            settings.windowed_size = None;
        }
        settings
    }
}

/// Parse `--window-mode <mode>` / `--resolution <WxH>` out of
/// the full argument list (other flags are not this function's
/// business). A repeated flag's last value wins. Invalid or
/// missing values are an error naming the flag — never a silent
/// fallback, so a typo'd launch script fails loudly.
pub fn parse_cli(args: &[String]) -> Result<CliOverrides, String> {
    let mut overrides = CliOverrides::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--window-mode" => {
                let value = args.get(i + 1).ok_or_else(|| {
                    "--window-mode needs a value (windowed|borderless|fullscreen)".to_string()
                })?;
                overrides.mode = Some(WindowMode::parse(value).ok_or_else(|| {
                    format!(
                        "invalid --window-mode '{value}' (expected windowed|borderless|fullscreen)"
                    )
                })?);
                i += 2;
            }
            "--resolution" => {
                let value = args.get(i + 1).ok_or_else(|| {
                    "--resolution needs a value (WxH, e.g. 1920x1080)".to_string()
                })?;
                overrides.resolution = Some(parse_resolution(value).ok_or_else(|| {
                    format!("invalid --resolution '{value}' (expected WxH, e.g. 1920x1080)")
                })?);
                i += 2;
            }
            _ => i += 1,
        }
    }
    Ok(overrides)
}

/// `WxH` in physical pixels, both dimensions sane. No floor:
/// the >=800x600 rule (D4) governs the Options list, not an
/// explicit flag or a hand-edited file.
pub fn parse_resolution(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    let dim = |part: &str| -> Option<u32> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u32 = part.parse().ok()?;
        (n > 0 && n <= MAX_DIMENSION).then_some(n)
    };
    Some((dim(w)?, dim(h)?))
}

/// Everything the windowed app needs to open in the chosen mode
/// and persist later changes: the resolved settings (CLI already
/// applied), where they save to, and whether a CLI override
/// suppresses writes this run.
#[derive(Debug, Clone, Default)]
pub struct VideoLaunch {
    pub settings: VideoSettings,
    pub settings_path: Option<PathBuf>,
    pub cli_overridden: bool,
}

impl VideoLaunch {
    /// Resolve from the real environment + CLI: settings file
    /// (or defaults) with CLI overrides on top.
    pub fn resolve(overrides: CliOverrides) -> VideoLaunch {
        let settings_path = settings_path();
        VideoLaunch {
            settings: overrides.apply(load(settings_path.as_deref())),
            settings_path,
            cli_overridden: overrides.is_overridden(),
        }
    }

    /// Persist `settings` unless a CLI override suppresses
    /// writes or there is nowhere to write. Failures log, never
    /// fail the run.
    pub fn persist(&self, settings: &VideoSettings) {
        if self.cli_overridden {
            return;
        }
        if let Some(path) = &self.settings_path {
            if let Err(e) = save(path, settings) {
                eprintln!(
                    "voxel-engine: cannot save settings to {} ({e})",
                    path.display()
                );
            }
        }
    }
}

/// One monitor video mode as the pure helpers see it:
/// `(width, height, refresh_millihertz)`, physical pixels.
pub type ModeSpec = (u32, u32, u32);

/// The selectable resolutions for a monitor (D4): its modes'
/// sizes deduped, below-800x600 dropped, sorted descending by
/// area (then width, then height). `current` is always in the
/// list — even below the floor or unreported by this monitor
/// (a dragged size, another monitor's config) — so the Options
/// row can always show the size actually in use. A zero current
/// is not a size and is not included.
pub fn resolution_list(modes: &[ModeSpec], current: (u32, u32)) -> Vec<(u32, u32)> {
    let mut sizes: Vec<(u32, u32)> = modes
        .iter()
        .map(|&(w, h, _)| (w, h))
        .filter(|&(w, h)| w >= MIN_RESOLUTION.0 && h >= MIN_RESOLUTION.1)
        .collect();
    if current.0 > 0 && current.1 > 0 && !sizes.contains(&current) {
        sizes.push(current);
    }
    sizes.sort_by(|a, b| {
        let area = |s: &(u32, u32)| s.0 as u64 * s.1 as u64;
        area(b)
            .cmp(&area(a))
            .then(b.0.cmp(&a.0))
            .then(b.1.cmp(&a.1))
    });
    sizes.dedup();
    sizes
}

/// Pick the exclusive-fullscreen mode for `wanted` (D3): an
/// exact size at the highest refresh the monitor offers there;
/// if the monitor has no such size, the nearest size — smallest
/// area difference, ties broken by higher refresh, then larger
/// area, then wider, then taller. `None` only when the monitor
/// reports no modes at all (caller falls back to borderless).
pub fn pick_exclusive_mode(modes: &[ModeSpec], wanted: (u32, u32)) -> Option<ModeSpec> {
    let exact = modes
        .iter()
        .filter(|&&(w, h, _)| (w, h) == wanted)
        .max_by_key(|&&(_, _, refresh)| refresh);
    if let Some(&mode) = exact {
        return Some(mode);
    }
    let wanted_area = wanted.0 as i64 * wanted.1 as i64;
    modes.iter().copied().min_by(|a, b| {
        let area = |m: &ModeSpec| m.0 as i64 * m.1 as i64;
        let diff = |m: &ModeSpec| (area(m) - wanted_area).abs();
        diff(a)
            .cmp(&diff(b))
            .then(b.2.cmp(&a.2))
            .then(area(b).cmp(&area(a)))
            .then(b.0.cmp(&a.0))
            .then(b.1.cmp(&a.1))
    })
}

/// Validate a `VideoSettingsRequest` pick against the real
/// monitor (slice 2, plan §2.1): the settings the engine
/// will actually apply, persist and echo. Pure — the window
/// work is `App::apply_video_settings`, whose own fallbacks
/// (no monitor at all) correct the mode further.
///
/// - An insane resolution (zero, or past the sanity cap)
///   keeps the current one: a foreign sender cannot ask
///   the surface for an absurd allocation.
/// - Borderless ignores the requested resolution (D2: it
///   has none of its own; the stored choice survives for
///   the return to Windowed/Fullscreen).
/// - Fullscreen clamps to the exclusive mode that will
///   actually be set — exact size at the highest refresh,
///   else the nearest size (`pick_exclusive_mode`, D3) —
///   so the echo shows the real size, not the pick.
/// - Windowed takes the requested size as-is (any size a
///   window can be dragged to is legitimate there).
pub fn validate_request(
    current: VideoSettings,
    mode: WindowMode,
    resolution: (u32, u32),
    ao: Option<AoMode>,
    aa: Option<AaMode>,
    live_emitters: Option<bool>,
    wall_panels: Option<bool>,
    first_person: Option<bool>,
    show_held_item: Option<bool>,
    control_scheme: Option<ControlScheme>,
    modes: &[ModeSpec],
) -> VideoSettings {
    let sane = resolution.0 > 0
        && resolution.1 > 0
        && resolution.0 <= MAX_DIMENSION
        && resolution.1 <= MAX_DIMENSION;
    let resolution = match mode {
        WindowMode::Borderless => current.resolution,
        WindowMode::Fullscreen if sane => pick_exclusive_mode(modes, resolution)
            .map(|(w, h, _)| (w, h))
            .unwrap_or(resolution),
        _ if sane => resolution,
        _ => current.resolution,
    };
    VideoSettings {
        mode,
        resolution,
        windowed_size: current.windowed_size,
        // AO pick (AO-modes lane): `None` is a sender
        // predating the field — keep the current AO, so
        // an old sim's mode/resolution pick cannot reset
        // it. Any explicit AO is always applicable (no
        // monitor constraint, no keep/revert).
        ao: ao.unwrap_or(current.ao),
        // AA pick (TAA lane): same contract as AO —
        // `None` keeps the current AA, any explicit AA
        // is always applicable (no keep/revert).
        aa: aa.unwrap_or(current.aa),
        // Wall cutaway has no wire pick yet: keep current.
        wall_cutaway: current.wall_cutaway,
        // Live-emitters pick (Options-row lane): same
        // contract as AO/AA — `None` keeps the current
        // setting, any explicit pick is always
        // applicable (no keep/revert).
        live_emitters: live_emitters.unwrap_or(current.live_emitters),
        // Wall-panels pick (wall-line menu lane): same
        // contract as live emitters — `None` keeps the
        // current setting, any explicit pick is always
        // applicable (no keep/revert).
        wall_panels: wall_panels.unwrap_or(current.wall_panels),
        // First-person pick (Phase 3): same contract as
        // live emitters / wall panels — `None` keeps the
        // current setting, any explicit pick is always
        // applicable (no keep/revert).
        first_person: first_person.unwrap_or(current.first_person),
        // Show-held-item pick (held-item plan): same
        // contract as first person — `None` keeps the
        // current setting, any explicit pick is always
        // applicable (no keep/revert).
        show_held_item: show_held_item.unwrap_or(current.show_held_item),
        // Control-scheme pick (Phase 3b): same contract
        // as first person — `None` keeps the current
        // setting. The remaps and chord window have no
        // wire pick (settings-file only): keep current,
        // so an Options pick can never reset a hand-set
        // binding.
        control_scheme: control_scheme.unwrap_or(current.control_scheme),
        wasd_remaps: current.wasd_remaps,
        wasd_chord_window_ms: current.wasd_chord_window_ms,
        // UI publish/style have no VideoSettingsRequest
        // pick (they ride `UiStyleRequest`, plan §2.4):
        // keep current, so a Video pick can never reset
        // the toggle or the style.
        ui_publish: current.ui_publish,
        menu_style: current.menu_style,
        menu_style_overrides: current.menu_style_overrides,
    }
}

/// How long an exclusive-fullscreen change waits for
/// Keep before auto-reverting (D7=A: 15 s).
pub const CONFIRM_TIMEOUT_MS: u64 = 15_000;

/// Does applying `applied` over the confirmed `previous`
/// settings need the keep/revert confirm (slice 4, D7)?
/// Only a change INTO a different exclusive mode: entering
/// Fullscreen from Windowed/Borderless, or changing the
/// resolution while already exclusive (a bad size
/// black-screens the same way). Leaving exclusive, any
/// Windowed/Borderless change, re-picking the exclusive
/// mode already in use, and a pick whose apply fell back
/// to Borderless/Windowed (no exclusive mode actually set)
/// never confirm — they cannot black-screen. Startup in a
/// persisted/CLI exclusive mode never reaches here (no
/// pick, no confirm: it was already kept / explicitly
/// flagged).
pub fn needs_confirm(previous: &VideoSettings, applied: &VideoSettings) -> bool {
    applied.mode == WindowMode::Fullscreen
        && (previous.mode != WindowMode::Fullscreen || previous.resolution != applied.resolution)
}

/// An exclusive change applied but unconfirmed (slice 4):
/// the confirmed settings to restore on Revert/timeout,
/// and the auto-revert deadline on the caller's monotonic
/// millisecond clock (fake-clock testable). While this
/// exists the applied settings are NOT persisted — the
/// settings file still holds `previous`, so a crash/kill
/// during the confirm reopens in the old mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingConfirm {
    pub previous: VideoSettings,
    pub deadline_ms: u64,
}

impl PendingConfirm {
    pub fn new(previous: VideoSettings, now_ms: u64) -> PendingConfirm {
        PendingConfirm {
            previous,
            deadline_ms: now_ms.saturating_add(CONFIRM_TIMEOUT_MS),
        }
    }

    /// Milliseconds left before auto-revert (0 once due).
    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        self.deadline_ms.saturating_sub(now_ms)
    }

    pub fn expired(&self, now_ms: u64) -> bool {
        now_ms >= self.deadline_ms
    }
}

/// Whole seconds for the confirm row text: ceil, so the
/// row reads 15 for the first second and 1 for the last
/// (never 0 while the confirm is still live).
pub fn confirm_remaining_seconds(remaining_ms: u32) -> u32 {
    remaining_ms.div_ceil(1000)
}

/// Highest refresh (millihertz) the monitor offers at
/// `size`; 0 when it reports no such mode.
fn refresh_at(modes: &[ModeSpec], size: (u32, u32)) -> u32 {
    modes
        .iter()
        .filter(|&&(w, h, _)| (w, h) == size)
        .map(|&(_, _, refresh)| refresh)
        .max()
        .unwrap_or(0)
}

impl From<WindowMode> for proto::WindowMode {
    fn from(mode: WindowMode) -> proto::WindowMode {
        match mode {
            WindowMode::Windowed => proto::WindowMode::Windowed,
            WindowMode::Borderless => proto::WindowMode::Borderless,
            WindowMode::Fullscreen => proto::WindowMode::Fullscreen,
        }
    }
}

impl From<proto::WindowMode> for WindowMode {
    fn from(mode: proto::WindowMode) -> WindowMode {
        // FlatBuffers enums are open: an unknown future
        // mode reads as Windowed, never a panic.
        match mode {
            proto::WindowMode::Borderless => WindowMode::Borderless,
            proto::WindowMode::Fullscreen => WindowMode::Fullscreen,
            _ => WindowMode::Windowed,
        }
    }
}

impl From<AoMode> for proto::AoMode {
    fn from(ao: AoMode) -> proto::AoMode {
        match ao {
            AoMode::Base => proto::AoMode::Base,
            AoMode::Gtao => proto::AoMode::Gtao,
            AoMode::RayTraced => proto::AoMode::RayTraced,
        }
    }
}

/// A wire AO pick: `Some` for an explicit mode, `None`
/// for Unspecified (a sender predating the field) or an
/// unknown future value — the engine then keeps its
/// current AO. Never a panic (open enum).
pub fn ao_from_wire(ao: proto::AoMode) -> Option<AoMode> {
    match ao {
        proto::AoMode::Base => Some(AoMode::Base),
        proto::AoMode::Gtao => Some(AoMode::Gtao),
        proto::AoMode::RayTraced => Some(AoMode::RayTraced),
        _ => None,
    }
}

impl From<AaMode> for proto::AaMode {
    fn from(aa: AaMode) -> proto::AaMode {
        match aa {
            AaMode::Off => proto::AaMode::Off,
            AaMode::Taa => proto::AaMode::Taa,
        }
    }
}

/// A wire AA pick: `Some` for an explicit mode, `None`
/// for Unspecified (a sender predating the field) or an
/// unknown future value — the engine then keeps its
/// current AA. Never a panic (open enum).
pub fn aa_from_wire(aa: proto::AaMode) -> Option<AaMode> {
    match aa {
        proto::AaMode::Off => Some(AaMode::Off),
        proto::AaMode::Taa => Some(AaMode::Taa),
        _ => None,
    }
}

/// The wire form of the live-emitters setting
/// (Options-row lane, 2026-12-26).
pub fn live_emitters_to_wire(on: bool) -> proto::LiveEmittersMode {
    if on {
        proto::LiveEmittersMode::On
    } else {
        proto::LiveEmittersMode::Off
    }
}

/// A wire live-emitters pick: `Some` for an explicit
/// On/Off, `None` for Unspecified (a sender predating
/// the field) or an unknown future value — the engine
/// then keeps its current setting. Never a panic
/// (open enum).
pub fn live_emitters_from_wire(mode: proto::LiveEmittersMode) -> Option<bool> {
    match mode {
        proto::LiveEmittersMode::On => Some(true),
        proto::LiveEmittersMode::Off => Some(false),
        _ => None,
    }
}

/// The wire form of the wall-panels setting
/// (wall-line menu lane, 2026-12-29).
pub fn wall_panels_to_wire(on: bool) -> proto::WallPanelsMode {
    if on {
        proto::WallPanelsMode::On
    } else {
        proto::WallPanelsMode::Off
    }
}

/// A wire wall-panels pick: `Some` for an explicit
/// On/Off, `None` for Unspecified (a sender predating
/// the field) or an unknown future value — the engine
/// then keeps its current setting. Never a panic
/// (open enum).
pub fn wall_panels_from_wire(mode: proto::WallPanelsMode) -> Option<bool> {
    match mode {
        proto::WallPanelsMode::On => Some(true),
        proto::WallPanelsMode::Off => Some(false),
        _ => None,
    }
}

/// The wire form of the first-person setting
/// (first-person plan Phase 3).
pub fn first_person_to_wire(on: bool) -> proto::FirstPersonMode {
    if on {
        proto::FirstPersonMode::On
    } else {
        proto::FirstPersonMode::Off
    }
}

/// A wire first-person pick: `Some` for an explicit
/// On/Off, `None` for Unspecified (a sender predating
/// the field) or an unknown future value — the engine
/// then keeps its current setting. Never a panic
/// (open enum).
pub fn first_person_from_wire(mode: proto::FirstPersonMode) -> Option<bool> {
    match mode {
        proto::FirstPersonMode::On => Some(true),
        proto::FirstPersonMode::Off => Some(false),
        _ => None,
    }
}

/// The wire form of the show-held-item setting
/// (held-item plan Version 1 item 6).
pub fn held_item_to_wire(on: bool) -> proto::HeldItemMode {
    if on {
        proto::HeldItemMode::On
    } else {
        proto::HeldItemMode::Off
    }
}

/// A wire show-held-item pick: `Some` for an explicit
/// On/Off, `None` for Unspecified (a sender predating
/// the field) or an unknown future value — the engine
/// then keeps its current setting. Never a panic
/// (open enum).
pub fn held_item_from_wire(mode: proto::HeldItemMode) -> Option<bool> {
    match mode {
        proto::HeldItemMode::On => Some(true),
        proto::HeldItemMode::Off => Some(false),
        _ => None,
    }
}

/// The wire form of the control-scheme setting
/// (first-person plan Phase 3b).
pub fn control_scheme_to_wire(scheme: ControlScheme) -> proto::ControlSchemeMode {
    match scheme {
        ControlScheme::Classic => proto::ControlSchemeMode::Classic,
        ControlScheme::Wasd => proto::ControlSchemeMode::Wasd,
    }
}

/// A wire control-scheme pick: `Some` for an explicit
/// Classic/Wasd, `None` for Unspecified (a sender
/// predating the field) or an unknown future value —
/// the engine then keeps its current setting. Never a
/// panic (open enum).
pub fn control_scheme_from_wire(mode: proto::ControlSchemeMode) -> Option<ControlScheme> {
    match mode {
        proto::ControlSchemeMode::Classic => Some(ControlScheme::Classic),
        proto::ControlSchemeMode::Wasd => Some(ControlScheme::Wasd),
        _ => None,
    }
}

/// AO environment override (AO-modes lane, assistant
/// defaults): `CDDA_VOXEL_AO=base|gtao|rt` sits ABOVE
/// the persisted setting for rendering (the row still
/// shows the setting; the env is a testing/A-B switch,
/// like `CDDA_VOXEL_HW_RT`). The legacy RTAO A/B switch
/// is still honoured below it: `CDDA_VOXEL_RTAO=0` (or
/// `off`/`false`) selects Base, `1`/`on`/`true` selects
/// Ray-traced. Precedence: `CDDA_VOXEL_AO` (valid) >
/// `CDDA_VOXEL_RTAO` (valid) > setting. An invalid value
/// in either variable is ignored — fall through to the
/// next source, never a panic.
pub fn ao_env_override_from(
    ao: Option<&str>,
    rtao: Option<&str>,
) -> Option<AoMode> {
    if let Some(mode) = ao.and_then(AoMode::parse) {
        return Some(mode);
    }
    match rtao {
        Some("0") | Some("off") | Some("false") => Some(AoMode::Base),
        Some("1") | Some("on") | Some("true") => Some(AoMode::RayTraced),
        _ => None,
    }
}

/// [`ao_env_override_from`] over the real environment.
pub fn ao_env_override() -> Option<AoMode> {
    ao_env_override_from(
        std::env::var("CDDA_VOXEL_AO").ok().as_deref(),
        std::env::var("CDDA_VOXEL_RTAO").ok().as_deref(),
    )
}

/// Wall-cutaway env override: `CDDA_VOXEL_WALL_CUTAWAY=0|off|false`
/// disables, `1|on|true` enables, above the persisted setting
/// (A/B switch, the AO env shape). Invalid = ignored.
pub fn wall_cutaway_env_override_from(v: Option<&str>) -> Option<bool> {
    match v {
        Some("0") | Some("off") | Some("false") => Some(false),
        Some("1") | Some("on") | Some("true") => Some(true),
        _ => None,
    }
}

pub fn wall_cutaway_env_override() -> Option<bool> {
    wall_cutaway_env_override_from(
        std::env::var("CDDA_VOXEL_WALL_CUTAWAY").ok().as_deref(),
    )
}

/// Live-emitters env override: `CDDA_VOXEL_LIVE_EMITTERS=1|on|true`
/// enables, `0|off|false` disables, above the persisted setting
/// (the wall-cutaway env shape). Invalid = ignored.
pub fn live_emitters_env_override() -> Option<bool> {
    live_emitters_env_override_from(
        std::env::var("CDDA_VOXEL_LIVE_EMITTERS").ok().as_deref(),
    )
}

/// [`live_emitters_env_override`] over an explicit
/// value (pure, testable — the AO env shape).
pub fn live_emitters_env_override_from(v: Option<&str>) -> Option<bool> {
    wall_cutaway_env_override_from(v)
}

/// The live-emitters value actually seated for
/// rendering: the env override wins over the
/// persisted/row setting (the row still shows and
/// persists the setting; the env is an A/B switch,
/// like `CDDA_VOXEL_AO`). Pure over the override so
/// the precedence is unit-testable.
pub fn live_emitters_effective_from(setting: bool, env: Option<bool>) -> bool {
    env.unwrap_or(setting)
}

/// [`live_emitters_effective_from`] over the real
/// environment.
pub fn live_emitters_effective(setting: bool) -> bool {
    live_emitters_effective_from(setting, live_emitters_env_override())
}

/// Wall-panels env override: `CDDA_VOXEL_WALL_LINE=1|on|true`
/// enables, `0|off|false` disables, above the persisted
/// menu setting both ways (the live-emitters env shape;
/// before the menu row existed any non-on value read as
/// off — now an invalid value is ignored and falls
/// through to the setting, assistant default matching
/// AO/live-emitters). The env name is the W1 gate's
/// original switch, kept so existing capture scripts
/// and A/B habits keep working.
pub fn wall_panels_env_override() -> Option<bool> {
    wall_panels_env_override_from(
        std::env::var("CDDA_VOXEL_WALL_LINE").ok().as_deref(),
    )
}

/// [`wall_panels_env_override`] over an explicit value
/// (pure, testable).
pub fn wall_panels_env_override_from(v: Option<&str>) -> Option<bool> {
    wall_cutaway_env_override_from(v)
}

/// The wall-panels value actually seated: explicit env
/// > menu setting > default OFF (the setting's own
/// default). The row still shows and persists the
/// setting; the env is an A/B switch, like
/// `CDDA_VOXEL_AO`. Pure over the override so the
/// precedence is unit-testable.
pub fn wall_panels_effective_from(setting: bool, env: Option<bool>) -> bool {
    env.unwrap_or(setting)
}

/// [`wall_panels_effective_from`] over the real
/// environment.
pub fn wall_panels_effective(setting: bool) -> bool {
    wall_panels_effective_from(setting, wall_panels_env_override())
}

/// First-person env override:
/// `CDDA_VOXEL_FIRST_PERSON=1|on|true` enables,
/// `0|off|false` disables, above the persisted menu
/// setting both ways (the wall-panels env shape; an
/// invalid value is ignored and falls through to the
/// setting).
pub fn first_person_env_override() -> Option<bool> {
    first_person_env_override_from(
        std::env::var("CDDA_VOXEL_FIRST_PERSON").ok().as_deref(),
    )
}

/// [`first_person_env_override`] over an explicit value
/// (pure, testable).
pub fn first_person_env_override_from(v: Option<&str>) -> Option<bool> {
    wall_cutaway_env_override_from(v)
}

/// The first-person value actually seated: explicit env
/// > menu setting > default OFF (the setting's own
/// default). The row still shows and persists the
/// setting; the env is an A/B switch, like
/// `CDDA_VOXEL_AO`. Pure over the override so the
/// precedence is unit-testable.
pub fn first_person_effective_from(setting: bool, env: Option<bool>) -> bool {
    env.unwrap_or(setting)
}

/// [`first_person_effective_from`] over the real
/// environment.
pub fn first_person_effective(setting: bool) -> bool {
    first_person_effective_from(setting, first_person_env_override())
}

/// Show-held-item env override:
/// `CDDA_VOXEL_SHOW_HELD_ITEM=1|on|true` enables,
/// `0|off|false` disables, above the persisted menu
/// setting both ways (the first-person env shape; an
/// invalid value is ignored and falls through to the
/// setting).
pub fn show_held_item_env_override() -> Option<bool> {
    show_held_item_env_override_from(
        std::env::var("CDDA_VOXEL_SHOW_HELD_ITEM").ok().as_deref(),
    )
}

/// [`show_held_item_env_override`] over an explicit
/// value (pure, testable).
pub fn show_held_item_env_override_from(v: Option<&str>) -> Option<bool> {
    wall_cutaway_env_override_from(v)
}

/// The show-held-item value actually seated: explicit
/// env > menu setting > default ON (the setting's own
/// default). The row still shows and persists the
/// setting; the env is an A/B switch, like
/// `CDDA_VOXEL_AO`. Pure over the override so the
/// precedence is unit-testable.
pub fn show_held_item_effective_from(setting: bool, env: Option<bool>) -> bool {
    env.unwrap_or(setting)
}

/// [`show_held_item_effective_from`] over the real
/// environment.
pub fn show_held_item_effective(setting: bool) -> bool {
    show_held_item_effective_from(setting, show_held_item_env_override())
}

/// Control-scheme env override:
/// `CDDA_VOXEL_CONTROL_SCHEME=classic|wasd` above the
/// persisted menu setting both ways (the AO env shape;
/// an invalid value is ignored and falls through to
/// the setting). Also the fork session's switch: the
/// fork has no engine menu, so the settings file /
/// this env entry is its config (plan Phase 3b).
pub fn control_scheme_env_override() -> Option<ControlScheme> {
    control_scheme_env_override_from(
        std::env::var("CDDA_VOXEL_CONTROL_SCHEME").ok().as_deref(),
    )
}

/// [`control_scheme_env_override`] over an explicit
/// value (pure, testable).
pub fn control_scheme_env_override_from(v: Option<&str>) -> Option<ControlScheme> {
    v.and_then(ControlScheme::parse)
}

/// The control scheme actually routed by: explicit env
/// > menu setting > default Classic (the setting's own
/// default). The row still shows and persists the
/// setting; the env is an A/B switch, like
/// `CDDA_VOXEL_AO`. Pure over the override so the
/// precedence is unit-testable.
pub fn control_scheme_effective_from(
    setting: ControlScheme,
    env: Option<ControlScheme>,
) -> ControlScheme {
    env.unwrap_or(setting)
}

/// [`control_scheme_effective_from`] over the real
/// environment.
pub fn control_scheme_effective(setting: ControlScheme) -> ControlScheme {
    control_scheme_effective_from(setting, control_scheme_env_override())
}

/// Modern-UI publish env override (plan §2.4 [AD]
/// developer override): `CDDA_VOXEL_UI_PUBLISH=1|on|true`
/// enables, `0|off|false` disables, above the persisted
/// Options-row setting both ways (the wall-panels env
/// shape; an invalid value is ignored and falls through
/// to the setting).
pub fn ui_publish_env_override() -> Option<bool> {
    ui_publish_env_override_from(
        std::env::var("CDDA_VOXEL_UI_PUBLISH").ok().as_deref(),
    )
}

/// [`ui_publish_env_override`] over an explicit value
/// (pure, testable).
pub fn ui_publish_env_override_from(v: Option<&str>) -> Option<bool> {
    wall_cutaway_env_override_from(v)
}

/// The ui-publish value actually seated: explicit env >
/// menu setting > default OFF. Unlike the seating-only
/// env overrides above, this effective value is what
/// `UiStyleRequest.ui_publish` and the HelloAck
/// "ui-publish-v1" capability carry [AD]: the fork
/// gates publish on both, so carrying the raw setting
/// would make the env override unable to turn publish
/// on. The Options row therefore shows the effective
/// value while the env override is set, and toggling
/// the row persists the setting without moving the
/// effective value until the env clears.
pub fn ui_publish_effective_from(setting: bool, env: Option<bool>) -> bool {
    env.unwrap_or(setting)
}

/// [`ui_publish_effective_from`] over the real
/// environment.
pub fn ui_publish_effective(setting: bool) -> bool {
    ui_publish_effective_from(setting, ui_publish_env_override())
}

/// Build the authoritative `UiStyleRequest` (plan
/// §2.4) from the applied settings: effective
/// ui-publish (env above the row setting, see
/// [`ui_publish_effective_from`]), the global style,
/// and the set per-menu overrides in
/// `UI_STYLE_OVERRIDE_IDS` order. Sent after HelloAck,
/// on every Options-row change, and on reconnect (a
/// fresh session sends it again).
pub fn ui_style_request(settings: &VideoSettings) -> proto::UiStyleRequestT {
    let mut req = proto::UiStyleRequestT::default();
    req.ui_publish = ui_publish_effective(settings.ui_publish);
    req.global_style = settings.menu_style.to_wire();
    req.overrides = Some(
        UI_STYLE_OVERRIDE_IDS
            .iter()
            .zip(settings.menu_style_overrides.iter())
            .filter_map(|(id, style)| {
                style.map(|style| {
                    let mut over = proto::UiStyleOverrideT::default();
                    over.menu_id = Some((*id).to_string());
                    over.style = style.to_wire();
                    over
                })
            })
            .collect(),
    );
    req
}

/// Apply a game -> engine `UiStyleRequest` pick (an
/// Options-row change, plan §2.4 [AD] same shape both
/// ways) to the current settings: the pick carries the
/// full desired state, so ui-publish and the overrides
/// replace wholesale (an override absent from the pick
/// clears; one naming an unknown menu is ignored). An
/// unknown future global style keeps the current style
/// (open enum, never a panic). Pure — the app persists
/// the result and echoes [`ui_style_request`] back.
pub fn apply_ui_style_pick(
    current: VideoSettings,
    pick: &proto::UiStyleRequestT,
) -> VideoSettings {
    let mut settings = current;
    settings.ui_publish = pick.ui_publish;
    if let Some(style) = UiMenuStyle::from_wire(pick.global_style) {
        settings.menu_style = style;
    }
    settings.menu_style_overrides = [None; 3];
    for over in pick.overrides.as_deref().unwrap_or(&[]) {
        let Some(id) = over.menu_id.as_deref() else {
            continue;
        };
        let Some(slot) = UI_STYLE_OVERRIDE_IDS.iter().position(|known| *known == id)
        else {
            continue;
        };
        if let Some(style) = UiMenuStyle::from_wire(over.style) {
            settings.menu_style_overrides[slot] = Some(style);
        }
    }
    settings
}

/// Build the authoritative `VideoState` echo (slice 2) from
/// the applied settings, the current monitor's modes and
/// its native size (`None` = no monitor to ask; the native
/// falls back to the current resolution and the list to
/// just the current size). The `resolution` field is the
/// effective windowed size in Windowed (a dragged size is
/// the size in use), the chosen size otherwise.
/// `confirm_remaining_ms` (slice 4) is `Some` while an
/// exclusive change awaits Keep/Revert: the echo then
/// carries `pending_confirm` and the countdown, so the
/// game renders the confirm rows from the echo alone.
pub fn video_state(
    settings: &VideoSettings,
    modes: &[ModeSpec],
    native: Option<(u32, u32)>,
    confirm_remaining_ms: Option<u32>,
) -> proto::VideoStateT {
    let current = match settings.mode {
        WindowMode::Windowed => settings.effective_windowed_size(),
        _ => settings.resolution,
    };
    let wire_res = |size: (u32, u32)| {
        let mut res = proto::VideoResolutionT::default();
        res.width = size.0;
        res.height = size.1;
        res.refresh_millihertz = refresh_at(modes, size);
        res
    };
    let mut state = proto::VideoStateT::default();
    state.mode = settings.mode.into();
    state.resolution = Some(Box::new(wire_res(current)));
    state.resolutions = Some(
        resolution_list(modes, current)
            .into_iter()
            .map(wire_res)
            .collect(),
    );
    state.native_resolution = Some(Box::new(wire_res(native.unwrap_or(current))));
    state.pending_confirm = confirm_remaining_ms.is_some();
    state.confirm_remaining_ms = confirm_remaining_ms.unwrap_or(0);
    state.ao = settings.ao.into();
    state.aa = settings.aa.into();
    state.live_emitters = live_emitters_to_wire(settings.live_emitters);
    state.wall_panels = wall_panels_to_wire(settings.wall_panels);
    state.first_person = first_person_to_wire(settings.first_person);
    state.show_held_item = held_item_to_wire(settings.show_held_item);
    state.control_scheme = control_scheme_to_wire(settings.control_scheme);
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn default_is_windowed_1280x720() {
        let s = VideoSettings::default();
        assert_eq!(s.mode, WindowMode::Windowed);
        assert_eq!(s.resolution, (1280, 720));
        assert_eq!(s.windowed_size, None);
        assert_eq!(s.effective_windowed_size(), (1280, 720));
    }

    #[test]
    fn effective_windowed_size_prefers_remembered_drag() {
        let s = VideoSettings {
            windowed_size: Some((1600, 900)),
            ..VideoSettings::default()
        };
        assert_eq!(s.effective_windowed_size(), (1600, 900));
    }

    #[test]
    fn mode_names_round_trip() {
        for mode in [
            WindowMode::Windowed,
            WindowMode::Borderless,
            WindowMode::Fullscreen,
        ] {
            assert_eq!(WindowMode::parse(mode.name()), Some(mode));
        }
        assert_eq!(WindowMode::parse("Windowed"), None);
        assert_eq!(WindowMode::parse(""), None);
    }

    #[test]
    fn corrupt_json_falls_back_to_defaults() {
        for text in ["", "not json", "{", "[1,2]", "42", "\"windowed\"", "null"] {
            assert_eq!(
                VideoSettings::from_json(text),
                VideoSettings::default(),
                "input: {text:?}"
            );
        }
    }

    #[test]
    fn partial_fields_fall_back_individually() {
        // Only the mode present: the rest default.
        let s = VideoSettings::from_json(r#"{"window_mode":"borderless"}"#);
        assert_eq!(s.mode, WindowMode::Borderless);
        assert_eq!(s.resolution, (1280, 720));
        assert_eq!(s.windowed_size, None);

        // Wrong-typed / invalid fields fall back; valid
        // neighbours survive.
        let s = VideoSettings::from_json(
            r#"{"version":1,"window_mode":"sideways","resolution":[1920,1080],
                "windowed_size":"big"}"#,
        );
        assert_eq!(s.mode, WindowMode::Windowed);
        assert_eq!(s.resolution, (1920, 1080));
        assert_eq!(s.windowed_size, None);

        let s = VideoSettings::from_json(
            r#"{"window_mode":3,"resolution":[0,1080],"windowed_size":[1600,900]}"#,
        );
        assert_eq!(s.mode, WindowMode::Windowed);
        assert_eq!(s.resolution, (1280, 720));
        assert_eq!(s.windowed_size, Some((1600, 900)));

        // Malformed size shapes.
        for bad in ["[1920]", "[1920,1080,60]", "[-1920,1080]", "[1920.5,1080]"] {
            let s = VideoSettings::from_json(&format!(r#"{{"resolution":{bad}}}"#));
            assert_eq!(s.resolution, (1280, 720), "input: {bad}");
        }

        // Unknown keys are ignored (future fields).
        let s =
            VideoSettings::from_json(r#"{"version":1,"window_mode":"fullscreen","vsync":true}"#);
        assert_eq!(s.mode, WindowMode::Fullscreen);
    }

    #[test]
    fn unknown_version_falls_back_wholesale() {
        let s = VideoSettings::from_json(
            r#"{"version":2,"window_mode":"fullscreen","resolution":[3840,2160]}"#,
        );
        assert_eq!(s, VideoSettings::default());
        let s = VideoSettings::from_json(r#"{"version":"1","window_mode":"fullscreen"}"#);
        assert_eq!(s, VideoSettings::default());
    }

    #[test]
    fn save_load_round_trip_in_temp_dir() {
        let dir =
            std::env::temp_dir().join(format!("cdda-voxel-video-test-{}", std::process::id()));
        let path = dir.join("nested").join("settings.json");
        let settings = VideoSettings {
            mode: WindowMode::Fullscreen,
            resolution: (2560, 1440),
            windowed_size: Some((1600, 900)),
            ao: AoMode::Gtao,
            aa: AaMode::Taa,
            wall_cutaway: false,
            live_emitters: true,
            wall_panels: true,
            first_person: true,
            show_held_item: false,
            control_scheme: ControlScheme::Wasd,
            wasd_remaps: WasdRemaps {
                wield: 'u',
                apply: 'i',
                smash: 'o',
                drop: 'p',
            },
            wasd_chord_window_ms: 90,
            ui_publish: true,
            menu_style: UiMenuStyle::Modern,
            menu_style_overrides: [
                Some(UiMenuStyle::Classic),
                None,
                Some(UiMenuStyle::Modern),
            ],
        };
        save(&path, &settings).expect("save");
        assert_eq!(load(Some(&path)), settings);
        // The temp file is renamed away, not left behind.
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
        // Overwrite with defaults round-trips too (null size).
        save(&path, &VideoSettings::default()).expect("re-save");
        assert_eq!(load(Some(&path)), VideoSettings::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_missing_or_no_path_is_defaults() {
        assert_eq!(load(None), VideoSettings::default());
        let missing = std::env::temp_dir().join("cdda-voxel-video-test-absent/settings.json");
        assert_eq!(load(Some(&missing)), VideoSettings::default());
    }

    #[test]
    fn settings_path_windows_shape() {
        let env = |name: &str| match name {
            "APPDATA" => Some(r"C:\Users\grave\AppData\Roaming".to_string()),
            _ => None,
        };
        let path = settings_path_from_env(true, env).expect("path");
        // Component-wise: separators differ when this test runs
        // on Linux, the shape must not.
        let tail: Vec<String> = path
            .components()
            .rev()
            .take(2)
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        assert_eq!(tail, ["settings.json", "CDDAVoxel"]);
        assert!(path.starts_with(r"C:\Users\grave\AppData\Roaming"));

        // No APPDATA (or empty): no persistence.
        assert_eq!(settings_path_from_env(true, |_| None), None);
        assert_eq!(settings_path_from_env(true, |_| Some(String::new())), None);
    }

    #[test]
    fn settings_path_linux_shape() {
        // XDG set (absolute): wins over HOME.
        let env = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some("/home/joey/.config-xdg".to_string()),
            "HOME" => Some("/home/joey".to_string()),
            _ => None,
        };
        assert_eq!(
            settings_path_from_env(false, env),
            Some(PathBuf::from(
                "/home/joey/.config-xdg/cdda-voxel/settings.json"
            ))
        );
        // XDG unset: HOME/.config.
        let env = |name: &str| (name == "HOME").then(|| "/home/joey".to_string());
        assert_eq!(
            settings_path_from_env(false, env),
            Some(PathBuf::from("/home/joey/.config/cdda-voxel/settings.json"))
        );
        // Relative XDG is invalid per spec: falls back to HOME.
        let env = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some("relative/config".to_string()),
            "HOME" => Some("/home/joey".to_string()),
            _ => None,
        };
        assert_eq!(
            settings_path_from_env(false, env),
            Some(PathBuf::from("/home/joey/.config/cdda-voxel/settings.json"))
        );
        // Neither: no persistence.
        assert_eq!(settings_path_from_env(false, |_| None), None);
    }

    #[test]
    fn cli_parse_and_precedence() {
        // No flags: no override, file/default settings stand.
        let none = parse_cli(&args(&["--connect-window", "sock"])).unwrap();
        assert_eq!(none, CliOverrides::default());
        assert!(!none.is_overridden());

        let both = parse_cli(&args(&[
            "--window-mode",
            "fullscreen",
            "--resolution",
            "2560x1440",
        ]))
        .unwrap();
        assert!(both.is_overridden());
        let file = VideoSettings {
            mode: WindowMode::Borderless,
            resolution: (1920, 1080),
            windowed_size: Some((1600, 900)),
            ..VideoSettings::default()
        };
        let resolved = both.apply(file);
        assert_eq!(resolved.mode, WindowMode::Fullscreen);
        assert_eq!(resolved.resolution, (2560, 1440));
        // CLI resolution clears the remembered drag size so the
        // window opens at the size the flag named.
        assert_eq!(resolved.effective_windowed_size(), (2560, 1440));

        // Mode-only override keeps file resolution + drag size.
        let mode_only = parse_cli(&args(&["--window-mode", "windowed"])).unwrap();
        let resolved = mode_only.apply(file);
        assert_eq!(resolved.mode, WindowMode::Windowed);
        assert_eq!(resolved.resolution, (1920, 1080));
        assert_eq!(resolved.effective_windowed_size(), (1600, 900));

        // Repeated flag: last wins.
        let repeated = parse_cli(&args(&[
            "--window-mode",
            "windowed",
            "--window-mode",
            "borderless",
        ]))
        .unwrap();
        assert_eq!(repeated.mode, Some(WindowMode::Borderless));
    }

    #[test]
    fn cli_invalid_values_are_errors() {
        for bad in [
            vec!["--window-mode"],
            vec!["--window-mode", "sideways"],
            vec!["--window-mode", "Windowed"],
            vec!["--resolution"],
            vec!["--resolution", "1920"],
            vec!["--resolution", "1920x"],
            vec!["--resolution", "x1080"],
            vec!["--resolution", "0x1080"],
            vec!["--resolution", "1920x0"],
            vec!["--resolution", "-1920x1080"],
            vec!["--resolution", "1920X1080"],
            vec!["--resolution", "1920x1080x60"],
        ] {
            let err = parse_cli(&args(&bad)).expect_err(&format!("{bad:?} must error"));
            assert!(
                err.contains(bad[0]),
                "error names the flag: {err} (args {bad:?})"
            );
        }
    }

    #[test]
    fn resolution_list_dedupes_floors_sorts_includes_current() {
        let modes: Vec<ModeSpec> = vec![
            (1920, 1080, 60000),
            (1920, 1080, 144000),
            (2560, 1440, 144000),
            (1280, 720, 60000),
            (640, 480, 60000), // below floor
            (800, 600, 60000), // exactly the floor: kept
            (1920, 1200, 60000),
            (3440, 1440, 100000),
        ];
        assert_eq!(
            resolution_list(&modes, (1920, 1080)),
            vec![
                (3440, 1440),
                (2560, 1440),
                (1920, 1200),
                (1920, 1080),
                (1280, 720),
                (800, 600),
            ]
        );
        // Current size unreported by this monitor: included,
        // sorted into place.
        assert_eq!(
            resolution_list(&modes, (1600, 900)),
            vec![
                (3440, 1440),
                (2560, 1440),
                (1920, 1200),
                (1920, 1080),
                (1600, 900),
                (1280, 720),
                (800, 600),
            ]
        );
        // Current below the floor: still included (it is the
        // size in use; the row must be able to show it).
        let list = resolution_list(&modes, (640, 480));
        assert_eq!(list.last(), Some(&(640, 480)));
        // No modes at all: just the current size.
        assert_eq!(resolution_list(&[], (1280, 720)), vec![(1280, 720)]);
        assert!(resolution_list(&[], (0, 0)).is_empty());
    }

    #[test]
    fn exclusive_pick_highest_refresh_at_exact_size() {
        let modes: Vec<ModeSpec> = vec![
            (2560, 1440, 60000),
            (2560, 1440, 144000),
            (2560, 1440, 120000),
            (1920, 1080, 240000),
        ];
        assert_eq!(
            pick_exclusive_mode(&modes, (2560, 1440)),
            Some((2560, 1440, 144000))
        );
    }

    #[test]
    fn exclusive_pick_nearest_size_fallback() {
        let modes: Vec<ModeSpec> = vec![
            (1920, 1080, 60000),
            (2560, 1440, 144000),
            (1280, 720, 60000),
        ];
        // 1680x1050 is nearer 1920x1080 than 1280x720 by area.
        assert_eq!(
            pick_exclusive_mode(&modes, (1680, 1050)),
            Some((1920, 1080, 60000))
        );
        // Larger than everything: the largest mode.
        assert_eq!(
            pick_exclusive_mode(&modes, (5120, 2880)),
            Some((2560, 1440, 144000))
        );
        // Equal area difference: higher refresh wins.
        let tie: Vec<ModeSpec> = vec![(1000, 1000, 60000), (2000, 500, 120000)];
        assert_eq!(
            pick_exclusive_mode(&tie, (1500, 1000)),
            Some((2000, 500, 120000))
        );
        // No modes: None (caller falls back to borderless).
        assert_eq!(pick_exclusive_mode(&[], (1920, 1080)), None);
    }

    #[test]
    fn validate_request_clamps_fullscreen_to_a_real_mode() {
        let modes: Vec<ModeSpec> = vec![
            (2560, 1440, 144000),
            (1920, 1080, 60000),
            (1280, 720, 60000),
        ];
        let current = VideoSettings::default();
        // A size the monitor cannot do exclusively clamps
        // to the nearest real mode (the echo then corrects
        // the row — slice 2's visible correction).
        let got = validate_request(current, WindowMode::Fullscreen, (1680, 1050), None, None, None, None, None, None, None, &modes);
        assert_eq!(got.mode, WindowMode::Fullscreen);
        assert_eq!(got.resolution, (1920, 1080));
        // An exact size passes through.
        let got = validate_request(current, WindowMode::Fullscreen, (2560, 1440), None, None, None, None, None, None, None, &modes);
        assert_eq!(got.resolution, (2560, 1440));
        // No modes known: the pick stands (apply falls
        // back to borderless/windowed and corrects mode).
        let got = validate_request(current, WindowMode::Fullscreen, (1680, 1050), None, None, None, None, None, None, None, &[]);
        assert_eq!(got.resolution, (1680, 1050));
    }

    #[test]
    fn validate_request_borderless_keeps_stored_resolution() {
        let current = VideoSettings {
            mode: WindowMode::Windowed,
            resolution: (1920, 1080),
            windowed_size: Some((1600, 900)),
            ..VideoSettings::default()
        };
        let got = validate_request(current, WindowMode::Borderless, (800, 600), None, None, None, None, None, None, None, &[]);
        assert_eq!(got.mode, WindowMode::Borderless);
        assert_eq!(got.resolution, (1920, 1080));
        assert_eq!(got.windowed_size, Some((1600, 900)));
    }

    #[test]
    fn validate_request_rejects_insane_sizes() {
        let current = VideoSettings::default();
        for bad in [(0, 720), (1280, 0), (99999, 720), (1280, 99999)] {
            let got = validate_request(current, WindowMode::Windowed, bad, None, None, None, None, None, None, None, &[]);
            assert_eq!(got.resolution, (1280, 720), "input: {bad:?}");
        }
        // A sane windowed pick passes through as-is.
        let got = validate_request(current, WindowMode::Windowed, (1680, 1050), None, None, None, None, None, None, None, &[]);
        assert_eq!(got.resolution, (1680, 1050));
    }

    #[test]
    fn video_state_echo_carries_list_native_and_refresh() {
        let modes: Vec<ModeSpec> = vec![
            (2560, 1440, 60000),
            (2560, 1440, 144000),
            (1920, 1080, 144000),
            (640, 480, 60000),
        ];
        let settings = VideoSettings {
            mode: WindowMode::Fullscreen,
            resolution: (1920, 1080),
            windowed_size: None,
            ..VideoSettings::default()
        };
        let state = video_state(&settings, &modes, Some((2560, 1440)), None);
        assert!(!state.pending_confirm, "no confirm unless pending");
        assert_eq!(state.confirm_remaining_ms, 0);
        assert_eq!(state.mode, proto::WindowMode::Fullscreen);
        let res = state.resolution.expect("resolution present");
        assert_eq!((res.width, res.height), (1920, 1080));
        assert_eq!(res.refresh_millihertz, 144000);
        let list: Vec<(u32, u32, u32)> = state
            .resolutions
            .expect("list present")
            .iter()
            .map(|r| (r.width, r.height, r.refresh_millihertz))
            .collect();
        // Deduped, >=800x600, descending, highest refresh
        // per size.
        assert_eq!(list, vec![(2560, 1440, 144000), (1920, 1080, 144000)]);
        let native = state.native_resolution.expect("native present");
        assert_eq!((native.width, native.height), (2560, 1440));
    }

    #[test]
    fn video_state_windowed_echoes_effective_drag_size() {
        let settings = VideoSettings {
            mode: WindowMode::Windowed,
            resolution: (1280, 720),
            windowed_size: Some((1600, 900)),
            ..VideoSettings::default()
        };
        // No monitor: list is just the size in use, native
        // falls back to it.
        let state = video_state(&settings, &[], None, None);
        let res = state.resolution.expect("resolution present");
        assert_eq!((res.width, res.height), (1600, 900));
        assert_eq!(state.resolutions.expect("list").len(), 1);
        let native = state.native_resolution.expect("native present");
        assert_eq!((native.width, native.height), (1600, 900));
    }

    #[test]
    fn needs_confirm_only_for_exclusive_changes() {
        let s = |mode: WindowMode, resolution: (u32, u32)| VideoSettings {
            mode,
            resolution,
            windowed_size: None,
            ..VideoSettings::default()
        };
        // Into exclusive from either safe mode: confirm.
        assert!(needs_confirm(
            &s(WindowMode::Windowed, (1280, 720)),
            &s(WindowMode::Fullscreen, (1280, 720))
        ));
        assert!(needs_confirm(
            &s(WindowMode::Borderless, (1280, 720)),
            &s(WindowMode::Fullscreen, (1920, 1080))
        ));
        // Resolution-only change while exclusive: confirm
        // (a bad size black-screens the same way).
        assert!(needs_confirm(
            &s(WindowMode::Fullscreen, (1280, 720)),
            &s(WindowMode::Fullscreen, (1920, 1080))
        ));
        // Re-picking the exclusive mode already in use: no.
        assert!(!needs_confirm(
            &s(WindowMode::Fullscreen, (1280, 720)),
            &s(WindowMode::Fullscreen, (1280, 720))
        ));
        // Leaving exclusive / safe-mode changes: never.
        for applied in [
            s(WindowMode::Windowed, (1920, 1080)),
            s(WindowMode::Borderless, (1280, 720)),
        ] {
            assert!(!needs_confirm(
                &s(WindowMode::Fullscreen, (1280, 720)),
                &applied
            ));
            assert!(!needs_confirm(
                &s(WindowMode::Windowed, (1280, 720)),
                &applied
            ));
        }
        // A fullscreen pick whose apply fell back to
        // Borderless never set an exclusive mode: no.
        assert!(!needs_confirm(
            &s(WindowMode::Windowed, (1280, 720)),
            &s(WindowMode::Borderless, (1280, 720))
        ));
    }

    #[test]
    fn pending_confirm_deadline_and_countdown() {
        let previous = VideoSettings::default();
        let pending = PendingConfirm::new(previous, 1_000);
        assert_eq!(pending.previous, previous);
        assert_eq!(pending.remaining_ms(1_000), CONFIRM_TIMEOUT_MS);
        assert_eq!(pending.remaining_ms(15_999), 1);
        assert!(!pending.expired(15_999));
        // Due exactly at the deadline, and stays due.
        assert!(pending.expired(16_000));
        assert!(pending.expired(60_000));
        assert_eq!(pending.remaining_ms(60_000), 0);
        // Row seconds are ceil: 15 through the first
        // second, 1 through the last, 0 only when due.
        assert_eq!(confirm_remaining_seconds(15_000), 15);
        assert_eq!(confirm_remaining_seconds(14_999), 15);
        assert_eq!(confirm_remaining_seconds(14_000), 14);
        assert_eq!(confirm_remaining_seconds(1), 1);
        assert_eq!(confirm_remaining_seconds(0), 0);
    }

    #[test]
    fn video_state_echo_carries_pending_confirm() {
        let settings = VideoSettings {
            mode: WindowMode::Fullscreen,
            resolution: (1920, 1080),
            windowed_size: None,
            ..VideoSettings::default()
        };
        let state = video_state(&settings, &[], None, Some(12_345));
        assert!(state.pending_confirm);
        assert_eq!(state.confirm_remaining_ms, 12_345);
    }

    #[test]
    fn ao_default_names_and_json_fallbacks() {
        // Assistant default: Ray-traced.
        assert_eq!(VideoSettings::default().ao, AoMode::RayTraced);
        for ao in [AoMode::Base, AoMode::Gtao, AoMode::RayTraced] {
            assert_eq!(AoMode::parse(ao.name()), Some(ao));
        }
        assert_eq!(AoMode::parse("rt"), Some(AoMode::RayTraced));
        assert_eq!(AoMode::parse("ssao"), None);
        // A settings file predating the AO row, an invalid
        // value, and a wrong-typed value all read as the
        // default; neighbours survive.
        assert_eq!(
            VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).ao,
            AoMode::RayTraced
        );
        let s = VideoSettings::from_json(r#"{"ao":"gtao","resolution":[1920,1080]}"#);
        assert_eq!(s.ao, AoMode::Gtao);
        assert_eq!(s.resolution, (1920, 1080));
        assert_eq!(VideoSettings::from_json(r#"{"ao":"sideways"}"#).ao, AoMode::RayTraced);
        assert_eq!(VideoSettings::from_json(r#"{"ao":3}"#).ao, AoMode::RayTraced);
        assert_eq!(VideoSettings::from_json(r#"{"ao":"base"}"#).ao, AoMode::Base);
        assert_eq!(
            VideoSettings::from_json(r#"{"ao":"ray-traced"}"#).ao,
            AoMode::RayTraced
        );
    }

    #[test]
    fn ao_validate_echo_and_wire() {
        let current = VideoSettings {
            ao: AoMode::Gtao,
            ..VideoSettings::default()
        };
        // Unspecified (old sender): AO kept.
        let got = validate_request(current, WindowMode::Windowed, (1280, 720), None, None, None, None, None, None, None, &[]);
        assert_eq!(got.ao, AoMode::Gtao);
        // Explicit pick applies.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            Some(AoMode::Base),
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert_eq!(got.ao, AoMode::Base);
        // Echo carries the confirmed AO.
        let state = video_state(&got, &[], None, None);
        assert_eq!(state.ao, proto::AoMode::Base);
        // Wire conversion: explicit modes round-trip,
        // Unspecified is None (keep current).
        for ao in [AoMode::Base, AoMode::Gtao, AoMode::RayTraced] {
            assert_eq!(ao_from_wire(ao.into()), Some(ao));
        }
        assert_eq!(ao_from_wire(proto::AoMode::Unspecified), None);
        // An AO-only change never needs the keep/revert
        // confirm (fullscreen-only, D7).
        let applied = VideoSettings {
            ao: AoMode::Base,
            ..current
        };
        assert!(!needs_confirm(&current, &applied));
    }

    #[test]
    fn ao_env_precedence_and_invalid_fallthrough() {
        // CDDA_VOXEL_AO wins over the legacy switch.
        assert_eq!(
            ao_env_override_from(Some("gtao"), Some("0")),
            Some(AoMode::Gtao)
        );
        assert_eq!(
            ao_env_override_from(Some("base"), Some("1")),
            Some(AoMode::Base)
        );
        assert_eq!(
            ao_env_override_from(Some("rt"), Some("0")),
            Some(AoMode::RayTraced)
        );
        // Legacy switch alone.
        assert_eq!(ao_env_override_from(None, Some("0")), Some(AoMode::Base));
        assert_eq!(ao_env_override_from(None, Some("off")), Some(AoMode::Base));
        assert_eq!(
            ao_env_override_from(None, Some("1")),
            Some(AoMode::RayTraced)
        );
        // Invalid values fall through, never panic.
        assert_eq!(
            ao_env_override_from(Some("banana"), Some("0")),
            Some(AoMode::Base)
        );
        assert_eq!(ao_env_override_from(Some("banana"), Some("banana")), None);
        assert_eq!(ao_env_override_from(None, None), None);
        assert_eq!(ao_env_override_from(Some(""), Some("")), None);
    }
    #[test]
    fn aa_default_names_and_json_fallbacks() {
        // Assistant default: Off (default-off rule).
        assert_eq!(VideoSettings::default().aa, AaMode::Off);
        for aa in [AaMode::Off, AaMode::Taa] {
            assert_eq!(AaMode::parse(aa.name()), Some(aa));
        }
        assert_eq!(AaMode::parse("fxaa"), None);
        assert_eq!(AaMode::parse("TAA"), None);
        // A settings file predating the AA row, an
        // invalid value, and a wrong-typed value all
        // read as Off; neighbours survive. No version
        // bump: version stays 1 with the field present.
        assert_eq!(
            VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).aa,
            AaMode::Off
        );
        let s = VideoSettings::from_json(r#"{"version":1,"aa":"taa","ao":"gtao"}"#);
        assert_eq!(s.aa, AaMode::Taa);
        assert_eq!(s.ao, AoMode::Gtao);
        assert_eq!(VideoSettings::from_json(r#"{"aa":"sideways"}"#).aa, AaMode::Off);
        assert_eq!(VideoSettings::from_json(r#"{"aa":1}"#).aa, AaMode::Off);
        assert_eq!(VideoSettings::from_json(r#"{"aa":"off"}"#).aa, AaMode::Off);
    }

    #[test]
    fn aa_validate_echo_and_wire() {
        let current = VideoSettings {
            aa: AaMode::Taa,
            ..VideoSettings::default()
        };
        // Unspecified (old sender): AA kept — an old
        // sim's mode/resolution pick cannot reset TAA.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert_eq!(got.aa, AaMode::Taa);
        // Explicit pick applies.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            Some(AaMode::Off),
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert_eq!(got.aa, AaMode::Off);
        // Echo carries the confirmed AA.
        let state = video_state(&current, &[], None, None);
        assert_eq!(state.aa, proto::AaMode::Taa);
        // Wire conversion: explicit modes round-trip,
        // Unspecified is None (keep current).
        for aa in [AaMode::Off, AaMode::Taa] {
            assert_eq!(aa_from_wire(aa.into()), Some(aa));
        }
        assert_eq!(aa_from_wire(proto::AaMode::Unspecified), None);
        // An AA-only change never needs the keep/revert
        // confirm (fullscreen-only, D7).
        let applied = VideoSettings {
            aa: AaMode::Off,
            ..current
        };
        assert!(!needs_confirm(&current, &applied));
    }

    #[test]
    fn live_emitters_validate_echo_wire_and_env_precedence() {
        // Default ON (Joey's explicit exception); a
        // settings file predating the row, an invalid
        // value, and a wrong-typed value all read On.
        assert!(VideoSettings::default().live_emitters);
        assert!(
            VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).live_emitters
        );
        assert!(!VideoSettings::from_json(r#"{"live_emitters":false}"#).live_emitters);
        assert!(VideoSettings::from_json(r#"{"live_emitters":"off"}"#).live_emitters);
        let current = VideoSettings {
            live_emitters: false,
            ..VideoSettings::default()
        };
        // Unspecified (old sender): setting kept — an
        // old sim's mode/resolution pick cannot reset
        // the toggle either way.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert!(!got.live_emitters);
        // Explicit pick applies.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            Some(true),
            None,
            None,
            None,
            None,
            &[],
        );
        assert!(got.live_emitters);
        // Echo carries the confirmed setting.
        assert_eq!(
            video_state(&got, &[], None, None).live_emitters,
            proto::LiveEmittersMode::On
        );
        assert_eq!(
            video_state(&current, &[], None, None).live_emitters,
            proto::LiveEmittersMode::Off
        );
        // Wire conversion: explicit values round-trip,
        // Unspecified is None (keep current).
        for on in [true, false] {
            assert_eq!(live_emitters_from_wire(live_emitters_to_wire(on)), Some(on));
        }
        assert_eq!(
            live_emitters_from_wire(proto::LiveEmittersMode::Unspecified),
            None
        );
        // An emitters-only change never needs the
        // keep/revert confirm (fullscreen-only, D7).
        assert!(!needs_confirm(&current, &got));
        // Env precedence for seating: env wins over the
        // row/setting both ways; invalid/absent env
        // falls through to the setting.
        assert!(!live_emitters_effective_from(
            true,
            live_emitters_env_override_from(Some("0"))
        ));
        assert!(live_emitters_effective_from(
            false,
            live_emitters_env_override_from(Some("on"))
        ));
        assert!(live_emitters_effective_from(
            true,
            live_emitters_env_override_from(Some("banana"))
        ));
        assert!(!live_emitters_effective_from(
            false,
            live_emitters_env_override_from(None)
        ));
    }

    #[test]
    fn taa_effective_decision() {
        // Row on, native scale, FSR dispatch not live
        // (today's stub): TAA runs.
        assert!(taa_effective(AaMode::Taa, 1, false));
        // Row off: never.
        assert!(!taa_effective(AaMode::Off, 1, false));
        // render_scale > 1: pixel look preserved.
        assert!(!taa_effective(AaMode::Taa, 2, false));
        // FSR dispatch live: FSR accumulation wins.
        assert!(!taa_effective(AaMode::Taa, 1, true));
    }

    #[test]
    fn control_scheme_validate_echo_wire_env_and_remaps() {
        // Default Classic: adding the row changes
        // nothing. A settings file predating the row, an
        // invalid value, and a wrong-typed value all
        // read Classic; remaps default h/j/k/l and the
        // chord window the plan's 60 ms.
        let default = VideoSettings::default();
        assert_eq!(default.control_scheme, ControlScheme::Classic);
        assert_eq!(default.wasd_remaps, WasdRemaps::default());
        assert_eq!(default.wasd_chord_window_ms, 60);
        assert_eq!(
            VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).control_scheme,
            ControlScheme::Classic
        );
        assert_eq!(
            VideoSettings::from_json(r#"{"control_scheme":"wasd"}"#).control_scheme,
            ControlScheme::Wasd
        );
        assert_eq!(
            VideoSettings::from_json(r#"{"control_scheme":"sideways"}"#).control_scheme,
            ControlScheme::Classic
        );
        assert_eq!(
            VideoSettings::from_json(r#"{"control_scheme":1}"#).control_scheme,
            ControlScheme::Classic
        );
        // Remaps: a valid hand-edited set seats; a
        // conflicting set, a movement key, a missing
        // command, and a multi-char value all fall back
        // to the defaults wholesale.
        let s = VideoSettings::from_json(
            r#"{"wasd_remaps":{"wield":"u","apply":"i","smash":"o","drop":"p"}}"#,
        );
        assert_eq!(s.wasd_remaps.wield, 'u');
        assert_eq!(s.wasd_remaps.drop, 'p');
        for bad in [
            r#"{"wasd_remaps":{"wield":"j","apply":"j","smash":"k","drop":"l"}}"#,
            r#"{"wasd_remaps":{"wield":"w","apply":"j","smash":"k","drop":"l"}}"#,
            r#"{"wasd_remaps":{"wield":"u","apply":"i","smash":"o"}}"#,
            r#"{"wasd_remaps":{"wield":"uu","apply":"i","smash":"o","drop":"p"}}"#,
            r#"{"wasd_remaps":"hjkl"}"#,
        ] {
            assert_eq!(
                VideoSettings::from_json(bad).wasd_remaps,
                WasdRemaps::default(),
                "input: {bad}"
            );
        }
        // Chord window: tunable, clamped, wrong-typed
        // falls back.
        assert_eq!(
            VideoSettings::from_json(r#"{"wasd_chord_window_ms":90}"#).wasd_chord_window_ms,
            90
        );
        assert_eq!(
            VideoSettings::from_json(r#"{"wasd_chord_window_ms":100000}"#)
                .wasd_chord_window_ms,
            WASD_CHORD_WINDOW_MAX_MS
        );
        assert_eq!(
            VideoSettings::from_json(r#"{"wasd_chord_window_ms":"60"}"#).wasd_chord_window_ms,
            60
        );
        // Validate: Unspecified (old sender) keeps the
        // scheme AND the hand-set remaps/window; an
        // explicit pick applies and still keeps them.
        let current = VideoSettings {
            control_scheme: ControlScheme::Wasd,
            wasd_remaps: WasdRemaps {
                wield: 'u',
                ..WasdRemaps::default()
            },
            wasd_chord_window_ms: 90,
            ..VideoSettings::default()
        };
        let kept = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert_eq!(kept.control_scheme, ControlScheme::Wasd);
        assert_eq!(kept.wasd_remaps.wield, 'u');
        assert_eq!(kept.wasd_chord_window_ms, 90);
        let picked = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(ControlScheme::Classic),
            &[],
        );
        assert_eq!(picked.control_scheme, ControlScheme::Classic);
        assert_eq!(picked.wasd_remaps.wield, 'u');
        // Echo + wire round-trip; Unspecified is None.
        assert_eq!(
            video_state(&current, &[], None, None).control_scheme,
            proto::ControlSchemeMode::Wasd
        );
        for scheme in [ControlScheme::Classic, ControlScheme::Wasd] {
            assert_eq!(
                control_scheme_from_wire(control_scheme_to_wire(scheme)),
                Some(scheme)
            );
        }
        assert_eq!(
            control_scheme_from_wire(proto::ControlSchemeMode::Unspecified),
            None
        );
        assert!(!needs_confirm(&current, &picked));
        // Env precedence: env wins both ways; invalid
        // falls through to the setting.
        assert_eq!(
            control_scheme_effective_from(
                ControlScheme::Wasd,
                control_scheme_env_override_from(Some("classic"))
            ),
            ControlScheme::Classic
        );
        assert_eq!(
            control_scheme_effective_from(
                ControlScheme::Classic,
                control_scheme_env_override_from(Some("wasd"))
            ),
            ControlScheme::Wasd
        );
        assert_eq!(
            control_scheme_effective_from(
                ControlScheme::Wasd,
                control_scheme_env_override_from(Some("banana"))
            ),
            ControlScheme::Wasd
        );
    }

    #[test]
    fn show_held_item_validate_echo_wire_and_env_precedence() {
        // Default ON [AD: plan intent]; a settings file
        // predating the row and a wrong-typed value read
        // On, an explicit false reads Off.
        assert!(VideoSettings::default().show_held_item);
        assert!(
            VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).show_held_item
        );
        assert!(!VideoSettings::from_json(r#"{"show_held_item":false}"#).show_held_item);
        assert!(VideoSettings::from_json(r#"{"show_held_item":true}"#).show_held_item);
        assert!(VideoSettings::from_json(r#"{"show_held_item":"off"}"#).show_held_item);
        let current = VideoSettings {
            show_held_item: false,
            ..VideoSettings::default()
        };
        // Unspecified (old sender): setting kept — an
        // old sim's mode/resolution pick cannot reset
        // the toggle either way.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert!(!got.show_held_item);
        // Explicit pick applies.
        let got = validate_request(
            current,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            Some(true),
            None,
            &[],
        );
        assert!(got.show_held_item);
        // Echo carries the confirmed setting.
        assert_eq!(
            video_state(&got, &[], None, None).show_held_item,
            proto::HeldItemMode::On
        );
        assert_eq!(
            video_state(&current, &[], None, None).show_held_item,
            proto::HeldItemMode::Off
        );
        assert_eq!(
            video_state(&VideoSettings::default(), &[], None, None).show_held_item,
            proto::HeldItemMode::On
        );
        // Wire conversion: explicit values round-trip,
        // Unspecified is None (keep current).
        for on in [true, false] {
            assert_eq!(held_item_from_wire(held_item_to_wire(on)), Some(on));
        }
        assert_eq!(
            held_item_from_wire(proto::HeldItemMode::Unspecified),
            None
        );
        // A held-item-only change never needs the
        // keep/revert confirm (fullscreen-only, D7).
        assert!(!needs_confirm(&current, &got));
        // Env precedence for seating: env wins over the
        // setting both ways; invalid falls through.
        assert!(!show_held_item_effective_from(
            true,
            show_held_item_env_override_from(Some("0"))
        ));
        assert!(show_held_item_effective_from(
            false,
            show_held_item_env_override_from(Some("1"))
        ));
        assert!(show_held_item_effective_from(true, None));
        assert!(!show_held_item_effective_from(false, None));
        assert_eq!(show_held_item_env_override_from(Some("banana")), None);
        assert!(show_held_item_effective_from(
            true,
            show_held_item_env_override_from(Some("banana"))
        ));
    }

    #[test]
    fn ui_publish_and_menu_style_defaults_json_env_and_pick() {
        // F0 defaults: publish OFF, global Classic, no
        // overrides — adding the settings changes
        // nothing (toggle-off byte-identical posture).
        let default = VideoSettings::default();
        assert!(!default.ui_publish);
        assert_eq!(default.menu_style, UiMenuStyle::Classic);
        assert_eq!(default.menu_style_overrides, [None; 3]);

        // A settings file predating F0, invalid values,
        // and wrong-typed values all fall back per field.
        let old = VideoSettings::from_json(r#"{"window_mode":"borderless"}"#);
        assert!(!old.ui_publish);
        assert_eq!(old.menu_style, UiMenuStyle::Classic);
        assert_eq!(old.menu_style_overrides, [None; 3]);
        let set = VideoSettings::from_json(
            r#"{"ui_publish":true,"menu_style":"modern","menu_style_overrides":{"inventory":"classic","character":"modern","bogus":"modern"}}"#,
        );
        assert!(set.ui_publish);
        assert_eq!(set.menu_style, UiMenuStyle::Modern);
        assert_eq!(
            set.menu_style_overrides,
            [Some(UiMenuStyle::Classic), None, Some(UiMenuStyle::Modern)]
        );
        let bad = VideoSettings::from_json(
            r#"{"ui_publish":"yes","menu_style":"sideways","menu_style_overrides":{"inventory":"sideways"}}"#,
        );
        assert!(!bad.ui_publish);
        assert_eq!(bad.menu_style, UiMenuStyle::Classic);
        assert_eq!(bad.menu_style_overrides, [None; 3]);

        // Env override wins both ways; invalid falls
        // through to the setting.
        assert!(ui_publish_effective_from(
            false,
            ui_publish_env_override_from(Some("1"))
        ));
        assert!(!ui_publish_effective_from(
            true,
            ui_publish_env_override_from(Some("off"))
        ));
        assert!(ui_publish_effective_from(
            true,
            ui_publish_env_override_from(Some("banana"))
        ));

        // The authoritative request carries the style
        // and only the set overrides, in slot order.
        // (ui_publish here is the effective value; with
        // no env override in the test process it is the
        // setting — assert through the pure helper
        // instead of assuming the environment.)
        let req = ui_style_request(&set);
        assert_eq!(req.ui_publish, ui_publish_effective(set.ui_publish));
        assert_eq!(req.global_style, proto::MenuStyle::Modern);
        let overs = req.overrides.expect("overrides");
        assert_eq!(overs.len(), 2);
        assert_eq!(overs[0].menu_id.as_deref(), Some("inventory"));
        assert_eq!(overs[0].style, proto::MenuStyle::Classic);
        assert_eq!(overs[1].menu_id.as_deref(), Some("character"));
        assert_eq!(overs[1].style, proto::MenuStyle::Modern);

        // A pick replaces publish + overrides wholesale,
        // ignores unknown menu ids, and a Video pick
        // (validate_request) cannot reset any of it.
        let mut pick = proto::UiStyleRequestT::default();
        pick.ui_publish = false;
        pick.global_style = proto::MenuStyle::Classic;
        let mut over = proto::UiStyleOverrideT::default();
        over.menu_id = Some("crafting".to_string());
        over.style = proto::MenuStyle::Modern;
        let mut bogus = proto::UiStyleOverrideT::default();
        bogus.menu_id = Some("bogus".to_string());
        bogus.style = proto::MenuStyle::Modern;
        pick.overrides = Some(vec![over, bogus]);
        let applied = apply_ui_style_pick(set, &pick);
        assert!(!applied.ui_publish);
        assert_eq!(applied.menu_style, UiMenuStyle::Classic);
        assert_eq!(
            applied.menu_style_overrides,
            [None, Some(UiMenuStyle::Modern), None]
        );
        let kept = validate_request(
            applied,
            WindowMode::Windowed,
            (1280, 720),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
        );
        assert_eq!(kept.menu_style, applied.menu_style);
        assert_eq!(kept.menu_style_overrides, applied.menu_style_overrides);
        assert_eq!(kept.ui_publish, applied.ui_publish);
    }
}
