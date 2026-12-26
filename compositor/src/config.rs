//! Configuration.
//!
//! BitUI reads TOML from `$XDG_CONFIG_HOME/bitui/compositor.toml`. Every
//! value has a compiled-in default, so a missing, partial or corrupt config
//! never stops the compositor starting — a desktop that cannot log you in
//! because of a typo in a config file is a broken desktop.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub appearance: Appearance,
    pub network: Network,
    pub clock: ClockConfig,
    pub bluetooth: Bluetooth,
    pub window_controls: WindowControls,
    pub input: InputConfig,
    pub layout: Layout,
    /// Where the wallpapers are and whether to cycle them.
    pub wallpaper: Wallpaper,
    /// What the rest of the session's themes are.
    ///
    /// The compositor draws its own cursor and does not read a GTK
    /// theme, so most of this is not for it. It is here because
    /// Settings writes it into the same file, and this struct denies
    /// unknown fields: without it, one visit to the Themes page
    /// would make the whole config unreadable and silently reset
    /// every setting in it to the built-in defaults.
    pub themes: Themes,
    /// Per-screen settings, one `[[outputs]]` block each. A screen with no
    /// block gets the defaults, which is what makes a single-screen machine
    /// need no configuration at all.
    pub outputs: Vec<OutputConfig>,
    /// Keybindings, as `"Super+Space" = "search"`.
    pub keybindings: BTreeMap<String, String>,
}

/// Where wallpapers come from, and whether to change them.
impl Appearance {
    /// How the Dock should hide, as the Dock's own module wants it.
    pub fn dock_hiding(&self) -> crate::shell::panel::autohide::Settings {
        let defaults = crate::shell::panel::autohide::Settings::default();
        crate::shell::panel::autohide::Settings {
            enabled: self.dock_autohide,
            reveal_delay: Duration::from_millis(self.dock_reveal_delay_ms as u64),
            hide_delay: Duration::from_millis(self.dock_hide_delay_ms as u64),
            ..defaults
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Wallpaper {
    /// Folders to look in. Empty means the usual places —
    /// `~/Pictures`, `~/Wallpapers`, `/usr/share/backgrounds` — so
    /// somebody who keeps wallpapers on another drive can say so
    /// instead of being told where their pictures live.
    pub folders: Vec<std::path::PathBuf>,
    /// Whether to change the wallpaper on a timer.
    pub rotate: bool,
    /// How often, in minutes.
    pub interval_minutes: u32,
    /// Whether to go round in order or jump about.
    pub shuffle: bool,
    /// How a picture is made to fit a screen of another shape:
    /// `zoomed`, `fit`, `stretched`, `centred` or `tiled`. Empty means
    /// `zoomed`, which is right for nearly every photograph.
    ///
    /// Held as written rather than parsed into an enum, so that a
    /// spelling this build does not know is a warning and a sensible
    /// default rather than a config file that will not load at all.
    pub fit: String,
    /// Whether to say so when a picture costs more to load than the
    /// compositor's whole memory budget (ARCHITECTURE.md §11).
    ///
    /// On by default, because the cost is real and invisible: an 8K
    /// photograph is a few megabytes on disk and around half a
    /// gigabyte while it is being decoded, and on a machine with
    /// little memory that is the difference between a desktop and the
    /// out-of-memory killer. Off once the user has said they know.
    pub warn_large_wallpaper: bool,
}

impl Default for Wallpaper {
    /// Written out rather than derived, because one of these must not
    /// be a zero value: `#[derive(Default)]` would make
    /// `warn_large_wallpaper` false and quietly turn the warning off
    /// for everyone who has never edited their config.
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            rotate: false,
            shuffle: false,
            interval_minutes: 0,
            fit: String::new(),
            warn_large_wallpaper: true,
        }
    }
}

impl Wallpaper {
    /// How to fit a picture to the screen.
    ///
    /// An unknown name falls back to zoomed and says so once. The
    /// alternative — refusing the whole configuration file over one
    /// misspelt word — would take the user's panel layout and keyboard
    /// settings down with it.
    pub fn fit(&self) -> bitui_draw::picture::Fit {
        if self.fit.trim().is_empty() {
            return bitui_draw::picture::Fit::default();
        }
        match bitui_draw::picture::Fit::parse(&self.fit) {
            Some(fit) => fit,
            None => {
                tracing::warn!(
                    "wallpaper: unknown fit {:?}, using zoomed;                      try zoomed, fit, stretched, centred or tiled",
                    self.fit
                );
                bitui_draw::picture::Fit::default()
            }
        }
    }

    /// How often to change, never faster than a minute.
    ///
    /// Zero in the file would otherwise mean "change every frame",
    /// which would decode a photograph sixty times a second.
    pub fn interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(60 * self.interval_minutes.max(1) as u64)
    }

    /// The folders to search, falling back to the usual places.
    pub fn search(&self) -> Vec<std::path::PathBuf> {
        let named: Vec<std::path::PathBuf> = self
            .folders
            .iter()
            .filter(|folder| !folder.as_os_str().is_empty())
            .cloned()
            .collect();
        if named.is_empty() {
            bitui_draw::picture::find::default_folders()
        } else {
            named
        }
    }
}

/// Icons, cursors, styles and fonts for the rest of the session.
///
/// Written by Settings and read by the toolkits, not by the
/// compositor — with one exception: the cursor theme and its size
/// say what the pointer should look like, and the pointer is the
/// compositor's to draw.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Themes {
    /// Whether BitUI manages these at all. Off, Settings writes
    /// nothing and leaves them to whatever else sets them.
    pub manage: bool,
    /// Whether Settings may fetch themes from the internet.
    pub browse_online: bool,
    pub icons: String,
    pub cursors: String,
    pub style: String,
    pub font: String,
    /// The pointer size the rest of the desktop uses. Zero means
    /// nothing was chosen, and `appearance.cursor_height` decides.
    pub cursor_size: i32,
    pub font_size: i32,
}

impl Themes {
    /// How tall to draw the pointer.
    ///
    /// The Themes page sets a size for the whole session, and a
    /// pointer that is 32 pixels in every application and 19 in the
    /// compositor is worse than either size on its own. So that one
    /// wins when it is set, and `appearance.cursor_height` is the
    /// fallback for a config that has never been near the Themes
    /// page.
    pub fn cursor_height(&self, fallback: i32) -> i32 {
        if self.manage && self.cursor_size > 0 {
            self.cursor_size
        } else {
            fallback
        }
    }
}

/// What the user says about one screen, named by its connector.
///
/// ```toml
/// [[outputs]]
/// name = "DP-2"
/// position = [0, -1080]   # above the laptop panel
/// scale = 1.0
/// ```
///
/// The connector name is the key because it is the only identifier that
/// survives a reboot: the order the kernel reports screens in does not, and
/// neither does the order they were plugged in.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    pub name: String,
    /// Top-left corner in the global logical space. Omitted, the screen is
    /// placed left to right with the others, in connector-name order.
    pub position: Option<(i32, i32)>,
    /// Scale factor. Omitted or not positive, 1.0.
    pub scale: Option<f64>,
    /// Leave this screen dark, without unplugging it.
    pub disabled: bool,
    /// Treat this as the primary screen: where the panels go when they are
    /// set to `primary`, and where a new window lands when the pointer is
    /// not on any screen yet.
    pub primary: bool,
    /// Refresh rate in hertz, as `refresh = 144.0`.
    ///
    /// Omitted, BitUI runs the screen at the fastest rate it offers at
    /// its own resolution, which is what almost everyone wants and is
    /// not what the display's "preferred" flag says: a 180 Hz monitor
    /// usually flags 60.
    ///
    /// A rate the screen does not offer is not an error — it falls
    /// back to the fastest and logs what was available instead, since
    /// refusing to light up a screen over a number in a file is the
    /// worse failure.
    pub refresh: Option<f64>,
}

/// What the menu bar's clock shows.
///
/// Its own section because it is the first setting that is purely
/// about reading rather than about how the desktop looks or what it
/// talks to: `[clock] twenty_four_hour = false`.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockConfig {
    /// 13:05 rather than 1:05 pm.
    pub twenty_four_hour: bool,
    /// Show seconds. Off by default: it makes the clock redraw sixty
    /// times a minute instead of six, for a digit nobody reads.
    pub show_seconds: bool,
    /// Show the date beside the time.
    pub show_date: bool,
    /// Include the day of the week in the date.
    pub show_weekday: bool,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            twenty_four_hour: true,
            show_seconds: false,
            show_date: true,
            show_weekday: true,
        }
    }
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

/// Which stack the Bluetooth menu asks: `[bluetooth] backend = "bluez"`.
///
/// Its own section rather than a second key under `[network]`, because the
/// two are answered by different daemons and a machine can perfectly well
/// have one and not the other.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bluetooth {
    pub backend: crate::bt::Backend,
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

/// Which screens a panel appears on, once there is more than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// On every screen. What macOS does with the menu bar, and the default
    /// for it: a global menu bar that is missing from the screen you happen
    /// to be looking at is not global.
    #[default]
    Every,
    /// On the primary screen only — the one marked `primary = true` in an
    /// `[[outputs]]` block, or the first by connector name.
    Primary,
    /// On whichever screen is in use, following the pointer. What macOS does
    /// with the Dock, and the default for it.
    Active,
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
    /// Width of the invisible band around a window where a drag resizes it,
    /// in logical pixels. Unset, it scales with `controls_height`.
    ///
    /// Configurable because how big a grab target has to be depends on the
    /// pointing device: a trackpad and a trackball do not agree, and neither
    /// is wrong.
    pub resize_halo: Option<i32>,
    /// Whether windows cast a drop shadow.
    ///
    /// On by default, and not really optional: BitUI draws no frame around a
    /// window, so the shadow is the only thing separating one window from
    /// another or from the wallpaper (ARCHITECTURE.md §4). It is here for
    /// the same reason the notch is — someone will want it off — and
    /// because turning it off is the fastest way to tell whether it is
    /// responsible for something.
    pub window_shadow: bool,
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
    /// Which screens get a menu bar. `every` by default.
    pub menu_bar: Placement,
    /// Which screens get a Dock. `active` by default: it follows you, as the
    /// Dock on a second monitor should.
    pub dock: Placement,
    /// Height of the menu bar, in logical pixels. Everything else in the bar
    /// and the Dock is sized from this.
    pub bar_height: i32,
    /// Whether the Dock stays out of the way until the pointer goes to the
    /// bottom of the screen and waits there.
    ///
    /// Off by default: a Dock you cannot see is a Dock a newcomer does not
    /// know about, and that is the wrong first impression. On, it gives the
    /// screen back to the windows.
    pub dock_autohide: bool,
    /// How long the pointer must rest at the bottom of the screen before a
    /// hidden Dock comes out, in milliseconds.
    ///
    /// The delay is what makes hiding bearable: without it the Dock leaps
    /// out whenever the pointer crosses the bottom of the screen on its way
    /// somewhere else. Taste and pointing device both come into it — a
    /// trackpad and a mouse do not agree — so it is a number, not a
    /// constant.
    pub dock_reveal_delay_ms: u32,
    /// How long after the pointer leaves before the Dock goes away again,
    /// in milliseconds.
    ///
    /// Not zero. The gap between the trigger strip and the Dock itself
    /// reads as "gone" for a frame or two, and a Dock that vanishes as you
    /// reach for it cannot be clicked.
    pub dock_hide_delay_ms: u32,
    /// A picture for the desktop, the login screen and the lock screen.
    ///
    /// Any format the build can decode — PNG, JPEG, GIF, WebP, BMP,
    /// TIFF. Unset, BitUI draws its own gradient, which costs sixteen
    /// kilobytes against a photograph's several megabytes.
    ///
    /// Cropped to fill the screen, never stretched, and never letterboxed.
    pub wallpaper: Option<std::path::PathBuf>,
    /// Whether windows pull out of shape as they are dragged.
    pub wobbly_windows: bool,
    /// How far out of shape, 0 to 100.
    pub wobbly_strength: u8,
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
            resize_halo: None,
            controls_notch: true,
            window_shadow: true,
            font: None,
            font_strong: None,
            panels: true,
            panel_glass: true,
            menu_bar: Placement::Every,
            dock: Placement::Active,
            dock_autohide: false,
            dock_reveal_delay_ms: 300,
            dock_hide_delay_ms: 400,
            bar_height: 28,
            wallpaper: None,
            // Off by default. It is a lovely thing to turn on and a
            // strange thing to be given without asking.
            wobbly_windows: false,
            wobbly_strength: 55,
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
    /// Whether a **touchpad** scrolls the content with the fingers.
    ///
    /// A mouse wheel has its own setting, `mouse_natural_scroll`: see
    /// `input::devices` for why one switch cannot serve both.
    pub natural_scroll: bool,
    /// Whether a **mouse wheel** is inverted. Off: turning the wheel away
    /// from you goes up, as it has everywhere since the wheel existed.
    pub mouse_natural_scroll: bool,
    /// Tap a touchpad to click, and tap-and-drag to drag.
    pub tap_to_click: bool,
    /// Ignore the touchpad just after a keystroke, so the heel of a hand
    /// does not move the pointer mid-sentence.
    pub disable_while_typing: bool,
    /// Pointer speed, -1.0 (slowest) to 1.0 (fastest). 0.0 is libinput's
    /// own default, which is what a device does with no configuration.
    pub mouse_speed: f64,
    pub touchpad_speed: f64,
    /// How speed maps to pointer movement.
    pub mouse_accel: AccelProfile,
    pub touchpad_accel: AccelProfile,
    /// Swap the left and right buttons.
    pub left_handed: bool,
    /// Pressing the left and right buttons together counts as a middle
    /// click, for a device with no middle button.
    pub middle_emulation: bool,
    /// How a touchpad scrolls.
    pub scroll_method: ScrollMethod,
}

/// How pointer speed maps to how far the pointer goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccelProfile {
    /// The faster the device moves, the further the pointer goes. What a
    /// touchpad needs, because a finger runs out of touchpad.
    Adaptive,
    /// The same movement always moves the pointer the same distance.
    Flat,
}

/// How a touchpad scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScrollMethod {
    TwoFinger,
    Edge,
    /// Hold a button and move: for a trackball or a pointing stick.
    OnButtonDown,
    None,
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
            mouse_natural_scroll: false,
            tap_to_click: true,
            disable_while_typing: true,
            mouse_speed: 0.0,
            touchpad_speed: 0.0,
            // A mouse can be picked up and put down, so the same hand
            // movement giving the same pointer movement is a defensible
            // default; a finger cannot leave the touchpad and come back,
            // so a touchpad has to accelerate to cross a large screen.
            mouse_accel: AccelProfile::Flat,
            touchpad_accel: AccelProfile::Adaptive,
            left_handed: false,
            middle_emulation: false,
            scroll_method: ScrollMethod::TwoFinger,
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

    /// Load the config and say what went wrong instead of papering over it.
    ///
    /// The same reading as [`Self::load`], but a file that does not parse
    /// is an error rather than a reason to fall back to defaults. Used by
    /// the reload path: at startup a broken config must not stop the
    /// session starting, but replacing a working desktop's settings with
    /// built-in defaults because the user mistyped a colour would be much
    /// worse than refusing and saying so.
    ///
    /// A missing file is not an error — that is simply a desktop that has
    /// never been configured, and the defaults are the right answer.
    pub fn load_checked() -> Result<Self, String> {
        let Some(path) = Self::path() else {
            return Ok(Self::with_default_keybindings());
        };

        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::with_default_keybindings());
            }
            Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
        };

        let mut config: Config = toml::from_str(&text)
            .map_err(|err| format!("{} is not valid: {err}", path.display()))?;
        if config.keybindings.is_empty() {
            config.keybindings = Self::default_keybindings();
        }
        Ok(config)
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
            // BitUI's own terminal. This used to be `spawn:konsole`,
            // which did nothing at all on a machine without KDE
            // installed — which is most of them.
            ("Super+Return", "terminal"),
            // The near-universal shortcut for it.
            ("Super+l", "lock"),
            ("Super+Shift+e", "quit"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }
}

#[cfg(test)]
mod scroll_direction_tests {
    use super::*;

    /// A mouse wheel is not inverted unless somebody asks for it.
    ///
    /// Turning the wheel away from you moves the page up, as it has
    /// since the wheel existed. The touchpad is the other way, which
    /// is why the two have separate settings: one switch gets one of
    /// the devices wrong whichever way it is set.
    #[test]
    fn the_wheel_is_not_inverted_and_the_touchpad_is() {
        let input = InputConfig::default();
        assert!(
            !input.mouse_natural_scroll,
            "a mouse wheel must not be inverted by default"
        );
        assert!(
            input.natural_scroll,
            "a touchpad follows the fingers by default"
        );
    }

    /// And the file can say otherwise for either, independently.
    #[test]
    fn each_device_can_be_set_on_its_own() {
        let config: Config = toml::from_str(
            "[input]\nmouse_natural_scroll = true\nnatural_scroll = false\n",
        )
        .expect("a config");
        assert!(config.input.mouse_natural_scroll);
        assert!(!config.input.natural_scroll);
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

    /// Every key Settings writes into `[wallpaper]`.
    ///
    /// Same contract as the themes table, and the same reason:
    /// unknown fields are refused, so a key here that the
    /// compositor has not declared would reset the person's whole
    /// desktop to defaults.
    #[test]
    fn the_compositor_can_read_what_the_settings_app_writes_about_wallpapers() {
        let written = r#"
[wallpaper]
folders = ["/srv/walls", "/home/someone/Pictures/Nature"]
rotate = true
shuffle = false
interval_minutes = 15
fit = "tiled"
"#;
        let config: Config = toml::from_str(written).expect("the compositor must read this");
        assert_eq!(
            config.wallpaper.folders,
            vec![
                std::path::PathBuf::from("/srv/walls"),
                std::path::PathBuf::from("/home/someone/Pictures/Nature"),
            ]
        );
        assert!(config.wallpaper.rotate);
        assert!(!config.wallpaper.shuffle);
        assert_eq!(config.wallpaper.interval_minutes, 15);
        assert_eq!(config.wallpaper.interval(), std::time::Duration::from_secs(900));
        assert_eq!(config.wallpaper.fit(), bitui_draw::picture::Fit::Tile);
        // And the named folders are what is searched.
        assert_eq!(config.wallpaper.search().len(), 2);
    }

    /// An unset fit is zoomed, which is what a photograph wants.
    #[test]
    fn a_wallpaper_with_nothing_said_about_fit_is_zoomed() {
        let config: Config = toml::from_str("[wallpaper]\nrotate = false\n")
            .expect("a config");
        assert_eq!(config.wallpaper.fit(), bitui_draw::picture::Fit::Cover);
        assert_eq!(Config::default().wallpaper.fit(), bitui_draw::picture::Fit::Cover);
    }

    /// Every fit the Settings app can offer must survive the round trip.
    #[test]
    fn every_offered_fit_is_understood_by_the_compositor() {
        use bitui_draw::picture::Fit;
        for (written, expected) in [
            ("zoomed", Fit::Cover),
            ("fit", Fit::Contain),
            ("stretched", Fit::Stretch),
            ("centred", Fit::Centre),
            ("tiled", Fit::Tile),
        ] {
            let text = format!("[wallpaper]\nfit = \"{written}\"\n");
            let config: Config = toml::from_str(&text).expect("a config");
            assert_eq!(config.wallpaper.fit(), expected, "fit = {written:?}");
        }
    }

    /// A misspelt fit must not take the rest of the file down with it.
    #[test]
    fn an_unknown_fit_falls_back_rather_than_failing_the_whole_config() {
        let config: Config = toml::from_str(
            "[wallpaper]\nfit = \"squished\"\ninterval_minutes = 7\n",
        )
        .expect("the file must still load");
        assert_eq!(config.wallpaper.fit(), bitui_draw::picture::Fit::Cover);
        assert_eq!(config.wallpaper.interval_minutes, 7, "the rest still applies");
    }

    /// Every key Settings writes into `[themes]`.
    ///
    /// This list is the contract between the two programs, and it
    /// is spelled out rather than derived because that is the point:
    /// if Settings grows a key and this does not, the test fails
    /// here instead of the whole config becoming unreadable on
    /// somebody's desktop.
    #[test]
    fn the_compositor_can_read_what_the_settings_app_writes_about_themes() {
        let written = r#"
[themes]
manage = true
browse_online = false
icons = "WhiteSur-dark"
cursors = "WhiteSur-cursors"
style = "WhiteSur-Dark"
font = "Inter"
cursor_size = 32
font_size = 11
"#;
        let config: Config = toml::from_str(written).expect("the compositor must read this");
        assert!(config.themes.manage);
        assert!(!config.themes.browse_online);
        assert_eq!(config.themes.icons, "WhiteSur-dark");
        assert_eq!(config.themes.cursors, "WhiteSur-cursors");
        assert_eq!(config.themes.style, "WhiteSur-Dark");
        assert_eq!(config.themes.font, "Inter");
        assert_eq!(config.themes.cursor_size, 32);
        assert_eq!(config.themes.font_size, 11);
    }

    /// The bug this exists to prevent.
    ///
    /// `Config` denies unknown fields, so a table the compositor has
    /// never heard of does not mean "ignore that bit" — it means the
    /// entire file fails to parse and every setting in it reverts to
    /// a built-in default. One visit to the Themes page would have
    /// reset the person's whole desktop.
    #[test]
    fn a_table_the_compositor_does_not_know_destroys_the_whole_config() {
        let with_unknown = "[appearance]\nliquid_glass = true\n\n[invented]\nx = 1\n";
        assert!(
            toml::from_str::<Config>(with_unknown).is_err(),
            "unknown tables are refused, which is why [themes] has to be declared"
        );
        // And the same file without the invented table is fine, so
        // it really is the table that does it.
        assert!(toml::from_str::<Config>("[appearance]\nliquid_glass = true\n").is_ok());
    }

    #[test]
    fn the_pointer_size_from_the_themes_page_wins_when_it_is_set() {
        let mut themes = Themes {
            manage: true,
            cursor_size: 32,
            ..Themes::default()
        };
        assert_eq!(themes.cursor_height(19), 32);
        // Not set: the appearance setting decides.
        themes.cursor_size = 0;
        assert_eq!(themes.cursor_height(19), 19);
        // Management turned off: BitUI is not to touch it, so the
        // compositor goes back to its own setting too.
        themes.cursor_size = 32;
        themes.manage = false;
        assert_eq!(themes.cursor_height(19), 19);
    }

    #[test]
    fn a_config_written_before_the_themes_page_existed_still_loads() {
        let old = "[appearance]\nliquid_glass = true\ncursor_height = 24\n";
        let config: Config = toml::from_str(old).expect("an older config must still load");
        assert_eq!(config.appearance.cursor_height, 24);
        // And with nothing said about themes, nothing is claimed.
        assert_eq!(config.themes, Themes::default());
        assert!(!config.themes.manage);
        assert_eq!(config.themes.cursor_height(24), 24);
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
