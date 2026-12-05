//! The compositor's half of the D-Bus interface: answering requests and
//! announcing changes.
//!
//! Everything here runs on the compositor's own thread, inside the calloop
//! loop, so it may touch compositor state freely and must not block.

use smithay::desktop::Window;

use super::{Request, WindowInfo, OBJECT_PATH};
use crate::shell::controls::geometry::Control;
use crate::state::{window_data, BitUiState};

impl BitUiState {
    /// Describe a window the way the shell wants to see it.
    pub fn window_info(&self, window: &Window) -> WindowInfo {
        let (app_id, title) = window.toplevel().map_or_else(
            || (String::new(), String::new()),
            |toplevel| {
                smithay::wayland::compositor::with_states(toplevel.wl_surface(), |states| {
                    let data = states
                        .data_map
                        .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                        .map(|d| d.lock().unwrap());
                    match data {
                        Some(data) => (
                            data.app_id.clone().unwrap_or_default(),
                            data.title.clone().unwrap_or_default(),
                        ),
                        None => (String::new(), String::new()),
                    }
                })
            },
        );

        WindowInfo {
            id: self.window_id(window),
            app_id,
            title,
            pid: self.window_pid(window).unwrap_or(0),
            focused: self.focused_window().as_ref() == Some(window),
            minimized: self.minimized.contains(window),
            zoomed: self.is_zoomed(window),
        }
    }

    /// The window with this id, mapped or minimized.
    ///
    /// Minimized windows are included deliberately: a Dock that cannot
    /// un-minimize is not a Dock.
    pub fn window_by_id(&self, id: u32) -> Option<Window> {
        self.space
            .elements()
            .chain(self.minimized.iter())
            .find(|window| self.window_id(window) == id)
            .cloned()
    }

    /// Handle one request from the D-Bus thread.
    ///
    /// Every arm ignores a send error: it only means the caller gave up
    /// waiting, which is their business and not a compositor problem.
    pub fn handle_dbus_request(&mut self, request: Request) {
        match request {
            Request::ListWindows(reply) => {
                let windows: Vec<WindowInfo> = self
                    .space
                    .elements()
                    .chain(self.minimized.iter())
                    .cloned()
                    .collect::<Vec<_>>()
                    .iter()
                    .map(|window| self.window_info(window))
                    .collect();
                let _ = reply.send(windows);
            }
            Request::FocusedWindow(reply) => {
                let focused = self
                    .focused_window()
                    .map(|window| self.window_info(&window));
                let _ = reply.send(focused);
            }
            Request::ActivateControl { id, control, reply } => {
                let _ = reply.send(self.dbus_activate_control(id, &control));
            }
            Request::ActivateWindow { id, reply } => {
                let _ = reply.send(self.dbus_activate_window(id));
            }
        }
    }

    fn dbus_activate_control(&mut self, id: u32, control: &str) -> Result<(), String> {
        let control = match control {
            "force-kill" => Control::ForceKill,
            "close" => Control::Close,
            "minimize" => Control::Minimize,
            "zoom" => Control::Zoom,
            other => {
                return Err(format!(
                    "unknown control {other:?}; expected force-kill, close, \
                     minimize or zoom"
                ))
            }
        };
        let window = self
            .window_by_id(id)
            .ok_or_else(|| format!("no window with id {id}"))?;
        // Exactly what a click on the control does, confirmation included.
        self.activate_control(&window, control);
        Ok(())
    }

    fn dbus_activate_window(&mut self, id: u32) -> Result<(), String> {
        let window = self
            .window_by_id(id)
            .ok_or_else(|| format!("no window with id {id}"))?;
        if self.minimized.contains(&window) {
            self.unminimize_window(&window);
        }
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        self.focus_window(&window, serial);
        Ok(())
    }

    /// Tell the shell that focus moved.
    pub fn announce_focus(&self) {
        let window = self
            .focused_window()
            .map(|window| self.window_info(&window))
            .into_iter()
            .collect::<Vec<_>>();
        self.emit(|emitter| {
            zbus::block_on(super::interface::Compositor::focus_changed(
                emitter,
                window.clone(),
            ))
        });
    }

    /// Tell the shell a window appeared.
    pub fn announce_window_added(&self, window: &Window) {
        let info = self.window_info(window);
        self.emit(|emitter| {
            zbus::block_on(super::interface::Compositor::window_added(
                emitter,
                info.clone(),
            ))
        });
    }

    /// Tell the shell a window went away.
    pub fn announce_window_removed(&self, id: u32) {
        self.emit(|emitter| {
            zbus::block_on(super::interface::Compositor::window_removed(emitter, id))
        });
    }

    /// Tell the shell a window's title, app id or state changed.
    pub fn announce_window_changed(&self, window: &Window) {
        let info = self.window_info(window);
        self.emit(|emitter| {
            zbus::block_on(super::interface::Compositor::window_changed(
                emitter,
                info.clone(),
            ))
        });
    }

    /// Emit a signal, if there is a bus to emit it on.
    ///
    /// Emitting is a write to a socket rather than a round trip, so this does
    /// not block the loop. A failure is logged once at debug and otherwise
    /// ignored: a shell that has gone away must not stop the compositor.
    fn emit<F>(&self, send: F)
    where
        F: FnOnce(&zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>,
    {
        let Some(connection) = self.dbus.as_ref() else {
            return;
        };
        let emitter = match zbus::object_server::SignalEmitter::new(
            connection.inner(),
            OBJECT_PATH,
        ) {
            Ok(emitter) => emitter,
            Err(error) => {
                tracing::debug!(%error, "cannot address the D-Bus object");
                return;
            }
        };
        if let Err(error) = send(&emitter) {
            tracing::debug!(%error, "D-Bus signal not delivered");
        }
    }
}

impl BitUiState {
    /// The id BitUI gave this window, assigning one on first use.
    ///
    /// Ids are never reused, so a shell holding a stale one gets "no window
    /// with id N" rather than acting on whatever window took its place. That
    /// matters most for the one action that cannot be undone.
    pub fn window_id(&self, window: &Window) -> u32 {
        let data = window_data(window);
        let mut data = data.borrow_mut();
        if let Some(id) = data.id {
            return id;
        }
        let id = self.next_window_id.get();
        self.next_window_id.set(id.wrapping_add(1));
        data.id = Some(id);
        id
    }
}
