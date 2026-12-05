//! Input handling: routing real events to clients, and intercepting BitUI's
//! own keybindings before clients see them.

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
};
use smithay::input::keyboard::{FilterResult, Keysym};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::SERIAL_COUNTER;

use crate::input::bindings::Action;
use crate::input::frame::{dialog_key_for, DialogKey};
use crate::state::BitUiState;

/// What the keyboard filter decided a key press means.
///
/// The filter has to run inside the keyboard's own state so that modifiers
/// and key-repeat bookkeeping stay correct, which is why the modal dialog's
/// keys are recognised there rather than before `keyboard.input`.
enum Intercepted {
    /// A configured BitUI keybinding.
    Binding(Action),
    /// A key while the force-kill dialog is open.
    Dialog(DialogKey),
}

impl BitUiState {
    pub fn process_input_event<B: InputBackend>(&mut self, event: InputEvent<B>) {
        match event {
            InputEvent::Keyboard { event } => self.on_keyboard_key::<B>(event),
            InputEvent::PointerMotionAbsolute { event } => {
                self.on_pointer_motion_absolute::<B>(event)
            }
            InputEvent::PointerButton { event } => self.on_pointer_button::<B>(event),
            InputEvent::PointerAxis { event } => self.on_pointer_axis::<B>(event),
            _ => {}
        }
    }

    fn on_keyboard_key<B: InputBackend>(&mut self, event: B::KeyboardKeyEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = Event::time_msec(&event);
        let keycode = event.key_code();
        let key_state = event.state();

        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };

        // The filter runs inside the keyboard's own state, so modifiers are
        // already applied. Returning `Intercept` keeps the key from the
        // focused client, which is what a compositor binding must do.
        let action = keyboard.input(
            self,
            keycode,
            key_state,
            serial,
            time,
            |state, modifiers, handle| {
                // Check every keysym the key produces, so bindings work on
                // non-US layouts where the symbol depends on the level.
                let candidates: Vec<Keysym> = std::iter::once(handle.modified_sym())
                    .chain(handle.raw_syms().iter().copied())
                    .collect();

                // While the force-kill dialog is open it owns the keyboard,
                // press and release alike. A key that reached the application
                // behind a modal confirmation would be a key typed into a
                // window that is about to be destroyed.
                if state.is_modal() {
                    if key_state != KeyState::Pressed {
                        return FilterResult::Intercept(Intercepted::Dialog(
                            DialogKey::Swallow,
                        ));
                    }
                    let key = candidates
                        .iter()
                        .map(|sym| dialog_key_for(*sym))
                        .find(|key| *key != DialogKey::Swallow)
                        .unwrap_or(DialogKey::Swallow);
                    return FilterResult::Intercept(Intercepted::Dialog(key));
                }

                if key_state != KeyState::Pressed {
                    return FilterResult::Forward;
                }

                for sym in candidates {
                    if let Some(action) = state.keymap.action_for(modifiers, sym) {
                        return FilterResult::Intercept(Intercepted::Binding(action.clone()));
                    }
                }
                FilterResult::Forward
            },
        );

        match action {
            Some(Intercepted::Binding(action)) => self.run_action(action, serial),
            Some(Intercepted::Dialog(key)) => self.on_dialog_key(key),
            None => {}
        }
    }

    /// Carry out a bound action.
    fn run_action(&mut self, action: Action, serial: smithay::utils::Serial) {
        match action {
            Action::Quit => {
                tracing::info!("quit requested from keybinding");
                self.loop_signal.stop();
            }
            Action::CloseWindow => {
                if let Some(window) = self.focused_window() {
                    self.close_window(&window);
                }
            }
            Action::ZoomWindow => {
                if let Some(window) = self.focused_window() {
                    let zoomed = self.is_zoomed(&window);
                    self.zoom_window(&window, !zoomed);
                }
            }
            Action::MinimizeWindow => {
                if let Some(window) = self.focused_window() {
                    self.minimize_window(&window);
                }
            }
            Action::CycleWindows => self.cycle_windows(false, serial),
            Action::CycleWindowsBack => self.cycle_windows(true, serial),
            Action::Spawn(command) => self.spawn(&command),
            Action::ForceKillWindow => {
                if let Some(window) = self.focused_window() {
                    self.request_force_kill(&window);
                }
            }
            Action::Search => {
                tracing::warn!(
                    "search is not implemented yet (M5). It needs the BitUI \
                     shell, which is not built."
                );
            }
        }
    }

    /// Alt+Tab. Cycles through mapped windows and restores minimized ones, so
    /// a minimized window is never unreachable before the Dock exists.
    fn cycle_windows(&mut self, backwards: bool, serial: smithay::utils::Serial) {
        if let Some(window) = self.minimized.first().cloned() {
            self.unminimize_window(&window);
            return;
        }

        let mut windows: Vec<_> = self.space.elements().cloned().collect();
        if windows.len() < 2 {
            if let Some(window) = windows.pop() {
                self.focus_window(&window, serial);
            }
            return;
        }

        let focused = self.focused_window();
        let current = focused
            .as_ref()
            .and_then(|f| windows.iter().position(|w| w == f))
            .unwrap_or(0);

        let next = if backwards {
            (current + windows.len() - 1) % windows.len()
        } else {
            (current + 1) % windows.len()
        };
        let window = windows[next].clone();
        self.focus_window(&window, serial);
    }

    /// Launch a command as a BitUI client.
    ///
    /// Each application is started in its own **systemd transient scope**, so
    /// the RED window control has a process boundary it can empty: helpers,
    /// renderers and daemons the application spawns all land in the same
    /// scope. On a system with no user systemd manager the launch still
    /// happens, in its own session, and force-kill falls back to the process
    /// group (`process::resolve_target`).
    ///
    /// `WAYLAND_DISPLAY` is set on the child, never in our own environment:
    /// the nested backend is itself a Wayland client of the host session (see
    /// the note in `main.rs`).
    pub fn spawn(&mut self, command: &str) {
        let parts = crate::process::split_command(command);
        if parts.is_empty() {
            return;
        }

        let app_id = std::path::Path::new(&parts[0])
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| parts[0].clone());

        self.launch_counter = self.launch_counter.wrapping_add(1);
        let unit = crate::process::scope_unit_name(&app_id, self.launch_counter);

        let env = vec![
            ("WAYLAND_DISPLAY".to_owned(), self.socket_name.clone()),
            ("XDG_CURRENT_DESKTOP".to_owned(), "BitUI".to_owned()),
            // glibc otherwise creates up to 8 malloc arenas per core, which
            // inflates RSS badly on a many-core machine (ARCHITECTURE.md §11).
            ("MALLOC_ARENA_MAX".to_owned(), "2".to_owned()),
        ];

        match crate::process::launch(&parts, Some(&unit), &env) {
            Ok(launched) => tracing::info!(
                pid = launched.pid,
                scope = ?launched.scope,
                "spawned {command}"
            ),
            Err(err) => tracing::warn!("cannot spawn {command}: {err}"),
        }
    }

    fn on_pointer_motion_absolute<B: InputBackend>(
        &mut self,
        event: B::PointerMotionAbsoluteEvent,
    ) {
        let serial = SERIAL_COUNTER.next_serial();

        let Some(output) = self.space.outputs().next().cloned() else {
            return;
        };
        let Some(output_geometry) = self.space.output_geometry(&output) else {
            return;
        };
        let position =
            event.position_transformed(output_geometry.size) + output_geometry.loc.to_f64();
        self.pointer_location = position;

        // The titlebars, the resize halo and the modal dialog belong to the
        // compositor. When the pointer is over one of them, clients are told
        // it has left rather than being sent a hover they cannot explain.
        let owned_by_bitui = self.update_frame_hover(position);
        let under = if owned_by_bitui {
            None
        } else {
            self.surface_under(position)
        };
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: position,
                serial,
                time: event.time_msec(),
            },
        );
        pointer.frame(self);
    }

    fn on_pointer_button<B: InputBackend>(&mut self, event: B::PointerButtonEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let button = event.button_code();
        let state = event.state();
        let time = event.time_msec();
        let location = self.pointer_location;

        // BitUI's own surfaces get the press first, and consume it: a click on
        // a window control is not something the application ever hears about.
        let consumed = match state {
            ButtonState::Pressed => self.on_frame_press(button, location, serial, time),
            ButtonState::Released => self.on_frame_release(button, location),
        };
        if consumed {
            return;
        }

        // Click-to-focus, but only for application windows: clicking the Dock
        // or the menu bar must not make a panel the "active application".
        if state == ButtonState::Pressed {
            match self.window_under(self.pointer_location) {
                Some((window, _)) => self.focus_window(&window, serial),
                None => {
                    let on_layer = self
                        .surface_under(self.pointer_location)
                        .is_some_and(|(target, _)| !target.is_window());
                    if !on_layer {
                        self.clear_focus(serial);
                    }
                }
            }
        }

        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time: event.time_msec(),
            },
        );
        pointer.frame(self);
    }

    fn on_pointer_axis<B: InputBackend>(&mut self, event: B::PointerAxisEvent) {
        let natural = self.config.input.natural_scroll;
        let sign = if natural { -1.0 } else { 1.0 };

        let horizontal = event.amount(Axis::Horizontal);
        let vertical = event.amount(Axis::Vertical);

        let mut frame = AxisFrame::new(event.time_msec()).source(event.source());

        if let Some(h) = horizontal {
            frame = frame.value(Axis::Horizontal, h * sign);
            if let Some(discrete) = event.amount_v120(Axis::Horizontal) {
                frame = frame.v120(Axis::Horizontal, (discrete * sign) as i32);
            }
        }
        if let Some(v) = vertical {
            frame = frame.value(Axis::Vertical, v * sign);
            if let Some(discrete) = event.amount_v120(Axis::Vertical) {
                frame = frame.v120(Axis::Vertical, (discrete * sign) as i32);
            }
        }
        if event.source() == AxisSource::Finger {
            if horizontal == Some(0.0) {
                frame = frame.stop(Axis::Horizontal);
            }
            if vertical == Some(0.0) {
                frame = frame.stop(Axis::Vertical);
            }
        }

        if let Some(pointer) = self.seat.get_pointer() {
            pointer.axis(self, frame);
            pointer.frame(self);
        }
    }
}
