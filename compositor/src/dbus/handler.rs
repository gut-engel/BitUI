//! The compositor's half of the D-Bus interface: answering requests and
//! announcing changes.
//!
//! Everything here runs on the compositor's own thread, inside the calloop
//! loop, so it may touch compositor state freely and must not block.

use smithay::desktop::Window;

use super::{NotchInfo, Request, WindowInfo, OBJECT_PATH};
use crate::config::Theme;
use crate::shell::controls::geometry::Control;
use crate::shell::controls::paint::Palette;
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
            Request::Notch(reply) => {
                let _ = reply.send(self.notch_info());
            }
            Request::FocusedWindow(reply) => {
                let focused = self
                    .focused_window()
                    .map(|window| self.window_info(&window));
                let _ = reply.send(focused);
            }
            Request::MoveWindow { id, x, y, reply } => {
                let _ = reply.send(self.dbus_move_window(id, x, y));
            }
            Request::ActivateControl { id, control, reply } => {
                let _ = reply.send(self.dbus_activate_control(id, &control));
            }
            Request::Pointer {
                x,
                y,
                vertical,
                horizontal,
                reply,
            } => {
                let _ = reply.send(self.dbus_pointer(x, y, vertical, horizontal));
            }
            Request::Click {
                button,
                pressed,
                reply,
            } => {
                let _ = reply.send(self.dbus_click(button, pressed));
            }
            Request::OpenMenu { name, reply } => {
                let _ = reply.send(self.dbus_open_menu(&name));
            }
            Request::SetTheme { theme, reply } => {
                let _ = reply.send(self.dbus_set_theme(&theme));
            }
            Request::Quit => {
                tracing::info!("quit requested over D-Bus");
                self.loop_signal.stop();
            }
            Request::ReloadConfig { reply } => {
                let _ = reply.send(self.reload_config());
            }
            Request::Terminal { open, reply } => {
                // The terminal is an ordinary application now, so there
                // is nothing here to close: closing its window is the
                // window's business, like every other window's.
                let answer = if open {
                    self.open_terminal();
                    Ok(())
                } else {
                    Err("the terminal is an ordinary window; close it like one".to_owned())
                };
                let _ = reply.send(answer);
            }
            Request::Lock { reply } => {
                let _ = reply.send(self.lock_screen());
            }
            Request::Theme(reply) => {
                let _ = reply.send(theme_name(self.config.appearance.theme).to_owned());
            }
            Request::ActivateWindow { id, reply } => {
                let _ = reply.send(self.dbus_activate_window(id));
            }
        }
    }

    /// Put the pointer somewhere, then scroll there if asked.
    ///
    /// Goes through `move_pointer` and `deliver_axis`, the same two
    /// the real devices use, so what this exercises is what a mouse
    /// exercises.
    fn dbus_pointer(&mut self, x: f64, y: f64, vertical: f64, horizontal: f64) -> Result<(), String> {
        use smithay::backend::input::AxisSource;

        let time = self.start_time.elapsed().as_millis() as u32;
        self.move_pointer((x, y).into(), time);

        if vertical != 0.0 || horizontal != 0.0 {
            // A wheel, so the client sees the notches it would from a
            // mouse rather than a touchpad's pixel drizzle.
            let notches_v = (vertical / 15.0) * 120.0;
            let notches_h = (horizontal / 15.0) * 120.0;
            if self.shell_scroll(vertical, horizontal, Some(notches_v)) {
                return Ok(());
            }
            self.deliver_axis(
                time,
                AxisSource::Wheel,
                (horizontal != 0.0).then_some(horizontal),
                (vertical != 0.0).then_some(vertical),
                (notches_h != 0.0).then_some(notches_h),
                (notches_v != 0.0).then_some(notches_v),
            );
        }
        Ok(())
    }

    /// Press or release a pointer button where the pointer is.
    fn dbus_click(&mut self, button: u32, pressed: bool) -> Result<(), String> {
        use smithay::backend::input::ButtonState;
        use smithay::input::pointer::ButtonEvent;
        use smithay::utils::SERIAL_COUNTER;

        let time = self.start_time.elapsed().as_millis() as u32;
        let serial = SERIAL_COUNTER.next_serial();
        let state = if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        // Focus follows a press, as it does for a real button, or a
        // click would land in a window that is not the one in front.
        if pressed {
            if let Some((window, _)) = self.window_under(self.pointer_location) {
                self.focus_window(&window, serial);
            }
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return Err("no pointer".to_owned());
        };
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
        Ok(())
    }

    fn dbus_move_window(&mut self, id: u32, x: i32, y: i32) -> Result<(), String> {
        let window = self
            .window_by_id(id)
            .ok_or_else(|| format!("no window with id {id}"))?;
        let from = self
            .space
            .element_location(&window)
            .ok_or_else(|| format!("window {id} is not on any screen"))?;
        // Clamped the same way a drag is, so this cannot put a window
        // somewhere a person could not drag it back from.
        let to = self.clamp_window_location(&window, (x, y).into());
        self.space.map_element(window.clone(), to, false);
        // Held along the top, where a person takes hold of a window.
        //
        // Not the middle. Every corner is the same distance from the
        // centre, so a centre grab lags all four by the same amount,
        // and four equal corner offsets are a translation rather than
        // a bend: the window would slide inside its own frame without
        // ever changing shape.
        let size = window.geometry().size;
        let grab = (size.w as f64 / 2.0, 0.0).into();
        self.window_dragged(&window, from, to, grab);
        Ok(())
    }

    fn dbus_activate_control(&mut self, id: u32, control: &str) -> Result<(), String> {
        // The name is checked before the window is looked up, so that a
        // caller with a typo is told about the typo rather than about
        // whichever window it happened to aim at.
        //
        // "force-kill" is not a control any more — RED held down is — but it
        // stays in the interface, because a Dock context menu and a window
        // list both need a way to end an application that has stopped
        // answering, and neither of them has a button to hold.
        let control = match control {
            "force-kill" => None,
            "close" => Some(Control::Close),
            "minimize" => Some(Control::Minimize),
            "zoom" => Some(Control::Zoom),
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

        match control {
            // Exactly what a click on the control does.
            Some(control) => self.activate_control(&window, control),
            // The confirmation path rather than killing outright: unlike
            // holding RED, one D-Bus call is not in itself a deliberate act.
            None => self.request_force_kill(&window),
        }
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

    /// Open a menu by name, as a press on its title does.
    fn dbus_open_menu(&mut self, name: &str) -> Result<(), String> {
        use crate::shell::panel::layout::{Item, Module};
        let item = match name {
            "none" => {
                self.close_popover();
                return Ok(());
            }
            "bitui" | "system" => Item::Mark,
            "app" | "application" => Item::App,
            "window" | "windows" => Item::Windows,
            "control-centre" | "control-center" => Item::Status(Module::Controls),
            "wifi" | "wi-fi" => Item::Status(Module::Wifi),
            "bluetooth" | "bt" => Item::Status(Module::Bluetooth),
            "applications" | "launcher" => {
                self.show_applications();
                return Ok(());
            }
            other => {
                return Err(format!(
                    "unknown menu {other:?}; expected bitui, app, window, \
                     wifi, control-centre, applications or none"
                ))
            }
        };
        self.open_popover(item);
        if !self.popover_open() {
            return Err(
                "the menu bar is not drawn in this session (appearance.panels = false)"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Switch the desktop between light and dark, by name.
    fn dbus_set_theme(&mut self, theme: &str) -> Result<(), String> {
        let theme = match theme {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            "auto" | "automatic" => Theme::Auto,
            other => {
                return Err(format!(
                    "unknown theme {other:?}; expected light, dark or auto"
                ))
            }
        };
        self.set_theme(theme);
        Ok(())
    }

    /// Switch the desktop between light and dark.
    ///
    /// The menu bar's own appearance menu and the shell's D-Bus call come
    /// through here alike, so switching the theme means one thing however it
    /// was asked for.
    pub fn set_theme(&mut self, theme: Theme) {
        if self.config.appearance.theme == theme {
            return;
        }
        self.config.appearance.theme = theme;
        let dark = self.desktop_is_dark();
        self.apply_appearance(dark);

        let name = theme_name(theme).to_owned();
        self.emit(|emitter| {
            zbus::block_on(super::interface::Compositor::theme_changed(
                emitter,
                name.clone(),
            ))
        });
        tracing::info!(theme = %name, "appearance switched");
    }

    /// Repaint everything BitUI draws for a light or dark desktop.
    ///
    /// None of it would repaint on its own: the palette is not part of any
    /// repaint key, so as far as each cached surface is concerned nothing
    /// has changed. This is also the path Automatic takes when the scene
    /// behind the panels crosses over.
    pub fn apply_appearance(&mut self, dark: bool) {
        self.palette_is_dark = dark;
        self.palette = Palette::for_dark(dark);
        for window in self.space.elements() {
            if let Some(controls) = window_data(window).borrow_mut().controls.as_mut() {
                controls.surface.invalidate();
            }
        }
        if let Some(confirm) = self.confirm.as_mut() {
            confirm.surface.invalidate();
        }
        // The menu bar, the Dock and anything open out of them.
        self.panels.invalidate();
        if let Some(open) = self.panels.open.as_mut() {
            open.surface.invalidate();
        }
    }

    /// Where the notch is, for the menu bar.
    ///
    /// The sizes come from the controls' own metrics, so the bar is told what
    /// to reserve by the code that draws it rather than by a number copied
    /// into the shell's configuration.
    pub fn notch_info(&self) -> NotchInfo {
        let docked = self.docked_notch();
        let fallback_x = self
            .active_output()
            .map_or(0, |output| self.window_zone(&output).loc.x);
        let metrics = &self.controls_metrics;
        NotchInfo {
            docked: docked.is_some(),
            x: docked.as_ref().map_or(fallback_x, |(_, rect)| rect.loc.x),
            width: metrics.notch_rect().size.w + metrics.notch_fillet,
            height: metrics.height,
        }
    }

    /// Emit [`Self::notch_info`] if it has changed since the last frame.
    ///
    /// Called once a frame rather than from each of the half-dozen events
    /// that can move a notch — zoom, focus, a window closing, a panel
    /// changing its exclusive zone — because one comparison a frame cannot
    /// go stale, and six call sites eventually would.
    pub fn announce_notch_if_changed(&mut self) {
        let notch = self.notch_info();
        if self.last_notch == Some(notch) {
            return;
        }
        self.last_notch = Some(notch);
        self.emit(|emitter| {
            zbus::block_on(super::interface::Compositor::notch_changed(emitter, notch))
        });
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

/// The name the D-Bus interface uses for a theme, which is also the name the
/// configuration file uses.
fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
        Theme::Auto => "auto",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_theme_names_round_trip_through_the_interface() {
        // The shell sends back what it was given, so the two spellings have
        // to be the same two in both directions.
        for (name, theme) in [("light", Theme::Light), ("dark", Theme::Dark)] {
            assert_eq!(theme_name(theme), name);
        }
    }
}
