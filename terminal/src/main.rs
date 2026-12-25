//! BitUI Terminal.
//!
//! An ordinary Wayland client, launched by the desktop like any other
//! application, so it gets the notch, the window controls, the Dock tile
//! and the focus behaviour every other window gets — none of which has to
//! be written twice.
//!
//! It draws itself with `bitui_draw`, the same canvas and glyph rasteriser
//! the compositor paints the menu bar with, so it is the same material as
//! the desktop rather than an application themed to match it.
//!
//! The terminal proper — the screen, the escape sequences, the pty and the
//! key encoding — is [`engine`], which knows nothing about Wayland.

mod draw;
mod engine;
mod input;
mod signals;
mod tabs;

use std::sync::mpsc;

use bitui_draw::text::Font;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface};
use wayland_client::{Connection, QueueHandle};

use engine::keys::Mods;
use engine::paint::{Metrics, Palette};
use engine::pty::{Output, Pty};
use engine::vt::Terminal;
use smithay::utils::{Logical, Size};

/// Lines of history each tab keeps. Enough for a long build, bounded so a
/// runaway program cannot eat the machine.
const SCROLLBACK: usize = 5_000;
const FONT_SIZE: f32 = 14.0;
const MIN_WIDTH: i32 = 320;
const MIN_HEIGHT: i32 = 200;
/// What a terminal opens at. Every shell, every curses program and every
/// piece of advice on the internet assumes 80x24; opening at the window
/// manager's minimum instead gives a shell nine lines to work with, and
/// anything that draws a banner comes out as wreckage.
/// A little over the classic 80x24: enough that the things people
/// actually run — `fastfetch`, `git log --oneline`, a build log — do not
/// wrap on the first line.
const DEFAULT_ROWS: usize = 30;
const DEFAULT_COLUMNS: usize = 104;

/// One tab: a shell, the screen it is drawing on, and where the view is.
struct Tab {
    terminal: Terminal,
    pty: Pty,
    output: mpsc::Receiver<Output>,
    scroll: usize,
    finished: bool,
}

impl Tab {
    fn open(rows: usize, columns: usize) -> anyhow::Result<Tab> {
        let (pty, output) = Pty::spawn(rows as u16, columns as u16)?;
        Ok(Tab {
            terminal: Terminal::new(rows, columns, SCROLLBACK),
            pty,
            output,
            scroll: 0,
            finished: false,
        })
    }

    /// Take whatever the shell has said, and answer anything it asked.
    /// Never blocks: this runs on the drawing thread.
    fn pump(&mut self) -> bool {
        let mut changed = false;
        // Bounded, so a program producing output faster than it can be
        // drawn cannot hold the frame loop here forever.
        for _ in 0..64 {
            match self.output.try_recv() {
                Ok(Output::Bytes(bytes)) => {
                    self.terminal.feed(&bytes);
                    changed = true;
                }
                Ok(Output::Closed) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.finished = true;
                    changed = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if changed {
            // New output means the view jumps back to the bottom, which is
            // what anyone watching a build expects.
            self.scroll = 0;
            let replies = self.terminal.take_replies();
            if !replies.is_empty() {
                let _ = self.pty.write(&replies);
            }
        }
        changed
    }

    fn send(&mut self, bytes: &[u8]) {
        if self.finished {
            return;
        }
        let _ = self.pty.write(bytes);
        self.scroll = 0;
    }

    fn title(&self) -> &str {
        match self.terminal.screen.title.as_deref() {
            Some(title) if !title.trim().is_empty() => title,
            _ => "Terminal",
        }
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    // Before anything is started, so a signal arriving during startup
    // is noticed rather than killing the process with a shell already
    // running behind it.
    signals::listen();

    let Some(font) = Font::discover_mono(None) else {
        anyhow::bail!("no fixed-pitch font was found, so the terminal cannot draw anything");
    };

    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init(&connection)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(connection.clone(), queue).insert(event_loop.handle())?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("wl_compositor is missing: {e}"))?;
    let xdg_shell = XdgShell::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("xdg_shell is missing: {e}"))?;
    let shm = Shm::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("wl_shm is missing: {e}"))?;

    let surface = compositor.create_surface(&qh);
    // Server-side, because BitUI draws the controls for every window
    // itself and the terminal must not be the one that draws its own.
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Terminal");
    window.set_app_id("org.bitui.Terminal");
    window.set_min_size(Some((MIN_WIDTH as u32, MIN_HEIGHT as u32)));
    window.commit();

    let pool = SlotPool::new((MIN_WIDTH * MIN_HEIGHT * 4) as usize, &shm)?;
    let metrics = {
        let mut font = font;
        let metrics = Metrics::measure(&mut font, FONT_SIZE);
        // Put it back: measuring needs it mutable, drawing needs it after.
        (metrics, font)
    };
    let (metrics, font) = metrics;

    let wanted = metrics.size_for(DEFAULT_ROWS, DEFAULT_COLUMNS);
    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        window,
        buffer: None,
        width: wanted.w.max(MIN_WIDTH),
        height: wanted.h.max(MIN_HEIGHT),
        configured: false,
        exit: false,
        dirty: true,
        keyboard: None,
        pointer: None,
        modifiers: Mods::default(),
        font,
        metrics,
        dark: true,
        tabs: Vec::new(),
        active: 0,
    };
    // The first tab, at the size the window is asking for. The shell is
    // started with the right geometry from its very first line rather
    // than being started small and resized, which anything that has
    // already drawn a banner cannot recover from.
    app.tabs.push(Tab::open(DEFAULT_ROWS, DEFAULT_COLUMNS)?);

    while !app.exit {
        event_loop.dispatch(std::time::Duration::from_millis(8), &mut app)?;

        // Asked to stop. Breaking out rather than being killed is what
        // lets every tab's `Drop` run and take its shell with it.
        if signals::asked_to_stop() {
            tracing::info!(signal = signals::which(), "asked to stop; closing the shells");
            break;
        }

        // Take the shells' output, then draw. Drawing from here rather
        // than from a frame callback is deliberate: a terminal has to
        // repaint when its shell says something, not only when the
        // compositor asks, and a frame callback that is never requested
        // never fires.
        let mut changed = false;
        for tab in &mut app.tabs {
            changed |= tab.pump();
        }
        // A tab whose shell has exited closes itself, and the last one
        // closing closes the window — which is what typing `exit` means.
        if app.tabs.iter().any(|tab| tab.finished) {
            app.tabs.retain(|tab| !tab.finished);
            if app.tabs.is_empty() {
                app.exit = true;
                break;
            }
            app.active = app.active.min(app.tabs.len() - 1);
            app.resize_tabs();
            changed = true;
        }
        if changed {
            app.dirty = true;
        }
        if app.dirty && app.configured {
            app.draw(&qh);
        }
    }
    Ok(())
}

struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    buffer: Option<Buffer>,
    width: i32,
    height: i32,
    configured: bool,
    exit: bool,
    dirty: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    modifiers: Mods,
    font: Font,
    metrics: Metrics,
    dark: bool,
    tabs: Vec<Tab>,
    active: usize,
}

impl App {
    /// The area the cells get, once the tab strip has taken its share.
    fn cell_area(&self) -> Size<i32, Logical> {
        Size::from((
            self.width,
            (self.height - tabs::strip_height(self.tabs.len())).max(1),
        ))
    }

    /// How many rows and columns fit.
    fn cells(&self) -> (usize, usize) {
        self.metrics.fit(self.cell_area())
    }

    /// Tell every shell the window's new shape. Every tab is resized, not
    /// only the one in front: a tab switched to after a resize would
    /// otherwise still be drawing at the old size.
    fn resize_tabs(&mut self) {
        let (rows, columns) = self.cells();
        for tab in &mut self.tabs {
            tab.terminal.resize(rows, columns);
            let _ = tab.pty.resize(rows as u16, columns as u16);
        }
        self.dirty = true;
    }

    fn new_tab(&mut self) {
        let (rows, columns) = self.cells();
        match Tab::open(rows, columns) {
            Ok(tab) => {
                // Next to the one it was opened from, not at the end.
                let at = (self.active + 1).min(self.tabs.len());
                self.tabs.insert(at, tab);
                self.active = at;
                // The strip may have just appeared, which changes how many
                // rows every shell has.
                self.resize_tabs();
            }
            Err(error) => tracing::error!(%error, "could not open another tab"),
        }
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.exit = true;
            return;
        }
        self.active = tabs::after_close(self.active, index, self.tabs.len() + 1);
        // The strip may have just gone, giving every shell another row.
        self.resize_tabs();
    }

    fn palette(&self) -> Palette {
        Palette::for_dark(self.dark)
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self.dirty {
            self.draw(qh);
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _serial: u32,
    ) {
        // A configure with no size means "you choose", which is what
        // arrives for a window opening. Falling back to the minimum there
        // is what made every terminal open nine lines tall.
        let (width, height) = configure.new_size;
        let width = width
            .map(|w| w.get() as i32)
            .unwrap_or(self.width)
            .max(MIN_WIDTH);
        let height = height
            .map(|h| h.get() as i32)
            .unwrap_or(self.height)
            .max(MIN_HEIGHT);
        let moved = width != self.width || height != self.height;
        self.width = width;
        self.height = height;
        if moved {
            // The old buffer is the wrong size now.
            self.buffer = None;
            self.resize_tabs();
        }
        self.configured = true;
        self.dirty = true;
        self.draw(qh);
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard if self.keyboard.is_none() => {
                if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                    self.keyboard = Some(keyboard);
                }
            }
            Capability::Pointer if self.pointer.is_none() => {
                if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                    self.pointer = Some(pointer);
                }
            }
            _ => {}
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard => {
                if let Some(keyboard) = self.keyboard.take() {
                    keyboard.release();
                }
            }
            Capability::Pointer => {
                if let Some(pointer) = self.pointer.take() {
                    pointer.release();
                }
            }
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(App);
