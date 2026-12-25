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
pub const SIDEBAR: i32 = 176;

/// One of the pages in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Appearance,
    Desktop,
    Displays,
    Network,
    About,
}

impl Pane {
    pub const ALL: [Pane; 5] = [
        Pane::Appearance,
        Pane::Desktop,
        Pane::Displays,
        Pane::Network,
        Pane::About,
    ];

    /// The name in the sidebar, and the heading on the page.
    pub fn title(self) -> &'static str {
        match self {
            Pane::Appearance => "Appearance",
            Pane::Desktop => "Desktop & Dock",
            Pane::Displays => "Displays",
            Pane::Network => "Network & Bluetooth",
            Pane::About => "About",
        }
    }

    /// What the compositor calls this page when it launches Settings at it,
    /// as in `bitui-settings network`.
    pub fn key(self) -> &'static str {
        match self {
            Pane::Appearance => "appearance",
            Pane::Desktop => "desktop",
            Pane::Displays => "displays",
            Pane::Network => "network",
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
            "wifi" | "wi-fi" | "wlan" | "bluetooth" | "bt" => Pane::Network,
            "display" | "screens" | "screen" => Pane::Displays,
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
    Theme,
    Panels,
    PanelGlass,
    LiquidGlass,
    MenuBar,
    DockPlacement,
    BarHeight,
    ControlsReveal,
    ControlsNotch,
    CornerRadius,
    CursorHeight,
    InvertCursor,
    NetworkBackend,
    BluetoothBackend,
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
pub fn rows(settings: &Settings, pane: Pane, screens: &[String]) -> Vec<Row> {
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
pub const ROW_HEIGHT: i32 = 52;
pub const ROW_HEIGHT_DETAILED: i32 = 66;
pub const PAD: i32 = 20;
pub const HEADING: i32 = 44;
pub const TOGGLE_W: i32 = 42;
pub const TOGGLE_H: i32 = 24;
pub const SLIDER_WIDTH: i32 = 180;
pub const SEGMENT_HEIGHT: i32 = 26;

fn row_height(row: &Row) -> i32 {
    if row.detail.is_empty() {
        ROW_HEIGHT
    } else {
        ROW_HEIGHT_DETAILED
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
    let content_height: i32 = rows.iter().map(row_height).sum::<i32>() + PAD * 2;
    let viewport = window.h - HEADING;
    let scroll = scroll.clamp(0, (content_height - viewport).max(0));

    let mut laid = Vec::with_capacity(rows.len());
    let mut y = HEADING + PAD - scroll;
    for row in rows {
        let height = row_height(row);
        let bounds = rect(content_x + PAD, y, (content_w - PAD * 2).max(1), height);
        let (control, segments) = control_layout(&row.control, bounds);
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

/// Where a row's control sits inside it, right-aligned and vertically
/// centred.
fn control_layout(control: &Control, row: Rectangle) -> (Rectangle, Vec<Rectangle>) {
    let right = row.loc.x + row.size.w;
    let middle = row.loc.y + row.size.h / 2;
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
pub fn apply(settings: &mut Settings, hit: &Hit) -> bool {
    let before = settings.clone();
    match hit {
        Hit::Pane(_) => return false,
        Hit::Toggle(id) => match id {
            Id::Panels => settings.panels = !settings.panels,
            Id::PanelGlass => settings.panel_glass = !settings.panel_glass,
            Id::LiquidGlass => settings.liquid_glass = !settings.liquid_glass,
            Id::ControlsNotch => settings.controls_notch = !settings.controls_notch,
            Id::InvertCursor => settings.invert_cursor = !settings.invert_cursor,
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
                Id::CornerRadius => (model::CORNER_RADIUS, |s, v| s.window_corner_radius = v),
                Id::CursorHeight => (model::CURSOR_HEIGHT, |s, v| s.cursor_height = v),
                _ => return false,
            };
            field(settings, value_at(bounds.0, bounds.1, *fraction));
        }
    }
    *settings != before
}

#[cfg(test)]
mod tests {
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
            let rows = rows(&settings, pane, &["eDP-1".into()]);
            assert!(!rows.is_empty(), "{pane:?} is an empty page");
            for row in rows {
                assert!(!row.label.trim().is_empty(), "{pane:?} has a nameless row");
            }
        }
    }

    #[test]
    fn clicking_a_sidebar_entry_opens_that_pane() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &[]);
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
        let rows = rows(&settings, Pane::Desktop, &[]);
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
        assert!(apply(&mut settings, &hit));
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
        let rows = rows(&settings, Pane::Appearance, &[]);
        let layout = layout(window(), &rows, 0);
        let index = rows.iter().position(|r| r.id == Id::Theme).unwrap();

        for (option, rect) in layout.rows[index].segments.iter().enumerate() {
            let point = at(rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
            let hit = hit(&layout, &rows, point).unwrap();
            assert_eq!(hit, Hit::Segment(Id::Theme, option));
            apply(&mut settings, &hit);
            assert_eq!(settings.theme, Theme::ALL[option]);
        }
    }

    /// Dragging to the far right must give the maximum and not one short of
    /// it, and dragging past either end must not leave the range.
    #[test]
    fn a_slider_reaches_both_of_its_ends_and_neither_past() {
        let mut settings = Settings::default();
        let rows = rows(&settings, Pane::Desktop, &[]);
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
            apply(&mut settings, &Hit::Slider(Id::BarHeight, fraction));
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
        let rows = rows(&settings, Pane::Displays, &["DP-2".into(), "eDP-1".into()]);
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
        let rows = rows(&settings, Pane::Displays, &["eDP-1".into()]);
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
        let rows = rows(&settings, Pane::Displays, &screens);
        let layout = layout(window(), &rows, 0);
        let index = rows
            .iter()
            .position(|r| r.id == Id::ScreenScale("eDP-1".into()))
            .unwrap();
        let wanted = model::SCALES.iter().position(|s| *s == 1.5).unwrap();
        let rect = layout.rows[index].segments[wanted];
        let hit = hit(&layout, &rows, at(rect.loc.x + 2, rect.loc.y + 2)).unwrap();
        assert!(apply(&mut settings, &hit));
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

        assert!(apply(&mut settings, &Hit::Toggle(Id::ScreenPrimary("DP-2".into()))));
        assert!(settings.screen("DP-2").primary);
        assert!(!settings.screen("eDP-1").primary, "two main screens");

        // Pressing the one that is already main changes nothing.
        assert!(!apply(&mut settings, &Hit::Toggle(Id::ScreenPrimary("DP-2".into()))));
    }

    #[test]
    fn nothing_outside_a_control_is_a_hit() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::About, &[]);
        let layout = layout(window(), &rows, 0);
        // The About page is all text: nothing on it can be pressed.
        for y in (HEADING..MIN_HEIGHT).step_by(7) {
            for x in (SIDEBAR..MIN_WIDTH).step_by(11) {
                assert_eq!(hit(&layout, &rows, at(x, y)), None, "at ({x},{y})");
            }
        }
    }

    /// Scrolling past the end of a short page would show empty space below
    /// the last row and leave no way back.
    #[test]
    fn the_content_cannot_be_scrolled_past_its_own_end() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &[]);
        let tall = layout(size(MIN_WIDTH, 2000), &rows, 9999);
        assert_eq!(tall.scroll, 0, "a page that fits does not scroll at all");

        let short = layout(size(MIN_WIDTH, MIN_HEIGHT), &rows, 9999);
        assert!(short.scroll <= (short.content_height - (MIN_HEIGHT - HEADING)).max(0));
    }

    #[test]
    fn the_window_never_lays_out_smaller_than_its_minimum() {
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &[]);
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
            let rows = rows(&settings, pane, &["eDP-1".into()]);
            let layout = layout(size(MIN_WIDTH, 4000), &rows, 0);
            for (index, row) in rows.iter().enumerate() {
                let laid = &layout.rows[index];
                let point = match &row.control {
                    Control::None => continue,
                    Control::Choice { .. } => {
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
