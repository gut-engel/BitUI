//! Input handling: routing real events to clients, and intercepting BitUI's
//! own keybindings before clients see them.

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
};
use smithay::input::keyboard::{FilterResult, Keysym};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::input::bindings::Action;
use crate::input::frame::{dialog_key_for, DialogKey};
use crate::shell::panel::LauncherKey;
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
    /// Escape, with a menu or the Control Centre open.
    ClosePopover,
    /// A key typed at the launcher.
    Launcher(LauncherKey),
    /// A key while the screen is locked. Every key, without exception.
    Lock(LockKey),
}

/// What a key does to the lock screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockKey {
    Text(char),
    Backspace,
    Submit,
    /// Escape: forget what has been typed so far.
    Clear,
    /// Everything else. It must still be swallowed — a locked screen
    /// that passes keys to the session behind it is not locked.
    Swallow,
}

/// What a key does to the lock screen, by keysym.
fn lock_key_for(keysym: Keysym, modified: Keysym) -> LockKey {
    use smithay::input::keyboard::keysyms;
    match keysym.raw() {
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => LockKey::Submit,
        keysyms::KEY_BackSpace => LockKey::Backspace,
        keysyms::KEY_Escape => LockKey::Clear,
        _ => match modified.key_char() {
            // A password can contain anything typable; only control
            // characters are excluded, and the lock excludes them again.
            Some(ch) if !ch.is_control() => LockKey::Text(ch),
            _ => LockKey::Swallow,
        },
    }
}

/// What a key does to the launcher. `None` for a key it should ignore
/// entirely — a bare modifier, which must not be typed into the search and
/// must not reach a client either while the grid is up.
fn launcher_key_for(
    keysym: Keysym,
    modified: Keysym,
) -> Option<LauncherKey> {
    use smithay::input::keyboard::keysyms;
    match keysym.raw() {
        keysyms::KEY_Escape => Some(LauncherKey::Close),
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(LauncherKey::Launch),
        keysyms::KEY_BackSpace => Some(LauncherKey::Backspace),
        keysyms::KEY_Right | keysyms::KEY_Down | keysyms::KEY_Page_Down => {
            Some(LauncherKey::Page(1))
        }
        keysyms::KEY_Left | keysyms::KEY_Up | keysyms::KEY_Page_Up => {
            Some(LauncherKey::Page(-1))
        }
        _ => {
            // Whatever the layout says this key produces, as a character.
            let character = modified.key_char()?;
            (!character.is_control()).then_some(LauncherKey::Text(character))
        }
    }
}

/// How far one notch of a wheel scrolls, in pixels.
///
/// A wheel reports notches, not distance, so somebody has to choose
/// the distance. Fifteen is what libinput's own legacy value used and
/// what other compositors settled on, and a client that would rather
/// decide for itself still gets the notch count beside it.
pub const PIXELS_PER_NOTCH: f64 = 15.0;

/// A scroll's distance in pixels, from whichever of the two things a
/// device reports.
///
/// A touchpad gives a distance and no notches. A mouse wheel gives
/// notches and no distance. Clients are sent both, so neither kind of
/// device depends on the other's field being filled in.
pub fn scroll_pixels(amount: Option<f64>, v120: Option<f64>) -> Option<f64> {
    amount.or_else(|| v120.map(|notches| notches / 120.0 * PIXELS_PER_NOTCH))
}


impl BitUiState {
    pub fn process_input_event<B: InputBackend>(&mut self, event: InputEvent<B>) {
        match event {
            InputEvent::Keyboard { event } => self.on_keyboard_key::<B>(event),
            InputEvent::PointerMotionAbsolute { event } => {
                self.on_pointer_motion_absolute::<B>(event)
            }
            // A mouse reports how far it moved, not where it is. Only a
            // touchpad in absolute mode, a tablet or a nested window gives a
            // position, so without this the pointer never moves at all on
            // real hardware.
            InputEvent::PointerMotion { event } => self.on_pointer_motion::<B>(event),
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

                // The lock comes first, before everything, including
                // the modal dialog and every configured binding. A
                // locked screen that honours a keybinding is a locked
                // screen you can take a screenshot of, launch a
                // terminal from, or close a window behind.
                //
                // Releases are swallowed too: forwarding a release for
                // a press the client never saw leaves it with a key it
                // believes is still down.
                if state.lock.is_some() {
                    if key_state != KeyState::Pressed {
                        return FilterResult::Intercept(Intercepted::Lock(LockKey::Swallow));
                    }
                    let key = candidates
                        .iter()
                        .map(|sym| lock_key_for(*sym, handle.modified_sym()))
                        .find(|key| *key != LockKey::Swallow)
                        .unwrap_or(LockKey::Swallow);
                    return FilterResult::Intercept(Intercepted::Lock(key));
                }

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

                // The launcher takes the keyboard whole: every printable
                // key goes into its search, which is the only way typing at
                // it can work without a keybinding eating a letter.
                if state.launcher_open() {
                    let key = candidates
                        .iter()
                        .find_map(|sym| launcher_key_for(*sym, handle.modified_sym()));
                    return match key {
                        Some(key) => FilterResult::Intercept(Intercepted::Launcher(key)),
                        None => FilterResult::Intercept(Intercepted::Launcher(
                            LauncherKey::Text('\0'),
                        )),
                    };
                }


                // An open menu takes Escape, and nothing else: BitUI's
                // menus are not keyboard-driven yet (M3), so every other key
                // goes where it would have gone.
                if state.popover_open()
                    && candidates.contains(&smithay::input::keyboard::keysyms::KEY_Escape.into())
                {
                    return FilterResult::Intercept(Intercepted::ClosePopover);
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
            Some(Intercepted::Lock(key)) => self.on_lock_key(key),
            Some(Intercepted::ClosePopover) => {
                self.popover_escape();
            }
            // The sentinel is what the filter yields for a key that is not
            // text and not a launcher command — there is nothing to do with it.
            Some(Intercepted::Launcher(key)) if key != LauncherKey::Text('\0') => {
                self.launcher_key(key);
            }
            Some(Intercepted::Launcher(_)) => {}
            None => {}
        }
    }

    /// Carry out a bound action.
    fn run_action(&mut self, action: Action, serial: smithay::utils::Serial) {
        match action {
            Action::Terminal => self.open_terminal(),
            Action::Lock => {
                if let Err(why) = self.lock_screen() {
                    // Never silently fail to lock: someone who pressed
                    // this and walked away must know it did not work.
                    // Loud in the log: someone who pressed this and
                    // walked away needs to be able to find out why the
                    // screen was still unlocked when they came back.
                    tracing::error!("{why}");
                }
            }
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
            Action::Launch(id) => {
                // A shortcut that points at something uninstalled is a
                // typo in a config file, not a reason to do nothing
                // quietly: say which one, so it can be fixed.
                if let Err(why) = self.launch_entry(&id) {
                    tracing::error!("{why}");
                }
            }
            Action::ForceKillWindow => {
                if let Some(window) = self.focused_window() {
                    self.request_force_kill(&window);
                }
            }
            Action::Search => {
                // Until there is a search over everything (M5), this opens
                // the applications grid — which has a search field in it,
                // and is what the key is reached for nine times in ten.
                if self.launcher_open() {
                    self.hide_applications();
                } else {
                    self.show_applications();
                }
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
        let Some(output) = self.space.outputs().next().cloned() else {
            return;
        };
        let Some(output_geometry) = self.space.output_geometry(&output) else {
            return;
        };
        let position =
            event.position_transformed(output_geometry.size) + output_geometry.loc.to_f64();
        self.move_pointer(position, event.time_msec());
    }

    /// A relative movement: a mouse, or a touchpad in its usual mode.
    fn on_pointer_motion<B: InputBackend>(&mut self, event: B::PointerMotionEvent) {
        let position = self.clamp_pointer(self.pointer_location + event.delta());
        self.move_pointer(position, event.time_msec());
    }

    /// Keep the pointer on a screen.
    ///
    /// Nothing else does: a relative device reports movement forever, and a
    /// pointer that has left the output is a pointer the user cannot find.
    ///
    /// Against each screen in turn, never against the union's bounding box.
    /// Two screens of different heights side by side make an L, and the
    /// corner of the bounding box that neither screen covers is a place the
    /// pointer could previously be walked into and lost — visible nowhere,
    /// with every click landing on nothing. See `shell::outputs::confine`.
    fn clamp_pointer(&self, position: Point<f64, Logical>) -> Point<f64, Logical> {
        let screens: Vec<_> = self
            .space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .collect();
        crate::shell::outputs::confine(&screens, position)
    }

    /// Put the pointer somewhere, and tell whatever is under it.
    ///
    /// The one path both kinds of pointer device end in, so a mouse and a
    /// touchpad cannot come to disagree about what hovering means.
    pub(crate) fn move_pointer(&mut self, position: Point<f64, Logical>, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        self.pointer_location = position;

        // The window controls, the resize halo and the modal dialog belong to
        // the compositor. When the pointer is over one of them, clients are
        // told it has left rather than being sent a hover they cannot
        // explain.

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
                time,
            },
        );
        pointer.frame(self);
    }

    fn on_pointer_button<B: InputBackend>(&mut self, event: B::PointerButtonEvent) {
        // A locked screen passes nothing to a client. Keys are stopped
        // in the keyboard filter; this is the other half, and without
        // it a click or a scroll would land in whatever window is
        // underneath the lock.
        if self.is_locked() {
            return;
        }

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
        // A locked screen passes nothing to a client. Keys are stopped
        // in the keyboard filter; this is the other half, and without
        // it a click or a scroll would land in whatever window is
        // underneath the lock.
        if self.is_locked() {
            return;
        }

        // No sign is applied here. Natural scrolling is a property of
        // a device, and `input::devices` already asks libinput to
        // apply it per device — the wheel keeps the conventional
        // direction, the touchpad follows the fingers. Flipping the
        // sign again here did both of those harm: it inverted the
        // mouse wheel, which has its own setting and was never asked
        // to invert, and it undid the touchpad's inversion by
        // applying a second one on top.
        let v120_h = event.amount_v120(Axis::Horizontal);
        let v120_v = event.amount_v120(Axis::Vertical);
        let horizontal = scroll_pixels(event.amount(Axis::Horizontal), v120_h);
        let vertical = scroll_pixels(event.amount(Axis::Vertical), v120_v);

        // BitUI's own surfaces get the scroll first, and keep it. They are
        // drawn in front of every window, so a scroll over an open menu
        // that fell through to the client behind it scrolled a document
        // the user could not even see.
        if self.shell_scroll(
            vertical.unwrap_or(0.0),
            horizontal.unwrap_or(0.0),
            v120_v,
        ) {
            return;
        }

        self.deliver_axis(
            event.time_msec(),
            event.source(),
            horizontal,
            vertical,
            v120_h,
            v120_v,
        );
    }

    /// Send a scroll to whatever the pointer is over.
    ///
    /// Split out so that the wheel and the test hook on the bus go
    /// down one path: a hook that built its own frame could pass
    /// while the real thing was broken, which is the opposite of
    /// what it is for.
    pub(crate) fn deliver_axis(
        &mut self,
        time: u32,
        source: AxisSource,
        horizontal: Option<f64>,
        vertical: Option<f64>,
        v120_h: Option<f64>,
        v120_v: Option<f64>,
    ) {
        let mut frame = AxisFrame::new(time).source(source);

        // The two are sent independently. Nesting the notch count
        // inside the pixel distance, as this used to, threw away
        // every mouse wheel event there was: a wheel reports in
        // notches and leaves the pixel distance unset, so the outer
        // `if let` never ran and the client was sent nothing at all.
        // A touchpad reports pixels and no notches, which is why
        // scrolling appeared to work on one device and not the other.
        if let Some(h) = horizontal {
            frame = frame.value(Axis::Horizontal, h);
        }
        if let Some(discrete) = v120_h {
            frame = frame.v120(Axis::Horizontal, discrete as i32);
        }
        if let Some(v) = vertical {
            frame = frame.value(Axis::Vertical, v);
        }
        if let Some(discrete) = v120_v {
            frame = frame.v120(Axis::Vertical, discrete as i32);
        }
        if source == AxisSource::Finger {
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

#[cfg(test)]
mod scroll_tests {
    use super::{scroll_pixels, PIXELS_PER_NOTCH};

    /// A mouse wheel reports notches and leaves the distance unset.
    ///
    /// This is the shape of a real wheel event, and it used to come
    /// out of the compositor as nothing whatsoever: the notch count
    /// was only forwarded when a distance had been reported too, and
    /// a wheel never reports one. Scrolling worked on a touchpad and
    /// did nothing at all on a mouse.
    #[test]
    fn a_wheel_that_reports_only_notches_still_scrolls() {
        let pixels = scroll_pixels(None, Some(120.0)).expect("one notch is a distance");
        assert_eq!(pixels, PIXELS_PER_NOTCH);

        // Backwards, and in smaller steps than a whole notch, which
        // a high-resolution wheel does report.
        assert_eq!(scroll_pixels(None, Some(-120.0)), Some(-PIXELS_PER_NOTCH));
        assert_eq!(scroll_pixels(None, Some(60.0)), Some(PIXELS_PER_NOTCH / 2.0));
    }

    /// A touchpad reports a distance and no notches, and is left alone.
    #[test]
    fn a_touchpad_keeps_the_distance_it_reported() {
        assert_eq!(scroll_pixels(Some(37.5), None), Some(37.5));
        // A device that reports both is believed about the distance.
        assert_eq!(scroll_pixels(Some(4.0), Some(120.0)), Some(4.0));
    }

    /// A device that reports neither is not invented for.
    #[test]
    fn nothing_reported_is_nothing_sent() {
        assert_eq!(scroll_pixels(None, None), None);
    }
}
