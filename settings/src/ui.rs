//! What Settings shows, where everything is, and what a click lands on.
//!
//! There is no toolkit here, for the reason given in `bitui_draw`: pulling
//! one in to draw a sidebar and some switches would cost more than the whole
//! compositor is budgeted (ARCHITECTURE.md §11). So this module is the
//! toolkit — the small part of one that Settings actually needs.
//!
//! It holds no Wayland and no pixels. It turns a [`Settings`] into a list of
//! rows, lays those rows out in a window of a given size, and says what a
//! point hits. That makes every question worth asking about this window —
//! does the Displays pane list the right screens, does dragging the slider
//! that far give that value, does clicking there toggle the right setting —
//! a question a unit test can ask, with no compositor and no display.
//! `paint` draws what this describes, and `main` feeds it input.

use smithay::utils::{Logical, Point as RawPoint, Rectangle as RawRect, Size as RawSize};

/// Logical pixels in the Settings window, which is the only space this
/// module works in.
pub type Point = RawPoint<i32, Logical>;
pub type Rectangle = RawRect<i32, Logical>;
pub type Size = RawSize<i32, Logical>;

/// `Size` and `Point` are smithay's, which have no struct literal syntax
/// here, so these two keep the layout code readable.
pub fn point(x: i32, y: i32) -> Point {
    Point::from((x, y))
}

pub fn size(w: i32, h: i32) -> Size {
    Size::from((w, h))
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle {
    Rectangle::new(point(x, y), size(w, h))
}

use crate::model::{self, Backend, BtBackend, Placement, Reveal, Settings, Theme};

/// The window's natural size. It does not resize below this.
pub const MIN_WIDTH: i32 = 680;
pub const MIN_HEIGHT: i32 = 470;

/// How wide the list of panes down the left is.
pub const SIDEBAR: i32 = 194;

/// One of the pages in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Appearance,
    Themes,
    Wallpaper,
    Desktop,
    Shortcuts,
    Mouse,
    Keyboard,
    Displays,
    Network,
    Time,
    About,
}

impl Pane {
    pub const ALL: [Pane; 11] = [
        Pane::Appearance,
        Pane::Themes,
        Pane::Wallpaper,
        Pane::Desktop,
        Pane::Shortcuts,
        Pane::Mouse,
        Pane::Keyboard,
        Pane::Displays,
        Pane::Network,
        Pane::Time,
        Pane::About,
    ];

    /// The name in the sidebar, and the heading on the page.
    pub fn title(self) -> &'static str {
        match self {
            Pane::Appearance => "Appearance",
            Pane::Themes => "Themes & Fonts",
            Pane::Wallpaper => "Wallpaper",
            Pane::Desktop => "Desktop & Dock",
            Pane::Shortcuts => "Shortcuts",
            Pane::Mouse => "Mouse & Touchpad",
            Pane::Keyboard => "Keyboard",
            Pane::Displays => "Displays",
            Pane::Network => "Network & Bluetooth",
            Pane::Time => "Date & Time",
            Pane::About => "About",
        }
    }

    /// What the compositor calls this page when it launches Settings at it,
    /// as in `bitui-settings network`.
    pub fn key(self) -> &'static str {
        match self {
            Pane::Appearance => "appearance",
            Pane::Themes => "themes",
            Pane::Wallpaper => "wallpaper",
            Pane::Desktop => "desktop",
            Pane::Shortcuts => "shortcuts",
            Pane::Mouse => "mouse",
            Pane::Keyboard => "keyboard",
            Pane::Displays => "displays",
            Pane::Network => "network",
            Pane::Time => "time",
            Pane::About => "about",
        }
    }

    /// The page a command line asked for. Unknown names open Appearance
    /// rather than failing: Settings opening on the wrong page is a far
    /// better outcome than Settings not opening.
    pub fn parse(name: &str) -> Pane {
        let name = name.trim().to_ascii_lowercase();
        if let Some(pane) = Pane::ALL.into_iter().find(|pane| pane.key() == name) {
            return pane;
        }
        // ...and the names a person would type rather than the keys.
        match name.as_str() {
            "dock" | "menu bar" | "menubar" | "desktop & dock" => Pane::Desktop,
            "background" | "picture" | "wallpapers" => Pane::Wallpaper,
            "theme" | "icons" | "fonts" | "cursors" | "style" | "themes & fonts" => Pane::Themes,
            "keys" | "keyboard" | "keybindings" | "shortcut" => Pane::Shortcuts,
            "wifi" | "wi-fi" | "wlan" | "bluetooth" | "bt" => Pane::Network,
            "display" | "screens" | "screen" => Pane::Displays,
            "pointer" | "trackpad" | "touchpad" | "mouse & touchpad" => Pane::Mouse,
            "keys board" | "typing" | "layout" => Pane::Keyboard,
            "clock" | "date" | "date & time" | "time & date" => Pane::Time,
            _ => Pane::Appearance,
        }
    }
}

/// Which setting a row changes.
///
/// A row carries one of these rather than a closure so that the layout, the
/// painter and the tests can all name the same row without any of them
/// holding a borrow on the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Id {
    // Mouse & Touchpad
    MouseNaturalScroll,
    MouseSpeed,
    LeftHanded,
    MiddleEmulation,
    NaturalScroll,
    TouchpadSpeed,
    TapToClick,
    DisableWhileTyping,
    // Keyboard
    KeyboardLayout,
    KeyboardVariant,
    RepeatDelay,
    RepeatRate,
    // Date & Time
    TwentyFourHour,
    ShowSeconds,
    ShowDate,
    ShowWeekday,

    Theme,
    Panels,
    PanelGlass,
    LiquidGlass,
    MenuBar,
    DockPlacement,
    DockAutohide,
    DockRevealDelay,
    DockHideDelay,
    BarHeight,
    ControlsReveal,
    ControlsNotch,
    CornerRadius,
    CursorHeight,
    InvertCursor,
    NetworkBackend,
    BluetoothBackend,
    /// Which picture is on the desktop.
    Wallpaper,
    /// Not a setting: the large preview of it.
    WallpaperPreview,
    Wobbly,
    WobblyStrength,
    // Wallpaper
    /// The grid of pictures.
    WallpaperGallery,
    /// A folder to look in, by its path; and the row that adds one.
    WallpaperFolder(String),
    WallpaperFolderNew,
    WallpaperFolderAdd,
    WallpaperFit,
    WallpaperWarnLarge,
    WallpaperRotate,
    WallpaperInterval,
    WallpaperShuffle,
    // Themes & Fonts
    /// Whether this page manages the rest of the desktop's themes at
    /// all. Off, nothing below it is shown and nothing is written.
    ThemeManaging,
    /// Which of icons, cursors, styles and fonts the page is showing.
    ThemeKind,
    /// The theme chosen for the kind on show.
    ThemeChosen,
    /// What the chosen theme looks like.
    ThemeSample,
    /// Remove the chosen theme, if it was installed here.
    ThemeRemove,
    ThemeCursorSize,
    ThemeFontSize,
    /// The path to install from, and the button that does it.
    ThemeInstallPath,
    ThemeInstall,
    /// Whether themes may be fetched from the internet.
    ThemeBrowse,
    ThemeSearchText,
    ThemeSearch,
    /// Which search result is shown, and the button that installs it.
    ThemeResult,
    ThemeDownload,
    /// A custom shortcut, by the key that triggers it.
    Shortcut(String),
    /// One of the desktop's own, which is shown but not editable.
    ShortcutBuiltin,
    /// Open the form.
    ShortcutNew,
    /// The key combination being captured.
    ShortcutKeys,
    /// What the shortcut starts.
    ShortcutTarget,
    /// The command being typed.
    ShortcutCommand,
    /// Add the drafted shortcut, or abandon it.
    ShortcutSave,
    ShortcutCancel,
    /// A screen's scale, by connector name.
    ScreenScale(String),
    /// Which screen the menu bar calls primary.
    ScreenPrimary(String),
    /// Whether a screen is used at all.
    ScreenEnabled(String),
    /// Not a setting: a line of text, as on the About page.
    Note,
}

/// The kind of control on the right-hand side of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// A switch.
    Toggle { on: bool },
    /// A row of buttons, one of them chosen.
    Choice {
        options: Vec<String>,
        selected: usize,
    },
    /// A continuous value with a readout.
    Slider {
        value: i32,
        min: i32,
        max: i32,
        /// What to write after the number, such as "px".
        unit: &'static str,
    },
    /// One of a list, stepped through with two arrows. For a list too
    /// long to be a row of buttons — there may be two hundred
    /// pictures, and `Choice` would draw two hundred of them.
    Stepper {
        value: String,
        index: usize,
        count: usize,
    },
    /// A picture of what is currently chosen. Tall, and the painter
    /// fills it; nothing to click.
    Preview,
    /// A strip of sample icons from an icon theme.
    ///
    /// An icon theme is a set of pictures, and a page that offers
    /// you one by name and shows you nothing is a page that makes
    /// you install it to find out what it looks like.
    Sample,
    /// A grid of pictures to choose from.
    ///
    /// A stepper through two hundred wallpapers means clicking an
    /// arrow two hundred times and reading filenames, which is no
    /// way to choose a picture: you choose one by looking at it.
    Gallery {
        /// How many there are to show.
        count: usize,
        /// Which is chosen, if any. The first cell is always the
        /// gradient, so a picture's cell is its index plus one.
        chosen: Option<usize>,
        /// How many rows of them to draw.
        rows: usize,
    },
    /// A button. `danger` colours it as something that takes away.
    Button { label: String, danger: bool },
    /// A line of text being typed.
    Text {
        value: String,
        /// What to show when nothing has been typed yet.
        placeholder: String,
        /// Whether keystrokes are going here.
        focused: bool,
    },
    /// Nothing to change: the row is text only.
    None,
}

/// One line of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: Id,
    pub label: String,
    /// The sentence under the label. Empty for a row that needs none.
    pub detail: String,
    pub control: Control,
}

impl Row {
    fn toggle(id: Id, label: &str, detail: &str, on: bool) -> Row {
        Row {
            id,
            label: label.to_owned(),
            detail: detail.to_owned(),
            control: Control::Toggle { on },
        }
    }

    fn choice<T: Copy + PartialEq>(
        id: Id,
        label: &str,
        detail: &str,
        all: &[T],
        current: T,
        name: impl Fn(T) -> &'static str,
    ) -> Row {
        Row {
            id,
            label: label.to_owned(),
            detail: detail.to_owned(),
            control: Control::Choice {
                options: all.iter().map(|value| name(*value).to_owned()).collect(),
                selected: all.iter().position(|value| *value == current).unwrap_or(0),
            },
        }
    }

    fn slider(id: Id, label: &str, detail: &str, value: i32, bounds: (i32, i32), unit: &'static str) -> Row {
        Row {
            id,
            label: label.to_owned(),
            detail: detail.to_owned(),
            control: Control::Slider {
                value,
                min: bounds.0,
                max: bounds.1,
                unit,
            },
        }
    }

    /// A row holding a line of text the person types.
    ///
    /// Not focused here: focus belongs to whichever field was last
    /// clicked, which the page cannot know from the settings alone.
    fn text_focused(
        id: Id,
        focused: bool,
        label: &str,
        detail: &str,
        value: &str,
        placeholder: &'static str,
    ) -> Row {
        Row {
            id,
            label: label.to_owned(),
            detail: detail.to_owned(),
            control: Control::Text {
                value: value.to_owned(),
                placeholder: placeholder.to_owned(),
                focused,
            },
        }
    }

    fn note(label: &str, detail: &str) -> Row {
        Row {
            id: Id::Note,
            label: label.to_owned(),
            detail: detail.to_owned(),
            control: Control::None,
        }
    }
}

/// The rows of one page, for these settings and these screens.
///
/// `screens` is what the compositor reports it is driving. Settings cannot
/// invent that list — a screen it has never seen has no name to write into
/// the file — so the Displays page falls back to whatever the file already
/// mentions, and says so when there is nothing at all.
pub struct Catalogue<'a> {
    /// What the compositor reports it is driving.
    pub screens: &'a [String],
    /// Pictures the picker can reach, from [`crate::pictures`].
    pub pictures: &'a [std::path::PathBuf],
    /// Installed applications: desktop entry id, and the name to show.
    pub apps: &'a [(String, String)],
    /// The shortcut being put together, if the form is open.
    pub draft: Option<&'a crate::shortcuts::Draft>,
    /// Which plain text row has the cursor, so it can be drawn with
    /// one. A row cannot know this from the settings alone.
    pub text_focus: Option<Id>,
    /// What the Themes page is working with. Not settings: a list of
    /// what is installed and whatever a search last returned.
    pub themes: &'a ThemeState,
    /// How wide the gallery may be, so the rows know how many lines
    /// of thumbnails they need before the layout runs.
    pub gallery_width: i32,
    /// The folder being typed into the Wallpaper page.
    pub folder_draft: &'a str,
}

/// What the Themes page knows at this moment.
///
/// Rebuilt from the disk when the page is opened, because a theme
/// installed a second ago should appear without restarting
/// Settings.
#[derive(Debug, Default, Clone)]
pub struct ThemeState {
    /// Which kind of thing the page is showing.
    pub kind: usize,
    /// What is installed of each kind, in [`crate::themes::Kind::ALL`]
    /// order.
    pub installed: [Vec<String>; 4],
    /// The path typed into the install row.
    pub path: String,
    /// What is being searched for online.
    pub search: String,
    /// What the last search returned.
    pub results: Vec<crate::store::Listing>,
    /// Which result is shown.
    pub result: usize,
    /// Whether a search or a download is happening right now.
    pub busy: bool,
    /// The last thing that happened, shown under the page.
    pub notice: String,
}

impl ThemeState {
    pub fn kind(&self) -> crate::themes::Kind {
        crate::themes::Kind::ALL[self.kind.min(crate::themes::Kind::ALL.len() - 1)]
    }

    pub fn installed_now(&self) -> &[String] {
        &self.installed[self.kind.min(3)]
    }

    pub fn chosen(&self) -> Option<&crate::store::Listing> {
        self.results.get(self.result)
    }
}

impl Catalogue<'_> {
    /// Where the current picture sits in the list, if it is in it at
    /// all. A path typed into the file by hand usually is not, and that
    /// is not an error: the stepper starts from the beginning and the
    /// row still says what is actually set.
    fn picture_index(&self, current: Option<&std::path::Path>) -> Option<usize> {
        let current = current?;
        self.pictures.iter().position(|path| path == current)
    }

    fn app_name(&self, id: &str) -> Option<String> {
        self.apps
            .iter()
            .find(|(entry, _)| entry == id)
            .map(|(_, name)| name.clone())
    }
}

pub fn rows(settings: &Settings, pane: Pane, catalogue: &Catalogue<'_>) -> Vec<Row> {
    let screens = catalogue.screens;
    match pane {
        Pane::Appearance => vec![
            Row::choice(
                Id::Theme,
                "Appearance",
                "Automatic follows the desktop portal, so it changes with the rest of the session.",
                &Theme::ALL,
                settings.theme,
                Theme::label,
            ),
            Row::slider(
                Id::CornerRadius,
                "Window corners",
                "How far the corners of every window are rounded off.",
                settings.window_corner_radius,
                model::CORNER_RADIUS,
                "px",
            ),
            Row::choice(
                Id::ControlsReveal,
                "Window controls",
                "Hidden until the pointer goes for them, or always out.",
                &Reveal::ALL,
                settings.controls_reveal,
                Reveal::label,
            ),
            Row::toggle(
                Id::ControlsNotch,
                "Notch behind the controls",
                "Keeps the controls off the application's own top-left corner.",
                settings.controls_notch,
            ),
            Row::slider(
                Id::CursorHeight,
                "Pointer size",
                "",
                settings.cursor_height,
                model::CURSOR_HEIGHT,
                "px",
            ),
            Row::toggle(
                Id::Wobbly,
                "Wobbly windows",
                "Windows pull out of shape as you drag them, and settle when you let go.",
                settings.wobbly,
            ),
            Row::slider(
                Id::WobblyStrength,
                "Wobbliness",
                "How far out of shape. At zero a window does not wobble at all.",
                settings.wobbly_strength,
                model::WOBBLY_STRENGTH,
                "%",
            ),
            Row::toggle(
                Id::InvertCursor,
                "Invert the pointer",
                "A light pointer on a dark desktop, rather than dark on light.",
                settings.invert_cursor,
            ),
        ],
        Pane::Desktop => vec![
            Row::toggle(
                Id::Panels,
                "Menu bar and Dock",
                "Both are drawn by the compositor itself. Turning them off leaves a bare desktop.",
                settings.panels,
            ),
            Row::choice(
                Id::MenuBar,
                "Show the menu bar on",
                "",
                &Placement::ALL,
                settings.menu_bar,
                Placement::label,
            ),
            Row::choice(
                Id::DockPlacement,
                "Show the Dock on",
                "",
                &Placement::ALL,
                settings.dock,
                Placement::label,
            ),
            Row::toggle(
                Id::DockAutohide,
                "Hide the Dock until needed",
                "It stays out of the way and comes out when the pointer \
                 rests at the bottom of the screen.",
                settings.dock_autohide,
            ),
            Row::slider(
                Id::DockRevealDelay,
                "Wait before it appears",
                "Long enough that crossing the bottom of the screen on the \
                 way somewhere else does not bring it out.",
                settings.dock_reveal_delay,
                model::DOCK_DELAY,
                "ms",
            ),
            Row::slider(
                Id::DockHideDelay,
                "Wait before it goes away",
                "Long enough to reach it after leaving the edge.",
                settings.dock_hide_delay,
                model::DOCK_DELAY,
                "ms",
            ),
            Row::slider(
                Id::BarHeight,
                "Menu bar height",
                "Everything in the bar and the Dock is sized from this.",
                settings.bar_height,
                model::BAR_HEIGHT,
                "px",
            ),
            Row::toggle(
                Id::PanelGlass,
                "Glass behind the panels",
                "The bar and the Dock take the colour of whatever is behind them.",
                settings.panel_glass,
            ),
            Row::toggle(
                Id::LiquidGlass,
                "Liquid Glass",
                "Off by default. Heavier, and it makes text harder to read.",
                settings.liquid_glass,
            ),
        ],
        Pane::Themes => {
            let state = catalogue.themes;
            let kind = state.kind();
            let kind_labels: Vec<&'static str> =
                crate::themes::Kind::ALL.iter().map(|k| k.label()).collect();

            let mut rows = vec![Row::toggle(
                Id::ThemeManaging,
                "Manage themes and fonts",
                "Off, BitUI writes none of these and leaves your icons, cursors, \
                 style and fonts to whatever else sets them.",
                settings.theme_managing,
            )];
            if !settings.theme_managing {
                rows.push(Row {
                    id: Id::ThemeKind,
                    label: "Turned off".to_owned(),
                    detail: "Nothing on this page is written while that switch is off."
                        .to_owned(),
                    control: Control::None,
                });
                return rows;
            }

            rows.push(Row {
                id: Id::ThemeKind,
                label: "Showing".to_owned(),
                detail: String::new(),
                control: Control::Choice {
                    options: kind_labels.iter().map(|l| (*l).to_owned()).collect(),
                    selected: state.kind.min(kind_labels.len() - 1),
                },
            });

            // What is chosen, out of what is installed.
            let installed = state.installed_now();
            let current = match kind {
                crate::themes::Kind::Icons => settings.icon_theme.as_str(),
                crate::themes::Kind::Cursors => settings.cursor_theme.as_str(),
                crate::themes::Kind::Style => settings.style_theme.as_str(),
                crate::themes::Kind::Fonts => settings.interface_font.as_str(),
            };
            let index = installed.iter().position(|name| name == current);
            rows.push(Row {
                id: Id::ThemeChosen,
                label: kind.one().to_owned(),
                detail: if installed.is_empty() {
                    format!("No {} are installed yet.", kind.label().to_lowercase())
                } else if current.is_empty() {
                    "Not set, so the system chooses.".to_owned()
                } else if index.is_none() {
                    // Set to something that is not installed. Say so,
                    // rather than quietly showing the first in the
                    // list as though it were in use.
                    format!("{current} is set but is not installed.")
                } else {
                    String::new()
                },
                control: Control::Stepper {
                    value: if current.is_empty() {
                        "System default".to_owned()
                    } else {
                        current.to_owned()
                    },
                    index: index.unwrap_or(0),
                    count: installed.len(),
                },
            });

            // What it actually looks like. Only for the kinds that
            // are pictures: a font is shown by the text on the page
            // and a GTK theme cannot be previewed without running a
            // GTK application.
            if matches!(
                kind,
                crate::themes::Kind::Icons | crate::themes::Kind::Cursors
            ) && !current.is_empty()
            {
                rows.push(Row {
                    id: Id::ThemeSample,
                    label: String::new(),
                    detail: String::new(),
                    control: Control::Sample,
                });
            }

            match kind {
                crate::themes::Kind::Cursors => rows.push(Row::slider(
                    Id::ThemeCursorSize,
                    "Pointer size",
                    "What the rest of the desktop draws its pointer at.",
                    settings.cursor_size,
                    crate::model::CURSOR_SIZE,
                    "px",
                )),
                crate::themes::Kind::Fonts => rows.push(Row::slider(
                    Id::ThemeFontSize,
                    "Text size",
                    "",
                    settings.font_size,
                    crate::model::FONT_SIZE,
                    "pt",
                )),
                _ => {}
            }

            if !current.is_empty() && index.is_some() && kind != crate::themes::Kind::Fonts {
                rows.push(Row {
                    id: Id::ThemeRemove,
                    label: format!("Remove {current}"),
                    detail: "Only removes it if you installed it here. One that came \
                             with the system is left alone."
                        .to_owned(),
                    control: Control::Button {
                        label: "Remove".to_owned(),
                        danger: true,
                    },
                });
            }

            // Installing from something already on the disk. Always
            // offered: it needs no network and no permission.
            rows.push(Row {
                id: Id::ThemeInstallPath,
                label: "Install from".to_owned(),
                detail: "A folder, or a .tar.gz, .tar.xz or .zip you have downloaded."
                    .to_owned(),
                control: Control::Text {
                    value: state.path.clone(),
                    placeholder: "~/Downloads/theme.tar.xz".to_owned(),
                    focused: catalogue.text_focus == Some(Id::ThemeInstallPath),
                },
            });
            rows.push(Row {
                id: Id::ThemeInstall,
                label: format!("Install as {}", kind.label().to_lowercase()),
                detail: "Unpacks it, finds the themes inside and puts them where \
                         the desktop looks."
                    .to_owned(),
                control: Control::Button {
                    label: "Install".to_owned(),
                    danger: false,
                },
            });

            // And the part that goes out to the internet, which is
            // off until it is asked for.
            rows.push(Row::toggle(
                Id::ThemeBrowse,
                "Find themes online",
                "Off, Settings makes no network request at all. On, it searches \
                 gnome-look.org, sending nothing but what you type.",
                settings.browse_online,
            ));

            if settings.browse_online {
                rows.push(Row {
                    id: Id::ThemeSearchText,
                    label: "Search".to_owned(),
                    detail: String::new(),
                    control: Control::Text {
                        value: state.search.clone(),
                        placeholder: "Leave empty for the most downloaded".to_owned(),
                        focused: catalogue.text_focus == Some(Id::ThemeSearchText),
                    },
                });
                rows.push(Row {
                    id: Id::ThemeSearch,
                    label: format!("Search for {}", kind.label().to_lowercase()),
                    detail: format!("On {}.", crate::store::OPENDESKTOP.name),
                    control: Control::Button {
                        label: if state.busy {
                            "Searching…".to_owned()
                        } else {
                            "Search".to_owned()
                        },
                        danger: false,
                    },
                });
                if let Some(listing) = state.chosen() {
                    rows.push(Row {
                        id: Id::ThemeResult,
                        label: "Result".to_owned(),
                        detail: format!(
                            "by {} · {}",
                            if listing.author.is_empty() {
                                "someone"
                            } else {
                                listing.author.as_str()
                            },
                            crate::store::downloads_label(listing.downloads),
                        ),
                        control: Control::Stepper {
                            value: listing.name.clone(),
                            index: state.result,
                            count: state.results.len(),
                        },
                    });
                    let file = listing.best_file();
                    rows.push(Row {
                        id: Id::ThemeDownload,
                        label: "Download and install".to_owned(),
                        detail: match file {
                            Some(file) if file.kilobytes > 0 => {
                                format!("{} · {} MB", file.name, file.kilobytes / 1024)
                            }
                            Some(file) => file.name.clone(),
                            None => "Nothing here that BitUI can unpack.".to_owned(),
                        },
                        control: Control::Button {
                            label: if state.busy {
                                "Working…".to_owned()
                            } else {
                                "Install".to_owned()
                            },
                            danger: false,
                        },
                    });
                } else if !state.results.is_empty() {
                    // Searched, and nothing came back.
                    rows.push(Row {
                        id: Id::ThemeResult,
                        label: "Result".to_owned(),
                        detail: "Nothing matched.".to_owned(),
                        control: Control::None,
                    });
                }
            }

            if !state.notice.is_empty() {
                rows.push(Row {
                    id: Id::Note,
                    label: "Last action".to_owned(),
                    detail: state.notice.clone(),
                    control: Control::None,
                });
            }
            rows
        }
        Pane::Wallpaper => {
            let count = catalogue.pictures.len();
            let chosen = catalogue.picture_index(settings.wallpaper.as_deref());
            let name = match &settings.wallpaper {
                None => "BitUI gradient".to_owned(),
                Some(path) => crate::pictures::label(path),
            };
            let mut rows = vec![
                Row {
                    id: Id::WallpaperPreview,
                    label: String::new(),
                    detail: String::new(),
                    control: Control::Preview,
                },
                Row {
                    id: Id::Wallpaper,
                    label: "Picture".to_owned(),
                    detail: if count == 0 {
                        "No pictures found. Add a folder below.".to_owned()
                    } else {
                        format!("{count} found in the folders below.")
                    },
                    control: Control::Stepper {
                        value: name,
                        index: chosen.map_or(0, |index| index + 1),
                        // One more than there are pictures: the first
                        // position is the gradient, which is a real
                        // choice and not the absence of one.
                        count: count + 1,
                    },
                },
            ];

            // The grid. This is how a picture is actually chosen —
            // by looking at it — and the stepper above stays because
            // it is what a keyboard can drive.
            if count > 0 {
                rows.push(Row {
                    id: Id::WallpaperGallery,
                    label: String::new(),
                    detail: String::new(),
                    control: Control::Gallery {
                        count,
                        chosen: Some(chosen.map_or(0, |index| index + 1)),
                        rows: tile_rows(count, catalogue.gallery_width),
                    },
                });
            }

            // How it is fitted. Beside the picture, because it is a
            // property of the picture and not of the folders.
            let fit = model::wallpaper_fit_index(&settings.wallpaper_fit);
            rows.push(Row {
                id: Id::WallpaperFit,
                label: "How it fits".to_owned(),
                detail: "When the picture is not the same shape as the screen."
                    .to_owned(),
                control: Control::Stepper {
                    value: model::WALLPAPER_FITS[fit].1.to_owned(),
                    index: fit,
                    count: model::WALLPAPER_FITS.len(),
                },
            });

            // Where to look. Empty means the usual places, and
            // saying so is better than an empty list that looks
            // broken.
            rows.push(Row {
                id: Id::Note,
                label: "Where to look".to_owned(),
                detail: if settings.wallpaper_folders.is_empty() {
                    "BitUI's own wallpapers. Nothing in your home is searched \
                     unless you say so, so the list stays wallpapers rather \
                     than every photograph you own. Add a folder below to \
                     include your own."
                        .to_owned()
                } else {
                    String::new()
                },
                control: Control::None,
            });
            for folder in &settings.wallpaper_folders {
                rows.push(Row {
                    id: Id::WallpaperFolder(folder.display().to_string()),
                    label: folder.display().to_string(),
                    detail: String::new(),
                    control: Control::Button {
                        label: "Remove".to_owned(),
                        danger: true,
                    },
                });
            }
            rows.push(Row {
                id: Id::WallpaperFolderNew,
                label: "Add a folder".to_owned(),
                detail: String::new(),
                control: Control::Text {
                    value: catalogue.folder_draft.to_owned(),
                    placeholder: "~/Drive/Wallpapers".to_owned(),
                    focused: catalogue.text_focus == Some(Id::WallpaperFolderNew),
                },
            });
            rows.push(Row {
                id: Id::WallpaperFolderAdd,
                label: "Look in that folder too".to_owned(),
                detail: String::new(),
                control: Control::Button {
                    label: "Add".to_owned(),
                    danger: false,
                },
            });

            // Changing it on a timer.
            rows.push(Row::toggle(
                Id::WallpaperRotate,
                "Change the picture by itself",
                "Picks another one from these folders every so often.",
                settings.wallpaper_rotate,
            ));
            if settings.wallpaper_rotate {
                rows.push(Row::slider(
                    Id::WallpaperInterval,
                    "How often",
                    "",
                    settings.wallpaper_interval,
                    model::WALLPAPER_INTERVAL,
                    " min",
                ));
                rows.push(Row::toggle(
                    Id::WallpaperShuffle,
                    "In a jumbled order",
                    "Off, it goes through them in order. Either way the same picture \
                     never comes round twice running.",
                    settings.wallpaper_shuffle,
                ));
            }

            rows.push(Row::toggle(
                Id::WallpaperWarnLarge,
                "Warn me about large pictures",
                "A big photograph can need several hundred megabytes while it is \
                 being loaded, which on a machine short of memory is worth \
                 knowing. Turn this off once you have decided you do not mind.",
                settings.wallpaper_warn_large,
            ));

            if settings.wallpaper.is_some() {
                rows.push(Row {
                    id: Id::Wallpaper,
                    label: "Use the gradient instead".to_owned(),
                    detail: "BitUI's own background, which costs no memory worth measuring."
                        .to_owned(),
                    control: Control::Button {
                        label: "Use gradient".to_owned(),
                        danger: false,
                    },
                });
            }
            rows
        }
        Pane::Shortcuts => {
            let mut rows = vec![Row {
                id: Id::Note,
                label: "Your shortcuts".to_owned(),
                detail: "Add them under [keybindings] as launch:firefox.desktop for an \
                         application, or spawn: for a command."
                    .to_owned(),
                control: Control::None,
            }];
            let custom: Vec<&model::Shortcut> = settings
                .shortcuts
                .iter()
                .filter(|shortcut| shortcut.is_custom())
                .collect();
            if custom.is_empty() {
                rows.push(Row {
                    id: Id::Note,
                    label: "Nothing added yet".to_owned(),
                    detail: String::new(),
                    control: Control::None,
                });
            }
            for shortcut in custom {
                rows.push(Row {
                    id: Id::Shortcut(shortcut.keys.clone()),
                    label: shortcut.keys.clone(),
                    detail: shortcut.describe(|id| catalogue.app_name(id)),
                    control: Control::Button {
                        label: "Remove".to_owned(),
                        danger: true,
                    },
                });
            }
            match catalogue.draft {
                None => rows.push(Row {
                    id: Id::ShortcutNew,
                    label: "Add a shortcut".to_owned(),
                    detail: "Press the keys you want, then say what they should start."
                        .to_owned(),
                    control: Control::Button {
                        label: "Add".to_owned(),
                        danger: false,
                    },
                }),
                Some(draft) => {
                    let typing_command = draft.is_command(catalogue.apps.len());
                    rows.push(Row {
                        id: Id::ShortcutKeys,
                        label: "Keys".to_owned(),
                        detail: match (&draft.keys, draft.focus) {
                            (_, crate::shortcuts::Focus::Keys) => {
                                "Listening — press the combination now.".to_owned()
                            }
                            (Some(_), _) => "Click to press a different combination.".to_owned(),
                            (None, _) => "Click, then press the combination.".to_owned(),
                        },
                        control: Control::Button {
                            label: draft
                                .keys
                                .clone()
                                .unwrap_or_else(|| "Press keys".to_owned()),
                            danger: false,
                        },
                    });
                    // The applications, and one more position past the
                    // end of them for a command typed by hand.
                    let positions = catalogue.apps.len() + 1;
                    let name = if typing_command {
                        "A command".to_owned()
                    } else {
                        catalogue
                            .apps
                            .get(draft.target)
                            .map(|(_, name)| name.clone())
                            .unwrap_or_else(|| "A command".to_owned())
                    };
                    rows.push(Row {
                        id: Id::ShortcutTarget,
                        label: "Starts".to_owned(),
                        detail: String::new(),
                        control: Control::Stepper {
                            value: name,
                            index: draft.target.min(positions - 1),
                            count: positions,
                        },
                    });
                    if typing_command {
                        rows.push(Row {
                            id: Id::ShortcutCommand,
                            label: "Command".to_owned(),
                            detail: "Run by the shell, so pipes and quoting work.".to_owned(),
                            control: Control::Text {
                                value: draft.command.clone(),
                                placeholder: "grim -g \"$(slurp)\"".to_owned(),
                                focused: draft.focus == crate::shortcuts::Focus::Command,
                            },
                        });
                    }
                    if let Some(problem) = &draft.problem {
                        rows.push(Row {
                            id: Id::Note,
                            label: problem.clone(),
                            detail: String::new(),
                            control: Control::None,
                        });
                    }
                    rows.push(Row {
                        id: Id::ShortcutSave,
                        label: "Add it".to_owned(),
                        detail: String::new(),
                        control: Control::Button {
                            label: "Add".to_owned(),
                            danger: false,
                        },
                    });
                    rows.push(Row {
                        id: Id::ShortcutCancel,
                        label: "Forget it".to_owned(),
                        detail: String::new(),
                        control: Control::Button {
                            label: "Cancel".to_owned(),
                            danger: false,
                        },
                    });
                }
            }

            rows.push(Row {
                id: Id::Note,
                label: "Built in".to_owned(),
                detail: "These are what the desktop is, and are not removed from here."
                    .to_owned(),
                control: Control::None,
            });
            for shortcut in settings.shortcuts.iter().filter(|s| !s.is_custom()) {
                rows.push(Row {
                    id: Id::ShortcutBuiltin,
                    label: shortcut.keys.clone(),
                    detail: shortcut.describe(|id| catalogue.app_name(id)),
                    control: Control::None,
                });
            }
            rows
        }
        Pane::Mouse => vec![
            Row::toggle(
                Id::MouseNaturalScroll,
                "Natural scrolling (mouse)",
                "Off: turning the wheel away from you moves the page up, \
                 as a wheel always has.",
                settings.mouse_natural_scroll,
            ),
            Row::slider(
                Id::MouseSpeed,
                "Pointer speed",
                "Zero is the speed the mouse itself reports.",
                settings.mouse_speed,
                model::POINTER_SPEED,
                "",
            ),
            Row::toggle(
                Id::LeftHanded,
                "Swap the buttons",
                "The right button becomes the main one.",
                settings.left_handed,
            ),
            Row::toggle(
                Id::MiddleEmulation,
                "Both buttons are the middle one",
                "For a mouse with no middle button: press left and right together.",
                settings.middle_emulation,
            ),
            Row::toggle(
                Id::NaturalScroll,
                "Natural scrolling (touchpad)",
                "On: the content follows your fingers. A touchpad has its own \
                 setting because one switch gets the other device wrong.",
                settings.natural_scroll,
            ),
            Row::slider(
                Id::TouchpadSpeed,
                "Touchpad speed",
                "",
                settings.touchpad_speed,
                model::POINTER_SPEED,
                "",
            ),
            Row::toggle(
                Id::TapToClick,
                "Tap to click",
                "Tap the touchpad instead of pressing it, and tap-and-drag to drag.",
                settings.tap_to_click,
            ),
            Row::toggle(
                Id::DisableWhileTyping,
                "Ignore the touchpad while typing",
                "Stops the heel of a hand moving the pointer mid-sentence.",
                settings.disable_while_typing,
            ),
        ],
        Pane::Keyboard => vec![
            Row::text_focused(
                Id::KeyboardLayout,
                catalogue.text_focus.as_ref() == Some(&Id::KeyboardLayout),
                "Layout",
                "An X keyboard layout name, such as us, de or gb. \
                 Empty uses whatever the system is set to.",
                &settings.keyboard_layout,
                "system default",
            ),
            Row::text_focused(
                Id::KeyboardVariant,
                catalogue.text_focus.as_ref() == Some(&Id::KeyboardVariant),
                "Variant",
                "Such as nodeadkeys or colemak. Empty for the plain layout.",
                &settings.keyboard_variant,
                "none",
            ),
            Row::slider(
                Id::RepeatDelay,
                "Delay until a key repeats",
                "How long a key is held before it starts repeating.",
                settings.repeat_delay_ms,
                model::REPEAT_DELAY,
                "ms",
            ),
            Row::slider(
                Id::RepeatRate,
                "Repeat rate",
                "How many times a second a held key repeats.",
                settings.repeat_rate,
                model::REPEAT_RATE,
                "/s",
            ),
            Row::note(
                "Shortcuts",
                "Keyboard shortcuts have a page of their own.",
            ),
        ],
        Pane::Time => vec![
            Row::toggle(
                Id::TwentyFourHour,
                "24-hour clock",
                "Off shows 1:05 pm rather than 13:05.",
                settings.twenty_four_hour,
            ),
            Row::toggle(
                Id::ShowSeconds,
                "Show seconds",
                "Off by default: it redraws the bar sixty times a minute \
                 instead of six.",
                settings.show_seconds,
            ),
            Row::toggle(
                Id::ShowDate,
                "Show the date",
                "Beside the time in the menu bar.",
                settings.show_date,
            ),
            Row::toggle(
                Id::ShowWeekday,
                "Show the day of the week",
                "Sat 9 Mar rather than 9 Mar.",
                settings.show_weekday,
            ),
            Row::note(
                "Time zone",
                "BitUI follows the system time zone. Change it with timedatectl.",
            ),
        ],
        Pane::Displays => displays_rows(settings, screens),
        Pane::Network => vec![
            Row::choice(
                Id::NetworkBackend,
                "Wi-Fi",
                "Automatic uses iwd when it is running, and hides the menu when it is not.",
                &Backend::ALL,
                settings.network_backend,
                Backend::label,
            ),
            Row::note(
                "Networks",
                "Choosing a network is done from the Wi-Fi menu in the menu bar.",
            ),
            Row::choice(
                Id::BluetoothBackend,
                "Bluetooth",
                "Automatic uses BlueZ when it is running, and hides the menu when it is not.",
                &BtBackend::ALL,
                settings.bluetooth_backend,
                BtBackend::label,
            ),
            Row::note(
                "Devices",
                "Connecting a device you have already paired is done from the \
                 Bluetooth menu in the menu bar. Pairing a new one needs a PIN \
                 that both ends confirm, which a menu cannot ask for — that is \
                 not built yet.",
            ),
        ],
        Pane::About => vec![
            Row::note("BitUI", concat!("Version ", env!("CARGO_PKG_VERSION"))),
            Row::note(
                "Licence",
                "GPL-3.0-or-later. Original throughout: no Apple code, assets or trademarks.",
            ),
            Row::note(
                "Settings file",
                "Your own comments and any keys this version does not know are kept when Settings writes it.",
            ),
        ],
    }
}

fn displays_rows(settings: &Settings, screens: &[String]) -> Vec<Row> {
    // What the compositor is driving, or failing that whatever the file
    // already names — editing a screen that is unplugged is legitimate.
    let mut names: Vec<String> = screens.to_vec();
    for screen in &settings.screens {
        if !names.contains(&screen.name) {
            names.push(screen.name.clone());
        }
    }
    names.sort();

    if names.is_empty() {
        return vec![Row::note(
            "No screens",
            "Settings could not reach the compositor, and the settings file names no screens.",
        )];
    }

    let mut rows = Vec::new();
    for name in &names {
        let screen = settings.screen(name);
        rows.push(Row {
            id: Id::ScreenScale(name.clone()),
            label: name.clone(),
            detail: String::new(),
            control: Control::Choice {
                options: model::SCALES.iter().map(|s| scale_label(*s)).collect(),
                selected: model::SCALES
                    .iter()
                    .position(|s| (s - screen.scale.unwrap_or(1.0)).abs() < 0.01)
                    .unwrap_or(0),
            },
        });
        rows.push(Row::toggle(
            Id::ScreenPrimary(name.clone()),
            "    Main screen",
            "",
            screen.primary,
        ));
        rows.push(Row::toggle(
            Id::ScreenEnabled(name.clone()),
            "    Use this screen",
            "",
            !screen.disabled,
        ));
    }
    rows
}

/// "100%", "125%" — a scale as a person reads it.
pub fn scale_label(scale: f64) -> String {
    format!("{}%", (scale * 100.0).round() as i32)
}

/// Where everything ended up.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub size: Size,
    /// The sidebar entries, in [`Pane::ALL`] order.
    pub sidebar: Vec<Rectangle>,
    /// One entry per row: the whole row, and its control.
    pub rows: Vec<RowLayout>,
    /// The page heading.
    pub heading: Rectangle,
    /// How far the content is scrolled, in pixels.
    pub scroll: i32,
    /// How tall the content is in total, to know whether it scrolls at all.
    pub content_height: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowLayout {
    pub row: Rectangle,
    /// The control's own box on the right.
    pub control: Rectangle,
    /// For a [`Control::Choice`], one box per option.
    pub segments: Vec<Rectangle>,
}

/// Row metrics. Everything else is derived from these.
/// The band at the top of a described row that holds the label and
/// the control. The description goes below it, across the full width.
pub const LABEL_BAND: i32 = 42;

pub const ROW_HEIGHT: i32 = 52;
pub const ROW_HEIGHT_DETAILED: i32 = 66;
pub const PAD: i32 = 20;
pub const HEADING: i32 = 44;
pub const TOGGLE_W: i32 = 42;
pub const TOGGLE_H: i32 = 24;
pub const SLIDER_WIDTH: i32 = 180;
pub const SEGMENT_HEIGHT: i32 = 26;
/// The picture preview. Tall enough to be a picture rather than a
/// swatch, and 16:9 at the width the content area usually has.
pub const PREVIEW_HEIGHT: i32 = 200;
/// Each arrow of a stepper.
/// How large a sample icon is drawn on the Themes page.
pub const SAMPLE_SIDE: i32 = 44;
/// The gap between them.
pub const SAMPLE_GAP: i32 = 12;

/// A thumbnail in the gallery, and the gap between them.
pub const TILE_W: i32 = 104;
pub const TILE_H: i32 = 68;
pub const TILE_GAP: i32 = 8;
/// Room under a tile for its name.
pub const TILE_LABEL: i32 = 15;

pub const STEP_WIDTH: i32 = 30;
/// The readout between them.
pub const STEP_LABEL_WIDTH: i32 = 150;
pub const REMOVE_WIDTH: i32 = 76;
pub const TEXT_WIDTH: i32 = 260;

/// How many thumbnails fit across a row this wide.
///
/// At least one, however narrow the window: a gallery of zero
/// columns would divide by zero working out which cell a click
/// landed in.
pub fn tiles_across(width: i32) -> usize {
    (((width + TILE_GAP) / (TILE_W + TILE_GAP)).max(1)) as usize
}

/// How many lines of thumbnails `count` pictures need.
pub fn tile_rows(count: usize, width: i32) -> usize {
    let across = tiles_across(width);
    // One more than there are pictures: the gradient has a cell.
    (count + 1).div_ceil(across).max(1)
}

fn row_height(row: &Row, inner_width: i32) -> i32 {
    if matches!(row.control, Control::Preview) {
        return PREVIEW_HEIGHT;
    }
    if let Control::Gallery { rows, .. } = row.control {
        return 12 + rows as i32 * (TILE_H + TILE_LABEL + TILE_GAP);
    }
    if matches!(row.control, Control::Sample) {
        return SAMPLE_SIDE + 22;
    }
    let detailed = !row.detail.is_empty();
    if stacks(&row.control, inner_width) {
        // Text, then the control under it, then the same breathing
        // space at the foot that every other row has.
        let height = match row.control {
            Control::Toggle { .. } => TOGGLE_H,
            Control::Slider { .. } => 20,
            _ => SEGMENT_HEIGHT,
        };
        return text_block(detailed) + height + 14;
    }
    if detailed {
        ROW_HEIGHT_DETAILED
    } else {
        ROW_HEIGHT
    }
}

/// Lay the window out.
///
/// `scroll` is clamped here rather than by the caller, so that shrinking the
/// window or switching to a shorter page can never leave the content scrolled
/// past its own end.
pub fn layout(within: Size, rows: &[Row], scroll: i32) -> Layout {
    let window = size(within.w.max(MIN_WIDTH), within.h.max(MIN_HEIGHT));

    let sidebar = Pane::ALL
        .iter()
        .enumerate()
        .map(|(index, _)| rect(8, HEADING + 4 + index as i32 * 34, SIDEBAR - 16, 30))
        .collect();

    let content_x = SIDEBAR;
    let content_w = window.w - SIDEBAR;
    let inner_width = (content_w - PAD * 2).max(1);
    let content_height: i32 = rows
        .iter()
        .map(|row| row_height(row, inner_width))
        .sum::<i32>()
        + PAD * 2;
    // The height actually on screen, not the floored one. Rows are
    // laid out against `window`, which never goes below MIN_HEIGHT so
    // the page keeps its shape, but how much of them a person can see
    // is a fact about the real surface. Measuring the viewport
    // against the floor instead told a short window it could already
    // see 470 pixels, so the content below that could not be scrolled
    // to at all.
    let viewport = (within.h - HEADING).max(1);
    let scroll = scroll.clamp(0, (content_height - viewport).max(0));

    let mut laid = Vec::with_capacity(rows.len());
    let mut y = HEADING + PAD - scroll;
    for row in rows {
        let height = row_height(row, inner_width);
        let bounds = rect(content_x + PAD, y, inner_width, height);
        let (control, segments) = control_layout(
            &row.control,
            bounds,
            !row.detail.is_empty(),
            stacks(&row.control, inner_width),
        );
        laid.push(RowLayout {
            row: bounds,
            control,
            segments,
        });
        y += height;
    }

    Layout {
        size: window,
        sidebar,
        rows: laid,
        heading: rect(SIDEBAR + PAD, 0, (content_w - PAD * 2).max(1), HEADING),
        scroll,
        content_height,
    }
}

/// The least room a label needs beside its control before the row
/// has to give up and stack them.
pub const MIN_LABEL_ROOM: i32 = 140;

/// The gap kept between a label and the control to its right.
pub const LABEL_GAP: i32 = 24;

/// How wide a control is. Font-independent, like [`segment_width`]:
/// the layout holds no font, and every control's width is either a
/// constant or built from that estimate.
fn control_width(control: &Control) -> i32 {
    match control {
        Control::Toggle { .. } => TOGGLE_W,
        Control::Choice { options, .. } => {
            segment_width(options) * options.len().max(1) as i32
        }
        Control::Slider { .. } => SLIDER_WIDTH,
        Control::Stepper { .. } => STEP_WIDTH * 2 + STEP_LABEL_WIDTH,
        Control::Text { .. } => TEXT_WIDTH,
        Control::Button { .. } => REMOVE_WIDTH,
        Control::Preview | Control::Gallery { .. } | Control::Sample | Control::None => 0,
    }
}

/// Whether a row has to put its control on a line of its own.
///
/// A control is right-aligned beside its label, which works until the
/// control is wide enough to leave the label no room. Three segments
/// reading "All Displays", "Primary Only" and "Active Display" take
/// almost the whole width of the page, and the label was drawn
/// underneath them: "Show the Dock" with "All Displays" written
/// across it. Below a floor the two stop sharing a line.
fn stacks(control: &Control, inner_width: i32) -> bool {
    if matches!(
        control,
        Control::Preview | Control::Gallery { .. } | Control::Sample | Control::None
    ) {
        return false;
    }
    control_width(control) + LABEL_GAP + MIN_LABEL_ROOM > inner_width
}

/// How tall the text at the top of a row is: label, and description
/// if it has one.
fn text_block(detailed: bool) -> i32 {
    if detailed {
        64
    } else {
        34
    }
}

/// A control on its own line, under the text, right-aligned.
///
/// Built from the same widths as the side-by-side placement, so the
/// two cannot come to disagree about how wide a control is.
fn stacked_control(
    control: &Control,
    row: Rectangle,
    top: i32,
) -> (Rectangle, Vec<Rectangle>) {
    let right = row.loc.x + row.size.w;
    let width = control_width(control);
    let height = match control {
        Control::Toggle { .. } => TOGGLE_H,
        Control::Slider { .. } => 20,
        _ => SEGMENT_HEIGHT,
    };
    let box_rect = rect(right - width, top, width, height);
    let segments = match control {
        Control::Choice { options, .. } => {
            let count = options.len().max(1) as i32;
            let each = segment_width(options);
            (0..count)
                .map(|index| rect(box_rect.loc.x + index * each, top, each, height))
                .collect()
        }
        Control::Stepper { .. } => vec![
            rect(box_rect.loc.x, top, STEP_WIDTH, height),
            rect(
                box_rect.loc.x + STEP_WIDTH + STEP_LABEL_WIDTH,
                top,
                STEP_WIDTH,
                height,
            ),
        ],
        Control::Text { .. } | Control::Button { .. } => vec![box_rect],
        _ => Vec::new(),
    };
    (box_rect, segments)
}

/// Where a row's control sits inside it, right-aligned and vertically
/// centred.
fn control_layout(
    control: &Control,
    row: Rectangle,
    detailed: bool,
    stacked: bool,
) -> (Rectangle, Vec<Rectangle>) {
    let right = row.loc.x + row.size.w;
    // Stacked: the control sits below the text, still right-aligned,
    // and the text above it has the whole width.
    if stacked {
        let top = row.loc.y + text_block(detailed);
        let (rect_of, segments) = stacked_control(control, row, top);
        return (rect_of, segments);
    }
    // A row with a description puts its control on the label's line
    // rather than in the middle of the row, because the description
    // runs the full width underneath it. Centring the control in the
    // whole row would put it straight through that text — and
    // keeping the text clear of a centred control was what squeezed
    // every description into a narrow column and ellipsised it.
    let middle = if detailed {
        row.loc.y + LABEL_BAND / 2
    } else {
        row.loc.y + row.size.h / 2
    };
    match control {
        Control::Toggle { .. } => (
            rect(right - TOGGLE_W, middle - TOGGLE_H / 2, TOGGLE_W, TOGGLE_H),
            Vec::new(),
        ),
        Control::Choice { options, .. } => {
            // Every segment the same width, so the control does not jump
            // around as the chosen one changes.
            let count = options.len().max(1) as i32;
            let each = segment_width(options);
            let width = each * count;
            let box_rect = rect(
                right - width,
                middle - SEGMENT_HEIGHT / 2,
                width,
                SEGMENT_HEIGHT,
            );
            let segments = (0..count)
                .map(|index| {
                    rect(
                        box_rect.loc.x + index * each,
                        box_rect.loc.y,
                        each,
                        SEGMENT_HEIGHT,
                    )
                })
                .collect();
            (box_rect, segments)
        }
        Control::Slider { .. } => (
            rect(right - SLIDER_WIDTH, middle - 10, SLIDER_WIDTH, 20),
            Vec::new(),
        ),
        Control::Stepper { .. } => {
            // [<] [ name ] [>]. The two arrows are the segments, so a
            // click lands on `Hit::Segment(id, 0 | 1)` and the painter
            // and the hit test agree without a third kind of hit.
            let width = STEP_WIDTH * 2 + STEP_LABEL_WIDTH;
            let box_rect = rect(
                right - width,
                middle - SEGMENT_HEIGHT / 2,
                width,
                SEGMENT_HEIGHT,
            );
            let segments = vec![
                rect(box_rect.loc.x, box_rect.loc.y, STEP_WIDTH, SEGMENT_HEIGHT),
                rect(
                    box_rect.loc.x + STEP_WIDTH + STEP_LABEL_WIDTH,
                    box_rect.loc.y,
                    STEP_WIDTH,
                    SEGMENT_HEIGHT,
                ),
            ];
            (box_rect, segments)
        }
        Control::Text { .. } => {
            let box_rect = rect(
                right - TEXT_WIDTH,
                middle - SEGMENT_HEIGHT / 2,
                TEXT_WIDTH,
                SEGMENT_HEIGHT,
            );
            (box_rect, vec![box_rect])
        }
        Control::Preview => {
            // The whole row, inset: this one is the picture, not a
            // control beside a label.
            (
                rect(
                    row.loc.x,
                    row.loc.y + 6,
                    row.size.w,
                    (row.size.h - 12).max(1),
                ),
                Vec::new(),
            )
        }
        Control::Sample => {
            // A strip across the row, under the label.
            (
                rect(row.loc.x, row.loc.y + 8, row.size.w, SAMPLE_SIDE),
                Vec::new(),
            )
        }
        Control::Gallery { count, rows, .. } => {
            let box_rect = rect(row.loc.x, row.loc.y + 6, row.size.w, (row.size.h - 12).max(1));
            let across = tiles_across(row.size.w);
            // One rect per cell, in reading order. The first is the
            // gradient, so there is one more than there are
            // pictures.
            let cells = (count + 1).min(across * rows);
            let mut parts = Vec::with_capacity(cells);
            for cell in 0..cells {
                let column = (cell % across) as i32;
                let line = (cell / across) as i32;
                parts.push(rect(
                    box_rect.loc.x + column * (TILE_W + TILE_GAP),
                    box_rect.loc.y + line * (TILE_H + TILE_LABEL + TILE_GAP),
                    TILE_W,
                    TILE_H + TILE_LABEL,
                ));
            }
            (box_rect, parts)
        }
        Control::Button { .. } => {
            let box_rect = rect(
                right - REMOVE_WIDTH,
                middle - SEGMENT_HEIGHT / 2,
                REMOVE_WIDTH,
                SEGMENT_HEIGHT,
            );
            (box_rect, vec![box_rect])
        }
        Control::None => (rect(right, middle, 0, 0), Vec::new()),
    }
}

/// How wide one segment of a choice is.
///
/// Wide enough for the longest label at the size the painter uses, which is
/// estimated rather than measured: this module holds no font. The painter
/// shortens anything that still does not fit, so an estimate that is a
/// little mean costs an ellipsis, not a broken layout.
fn segment_width(options: &[String]) -> i32 {
    let longest = options.iter().map(|o| o.chars().count()).max().unwrap_or(1);
    (longest as i32 * 8 + 22).clamp(52, 150)
}

/// What a point on the window hits.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// One of the sidebar entries.
    Pane(Pane),
    /// A switch, which a click flips.
    Toggle(Id),
    /// One option of a choice.
    Segment(Id, usize),
    /// A slider, at this fraction along it. Dragging reports this too.
    Slider(Id, f32),
}

/// What is under `point`, if anything.
pub fn hit(layout: &Layout, rows: &[Row], point: Point) -> Option<Hit> {
    if point.x < SIDEBAR {
        return layout
            .sidebar
            .iter()
            .position(|rect| contains(*rect, point))
            .map(|index| Hit::Pane(Pane::ALL[index]));
    }
    // Never above the heading: the content scrolls under it.
    if point.y < HEADING {
        return None;
    }

    for (row, laid) in rows.iter().zip(&layout.rows) {
        match &row.control {
            Control::Toggle { .. } => {
                // The whole row is the target, not just the switch: a row
                // with one switch on it reads as one thing to press, and a
                // 42-pixel target beside a 600-pixel row is a needless
                // miss.
                if contains(laid.row, point) {
                    return Some(Hit::Toggle(row.id.clone()));
                }
            }
            Control::Stepper { .. } | Control::Button { .. } | Control::Text { .. } => {
                if let Some(index) = laid.segments.iter().position(|rect| contains(*rect, point)) {
                    return Some(Hit::Segment(row.id.clone(), index));
                }
            }
            Control::Preview | Control::Sample => {}
            // A tile is a choice: cell zero is the gradient and the
            // rest are the pictures, in the order the catalogue
            // holds them.
            Control::Gallery { .. } => {
                if let Some(index) = laid.segments.iter().position(|rect| contains(*rect, point)) {
                    return Some(Hit::Segment(row.id.clone(), index));
                }
            }
            Control::Choice { .. } => {
                if let Some(index) = laid.segments.iter().position(|rect| contains(*rect, point)) {
                    return Some(Hit::Segment(row.id.clone(), index));
                }
            }
            Control::Slider { .. } => {
                // Taller than it is drawn, so the slider can be grabbed
                // without aiming at a four-pixel groove.
                let grab = rect(
                    laid.control.loc.x,
                    laid.row.loc.y,
                    laid.control.size.w,
                    laid.row.size.h,
                );
                if contains(grab, point) {
                    return Some(Hit::Slider(row.id.clone(), fraction_at(laid.control, point.x)));
                }
            }
            Control::None => {}
        }
    }
    None
}

/// Where along a slider an x coordinate falls, 0 to 1.
pub fn fraction_at(control: Rectangle, x: i32) -> f32 {
    let width = (control.size.w - 1).max(1) as f32;
    ((x - control.loc.x) as f32 / width).clamp(0.0, 1.0)
}

/// The value a fraction along a slider stands for.
pub fn value_at(min: i32, max: i32, fraction: f32) -> i32 {
    let span = (max - min) as f32;
    min + (fraction.clamp(0.0, 1.0) * span).round() as i32
}

fn contains(rect: Rectangle, point: Point) -> bool {
    point.x >= rect.loc.x
        && point.y >= rect.loc.y
        && point.x < rect.loc.x + rect.size.w
        && point.y < rect.loc.y + rect.size.h
}

/// Apply what a click or drag means to the settings.
///
/// Returns `true` when something actually changed, which is what tells the
/// caller to repaint and to write the file.
pub fn apply(settings: &mut Settings, hit: &Hit, catalogue: &Catalogue<'_>) -> bool {
    let before = settings.clone();
    match hit {
        Hit::Pane(_) => return false,
        Hit::Toggle(id) => match id {
            Id::Panels => settings.panels = !settings.panels,
            Id::PanelGlass => settings.panel_glass = !settings.panel_glass,
            Id::DockAutohide => settings.dock_autohide = !settings.dock_autohide,
            Id::LiquidGlass => settings.liquid_glass = !settings.liquid_glass,
            Id::ControlsNotch => settings.controls_notch = !settings.controls_notch,
            Id::InvertCursor => settings.invert_cursor = !settings.invert_cursor,
            Id::Wobbly => settings.wobbly = !settings.wobbly,
            Id::ThemeManaging => settings.theme_managing = !settings.theme_managing,
            Id::ThemeBrowse => settings.browse_online = !settings.browse_online,
            Id::WallpaperWarnLarge => {
                settings.wallpaper_warn_large = !settings.wallpaper_warn_large
            }
            Id::WallpaperRotate => settings.wallpaper_rotate = !settings.wallpaper_rotate,
            Id::WallpaperShuffle => settings.wallpaper_shuffle = !settings.wallpaper_shuffle,
            Id::MouseNaturalScroll => {
                settings.mouse_natural_scroll = !settings.mouse_natural_scroll
            }
            Id::NaturalScroll => settings.natural_scroll = !settings.natural_scroll,
            Id::LeftHanded => settings.left_handed = !settings.left_handed,
            Id::MiddleEmulation => settings.middle_emulation = !settings.middle_emulation,
            Id::TapToClick => settings.tap_to_click = !settings.tap_to_click,
            Id::DisableWhileTyping => {
                settings.disable_while_typing = !settings.disable_while_typing
            }
            Id::TwentyFourHour => settings.twenty_four_hour = !settings.twenty_four_hour,
            Id::ShowSeconds => settings.show_seconds = !settings.show_seconds,
            Id::ShowDate => settings.show_date = !settings.show_date,
            Id::ShowWeekday => settings.show_weekday = !settings.show_weekday,
            Id::ScreenPrimary(name) => {
                // Exactly one screen is the main one, so this chooses
                // rather than toggles: turning the current one off would
                // leave the menu bar with nowhere to be.
                if settings.screen(name).primary {
                    return false;
                }
                settings.set_primary(name);
            }
            Id::ScreenEnabled(name) => {
                let mut screen = settings.screen(name);
                screen.disabled = !screen.disabled;
                settings.set_screen(screen);
            }
            _ => return false,
        },
        Hit::Segment(id, index) => {
            // An index that names no option is not an error worth a panic:
            // it means the layout and the row list disagreed, and the right
            // answer is to change nothing.
            match id {
                Id::Theme => match Theme::ALL.get(*index) {
                    Some(value) => settings.theme = *value,
                    None => return false,
                },
                Id::ControlsReveal => match Reveal::ALL.get(*index) {
                    Some(value) => settings.controls_reveal = *value,
                    None => return false,
                },
                Id::MenuBar => match Placement::ALL.get(*index) {
                    Some(value) => settings.menu_bar = *value,
                    None => return false,
                },
                Id::DockPlacement => match Placement::ALL.get(*index) {
                    Some(value) => settings.dock = *value,
                    None => return false,
                },
                Id::BluetoothBackend => match BtBackend::ALL.get(*index) {
                    Some(value) => settings.bluetooth_backend = *value,
                    None => return false,
                },
                Id::NetworkBackend => match Backend::ALL.get(*index) {
                    Some(value) => settings.network_backend = *value,
                    None => return false,
                },
                Id::WallpaperFit => {
                    // Index 0 is the previous arrow and 1 the next, as
                    // for every stepper. Walking wraps at both ends so
                    // the list can be reached from either direction.
                    let count = model::WALLPAPER_FITS.len() as i32;
                    let now = model::wallpaper_fit_index(&settings.wallpaper_fit) as i32;
                    let step = if *index == 0 { -1 } else { 1 };
                    let next = (now + step).rem_euclid(count) as usize;
                    settings.wallpaper_fit = model::WALLPAPER_FITS[next].0.to_owned();
                }
                Id::Wallpaper => {
                    // Index 0 is the previous arrow and 1 the next one
                    // for the stepper; the Remove row is a single
                    // segment, which also arrives here as index 0. They
                    // are told apart by the row's control, not by the
                    // index, so the Remove row carries its own id.
                    let count = catalogue.pictures.len();
                    if count == 0 {
                        return false;
                    }
                    // Position 0 is the gradient and 1..=count the
                    // pictures, so there are count+1 positions and the
                    // walk wraps round both ends.
                    let positions = count as i32 + 1;
                    let now = catalogue
                        .picture_index(settings.wallpaper.as_deref())
                        .map_or(0, |index| index as i32 + 1);
                    let step = if *index == 0 { -1 } else { 1 };
                    let next = (now + step).rem_euclid(positions);
                    settings.wallpaper = if next == 0 {
                        None
                    } else {
                        catalogue.pictures.get((next - 1) as usize).cloned()
                    };
                }
                Id::Shortcut(keys) => {
                    let before = settings.shortcuts.len();
                    settings
                        .shortcuts
                        .retain(|shortcut| &shortcut.keys != keys || !shortcut.is_custom());
                    if settings.shortcuts.len() == before {
                        return false;
                    }
                }
                Id::ScreenScale(name) => match model::SCALES.get(*index) {
                    Some(scale) => {
                        let mut screen = settings.screen(name);
                        // 100% is the default, and a default is better left
                        // out of the file than written into it.
                        screen.scale = (*scale != 1.0).then_some(*scale);
                        settings.set_screen(screen);
                    }
                    None => return false,
                },
                _ => return false,
            }
        }
        Hit::Slider(id, fraction) => {
            let (bounds, field): (_, fn(&mut Settings, i32)) = match id {
                Id::BarHeight => (model::BAR_HEIGHT, |s, v| s.bar_height = v),
                Id::DockRevealDelay => (model::DOCK_DELAY, |s, v| s.dock_reveal_delay = v),
                Id::DockHideDelay => (model::DOCK_DELAY, |s, v| s.dock_hide_delay = v),
                Id::CornerRadius => (model::CORNER_RADIUS, |s, v| s.window_corner_radius = v),
                Id::CursorHeight => (model::CURSOR_HEIGHT, |s, v| s.cursor_height = v),
                Id::WobblyStrength => (model::WOBBLY_STRENGTH, |s, v| s.wobbly_strength = v),
                Id::MouseSpeed => (model::POINTER_SPEED, |s, v| s.mouse_speed = v),
                Id::TouchpadSpeed => (model::POINTER_SPEED, |s, v| s.touchpad_speed = v),
                Id::RepeatDelay => (model::REPEAT_DELAY, |s, v| s.repeat_delay_ms = v),
                Id::RepeatRate => (model::REPEAT_RATE, |s, v| s.repeat_rate = v),
                Id::ThemeCursorSize => (model::CURSOR_SIZE, |s, v| s.cursor_size = v),
                Id::ThemeFontSize => (model::FONT_SIZE, |s, v| s.font_size = v),
                Id::WallpaperInterval => {
                    (model::WALLPAPER_INTERVAL, |s, v| s.wallpaper_interval = v)
                }
                _ => return false,
            };
            field(settings, value_at(bounds.0, bounds.1, *fraction));
        }
    }
    *settings != before
}

#[cfg(test)]
mod tests {
    /// No themes installed, for the tests that do not care.
    static EMPTY_THEMES: std::sync::LazyLock<ThemeState> =
        std::sync::LazyLock::new(ThemeState::default);

    fn with_pictures(pictures: &[std::path::PathBuf]) -> Catalogue<'_> {
        Catalogue {
            screens: &[],
            pictures,
            apps: &[],
            draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        }
    }

    fn three_pictures() -> Vec<std::path::PathBuf> {
        ["/p/one.png", "/p/two.png", "/p/three.png"]
            .into_iter()
            .map(std::path::PathBuf::from)
            .collect()
    }

    #[test]
    fn stepping_forward_walks_the_pictures_and_comes_back_to_the_gradient() {
        let pictures = three_pictures();
        let catalogue = with_pictures(&pictures);
        let mut settings = Settings::default();
        assert_eq!(settings.wallpaper, None);

        let forward = Hit::Segment(Id::Wallpaper, 1);
        for expected in &pictures {
            assert!(apply(&mut settings, &forward, &catalogue));
            assert_eq!(settings.wallpaper.as_deref(), Some(expected.as_path()));
        }
        // Past the last one is the gradient again, not a stuck end.
        assert!(apply(&mut settings, &forward, &catalogue));
        assert_eq!(settings.wallpaper, None);
    }

    #[test]
    fn stepping_back_from_the_gradient_reaches_the_last_picture() {
        let pictures = three_pictures();
        let catalogue = with_pictures(&pictures);
        let mut settings = Settings::default();
        assert!(apply(&mut settings, &Hit::Segment(Id::Wallpaper, 0), &catalogue));
        assert_eq!(settings.wallpaper.as_deref(), Some(pictures[2].as_path()));
    }

    #[test]
    fn stepping_with_no_pictures_changes_nothing() {
        let mut settings = Settings::default();
        assert!(!apply(&mut settings, &Hit::Segment(Id::Wallpaper, 1), &empty()));
        assert_eq!(settings.wallpaper, None);
    }

    #[test]
    fn a_picture_set_by_hand_that_is_not_in_the_list_is_still_shown() {
        // Someone put a path in the file themselves. The page must say
        // what is actually set, not pretend there is no picture.
        let pictures = three_pictures();
        let settings = Settings {
            wallpaper: Some(std::path::PathBuf::from("/elsewhere/mine.jpg")),
            ..Settings::default()
        };
        let rows = rows(&settings, Pane::Wallpaper, &with_pictures(&pictures));
        let stepper = rows
            .iter()
            .find(|row| matches!(row.control, Control::Stepper { .. }))
            .expect("a picture row");
        let Control::Stepper { value, .. } = &stepper.control else {
            unreachable!()
        };
        assert_eq!(value, "mine");
    }

    #[test]
    fn removing_a_custom_shortcut_takes_it_out() {
        let mut settings = Settings {
            shortcuts: vec![
                model::Shortcut::parse("Super+f", "launch:firefox.desktop"),
                model::Shortcut::parse("Super+l", "lock"),
            ],
            ..Settings::default()
        };
        let hit = Hit::Segment(Id::Shortcut("Super+f".to_owned()), 0);
        assert!(apply(&mut settings, &hit, &empty()));
        assert_eq!(settings.shortcuts.len(), 1);
        assert_eq!(settings.shortcuts[0].keys, "Super+l");
    }

    #[test]
    fn a_built_in_shortcut_is_not_removed() {
        // The row has no Remove button, but the hit must refuse as well:
        // the two must not disagree about what is allowed.
        let mut settings = Settings {
            shortcuts: vec![model::Shortcut::parse("Super+l", "lock")],
            ..Settings::default()
        };
        let hit = Hit::Segment(Id::Shortcut("Super+l".to_owned()), 0);
        assert!(!apply(&mut settings, &hit, &empty()));
        assert_eq!(settings.shortcuts.len(), 1);
    }

    #[test]
    fn the_wobble_switch_and_slider_both_work() {
        let mut settings = Settings::default();
        let was = settings.wobbly;
        assert!(apply(&mut settings, &Hit::Toggle(Id::Wobbly), &empty()));
        assert_eq!(settings.wobbly, !was);
        assert!(apply(
            &mut settings,
            &Hit::Slider(Id::WobblyStrength, 1.0),
            &empty()
        ));
        assert_eq!(settings.wobbly_strength, model::WOBBLY_STRENGTH.1);
    }


    /// The Themes page with something on it.
    fn themed(state: &ThemeState) -> Catalogue<'_> {
        Catalogue {
            screens: &[],
            pictures: &[],
            apps: &[],
            draft: None,
            text_focus: None,
            themes: state,
            gallery_width: 460,
            folder_draft: "",
        }
    }

    fn ids(rows: &[Row]) -> Vec<Id> {
        rows.iter().map(|row| row.id.clone()).collect()
    }

    #[test]
    fn turning_theme_management_off_leaves_nothing_to_change() {
        let mut settings = Settings::default();
        // On by default, and the page is a page.
        assert!(settings.theme_managing);
        let state = ThemeState::default();
        let on = rows(&settings, Pane::Themes, &themed(&state));
        assert!(on.len() > 3, "{:?}", ids(&on));
        assert!(ids(&on).contains(&Id::ThemeInstall));

        settings.theme_managing = false;
        let off = rows(&settings, Pane::Themes, &themed(&state));
        // The switch to turn it back on, and a line saying why
        // there is nothing else. Nothing that could write a theme.
        assert!(ids(&off).contains(&Id::ThemeManaging));
        for id in [
            Id::ThemeChosen,
            Id::ThemeInstall,
            Id::ThemeInstallPath,
            Id::ThemeBrowse,
            Id::ThemeSearch,
            Id::ThemeDownload,
        ] {
            assert!(
                !ids(&off).contains(&id),
                "{id:?} is still offered with management turned off"
            );
        }
    }

    #[test]
    fn nothing_reaches_the_internet_until_it_is_asked_for() {
        let mut settings = Settings::default();
        // Off by default: Settings does not search the web because
        // somebody opened a page.
        assert!(!settings.browse_online);
        let state = ThemeState {
            results: vec![crate::store::Listing {
                id: "1".to_owned(),
                name: "Thing".to_owned(),
                author: "someone".to_owned(),
                downloads: 1,
                score: 1,
                files: Vec::new(),
            }],
            ..Default::default()
        };
        let closed = rows(&settings, Pane::Themes, &themed(&state));
        for id in [Id::ThemeSearch, Id::ThemeSearchText, Id::ThemeDownload, Id::ThemeResult] {
            assert!(!ids(&closed).contains(&id), "{id:?} is offered with browsing off");
        }
        // Installing from a file is still there: that needs no
        // network and no permission.
        assert!(ids(&closed).contains(&Id::ThemeInstall));

        settings.browse_online = true;
        let open = rows(&settings, Pane::Themes, &themed(&state));
        for id in [Id::ThemeSearch, Id::ThemeSearchText, Id::ThemeResult, Id::ThemeDownload] {
            assert!(ids(&open).contains(&id), "{id:?} is missing with browsing on");
        }
    }

    #[test]
    fn both_switches_on_the_themes_page_flip() {
        let mut settings = Settings::default();
        assert!(apply(&mut settings, &Hit::Toggle(Id::ThemeManaging), &empty()));
        assert!(!settings.theme_managing);
        assert!(apply(&mut settings, &Hit::Toggle(Id::ThemeBrowse), &empty()));
        assert!(settings.browse_online);
        // And the two sliders.
        assert!(apply(&mut settings, &Hit::Slider(Id::ThemeCursorSize, 1.0), &empty()));
        assert_eq!(settings.cursor_size, model::CURSOR_SIZE.1);
        assert!(apply(&mut settings, &Hit::Slider(Id::ThemeFontSize, 0.0), &empty()));
        assert_eq!(settings.font_size, model::FONT_SIZE.0);
    }

    #[test]
    fn a_theme_that_is_set_but_not_installed_is_said_so_rather_than_hidden() {
        let settings = Settings {
            icon_theme: "SomethingUninstalled".to_owned(),
            ..Settings::default()
        };
        let state = ThemeState {
            installed: [
                vec!["Adwaita".to_owned()],
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ],
            ..Default::default()
        };
        let rows = rows(&settings, Pane::Themes, &themed(&state));
        let row = rows
            .iter()
            .find(|row| row.id == Id::ThemeChosen)
            .expect("the chosen row");
        assert!(
            row.detail.contains("not installed"),
            "it should say so: {:?}",
            row.detail
        );
        // And it shows what is actually set, not the first of the
        // list as though that were in use.
        let Control::Stepper { value, .. } = &row.control else {
            panic!("expected a stepper");
        };
        assert_eq!(value, "SomethingUninstalled");
    }

    #[test]
    fn each_kind_shows_the_size_that_belongs_to_it() {
        let settings = Settings::default();
        for (kind, wanted, unwanted) in [
            (1_usize, Id::ThemeCursorSize, Id::ThemeFontSize),
            (3, Id::ThemeFontSize, Id::ThemeCursorSize),
        ] {
            let state = ThemeState {
                kind,
                ..Default::default()
            };
            let rows = ids(&rows(&settings, Pane::Themes, &themed(&state)));
            assert!(rows.contains(&wanted), "{kind}: {rows:?}");
            assert!(!rows.contains(&unwanted), "{kind}: {rows:?}");
        }
        // Icons and styles have neither.
        for kind in [0_usize, 2] {
            let state = ThemeState {
                kind,
                ..Default::default()
            };
            let rows = ids(&rows(&settings, Pane::Themes, &themed(&state)));
            assert!(!rows.contains(&Id::ThemeCursorSize));
            assert!(!rows.contains(&Id::ThemeFontSize));
        }
    }

    /// A catalogue with nothing in it, for the tests that do not care
    /// what is installed.
    fn empty() -> Catalogue<'static> {
        Catalogue {
            screens: &[],
            pictures: &[],
            apps: &[],
            draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        }
    }

    fn with_screens(screens: &[String]) -> Catalogue<'_> {
        Catalogue {
            screens,
            pictures: &[],
            apps: &[],
            draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        }
    }

    use super::*;
    use crate::model::Screen;

    fn window() -> Size {
        size(MIN_WIDTH, MIN_HEIGHT)
    }

    fn at(x: i32, y: i32) -> Point {
        point(x, y)
    }

    #[test]
    fn the_page_the_compositor_asks_for_is_the_page_that_opens() {
        assert_eq!(Pane::parse("network"), Pane::Network);
        assert_eq!(Pane::parse("Displays"), Pane::Displays);
        assert_eq!(Pane::parse("wi-fi"), Pane::Network);
        assert_eq!(Pane::parse("dock"), Pane::Desktop);
    }

    /// Settings opening on the wrong page beats Settings not opening.
    #[test]
    fn a_page_name_nobody_recognises_still_opens_settings() {
        assert_eq!(Pane::parse(""), Pane::Appearance);
        assert_eq!(Pane::parse("nonsense"), Pane::Appearance);
    }

    #[test]
    fn every_pane_has_rows_and_every_row_has_a_label() {
        let settings = Settings::default();
        for pane in Pane::ALL {
            let rows = rows(&settings, pane, &with_screens(&["eDP-1".to_owned()]));
            assert!(!rows.is_empty(), "{pane:?} is an empty page");
            for row in rows {
                // A preview is a picture of what is chosen, not a
                // setting with a name: there is nothing to call it.
                if matches!(row.control, Control::Preview) {
                    continue;
                }
                assert!(!row.label.trim().is_empty(), "{pane:?} has a nameless row");
            }
        }
    }

    /// Every switch and slider on every page must actually do something.
    ///
    /// A row is declared in one place and acted on in another, and
    /// nothing connects them but the `Id`: add a row and forget the arm
    /// in `apply` and you get a control that draws, highlights, moves
    /// under the pointer and changes nothing at all. That is worse than
    /// a missing setting, because it looks like a working one. It
    /// happened with the Dock's hiding, which is why this is here.
    #[test]
    fn every_switch_and_slider_changes_something() {
        let names = ["eDP-1".to_owned()];
        let screens = with_screens(&names);
        for pane in Pane::ALL {
            let rows = rows(&Settings::default(), pane, &screens);
            for row in rows {
                match row.control {
                    Control::Toggle { .. } => {
                        let mut settings = Settings::default();
                        let before = settings.clone();
                        apply(&mut settings, &Hit::Toggle(row.id.clone()), &screens);
                        assert_ne!(
                            settings, before,
                            "{pane:?}: the switch {:?} ({}) is wired to nothing",
                            row.id, row.label
                        );
                    }
                    Control::Slider { min, max, .. } if min != max => {
                        // Both ends, because a slider already sitting at
                        // one of them would not move towards it.
                        let mut settings = Settings::default();
                        let before = settings.clone();
                        apply(&mut settings, &Hit::Slider(row.id.clone(), 0.0), &screens);
                        apply(&mut settings, &Hit::Slider(row.id.clone(), 1.0), &screens);
                        assert_ne!(
                            settings, before,
                            "{pane:?}: the slider {:?} ({}) is wired to nothing",
                            row.id, row.label
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn clicking_a_sidebar_entry_opens_that_pane() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &empty());
        let layout = layout(window(), &rows, 0);
        for (index, rect) in layout.sidebar.iter().enumerate() {
            let middle = at(rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
            assert_eq!(
                hit(&layout, &rows, middle),
                Some(Hit::Pane(Pane::ALL[index]))
            );
        }
    }

    #[test]
    fn clicking_a_switch_flips_exactly_that_setting() {
        let mut settings = Settings::default();
        let rows = rows(&settings, Pane::Desktop, &empty());
        let layout = layout(window(), &rows, 0);
        let index = rows.iter().position(|r| r.id == Id::ControlsNotch);
        // ControlsNotch lives on Appearance, not Desktop.
        assert!(index.is_none());

        let index = rows.iter().position(|r| r.id == Id::LiquidGlass).unwrap();
        let rect = layout.rows[index].row;
        let point = at(rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
        let hit = hit(&layout, &rows, point).unwrap();
        assert_eq!(hit, Hit::Toggle(Id::LiquidGlass));

        assert!(!settings.liquid_glass);
        assert!(apply(&mut settings, &hit, &empty()));
        assert!(settings.liquid_glass);
        // ...and nothing else moved.
        let expected = Settings {
            liquid_glass: true,
            ..Settings::default()
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn choosing_a_segment_selects_that_option() {
        let mut settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &empty());
        let layout = layout(window(), &rows, 0);
        let index = rows.iter().position(|r| r.id == Id::Theme).unwrap();

        for (option, rect) in layout.rows[index].segments.iter().enumerate() {
            let point = at(rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
            let hit = hit(&layout, &rows, point).unwrap();
            assert_eq!(hit, Hit::Segment(Id::Theme, option));
            apply(&mut settings, &hit, &empty());
            assert_eq!(settings.theme, Theme::ALL[option]);
        }
    }

    /// Dragging to the far right must give the maximum and not one short of
    /// it, and dragging past either end must not leave the range.
    #[test]
    fn a_slider_reaches_both_of_its_ends_and_neither_past() {
        let mut settings = Settings::default();
        let rows = rows(&settings, Pane::Desktop, &empty());
        let layout = layout(window(), &rows, 0);
        let index = rows.iter().position(|r| r.id == Id::BarHeight).unwrap();
        let control = layout.rows[index].control;

        for (x, expected) in [
            (control.loc.x - 400, model::BAR_HEIGHT.0),
            (control.loc.x, model::BAR_HEIGHT.0),
            (control.loc.x + control.size.w - 1, model::BAR_HEIGHT.1),
            (control.loc.x + control.size.w + 400, model::BAR_HEIGHT.1),
        ] {
            let fraction = fraction_at(control, x);
            apply(&mut settings, &Hit::Slider(Id::BarHeight, fraction), &empty());
            assert_eq!(settings.bar_height, expected, "at x={x}");
        }
    }

    #[test]
    fn a_slider_is_monotonic_across_its_whole_width() {
        let control = rect(100, 0, SLIDER_WIDTH, 20);
        let mut last = i32::MIN;
        for x in control.loc.x..control.loc.x + control.size.w {
            let value = value_at(
                model::CORNER_RADIUS.0,
                model::CORNER_RADIUS.1,
                fraction_at(control, x),
            );
            assert!(value >= last, "went backwards at x={x}");
            assert!((model::CORNER_RADIUS.0..=model::CORNER_RADIUS.1).contains(&value));
            last = value;
        }
        assert_eq!(last, model::CORNER_RADIUS.1);
    }

    #[test]
    fn the_displays_page_lists_every_screen_the_compositor_is_driving() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Displays, &with_screens(&["DP-2".to_owned(), "eDP-1".to_owned()]));
        let scales: Vec<_> = rows
            .iter()
            .filter_map(|r| match &r.id {
                Id::ScreenScale(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(scales, vec!["DP-2".to_owned(), "eDP-1".to_owned()]);
    }

    /// A screen in the file but not plugged in is still editable: unplugging
    /// a monitor must not delete the settings for it.
    #[test]
    fn a_screen_only_the_file_knows_about_is_still_listed() {
        let mut settings = Settings::default();
        settings.set_screen(Screen {
            name: "HDMI-A-1".into(),
            scale: Some(1.5),
            ..Screen::named("HDMI-A-1")
        });
        let rows = rows(&settings, Pane::Displays, &with_screens(&["eDP-1".to_owned()]));
        let listed: Vec<_> = rows
            .iter()
            .filter_map(|r| match &r.id {
                Id::ScreenScale(name) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert!(listed.contains(&"HDMI-A-1"), "{listed:?}");
    }

    #[test]
    fn choosing_a_scale_writes_it_against_the_right_screen() {
        let mut settings = Settings::default();
        let screens = vec!["DP-2".to_owned(), "eDP-1".to_owned()];
        let rows = rows(&settings, Pane::Displays, &with_screens(&screens));
        let layout = layout(window(), &rows, 0);
        let index = rows
            .iter()
            .position(|r| r.id == Id::ScreenScale("eDP-1".into()))
            .unwrap();
        let wanted = model::SCALES.iter().position(|s| *s == 1.5).unwrap();
        let rect = layout.rows[index].segments[wanted];
        let hit = hit(&layout, &rows, at(rect.loc.x + 2, rect.loc.y + 2)).unwrap();
        assert!(apply(&mut settings, &hit, &empty()));
        assert_eq!(settings.screen("eDP-1").scale, Some(1.5));
        assert_eq!(settings.screen("DP-2").scale, None, "the other one moved");
    }

    /// The main screen is a choice among screens, not a switch each: turning
    /// the only main screen off would leave the menu bar nowhere to live.
    #[test]
    fn making_a_screen_main_takes_it_from_the_one_that_was() {
        let mut settings = Settings::default();
        settings.set_primary("eDP-1");
        assert!(settings.screen("eDP-1").primary);

        assert!(apply(&mut settings, &Hit::Toggle(Id::ScreenPrimary("DP-2".into())), &empty()));
        assert!(settings.screen("DP-2").primary);
        assert!(!settings.screen("eDP-1").primary, "two main screens");

        // Pressing the one that is already main changes nothing.
        assert!(!apply(&mut settings, &Hit::Toggle(Id::ScreenPrimary("DP-2".into())), &empty()));
    }

    #[test]
    fn nothing_outside_a_control_is_a_hit() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::About, &empty());
        let layout = layout(window(), &rows, 0);
        // The About page is all text: nothing on it can be pressed.
        for y in (HEADING..MIN_HEIGHT).step_by(7) {
            for x in (SIDEBAR..MIN_WIDTH).step_by(11) {
                assert_eq!(hit(&layout, &rows, at(x, y)), None, "at ({x},{y})");
            }
        }
    }

    /// A window shorter than the layout's floor can still be
    /// scrolled to the end of its content.
    ///
    /// Rows are laid out against a floored height so the page keeps
    /// its shape, but the viewport is what is really on screen. Using
    /// the floor for both told a 300-pixel window it could already
    /// see 470 pixels, so the last 170 were unreachable: the wheel
    /// simply did nothing.
    #[test]
    fn a_short_window_can_still_reach_the_bottom_of_its_page() {
        let settings = Settings::default();
        // The page with the most on it.
        let rows = rows(&settings, Pane::Appearance, &empty());
        let short = size(MIN_WIDTH, 300);

        let at_rest = layout(short, &rows, 0);
        assert!(
            at_rest.content_height > 300 - HEADING,
            "this page has to overflow a 300px window for the test to mean anything"
        );

        let scrolled = layout(short, &rows, 9999);
        assert!(
            scrolled.scroll > 0,
            "a window shorter than the floor could not be scrolled at all"
        );
        // The end of the content comes up to the bottom of the real
        // window, not the bottom of the floored one.
        let reached = scrolled.content_height - scrolled.scroll;
        assert_eq!(
            reached,
            300 - HEADING,
            "scrolled to the end, {reached}px of content sat against a {}px viewport",
            300 - HEADING,
        );
    }

    /// Scrolling past the end of a short page would show empty space below
    /// the last row and leave no way back.
    #[test]
    fn the_content_cannot_be_scrolled_past_its_own_end() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &empty());
        let tall = layout(size(MIN_WIDTH, 2000), &rows, 9999);
        assert_eq!(tall.scroll, 0, "a page that fits does not scroll at all");

        let short = layout(size(MIN_WIDTH, MIN_HEIGHT), &rows, 9999);
        assert!(short.scroll <= (short.content_height - (MIN_HEIGHT - HEADING)).max(0));
    }

    #[test]
    fn the_window_never_lays_out_smaller_than_its_minimum() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &empty());
        let tiny = layout(size(10, 10), &rows, 0);
        assert_eq!(tiny.size.w, MIN_WIDTH);
        assert_eq!(tiny.size.h, MIN_HEIGHT);
        for laid in &tiny.rows {
            assert!(laid.row.size.w > 0 && laid.row.size.h > 0);
        }
    }

    /// Every row the layout produced has to be reachable by a click, or a
    /// setting exists that cannot be changed.
    #[test]
    fn every_control_on_every_page_can_be_hit() {
        let settings = Settings::default();
        for pane in Pane::ALL {
            let rows = rows(&settings, pane, &with_screens(&["eDP-1".to_owned()]));
            let layout = layout(size(MIN_WIDTH, 4000), &rows, 0);
            for (index, row) in rows.iter().enumerate() {
                let laid = &layout.rows[index];
                let point = match &row.control {
                    Control::None => continue,
                    // Nothing to press: it shows what is chosen, and
                    // the row below it does the choosing.
                    Control::Preview => continue,
                    Control::Choice { .. } | Control::Stepper { .. } | Control::Button { .. } | Control::Text { .. } => {
                        let rect = laid.segments[0];
                        at(rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2)
                    }
                    _ => at(
                        laid.control.loc.x + laid.control.size.w / 2,
                        laid.control.loc.y + laid.control.size.h / 2,
                    ),
                };
                assert!(
                    hit(&layout, &rows, point).is_some(),
                    "{pane:?} row {:?} cannot be clicked",
                    row.id
                );
            }
        }
    }
}

