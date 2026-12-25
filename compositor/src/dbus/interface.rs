//! The `org.bitui.Compositor1` object.
//!
//! Every method here does the same three things: package the request, hand it
//! to the compositor's thread, and wait for the answer with a timeout. The
//! methods hold no state of their own, so there is no second source of truth
//! about what windows exist.

use std::sync::mpsc;

use zbus::interface;

use super::{NotchInfo, Request, WindowInfo, REPLY_TIMEOUT};
use smithay::reexports::calloop::channel::Sender;

pub struct Compositor {
    requests: Sender<Request>,
}

impl Compositor {
    pub fn new(requests: Sender<Request>) -> Self {
        Self { requests }
    }

    /// Send a request and wait for its answer.
    ///
    /// `build` is handed the reply sender so each request can carry its own
    /// reply type. A compositor that never answers produces a D-Bus error
    /// naming the timeout, rather than a caller that hangs for ever.
    fn ask<T, F>(&self, build: F) -> zbus::fdo::Result<T>
    where
        F: FnOnce(mpsc::Sender<T>) -> Request,
    {
        let (reply, answers) = mpsc::channel();
        self.requests.send(build(reply)).map_err(|_| {
            zbus::fdo::Error::Failed("the compositor is no longer listening".into())
        })?;
        answers.recv_timeout(REPLY_TIMEOUT).map_err(|_| {
            zbus::fdo::Error::Failed(format!(
                "the compositor did not answer within {REPLY_TIMEOUT:?}"
            ))
        })
    }
}

#[interface(name = "org.bitui.Compositor1")]
impl Compositor {
    /// Every mapped window, bottom to top.
    async fn list_windows(&self) -> zbus::fdo::Result<Vec<WindowInfo>> {
        self.ask(Request::ListWindows)
    }

    /// The focused window, or an empty list when nothing has focus.
    ///
    /// A list rather than a nullable struct, because D-Bus has no option type
    /// and a sentinel id would be a trap for every caller that forgot it.
    async fn focused_window(&self) -> zbus::fdo::Result<Vec<WindowInfo>> {
        Ok(self
            .ask(Request::FocusedWindow)?
            .into_iter()
            .collect::<Vec<_>>())
    }

    /// Where the window controls' notch is, for the menu bar to leave room.
    ///
    /// A query as well as a signal, because the shell starts and restarts
    /// independently of the compositor and must be able to lay its bar out
    /// before anything next changes.
    async fn notch(&self) -> zbus::fdo::Result<NotchInfo> {
        self.ask(Request::Notch)
    }

    /// `light` or `dark`: the appearance the whole desktop is drawn in.
    ///
    /// A property of the compositor rather than of the shell, because both
    /// draw parts of the same window: the shell's menu bar and the
    /// compositor's own window controls have to agree, and the compositor is
    /// the one that reads the configuration file.
    ///
    /// A method rather than a D-Bus property, because the compositor answers
    /// on its own thread: a property would have to be read from a cache on
    /// the bus thread, which is a second copy of the truth.
    async fn theme(&self) -> zbus::fdo::Result<String> {
        self.ask(Request::Theme)
    }

    /// Switch the desktop between `light` and `dark`.
    async fn set_theme(&self, theme: &str) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::SetTheme {
            theme: theme.to_owned(),
            reply,
        })?
        .map_err(zbus::fdo::Error::Failed)
    }

    /// End the BitUI session, as the quit keybinding does.
    async fn quit(&self) -> zbus::fdo::Result<()> {
        self.requests.send(Request::Quit).map_err(|_| {
            zbus::fdo::Error::Failed("the compositor is no longer listening".into())
        })
    }

    /// Activate one of the three window controls on a window.
    ///
    /// `control` is `force-kill`, `close`, `minimize` or `zoom`. This is the
    /// same path a click on the control takes, confirmation dialog included —
    /// the Dock's context menu must not be able to skip a confirmation the
    /// window controls would have shown.
    async fn activate_control(&self, id: u32, control: &str) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::ActivateControl {
            id,
            control: control.to_owned(),
            reply,
        })?
        .map_err(zbus::fdo::Error::Failed)
    }

    /// Move a window, as a drag would.
    async fn move_window(&self, id: u32, x: i32, y: i32) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::MoveWindow { id, x, y, reply })?
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Put the pointer at a point, and scroll there if asked.
    ///
    /// For tests: there is otherwise no way to synthesise a pointer.
    async fn pointer(&self, x: f64, y: f64, vertical: f64, horizontal: f64) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::Pointer {
            x,
            y,
            vertical,
            horizontal,
            reply,
        })?
        .map_err(zbus::fdo::Error::Failed)
    }

    /// Press or release a pointer button, for tests.
    ///
    /// `button` is an evdev code: 272 is left, 273 right.
    async fn click(&self, button: u32, pressed: bool) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::Click {
            button,
            pressed,
            reply,
        })?
        .map_err(zbus::fdo::Error::Failed)
    }

    /// Open one of the menu bar's menus, or close whatever is open.
    ///
    /// `menu` is `bitui`, `app`, `window`, `control-centre` or `none`.
    async fn open_menu(&self, menu: &str) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::OpenMenu {
            name: menu.to_owned(),
            reply,
        })?
        .map_err(zbus::fdo::Error::Failed)
    }

    /// Read the configuration file again and apply it to the running
    /// desktop.
    ///
    /// Settings calls this after it saves. A config that no longer parses
    /// is refused and the running desktop is left exactly as it was: a
    /// typo should not take a session down.
    async fn reload_config(&self) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::ReloadConfig { reply })?
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Open or close BitUI's own terminal.
    ///
    /// The terminal is drawn by the compositor, so there is otherwise no
    /// way to open one without a pointer or a keybinding — which is what
    /// the integration suite needs.
    async fn terminal(&self, open: bool) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::Terminal { open, reply })?
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Lock the screen.
    ///
    /// The same thing Super+L and the menu item do. Exposed because a
    /// session manager may want to lock on suspend or on idle, and
    /// because it is the only way the integration suite can put the
    /// lock screen up — there is no way to type at a compositor from a
    /// test.
    ///
    /// Fails, with the reason, when there is no way to authenticate:
    /// BitUI refuses to lock a screen it could not unlock.
    async fn lock(&self) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::Lock { reply })?
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Raise and focus a window, as clicking its Dock icon does. A minimized
    /// window is restored first.
    async fn activate_window(&self, id: u32) -> zbus::fdo::Result<()> {
        self.ask(|reply| Request::ActivateWindow { id, reply })?
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Focus moved. The shell swaps the global menu bar on this signal, so it
    /// carries the whole window rather than only an id: one round trip less
    /// on the path a user actually watches.
    #[zbus(signal)]
    pub async fn focus_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        window: Vec<WindowInfo>,
    ) -> zbus::Result<()>;

    /// A window was mapped.
    #[zbus(signal)]
    pub async fn window_added(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        window: WindowInfo,
    ) -> zbus::Result<()>;

    /// A window was unmapped. Its id is never reused.
    #[zbus(signal)]
    pub async fn window_removed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        id: u32,
    ) -> zbus::Result<()>;

    /// The desktop switched between light and dark.
    #[zbus(signal)]
    pub async fn theme_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        theme: String,
    ) -> zbus::Result<()>;

    /// The notch moved, appeared or went away: the menu bar re-lays-out.
    #[zbus(signal)]
    pub async fn notch_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        notch: NotchInfo,
    ) -> zbus::Result<()>;

    /// A window's title, app id or state changed.
    #[zbus(signal)]
    pub async fn window_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        window: WindowInfo,
    ) -> zbus::Result<()>;
}
