//! BitUI's login screen.
//!
//! A greetd greeter. greetd owns the PAM conversation and starts the
//! session; this program draws the screen, relays what is typed, and has
//! no privileges of its own. Nothing here checks a password, and nothing
//! here runs as root — which is deliberate: a login screen that gets
//! authentication wrong is not a bug, it is a way into the machine.

mod config;
mod greetd;
mod paint;
mod session;
mod ui;

use std::time::{SystemTime, UNIX_EPOCH};

use bitui_draw::canvas::Canvas;
use smithay::utils::{Logical, Point, Size};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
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

use greetd::{AuthMessageType, ErrorType, Greetd, Request, Response};
use session::{Session, User};

const WIDTH: i32 = 1280;
const HEIGHT: i32 = 800;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    // The desktop picture, if the system config names one. Decoded
    // before the window is up so the first frame already has it: a
    // login screen that flashes a gradient and then a photograph looks
    // like something went wrong.
    let wallpaper = config::wallpaper_path().and_then(|path| {
        // One screen's worth. 4K is the sensible ceiling; beyond that
        // it is memory held for a sharpness nobody can see.
        let cap = smithay::utils::Size::from((3840, 2160));
        match bitui_draw::picture::load(&path, cap) {
            Ok(picture) => {
                tracing::info!(
                    "wallpaper: {} at {}x{}",
                    path.display(),
                    picture.width,
                    picture.height
                );
                Some(picture)
            }
            Err(why) => {
                tracing::error!("wallpaper: {} {why}", path.display());
                None
            }
        }
    });

    let Some(fonts) = paint::Fonts::discover() else {
        anyhow::bail!("no usable font was found, so the login screen cannot draw anything");
    };

    let users = read_users();
    if users.is_empty() {
        anyhow::bail!("no account on this machine can log in");
    }
    let sessions = read_sessions();

    let greetd = match Greetd::connect() {
        Ok(greetd) => Some(greetd),
        Err(error) => {
            // Worth running anyway: the screen draws, says what is wrong,
            // and refuses to pretend it can log anyone in.
            tracing::error!(%error, "not connected to greetd");
            None
        }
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
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Sign in");
    window.set_app_id("org.bitui.Greeter");
    // The login screen is the whole screen. Nothing else is running.
    window.set_fullscreen(None);
    window.commit();

    let pool = SlotPool::new((WIDTH * HEIGHT * 4) as usize, &shm)?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        window,
        buffer: None,
        width: WIDTH,
        height: HEIGHT,
        configured: false,
        exit: false,
        dirty: true,
        keyboard: None,
        pointer: None,
        fonts,
        wallpaper,
        greetd,
        users,
        user: 0,
        sessions,
        session: 0,
        password: String::new(),
        caption: String::new(),
        caption_is_error: false,
        busy: false,
        clock: String::new(),
    };
    app.caption = match app.greetd {
        Some(_) => "Password".to_owned(),
        None => "greetd is not running, so nobody can sign in".to_owned(),
    };
    app.caption_is_error = app.greetd.is_none();
    app.tick_clock();

    while !app.exit {
        event_loop.dispatch(std::time::Duration::from_millis(200), &mut app)?;
        if app.tick_clock() {
            app.dirty = true;
        }
        if app.dirty && app.configured {
            app.draw(&qh);
        }
    }
    Ok(())
}

fn read_users() -> Vec<User> {
    match std::fs::read_to_string("/etc/passwd") {
        Ok(contents) => session::users(&contents),
        Err(error) => {
            tracing::error!(%error, "could not read /etc/passwd");
            Vec::new()
        }
    }
}

/// The sessions installed on the machine, from the usual two places.
fn read_sessions() -> Vec<Session> {
    let mut sessions = Vec::new();
    for directory in ["/usr/share/wayland-sessions", "/usr/local/share/wayland-sessions"] {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let fallback = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Session".to_owned());
            if let Ok(contents) = std::fs::read_to_string(&path) {
                if let Some(found) = session::parse_session(&contents, &fallback) {
                    sessions.push(found);
                }
            }
        }
    }
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    sessions.dedup_by(|a, b| a.name == b.name);
    if sessions.is_empty() {
        // Better than nothing to offer: if BitUI is installed, this is
        // what its session file would have said.
        sessions.push(Session {
            name: "BitUI".to_owned(),
            command: vec!["bitui-compositor".to_owned()],
        });
    }
    sessions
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
    fonts: paint::Fonts,
    /// The desktop picture, decoded once at startup. `None` when none
    /// is configured or it could not be read, in which case the login
    /// screen draws BitUI's gradient instead of refusing to come up.
    wallpaper: Option<bitui_draw::picture::Picture>,
    greetd: Option<Greetd>,
    users: Vec<User>,
    user: usize,
    sessions: Vec<Session>,
    session: usize,
    /// What has been typed. Cleared the moment it has been sent, and
    /// never drawn.
    password: String,
    caption: String,
    caption_is_error: bool,
    busy: bool,
    clock: String,
}

impl App {
    /// Update the clock. Returns whether the minute changed.
    fn tick_clock(&mut self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // Local time without pulling in a date library: the offset is
        // whatever the clock says, and a greeter only shows hours and
        // minutes.
        let minutes = (now / 60) % (24 * 60);
        let text = format!("{:02}:{:02}", minutes / 60, minutes % 60);
        if text != self.clock {
            self.clock = text;
            return true;
        }
        false
    }

    fn display_name(&self) -> &str {
        self.users
            .get(self.user)
            .map(|u| u.display.as_str())
            .unwrap_or("?")
    }

    fn account(&self) -> &str {
        self.users
            .get(self.user)
            .map(|u| u.name.as_str())
            .unwrap_or("")
    }

    fn session_name(&self) -> &str {
        self.sessions
            .get(self.session)
            .map(|s| s.name.as_str())
            .unwrap_or("Session")
    }

    fn say(&mut self, message: &str, is_error: bool) {
        self.caption = message.to_owned();
        self.caption_is_error = is_error;
        self.dirty = true;
    }

    /// Try to log in with whatever has been typed.
    fn submit(&mut self) {
        if self.greetd.is_none() {
            return;
        }
        let username = self.account().to_owned();
        if username.is_empty() {
            return;
        }
        // Taken, so the password lives as briefly as possible and is
        // never left in the field after an attempt.
        let password = std::mem::take(&mut self.password);
        self.busy = true;
        self.dirty = true;

        let outcome = self.converse(&username, password);
        self.busy = false;
        match outcome {
            Ok(true) => {
                tracing::info!(user = %username, "session starting");
                // greetd tears the greeter down once the session starts.
                self.exit = true;
            }
            Ok(false) => self.say("Incorrect password", true),
            Err(error) => {
                tracing::error!(%error, "the login conversation failed");
                self.say("Could not sign in", true);
            }
        }
    }

    /// The PAM conversation, as greetd relays it.
    ///
    /// greetd asks for whatever PAM asks for, which is usually one
    /// password but may be more — a second factor, or a warning that the
    /// password has expired. Answering only the first question is how a
    /// greeter works on the developer's machine and fails on anyone
    /// else's.
    fn converse(&mut self, username: &str, password: String) -> std::io::Result<bool> {
        let Some(greetd) = self.greetd.as_mut() else {
            return Ok(false);
        };
        let mut answer = greetd.ask(&Request::CreateSession {
            username: username.to_owned(),
        })?;

        let mut refused = false;
        // Bounded: a PAM stack that asks forever must not hang the only
        // way into the machine.
        for _ in 0..16 {
            match answer {
                Response::Success => break,
                Response::Error {
                    ref error_type,
                    ref description,
                } => {
                    tracing::info!(?error_type, %description, "greetd refused");
                    refused = matches!(error_type, ErrorType::AuthError);
                    break;
                }
                Response::AuthMessage {
                    auth_message_type, ..
                } => {
                    let response = match auth_message_type {
                        // The one it is really asking for.
                        AuthMessageType::Secret => Some(password.clone()),
                        // A visible prompt is usually the username, which
                        // is already known.
                        AuthMessageType::Visible => Some(username.to_owned()),
                        // Information and errors want an acknowledgement,
                        // not an answer.
                        AuthMessageType::Info | AuthMessageType::Error => None,
                    };
                    answer = greetd.ask(&Request::PostAuthMessageResponse { response })?;
                }
            }
        }

        if refused || !matches!(answer, Response::Success) {
            // Always cancel a session that did not authenticate, or the
            // next attempt is refused for being out of order.
            let _ = greetd.ask(&Request::CancelSession);
            return Ok(false);
        }

        let command = self
            .sessions
            .get(self.session)
            .map(|s| s.command.clone())
            .unwrap_or_else(|| vec!["bitui-compositor".to_owned()]);
        let started = greetd.ask(&Request::StartSession {
            cmd: command,
            env: vec!["XDG_CURRENT_DESKTOP=BitUI".to_owned()],
        })?;
        match started {
            Response::Success => Ok(true),
            other => {
                tracing::error!(?other, "greetd would not start the session");
                let _ = greetd.ask(&Request::CancelSession);
                Ok(false)
            }
        }
    }

    fn draw(&mut self, _qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let (width, height) = (self.width, self.height);
        let stride = width * 4;

        let buffer = match self.buffer.take() {
            Some(buffer) => buffer,
            None => match self
                .pool
                .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
            {
                Ok((buffer, _)) => buffer,
                Err(error) => {
                    tracing::error!(%error, "could not get a buffer to draw into");
                    return;
                }
            },
        };

        let layout = ui::layout(Size::from((width, height)));
        let typed = self.password.chars().count();
        let display_name = self.display_name().to_owned();
        let session_name = self.session_name().to_owned();
        let account = self.account().to_owned();
        let caption = self.caption.clone();
        let caption_is_error = self.caption_is_error;
        let clock = self.clock.clone();
        let busy = self.busy;

        let mut buffer: Buffer = buffer;
        let App { pool, fonts, wallpaper, .. } = self;
        let data = match pool.canvas(&buffer) {
            Some(data) => data,
            None => match pool.create_buffer(width, height, stride, wl_shm::Format::Argb8888) {
                Ok((second, data)) => {
                    buffer = second;
                    data
                }
                Err(error) => {
                    tracing::error!(%error, "could not get a second buffer");
                    return;
                }
            },
        };

        {
            let Some(mut canvas) = Canvas::new(data, width, height) else {
                tracing::error!("the buffer was the wrong size to draw into");
                return;
            };
            paint::paint(
                &mut canvas,
                fonts,
                &paint::Screen {
                    wallpaper: wallpaper.as_ref(),
                    layout: &layout,
                    typed,
                    display_name: &display_name,
                    caption: &caption,
                    caption_is_error,
                    clock: &clock,
                    session: &session_name,
                    user: &account,
                    busy,
                },
            );
        }

        self.window.wl_surface().damage_buffer(0, 0, width, height);
        if let Err(error) = buffer.attach_to(self.window.wl_surface()) {
            tracing::error!(%error, "could not attach the buffer");
            return;
        }
        self.window.commit();
        self.buffer = Some(buffer);
        self.dirty = false;
    }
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
        // Focus going elsewhere clears what was typed. Leaving a
        // half-typed password in a field nobody is looking at is how it
        // ends up in the next person's session.
        self.password.clear();
        self.dirty = true;
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.type_key(event);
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

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.type_key(event);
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

impl App {
    fn type_key(&mut self, event: KeyEvent) {
        match event.keysym {
            Keysym::Return | Keysym::KP_Enter => self.submit(),
            Keysym::BackSpace => {
                self.password.pop();
                self.dirty = true;
            }
            Keysym::Escape => {
                self.password.clear();
                self.dirty = true;
            }
            // Tab cycles accounts, so a machine with two people on it
            // needs no pointer.
            Keysym::Tab => {
                if !self.users.is_empty() {
                    self.user = (self.user + 1) % self.users.len();
                    self.password.clear();
                    self.say("Password", false);
                }
            }
            _ => {
                if let Some(text) = event.utf8.as_deref() {
                    // Control characters are not part of a password.
                    let typed: String = text.chars().filter(|c| !c.is_control()).collect();
                    if !typed.is_empty() {
                        self.password.push_str(&typed);
                        self.dirty = true;
                    }
                }
            }
        }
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
            if !matches!(event.kind, PointerEventKind::Press { .. }) {
                continue;
            }
            let (x, y) = event.position;
            let layout = ui::layout(Size::from((self.width, self.height)));
            let at = Point::<i32, Logical>::from((x as i32, y as i32));
            match layout.hit(at) {
                Some(ui::Hit::Session) => {
                    if !self.sessions.is_empty() {
                        self.session = (self.session + 1) % self.sessions.len();
                        self.dirty = true;
                    }
                }
                Some(ui::Hit::User) => {
                    if !self.users.is_empty() {
                        self.user = (self.user + 1) % self.users.len();
                        self.password.clear();
                        self.say("Password", false);
                    }
                }
                Some(ui::Hit::Field) | None => {}
            }
        }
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
    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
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
        // A login screen does not close. The only way out is logging in.
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let (width, height) = configure.new_size;
        let width = width.map(|w| w.get() as i32).unwrap_or(self.width).max(320);
        let height = height.map(|h| h.get() as i32).unwrap_or(self.height).max(240);
        if width != self.width || height != self.height {
            self.buffer = None;
        }
        self.width = width;
        self.height = height;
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
