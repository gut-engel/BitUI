//! The menu bar and the Dock — drawn by the compositor, not by a client.
//!
//! * [`layout`] — where everything is, and what a point hits (pure, tested)
//! * [`paint`] — the two panels, drawn
//! * [`glyph`] — the status icons, drawn rather than themed
//! * [`status`] — the clock, the battery and the radios, read from the kernel
//!
//! # Why they are not a separate process
//!
//! Because they are not an application. The menu bar is where every
//! application's menus live (ARCHITECTURE.md §3) and the Dock is the window
//! list: both are parts of the desktop itself, and a desktop whose menu bar
//! can crash, be covered, be imitated, or arrive a second and a half after
//! the first window is not one desktop but two programs that usually agree.
//!
//! Drawing them here also settles three things that a client shell has to
//! negotiate and can get wrong: they are always in front of applications and
//! never in front of the compositor's own dialog; the strip they occupy is
//! taken out of the window zone by the same code that places windows; and
//! the window controls' notch can rise *into* the bar, because the thing
//! that paints the notch and the thing that paints the bar are the same
//! thing (see [`BitUiState::docks_notch`]).
//!
//! It costs a megabyte of pixel buffers and no processes at all, against
//! sixty megabytes of budget for a toolkit shell (ARCHITECTURE.md §11).

pub mod autohide;
pub mod apps;
pub mod clock;
pub mod backdrop;
pub mod glyph;
pub mod launcher;
pub mod mixer;
pub mod layout;
pub mod paint;
pub mod popover;
pub mod scroll;
pub mod status;

use std::time::Instant;

use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Logical, Point, Rectangle, Size};

use self::layout::{Item, Metrics, Module, Placed};
use self::paint::{BarAppearance, Cell, DockAppearance, DockItem, Fonts, Tile};
use self::apps::{Apps, IconCache};
use self::popover::{Action, Appearance, Centre, Content, Hit, Shape, Slider, Switch};
use self::status::Status;

/// What Settings calls itself, so the compositor can find its window.
pub const SETTINGS_APP_ID: &str = "org.bitui.Settings";

/// Where the Settings binary is.
///
/// Beside the compositor's own executable first: that is where a
/// development build and an unpackaged install both put it, and it is the
/// copy that matches this compositor. `PATH` otherwise, for a packaged
/// install where the two live in the same `bin` anyway.
/// Where a sibling BitUI program is, preferring the one beside this
/// binary so a build tree runs its own rather than one installed earlier.
fn sibling_binary(name: &str) -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_owned())
}

pub const TERMINAL_APP_ID: &str = "org.bitui.Terminal";

pub fn terminal_binary() -> String {
    sibling_binary("bitui-terminal")
}

pub fn greeter_binary() -> String {
    sibling_binary("bitui-greeter")
}

pub fn settings_binary() -> String {
    const NAME: &str = "bitui-settings";
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(NAME)))
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| NAME.to_owned())
}

/// How many pixels of a touchpad swipe make one notch of a wheel.
///
/// Chosen so a comfortable one-finger flick turns about one page of the
/// launcher, rather than all of them.
pub const PIXELS_PER_NOTCH: f32 = 40.0;

/// How long a menu takes to fade in.
pub const MENU_TIME: std::time::Duration = std::time::Duration::from_millis(110);

/// How long the Dock takes to swell under the pointer, and to settle again.
pub const MAGNIFY_TIME: std::time::Duration = std::time::Duration::from_millis(120);

/// How long the launcher takes to come up, and to go away again.
///
/// Both the same, and both short: this is a surface that covers everything,
/// so an animation long enough to admire is an animation in the way.
pub const OPEN_TIME: std::time::Duration = std::time::Duration::from_millis(170);

/// A key typed at the launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherKey {
    Close,
    Launch,
    Backspace,
    Text(char),
    /// Next or previous page.
    Page(i32),
}
use crate::shell::painted::Painted;
use crate::state::BitUiState;

/// What a point on the panels hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PanelHit {
    /// A menu title or a status reading.
    Bar(Item),
    /// The bar, but not one of its items.
    BarSurface,
    /// A tile in the Dock: a window, or Launchpad.
    Dock(DockItem),
    /// A row, tile or slider in an open menu or the Control Centre.
    Popover(Hit),
    /// The launcher: an application's tile, or the space around them.
    Launcher(Option<usize>),
    /// The Dock's pill, but not a tile.
    DockSurface,
}

/// A menu or the Control Centre, open under the item it came from.
pub struct Open {
    /// Which bar item it hangs from, so pressing that item again closes it.
    pub anchor: Item,
    pub rect: Rectangle<i32, Logical>,
    pub appearance: Appearance,
    pub surface: Painted<Appearance>,
    /// The slider the pointer has hold of, if any: a drag that started on a
    /// slider keeps it until the button comes up, wherever the pointer goes.
    pub dragging: Option<Slider>,
    /// 0 to 1 as it fades in.
    pub fade: f32,
}

/// The grid of installed applications, while it is on screen.
pub struct OpenLauncher {
    pub query: String,
    pub page: usize,
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
    pub rect: Rectangle<i32, Logical>,
    pub appearance: launcher::Appearance,
    pub surface: Painted<launcher::Appearance>,
    /// 0 to 1: the fade and lift as it opens, and backwards as it closes.
    pub fade: f32,
    /// Set while it is on its way out, so the same animation runs both
    /// ways and the grid is not simply whipped off the screen.
    pub closing: bool,
}

/// The menu bar and the Dock, and everything they are drawn from.
/// The panels on one screen.
///
/// One of these per screen that shows a menu bar or a Dock, which is what
/// `appearance.menu_bar` and `appearance.dock` decide. The geometry, the
/// painted surfaces and the frosted backdrops are all per screen because
/// they are all properties of the screen: two monitors of different widths
/// need two differently-sized bars, and the scene behind each one is its own.
///
/// What is *not* here is anything to do with the pointer or with what is
/// open. There is one pointer and one open menu on a desktop however many
/// screens it has, so hover, press, the popover and the launcher stay on
/// [`Panels`] itself.
pub struct Strip {
    /// The connector name of the screen these belong to (`eDP-1`), which is
    /// how a strip is matched to an output across a hotplug.
    pub output: String,
    /// Where the bar is, in global coordinates. Empty when this screen has
    /// no bar.
    pub bar_rect: Rectangle<i32, Logical>,
    pub bar_items: Vec<Placed<Item>>,
    pub bar_surface: Painted<BarAppearance>,
    /// Where the Dock is, or `None` when this screen has no Dock or there
    /// are no windows to show in it.
    pub dock_rect: Option<Rectangle<i32, Logical>>,
    pub dock_items: Vec<Placed<DockItem>>,
    pub dock_surface: Painted<DockAppearance>,
    /// Where the pointer is along the Dock, as a fractional tile index, and
    /// how far the magnification has come in. Separate so that the Dock
    /// swells and settles rather than snapping the moment the pointer
    /// crosses its edge.
    pub dock_pointer: Option<f32>,
    pub dock_magnify: f32,
    /// The blurred image of what is behind each panel on this screen
    /// (`backend::backdrop`).
    pub bar_backdrop: Option<backdrop::Backdrop>,
    pub dock_backdrop: Option<backdrop::Backdrop>,
    /// When this screen's glass was last re-read. Per screen, because one
    /// timer for the whole desktop would have two screens taking it in
    /// turns and each one's glass updating at half the intended rate.
    pub last_backdrop: Option<Instant>,
    /// Whether this screen shows each panel at all.
    pub has_bar: bool,
    pub has_dock: bool,
    /// How far out of the way the Dock is, when it hides itself.
    pub dock_hiding: autohide::Hiding,
}

impl Strip {
    fn new(output: String) -> Self {
        Self {
            output,
            bar_rect: Rectangle::default(),
            bar_items: Vec::new(),
            bar_surface: Painted::new(),
            dock_rect: None,
            dock_items: Vec::new(),
            dock_surface: Painted::new(),
            dock_pointer: None,
            dock_magnify: 0.0,
            bar_backdrop: None,
            dock_backdrop: None,
            last_backdrop: None,
            has_bar: false,
            has_dock: false,
            dock_hiding: autohide::Hiding::default(),
        }
    }

    /// Repaint both surfaces next time round, whatever their keys say.
    pub fn invalidate(&mut self) {
        self.bar_surface.invalidate();
        self.dock_surface.invalidate();
    }
}

pub struct Panels {
    pub metrics: Metrics,
    pub status: Status,

    /// The panels, one entry per screen that has any.
    pub strips: Vec<Strip>,

    /// Changes whenever any backdrop is re-read: the panels' appearance keys
    /// carry it, which is how a new backdrop reaches the screen and how an
    /// unchanged one costs nothing (`backend::backdrop`).
    pub backdrop_generation: u32,

    /// Where the pointer last was, in global coordinates.
    ///
    /// A hiding Dock has to know whether the pointer is at the bottom of
    /// the screen on a frame where it has not moved — the pointer resting
    /// still in the strip is exactly the gesture — so its position has to
    /// be remembered rather than only reacted to.
    pub pointer: Option<Point<f64, Logical>>,

    /// There is one pointer, so there is one hovered and one pressed item,
    /// whichever screen they are on.
    pub bar_hovered: Option<Item>,
    pub bar_pressed: Option<Item>,
    pub dock_hovered: Option<DockItem>,
    pub dock_pressed: Option<DockItem>,

    /// The menu or Control Centre that is open, if any.
    pub open: Option<Open>,
    /// Do Not Disturb, which is BitUI's own switch rather than a reading:
    /// nothing else on the machine knows about it yet (notifications are
    /// M5), so this is where it lives.
    pub do_not_disturb: bool,
    /// The shape of a popover, derived once from the bar's metrics.
    pub shape: Shape,

    /// The applications index, and their icons, and the grid when it is up.
    pub apps: Apps,
    pub icons: IconCache,
    pub launcher: Option<OpenLauncher>,
    /// Gathers a touchpad's fine scroll deltas into whole notches.
    pub wheel: scroll::Wheel,
}

impl std::fmt::Debug for Panels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Panels")
            .field(
                "strips",
                &self
                    .strips
                    .iter()
                    .map(|strip| (strip.output.as_str(), strip.bar_rect, strip.dock_rect))
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Panels {
    /// What the scene behind the menu bar says, for Automatic appearance.
    ///
    /// Read off the first screen that has a bar. Appearance is one decision
    /// for the whole desktop — a light menu bar on one monitor and a dark one
    /// on the next would be two desktops — so one screen has to speak for all
    /// of them, and the first is the stable choice.
    pub fn bar_reads_dark(&self) -> Option<bool> {
        self.strips
            .iter()
            .find(|strip| strip.has_bar)
            .and_then(|strip| backdrop::Glassware::reads_dark(strip.bar_backdrop.as_ref()))
    }

    /// The panels on a named screen.
    pub fn strip(&self, output: &str) -> Option<&Strip> {
        self.strips.iter().find(|strip| strip.output == output)
    }

    pub fn strip_mut(&mut self, output: &str) -> Option<&mut Strip> {
        self.strips.iter_mut().find(|strip| strip.output == output)
    }

    /// Repaint every screen's panels next time round.
    pub fn invalidate(&mut self) {
        for strip in &mut self.strips {
            strip.invalidate();
        }
    }

    pub fn new(bar_height: i32, font_size: i32) -> Self {
        let metrics = Metrics::new(bar_height, font_size);
        Self {
            metrics,
            status: Status::new(),
            strips: Vec::new(),
            backdrop_generation: 0,
            pointer: None,
            bar_hovered: None,
            bar_pressed: None,
            dock_hovered: None,
            dock_pressed: None,
            open: None,
            do_not_disturb: false,
            shape: Shape::new(&metrics),
            apps: Apps::default(),
            icons: IconCache::default(),
            launcher: None,
            wheel: scroll::Wheel::default(),
        }
    }

    /// What is under a point, panels being in front of every window.
    pub fn hit(&self, point: Point<f64, Logical>) -> Option<PanelHit> {
        // The launcher is over the whole screen, so while it is up every
        // point on the desktop is its own.
        if let Some(launcher) = self.launcher.as_ref().filter(|l| !l.closing) {
            let local = point - launcher.rect.loc.to_f64();
            return Some(PanelHit::Launcher(
                launcher
                    .appearance
                    .grid
                    .cell_at(local, launcher.appearance.tiles.len()),
            ));
        }
        if let Some(open) = self.open.as_ref() {
            if open.rect.to_f64().contains(point) {
                return Some(PanelHit::Popover(popover::hit(
                    &self.shape,
                    &open.appearance,
                    point - open.rect.loc.to_f64(),
                )));
            }
        }
        // Whichever screen the point is on. The rectangles are in global
        // coordinates and screens do not overlap, so at most one can match.
        for strip in &self.strips {
            if strip
                .dock_rect
                .is_some_and(|rect| rect.to_f64().contains(point))
            {
                return Some(
                    layout::item_at(&strip.dock_items, point)
                        .map(PanelHit::Dock)
                        .unwrap_or(PanelHit::DockSurface),
                );
            }
            if strip.bar_rect.to_f64().contains(point) {
                return Some(
                    layout::item_at(&strip.bar_items, point)
                        .map(PanelHit::Bar)
                        .unwrap_or(PanelHit::BarSurface),
                );
            }
        }
        None
    }
}

impl BitUiState {
    /// Is the desktop dark? The one answer everything BitUI draws uses.
    pub fn desktop_is_dark(&self) -> bool {
        self.config
            .appearance
            .is_dark(self.panels.bar_reads_dark())
    }

    /// How much of an output the panels keep for themselves: the bar's strip
    /// at the top, and the Dock's at the bottom.
    ///
    /// Taken out of the window zone by the same code that honours a layer
    /// surface's exclusive zone, so a window can no more be placed under the
    /// menu bar than under a panel of its own.
    /// Only on the screens that actually have them. Reserving the bar's
    /// strip on every screen while drawing the bar on one leaves a dead
    /// band along the top of the others: no bar, and no window allowed
    /// there either.
    pub fn panel_insets(&self, output: &Output) -> (i32, i32) {
        if !self.config.appearance.panels {
            return (0, 0);
        }
        // Before the first frame no strip exists yet, and a window mapped in
        // that gap would be placed under a bar that is about to appear. The
        // settings say what each screen is going to have, so they are asked
        // directly rather than waiting for `sync_strips`.
        let name = output.name();
        let (has_bar, has_dock) = match self.panels.strip(&name) {
            Some(strip) => (strip.has_bar, strip.has_dock),
            None => self.panels_for(&name),
        };

        let top = if has_bar {
            self.panels.metrics.bar_height
        } else {
            0
        };
        // The Dock only takes its strip when there is something in it —
        // and a Dock that hides itself claims nothing at all, which is
        // the point of hiding it: the windows get the screen back.
        let bottom = if has_dock
            && !self.config.appearance.dock_autohide
            && !self.dock_tiles(output).is_empty()
        {
            self.panels.metrics.dock_zone()
        } else {
            0
        };
        (top, bottom)
    }

    /// Advance each screen's Dock hiding to `now`.
    ///
    /// Returns whether anything moved, which is what tells the backend
    /// another frame is wanted. A Dock at rest — fully out or fully away
    /// — costs one comparison per screen and asks for nothing.
    pub fn refresh_dock_hiding(&mut self, now: std::time::Instant) -> bool {
        let settings = self.config.appearance.dock_hiding();
        let pointer = self.panels.pointer;

        // Each screen's own rectangle, gathered first: the loop below
        // needs `&mut self.panels` and these need `&self.space`.
        let screens: Vec<(String, Option<Rectangle<i32, Logical>>)> = self
            .space
            .outputs()
            .map(|output| (output.name(), self.space.output_geometry(output)))
            .collect();

        let mut moved = false;
        for strip in &mut self.panels.strips {
            let Some((_, Some(screen))) = screens.iter().find(|(name, _)| *name == strip.output)
            else {
                continue;
            };
            let state = autohide::pointer_state(
                pointer,
                *screen,
                strip.dock_rect,
                strip.dock_hiding.visible(),
                &settings,
            );
            moved |= strip.dock_hiding.update(now, state, &settings);
        }
        moved
    }

    /// Which panels a named screen should show, from the settings alone.
    ///
    /// The same decision [`Self::sync_strips`] makes, in a form that can be
    /// asked before any strip exists.
    fn panels_for(&self, name: &str) -> (bool, bool) {
        use crate::shell::outputs::shows_on;
        if !self.config.appearance.panels {
            return (false, false);
        }
        let names: Vec<String> = self.space.outputs().map(|output| output.name()).collect();
        let primary = crate::shell::outputs::primary(&names, &self.config.outputs);
        let active = self.active_output().map(|output| output.name());
        let (primary, active) = (primary.as_deref(), active.as_deref());
        (
            shows_on(self.config.appearance.menu_bar, name, primary, active),
            shows_on(self.config.appearance.dock, name, primary, active),
        )
    }

    /// The windows the Dock shows, oldest first so that tiles do not jump
    /// about as focus moves.
    fn dock_tiles(&self, _output: &Output) -> Vec<Window> {
        let mut windows: Vec<Window> = self
            .space
            .elements()
            .chain(self.minimized.iter())
            .cloned()
            .collect();
        windows.sort_by_key(|window| self.window_id(window));
        windows
    }

    /// Repaint the panels if anything about them changed, ready for
    /// rendering. Cheap when nothing has: one comparison each.
    pub fn refresh_panels(&mut self, now: Instant) {
        if !self.config.appearance.panels {
            return;
        }
        let elapsed = now.saturating_duration_since(self.last_panel_frame);
        self.last_panel_frame = now;
        // Which screens show what, before anything is painted: a strip is
        // created for each screen that has a panel and dropped for each that
        // no longer does, so a screen unplugged or a setting changed takes
        // effect on the next frame rather than leaving a bar behind.
        self.sync_strips();
        if self.panels.strips.is_empty() {
            return;
        }
        // The Control Centre's own readings are only taken while it is
        // open; see `status::Status::refresh`.
        let detailed = matches!(
            self.panels.open.as_ref().map(|open| open.anchor),
            Some(Item::Status(Module::Controls))
        );
        self.panels.status.refresh(now, detailed);
        // The volume is the one reading that costs a process, so it is asked
        // for on the mixer thread rather than taken here, and only while the
        // Control Centre is actually showing it.
        if detailed {
            if let Some(mixer) = self.mixer.as_ref() {
                mixer.poll(now);
            }
        }

        // Automatic appearance can change under the desktop's feet — a dark
        // window moving under the bar is enough — so the palette everything
        // else paints with is kept in step here rather than only when
        // somebody throws the switch.
        let dark = self.desktop_is_dark();
        if dark != self.palette_is_dark {
            self.apply_appearance(dark);
        }

        let screens: Vec<(Output, Rectangle<i32, Logical>)> = self
            .panels
            .strips
            .iter()
            .filter_map(|strip| {
                let output = self
                    .space
                    .outputs()
                    .find(|output| output.name() == strip.output)?
                    .clone();
                let geometry = self.space.output_geometry(&output)?;
                Some((output, geometry))
            })
            .collect();

        for (output, geometry) in &screens {
            self.refresh_bar(output, *geometry);
            self.refresh_dock(output, *geometry, elapsed);
        }
        self.refresh_popover(elapsed);
        self.refresh_launcher(elapsed);
    }

    /// Bring the set of strips into line with the screens and the settings.
    ///
    /// Adds a strip for a screen that should have panels and has none, drops
    /// one for a screen that is gone or has been switched off, and records
    /// which of the two panels each screen shows. A strip that already exists
    /// keeps its painted surfaces, so re-running this every frame costs two
    /// comparisons per screen and no repaints.
    fn sync_strips(&mut self) {
        if !self.config.appearance.panels {
            self.panels.strips.clear();
            return;
        }

        let names: Vec<String> = self.space.outputs().map(|output| output.name()).collect();
        // One decision per screen, taken once: `panels_for` is the same rule
        // `panel_insets` uses, so the strip that is drawn and the strip that
        // is reserved out of the window zone can never disagree.
        let wanted: Vec<(String, bool, bool)> = names
            .iter()
            .map(|name| {
                let (bar, dock) = self.panels_for(name);
                (name.clone(), bar, dock)
            })
            .collect();

        // Drop strips for screens that are gone or now show nothing.
        self.panels.strips.retain(|strip| {
            wanted
                .iter()
                .any(|(name, bar, dock)| *name == strip.output && (*bar || *dock))
        });

        for (name, has_bar, has_dock) in &wanted {
            let (has_bar, has_dock) = (*has_bar, *has_dock);
            if !has_bar && !has_dock {
                continue;
            }
            match self.panels.strip_mut(name) {
                Some(strip) => {
                    if strip.has_bar != has_bar || strip.has_dock != has_dock {
                        strip.has_bar = has_bar;
                        strip.has_dock = has_dock;
                        strip.invalidate();
                    }
                }
                None => {
                    let mut strip = Strip::new(name.clone());
                    strip.has_bar = has_bar;
                    strip.has_dock = has_dock;
                    self.panels.strips.push(strip);
                }
            }
        }

        // Name order, so the first strip is a stable choice for the things
        // that need one screen to speak for the desktop.
        self.panels.strips.sort_by(|a, b| a.output.cmp(&b.output));
    }

    fn refresh_bar(&mut self, output: &Output, geometry: Rectangle<i32, Logical>) {
        let name = output.name();
        if !self
            .panels
            .strip(&name)
            .is_some_and(|strip| strip.has_bar)
        {
            // This screen shows no menu bar. Clear anything a previous
            // setting left on it, so the strip does not keep rendering.
            if let Some(strip) = self.panels.strip_mut(&name) {
                strip.bar_rect = Rectangle::default();
                strip.bar_items.clear();
            }
            return;
        }
        let metrics = self.panels.metrics;
        let palette = self.palette;
        // One decision for the whole desktop: the appearance setting, with
        // Automatic resolved against what is behind the bar.
        let on_dark = self.desktop_is_dark();
        let readings = self.panels.status.readings.clone();

        // The bar spans the output's top edge, and starts to the right of a
        // docked notch: with a window zoomed, the window controls rise into
        // this strip and the bar gets out of their way.
        let bar = Rectangle::new(
            geometry.loc,
            Size::from((geometry.size.w, metrics.bar_height)),
        );
        let left_inset = self
            .docked_notch()
            .map(|(_, notch)| notch.loc.x - geometry.loc.x + notch.size.w)
            .unwrap_or(0);

        let application = self
            .focused_window()
            .map(|window| self.application_title(&window))
            .unwrap_or_else(|| "BitUI".to_owned());

        let text_for = |item: Item| -> String {
            match item {
                Item::App => application.clone(),
                Item::Windows => "Window".to_owned(),
                // The date was being worked out every tick and thrown
                // away: the setting changed it, nothing showed it.
                Item::Status(Module::Clock) => {
                    clock::bar_text(&readings.date, &readings.time)
                }
                Item::Status(Module::Battery) => readings
                    .battery
                    .map(|battery| format!("{}%", battery.percent))
                    .unwrap_or_default(),
                _ => String::new(),
            }
        };

        // Only the modules whose readings this machine actually has.
        let right: Vec<Item> = Module::ORDER
            .into_iter()
            .filter(|module| match module {
                Module::Battery => readings.battery.is_some(),
                Module::Wifi => readings.wifi.is_some(),
                Module::Bluetooth => readings.bluetooth.is_some(),
                Module::Clock | Module::Controls => true,
            })
            .map(Item::Status)
            .collect();
        let left = [Item::Mark, Item::App, Item::Windows];

        let mut body = self.font.take();
        let mut strong = self.font_strong.take();
        let mut fonts = Fonts {
            body: body.as_mut(),
            strong: strong.as_mut(),
        };

        let items = layout::lay_out_bar(&metrics, bar, left_inset, &left, &right, |item| {
            paint::content_width(item, &text_for(item), &metrics, &mut fonts)
        });

        let appearance = BarAppearance {
            width: bar.size.w,
            height: bar.size.h,
            left_inset,
            cells: items
                .iter()
                .map(|placed| Cell {
                    item: placed.item,
                    // Bar-local: the bar is repainted when its contents
                    // change, not when the output it is on moves.
                    rect: Rectangle::new(
                        placed.rect.loc - bar.loc,
                        placed.rect.size,
                    ),
                    text: text_for(placed.item),
                    strong: placed.item == Item::App,
                })
                .collect(),
            hovered: self.panels.bar_hovered,
            pressed: self.panels.bar_pressed,
            battery: readings.battery,
            wifi: readings.wifi,
            bluetooth: readings.bluetooth,
            on_dark,
            backdrop: self.panels.backdrop_generation,
        };

        if let Some(strip) = self.panels.strip_mut(&name) {
            let glass = strip.bar_backdrop.take();
            strip.bar_surface.ensure(
                bar.size.w,
                bar.size.h,
                &appearance,
                |canvas| {
                    paint::paint_bar(
                        canvas,
                        &metrics,
                        &palette,
                        &appearance,
                        glass.as_ref(),
                        &mut fonts,
                    )
                },
            );
            strip.bar_backdrop = glass;
            strip.bar_rect = bar;
            strip.bar_items = items;
        }

        self.font = body;
        self.font_strong = strong;
    }

    fn refresh_dock(
        &mut self,
        output: &Output,
        geometry: Rectangle<i32, Logical>,
        elapsed: std::time::Duration,
    ) {
        let name = output.name();
        if !self
            .panels
            .strip(&name)
            .is_some_and(|strip| strip.has_dock)
        {
            if let Some(strip) = self.panels.strip_mut(&name) {
                strip.dock_rect = None;
                strip.dock_items.clear();
                strip.dock_pointer = None;
                strip.dock_magnify = 0.0;
            }
            return;
        }
        let metrics = self.panels.metrics;
        let on_dark = self.desktop_is_dark();

        let windows = self.dock_tiles(output);
        let focused = self.focused_window();

        // The applications index is what turns a window's app id into the
        // icon its author drew. It is read lazily and kept for a minute, so
        // this costs a directory scan now and then rather than every frame.
        self.panels.apps.refresh(std::time::Instant::now());

        // Launchpad first, then one tile for each window, which is the
        // order the Dock has had for twenty years.
        let mut tiles: Vec<Tile> = vec![Tile {
            item: DockItem::Launchpad,
            builtin: None,
            icon: None,
            letter: String::new(),
            hue: 0,
            focused: false,
            minimized: false,
            lift: 0,
        }];
        tiles.extend(windows.iter().map(|window| {
            let name = self.application_title(window);
            let app_id = self.application_name(window);
            Tile {
                item: DockItem::Window(self.window_id(window)),
                builtin: match app_id.as_str() {
                    TERMINAL_APP_ID => Some(paint::Builtin::Terminal),
                    SETTINGS_APP_ID => Some(paint::Builtin::Settings),
                    _ => None,
                },
                icon: self
                    .panels
                    .apps
                    .icon_for_window(&app_id)
                    .map(|icon| icon.to_owned()),
                letter: name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_owned()),
                hue: paint::hue_for(&app_id),
                focused: focused.as_ref() == Some(window),
                minimized: self.minimized.contains(window),
                lift: 0,
            }
        }));

        // Magnification eases in while the pointer is over the Dock and out
        // again when it leaves, so that a pointer crossing the Dock on its
        // way somewhere else does not make it jump.
        let dock_pointer = self.panels.strip(&name).and_then(|strip| strip.dock_pointer);
        let wanted = if dock_pointer.is_some() { 1.0 } else { 0.0 };
        let magnify = super::controls::approach(
            self.panels
                .strip(&name)
                .map(|strip| strip.dock_magnify)
                .unwrap_or(0.0),
            wanted,
            elapsed,
            MAGNIFY_TIME,
        );
        if let Some(strip) = self.panels.strip_mut(&name) {
            strip.dock_magnify = magnify;
        }
        let lifts = layout::lifts(tiles.len(), dock_pointer, magnify);
        for (tile, lift) in tiles.iter_mut().zip(lifts) {
            tile.lift = lift;
        }

        let Some(dock) = layout::dock_rect(&metrics, geometry, tiles.len()) else {
            if let Some(strip) = self.panels.strip_mut(&name) {
                strip.dock_rect = None;
                strip.dock_items.clear();
            }
            return;
        };

        let headroom = metrics.magnify_headroom();
        let appearance = DockAppearance {
            width: dock.size.w,
            height: dock.size.h + headroom,
            headroom,
            tiles,
            hovered: self.panels.dock_hovered,
            pressed: self.panels.dock_pressed,
            on_dark,
            backdrop: self.panels.backdrop_generation,
        };

        let mut body = self.font.take();
        let mut strong = self.font_strong.take();
        let mut fonts = Fonts {
            body: body.as_mut(),
            strong: strong.as_mut(),
        };
        let mut icons = std::mem::take(&mut self.panels.icons);
        let items = layout::lay_out_dock(
            &metrics,
            dock,
            &appearance
                .tiles
                .iter()
                .map(|tile| tile.item)
                .collect::<Vec<_>>(),
        );
        if let Some(strip) = self.panels.strip_mut(&name) {
            let glass = strip.dock_backdrop.take();
            strip.dock_surface.ensure(
                appearance.width,
                appearance.height,
                &appearance,
                |canvas| {
                    paint::paint_dock(
                        canvas,
                        &metrics,
                        &appearance,
                        glass.as_ref(),
                        &mut icons,
                        &mut fonts,
                    )
                },
            );
            strip.dock_backdrop = glass;
            strip.dock_items = items;
            // Slid down by however much of it is hidden. Moving the
            // rectangle rather than only what is painted means the
            // hit-testing, the magnification and the glass behind it all
            // follow without each having to know about hiding: a Dock
            // that is off the bottom of the screen cannot be clicked
            // because it is not there, not because of a second rule
            // saying so.
            let hidden = 1.0 - strip.dock_hiding.shown();
            let dock = if hidden > 0.0 {
                let travel = dock.size.h + metrics.dock_margin;
                let mut slid = dock;
                slid.loc.y += (travel as f32 * hidden).round() as i32;
                slid
            } else {
                dock
            };
            strip.dock_rect = Some(dock);
        }
        self.panels.icons = icons;
        self.font = body;
        self.font_strong = strong;
    }

    /// A name for the application behind a window, for the menu bar: its own
    /// name if it has published one, and something honest if it has not.
    ///
    /// The last part of a reverse-domain app id, capitalised, is as close as
    /// a window gets to the application's name until it publishes a menu
    /// that carries one (ROADMAP M3).
    pub fn application_title(&self, window: &Window) -> String {
        let id = self.application_name(window);
        let tail = id.rsplit('.').next().unwrap_or(&id);
        let mut characters = tail.chars();
        match characters.next() {
            Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
            None => "BitUI".to_owned(),
        }
    }

    /// What the pointer is over, panels first.
    pub fn panel_under(&self, point: Point<f64, Logical>) -> Option<PanelHit> {
        if !self.config.appearance.panels {
            return None;
        }
        self.panels.hit(point)
    }

    /// Update the panels' hover state. Returns whether the pointer is over
    /// a panel, in which case no client may have it.
    pub fn update_panel_hover(&mut self, point: Point<f64, Logical>) -> bool {
        if self.launcher_open() {
            let hovered = match self.panel_under(point) {
                Some(PanelHit::Launcher(index)) => index,
                _ => None,
            };
            if let Some(launcher) = self.panels.launcher.as_mut() {
                launcher.hovered = hovered;
            }
            return true;
        }
        // A slider the pointer has hold of keeps it, wherever the pointer
        // has gone: letting go because the drag wandered off the track is
        // the worst thing a slider does.
        if let Some(slider) = self.panels.open.as_ref().and_then(|open| open.dragging) {
            let local = point - self.panels.open.as_ref().unwrap().rect.loc.to_f64();
            if let Some(fraction) = self.slider_fraction(slider, local) {
                self.set_slider(slider, fraction);
            }
            return true;
        }

        let hit = self.panel_under(point);

        // With a menu open, moving along the bar moves the menu with the
        // pointer, as every menu bar does.
        if let (Some(PanelHit::Bar(item)), true) = (hit, self.popover_open()) {
            let open_anchor = self.panels.open.as_ref().map(|open| open.anchor);
            if open_anchor != Some(item) && self.popover_content(item).is_some() {
                self.open_popover(item);
            }
        }

        let (bar, dock) = match hit {
            Some(PanelHit::Bar(item)) => (Some(item), None),
            Some(PanelHit::Dock(item)) => (None, Some(item)),
            _ => (None, None),
        };
        self.panels.bar_hovered = bar;
        self.panels.dock_hovered = dock;
        let metrics = self.panels.metrics;
        self.panels.pointer = Some(point);
        for strip in &mut self.panels.strips {
            strip.dock_pointer = strip
                .dock_rect
                .and_then(|rect| layout::pointer_tile(&metrics, rect, point));
        }

        let over = match hit {
            Some(PanelHit::Popover(hit)) => index_of(hit),
            _ => None,
        };
        if let Some(open) = self.panels.open.as_mut() {
            open.appearance.hovered = over;
        }
        hit.is_some()
    }

    /// A scroll over one of BitUI's own surfaces.
    ///
    /// Returns whether the shell took it. When it did, the scroll must not
    /// also go to a client: the shell's surfaces are in front of every
    /// window, and a scroll over an open menu used to reach the document
    /// behind it.
    pub fn shell_scroll(&mut self, vertical: f64, horizontal: f64, v120: Option<f64>) -> bool {
        let hit = self.panel_under(self.pointer_location);
        if hit.is_none() {
            // Gathering a touchpad's drizzle only makes sense while the
            // pointer stays over the thing being scrolled.
            self.panels.wheel.reset();
            return false;
        }

        // A wheel reports in 120ths of a notch and says so; a touchpad
        // reports pixels and does not. Both are gathered up, so half a
        // notch of either does nothing rather than everything.
        let notches = match v120 {
            Some(discrete) if discrete != 0.0 => self.panels.wheel.feed(discrete as f32, 120.0),
            _ => {
                // Sideways counts too: a tilt wheel, or a touchpad swiped
                // at an angle, should not be silently dropped.
                let delta = if vertical != 0.0 { vertical } else { horizontal };
                self.panels.wheel.feed(delta as f32, PIXELS_PER_NOTCH)
            }
        };

        match scroll::action(hit, notches) {
            scroll::Scroll::Pass => false,
            scroll::Scroll::Swallow => true,
            scroll::Scroll::Page(delta) => {
                self.turn_launcher_page(delta);
                true
            }
            scroll::Scroll::Slide(slider, delta) => {
                let now = self.slider_value(slider).unwrap_or(0.5);
                self.set_slider(slider, (now + delta).clamp(0.0, 1.0));
                true
            }
        }
    }

    /// What a slider reads right now.
    fn slider_value(&self, slider: Slider) -> Option<f32> {
        match slider {
            Slider::Display => self.panels.status.readings.brightness,
            Slider::Sound => self.panels.status.readings.volume,
        }
    }

    /// Where a point is along a slider's track, if the Control Centre is
    /// open and has that slider.
    fn slider_fraction(&self, slider: Slider, local: Point<f64, Logical>) -> Option<f32> {
        let open = self.panels.open.as_ref()?;
        let Content::Centre(centre) = &open.appearance.content else {
            return None;
        };
        let layout = popover::centre_layout(&self.panels.shape, centre);
        let track = layout
            .sliders
            .iter()
            .find(|(kind, _)| *kind == slider)
            .map(|(_, rect)| *rect)?;
        Some(popover::fraction_along(track, local.x))
    }

    /// Move a slider, and tell the machine about it.
    fn set_slider(&mut self, slider: Slider, fraction: f32) {
        match slider {
            Slider::Display => {
                self.panels.status.readings.brightness = Some(fraction);
                if let Err(err) = status::set_brightness(fraction) {
                    tracing::warn!("could not set the brightness: {err}");
                }
            }
            Slider::Sound => {
                // The knob follows the pointer immediately; the machine
                // catches up on the mixer thread. Doing it the other way
                // round — set the volume, then draw what came back — is
                // what made the slider lag behind the finger.
                self.panels.status.readings.volume = Some(fraction);
                if let Some(mixer) = self.mixer.as_ref() {
                    mixer.set(fraction);
                }
            }
        }
    }

    /// A press on a panel. Returns whether BitUI consumed it.
    pub fn on_panel_press(&mut self, point: Point<f64, Logical>) -> bool {
        if self.launcher_open() {
            let pressed = match self.panel_under(point) {
                Some(PanelHit::Launcher(index)) => index,
                _ => None,
            };
            if let Some(launcher) = self.panels.launcher.as_mut() {
                launcher.pressed = pressed;
            }
            return true;
        }
        // A press anywhere but in an open popover closes it, and the press
        // is spent on the closing — as on macOS, where dismissing a menu
        // does not also click what was under it.
        if self.popover_open() {
            let inside = self
                .panels
                .open
                .as_ref()
                .is_some_and(|open| open.rect.to_f64().contains(point));
            if !inside {
                let on_its_own_title = matches!(
                    self.panel_under(point),
                    Some(PanelHit::Bar(item)) if self.panels.open.as_ref().is_some_and(|o| o.anchor == item)
                );
                self.close_popover();
                // ...except a press on the title the menu came from, which
                // has just closed it and must not open it again.
                let _ = on_its_own_title;
                return true;
            }
        }

        match self.panel_under(point) {
            Some(PanelHit::Popover(hit)) => {
                let local = point
                    - self
                        .panels
                        .open
                        .as_ref()
                        .map(|open| open.rect.loc.to_f64())
                        .unwrap_or_default();
                if let Hit::Slider(slider, fraction) = hit {
                    // A slider jumps to where it was pressed and then
                    // follows the pointer.
                    self.set_slider(slider, fraction);
                    if let Some(open) = self.panels.open.as_mut() {
                        open.dragging = Some(slider);
                    }
                    return true;
                }
                let _ = local;
                if let Some(open) = self.panels.open.as_mut() {
                    open.appearance.pressed = index_of(hit);
                }
                true
            }
            other => self.on_panel_press_item(other),
        }
    }

    fn on_panel_press_item(&mut self, hit: Option<PanelHit>) -> bool {
        match hit {
            Some(PanelHit::Bar(item)) => {
                self.panels.bar_pressed = Some(item);
                true
            }
            Some(PanelHit::Dock(item)) => {
                self.panels.dock_pressed = Some(item);
                true
            }
            // A press on the bar or the Dock but not on anything in them is
            // still BitUI's: it must not fall through to the window behind.
            Some(_) => true,
            None => false,
        }
    }

    /// A release on a panel, which is where its items act: press and release
    /// on the same thing, as everywhere else in BitUI.
    ///
    /// Only a release that follows a press on a panel is the panels' to
    /// consume. A release that happens to land on the bar after a press on a
    /// window control belongs to that control, which would otherwise stay
    /// pressed for good.
    pub fn on_panel_release(&mut self, point: Point<f64, Logical>) -> bool {
        if self.launcher_open() {
            let pressed = self
                .panels
                .launcher
                .as_mut()
                .and_then(|launcher| launcher.pressed.take());
            match (pressed, self.panel_under(point)) {
                // Pressed and released on the same application: start it.
                (Some(pressed), Some(PanelHit::Launcher(Some(index)))) if pressed == index => {
                    self.launch_indexed(index)
                }
                // A click on the space between the icons closes the grid,
                // as clicking past any full-screen thing does.
                (None, Some(PanelHit::Launcher(None))) => self.hide_applications(),
                _ => {}
            }
            return true;
        }
        // A slider drag ends wherever the pointer is.
        if self.panels.open.as_ref().is_some_and(|open| open.dragging.is_some()) {
            if let Some(mixer) = self.mixer.as_ref() {
                mixer.released();
            }
            if let Some(open) = self.panels.open.as_mut() {
                open.dragging = None;
            }
            return true;
        }

        let pressed_popover = self
            .panels
            .open
            .as_mut()
            .and_then(|open| open.appearance.pressed.take());
        if let Some(pressed) = pressed_popover {
            if let Some(PanelHit::Popover(hit)) = self.panel_under(point) {
                if index_of(hit) == Some(pressed) {
                    self.activate_popover(hit);
                }
            }
            return true;
        }

        let pressed_bar = self.panels.bar_pressed.take();
        let pressed_dock = self.panels.dock_pressed.take();
        if pressed_bar.is_none() && pressed_dock.is_none() {
            return false;
        }
        match self.panel_under(point) {
            Some(PanelHit::Bar(item)) if pressed_bar == Some(item) => {
                self.activate_bar_item(item)
            }
            Some(PanelHit::Dock(item)) if pressed_dock == Some(item) => {
                self.activate_dock_tile(item)
            }
            // Pressed on one thing, released on another, or dragged off the
            // panel entirely: nothing happens, but the release was still
            // part of a gesture that began on BitUI's own pixels.
            _ => {}
        }
        true
    }

    /// Press on a bar title: open its menu, or close it if it is the one
    /// already open. Pressing rather than releasing, because that is how a
    /// menu bar behaves — the menu is open by the time the button comes up,
    /// and a press-drag-release picks an item in one gesture.
    fn activate_bar_item(&mut self, item: Item) {
        if self.panels.open.as_ref().is_some_and(|open| open.anchor == item) {
            self.close_popover();
            return;
        }
        self.open_popover(item);
    }

    /// Open the grid of installed applications.
    ///
    /// The index is read here rather than at startup: a desktop that stats a
    /// thousand files before it will show you a window is a desktop that
    /// starts slowly for a feature most sessions never open.
    pub fn show_applications(&mut self) {
        self.close_popover();
        let Some(output) = self.active_output() else {
            return;
        };
        let Some(geometry) = self.space.output_geometry(&output) else {
            return;
        };
        self.panels.apps.refresh(Instant::now());

        let grid = launcher::Grid::for_screen(geometry.size, self.panels.metrics.bar_height);
        self.panels.launcher = Some(OpenLauncher {
            query: String::new(),
            page: 0,
            hovered: None,
            pressed: None,
            rect: geometry,
            appearance: launcher::Appearance {
                width: geometry.size.w,
                height: geometry.size.h,
                grid,
                tiles: Vec::new(),
                query: String::new(),
                page: 0,
                pages: 1,
                hovered: None,
                pressed: None,
                on_dark: self.desktop_is_dark(),
                fade: 0,
            },
            surface: Painted::new(),
            fade: 0.0,
            closing: false,
        });
    }

    /// Open Settings, on a page, as a process of its own.
    ///
    /// Settings is part of BitUI and ships with it, but it is not part of
    /// the compositor: it has text fields, a window, and a list of things
    /// that can go wrong, none of which may be able to take the desktop
    /// down with them. If it is already open it is raised rather than
    /// started twice, which is what every settings application does.
    pub fn open_settings(&mut self, page: &str) {
        let open = self
            .space
            .elements()
            .find(|window| self.application_name(window) == SETTINGS_APP_ID)
            .cloned();
        if let Some(window) = open {
            let serial = smithay::utils::SERIAL_COUNTER.next_serial();
            self.focus_window(&window, serial);
            return;
        }
        let program = settings_binary();
        self.spawn(&format!("{program} {page}"));
    }

    /// Open a terminal: a new window every time, because that is what
    /// asking for a terminal means. Tabs are the terminal's own business.
    pub fn open_terminal(&mut self) {
        self.spawn(&terminal_binary());
    }

    /// A new volume, from the mixer thread.
    ///
    /// Ignored while the Sound slider is being dragged: the user's finger is
    /// the authority then, and writing a reading over it is what made the
    /// knob jump backwards every couple of seconds.
    pub fn on_volume(&mut self, volume: f32) {
        let dragging_sound = self
            .panels
            .open
            .as_ref()
            .is_some_and(|open| open.dragging == Some(Slider::Sound));
        if dragging_sound {
            return;
        }
        if self.panels.status.readings.volume != Some(volume) {
            self.panels.status.readings.volume = Some(volume);
        }
    }

    /// A new picture of the radio, from the backend's thread.
    pub fn on_wifi(&mut self, wifi: crate::net::Wifi) {
        let was = std::mem::replace(&mut self.wifi, wifi);
        // The menu is rebuilt from scratch every frame, so nothing has to
        // be invalidated — but the bar's indicator is part of a repaint key
        // that does not know about any of this, so it is told.
        if was.powered != self.wifi.powered || was.connected() != self.wifi.connected() {
            for strip in &mut self.panels.strips {
                strip.bar_surface.invalidate();
            }
        }
    }

    /// A fresh snapshot from the Bluetooth backend.
    pub fn on_bluetooth(&mut self, bluetooth: crate::bt::Bluetooth) {
        let was = std::mem::replace(&mut self.bluetooth, bluetooth);
        // Same reasoning as `on_wifi`: the menu is rebuilt each frame, but
        // the bar's own indicator sits behind a repaint key that knows
        // nothing about any of this.
        let changed = was.powered != self.bluetooth.powered
            || was.connected().count() != self.bluetooth.connected().count();
        if changed {
            for strip in &mut self.panels.strips {
                strip.bar_surface.invalidate();
            }
        }
    }

    /// Ask the Bluetooth adapter for something, if there is one.
    pub fn bluetooth_command(&self, command: crate::bt::Command) {
        if let Some(radio) = self.bt_radio.as_ref() {
            radio.send(command);
        }
    }

    /// Send the backend a command, if there is a backend.
    pub fn send_radio(&self, command: crate::net::Command) {
        match self.radio.as_ref() {
            Some(radio) => radio.send(command),
            None => tracing::info!(?command, "no Wi-Fi backend is configured"),
        }
    }

    /// Turn the radio on or off.
    ///
    /// Through the backend when there is one — it knows about the device,
    /// where rfkill only knows about the switch — and through rfkill when
    /// there is not, so a machine with no Wi-Fi daemon can still turn its
    /// radio off.
    pub fn toggle_wifi(&mut self) {
        if self.radio.is_some() && self.wifi.available {
            self.send_radio(crate::net::Command::SetPowered(!self.wifi.powered));
            return;
        }
        self.set_radio(status::Radio::Wifi);
    }

    /// Turn the Bluetooth radio on or off.
    ///
    /// Falls back to the old indicator-only toggle when there is no
    /// backend, so the menu bar icon still does something on a machine
    /// with no BlueZ — exactly as the Wi-Fi one does.
    pub fn toggle_bluetooth(&mut self) {
        if self.bt_radio.is_some() && self.bluetooth.available {
            self.bluetooth_command(crate::bt::Command::SetPowered(!self.bluetooth.powered));
            return;
        }
        self.set_radio(status::Radio::Bluetooth);
    }

    /// Connect to, or drop, the device at this position in the list the
    /// menu last drew.
    fn connect_device(&mut self, index: usize, connect: bool) {
        let Some(device) = self.bluetooth.device(index) else {
            return;
        };
        let id = device.id.clone();
        let name = device.name.clone();
        tracing::info!(%name, connect, "Bluetooth");
        self.bluetooth_command(if connect {
            crate::bt::Command::Connect(id)
        } else {
            crate::bt::Command::Disconnect(id)
        });
    }

    /// Join the network at this position in the list the menu last drew.
    fn connect_network(&mut self, index: usize) {
        let Some(network) = self.wifi.network(index) else {
            return;
        };
        if network.connected {
            return; // already on it: a second click is not a reconnect
        }
        if !network.known && !matches!(network.security, crate::net::Security::Open) {
            // It needs a passphrase, and the compositor has no text field
            // and does not want one: Settings has, and it is a separate
            // process (see `net::iwd`).
            let name = network.name.clone();
            tracing::info!(%name, "that network needs a password; opening Settings");
            self.wifi.message =
                Some(format!("{name} needs a password. Opening Network settings…"));
            self.open_settings("network");
            return;
        }
        let id = network.id.clone();
        self.send_radio(crate::net::Command::Connect(id));
    }

    /// Is the launcher on screen, and not already on its way out?
    pub fn launcher_open(&self) -> bool {
        self.panels
            .launcher
            .as_ref()
            .is_some_and(|launcher| !launcher.closing)
    }

    /// Start closing the launcher. It stays on screen until its fade is
    /// finished, which is what `refresh_launcher` takes it off at the end of.
    pub fn hide_applications(&mut self) {
        if let Some(launcher) = self.panels.launcher.as_mut() {
            launcher.closing = true;
        }
    }

    /// A key typed while the launcher is up: it all goes into the search.
    ///
    /// Returns whether the launcher took it, which it does for everything
    /// except the keys that are not text — otherwise typing "e" into the
    /// search would also be a keybinding.
    pub fn launcher_key(&mut self, key: LauncherKey) -> bool {
        if !self.launcher_open() {
            return false;
        }
        match key {
            LauncherKey::Close => self.hide_applications(),
            LauncherKey::Launch => {
                // Enter starts the first thing the search found, which is
                // the whole point of being able to type at it.
                let first = self
                    .panels
                    .launcher
                    .as_ref()
                    .and_then(|launcher| launcher.appearance.tiles.first().map(|t| t.index));
                if let Some(index) = first {
                    self.launch_indexed(index);
                }
            }
            LauncherKey::Backspace => {
                if let Some(launcher) = self.panels.launcher.as_mut() {
                    launcher.query.pop();
                    launcher.page = 0;
                }
            }
            LauncherKey::Text(c) => {
                if let Some(launcher) = self.panels.launcher.as_mut() {
                    launcher.query.push(c);
                    launcher.page = 0;
                }
            }
            LauncherKey::Page(delta) => self.turn_launcher_page(delta),
        }
        true
    }

    /// Turn to the next or previous page, stopping at the ends.
    pub fn turn_launcher_page(&mut self, delta: i32) {
        let pages = self
            .panels
            .launcher
            .as_ref()
            .map_or(1, |launcher| launcher.appearance.pages);
        if let Some(launcher) = self.panels.launcher.as_mut() {
            let page = launcher.page as i32 + delta;
            launcher.page = page.clamp(0, pages as i32 - 1) as usize;
        }
    }

    /// Start the application at this position in the filtered list.
    fn launch_indexed(&mut self, index: usize) {
        let query = self
            .panels
            .launcher
            .as_ref()
            .map(|launcher| launcher.query.clone())
            .unwrap_or_default();
        let app = self
            .panels
            .apps
            .matching(&query)
            .get(index)
            .map(|app| (*app).clone());
        let Some(app) = app else { return };
        // Through the compositor's own launcher, which is what puts the
        // application in a scope of its own and tells it which Wayland
        // socket to connect to — a bare fork would inherit BitUI's, which
        // when running nested points at the *host* session.
        tracing::info!(app = %app.name, "launching");
        self.spawn(&app.command);
        self.hide_applications();
    }

    /// Start an application by its desktop entry id, for a
    /// `launch:` shortcut.
    ///
    /// Matched on the entry's file name, which is the stable thing: an
    /// application's displayed name is translated and changes between
    /// releases, and a shortcut that stops working because the person
    /// switched their locale would be a mystery to debug.
    pub fn launch_entry(&mut self, id: &str) -> Result<(), String> {
        // Both spellings, because a person writing the shortcut by hand
        // will write whichever they remember.
        let wanted = id.trim();
        let app = self
            .panels
            .apps
            .entries
            .iter()
            .find(|app| app.id == wanted || app.id.trim_end_matches(".desktop") == wanted)
            .cloned();
        let Some(app) = app else {
            return Err(format!("no application called {wanted} is installed"));
        };
        tracing::info!(app = %app.name, "launching from a shortcut");
        self.spawn(&app.command);
        Ok(())
    }

    /// Rebuild and repaint the launcher, and take it away once its closing
    /// animation has finished.
    fn refresh_launcher(&mut self, elapsed: std::time::Duration) {
        let Some(open) = self.panels.launcher.as_ref() else {
            return;
        };
        let wanted = if open.closing { 0.0 } else { 1.0 };
        let fade = super::controls::approach(open.fade, wanted, elapsed, OPEN_TIME);
        if open.closing && fade <= 0.0 {
            // Gone: the icons it decoded go with it, which is a megabyte
            // that nothing is looking at any more.
            self.panels.launcher = None;
            self.panels.icons.clear();
            return;
        }

        let on_dark = self.desktop_is_dark();
        let query = open.query.clone();
        let page = open.page;
        let grid = open.appearance.grid;
        let matching = self.panels.apps.matching(&query);
        let pages = grid.pages(matching.len());
        let page = page.min(pages.saturating_sub(1));
        let tiles = launcher::page_tiles(&matching, &grid, page);

        let hovered = open.hovered;
        let pressed = open.pressed;
        let appearance = launcher::Appearance {
            width: open.appearance.width,
            height: open.appearance.height,
            grid,
            tiles,
            query,
            page,
            pages,
            hovered,
            pressed,
            on_dark,
            fade: launcher::steps(fade),
        };

        let mut body = self.font.take();
        let mut strong = self.font_strong.take();
        let mut icons = std::mem::take(&mut self.panels.icons);
        let mut fonts = Fonts {
            body: body.as_mut(),
            strong: strong.as_mut(),
        };
        if let Some(open) = self.panels.launcher.as_mut() {
            open.fade = fade;
            open.page = page;
            open.appearance = appearance.clone();
            open.surface.ensure(
                appearance.width,
                appearance.height,
                &appearance,
                |canvas| launcher::paint(canvas, &appearance, &mut icons, &mut fonts),
            );
        }
        self.font = body;
        self.font_strong = strong;
        self.panels.icons = icons;
    }

    /// Is a menu or the Control Centre open?
    pub fn popover_open(&self) -> bool {
        self.panels.open.is_some()
    }

    /// Open the popover that belongs to a bar item. Items without one — the
    /// clock, the readings — close whatever is open instead.
    pub fn open_popover(&mut self, item: Item) {
        // Opening the Wi-Fi menu asks the radio to look around. `Command::Scan`
        // was implemented and handled but never actually sent, so the menu
        // showed whatever the last scan happened to find — and iwd only scans
        // on its own every few minutes. A list of the networks that were there
        // ten minutes ago is not a list of the networks that are there.
        if item == Item::Status(Module::Wifi) {
            self.send_radio(crate::net::Command::Scan);
        }
        // And opening the Bluetooth menu looks for devices, for the same
        // reason. Discovery is stopped again when the menu closes: it
        // costs power, and on 2.4GHz it is the same airtime anything
        // playing over Bluetooth audio is using.
        if item == Item::Status(Module::Bluetooth) {
            self.bluetooth_command(crate::bt::Command::Discover);
        }
        let Some(content) = self.popover_content(item) else {
            self.close_popover();
            return;
        };
        // The bar the pointer is at. With a menu bar on every screen the
        // same item exists on each of them, and a menu has to come down from
        // the one that was clicked rather than from whichever screen happens
        // to be first.
        let active = self.active_output().map(|output| output.name());
        let Some(strip) = active
            .as_deref()
            .and_then(|name| self.panels.strip(name))
            .filter(|strip| strip.has_bar)
            .or_else(|| self.panels.strips.iter().find(|strip| strip.has_bar))
        else {
            return;
        };
        let Some(anchor) = strip
            .bar_items
            .iter()
            .find(|placed| placed.item == item)
            .map(|placed| placed.rect)
        else {
            return;
        };
        let on_screen = strip.output.clone();
        let Some(output) = self
            .space
            .outputs()
            .find(|output| output.name() == on_screen)
            .cloned()
        else {
            return;
        };
        let Some(geometry) = self.space.output_geometry(&output) else {
            return;
        };

        let shape = self.panels.shape;
        let size = self.popover_size(&shape, &content);
        // The Control Centre hangs from the right-hand end of its button,
        // like every status popover on a macOS bar; a menu lines up with the
        // left edge of its title.
        let from_right = matches!(item, Item::Status(_));
        let rect = popover::place(&shape, geometry, anchor, size, from_right);

        self.panels.open = Some(Open {
            anchor: item,
            rect,
            appearance: Appearance {
                width: size.w,
                height: size.h,
                content,
                hovered: None,
                pressed: None,
                on_dark: self.desktop_is_dark(),
                fade: 0,
            },
            surface: Painted::new(),
            dragging: None,
            fade: 0.0,
        });
    }

    pub fn close_popover(&mut self) {
        // Discovery only runs while its menu is on screen. It costs power,
        // and on 2.4GHz it competes with whatever is already playing over
        // a Bluetooth headset.
        let was_bluetooth = self
            .panels
            .open
            .as_ref()
            .is_some_and(|open| open.anchor == Item::Status(Module::Bluetooth));
        self.panels.open = None;
        if was_bluetooth {
            self.bluetooth_command(crate::bt::Command::StopDiscovery);
        }
    }

    /// What a bar item opens, if anything.
    fn popover_content(&self, item: Item) -> Option<Content> {
        let appearance = match self.config.appearance.theme {
            crate::config::Theme::Light => popover::Appearances::Light,
            crate::config::Theme::Dark => popover::Appearances::Dark,
            crate::config::Theme::Auto => popover::Appearances::Automatic,
        };
        let shortcuts = self.menu_shortcuts();
        match item {
            Item::Mark => Some(Content::Menu(popover::system_menu(appearance, &shortcuts))),
            Item::App => {
                let focused = self.focused_window();
                let name = focused
                    .as_ref()
                    .map(|window| self.application_title(window))
                    .unwrap_or_else(|| "BitUI".to_owned());
                Some(Content::Menu(popover::app_menu(
                    &name,
                    focused.is_some(),
                    &shortcuts,
                )))
            }
            Item::Windows => {
                let focused = self.focused_window();
                let mut windows: Vec<(u32, String, bool)> = self
                    .space
                    .elements()
                    .chain(self.minimized.iter())
                    .map(|window| {
                        (
                            self.window_id(window),
                            self.window_title(window),
                            focused.as_ref() == Some(window),
                        )
                    })
                    .collect();
                windows.sort_by_key(|(id, _, _)| *id);
                Some(Content::Menu(popover::window_menu(&windows, &shortcuts)))
            }
            Item::Status(Module::Controls) => Some(Content::Centre(self.centre_model())),
            Item::Status(Module::Wifi) => Some(Content::Menu(popover::wifi_menu(&self.wifi))),
            Item::Status(Module::Bluetooth) => Some(Content::Menu(popover::bluetooth_menu(
                &self.bluetooth,
            ))),
            Item::Status(_) => None,
        }
    }

    /// The keys that are actually bound to the things the menus offer.
    fn menu_shortcuts(&self) -> popover::Shortcuts {
        use crate::input::bindings::Action as Bound;
        popover::Shortcuts {
            close: self.keymap.shortcut_for(&Bound::CloseWindow),
            minimize: self.keymap.shortcut_for(&Bound::MinimizeWindow),
            zoom: self.keymap.shortcut_for(&Bound::ZoomWindow),
            quit: self.keymap.shortcut_for(&Bound::Quit),
        }
    }

    /// Everything the Control Centre shows, read fresh.
    fn centre_model(&self) -> Centre {
        let readings = &self.panels.status.readings;
        Centre {
            wifi: readings.wifi,
            bluetooth: readings.bluetooth,
            do_not_disturb: self.panels.do_not_disturb,
            dark: self.desktop_is_dark(),
            brightness: readings.brightness,
            volume: readings.volume,
            battery: readings.battery,
        }
    }

    fn popover_size(&mut self, shape: &Shape, content: &Content) -> Size<i32, Logical> {
        match content {
            Content::Menu(rows) => {
                let mut body = self.font.take();
                let mut strong = self.font_strong.take();
                let mut fonts = Fonts {
                    body: body.as_mut(),
                    strong: strong.as_mut(),
                };
                let width = popover::menu_width(shape, rows, &mut fonts);
                self.font = body;
                self.font_strong = strong;
                Size::from((width, popover::menu_height(shape, rows)))
            }
            Content::Centre(centre) => {
                let layout = popover::centre_layout(shape, centre);
                Size::from((shape.centre_width, layout.height))
            }
        }
    }

    /// Rebuild and repaint the open popover, if its contents have moved on.
    fn refresh_popover(&mut self, elapsed: std::time::Duration) {
        let Some(anchor) = self.panels.open.as_ref().map(|open| open.anchor) else {
            return;
        };
        // The content is rebuilt every frame rather than cached: a menu that
        // shows the window list has to follow the window list, and the
        // Control Centre has to follow its own switches as they are thrown.
        let Some(content) = self.popover_content(anchor) else {
            self.close_popover();
            return;
        };
        let shape = self.panels.shape;
        let size = self.popover_size(&shape, &content);
        let on_dark = self.desktop_is_dark();
        // The screen this menu is on, so a menu that grows can be
        // kept on it.
        let screen = self
            .panels
            .open
            .as_ref()
            .map(|open| open.rect.loc)
            .and_then(|at| {
                self.space
                    .outputs()
                    .find_map(|output| {
                        self.space
                            .output_geometry(output)
                            .filter(|geometry| geometry.contains(at))
                    })
            });

        let mut body = self.font.take();
        let mut strong = self.font_strong.take();
        let mut fonts = Fonts {
            body: body.as_mut(),
            strong: strong.as_mut(),
        };
        if let Some(open) = self.panels.open.as_mut() {
            open.fade = super::controls::approach(open.fade, 1.0, elapsed, MENU_TIME);
            open.appearance.fade = popover::steps(open.fade);
            open.appearance.content = content;
            open.appearance.width = size.w;
            open.appearance.height = size.h;
            open.appearance.on_dark = on_dark;
            open.rect.size = size;
            // Re-clamped, not just resized. The content is rebuilt
            // every frame and can grow — a window list gains a
            // window, a network list gains a network — and a menu
            // that was placed on screen at its old width can hang off
            // the right edge at its new one.
            if let Some(screen) = screen {
                let gap = shape.padding;
                let furthest = (screen.loc.x + screen.size.w - size.w - gap)
                    .max(screen.loc.x + gap);
                open.rect.loc.x = open.rect.loc.x.clamp(screen.loc.x + gap, furthest);
            }
            let appearance = open.appearance.clone();
            open.surface.ensure(size.w, size.h, &appearance, |canvas| {
                popover::paint(canvas, &shape, &appearance, &mut fonts)
            });
        }
        self.font = body;
        self.font_strong = strong;
    }

    /// Carry out what a menu row or a Control Centre tile asks for.
    ///
    /// Every menu, the Dock's context menus to come, and the D-Bus interface
    /// all land here, so one action means one thing however it was asked
    /// for.
    pub fn act(&mut self, action: Action) {
        match action {
            Action::None => {}
            Action::Appearance { dark } => {
                let theme = if dark {
                    crate::config::Theme::Dark
                } else {
                    crate::config::Theme::Light
                };
                self.set_theme(theme);
            }
            Action::AutomaticAppearance => self.set_theme(crate::config::Theme::Auto),
            Action::ShowApplications => self.show_applications(),
            Action::ToggleDoNotDisturb => {
                self.panels.do_not_disturb = !self.panels.do_not_disturb;
                tracing::info!(on = self.panels.do_not_disturb, "do not disturb");
            }
            Action::ToggleWifi => self.toggle_wifi(),
            Action::ConnectNetwork(index) => self.connect_network(index as usize),
            Action::DisconnectNetwork => self.send_radio(crate::net::Command::Disconnect),
            Action::OpenSettings => self.open_settings("appearance"),
            Action::OpenTerminal => self.open_terminal(),
            Action::LockScreen => {
                if let Err(why) = self.lock_screen() {
                    tracing::error!("{why}");
                }
            }
            Action::OpenNetworkSettings => self.open_settings("network"),
            Action::ToggleBluetooth => self.toggle_bluetooth(),
            Action::OpenBluetoothMenu => {
                // The Control Centre makes way for the list, anchored
                // under the bar's own Bluetooth icon.
                self.close_popover();
                self.open_popover(Item::Status(Module::Bluetooth));
            }
            Action::ConnectDevice(index) => self.connect_device(index as usize, true),
            Action::DisconnectDevice(index) => self.connect_device(index as usize, false),
            Action::OpenBluetoothSettings => self.open_settings("bluetooth"),
            Action::Activate(id) => {
                if let Some(window) = self.window_by_id(id) {
                    if self.minimized.contains(&window) {
                        self.unminimize_window(&window);
                    }
                    let serial = smithay::utils::SERIAL_COUNTER.next_serial();
                    self.focus_window(&window, serial);
                }
            }
            Action::MinimizeFocused => {
                if let Some(window) = self.focused_window() {
                    self.minimize_window(&window);
                }
            }
            Action::ZoomFocused => {
                if let Some(window) = self.focused_window() {
                    let zoomed = self.is_zoomed(&window);
                    self.zoom_window(&window, !zoomed);
                }
            }
            Action::CloseFocused => {
                if let Some(window) = self.focused_window() {
                    self.close_window(&window);
                }
            }
            Action::ForceQuitFocused => {
                if let Some(window) = self.focused_window() {
                    self.request_force_kill(&window);
                }
            }
            Action::LogOut => {
                tracing::info!("log out from the menu bar");
                self.loop_signal.stop();
            }
            Action::Sleep => self.run_session_command("suspend"),
            Action::Restart => self.run_session_command("reboot"),
            Action::ShutDown => self.run_session_command("poweroff"),
        }
    }

    /// Throw a radio switch, the other way from wherever it is now.
    fn set_radio(&mut self, radio: status::Radio) {
        let on = match radio {
            status::Radio::Wifi => self.panels.status.readings.wifi,
            status::Radio::Bluetooth => self.panels.status.readings.bluetooth,
        };
        let Some(on) = on else { return };
        match status::set_radio(radio, !on) {
            Ok(()) => {
                // Show it immediately rather than waiting for the next poll:
                // a switch that takes two seconds to move feels broken even
                // when it worked.
                let reading = Some(!on);
                match radio {
                    status::Radio::Wifi => self.panels.status.readings.wifi = reading,
                    status::Radio::Bluetooth => {
                        self.panels.status.readings.bluetooth = reading
                    }
                }
            }
            // Writing to /dev/rfkill needs a privilege the session may not
            // have. Saying so in the log is honest; pretending the switch
            // moved would not be.
            Err(err) => tracing::warn!(?radio, "could not change the radio: {err}"),
        }
    }

    /// Hand a session-wide request to systemd, which is what asks for the
    /// user's authorisation and does it.
    ///
    /// BitUI does not take over the machine itself: that is polkit's job,
    /// and going round it would mean a compositor that can power the machine
    /// off without anyone's permission.
    fn run_session_command(&mut self, verb: &str) {
        tracing::info!(verb, "session request from the menu bar");
        match std::process::Command::new("systemctl").arg(verb).spawn() {
            Ok(_) => self.close_popover(),
            Err(err) => tracing::warn!(verb, "could not ask systemd: {err}"),
        }
    }

    /// A window's title, for the Window menu: what the application calls
    /// this window, falling back to what it calls itself.
    pub fn window_title(&self, window: &Window) -> String {
        let title = smithay::wayland::compositor::with_states(
            window.toplevel().unwrap().wl_surface(),
            |states| {
                states
                    .data_map
                    .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                    .and_then(|data| data.lock().unwrap().title.clone())
            },
        );
        match title {
            Some(title) if !title.trim().is_empty() => title,
            _ => self.application_title(window),
        }
    }

    /// A row or tile was clicked through: do what it says.
    ///
    /// A menu closes behind the choice, because a menu is a question that
    /// has now been answered. The Control Centre does not: its switches are
    /// things people throw two or three of at a time.
    fn activate_popover(&mut self, hit: Hit) {
        let Some(open) = self.panels.open.as_ref() else {
            return;
        };
        let (action, close) = match (&open.appearance.content, hit) {
            (Content::Menu(rows), Hit::Row(index)) => match rows.get(index) {
                Some(row) if row.enabled => (row.action, true),
                _ => return,
            },
            (Content::Centre(centre), Hit::Switch(index)) => {
                match Switch::ORDER.get(index) {
                    Some(switch) => (centre.action(*switch), false),
                    None => return,
                }
            }
            _ => return,
        };
        if close {
            self.close_popover();
        }
        self.act(action);
    }

    /// Escape closes whatever is open. Returns whether there was anything.
    pub fn popover_escape(&mut self) -> bool {
        if self.popover_open() {
            self.close_popover();
            return true;
        }
        false
    }

    /// Clicking a Dock tile: raise the window, or put it away if it is
    /// already the one in front. The same two-way switch every Dock has.
    fn activate_dock_tile(&mut self, item: DockItem) {
        let id = match item {
            // The one tile that is not a window: it opens the grid, and
            // closes it again if it is already up.
            DockItem::Launchpad => {
                if self.launcher_open() {
                    self.hide_applications();
                } else {
                    self.show_applications();
                }
                return;
            }
            DockItem::Window(id) => id,
        };
        let Some(window) = self.window_by_id(id) else {
            return;
        };
        if self.minimized.contains(&window) {
            self.unminimize_window(&window);
            let serial = smithay::utils::SERIAL_COUNTER.next_serial();
            self.focus_window(&window, serial);
            return;
        }
        if self.focused_window().as_ref() == Some(&window) {
            self.minimize_window(&window);
            return;
        }
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        self.focus_window(&window, serial);
    }
}

/// Which row or tile a hit is, for the one `hovered`/`pressed` index the
/// appearance carries. A slider has no index: it acts as it is dragged
/// rather than on release, so there is nothing to remember.
fn index_of(hit: Hit) -> Option<usize> {
    match hit {
        Hit::Row(index) | Hit::Switch(index) => Some(index),
        Hit::Slider(..) | Hit::Surface => None,
    }
}
