//! BitUI Settings.
//!
//! An ordinary Wayland client with no toolkit. It draws itself with the same
//! canvas and glyph rasteriser the compositor paints the menu bar and the
//! window controls with (`bitui_draw`), so Settings and the desktop are the
//! same material rather than an application themed to look like one.
//!
//! The compositor launches it with a page name — `bitui-settings network` is
//! what the Wi-Fi menu's "Network Settings…" runs — and it opens there.
//!
//! What it edits is the user's `bitui.toml`, in place: see [`model`], which
//! keeps their comments, their ordering and any keys this version has never
//! heard of. The compositor reads that file at startup, so some changes show
//! up on the next run rather than immediately; the ones it watches for take
//! effect as soon as the file is written.

mod model;
mod paint;
mod ui;

use std::path::PathBuf;

use bitui_draw::canvas::Canvas;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};

use model::Settings;
use ui::{Hit, Pane};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    let pane = std::env::args()
        .nth(1)
        .map(|name| Pane::parse(&name))
        .unwrap_or(Pane::Appearance);

    let Some(fonts) = paint::Fonts::discover() else {
        anyhow::bail!("no usable font was found, so Settings cannot draw anything");
    };

    let path = model::config_path();
    let settings = Settings::load(path.as_deref());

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
    // Server-side, because BitUI draws the controls for every window itself
    // and Settings must not be the one application that draws its own.
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Settings");
    window.set_app_id("org.bitui.Settings");
    window.set_min_size(Some((ui::MIN_WIDTH as u32, ui::MIN_HEIGHT as u32)));
    window.commit();

    let pool = SlotPool::new((ui::MIN_WIDTH * ui::MIN_HEIGHT * 4) as usize, &shm)?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        window,
        buffer: None,
        width: ui::MIN_WIDTH,
        height: ui::MIN_HEIGHT,
        configured: false,
        exit: false,
        dirty: true,
        keyboard: None,
        pointer: None,
        pointer_at: None,
        scroll: 0,
        hovered: None,
        dragging: None,
        fonts,
        settings,
        path,
        pane,
        screens: Vec::new(),
    };

    while !app.exit {
        event_loop.dispatch(std::time::Duration::from_millis(16), &mut app)?;
        // Draw here, after the events have been taken in, rather than from
        // a frame callback.
        //
        // This used to rely on `frame()`, which never ran: `draw` never
        // asked for a frame callback, so the compositor had no reason to
        // call one. The window painted once, from the first `configure`,
        // and then froze. Clicks still landed and still changed the
        // settings — they were even written to disk — but nothing on
        // screen ever moved again, so Settings looked completely dead.
        //
        // `dirty` is only ever set by something actually changing, so this
        // is not a spin: an idle Settings draws nothing at all, and a busy
        // one is bounded by the dispatch timeout above.
        if app.dirty && app.configured {
            app.draw(&qh);
        }
    }
    Ok(())
}

/// Ask the compositor to read the config again.
///
/// Settings writes a file; without this the desktop would go on using what
/// it read at login, so every change looked like it had done nothing until
/// the next session. Best-effort on purpose: Settings may be running under
/// another compositor, or BitUI may not be on the bus, and neither is a
/// reason to refuse to save.
fn apply_now() {
    let call = || -> zbus::Result<()> {
        let connection = zbus::blocking::Connection::session()?;
        connection.call_method(
            Some("org.bitui.Compositor1"),
            "/org/bitui/Compositor1",
            Some("org.bitui.Compositor1"),
            "ReloadConfig",
            &(),
        )?;
        Ok(())
    };
    if let Err(error) = call() {
        tracing::debug!(%error, "the compositor did not take the new settings");
    }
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
    /// Something changed and the window has to be painted again.
    dirty: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_at: Option<ui::Point>,
    /// How far the page is scrolled, in pixels. `ui::layout` clamps it to
    /// the page it is given, so it can never run past the last row.
    scroll: i32,
    hovered: Option<Hit>,
    /// The slider the pointer is holding, if any. Dragging keeps reporting
    /// to this row even when the pointer wanders off it, which is what makes
    /// a slider feel attached to the finger rather than to the pixels.
    dragging: Option<ui::Id>,
    fonts: paint::Fonts,
    settings: Settings,
    path: Option<PathBuf>,
    pane: Pane,
    /// The screens the session is driving, by connector name.
    screens: Vec<String>,
}

impl App {
    fn rows(&self) -> Vec<ui::Row> {
        ui::rows(&self.settings, self.pane, &self.screens)
    }

    fn layout(&self) -> ui::Layout {
        ui::layout(ui::size(self.width, self.height), &self.rows(), self.scroll)
    }

    /// Write the settings out.
    ///
    /// A failure here is reported and then dropped: Settings carrying on
    /// with the change shown but unsaved is better than Settings
    /// disappearing, and the next change tries again.
    fn save(&self) {
        let Some(path) = self.path.as_ref() else {
            tracing::warn!("no config path, so nothing was written");
            return;
        };
        if let Err(error) = self.settings.save(path) {
            tracing::error!(%error, path = %path.display(), "could not write the settings");
            return;
        }
        apply_now();
    }

    fn press(&mut self, point: ui::Point) {
        let rows = self.rows();
        let layout = self.layout();
        let Some(hit) = ui::hit(&layout, &rows, point) else {
            return;
        };
        match &hit {
            Hit::Pane(pane) => {
                if *pane != self.pane {
                    self.pane = *pane;
                    // A new page starts at the top. Keeping the old offset
                    // means a short page opens showing nothing at all.
                    self.scroll = 0;
                    self.dirty = true;
                }
            }
            Hit::Slider(id, _) => {
                self.dragging = Some(id.clone());
                if ui::apply(&mut self.settings, &hit) {
                    self.save();
                    self.dirty = true;
                }
            }
            _ => {
                if ui::apply(&mut self.settings, &hit) {
                    self.save();
                    self.dirty = true;
                }
            }
        }
    }

    /// Follow a drag, or just track what is under the pointer.
    fn motion(&mut self, point: ui::Point) {
        self.pointer_at = Some(point);
        let rows = self.rows();
        let layout = self.layout();

        if let Some(id) = self.dragging.clone() {
            // The row is found by id rather than by what is under the
            // pointer: the pointer has very likely left the row by now.
            if let Some(index) = rows.iter().position(|row| row.id == id) {
                let control = layout.rows[index].control;
                let hit = Hit::Slider(id, ui::fraction_at(control, point.x));
                if ui::apply(&mut self.settings, &hit) {
                    self.save();
                    self.dirty = true;
                }
            }
            return;
        }

        let hovered = ui::hit(&layout, &rows, point);
        if hovered != self.hovered {
            self.hovered = hovered;
            self.dirty = true;
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let (width, height) = (self.width, self.height);
        let stride = width * 4;

        let buffer = match self.buffer.take() {
            Some(buffer) => buffer,
            None => {
                match self
                    .pool
                    .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
                {
                    Ok((buffer, _)) => buffer,
                    Err(error) => {
                        tracing::error!(%error, "could not get a buffer to draw into");
                        return;
                    }
                }
            }
        };

        let mut buffer = buffer;
        let data = match self.pool.canvas(&buffer) {
            Some(data) => data,
            None => {
                // The compositor still holds the last one. Take a second
                // rather than skip the frame, or a window being dragged
                // stops repainting.
                match self
                    .pool
                    .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
                {
                    Ok((second, data)) => {
                        buffer = second;
                        data
                    }
                    Err(error) => {
                        tracing::error!(%error, "could not get a second buffer");
                        return;
                    }
                }
            }
        };

        let rows = ui::rows(&self.settings, self.pane, &self.screens);
        let layout = ui::layout(ui::size(width, height), &rows, self.scroll);
        let palette = paint::Palette::for_dark(matches!(
            self.settings.theme,
            model::Theme::Dark | model::Theme::Auto
        ));
        if let Some(mut canvas) = Canvas::new(data, width, height) {
            paint::paint(
                &mut canvas,
                &mut self.fonts,
                &palette,
                self.pane,
                &rows,
                &layout,
                self.hovered.as_ref(),
            );
        }

        let surface = self.window.wl_surface();
        surface.damage_buffer(0, 0, width, height);
        if let Err(error) = buffer.attach_to(surface) {
            tracing::error!(%error, "could not attach the buffer");
        }
        self.window.commit();
        self.buffer = Some(buffer);
        self.dirty = false;
        let _ = qh;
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
        let (width, height) = configure.new_size;
        self.width = width.map(|w| w.get() as i32).unwrap_or(ui::MIN_WIDTH).max(ui::MIN_WIDTH);
        self.height = height
            .map(|h| h.get() as i32)
            .unwrap_or(ui::MIN_HEIGHT)
            .max(ui::MIN_HEIGHT);
        // The old buffer is the wrong size now.
        self.buffer = None;
        self.configured = true;
        self.dirty = true;
        self.draw(qh);
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.remember_output(&output);
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.remember_output(&output);
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(info) = self.output_state.info(&output) {
            if let Some(name) = info.name {
                self.screens.retain(|screen| *screen != name);
                self.dirty = true;
            }
        }
    }
}

impl App {
    /// Note a screen so the Displays page can list it.
    ///
    /// The connector name is what BitUI keys a screen on everywhere else —
    /// it is stable across reboots, which a wl_output's id is not — so it is
    /// the only part of this that matters.
    fn remember_output(&mut self, output: &wl_output::WlOutput) {
        let Some(info) = self.output_state.info(output) else {
            return;
        };
        let Some(name) = info.name else { return };
        if !self.screens.contains(&name) {
            self.screens.push(name);
            self.screens.sort();
            self.dirty = true;
        }
    }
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

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        match event.keysym {
            Keysym::Escape | Keysym::q | Keysym::w => self.exit = true,
            // Up and down walk the sidebar, so Settings is usable without a
            // pointer at all.
            Keysym::Down | Keysym::Up => {
                let here = Pane::ALL.iter().position(|p| *p == self.pane).unwrap_or(0);
                let last = Pane::ALL.len() - 1;
                let next = if event.keysym == Keysym::Down {
                    (here + 1).min(last)
                } else {
                    here.saturating_sub(1)
                };
                if next != here {
                    self.pane = Pane::ALL[next];
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// Held keys repeat, which is what makes holding Down walk the
    /// sidebar rather than move one row and stop.
    fn repeat_key(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        serial: u32,
        event: KeyEvent,
    ) {
        self.press_key(conn, qh, keyboard, serial, event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if event.surface != *self.window.wl_surface() {
                continue;
            }
            let point = ui::point(event.position.0 as i32, event.position.1 as i32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.motion(point);
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_at = None;
                    if self.hovered.take().is_some() {
                        self.dirty = true;
                    }
                }
                PointerEventKind::Press { .. } => self.press(point),
                PointerEventKind::Release { .. } => self.dragging = None,
                // Scrolling the page. `ui::layout` does the clamping, so
                // this only has to keep a number: it cannot scroll past
                // either end, and a page that fits does not move at all.
                PointerEventKind::Axis {
                    vertical,
                    horizontal,
                    ..
                } => {
                    // A wheel reports in discrete notches and a touchpad in
                    // pixels. `discrete` is the notch count when there is
                    // one, and a notch should move about three rows.
                    let step = if vertical.discrete != 0 {
                        vertical.discrete * ui::ROW_HEIGHT
                    } else {
                        vertical.absolute.round() as i32
                    };
                    let sideways = if horizontal.discrete != 0 {
                        horizontal.discrete * ui::ROW_HEIGHT
                    } else {
                        horizontal.absolute.round() as i32
                    };
                    // Horizontal scrolling moves the page too: a mouse with
                    // a tilt wheel, or a touchpad swiped at an angle,
                    // should not simply do nothing.
                    let moved = if step != 0 { step } else { sideways };
                    if moved != 0 {
                        let before = self.layout().scroll;
                        self.scroll = (self.scroll + moved).max(0);
                        // Re-clamp through the layout, so `self.scroll`
                        // never drifts off past the end of a short page and
                        // leaves the first wheel notch back doing nothing.
                        self.scroll = self.layout().scroll;
                        if self.scroll != before {
                            self.dirty = true;
                            // What is under the pointer has moved, even
                            // though the pointer has not.
                            if let Some(at) = self.pointer_at {
                                self.motion(at);
                            }
                        }
                    }
                }
            }
        }
    }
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
