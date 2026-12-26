//! What opens out of the menu bar: the menus, and the Control Centre.
//!
//! Both are the compositor's own surfaces, like the bar they hang from. A
//! menu drawn by a client is a menu that can be covered, imitated, or left
//! on screen by a process that stopped answering — and BitUI's menus carry
//! "Force Quit", which is exactly the thing that has to work when an
//! application has stopped answering.
//!
//! This file is the model and the arithmetic: what is in each menu, where
//! every row and tile ends up, and what a point hits. The painting is here
//! too, but the two halves share one layout function apiece, so a row cannot
//! be drawn in one place and clicked in another.

use smithay::utils::{Logical, Point, Rectangle, Size};

use super::backdrop::Glassware;
use super::layout::Metrics;
use super::paint::{Fonts, CHARGING};
use super::status::Battery;
use crate::shell::draw::canvas::{Canvas, Corners, Rgba};

/// System blue, which is what an active switch is filled with.
pub const ACCENT: Rgba = Rgba::new(0.039, 0.518, 1.0, 1.0);

/// What a row or a tile does when it is clicked.
///
/// Everything a menu can do is in this list, and the compositor acts on it
/// in one place ([`BitUiState::act`](crate::state::BitUiState)). A menu item
/// that calls into the shell directly is a menu item that behaves
/// differently from the Dock's version of the same thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// A row that says something rather than doing it.
    None,
    Appearance { dark: bool },
    /// Let the desktop pick for itself, from what is on screen.
    AutomaticAppearance,
    /// Open the grid of everything installed.
    ShowApplications,
    /// Join the network at this position in the Wi-Fi menu's list.
    ConnectNetwork(u32),
    DisconnectNetwork,
    /// Start Settings on its front page.
    OpenSettings,
    /// Open BitUI's own terminal.
    OpenTerminal,
    LockScreen,
    /// Start Settings on its Network page.
    OpenNetworkSettings,
    ToggleDoNotDisturb,
    ToggleWifi,
    ToggleBluetooth,
    /// Swap the Control Centre for the Bluetooth device list.
    OpenBluetoothMenu,
    /// Connect to the device at this position in the Bluetooth menu's
    /// list, or drop it if it is already connected.
    ConnectDevice(u32),
    DisconnectDevice(u32),
    /// Start Settings on its Bluetooth page.
    OpenBluetoothSettings,
    /// Bring a window to the front.
    Activate(u32),
    MinimizeFocused,
    ZoomFocused,
    CloseFocused,
    ForceQuitFocused,
    /// End the session: BitUI itself stops.
    LogOut,
    Sleep,
    Restart,
    ShutDown,
}

/// One line in a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    /// Right-aligned and dimmed: a keyboard shortcut, or a state.
    pub detail: String,
    pub action: Action,
    pub enabled: bool,
    /// A tick at the left, for the one of a set that is in force.
    pub checked: bool,
    /// A dividing line under this row.
    pub divider: bool,
    /// Signal bars, for a network row.
    pub signal: Option<u8>,
    /// A padlock, for a network that will ask for a password.
    pub locked: bool,
}

impl Row {
    pub fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            detail: String::new(),
            action,
            enabled: action != Action::None,
            checked: false,
            divider: false,
            signal: None,
            locked: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Signal strength, 0 to 4 bars, drawn in the right-hand column.
    pub fn signal(mut self, bars: u8) -> Self {
        self.signal = Some(bars.min(4));
        self
    }

    /// A padlock before the signal: this network will want a password.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn divider(mut self) -> Self {
        self.divider = true;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

/// Which appearance is set, for the tick in the menu. Not the same thing
/// as "is the desktop dark": Automatic is both and neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearances {
    Light,
    Dark,
    Automatic,
}

/// The four switches in the Control Centre, in the order they are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Wifi,
    Bluetooth,
    DoNotDisturb,
    Appearance,
}

impl Switch {
    pub const ORDER: [Switch; 4] = [
        Switch::Wifi,
        Switch::Bluetooth,
        Switch::DoNotDisturb,
        Switch::Appearance,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Switch::Wifi => "Wi-Fi",
            Switch::Bluetooth => "Bluetooth",
            Switch::DoNotDisturb => "Do Not Disturb",
            Switch::Appearance => "Appearance",
        }
    }

    pub fn action(self) -> Action {
        match self {
            Switch::Wifi => Action::ToggleWifi,
            // Not a toggle: Bluetooth is a list of things to pick from,
            // and turning the radio off is one row of that list rather
            // than the only thing the tile can do.
            Switch::Bluetooth => Action::OpenBluetoothMenu,
            Switch::DoNotDisturb => Action::ToggleDoNotDisturb,
            // The tile toggles to whichever one it is not; the model fills
            // the argument in.
            Switch::Appearance => Action::Appearance { dark: true },
        }
    }
}

/// The two sliders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Display,
    Sound,
}

/// Everything the Control Centre shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Centre {
    /// `None` where the machine has no such thing; the tile is still drawn,
    /// because a Control Centre with a hole in it is worse than one with a
    /// switch that says "off".
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub do_not_disturb: bool,
    pub dark: bool,
    /// 0 to 1, or `None` when there is nothing to control.
    pub brightness: Option<f32>,
    pub volume: Option<f32>,
    pub battery: Option<Battery>,
}

impl Centre {
    pub fn is_on(&self, switch: Switch) -> bool {
        match switch {
            Switch::Wifi => self.wifi.unwrap_or(false),
            Switch::Bluetooth => self.bluetooth.unwrap_or(false),
            Switch::DoNotDisturb => self.do_not_disturb,
            Switch::Appearance => self.dark,
        }
    }

    pub fn detail(&self, switch: Switch) -> &'static str {
        match switch {
            Switch::Appearance => {
                if self.dark {
                    "Dark"
                } else {
                    "Light"
                }
            }
            _ => {
                if self.is_on(switch) {
                    "On"
                } else {
                    "Off"
                }
            }
        }
    }

    pub fn action(&self, switch: Switch) -> Action {
        match switch {
            Switch::Appearance => Action::Appearance { dark: !self.dark },
            other => other.action(),
        }
    }
}

/// What is in an open popover.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Menu(Vec<Row>),
    Centre(Centre),
}

/// Everything about an open popover that reaches the pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Appearance {
    pub width: i32,
    pub height: i32,
    pub content: Content,
    /// The row or tile under the pointer.
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
    pub on_dark: bool,
    /// How far the menu has come in, in whole steps. Menus fade rather than
    /// unfold: a menu is on screen for a moment and in the way of what is
    /// behind it, so the animation has to be over before it is noticed —
    /// but a menu that simply appears looks like a glitch.
    pub fade: u8,
}

/// How many steps a menu's fade is quantised to. Quantised because the
/// value is part of the repaint key, and a float never compares equal.
pub const STEPS: u8 = 12;

pub fn steps(progress: f32) -> u8 {
    (progress.clamp(0.0, 1.0) * STEPS as f32).round() as u8
}

/// What a point in a popover hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Row(usize),
    Switch(usize),
    /// A point along a slider, as a fraction of its track.
    Slider(Slider, f32),
    /// Inside the popover but on nothing in particular.
    Surface,
}

// --- geometry -------------------------------------------------------------

/// Proportions for a popover, scaled from the menu bar's own metrics so that
/// a taller bar gets a correspondingly roomier menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub row_height: i32,
    pub divider: i32,
    pub padding: i32,
    pub margin: i32,
    pub radius: i32,
    pub text: i32,
    pub tile: i32,
    pub tile_gap: i32,
    pub slider: i32,
    /// The line above a slider that says what it does.
    pub slider_label: i32,
    pub centre_width: i32,
}

impl Shape {
    pub fn new(metrics: &Metrics) -> Self {
        let scale = |reference: i32| (reference * metrics.bar_height + 14) / 28;
        // A menu sets its own type rather than borrowing the bar's.
        // The bar's size is chosen to sit in a thin strip; a menu row
        // is a target to be read and clicked, and the bar's 13 in a
        // 24-pixel highlight leaves the word floating in the middle
        // of a pill far bigger than it. It stays in proportion to the
        // bar's own text, so the menus still belong to the shell.
        let text = ((metrics.text * 15 + 6) / 13).max(12);
        Self {
            // Derived from the type, never chosen beside it: a row
            // shorter than its own text clips it, which is what a
            // floor set independently here used to do once the floor
            // on `text` reached above it.
            row_height: scale(24).max(text + 7),
            divider: scale(9).max(4),
            padding: scale(6).max(2),
            margin: scale(12).max(6),
            radius: scale(10).max(4),
            text,
            tile: scale(62).max(24),
            tile_gap: scale(10).max(4),
            slider: scale(34).max(14),
            slider_label: scale(18).max(9),
            // Floored against its own type, not a bare number. The
            // sheet shrinks with the bar but `text` stops at 12, so a
            // short bar used to leave a tile narrower than the words
            // on it — "Do Not Disturb" needed 63 px in 60.
            centre_width: scale(300).max(text * 19),
        }
    }
}

/// How tall a menu of these rows is.
pub fn menu_height(shape: &Shape, rows: &[Row]) -> i32 {
    shape.padding * 2
        + rows
            .iter()
            .map(|row| shape.row_height + if row.divider { shape.divider } else { 0 })
            .sum::<i32>()
}

/// Where each row goes, popover-local.
pub fn menu_rows(shape: &Shape, width: i32, rows: &[Row]) -> Vec<Rectangle<i32, Logical>> {
    let mut y = shape.padding;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(Rectangle::new(
            Point::from((shape.padding, y)),
            Size::from(((width - shape.padding * 2).max(1), shape.row_height)),
        ));
        y += shape.row_height + if row.divider { shape.divider } else { 0 };
    }
    out
}

/// Where the Control Centre's four tiles and two sliders go, popover-local.
pub struct CentreLayout {
    pub tiles: Vec<Rectangle<i32, Logical>>,
    pub sliders: Vec<(Slider, Rectangle<i32, Logical>)>,
    pub battery: Rectangle<i32, Logical>,
    pub height: i32,
}

pub fn centre_layout(shape: &Shape, centre: &Centre) -> CentreLayout {
    let inner = shape.centre_width - shape.margin * 2;
    let tile_w = (inner - shape.tile_gap) / 2;
    let mut tiles = Vec::with_capacity(4);
    for (index, _) in Switch::ORDER.iter().enumerate() {
        let column = (index % 2) as i32;
        let row = (index / 2) as i32;
        tiles.push(Rectangle::new(
            Point::from((
                shape.margin + column * (tile_w + shape.tile_gap),
                shape.margin + row * (shape.tile + shape.tile_gap),
            )),
            Size::from((tile_w, shape.tile)),
        ));
    }

    let mut y = shape.margin + 2 * (shape.tile + shape.tile_gap);
    let mut sliders = Vec::new();
    for (slider, present) in [
        (Slider::Display, centre.brightness.is_some()),
        (Slider::Sound, centre.volume.is_some()),
    ] {
        if !present {
            continue;
        }
        // The label sits in its own band above the track, rather than being
        // drawn into the gap: a label painted over the tile above it is the
        // sort of thing that only shows up once there is something behind
        // it.
        y += shape.slider_label;
        sliders.push((
            slider,
            Rectangle::new(
                Point::from((shape.margin, y)),
                Size::from((inner, shape.slider)),
            ),
        ));
        y += shape.slider + shape.tile_gap;
    }

    let battery = Rectangle::new(
        Point::from((shape.margin, y)),
        Size::from((inner, shape.row_height)),
    );
    let height = if centre.battery.is_some() {
        y + shape.row_height + shape.margin
    } else {
        y - shape.tile_gap + shape.margin
    };

    CentreLayout {
        tiles,
        sliders,
        battery,
        height,
    }
}

/// What a popover-local point hits.
pub fn hit(shape: &Shape, appearance: &Appearance, point: Point<f64, Logical>) -> Hit {
    match &appearance.content {
        Content::Menu(rows) => {
            for (index, rect) in menu_rows(shape, appearance.width, rows).iter().enumerate() {
                if rect.to_f64().contains(point) {
                    return Hit::Row(index);
                }
            }
            Hit::Surface
        }
        Content::Centre(centre) => {
            let layout = centre_layout(shape, centre);
            for (index, rect) in layout.tiles.iter().enumerate() {
                if rect.to_f64().contains(point) {
                    return Hit::Switch(index);
                }
            }
            for (slider, rect) in &layout.sliders {
                // Generous vertically: a slider is a drag, and losing the
                // drag because the pointer slipped a few pixels off the
                // track is the single most annoying thing a slider can do.
                let mut zone = rect.to_f64();
                zone.loc.y -= 4.0;
                zone.size.h += 8.0;
                if zone.contains(point) {
                    return Hit::Slider(*slider, fraction_along(*rect, point.x));
                }
            }
            Hit::Surface
        }
    }
}

/// Where along a slider's track a point is, from 0 to 1.
///
/// The knob is half a track-height wide at each end, so the usable travel is
/// shorter than the track: without this the slider reaches 100% a knob's
/// width before the pointer reaches the end, and never quite reaches 0.
pub fn fraction_along(track: Rectangle<i32, Logical>, x: f64) -> f32 {
    let inset = track.size.h as f64 / 2.0;
    let usable = (track.size.w as f64 - inset * 2.0).max(1.0);
    (((x - track.loc.x as f64 - inset) / usable) as f32).clamp(0.0, 1.0)
}

/// Where a popover sits on screen: under its bar item, kept on the screen.
///
/// Anchored to the item's left edge, except at the right-hand end of the bar
/// where that would push it off: the Control Centre hangs from its item's
/// right edge, as it does on macOS.
pub fn place(
    shape: &Shape,
    output: Rectangle<i32, Logical>,
    anchor: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
    from_right: bool,
) -> Rectangle<i32, Logical> {
    let gap = shape.padding;
    let x = if from_right {
        anchor.loc.x + anchor.size.w - size.w
    } else {
        anchor.loc.x
    };
    let x = x.clamp(
        output.loc.x + gap,
        (output.loc.x + output.size.w - size.w - gap).max(output.loc.x + gap),
    );
    let y = anchor.loc.y + anchor.size.h + gap;
    Rectangle::new(Point::from((x, y)), size)
}

// --- the menus themselves -------------------------------------------------

/// The real keyboard shortcuts for the things the menus offer, or nothing
/// where an action is not bound. Filled in from the keymap, never written
/// out by hand: see [`Keymap::shortcut_for`](crate::input::bindings::Keymap).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shortcuts {
    pub close: Option<String>,
    pub minimize: Option<String>,
    pub zoom: Option<String>,
    pub quit: Option<String>,
}

fn with_shortcut(row: Row, shortcut: &Option<String>) -> Row {
    match shortcut {
        Some(keys) => row.detail(keys.clone()),
        None => row,
    }
}

/// What is in the ghost's menu.
pub fn system_menu(appearance: Appearances, shortcuts: &Shortcuts) -> Vec<Row> {
    vec![
        Row::new("About BitUI", Action::None).disabled(),
        // The way into Settings. Without this row there was none at all
        // from the desktop: Settings could only be reached from inside the
        // Wi-Fi and Bluetooth menus, which is no way to find the place you
        // change how the desktop looks.
        Row::new("System Settings…", Action::OpenSettings),
        Row::new("Terminal", Action::OpenTerminal),
        Row::new("Applications…", Action::ShowApplications),
        Row::new("Lock Screen", Action::LockScreen).divider(),
        Row::new("Light Appearance", Action::Appearance { dark: false })
            .checked(appearance == Appearances::Light),
        Row::new("Dark Appearance", Action::Appearance { dark: true })
            .checked(appearance == Appearances::Dark),
        Row::new("Automatic Appearance", Action::AutomaticAppearance)
            .checked(appearance == Appearances::Automatic)
            .divider(),
        Row::new("Sleep", Action::Sleep),
        Row::new("Restart…", Action::Restart),
        Row::new("Shut Down…", Action::ShutDown).divider(),
        with_shortcut(Row::new("Log Out of BitUI", Action::LogOut), &shortcuts.quit),
    ]
}

/// What is in the focused application's menu.
pub fn app_menu(application: &str, has_window: bool, shortcuts: &Shortcuts) -> Vec<Row> {
    if !has_window {
        return vec![Row::new("No application is in front", Action::None).disabled()];
    }
    vec![
        Row::new(format!("About {application}"), Action::None)
            .disabled()
            .divider(),
        with_shortcut(
            Row::new(format!("Hide {application}"), Action::MinimizeFocused),
            &shortcuts.minimize,
        ),
        with_shortcut(Row::new("Zoom", Action::ZoomFocused), &shortcuts.zoom).divider(),
        with_shortcut(
            Row::new(format!("Quit {application}"), Action::CloseFocused),
            &shortcuts.close,
        ),
        // The hold on RED is the gesture, so that is what the menu names:
        // it is a thing the user can do, not a key they can press.
        Row::new(format!("Force Quit {application}"), Action::ForceQuitFocused)
            .detail("hold close"),
    ]
}

/// One row per window, with the one in front ticked.
pub fn window_menu(windows: &[(u32, String, bool)], shortcuts: &Shortcuts) -> Vec<Row> {
    let mut rows = vec![
        with_shortcut(
            Row::new("Minimise", Action::MinimizeFocused),
            &shortcuts.minimize,
        ),
        with_shortcut(Row::new("Zoom", Action::ZoomFocused), &shortcuts.zoom).divider(),
    ];
    if windows.is_empty() {
        rows.push(Row::new("No windows open", Action::None).disabled());
        return rows;
    }
    for (id, title, focused) in windows {
        rows.push(Row::new(title.clone(), Action::Activate(*id)).checked(*focused));
    }
    rows
}

/// The Wi-Fi menu: what the radio can see, and what to do about it.
///
/// It is a menu rather than a panel of its own because that is what it is:
/// a list of names, one of which you pick. Everything that needs more than
/// a pick — a password, a forgotten network, a static address — belongs in
/// Settings, and the last row goes there.
pub fn wifi_menu(wifi: &crate::net::Wifi) -> Vec<Row> {
    use crate::net::Security;

    let mut rows = Vec::new();
    rows.push(
        Row::new(
            if wifi.powered { "Wi-Fi: On" } else { "Wi-Fi: Off" },
            Action::ToggleWifi,
        )
        .checked(wifi.powered)
        .divider(),
    );

    if !wifi.available {
        // No daemon, or not allowed to talk to it. Whatever the backend
        // said is shown as it is: it is the only thing on screen that can
        // tell the user what to do about it.
        rows.push(
            Row::new(
                wifi.message
                    .clone()
                    .unwrap_or_else(|| "No Wi-Fi service is running".to_owned()),
                Action::None,
            )
            .disabled()
            .divider(),
        );
        rows.push(Row::new("Network Settings…", Action::OpenNetworkSettings));
        return rows;
    }

    if !wifi.powered {
        rows.push(Row::new("Network Settings…", Action::OpenNetworkSettings));
        return rows;
    }

    if wifi.networks.is_empty() {
        let label = if wifi.scanning {
            "Looking for networks…"
        } else {
            "No networks found"
        };
        rows.push(Row::new(label, Action::None).disabled().divider());
    }

    for (index, network) in wifi.networks.iter().enumerate() {
        // The signal, and whether joining it will ask for a password: the
        // two things anybody chooses between two networks on. Both drawn
        // rather than written, because a menu row's text column is for
        // words and these are not words.
        rows.push(
            Row::new(network.name.clone(), Action::ConnectNetwork(index as u32))
                .checked(network.connected)
                .signal(network.bars)
                .locked(!matches!(network.security, Security::Open)),
        );
    }

    if let Some(message) = wifi.message.as_ref() {
        rows.push(Row::new(message.clone(), Action::None).disabled());
    }

    let last = rows.len() - 1;
    rows[last] = rows[last].clone().divider();
    if wifi.connected().is_some() {
        rows.push(Row::new("Disconnect", Action::DisconnectNetwork));
    }
    rows.push(Row::new("Network Settings…", Action::OpenNetworkSettings));
    rows
}

/// The Bluetooth menu: the devices you have, and which one you are using.
///
/// The same shape as [`wifi_menu`], because it answers the same question —
/// which of these do I want to be on? — and a desktop where two menus that
/// do the same job look different is a desktop that has to be learned twice.
///
/// Pairing something new is not here; see [`crate::bt`] for why. The last
/// row goes to Settings, exactly as the Wi-Fi menu's does.
pub fn bluetooth_menu(bluetooth: &crate::bt::Bluetooth) -> Vec<Row> {
    let mut rows = Vec::new();
    rows.push(
        Row::new(
            if bluetooth.powered {
                "Bluetooth: On"
            } else {
                "Bluetooth: Off"
            },
            Action::ToggleBluetooth,
        )
        .checked(bluetooth.powered)
        .divider(),
    );

    if !bluetooth.available {
        rows.push(
            Row::new(
                bluetooth
                    .message
                    .clone()
                    .unwrap_or_else(|| "No Bluetooth adapter".to_owned()),
                Action::None,
            )
            .disabled()
            .divider(),
        );
        rows.push(Row::new("Bluetooth Settings…", Action::OpenBluetoothSettings));
        return rows;
    }

    if !bluetooth.powered {
        rows.push(Row::new("Bluetooth Settings…", Action::OpenBluetoothSettings));
        return rows;
    }

    if bluetooth.devices.is_empty() {
        let label = if bluetooth.discovering {
            "Looking for devices…"
        } else {
            "No devices found"
        };
        rows.push(Row::new(label, Action::None).disabled().divider());
    }

    for (index, device) in bluetooth.devices.iter().enumerate() {
        // What the row says on the right is whichever of these is worth
        // knowing: a charge if the device reports one, otherwise its state.
        // Both at once makes a long row out of a short fact.
        let detail = match (device.battery, device.connected, device.paired) {
            (Some(percent), true, _) => format!("{percent}%"),
            (_, true, _) => "Connected".to_owned(),
            (_, false, true) => String::new(),
            (_, false, false) => "Not paired".to_owned(),
        };
        let action = if device.connected {
            Action::DisconnectDevice(index as u32)
        } else {
            Action::ConnectDevice(index as u32)
        };
        rows.push(
            Row::new(device.name.clone(), action)
                .checked(device.connected)
                .detail(detail),
        );
    }

    if let Some(message) = bluetooth.message.as_ref() {
        rows.push(Row::new(message.clone(), Action::None).disabled());
    }

    let last = rows.len() - 1;
    rows[last] = rows[last].clone().divider();
    rows.push(Row::new("Bluetooth Settings…", Action::OpenBluetoothSettings));
    rows
}

// --- painting -------------------------------------------------------------

/// Where a Control Centre tile's two lines of text start, and how
/// much width they have.
///
/// Shared with the test that checks nothing escapes a tile: a test
/// that worked this out for itself would be checking its own
/// arithmetic rather than the painter's.
fn tile_text_room(shape: &Shape, rect: &Rectangle<i32, Logical>) -> (i32, i32) {
    let icon_size = (shape.tile as f32 * 0.42).round() as i32;
    let x = rect.loc.x + shape.padding * 2 + icon_size + shape.padding;
    (x, rect.loc.x + rect.size.w - shape.padding - x)
}

/// How wide a menu of these rows has to be.
pub fn menu_width(shape: &Shape, rows: &[Row], fonts: &mut Fonts<'_>) -> i32 {
    let size = shape.text as f32;
    let widest = rows
        .iter()
        .map(|row| {
            let label = fonts
                .body
                .as_mut()
                .map_or(0, |font| font.measure(&row.label, size));
            let detail = fonts
                .body
                .as_mut()
                .map_or(0, |font| font.measure(&row.detail, size));
            label + if detail > 0 { detail + shape.margin * 2 } else { 0 }
        })
        .max()
        .unwrap_or(0);
    // Room for the tick column on the left and breathing space on the right.
    (widest + shape.margin * 3 + shape.padding * 2).max(shape.centre_width / 2)
}

/// Paint a popover: the sheet, then whatever is in it.
pub fn paint(
    canvas: &mut Canvas<'_>,
    shape: &Shape,
    appearance: &Appearance,
    fonts: &mut Fonts<'_>,
) {
    canvas.clear();
    let progress = appearance.fade as f32 / STEPS as f32;
    if progress <= 0.0 {
        return;
    }
    canvas.set_alpha(progress);
    // ...and it slides the last few pixels into place as it arrives, away
    // from the bar it came out of.
    canvas.shift_down(-((1.0 - progress) * 6.0).round() as i32);
    let dress = Glassware::for_appearance(appearance.on_dark);
    let sheet = Rectangle::new(
        Point::from((0, 0)),
        Size::from((appearance.width, appearance.height)),
    );

    // A menu is a sheet of the same material as the bar it came out of, but
    // nearly solid: text on a menu has to be readable over whatever it has
    // been opened on top of, and a menu is only on screen for a moment.
    let face = dress.tint.with_alpha(1.0);
    canvas.rounded_rect_gradient(
        sheet,
        shape.radius,
        Corners::ALL,
        face.lighten(0.02),
        face,
    );
    canvas.rounded_rect_stroke(sheet, shape.radius, Corners::ALL, 1.0, dress.edge);
    canvas.rounded_rect_stroke(
        Rectangle::new(
            Point::from((1, 1)),
            Size::from((sheet.size.w - 2, sheet.size.h - 2)),
        ),
        shape.radius - 1,
        Corners::ALL,
        1.0,
        dress.sheen,
    );

    match &appearance.content {
        Content::Menu(rows) => paint_menu(canvas, shape, &dress, appearance, rows, fonts),
        Content::Centre(centre) => paint_centre(canvas, shape, &dress, appearance, centre, fonts),
    }
}

fn paint_menu(
    canvas: &mut Canvas<'_>,
    shape: &Shape,
    dress: &Glassware,
    appearance: &Appearance,
    rows: &[Row],
    fonts: &mut Fonts<'_>,
) {
    let places = menu_rows(shape, appearance.width, rows);
    for (index, (row, rect)) in rows.iter().zip(&places).enumerate() {
        let highlighted = row.enabled && appearance.hovered == Some(index);
        if highlighted {
            canvas.rounded_rect_gradient(
                *rect,
                (shape.row_height / 3).max(2),
                Corners::ALL,
                ACCENT,
                ACCENT,
            );
        }

        let colour = match (row.enabled, highlighted) {
            (_, true) => Rgba::hexa(0xFFFFFF, 1.0),
            (true, false) => dress.label,
            (false, false) => dress.label.with_alpha(dress.label.a * 0.35),
        };
        let middle = rect.loc.y + rect.size.h / 2;
        let size = shape.text as f32;

        if row.checked {
            // A tick in its own column, so labels line up whether or not
            // their row has one.
            tick(
                canvas,
                Point::from((rect.loc.x + shape.padding, middle)),
                (size * 0.55).max(3.0),
                colour,
            );
        }
        if let Some(font) = fonts.body.as_deref_mut() {
            let baseline = middle + (font.ascent(size).round() as i32) / 2 - 1;
            font.draw(
                canvas,
                rect.loc.x + shape.margin * 2,
                baseline,
                &row.label,
                size,
                colour,
            );
            // The network marks sit where a shortcut would, right-aligned.
            let mut right = rect.loc.x + rect.size.w - shape.padding;
            let mark_colour = if highlighted {
                Rgba::hexa(0xFFFFFF, 0.90)
            } else {
                dress.secondary
            };
            if let Some(bars) = row.signal {
                let width = (size * 0.9).round() as i32;
                right -= width;
                super::glyph::signal(
                    canvas,
                    Rectangle::new(
                        Point::from((right, middle - (size * 0.4) as i32)),
                        Size::from((width, (size * 0.8).round() as i32)),
                    ),
                    bars,
                    mark_colour,
                );
                right -= shape.padding;
            }
            if row.locked {
                let width = (size * 0.55).round() as i32;
                right -= width;
                super::glyph::padlock(
                    canvas,
                    Rectangle::new(
                        Point::from((right, middle - (size * 0.42) as i32)),
                        Size::from((width, (size * 0.84).round() as i32)),
                    ),
                    mark_colour,
                );
            }
            if !row.detail.is_empty() {
                let width = font.measure(&row.detail, size);
                let detail_colour = if highlighted {
                    Rgba::hexa(0xFFFFFF, 0.75)
                } else {
                    dress.secondary.with_alpha(dress.secondary.a * 0.8)
                };
                font.draw(
                    canvas,
                    rect.loc.x + rect.size.w - width - shape.padding,
                    baseline,
                    &row.detail,
                    size,
                    detail_colour,
                );
            }
        }

        if row.divider {
            let y = rect.loc.y + rect.size.h + shape.divider / 2;
            canvas.fill_rect(
                Rectangle::new(
                    Point::from((shape.margin, y)),
                    Size::from(((appearance.width - shape.margin * 2).max(1), 1)),
                ),
                dress.label.with_alpha(0.12),
            );
        }
    }
}

fn paint_centre(
    canvas: &mut Canvas<'_>,
    shape: &Shape,
    dress: &Glassware,
    appearance: &Appearance,
    centre: &Centre,
    fonts: &mut Fonts<'_>,
) {
    let layout = centre_layout(shape, centre);
    let size = shape.text as f32;

    for (index, (switch, rect)) in Switch::ORDER.iter().zip(&layout.tiles).enumerate() {
        let on = centre.is_on(*switch);
        let hovered = appearance.hovered == Some(index);
        // Big Sur's switch tile: a soft neutral slab, and the *icon* inside
        // it fills with colour when it is on. The slab itself only lifts a
        // little, so a Control Centre with everything on is not four blue
        // rectangles.
        let slab = dress
            .label
            .with_alpha(if hovered { 0.14 } else { 0.09 });
        canvas.rounded_rect_gradient(*rect, (shape.radius - 2).max(3), Corners::ALL, slab, slab);

        let icon_size = (shape.tile as f32 * 0.42).round() as i32;
        let icon_box: Rectangle<i32, Logical> = Rectangle::new(
            Point::from((
                rect.loc.x + shape.padding * 2,
                rect.loc.y + (rect.size.h - icon_size) / 2 - shape.padding,
            )),
            Size::from((icon_size, icon_size)),
        );
        let disc = icon_size as f32 * 0.62;
        let centre_point = (
            icon_box.loc.x as f32 + icon_size as f32 / 2.0,
            icon_box.loc.y as f32 + icon_size as f32 / 2.0,
        );
        let fill = if on {
            match switch {
                Switch::DoNotDisturb => Rgba::hexa(0x5E5CE6, 1.0),
                Switch::Appearance => dress.label.with_alpha(0.9),
                _ => ACCENT,
            }
        } else {
            dress.label.with_alpha(0.18)
        };
        canvas.fill_circle(centre_point.0, centre_point.1, disc, fill);

        let glyph_colour = if on {
            if *switch == Switch::Appearance {
                dress.tint.with_alpha(1.0)
            } else {
                Rgba::hexa(0xFFFFFF, 1.0)
            }
        } else {
            dress.label.with_alpha(0.75)
        };
        let glyph_box = Rectangle::new(
            Point::from((
                (centre_point.0 - disc * 0.62).round() as i32,
                (centre_point.1 - disc * 0.62).round() as i32,
            )),
            Size::from(((disc * 1.24) as i32, (disc * 1.24) as i32)),
        );
        match switch {
            Switch::Wifi => super::glyph::wifi(canvas, glyph_box, glyph_colour, true),
            Switch::Bluetooth => super::glyph::bluetooth(canvas, glyph_box, glyph_colour, true),
            Switch::DoNotDisturb => moon(canvas, glyph_box, glyph_colour),
            Switch::Appearance => half_disc(canvas, glyph_box, glyph_colour),
        }

        // The sheet is a fixed width, so these two have to be cut to
        // the tile rather than trusted to fit: see `paint::fit`.
        let (x, room) = tile_text_room(shape, rect);
        if let Some(font) = fonts.strong.as_deref_mut().or(fonts.body.as_deref_mut()) {
            let baseline = rect.loc.y + rect.size.h / 2 - 1;
            let label = super::paint::fit(font, switch.name(), size, room);
            font.draw(canvas, x, baseline, &label, size, dress.label);
        }
        if let Some(font) = fonts.body.as_deref_mut() {
            let baseline = rect.loc.y + rect.size.h / 2 + (size * 1.15) as i32;
            let detail = super::paint::fit(font, centre.detail(*switch), size - 1.0, room);
            font.draw(canvas, x, baseline, &detail, size - 1.0, dress.secondary);
        }
    }

    for (slider, rect) in &layout.sliders {
        let value = match slider {
            Slider::Display => centre.brightness.unwrap_or(0.0),
            Slider::Sound => centre.volume.unwrap_or(0.0),
        };
        paint_slider(canvas, dress, *rect, value, *slider);
        if let Some(font) = fonts.body.as_deref_mut() {
            let label = match slider {
                Slider::Display => "Display",
                Slider::Sound => "Sound",
            };
            font.draw(
                canvas,
                rect.loc.x,
                rect.loc.y - shape.padding,
                label,
                size - 1.0,
                dress.secondary,
            );
        }
    }

    if let Some(battery) = centre.battery {
        let rect = layout.battery;
        let height = (shape.text as f32 * 0.9).round() as i32;
        super::glyph::battery(
            canvas,
            Point::from((rect.loc.x, rect.loc.y + (rect.size.h - height) / 2)),
            height,
            battery.percent,
            battery.charging,
            dress.label,
            Rgba::hexa(0xFF453A, 1.0),
            CHARGING,
            dress.tint.with_alpha(1.0),
        );
        if let Some(font) = fonts.body.as_deref_mut() {
            let state = if battery.charging {
                " — Charging"
            } else if battery.full {
                " — Charged"
            } else {
                ""
            };
            let text = format!("{}%{}", battery.percent, state);
            font.draw(
                canvas,
                rect.loc.x + (height as f32 * 2.4) as i32,
                rect.loc.y + rect.size.h / 2 + (size * 0.35) as i32,
                &text,
                size,
                dress.secondary,
            );
        }
    }
}

fn paint_slider(
    canvas: &mut Canvas<'_>,
    dress: &Glassware,
    rect: Rectangle<i32, Logical>,
    value: f32,
    slider: Slider,
) {
    let radius = rect.size.h / 2;
    let track = dress.label.with_alpha(0.12);
    canvas.rounded_rect_gradient(rect, radius, Corners::ALL, track, track);

    // Big Sur's slider is a filled bar rather than a line with a knob on it,
    // which is also the easier one to hit: the whole height is the target.
    let inset = rect.size.h / 2;
    let usable = (rect.size.w - inset * 2).max(1);
    let filled = inset * 2 + (usable as f32 * value.clamp(0.0, 1.0)).round() as i32;
    let fill = Rgba::hexa(0xFFFFFF, 0.92);
    canvas.rounded_rect_gradient(
        Rectangle::new(rect.loc, Size::from((filled.min(rect.size.w), rect.size.h))),
        radius,
        Corners::ALL,
        fill,
        fill,
    );

    // The icon rides at the left-hand end, inside the fill.
    let icon = (rect.size.h as f32 * 0.55).round() as i32;
    let box_ = Rectangle::new(
        Point::from((
            rect.loc.x + (rect.size.h - icon) / 2,
            rect.loc.y + (rect.size.h - icon) / 2,
        )),
        Size::from((icon, icon)),
    );
    let colour = Rgba::hexa(0x1C1C1E, 0.75);
    match slider {
        Slider::Display => sun(canvas, box_, colour),
        Slider::Sound => speaker(canvas, box_, colour),
    }
}

/// A tick, centred vertically on `at`.
fn tick(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, size: f32, colour: Rgba) {
    let (x, y) = (at.x as f32, at.y as f32);
    let thickness = (size * 0.28).max(1.2);
    canvas.stroke_line(x, y + size * 0.1, x + size * 0.4, y + size * 0.55, thickness, colour);
    canvas.stroke_line(x + size * 0.4, y + size * 0.55, x + size * 1.1, y - size * 0.6, thickness, colour);
}

/// A crescent, for Do Not Disturb.
fn moon(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let size = box_.size.w.min(box_.size.h) as f32;
    let cx = box_.loc.x as f32 + box_.size.w as f32 / 2.0;
    let cy = box_.loc.y as f32 + box_.size.h as f32 / 2.0;
    canvas.stroke_arc(
        cx + size * 0.08,
        cy,
        size * 0.36,
        std::f32::consts::FRAC_PI_2 * 1.1,
        std::f32::consts::PI * 1.25,
        (size * 0.2).max(1.0),
        colour,
    );
}

/// A disc half filled, for the appearance switch.
fn half_disc(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let size = box_.size.w.min(box_.size.h) as f32;
    let cx = box_.loc.x as f32 + box_.size.w as f32 / 2.0;
    let cy = box_.loc.y as f32 + box_.size.h as f32 / 2.0;
    let radius = size * 0.34;
    canvas.stroke_circle(cx, cy, radius, (size * 0.14).max(1.0), colour);
    canvas.stroke_arc(
        cx,
        cy,
        radius * 0.55,
        std::f32::consts::PI,
        std::f32::consts::PI,
        radius * 1.1,
        colour,
    );
}

/// A sun, for the brightness slider.
fn sun(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let size = box_.size.w.min(box_.size.h) as f32;
    let cx = box_.loc.x as f32 + box_.size.w as f32 / 2.0;
    let cy = box_.loc.y as f32 + box_.size.h as f32 / 2.0;
    canvas.fill_circle(cx, cy, size * 0.22, colour);
    let thickness = (size * 0.09).max(1.0);
    for step in 0..8 {
        let angle = step as f32 * std::f32::consts::FRAC_PI_4;
        let (sin, cos) = angle.sin_cos();
        canvas.stroke_line(
            cx + cos * size * 0.33,
            cy + sin * size * 0.33,
            cx + cos * size * 0.47,
            cy + sin * size * 0.47,
            thickness,
            colour,
        );
    }
}

/// A speaker, for the volume slider.
///
/// Three parts, and they must not run into one another: a square body, a
/// cone flaring out of it, and two arcs for the sound coming off the mouth
/// of the cone. The arcs used to be centred *inside* the cone — radius
/// 0.26 about a point at 0.46, on a cone reaching 0.50 — so the first one
/// was drawn straight through the solid shape and the whole glyph read as
/// one blob with a notch in it rather than as a speaker.
///
/// Now the arcs are struck about the mouth of the cone and start outside
/// it, so there is always clear space between the body and the sound.
fn speaker(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let size = box_.size.w.min(box_.size.h) as f32;
    let x = box_.loc.x as f32;
    let y = box_.loc.y as f32 + box_.size.h as f32 / 2.0;

    // Body and cone as one shape: the join between them is not a line
    // anybody should be able to see. The body is about as wide as it is
    // tall — a tall narrow one reads as a flag on a pole rather than as a
    // speaker.
    let mouth = 0.56;
    canvas.fill_polygon(
        &[
            (x + size * 0.08, y - size * 0.14),
            (x + size * 0.34, y - size * 0.14),
            (x + size * mouth, y - size * 0.32),
            (x + size * mouth, y + size * 0.32),
            (x + size * 0.34, y + size * 0.14),
            (x + size * 0.08, y + size * 0.14),
        ],
        colour,
    );

    // Two arcs struck about the mouth of the cone, so they start where the
    // solid shape ends and there is clear air between the two.
    //
    // `stroke_arc` measures clockwise from twelve o'clock, so east — which
    // is where the sound goes — is a quarter turn round, not zero. Centring
    // the sweep on zero puts the arcs on top of the speaker, which is
    // exactly what this glyph used to do.
    let thickness = (size * 0.085).max(1.0);
    let spread = std::f32::consts::FRAC_PI_2 * 1.05;
    let east = std::f32::consts::FRAC_PI_2;
    for radius in [0.10, 0.21] {
        canvas.stroke_arc(
            x + size * mouth,
            y,
            size * radius,
            east - spread / 2.0,
            spread,
            thickness,
            colour,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bt::{Bluetooth, Device, Kind};

    fn device(name: &str, connected: bool, battery: Option<u8>) -> Device {
        Device {
            id: format!("/org/bluez/hci0/dev_{name}"),
            name: name.to_owned(),
            kind: Kind::Headphones,
            paired: true,
            trusted: true,
            connected,
            battery,
        }
    }

    fn radio(devices: Vec<Device>) -> Bluetooth {
        Bluetooth {
            available: true,
            powered: true,
            discovering: false,
            devices,
            message: None,
        }
    }

    /// The index a row carries has to index the *device list*, not the
    /// row list. Row zero is the on/off switch, so an action built from
    /// the row's own position connects you to the device above the one
    /// you clicked — and the last row disconnects nothing at all.
    #[test]
    fn a_device_row_points_at_the_device_it_names() {
        let radio = radio(vec![
            device("Speakers", true, None),
            device("Keyboard", false, None),
            device("Mouse", false, None),
        ]);
        let rows = bluetooth_menu(&radio);

        for (index, expected) in radio.devices.iter().enumerate() {
            let row = rows
                .iter()
                .find(|row| row.label == expected.name)
                .unwrap_or_else(|| panic!("no row for {}", expected.name));
            let picked = match row.action {
                Action::ConnectDevice(i) | Action::DisconnectDevice(i) => i as usize,
                other => panic!("{} carries {other:?}", expected.name),
            };
            assert_eq!(picked, index, "the row for {} picks the wrong device", expected.name);
            assert_eq!(
                radio.device(picked).map(|d| d.name.as_str()),
                Some(expected.name.as_str())
            );
        }
    }

    /// Clicking what you are already using disconnects it; clicking
    /// anything else connects it.
    #[test]
    fn the_row_does_the_opposite_of_what_is_already_true() {
        let rows = bluetooth_menu(&radio(vec![
            device("Speakers", true, None),
            device("Keyboard", false, None),
        ]));
        let action = |name: &str| rows.iter().find(|r| r.label == name).unwrap().action;
        assert!(matches!(action("Speakers"), Action::DisconnectDevice(0)));
        assert!(matches!(action("Keyboard"), Action::ConnectDevice(1)));
        assert!(rows.iter().find(|r| r.label == "Speakers").unwrap().checked);
        assert!(!rows.iter().find(|r| r.label == "Keyboard").unwrap().checked);
    }

    /// A charge is worth more than the word "Connected", which the tick
    /// already says. Only one of the two is ever shown.
    #[test]
    fn the_detail_column_says_the_more_useful_of_the_two_things() {
        let rows = bluetooth_menu(&radio(vec![
            device("With battery", true, Some(72)),
            device("Without", true, None),
            device("Idle", false, None),
        ]));
        let detail = |name: &str| {
            rows.iter()
                .find(|r| r.label == name)
                .unwrap()
                .detail
                .clone()
        };
        assert_eq!(detail("With battery"), "72%");
        assert_eq!(detail("Without"), "Connected");
        assert_eq!(detail("Idle"), "", "a paired device at rest needs no caption");
    }

    /// With the radio off there is nothing to list, and the menu must not
    /// pretend otherwise by showing stale devices.
    #[test]
    fn a_radio_that_is_off_lists_nothing() {
        let mut radio = radio(vec![device("Speakers", true, None)]);
        radio.powered = false;
        let rows = bluetooth_menu(&radio);
        assert!(
            !rows.iter().any(|row| row.label == "Speakers"),
            "the menu listed a device while the radio was off"
        );
        assert_eq!(rows[0].label, "Bluetooth: Off");
        assert!(!rows[0].checked);
    }

    /// "No devices" and "no Bluetooth at all" are different problems, and
    /// a menu that shows an empty list for both tells you nothing.
    #[test]
    fn no_adapter_says_so_rather_than_showing_an_empty_list() {
        let bluetooth = Bluetooth {
            available: false,
            message: Some("BlueZ will not talk to this user".to_owned()),
            ..Bluetooth::default()
        };
        let rows = bluetooth_menu(&bluetooth);
        assert!(rows
            .iter()
            .any(|row| row.label.contains("will not talk") && !row.enabled));

        let silent = Bluetooth::default();
        let rows = bluetooth_menu(&silent);
        assert!(rows.iter().any(|row| row.label == "No Bluetooth adapter"));
    }

    /// However the menu ends up, the way out of it is the last row.
    #[test]
    fn every_version_of_the_menu_ends_at_settings() {
        let versions = [
            Bluetooth::default(),
            Bluetooth { available: true, ..Bluetooth::default() },
            radio(vec![]),
            radio(vec![device("Speakers", true, Some(50))]),
        ];
        for bluetooth in versions {
            let rows = bluetooth_menu(&bluetooth);
            let last = rows.last().expect("an empty menu");
            assert_eq!(last.label, "Bluetooth Settings…");
            assert_eq!(last.action, Action::OpenBluetoothSettings);
            assert!(last.enabled);
        }
    }

    /// Renders the Bluetooth menu large, for a person to look at.
    ///
    /// Offline on purpose: it paints a made-up device list rather than the
    /// real one, so that looking at the menu never starts a discovery scan
    /// on the machine running the tests. Discovery competes for airtime
    /// with anything playing over a Bluetooth headset.
    /// A menu row's type has to suit the highlight behind it.
    ///
    /// The bar's own 13-pixel text in a 24-pixel row left the word
    /// floating in the middle of its pill with air above and below.
    /// This fixes the proportion rather than the numbers, so the menu
    /// still scales with the bar but cannot drift back to a label
    /// swimming in its own highlight.
    ///
    /// The band has an upper end as well as a lower one. Type that
    /// fills its highlight too completely stops matching the bar and
    /// the Dock around it, which is the other way this goes wrong.
    /// Nothing a Control Centre tile draws may be wider than the
    /// tile.
    ///
    /// The sheet is a fixed width while the labels are set from the
    /// bar's text size, so raising that size pushed "Do Not Disturb"
    /// straight across the tile beside it. Both halves are checked:
    /// the names the Centre actually uses have to fit on their own,
    /// and a name far too long for any tile has to come back cut
    /// rather than drawn over the neighbour.
    #[test]
    fn nothing_a_control_centre_tile_draws_is_wider_than_the_tile() {
        let Some(mut font) = bitui_draw::text::Font::discover(None) else {
            eprintln!("no font; skipping");
            return;
        };
        let centre = centre();
        for bar_height in [20, 24, 28, 36, 48, 64] {
            let shape = Shape::new(&Metrics::new(bar_height, 0));
            let layout = centre_layout(&shape, &centre);
            let size = shape.text as f32;
            for (tile, switch) in layout.tiles.iter().zip(Switch::ORDER.iter()) {
                let (_, room) = tile_text_room(&shape, tile);
                assert!(room > 0, "a {bar_height}px bar leaves a tile no room for text");

                // The real label, untouched, at its own size.
                let name = switch.name();
                assert!(
                    font.measure(name, size) <= room,
                    "at a {bar_height}px bar \"{name}\" needs {} px in {room}",
                    font.measure(name, size),
                );

                // And a label no tile could ever hold.
                let absurd = "Do Not Disturb Until Tomorrow Afternoon";
                let cut = super::super::paint::fit(&mut font, absurd, size, room);
                assert!(
                    font.measure(&cut, size) <= room,
                    "at a {bar_height}px bar an over-long label came back at {} px in {room}",
                    font.measure(&cut, size),
                );
                assert!(cut.ends_with('…'), "an over-long label should say it was cut");
            }
        }
    }

    /// A menu that grows after it is placed still has to be on the
    /// screen.
    ///
    /// `place` clamps at open time, but the content is rebuilt every
    /// frame and can grow — a window list gains a window — so the
    /// same clamp has to hold afterwards. This checks the arithmetic
    /// that `refresh_popover` applies.
    #[test]
    fn a_menu_that_grows_stays_on_its_screen() {
        let shape = shape();
        let screen = Rectangle::new(Point::from((0, 0)), Size::from((1280, 800)));
        let anchor = Rectangle::new(Point::from((1180, 0)), Size::from((80, 28)));

        // Placed narrow, against the right-hand end of the bar.
        let narrow = Size::from((160, 200));
        let placed = place(&shape, screen, anchor, narrow, true);
        assert!(placed.loc.x + narrow.w <= screen.size.w);

        // Now it grows. The clamp `refresh_popover` applies.
        let wide: Size<i32, Logical> = Size::from((420, 200));
        let gap = shape.padding;
        let furthest = (screen.loc.x + screen.size.w - wide.w - gap).max(screen.loc.x + gap);
        let x = placed.loc.x.clamp(screen.loc.x + gap, furthest);
        assert!(
            x + wide.w <= screen.size.w,
            "a grown menu reached {} on an {}px screen",
            x + wide.w,
            screen.size.w,
        );

        // And a menu wider than the screen starts at the near edge
        // rather than off it.
        let huge: Size<i32, Logical> = Size::from((2000, 200));
        let furthest = (screen.loc.x + screen.size.w - huge.w - gap).max(screen.loc.x + gap);
        let x = placed.loc.x.clamp(screen.loc.x + gap, furthest);
        assert_eq!(x, screen.loc.x + gap);
    }

    #[test]
    fn menu_text_fills_its_highlight() {
        for bar_height in [20, 24, 28, 36, 48, 64] {
            let shape = Shape::new(&Metrics::new(bar_height, 0));
            let ratio = shape.text as f32 / shape.row_height as f32;
            assert!(
                (0.58..=0.78).contains(&ratio),
                "at a {bar_height}px bar the menu sets {}px text in a {}px row ({ratio:.2})",
                shape.text,
                shape.row_height,
            );
            // And the row still has to be a comfortable target.
            assert!(
                shape.row_height >= shape.text + 6,
                "a {}px row is too tight for {}px text",
                shape.row_height,
                shape.text,
            );
        }
    }

    #[test]
    fn the_bluetooth_menu_renders_for_review() {
        let Some(mut body) = crate::shell::draw::text::Font::discover(None) else {
            eprintln!("no system font; skipping the review render");
            return;
        };
        let mut strong = crate::shell::draw::text::Font::discover_strong(None);

        let bluetooth = Bluetooth {
            available: true,
            powered: true,
            discovering: true,
            devices: vec![
                Device { kind: Kind::Speaker, ..device("EDIFIER CX7", true, Some(72)) },
                Device { kind: Kind::Keyboard, ..device("MX Keys", false, None) },
                Device { kind: Kind::Mouse, ..device("MX Master 3S", false, None) },
                Device {
                    paired: false,
                    trusted: false,
                    ..device("Someone's Galaxy Buds", false, None)
                },
            ],
            message: None,
        };
        let rows = bluetooth_menu(&bluetooth);

        let shape = shape();
        let mut fonts = Fonts {
            body: Some(&mut body),
            strong: strong.as_mut(),
        };
        let width = menu_width(&shape, &rows, &mut fonts);
        let height = menu_height(&shape, &rows);
        let appearance = Appearance {
            width,
            height,
            content: Content::Menu(rows),
            hovered: Some(2),
            pressed: None,
            on_dark: true,
            fade: STEPS,
        };

        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            paint(&mut canvas, &shape, &appearance, &mut fonts);
        }
        bitui_draw::canvas::dump_reference_image("bluetooth-menu", &data, width, height);
    }

    /// The Control Centre, for a person to look at. Its sheet is a
    /// fixed width while its labels are set from the bar's text size,
    /// so this is where a change to that size shows up as clipping.
    #[test]
    fn the_control_centre_renders_for_review() {
        let Some(mut body) = bitui_draw::text::Font::discover(None) else {
            eprintln!("no font; skipping the review render");
            return;
        };
        let mut strong = bitui_draw::text::Font::discover_strong(None);
        let shape = shape();
        let centre = centre();
        let layout = centre_layout(&shape, &centre);
        let width = shape.centre_width;
        let height = layout.height;
        let appearance = Appearance {
            width,
            height,
            content: Content::Centre(centre),
            hovered: None,
            pressed: None,
            on_dark: true,
            fade: STEPS,
        };
        let mut fonts = Fonts {
            body: Some(&mut body),
            strong: strong.as_mut(),
        };
        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            paint(&mut canvas, &shape, &appearance, &mut fonts);
        }
        bitui_draw::canvas::dump_reference_image("control-centre", &data, width, height);
    }

    /// The speaker points right, and its sound comes out of the cone.
    ///
    /// `stroke_arc` measures clockwise from twelve, so a sweep centred on
    /// zero puts the arcs directly *above* the speaker. That is what the
    /// glyph did: it read as a flag on a pole with a scribble over it. A
    /// speaker is a wide glyph, not a tall one, and that one measurement
    /// catches the mistake.
    #[test]
    fn the_speaker_faces_right_rather_than_up() {
        let side = 96;
        let mut data = vec![0u8; (side * side * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            speaker(
                &mut canvas,
                Rectangle::new(Point::from((8, 8)), Size::from((side - 16, side - 16))),
                Rgba::new(1.0, 1.0, 1.0, 1.0),
            );
        }
        let canvas = Canvas::new(&mut data, side, side).unwrap();
        let painted: Vec<(i32, i32)> = (0..side)
            .flat_map(|y| (0..side).map(move |x| (x, y)))
            .filter(|(x, y)| canvas.pixel(*x, *y).is_some_and(|p| p.a > 0.5))
            .collect();
        assert!(!painted.is_empty(), "nothing was drawn at all");

        let left = painted.iter().map(|(x, _)| *x).min().unwrap();
        let right = painted.iter().map(|(x, _)| *x).max().unwrap();
        let top = painted.iter().map(|(_, y)| *y).min().unwrap();
        let bottom = painted.iter().map(|(_, y)| *y).max().unwrap();
        assert!(
            right - left > bottom - top,
            "the speaker is {}x{}: taller than it is wide, so the sound is \
             coming out of the top of it",
            right - left,
            bottom - top
        );

        // And it is symmetric about its own middle, as a speaker seen from
        // the side has to be.
        //
        // Measured against the axis the glyph was drawn about — the middle
        // of the box it was given — rather than the middle of what came
        // out. Halving the painted extents in whole pixels lands half a row
        // off centre, and one row of a glyph this size is fifty pixels of
        // apparent lopsidedness that is not there.
        let axis = 8 + (side - 16) / 2;
        let above = painted.iter().filter(|(_, y)| *y < axis).count();
        let below = painted.iter().filter(|(_, y)| *y >= axis).count();
        // A proportional bound, not an absolute one: neither the polygon
        // fill nor the arcs rasterise to an exact mirror across a
        // half-pixel boundary, and a handful of pixels either way on a
        // glyph of well over a thousand is the rasteriser, not the shape.
        let apart = (above as i32 - below as i32).abs();
        let total = (above + below) as i32;
        assert!(
            apart * 50 <= total,
            "lopsided: {above} above, {below} below the axis"
        );
    }

    /// Renders the speaker large, for a person to look at.
    #[test]
    fn the_speaker_renders_for_review() {
        let side = 96;
        let mut data = vec![0u8; (side * side * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            speaker(
                &mut canvas,
                Rectangle::new(Point::from((8, 8)), Size::from((side - 16, side - 16))),
                Rgba::new(1.0, 1.0, 1.0, 1.0),
            );
        }
        bitui_draw::canvas::dump_reference_image("glyph-speaker", &data, side, side);
    }

    fn shape() -> Shape {
        Shape::new(&Metrics::new(28, 0))
    }

    fn centre() -> Centre {
        Centre {
            wifi: Some(true),
            bluetooth: Some(false),
            do_not_disturb: false,
            dark: true,
            brightness: Some(0.5),
            volume: Some(0.25),
            battery: Some(Battery {
                percent: 80,
                charging: true,
                full: false,
            }),
        }
    }

    #[test]
    fn every_row_in_a_menu_can_be_hit_and_nothing_else_is() {
        let rows = system_menu(Appearances::Light, &Shortcuts::default());
        let shape = shape();
        let appearance = Appearance {
            width: 240,
            height: menu_height(&shape, &rows),
            content: Content::Menu(rows.clone()),
            hovered: None,
            pressed: None,
            fade: STEPS,
            on_dark: true,
        };
        for (index, rect) in menu_rows(&shape, 240, &rows).iter().enumerate() {
            let middle = Point::from((
                rect.loc.x as f64 + rect.size.w as f64 / 2.0,
                rect.loc.y as f64 + rect.size.h as f64 / 2.0,
            ));
            assert_eq!(hit(&shape, &appearance, middle), Hit::Row(index));
        }
        // The gap a divider leaves is not a row.
        let divider_row = rows.iter().position(|row| row.divider).unwrap();
        let rect = menu_rows(&shape, 240, &rows)[divider_row];
        let in_the_gap = Point::from((
            rect.loc.x as f64 + 4.0,
            (rect.loc.y + rect.size.h) as f64 + shape.divider as f64 / 2.0,
        ));
        assert_eq!(hit(&shape, &appearance, in_the_gap), Hit::Surface);
    }

    #[test]
    fn a_menu_is_exactly_as_tall_as_its_rows() {
        let shape = shape();
        let rows = system_menu(Appearances::Dark, &Shortcuts::default());
        let places = menu_rows(&shape, 200, &rows);
        let last = places.last().unwrap();
        assert_eq!(
            menu_height(&shape, &rows),
            last.loc.y + last.size.h + shape.padding,
            "a menu with space left under the last row has a dead strip in it"
        );
    }

    #[test]
    fn the_appearance_row_in_force_is_the_one_ticked() {
        let dark = system_menu(Appearances::Dark, &Shortcuts::default());
        let light = system_menu(Appearances::Light, &Shortcuts::default());
        let ticked = |rows: &[Row]| {
            rows.iter()
                .filter(|row| row.checked)
                .map(|row| row.label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ticked(&dark), vec!["Dark Appearance"]);
        assert_eq!(ticked(&light), vec!["Light Appearance"]);
        let auto = system_menu(Appearances::Automatic, &Shortcuts::default());
        assert_eq!(ticked(&auto), vec!["Automatic Appearance"]);
    }

    #[test]
    fn the_window_menu_ticks_the_window_in_front() {
        let windows = vec![
            (1, "Ghostty".to_owned(), false),
            (2, "Files".to_owned(), true),
        ];
        let rows = window_menu(&windows, &Shortcuts::default());
        let files = rows.iter().find(|row| row.label == "Files").unwrap();
        assert!(files.checked);
        assert_eq!(files.action, Action::Activate(2));
        assert!(!rows.iter().find(|row| row.label == "Ghostty").unwrap().checked);
    }

    #[test]
    fn an_application_with_no_window_still_gets_a_menu() {
        // The bar always has an application title in it, so its menu must
        // always open — and say why there is nothing in it.
        let rows = app_menu("BitUI", false, &Shortcuts::default());
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].enabled);
    }

    #[test]
    fn the_control_centres_tiles_and_sliders_are_where_it_says_they_are() {
        let shape = shape();
        let centre = centre();
        let layout = centre_layout(&shape, &centre);
        assert_eq!(layout.tiles.len(), 4);
        assert_eq!(layout.sliders.len(), 2);
        // Two columns, two rows, no overlaps, all inside the sheet.
        for (i, a) in layout.tiles.iter().enumerate() {
            assert!(a.loc.x >= 0 && a.loc.y >= 0);
            assert!(a.loc.y + a.size.h <= layout.height);
            for b in &layout.tiles[i + 1..] {
                assert!(a.intersection(*b).is_none(), "{a:?} overlaps {b:?}");
            }
        }
        let appearance = Appearance {
            width: shape.centre_width,
            height: layout.height,
            content: Content::Centre(centre),
            hovered: None,
            pressed: None,
            fade: STEPS,
            on_dark: true,
        };
        for (index, rect) in layout.tiles.iter().enumerate() {
            let middle = Point::from((
                rect.loc.x as f64 + rect.size.w as f64 / 2.0,
                rect.loc.y as f64 + rect.size.h as f64 / 2.0,
            ));
            assert_eq!(hit(&shape, &appearance, middle), Hit::Switch(index));
        }
    }

    #[test]
    fn a_slider_reaches_both_ends() {
        let shape = shape();
        let centre = centre();
        let layout = centre_layout(&shape, &centre);
        let (slider, track) = layout.sliders[0];
        let appearance = Appearance {
            width: shape.centre_width,
            height: layout.height,
            content: Content::Centre(centre),
            hovered: None,
            pressed: None,
            fade: STEPS,
            on_dark: true,
        };
        let at = |x: i32| {
            hit(
                &shape,
                &appearance,
                Point::from((x as f64, track.loc.y as f64 + track.size.h as f64 / 2.0)),
            )
        };
        assert_eq!(at(track.loc.x), Hit::Slider(slider, 0.0));
        // The last pixel of the track, not one past it: a rectangle does not
        // contain its own right edge.
        assert_eq!(
            at(track.loc.x + track.size.w - 1),
            Hit::Slider(slider, 1.0)
        );
        match at(track.loc.x + track.size.w / 2) {
            Hit::Slider(_, fraction) => {
                assert!((fraction - 0.5).abs() < 0.05, "middle was {fraction}")
            }
            other => panic!("the middle of the track hit {other:?}"),
        }
    }

    #[test]
    fn a_machine_with_no_backlight_gets_no_brightness_slider() {
        let shape = shape();
        let mut centre = centre();
        centre.brightness = None;
        let layout = centre_layout(&shape, &centre);
        assert_eq!(layout.sliders.len(), 1);
        assert_eq!(layout.sliders[0].0, Slider::Sound);
    }

    #[test]
    fn a_popover_is_kept_on_the_screen() {
        let shape = shape();
        let output = Rectangle::new(Point::from((0, 0)), Size::from((1920, 1080)));
        let size = Size::from((300, 400));
        // Hanging from an item at the right-hand end of the bar.
        let anchor = Rectangle::new(Point::from((1880, 0)), Size::from((30, 28)));
        let placed = place(&shape, output, anchor, size, true);
        assert!(placed.loc.x >= 0);
        assert!(placed.loc.x + placed.size.w <= 1920);
        assert_eq!(placed.loc.y, 28 + shape.padding, "it must hang from the bar");
        // ...and from one at the left.
        let anchor = Rectangle::new(Point::from((6, 0)), Size::from((30, 28)));
        let placed = place(&shape, output, anchor, size, false);
        assert_eq!(placed.loc.x, 6, "a menu lines up with the title it opens from");
    }

    #[test]
    fn the_appearance_tile_switches_to_the_other_one() {
        let mut centre = centre();
        centre.dark = true;
        assert_eq!(
            centre.action(Switch::Appearance),
            Action::Appearance { dark: false }
        );
        centre.dark = false;
        assert_eq!(
            centre.action(Switch::Appearance),
            Action::Appearance { dark: true }
        );
    }
}
