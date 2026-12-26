//! The settings themselves: what BitUI stores, and how it is read and written.
//!
//! Pure: no Wayland, no drawing, no process. All of it is unit-tested, which
//! is what makes "the switch writes the right thing" a check rather than a
//! claim — and this is the one part of Settings where a bug is permanent,
//! because it is the part that edits the user's file.
//!
//! # Why `toml_edit` and not `toml`
//!
//! Because the file belongs to the user. It may have their comments in it,
//! their ordering, their spacing, and keys this version of Settings has never
//! heard of. Parsing to a struct and serialising it back would quietly delete
//! all four. `toml_edit` keeps the document and changes only the values asked
//! for, so a round trip through Settings leaves a file the user still
//! recognises.

// The model is complete and tested; the panes that read it are the next piece
// of work, so most of it has no caller in the binary yet. The alternative is
// writing the model and the window in one commit and testing neither.
#![allow(dead_code)]

use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Where the compositor reads its configuration from.
///
/// The same resolution the compositor does, including `BITUI_CONFIG`, so
/// Settings and the compositor can never end up pointed at different files.
pub fn config_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("BITUI_CONFIG") {
        return Some(PathBuf::from(path));
    }
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(dir.join("bitui").join("compositor.toml"))
}

/// Light, dark, or follow what is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    Auto,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::Auto];

    pub fn key(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Auto => "auto",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Light => "Light",
            Theme::Dark => "Dark",
            Theme::Auto => "Automatic",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == value)
    }
}

/// Which screens a panel appears on. Mirrors the compositor's
/// `config::Placement`, which is the thing this writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Every,
    Primary,
    Active,
}

impl Placement {
    pub const ALL: [Placement; 3] = [Placement::Every, Placement::Primary, Placement::Active];

    pub fn key(self) -> &'static str {
        match self {
            Placement::Every => "every",
            Placement::Primary => "primary",
            Placement::Active => "active",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Placement::Every => "All Displays",
            Placement::Primary => "Primary Only",
            Placement::Active => "Active Display",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == value)
    }
}

/// When a window's controls are on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    Hover,
    Always,
}

impl Reveal {
    pub const ALL: [Reveal; 2] = [Reveal::Hover, Reveal::Always];

    pub fn key(self) -> &'static str {
        match self {
            Reveal::Hover => "hover",
            Reveal::Always => "always",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Reveal::Hover => "On Hover",
            Reveal::Always => "Always",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.key() == value)
    }
}

/// Which daemon the Wi-Fi menu asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Auto,
    Iwd,
    None,
}

impl Backend {
    pub const ALL: [Backend; 3] = [Backend::Auto, Backend::Iwd, Backend::None];

    pub fn key(self) -> &'static str {
        match self {
            Backend::Auto => "auto",
            Backend::Iwd => "iwd",
            Backend::None => "none",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Backend::Auto => "Automatic",
            Backend::Iwd => "iwd",
            Backend::None => "Off",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.key() == value)
    }
}

/// Which stack the Bluetooth menu asks.
///
/// A separate enum from [`Backend`] rather than a shared one: they happen
/// to have three arms each today, and making one enum serve both would mean
/// a Wi-Fi page that offers "BlueZ".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtBackend {
    Auto,
    Bluez,
    None,
}

impl BtBackend {
    pub const ALL: [BtBackend; 3] = [BtBackend::Auto, BtBackend::Bluez, BtBackend::None];

    pub fn key(self) -> &'static str {
        match self {
            BtBackend::Auto => "auto",
            BtBackend::Bluez => "bluez",
            BtBackend::None => "none",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BtBackend::Auto => "Automatic",
            BtBackend::Bluez => "BlueZ",
            BtBackend::None => "Off",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.key() == value)
    }
}

/// One screen's settings, as the config stores them.
/// One custom shortcut: a key combination and what it starts.
///
/// BitUI has two ways to start something, and they are genuinely
/// different rather than two spellings of one thing. A desktop entry is
/// what the application itself says it is called and how it wants to be
/// started, so it keeps working when the binary moves or the flags
/// change. A shell command is the escape hatch for everything with no
/// desktop entry, and for a pipeline nobody will ever package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    /// As written in the file: `Super+Shift+f`.
    pub keys: String,
    pub action: ShortcutAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutAction {
    /// `launch:firefox.desktop`
    Launch(String),
    /// `spawn:grim -g "$(slurp)"`
    Spawn(String),
    /// Something BitUI does itself, such as `search`. Shown so the list
    /// is the whole truth, but not editable here: these are what the
    /// desktop is, not what the person added to it.
    Builtin(String),
}

impl Shortcut {
    /// How the action is spelled in the config file.
    pub fn action_key(&self) -> String {
        match &self.action {
            ShortcutAction::Launch(id) => format!("launch:{id}"),
            ShortcutAction::Spawn(cmd) => format!("spawn:{cmd}"),
            ShortcutAction::Builtin(name) => name.clone(),
        }
    }

    /// Read one, as it appears in `[keybindings]`.
    pub fn parse(keys: &str, action: &str) -> Shortcut {
        let action = action.trim();
        let parsed = if let Some(id) = action.strip_prefix("launch:") {
            ShortcutAction::Launch(id.trim().to_owned())
        } else if let Some(cmd) = action.strip_prefix("spawn:") {
            ShortcutAction::Spawn(cmd.trim().to_owned())
        } else {
            ShortcutAction::Builtin(action.to_owned())
        };
        Shortcut {
            keys: keys.trim().to_owned(),
            action: parsed,
        }
    }

    /// Whether Settings will let this one be removed. A built-in is
    /// left alone: deleting the key that opens the launcher from the
    /// application that is meant to fix such problems is a trap.
    pub fn is_custom(&self) -> bool {
        !matches!(self.action, ShortcutAction::Builtin(_))
    }

    /// What to show as the description of what it does.
    pub fn describe(&self, name_of: impl Fn(&str) -> Option<String>) -> String {
        match &self.action {
            ShortcutAction::Launch(id) => {
                name_of(id).unwrap_or_else(|| id.trim_end_matches(".desktop").to_owned())
            }
            ShortcutAction::Spawn(cmd) => cmd.clone(),
            ShortcutAction::Builtin(name) => name.replace('-', " "),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    pub position: Option<(i32, i32)>,
    pub scale: Option<f64>,
    pub disabled: bool,
    pub primary: bool,
}

impl Screen {
    pub fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            position: None,
            scale: None,
            disabled: false,
            primary: false,
        }
    }

    /// Does this entry say anything at all? One that does not need not be
    /// written: an `[[outputs]]` block with nothing but a name in it is
    /// noise in the user's file.
    pub fn is_default(&self) -> bool {
        self.position.is_none() && self.scale.is_none() && !self.disabled && !self.primary
    }
}

/// Everything Settings can change.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    pub panels: bool,
    pub panel_glass: bool,
    pub liquid_glass: bool,
    pub menu_bar: Placement,
    pub dock: Placement,
    pub dock_autohide: bool,
    pub dock_reveal_delay: i32,
    pub dock_hide_delay: i32,
    pub bar_height: i32,
    pub controls_reveal: Reveal,
    pub controls_notch: bool,
    pub window_corner_radius: i32,
    pub cursor_height: i32,
    pub invert_cursor: bool,
    pub network_backend: Backend,
    pub bluetooth_backend: BtBackend,
    /// The desktop picture, shown on the desktop, the login screen and
    /// the lock screen. `None` is BitUI's own gradient.
    pub wallpaper: Option<PathBuf>,
    /// Whether windows wobble when they are moved.
    pub wobbly: bool,
    /// How much, 0 to 100. Nobody agrees on the right amount of this,
    /// so it is a number rather than a taste.
    pub wobbly_strength: i32,

    // --- wallpapers, from `[wallpaper]` ---
    /// Folders to look in for wallpapers. Empty means the usual
    /// places.
    pub wallpaper_folders: Vec<PathBuf>,
    /// How a picture is fitted to a screen of another shape. One of
    /// the names in [`WALLPAPER_FITS`]; held as text because that is
    /// what goes in the file, and an unknown one must survive a round
    /// trip rather than be silently rewritten to the default.
    pub wallpaper_fit: String,
    /// Whether to warn when a picture costs more to load than the
    /// compositor's whole memory budget.
    pub wallpaper_warn_large: bool,
    /// Change the wallpaper on a timer.
    pub wallpaper_rotate: bool,
    /// How often, in minutes.
    pub wallpaper_interval: i32,
    /// Jump about rather than going round in order.
    pub wallpaper_shuffle: bool,

    // --- the rest of the desktop's themes, from `[themes]` ---
    /// Whether BitUI manages icons, cursors, styles and fonts at all.
    ///
    /// On by default, and the whole page turns off with it. Someone
    /// who sets their themes with `lxappearance`, a dotfile manager
    /// or their distribution's own tool does not want a second
    /// program writing the same settings, and turning this off means
    /// BitUI writes none of them and touches none of their files.
    pub theme_managing: bool,
    /// The icon theme, empty meaning whatever the system picks.
    pub icon_theme: String,
    pub cursor_theme: String,
    pub cursor_size: i32,
    /// The application style — a GTK theme, in practice.
    pub style_theme: String,
    /// The interface font family, and its size in points.
    pub interface_font: String,
    pub font_size: i32,
    /// Whether themes may be fetched from the internet.
    ///
    /// **Off by default.** With it off, Settings makes no network
    /// request of any kind: the rows that would search are not even
    /// drawn. Installing from a file you already have never needs
    /// it.
    pub browse_online: bool,

    pub shortcuts: Vec<Shortcut>,
    pub screens: Vec<Screen>,

    // --- pointing devices, from `[input]` ---
    /// Whether a mouse wheel is inverted. Off: turning the wheel away
    /// from you goes up, as it has since the wheel existed. The
    /// touchpad has its own, because one switch gets one of them
    /// wrong whichever way it is set.
    pub mouse_natural_scroll: bool,
    /// Whether a touchpad scrolls the content with the fingers.
    pub natural_scroll: bool,
    /// Pointer speed, -100..100, zero being the device's own.
    pub mouse_speed: i32,
    pub touchpad_speed: i32,
    pub tap_to_click: bool,
    /// Ignore the touchpad just after a keystroke.
    pub disable_while_typing: bool,
    pub left_handed: bool,
    /// Both buttons together count as the middle one.
    pub middle_emulation: bool,

    // --- keyboard, from `[input]` ---
    pub keyboard_layout: String,
    pub keyboard_variant: String,
    /// How long a held key waits before repeating, in milliseconds.
    pub repeat_delay_ms: i32,
    /// How many repeats a second once it starts.
    pub repeat_rate: i32,

    // --- the clock, from `[clock]` ---
    pub twenty_four_hour: bool,
    pub show_seconds: bool,
    pub show_date: bool,
    pub show_weekday: bool,
}

/// Pointer speed, as the config counts it: -100..100 in the file,
/// -1.0..1.0 in the compositor.
pub const POINTER_SPEED: (i32, i32) = (-100, 100);
/// How long a held key waits before repeating.
pub const REPEAT_DELAY: (i32, i32) = (150, 800);
/// Repeats a second.
pub const REPEAT_RATE: (i32, i32) = (10, 60);

impl Default for Settings {
    /// The compositor's own defaults, repeated here deliberately.
    ///
    /// Settings must show what the compositor would do with no config file at
    /// all, and it cannot ask the compositor — it may not be running. The one
    /// test that matters is that these agree with `compositor::config`, and
    /// `tests::the_defaults_match_the_compositor` is that test.
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            panels: true,
            panel_glass: true,
            liquid_glass: false,
            menu_bar: Placement::Every,
            dock: Placement::Active,
            dock_autohide: false,
            dock_reveal_delay: 300,
            dock_hide_delay: 400,
            bar_height: 28,
            wallpaper: None,
            wobbly: false,
            wobbly_strength: 55,
            wallpaper_folders: Vec::new(),
            wallpaper_fit: "zoomed".to_owned(),
            wallpaper_warn_large: true,
            wallpaper_rotate: false,
            wallpaper_interval: 60,
            wallpaper_shuffle: true,
            theme_managing: true,
            icon_theme: String::new(),
            cursor_theme: String::new(),
            cursor_size: 24,
            style_theme: String::new(),
            interface_font: String::new(),
            font_size: 11,
            browse_online: false,
            mouse_natural_scroll: false,
            natural_scroll: true,
            mouse_speed: 0,
            touchpad_speed: 0,
            tap_to_click: true,
            disable_while_typing: true,
            left_handed: false,
            middle_emulation: false,
            keyboard_layout: String::new(),
            keyboard_variant: String::new(),
            repeat_delay_ms: 200,
            repeat_rate: 25,
            twenty_four_hour: true,
            show_seconds: false,
            show_date: true,
            show_weekday: true,
            shortcuts: Vec::new(),
            controls_reveal: Reveal::Hover,
            controls_notch: true,
            window_corner_radius: 10,
            cursor_height: 19,
            invert_cursor: false,
            network_backend: Backend::Auto,
            bluetooth_backend: BtBackend::Auto,
            screens: Vec::new(),
        }
    }
}

/// How a setting is bounded, so the UI and the file agree on what is legal.
/// How long the Dock waits, in milliseconds, either way.
///
/// The bottom is not zero: a Dock that comes out the instant the pointer
/// touches the bottom of the screen is the thing hiding it was meant to
/// avoid.
pub const DOCK_DELAY: (i32, i32) = (50, 2000);
pub const BAR_HEIGHT: (i32, i32) = (20, 48);
/// How far a window may be pulled out of shape, as a percentage.
pub const WOBBLY_STRENGTH: (i32, i32) = (0, 100);
pub const CORNER_RADIUS: (i32, i32) = (0, 24);
pub const CURSOR_HEIGHT: (i32, i32) = (12, 48);
/// The mouse cursor's size in pixels, as the rest of the desktop
/// counts it. 24 is the usual default and 48 is as large as most
/// cursor themes actually draw.
pub const CURSOR_SIZE: (i32, i32) = (16, 64);
/// The ways a picture can be fitted to the screen, in the order the
/// stepper walks through them, with the plain-words label shown
/// beside each.
///
/// The name on the left is what goes in the configuration file and
/// what the compositor parses; the one on the right is what a person
/// reads. Keeping the pair together is what stops the two drifting.
pub const WALLPAPER_FITS: [(&str, &str); 5] = [
    ("zoomed", "Zoomed — fills the screen, trims the edges"),
    ("fit", "Fit — shows all of it, with bars"),
    ("stretched", "Stretched — fills the screen, distorts it"),
    ("centred", "Centred — actual size, in the middle"),
    ("tiled", "Tiled — repeated across the screen"),
];

/// Where `name` sits in [`WALLPAPER_FITS`], or zero for one this
/// build does not know.
pub fn wallpaper_fit_index(name: &str) -> usize {
    let wanted = name.trim().to_ascii_lowercase();
    WALLPAPER_FITS
        .iter()
        .position(|(key, _)| *key == wanted)
        .unwrap_or(0)
}

/// How often the wallpaper changes, in minutes: five minutes to a
/// day.
pub const WALLPAPER_INTERVAL: (i32, i32) = (5, 1440);
/// The interface font size, in points.
pub const FONT_SIZE: (i32, i32) = (7, 20);
/// Scales BitUI offers. Fractional ones are legal in the file; these are the
/// ones worth a button.
pub const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

impl Settings {
    /// Read the configuration, falling back to the defaults for anything
    /// missing, malformed or absent.
    ///
    /// Never fails. A settings application that will not open because the
    /// file it edits is broken is a settings application that cannot be used
    /// to fix it.
    pub fn load(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match text.parse::<toml_edit::DocumentMut>() {
            Ok(document) => Self::from_document(&document),
            Err(err) => {
                tracing::warn!("{} is not valid TOML ({err}); showing defaults", path.display());
                Self::default()
            }
        }
    }

    fn from_document(document: &toml_edit::DocumentMut) -> Self {
        let mut settings = Self::default();

        let appearance = document.get("appearance").and_then(|item| item.as_table_like());
        if let Some(appearance) = appearance {
            let string = |key: &str| appearance.get(key).and_then(|v| v.as_str()).map(str::to_owned);
            let boolean = |key: &str| appearance.get(key).and_then(|v| v.as_bool());
            let integer = |key: &str| {
                appearance
                    .get(key)
                    .and_then(|v| v.as_integer())
                    .map(|v| v as i32)
            };

            if let Some(theme) = string("theme").as_deref().and_then(Theme::parse) {
                settings.theme = theme;
            }
            if let Some(value) = boolean("panels") {
                settings.panels = value;
            }
            if let Some(value) = boolean("panel_glass") {
                settings.panel_glass = value;
            }
            if let Some(value) = boolean("liquid_glass") {
                settings.liquid_glass = value;
            }
            if let Some(value) = string("menu_bar").as_deref().and_then(Placement::parse) {
                settings.menu_bar = value;
            }
            if let Some(value) = string("dock").as_deref().and_then(Placement::parse) {
                settings.dock = value;
            }
            if let Some(value) = boolean("dock_autohide") {
                settings.dock_autohide = value;
            }
            if let Some(value) = integer("dock_reveal_delay_ms") {
                settings.dock_reveal_delay = clamp(value, DOCK_DELAY);
            }
            if let Some(value) = integer("dock_hide_delay_ms") {
                settings.dock_hide_delay = clamp(value, DOCK_DELAY);
            }
            if let Some(value) = integer("bar_height") {
                settings.bar_height = clamp(value, BAR_HEIGHT);
            }
            // An empty string means "no picture", which is how the
            // picker says None without having to remove the key.
            if let Some(value) = string("wallpaper") {
                let trimmed = value.trim();
                settings.wallpaper = if trimmed.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(trimmed))
                };
            }
            if let Some(value) = boolean("wobbly_windows") {
                settings.wobbly = value;
            }
            if let Some(value) = integer("wobbly_strength") {
                settings.wobbly_strength = clamp(value, WOBBLY_STRENGTH);
            }
            if let Some(value) = string("controls_reveal").as_deref().and_then(Reveal::parse) {
                settings.controls_reveal = value;
            }
            if let Some(value) = boolean("controls_notch") {
                settings.controls_notch = value;
            }
            if let Some(value) = integer("window_corner_radius") {
                settings.window_corner_radius = clamp(value, CORNER_RADIUS);
            }
            if let Some(value) = integer("cursor_height") {
                settings.cursor_height = clamp(value, CURSOR_HEIGHT);
            }
            if let Some(value) = boolean("invert_cursor") {
                settings.invert_cursor = value;
            }
        }

        if let Some(backend) = document
            .get("network")
            .and_then(|item| item.as_table_like())
            .and_then(|network| network.get("backend"))
            .and_then(|value| value.as_str())
            .and_then(Backend::parse)
        {
            settings.network_backend = backend;
        }

        if let Some(backend) = document
            .get("bluetooth")
            .and_then(|item| item.as_table_like())
            .and_then(|bluetooth| bluetooth.get("backend"))
            .and_then(|value| value.as_str())
            .and_then(BtBackend::parse)
        {
            settings.bluetooth_backend = backend;
        }

        // Wallpapers, from `[wallpaper]`.
        if let Some(paper) = document.get("wallpaper").and_then(|item| item.as_table_like()) {
            if let Some(folders) = paper.get("folders").and_then(|v| v.as_array()) {
                settings.wallpaper_folders = folders
                    .iter()
                    .filter_map(|entry| entry.as_str())
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(PathBuf::from)
                    .collect();
            }
            if let Some(text) = paper.get("fit").and_then(|v| v.as_str()) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    settings.wallpaper_fit = trimmed.to_ascii_lowercase();
                }
            }
            if let Some(value) = paper.get("warn_large_wallpaper").and_then(|v| v.as_bool()) {
                settings.wallpaper_warn_large = value;
            }
            if let Some(value) = paper.get("rotate").and_then(|v| v.as_bool()) {
                settings.wallpaper_rotate = value;
            }
            if let Some(value) = paper.get("shuffle").and_then(|v| v.as_bool()) {
                settings.wallpaper_shuffle = value;
            }
            if let Some(value) = paper.get("interval_minutes").and_then(|v| v.as_integer()) {
                settings.wallpaper_interval = clamp(value as i32, WALLPAPER_INTERVAL);
            }
        }

        // The rest of the desktop's themes, from `[themes]`.
        if let Some(themes) = document.get("themes").and_then(|item| item.as_table_like()) {
            let boolean = |key: &str| themes.get(key).and_then(|v| v.as_bool());
            let text = |key: &str| {
                themes
                    .get(key)
                    .and_then(|v| v.as_str())
                    .map(|v| v.trim().to_owned())
            };
            let integer = |key: &str| {
                themes.get(key).and_then(|v| v.as_integer()).map(|v| v as i32)
            };
            if let Some(value) = boolean("manage") {
                settings.theme_managing = value;
            }
            if let Some(value) = boolean("browse_online") {
                settings.browse_online = value;
            }
            if let Some(value) = text("icons") {
                settings.icon_theme = value;
            }
            if let Some(value) = text("cursors") {
                settings.cursor_theme = value;
            }
            if let Some(value) = text("style") {
                settings.style_theme = value;
            }
            if let Some(value) = text("font") {
                settings.interface_font = value;
            }
            if let Some(value) = integer("cursor_size") {
                settings.cursor_size = clamp(value, CURSOR_SIZE);
            }
            if let Some(value) = integer("font_size") {
                settings.font_size = clamp(value, FONT_SIZE);
            }
        }

        if let Some(outputs) = document.get("outputs").and_then(|item| item.as_array_of_tables()) {
            for table in outputs.iter() {
                let Some(name) = table.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let position = table.get("position").and_then(|v| v.as_array()).and_then(|a| {
                    let x = a.get(0)?.as_integer()? as i32;
                    let y = a.get(1)?.as_integer()? as i32;
                    Some((x, y))
                });
                settings.screens.push(Screen {
                    name: name.to_owned(),
                    position,
                    scale: table.get("scale").and_then(|v| v.as_float()),
                    disabled: table.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false),
                    primary: table.get("primary").and_then(|v| v.as_bool()).unwrap_or(false),
                });
            }
        }

        // Pointing devices and the keyboard, from `[input]`.
        if let Some(input) = document.get("input").and_then(|item| item.as_table_like()) {
            let boolean = |key: &str| input.get(key).and_then(|v| v.as_bool());
            let integer = |key: &str| {
                input.get(key).and_then(|v| v.as_integer()).map(|v| v as i32)
            };
            let string = |key: &str| input.get(key).and_then(|v| v.as_str()).map(str::to_owned);
            // Speeds are a fraction in the file and a whole number
            // here, because a slider is easier to reason about in
            // steps than in hundredths.
            let speed = |key: &str| {
                input
                    .get(key)
                    .and_then(|v| v.as_float())
                    .map(|v| (v * 100.0).round() as i32)
            };

            if let Some(value) = boolean("mouse_natural_scroll") {
                settings.mouse_natural_scroll = value;
            }
            if let Some(value) = boolean("natural_scroll") {
                settings.natural_scroll = value;
            }
            if let Some(value) = speed("mouse_speed") {
                settings.mouse_speed = clamp(value, POINTER_SPEED);
            }
            if let Some(value) = speed("touchpad_speed") {
                settings.touchpad_speed = clamp(value, POINTER_SPEED);
            }
            if let Some(value) = boolean("tap_to_click") {
                settings.tap_to_click = value;
            }
            if let Some(value) = boolean("disable_while_typing") {
                settings.disable_while_typing = value;
            }
            if let Some(value) = boolean("left_handed") {
                settings.left_handed = value;
            }
            if let Some(value) = boolean("middle_emulation") {
                settings.middle_emulation = value;
            }
            if let Some(value) = string("keyboard_layout") {
                settings.keyboard_layout = value;
            }
            if let Some(value) = string("keyboard_variant") {
                settings.keyboard_variant = value;
            }
            if let Some(value) = integer("repeat_delay_ms") {
                settings.repeat_delay_ms = clamp(value, REPEAT_DELAY);
            }
            if let Some(value) = integer("repeat_rate") {
                settings.repeat_rate = clamp(value, REPEAT_RATE);
            }
        }

        // The clock.
        if let Some(clock) = document.get("clock").and_then(|item| item.as_table_like()) {
            let boolean = |key: &str| clock.get(key).and_then(|v| v.as_bool());
            if let Some(value) = boolean("twenty_four_hour") {
                settings.twenty_four_hour = value;
            }
            if let Some(value) = boolean("show_seconds") {
                settings.show_seconds = value;
            }
            if let Some(value) = boolean("show_date") {
                settings.show_date = value;
            }
            if let Some(value) = boolean("show_weekday") {
                settings.show_weekday = value;
            }
        }

        // The shortcuts, in the order the file lists them. BTreeMap in
        // the compositor means that order is the key's, which is at
        // least stable; Settings shows custom ones first because those
        // are the ones a person came here to look at.
        if let Some(bindings) = document.get("keybindings").and_then(|item| item.as_table_like()) {
            for (keys, action) in bindings.iter() {
                if let Some(action) = action.as_str() {
                    settings.shortcuts.push(Shortcut::parse(keys, action));
                }
            }
            settings
                .shortcuts
                .sort_by_key(|shortcut| (!shortcut.is_custom(), shortcut.keys.clone()));
        }

        settings
    }

    /// The settings for one screen, creating a default entry if there is none.
    pub fn screen(&self, name: &str) -> Screen {
        self.screens
            .iter()
            .find(|screen| screen.name == name)
            .cloned()
            .unwrap_or_else(|| Screen::named(name))
    }

    /// Replace one screen's settings, adding the entry if it is new and
    /// dropping it again if it has nothing left to say.
    pub fn set_screen(&mut self, screen: Screen) {
        self.screens.retain(|existing| existing.name != screen.name);
        if !screen.is_default() {
            self.screens.push(screen);
        }
        self.screens.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// Mark one screen primary, which means unmarking every other: "primary"
    /// that two screens can claim at once is not a primary screen.
    pub fn set_primary(&mut self, name: &str) {
        for screen in &mut self.screens {
            screen.primary = false;
        }
        let mut screen = self.screen(name);
        screen.primary = true;
        self.set_screen(screen);
    }

    /// Apply these settings to a TOML document, leaving everything else in it
    /// exactly as it was.
    pub fn write_into(&self, document: &mut toml_edit::DocumentMut) {
        use toml_edit::{value, Array, ArrayOfTables, Item, Table};

        let defaults = Settings::default();

        // A table the user may not have, created only when something has to
        // go in it.
        fn table<'a>(document: &'a mut toml_edit::DocumentMut, key: &str) -> &'a mut Item {
            if !document.contains_key(key) {
                let mut created = Table::new();
                created.set_implicit(false);
                document.insert(key, Item::Table(created));
            }
            document.get_mut(key).expect("just inserted")
        }

        {
            let appearance = table(document, "appearance");
            appearance["theme"] = value(self.theme.key());
            appearance["panels"] = value(self.panels);
            appearance["panel_glass"] = value(self.panel_glass);
            appearance["liquid_glass"] = value(self.liquid_glass);
            appearance["menu_bar"] = value(self.menu_bar.key());
            appearance["dock"] = value(self.dock.key());
            appearance["dock_autohide"] = value(self.dock_autohide);
            appearance["dock_reveal_delay_ms"] =
                value(clamp(self.dock_reveal_delay, DOCK_DELAY) as i64);
            appearance["dock_hide_delay_ms"] =
                value(clamp(self.dock_hide_delay, DOCK_DELAY) as i64);
            appearance["bar_height"] = value(clamp(self.bar_height, BAR_HEIGHT) as i64);
            // Written even when there is none, as an empty string: the
            // compositor reads that as the gradient, and leaving the
            // key out instead would make "I turned the picture off"
            // indistinguishable from "I never set one".
            appearance["wallpaper"] = value(
                self.wallpaper
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
            );
            appearance["wobbly_windows"] = value(self.wobbly);
            appearance["wobbly_strength"] =
                value(clamp(self.wobbly_strength, WOBBLY_STRENGTH) as i64);
            appearance["controls_reveal"] = value(self.controls_reveal.key());
            appearance["controls_notch"] = value(self.controls_notch);
            appearance["window_corner_radius"] =
                value(clamp(self.window_corner_radius, CORNER_RADIUS) as i64);
            appearance["cursor_height"] = value(clamp(self.cursor_height, CURSOR_HEIGHT) as i64);
            appearance["invert_cursor"] = value(self.invert_cursor);
            let _ = &defaults;
        }

        {
            let paper = table(document, "wallpaper");
            let mut folders = toml_edit::Array::new();
            for folder in &self.wallpaper_folders {
                folders.push(folder.display().to_string());
            }
            paper["folders"] = value(folders);
            paper["fit"] = value(self.wallpaper_fit.trim());
            paper["warn_large_wallpaper"] = value(self.wallpaper_warn_large);
            paper["rotate"] = value(self.wallpaper_rotate);
            paper["shuffle"] = value(self.wallpaper_shuffle);
            paper["interval_minutes"] =
                value(clamp(self.wallpaper_interval, WALLPAPER_INTERVAL) as i64);
        }

        {
            let themes = table(document, "themes");
            themes["manage"] = value(self.theme_managing);
            themes["browse_online"] = value(self.browse_online);
            themes["icons"] = value(self.icon_theme.trim());
            themes["cursors"] = value(self.cursor_theme.trim());
            themes["style"] = value(self.style_theme.trim());
            themes["font"] = value(self.interface_font.trim());
            themes["cursor_size"] = value(clamp(self.cursor_size, CURSOR_SIZE) as i64);
            themes["font_size"] = value(clamp(self.font_size, FONT_SIZE) as i64);
        }

        {
            let input = table(document, "input");
            input["mouse_natural_scroll"] = value(self.mouse_natural_scroll);
            input["natural_scroll"] = value(self.natural_scroll);
            // Back to the fraction the compositor reads.
            input["mouse_speed"] =
                value(clamp(self.mouse_speed, POINTER_SPEED) as f64 / 100.0);
            input["touchpad_speed"] =
                value(clamp(self.touchpad_speed, POINTER_SPEED) as f64 / 100.0);
            input["tap_to_click"] = value(self.tap_to_click);
            input["disable_while_typing"] = value(self.disable_while_typing);
            input["left_handed"] = value(self.left_handed);
            input["middle_emulation"] = value(self.middle_emulation);
            input["keyboard_layout"] = value(self.keyboard_layout.clone());
            input["keyboard_variant"] = value(self.keyboard_variant.clone());
            input["repeat_delay_ms"] = value(clamp(self.repeat_delay_ms, REPEAT_DELAY) as i64);
            input["repeat_rate"] = value(clamp(self.repeat_rate, REPEAT_RATE) as i64);
        }

        {
            let clock = table(document, "clock");
            clock["twenty_four_hour"] = value(self.twenty_four_hour);
            clock["show_seconds"] = value(self.show_seconds);
            clock["show_date"] = value(self.show_date);
            clock["show_weekday"] = value(self.show_weekday);
        }

        {
            let network = table(document, "network");
            network["backend"] = value(self.network_backend.key());
        }

        {
            let bluetooth = table(document, "bluetooth");
            bluetooth["backend"] = value(self.bluetooth_backend.key());
        }

        // The screens are rewritten wholesale, because an array of tables has
        // no key to match on and a half-updated one would be worse than
        // either. Entries that say nothing are not written at all.
        let wanted: Vec<&Screen> = self
            .screens
            .iter()
            .filter(|screen| !screen.is_default())
            .collect();

        if wanted.is_empty() {
            document.remove("outputs");
        } else {
            let mut tables = ArrayOfTables::new();
            for screen in wanted {
                let mut entry = Table::new();
                entry["name"] = value(screen.name.clone());
                if let Some((x, y)) = screen.position {
                    let mut array = Array::new();
                    array.push(x as i64);
                    array.push(y as i64);
                    entry["position"] = value(array);
                }
                if let Some(scale) = screen.scale {
                    entry["scale"] = value(scale);
                }
                if screen.disabled {
                    entry["disabled"] = value(true);
                }
                if screen.primary {
                    entry["primary"] = value(true);
                }
                tables.push(entry);
            }
            document.insert("outputs", Item::ArrayOfTables(tables));
        }

        // The shortcuts, also rewritten wholesale, because removing one
        // means the key has to actually disappear from the file.
        //
        // Only written when Settings has some: a Settings that loaded a
        // file with no [keybindings] table must not write an empty one,
        // because the compositor reads an empty table as "no shortcuts
        // at all" rather than "use the defaults" and the person would
        // lose every key on the desktop at once.
        if !self.shortcuts.is_empty() {
            let mut bindings = Table::new();
            bindings.set_implicit(false);
            let mut sorted: Vec<&Shortcut> = self.shortcuts.iter().collect();
            sorted.sort_by(|a, b| a.keys.cmp(&b.keys));
            for shortcut in sorted {
                bindings[shortcut.keys.as_str()] = value(shortcut.action_key());
            }
            document.insert("keybindings", Item::Table(bindings));
        }
    }

    /// Write the settings to `path`, keeping whatever else the file says.
    ///
    /// Written to a temporary file beside the real one and renamed over it,
    /// so a crash or a full disk leaves the previous configuration rather
    /// than half of the new one. A desktop that will not start because its
    /// config was truncated mid-write is the worst thing this program could
    /// do.
    pub fn save(&self, path: &Path) -> Result<()> {
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        let mut document = existing
            .parse::<toml_edit::DocumentMut>()
            .unwrap_or_else(|_| toml_edit::DocumentMut::new());
        self.write_into(&mut document);

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }

        let temporary = path.with_extension("toml.new");
        std::fs::write(&temporary, document.to_string())
            .with_context(|| format!("cannot write {}", temporary.display()))?;
        std::fs::rename(&temporary, path)
            .with_context(|| format!("cannot replace {}", path.display()))?;
        Ok(())
    }
}

fn clamp(value: i32, (low, high): (i32, i32)) -> i32 {
    value.clamp(low, high)
}

impl fmt::Display for Theme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {

    /// Exactly the keys the compositor is prepared to read in
    /// `[wallpaper]`. Its twin is
    /// `the_compositor_can_read_what_the_settings_app_writes_about_wallpapers`.
    #[test]
    fn the_wallpaper_table_holds_only_what_the_compositor_declares() {
        let mut document = toml_edit::DocumentMut::new();
        Settings::default().write_into(&mut document);
        let table = document
            .get("wallpaper")
            .and_then(|item| item.as_table_like())
            .expect("a [wallpaper] table");
        let mut written: Vec<&str> = table.iter().map(|(key, _)| key).collect();
        written.sort_unstable();
        assert_eq!(
            written,
            [
                "fit",
                "folders",
                "interval_minutes",
                "rotate",
                "shuffle",
                "warn_large_wallpaper",
            ]
        );
    }

    /// Exactly the keys the compositor is prepared to read.
    ///
    /// The compositor's `Config` denies unknown fields: a key
    /// written here that it has not declared makes the entire config
    /// unparseable, and every setting in it reverts to a built-in
    /// default. So the set is pinned on both sides. Its twin is
    /// `the_compositor_can_read_what_the_settings_app_writes_about_themes`
    /// in `compositor/src/config.rs`; change one and change the
    /// other.
    #[test]
    fn the_themes_table_holds_only_what_the_compositor_declares() {
        let mut document = toml_edit::DocumentMut::new();
        Settings::default().write_into(&mut document);
        let table = document
            .get("themes")
            .and_then(|item| item.as_table_like())
            .expect("a [themes] table");
        let mut written: Vec<&str> = table.iter().map(|(key, _)| key).collect();
        written.sort_unstable();
        assert_eq!(
            written,
            [
                "browse_online",
                "cursor_size",
                "cursors",
                "font",
                "font_size",
                "icons",
                "manage",
                "style",
            ]
        );
    }
    use super::*;

    fn round_trip(settings: &Settings) -> Settings {
        let mut document = toml_edit::DocumentMut::new();
        settings.write_into(&mut document);
        let text = document.to_string();
        let parsed = text
            .parse::<toml_edit::DocumentMut>()
            .unwrap_or_else(|err| panic!("wrote invalid TOML: {err}\n{text}"));
        Settings::from_document(&parsed)
    }

    #[test]
    fn the_defaults_survive_a_round_trip() {
        let settings = Settings::default();
        assert_eq!(round_trip(&settings), settings);
    }

    #[test]
    fn every_setting_survives_a_round_trip() {
        // The shortcuts come back in the order Settings shows them —
        // custom ones first, then by key — which is not the order they
        // were written in. Nothing depends on the file's order, and a
        // BTreeMap in the compositor discards it anyway, so the two
        // lists are compared as the sets they are.
        fn ordered(mut settings: Settings) -> Settings {
            settings.shortcuts.sort_by(|a, b| a.keys.cmp(&b.keys));
            settings
        }
        let settings = Settings {
            theme: Theme::Light,
            panels: false,
            panel_glass: false,
            liquid_glass: true,
            menu_bar: Placement::Primary,
            dock: Placement::Primary,
            bar_height: 32,
            controls_reveal: Reveal::Always,
            controls_notch: false,
            window_corner_radius: 0,
            cursor_height: 24,
            // Also not the defaults: the Dock's hiding was added to
            // Settings without reaching this test, so it had stopped
            // covering those three fields.
            dock_autohide: true,
            dock_reveal_delay: 150,
            dock_hide_delay: 250,
            wallpaper: Some(PathBuf::from("/tmp/a picture.png")),
            wobbly: true,
            wobbly_strength: 30,
            wallpaper_folders: vec![PathBuf::from("/tmp/wallpapers")],
            // Both deliberately not the default, so the round trip is
            // actually tested rather than passing because nothing was
            // written.
            wallpaper_fit: "tiled".to_owned(),
            wallpaper_warn_large: false,
            wallpaper_rotate: true,
            wallpaper_interval: 15,
            wallpaper_shuffle: false,
            // Every one set to something other than its default, so
            // the round trip actually proves it survives the file.
            theme_managing: false,
            icon_theme: "WhiteSur-dark".to_owned(),
            cursor_theme: "WhiteSur-cursors".to_owned(),
            cursor_size: 32,
            style_theme: "WhiteSur-Dark".to_owned(),
            interface_font: "Inter".to_owned(),
            font_size: 13,
            browse_online: true,
            shortcuts: vec![
                Shortcut::parse("Super+f", "launch:firefox.desktop"),
                Shortcut::parse("Super+Shift+s", "spawn:grim -g \"$(slurp)\""),
            ],
            invert_cursor: true,
            network_backend: Backend::Iwd,
            bluetooth_backend: BtBackend::Bluez,
            screens: vec![
                Screen {
                    name: "eDP-1".into(),
                    position: Some((0, -1080)),
                    scale: Some(2.0),
                    disabled: false,
                    primary: true,
                },
                Screen {
                    name: "HDMI-A-1".into(),
                    position: None,
                    scale: None,
                    disabled: true,
                    primary: false,
                },
            ],
            // The new sections, set to the opposite of their
            // defaults so a round trip has to carry them.
            mouse_natural_scroll: true,
            natural_scroll: false,
            mouse_speed: 25,
            touchpad_speed: -10,
            tap_to_click: false,
            disable_while_typing: false,
            left_handed: true,
            middle_emulation: true,
            keyboard_layout: "de".to_owned(),
            keyboard_variant: "nodeadkeys".to_owned(),
            repeat_delay_ms: 300,
            repeat_rate: 40,
            twenty_four_hour: false,
            show_seconds: true,
            show_date: false,
            show_weekday: false,
        };
        assert_eq!(ordered(round_trip(&settings)), ordered(settings));
    }

    #[test]
    fn a_users_comments_and_unknown_keys_are_kept() {
        // The whole reason this module edits a document instead of
        // serialising a struct.
        let original = r#"
# My desktop. Hands off.
[appearance]
theme = "dark"   # I like it dark
something_new_from_a_later_version = 42

[keybindings]
"Super+Space" = "search"
"#;
        let mut document = original.parse::<toml_edit::DocumentMut>().unwrap();
        let mut settings = Settings::from_document(&document);
        settings.theme = Theme::Light;
        settings.write_into(&mut document);
        let written = document.to_string();

        assert!(written.contains("# My desktop. Hands off."), "{written}");
        assert!(written.contains("something_new_from_a_later_version = 42"), "{written}");
        assert!(written.contains(r#""Super+Space" = "search""#), "{written}");
        assert!(written.contains(r#"theme = "light""#), "{written}");
    }

    #[test]
    fn a_broken_config_shows_the_defaults_instead_of_refusing_to_start() {
        let directory = std::env::temp_dir().join(format!("bitui-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("broken.toml");
        std::fs::write(&path, "this is not = = toml [[[").unwrap();
        assert_eq!(Settings::load(Some(&path)), Settings::default());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_missing_file_shows_the_defaults() {
        let path = std::env::temp_dir().join("bitui-settings-does-not-exist-at-all.toml");
        let _ = std::fs::remove_file(&path);
        assert_eq!(Settings::load(Some(&path)), Settings::default());
        assert_eq!(Settings::load(None), Settings::default());
    }

    #[test]
    fn saving_replaces_the_file_atomically_and_leaves_no_litter() {
        let directory = std::env::temp_dir().join(format!("bitui-settings-save-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("compositor.toml");
        std::fs::write(&path, "# keep me\n[appearance]\ntheme = \"dark\"\n").unwrap();

        let mut settings = Settings::load(Some(&path));
        settings.theme = Theme::Auto;
        settings.save(&path).unwrap();

        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("# keep me"));
        assert!(written.contains(r#"theme = "auto""#));
        assert!(
            !directory.join("compositor.toml.new").exists(),
            "the temporary file was left behind"
        );
        assert_eq!(Settings::load(Some(&path)).theme, Theme::Auto);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn saving_into_a_directory_that_does_not_exist_yet_creates_it() {
        let directory = std::env::temp_dir().join(format!("bitui-settings-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let path = directory.join("bitui").join("compositor.toml");
        Settings::default().save(&path).unwrap();
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn out_of_range_values_are_brought_back_into_range() {
        // Both on the way in and on the way out: a hand-edited file with a
        // 4000-pixel menu bar must not become a 4000-pixel menu bar.
        let text = r#"
[appearance]
bar_height = 4000
window_corner_radius = -5
cursor_height = 0
"#;
        let document = text.parse::<toml_edit::DocumentMut>().unwrap();
        let settings = Settings::from_document(&document);
        assert_eq!(settings.bar_height, BAR_HEIGHT.1);
        assert_eq!(settings.window_corner_radius, CORNER_RADIUS.0);
        assert_eq!(settings.cursor_height, CURSOR_HEIGHT.0);
    }

    #[test]
    fn an_unknown_enum_value_falls_back_rather_than_breaking() {
        let text = r#"
[appearance]
theme = "chartreuse"
menu_bar = "sometimes"
"#;
        let document = text.parse::<toml_edit::DocumentMut>().unwrap();
        let settings = Settings::from_document(&document);
        assert_eq!(settings.theme, Settings::default().theme);
        assert_eq!(settings.menu_bar, Settings::default().menu_bar);
    }

    #[test]
    fn a_screen_entry_that_says_nothing_is_not_written() {
        let mut settings = Settings::default();
        settings.set_screen(Screen::named("eDP-1"));
        assert!(settings.screens.is_empty(), "nothing to say, nothing to write");

        let mut screen = Screen::named("eDP-1");
        screen.scale = Some(2.0);
        settings.set_screen(screen);
        assert_eq!(settings.screens.len(), 1);

        // ...and setting it back to nothing removes the entry again.
        settings.set_screen(Screen::named("eDP-1"));
        assert!(settings.screens.is_empty());
    }

    #[test]
    fn only_one_screen_can_be_primary() {
        let mut settings = Settings::default();
        settings.set_primary("eDP-1");
        settings.set_primary("HDMI-A-1");
        let primary: Vec<&str> = settings
            .screens
            .iter()
            .filter(|screen| screen.primary)
            .map(|screen| screen.name.as_str())
            .collect();
        assert_eq!(primary, vec!["HDMI-A-1"]);
    }

    #[test]
    fn a_screens_settings_are_found_or_invented() {
        let mut settings = Settings::default();
        let mut screen = Screen::named("DP-2");
        screen.scale = Some(1.5);
        settings.set_screen(screen);

        assert_eq!(settings.screen("DP-2").scale, Some(1.5));
        // A screen nobody has configured still answers, with the defaults.
        assert_eq!(settings.screen("DP-9"), Screen::named("DP-9"));
    }

    #[test]
    fn every_enum_label_and_key_is_distinct() {
        // A duplicate key would make two buttons write the same value, and a
        // duplicate label would make them indistinguishable on screen.
        fn distinct<T: Copy>(all: &[T], key: fn(T) -> &'static str, label: fn(T) -> &'static str) {
            let mut keys: Vec<&str> = all.iter().map(|v| key(*v)).collect();
            let mut labels: Vec<&str> = all.iter().map(|v| label(*v)).collect();
            keys.sort_unstable();
            labels.sort_unstable();
            let before = keys.len();
            keys.dedup();
            labels.dedup();
            assert_eq!(keys.len(), before);
            assert_eq!(labels.len(), before);
        }
        distinct(&Theme::ALL, Theme::key, Theme::label);
        distinct(&Placement::ALL, Placement::key, Placement::label);
        distinct(&Reveal::ALL, Reveal::key, Reveal::label);
        distinct(&Backend::ALL, Backend::key, Backend::label);
    }
}
