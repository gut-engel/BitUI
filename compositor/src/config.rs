//! Configuration.
//!
//! BitUI reads TOML from `$XDG_CONFIG_HOME/bitui/compositor.toml`. Every
//! value has a compiled-in default, so a missing, partial or corrupt config
//! never stops the compositor starting — a desktop that cannot log you in
//! because of a typo in a config file is a broken desktop.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub appearance: Appearance,
    pub network: Network,
    pub window_controls: WindowControls,
    pub input: InputConfig,
    pub layout: Layout,
    /// Keybindings, as `"Super+Space" = "search"`.
    pub keybindings: BTreeMap<String, String>,
}

/// Which daemon the Wi-Fi menu asks.
///
/// Its own section because this is the first of the settings that say what
/// BitUI talks to rather than what it looks like, and because Settings will
/// write it: `[network] backend = "iwd"`.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    pub backend: crate::net::Backend,
}

/// When a window's controls are on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Reveal {
    /// Hidden until the pointer goes for them, which is the BitUI look: a
    /// window at rest is nothing but the application.
    #[default]
    Hover,
    /// Always out. For anyone who would rather see them, and for the
    /// integration tests, which have no pointer to move.
    Always,
}

/// Light or dark appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
    /// Follow what is on screen: the panels read the scene behind them, and
    /// a dark desktop gets a dark menu bar. The same idea as a pair of
    /// sunglasses, and the only setting that needs no decision.
    Auto,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    /// Light or dark. Dark is the default appearance of BitUI's shell.
    pub theme: Theme,
    /// Draw the pointer white with a black edge instead of the other way
    /// round. An accessibility setting, not part of the appearance: the
    /// pointer passes over everything on screen, so it keeps one colour
    /// whether the desktop is light or dark.
    pub invert_cursor: bool,
    /// Optional translucency — the Liquid Glass material. Off by default: the
    /// default BitUI appearance is the flat, matte one.
    pub liquid_glass: bool,
    /// Desktop background, until the wallpaper engine lands (M6).
    ///
    /// Unset, it follows the appearance: a near-black desktop in the dark
    /// one, a light grey in the light one. Switching between them has to
    /// change something you can see from across the room, or the switch
    /// looks broken however correct it is.
    pub background_color: Option<[f32; 4]>,
    /// Radius of a window's rounded corners, in logical pixels. 0 squares
    /// them off.
    pub window_corner_radius: i32,
    /// Height of the pointer, in pixels. 19 is the size a 24px cursor theme
    /// draws its arrow at, which is what the rest of the desktop will look
    /// like next to it.
    pub cursor_height: i32,
    /// Height of the band at the top of a window that the three controls are
    /// centred in. Nothing is painted across it — BitUI draws no titlebar —
    /// so this sets the controls' size and spacing, not a strip's height.
    pub controls_height: i32,
    /// Whether the controls stay hidden until the pointer goes for them.
    ///
    /// `hover` by default: a window at rest is nothing but the application,
    /// and the notch slides out of its top edge when the pointer comes near
    /// that corner. `always` keeps them out.
    pub controls_reveal: Reveal,
    /// Whether to draw the notch behind the three controls.
    ///
    /// On by default. The controls float on the window's own content, which
    /// is right for an application that leaves its top-left corner clear and
    /// wrong for one that does not — a browser puts a working toolbar there.
    /// The notch covers just that corner so the two never collide. Turn it
    /// off for the purely seamless look, and accept the overlap.
    pub controls_notch: bool,
    /// Path to a font file for window titles and the force-kill dialog.
    /// Empty or unset means BitUI finds one itself.
    pub font: Option<String>,
    /// Path to a heavier font file, for window titles and dialog headings.
    /// Empty or unset means BitUI finds one itself, and falls back to the
    /// regular face if there is no heavier one.
    pub font_strong: Option<String>,
    /// Whether BitUI draws its own menu bar and Dock.
    ///
    /// On by default: they are parts of the desktop, not accessories to it
    /// (see `shell::panel`). Off is for running BitUI as a bare compositor,
    /// and for tests that want the whole output to themselves.
    pub panels: bool,
    /// Whether the panels are frosted glass: what is behind them read back
    /// out of the frame, blurred and tinted (`shell::panel::backdrop`).
    ///
    /// On by default. Off makes them a plain translucent tint, which is what
    /// they fall back to anyway on the first frames of a session.
    pub panel_glass: bool,
    /// Height of the menu bar, in logical pixels. Everything else in the bar
    /// and the Dock is sized from this.
    pub bar_height: i32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            invert_cursor: false,
            controls_reveal: Reveal::default(),
            liquid_glass: false,
            background_color: None,
            window_corner_radius: 10,
            cursor_height: 19,
            controls_height: 28,
            controls_notch: true,
            font: None,
            font_strong: None,
            panels: true,
            panel_glass: true,
            bar_height: 28,
        }
    }
}

impl Appearance {
    /// Whether the desktop is dark, with Automatic resolved against what is
    /// behind the panels (`shell::panel::backdrop`); `behind` is that, or
    /// `None` before the first frame has been read back.
    pub fn is_dark(&self, behind_is_dark: Option<bool>) -> bool {
        match self.theme {
            Theme::Light => false,
            Theme::Dark => true,
            Theme::Auto => behind_is_dark.unwrap_or(true),
        }
    }

    /// What to clear the screen to.
    pub fn background(&self, dark: bool) -> [f32; 4] {
        self.background_color.unwrap_or(if dark {
            [0.10, 0.11, 0.13, 1.0]
        } else {
            [0.87, 0.87, 0.89, 1.0]
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowControls {
    /// Ask before the RED control force-kills an application.
    /// On by default: force-kill loses unsaved work.
    pub confirm_force_kill: bool,
    /// How long a force-killed process scope gets to exit after SIGTERM
    /// before it is sent SIGKILL.
    pub force_kill_grace_ms: u64,
}

impl Default for WindowControls {
    fn default() -> Self {
        Self {
            confirm_force_kill: true,
            force_kill_grace_ms: 2000,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputConfig {
    pub keyboard_layout: String,
    pub keyboard_variant: String,
    pub keyboard_options: Option<String>,
    pub repeat_delay_ms: i32,
    pub repeat_rate: i32,
    pub natural_scroll: bool,
    pub tap_to_click: bool,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            keyboard_layout: String::new(),
            keyboard_variant: String::new(),
            keyboard_options: None,
            repeat_delay_ms: 200,
            repeat_rate: 25,
            natural_scroll: true,
            tap_to_click: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    /// Gap left around a newly placed window, in logical pixels.
    pub placement_margin: i32,
    /// Offset between cascaded windows.
    pub cascade_offset: i32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            placement_margin: 24,
            cascade_offset: 32,
        }
    }
}

impl Config {
    /// `$XDG_CONFIG_HOME/bitui/compositor.toml`, or `~/.config/...`.
    pub fn path() -> Option<PathBuf> {
        // An explicit path wins, which is how the integration tests run the
        // compositor against a configuration of their own without touching
        // the one the developer is using.
        if let Some(path) = std::env::var_os("BITUI_CONFIG") {
            return Some(PathBuf::from(path));
        }
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(dir.join("bitui").join("compositor.toml"))
    }

    /// Load the config, falling back to defaults on any problem. Problems are
    /// logged loudly but are never fatal.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            tracing::warn!("no HOME or XDG_CONFIG_HOME; using built-in defaults");
            return Self::with_default_keybindings();
        };

        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!("no config at {}; using built-in defaults", path.display());
                return Self::with_default_keybindings();
            }
            Err(err) => {
                tracing::warn!("cannot read {}: {err}; using defaults", path.display());
                return Self::with_default_keybindings();
            }
        };

        match toml::from_str::<Config>(&text) {
            Ok(mut config) => {
                if config.keybindings.is_empty() {
                    config.keybindings = Self::default_keybindings();
                }
                tracing::info!("loaded config from {}", path.display());
                config
            }
            Err(err) => {
                tracing::error!(
                    "{} is not valid: {err}. Using built-in defaults so the \
                     session still starts; fix the file and restart.",
                    path.display()
                );
                Self::with_default_keybindings()
            }
        }
    }

    fn with_default_keybindings() -> Self {
        Self {
            keybindings: Self::default_keybindings(),
            ..Default::default()
        }
    }

    /// The default keymap. Deliberately small: BitUI's bindings should feel
    /// familiar, and anything more belongs in the user's own config.
    pub fn default_keybindings() -> BTreeMap<String, String> {
        [
            ("Super+Space", "search"),
            ("Super+a", "applications"),
            ("Alt+Tab", "cycle-windows"),
            ("Alt+Shift+Tab", "cycle-windows-back"),
            ("Super+q", "close-window"),
            ("Super+Shift+q", "force-kill-window"),
            ("Super+m", "minimize-window"),
            ("Super+Up", "zoom-window"),
            ("Super+Return", "spawn:konsole"),
            ("Super+Shift+e", "quit"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_classic_aqua() {
        let c = Config::default();
        assert!(
            !c.appearance.liquid_glass,
            "Liquid Glass must be off by default"
        );
        assert!(
            c.window_controls.confirm_force_kill,
            "force-kill must confirm by default: it loses unsaved work"
        );
    }

    #[test]
    fn partial_config_keeps_defaults_for_the_rest() {
        let c: Config = toml::from_str("[appearance]\nliquid_glass = true\n").unwrap();
        assert!(c.appearance.liquid_glass);
        assert_eq!(c.appearance.controls_height, 28, "unset values keep defaults");
        assert!(c.window_controls.confirm_force_kill);
    }

    #[test]
    fn unknown_keys_are_rejected_rather_than_silently_ignored() {
        // A typo should be reported, not quietly dropped: a setting that
        // looks applied but is not is worse than an error.
        let err = toml::from_str::<Config>("[appearance]\nliquidglass = true\n");
        assert!(err.is_err());
    }

    #[test]
    fn every_default_binding_parses_to_a_known_action() {
        for (combo, action) in Config::default_keybindings() {
            assert!(
                crate::input::bindings::Binding::parse(&combo).is_some(),
                "default binding {combo} does not parse"
            );
            assert!(
                crate::input::bindings::Action::parse(&action).is_some(),
                "default action {action} is not a known action"
            );
        }
    }
}
