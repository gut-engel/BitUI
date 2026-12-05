//! The `org.bitui.Compositor1` object.
//!
//! Every method here does the same three things: package the request, hand it
//! to the compositor's thread, and wait for the answer with a timeout. The
//! methods hold no state of their own, so there is no second source of truth
//! about what windows exist.

use std::sync::mpsc;

use zbus::interface;

use super::{Request, WindowInfo, REPLY_TIMEOUT};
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

    /// Activate one of the four window controls on a window.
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

    /// A window's title, app id or state changed.
    #[zbus(signal)]
    pub async fn window_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        window: WindowInfo,
    ) -> zbus::Result<()>;
}
