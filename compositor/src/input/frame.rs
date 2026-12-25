//! Pointer interaction with the parts of the screen the compositor owns: the
//! three window controls, the resize halo, and the force-kill dialog.
//!
//! None of this belongs to any client, so the rule throughout is that when
//! the pointer is over one of BitUI's own surfaces, clients are told the
//! pointer has left. Otherwise an application would see a hover under a
//! control it cannot even see.
//!
//! BitUI takes as little of a window as it possibly can: the four hit areas
//! in the top-left corner, and nothing else. A click one pixel outside them —
//! even inside the overlay the controls are painted on — belongs to the
//! application.
//!
//! # Moving and resizing, without a titlebar
//!
//! There is no strip to drag, so windows are moved with `Super`+drag and
//! resized with `Super`+right-drag from anywhere on the window, alongside the
//! invisible resize halo at the window's edge. `Super` is the modifier every
//! Linux window manager uses for this, and it is the only one no toolkit
//! claims for itself.
//!
//! # Press and release, not click
//!
//! A control acts on *release over the same control it was pressed on*. That
//! is how every other desktop behaves, and it is the only reason a user who
//! presses RED by mistake can slide the pointer away and let go safely. For
//! the one control that destroys work, that escape route matters.

use smithay::desktop::Window;
use smithay::input::pointer::{Focus, GrabStartData};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as ToplevelState;
use smithay::utils::{Logical, Point, Rectangle, Serial};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::SurfaceCachedState;

use crate::shell::confirm::ConfirmButton;
use crate::shell::grab::{MoveGrab, ResizeGrab};
use crate::shell::controls::geometry::{Control, FrameHit};
use crate::shell::cursor::Shape;
use crate::state::BitUiState;

/// The left and right mouse buttons, as Linux input reports them.
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// What the dialog does with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKey {
    /// Escape: dismiss without killing anything.
    Cancel,
    /// Return or space: act on the current selection.
    Activate,
    /// Tab: move to the other button.
    Next,
    /// Left or right arrow: select a specific button.
    Select(ConfirmButton),
    /// Any other key, while the dialog is open. Swallowed: a modal dialog
    /// that lets keystrokes through to the application behind it is not modal.
    Swallow,
}

impl BitUiState {
    /// Is the compositor's own modal dialog open?
    pub fn is_modal(&self) -> bool {
        self.confirm.is_some()
    }

    /// Update hover state for the pointer's new position.
    ///
    /// Returns `true` when the pointer is over something BitUI owns, in which
    /// case the caller must pass `None` as the pointer focus so clients see a
    /// leave rather than a hover they cannot explain.
    pub fn update_frame_hover(&mut self, point: Point<f64, Logical>) -> bool {
        // The dialog is modal: while it is open the pointer belongs to it,
        // wherever it is.
        if let Some(dialog) = self.confirm.as_ref() {
            let hovered = dialog.button_at(point);
            if let Some(dialog) = self.confirm.as_mut() {
                dialog.appearance.hovered = hovered;
            }
            self.clear_controls_hover(None);
            self.frame_cursor = Some(Shape::Arrow);
            return true;
        }

        match self.controls_under(point) {
            Some((window, hovered)) => {
                // A docked notch sits inside the menu bar's strip and is
                // drawn in front of it, so the window's controls win there.
                self.panels.bar_hovered = None;
                self.panels.dock_hovered = None;
                self.set_controls_hover(&window, true, hovered);
                self.clear_controls_hover(Some(&window));
                // Everything drawn on the notch is BitUI's, controls and the
                // gaps between them alike, because the notch is opaque: the
                // application's own pixels there are hidden, and a click that
                // reached them would hit something the user cannot see.
                // Without a notch only the controls themselves are BitUI's,
                // and the rest of that corner stays the application's.
                let owned = hovered.is_some() || self.notch_under(point);
                self.frame_cursor = owned.then_some(Shape::Arrow);
                owned
            }
            None => {
                self.clear_controls_hover(None);
                // BitUI's own menu bar and Dock, which are in front of every
                // window: the pointer is theirs while it is over them, so no
                // client sees a hover it cannot explain.
                if self.update_panel_hover(point) {
                    self.frame_cursor = Some(Shape::Arrow);
                    return true;
                }
                // The resize halo is BitUI's too, but it sits in the gap
                // between windows where no client is listening anyway, so the
                // pointer is not taken from clients for it — only the shape
                // is, which is the whole point of a halo you cannot see.
                self.frame_cursor = self
                    .resize_halo_under(point)
                    .map(|(_, edges)| Shape::for_resize(edges));
                false
            }
        }
    }

    /// Is `Super` held right now?
    fn super_held(&self) -> bool {
        self.seat
            .get_keyboard()
            .map(|keyboard| keyboard.modifier_state().logo)
            .unwrap_or(false)
    }

    /// A pointer button went down. Returns `true` when BitUI consumed it and
    /// the press must not reach any client.
    pub fn on_frame_press(
        &mut self,
        button: u32,
        location: Point<f64, Logical>,
        serial: Serial,
        time: u32,
    ) -> bool {
        if self.is_modal() {
            if button == BTN_LEFT {
                let pressed = self
                    .confirm
                    .as_ref()
                    .and_then(|dialog| dialog.button_at(location));
                if let Some(dialog) = self.confirm.as_mut() {
                    dialog.appearance.pressed = pressed;
                    if let Some(button) = pressed {
                        dialog.appearance.selected = button;
                    }
                }
            }
            // Every press is consumed while modal, including one outside the
            // dialog: clicking past a confirmation must not reach the
            // application that is about to be killed.
            return true;
        }

        // Super+drag moves, Super+right-drag resizes — from anywhere on the
        // window, because there is no titlebar to aim at.
        if self.super_held() && matches!(button, BTN_LEFT | BTN_RIGHT) {
            if let Some((window, _)) = self.window_under(location) {
                self.focus_window(&window, serial);
                if button == BTN_LEFT {
                    self.start_move_grab(&window, location, serial, time);
                } else {
                    let edges = self.nearest_corner(&window, location);
                    self.start_resize_grab(&window, edges, location, serial, time);
                }
                return true;
            }
        }

        // The menu bar and the Dock, before any window: they are drawn in
        // front of every one of them. A docked notch is drawn in front of
        // the bar in turn, so anything the window frame claims wins here.
        let on_frame = self.frame_under(location).is_some() || self.notch_under(location);
        if !on_frame {
            if button == BTN_LEFT {
                if self.on_panel_press(location) {
                    return true;
                }
            } else if self.panel_under(location).is_some() {
                // The right-click menus belong to M4's Dock menus; until
                // then the press stops here rather than reaching a client
                // whose pixels the panel is covering.
                return true;
            }
        }

        if button != BTN_LEFT {
            // Right and middle clicks on a control are reserved for the window
            // menu, which arrives with the Dock's context menus in M4. Until
            // then they are consumed on BitUI's own pixels rather than being
            // passed to a client that does not own them.
            return matches!(self.frame_under(location), Some((_, FrameHit::Control(_))))
                || self.notch_under(location);
        }

        match self.frame_under(location) {
            Some((window, FrameHit::Control(control))) => {
                self.focus_window(&window, serial);
                self.set_controls_pressed(&window, Some(control));
                true
            }
            Some((_, FrameHit::Resize(_))) => false,
            None => match self.resize_halo_under(location) {
                Some((window, edges)) => {
                    self.focus_window(&window, serial);
                    self.start_resize_grab(&window, edges, location, serial, time);
                    true
                }
                // The bare strip of notch past the last control is the
                // window's handle: a press there focuses the window and
                // starts moving it, which is what a titlebar would do if
                // these windows had one.
                None => match self.drag_handle_under(location) {
                    Some(window) => {
                        self.focus_window(&window, serial);
                        if self.is_double_click(time, location) {
                            // Two clicks on the handle zoom the window, as
                            // two clicks on a titlebar always have.
                            let zoomed = self.is_zoomed(&window);
                            self.zoom_window(&window, !zoomed);
                        } else {
                            self.start_move_grab(&window, location, serial, time);
                        }
                        true
                    }
                    // A press on the notch but between the controls. It
                    // focuses the window and stops there: it must not reach
                    // the application, whose pixels the notch is covering.
                    None => match self.controls_under(location) {
                        Some((window, _)) if self.notch_under(location) => {
                            self.focus_window(&window, serial);
                            true
                        }
                        _ => false,
                    },
                },
            },
        }
    }

    /// A pointer button came up. Returns `true` when BitUI consumed it.
    pub fn on_frame_release(
        &mut self,
        button: u32,
        location: Point<f64, Logical>,
    ) -> bool {
        if self.is_modal() {
            if button != BTN_LEFT {
                return true;
            }
            let pressed = self.confirm.as_ref().and_then(|d| d.appearance.pressed);
            let over = self.confirm.as_ref().and_then(|d| d.button_at(location));
            if let Some(dialog) = self.confirm.as_mut() {
                dialog.appearance.pressed = None;
            }
            // Only a release over the button the press landed on acts.
            if let (Some(pressed), Some(over)) = (pressed, over) {
                if pressed == over {
                    self.activate_confirmation(over);
                }
            }
            return true;
        }

        if button != BTN_LEFT {
            return false;
        }

        // A gesture that began on the menu bar or the Dock ends there.
        if self.on_panel_release(location) {
            return true;
        }

        // Find the window with a pressed control, wherever the pointer is now.
        let pressed = self
            .space
            .elements()
            .cloned()
            .collect::<Vec<Window>>()
            .into_iter()
            .find_map(|window| {
                self.controls_pressed(&window).map(|control| (window, control))
            });

        let Some((window, control)) = pressed else {
            return false;
        };
        self.set_controls_pressed(&window, None);

        // Did the release land on the same control? If not, the user changed
        // their mind, and nothing happens.
        let still_on_it = matches!(
            self.frame_under(location),
            Some((ref hit_window, FrameHit::Control(hit_control)))
                if *hit_window == window && hit_control == control
        );
        if still_on_it {
            self.activate_control(&window, control);
        }
        true
    }

    /// Carry out a control.
    pub fn activate_control(&mut self, window: &Window, control: Control) {
        tracing::debug!(control = control.name(), "window control activated");
        match control {
            Control::Close => self.close_window(window),
            Control::Minimize => self.minimize_window(window),
            Control::Zoom => {
                let zoomed = self.is_zoomed(window);
                self.zoom_window(window, !zoomed);
            }
        }
    }

    /// Which corner of a window a point is nearest, as resize edges.
    ///
    /// Used by `Super`+right-drag: the window grows from the corner the
    /// pointer is closest to, which is what makes the gesture predictable
    /// without a visible handle to aim at.
    fn nearest_corner(
        &self,
        window: &Window,
        point: Point<f64, Logical>,
    ) -> crate::shell::controls::geometry::ResizeEdgeBits {
        use crate::shell::controls::geometry::ResizeEdgeBits as Edges;
        let Some(geometry) = self.space.element_geometry(window) else {
            return Edges(Edges::BOTTOM.0 | Edges::RIGHT.0);
        };
        let middle_x = geometry.loc.x as f64 + geometry.size.w as f64 / 2.0;
        let middle_y = geometry.loc.y as f64 + geometry.size.h as f64 / 2.0;
        let horizontal = if point.x < middle_x { Edges::LEFT } else { Edges::RIGHT };
        let vertical = if point.y < middle_y { Edges::TOP } else { Edges::BOTTOM };
        Edges(horizontal.0 | vertical.0)
    }

    /// Is this press the second of a double click — soon enough after the
    /// last one, and close enough to it?
    ///
    /// The distance matters as much as the time: two clicks a second apart
    /// in the same spot are a double click, and two clicks in quick
    /// succession a hand's width apart are two clicks.
    fn is_double_click(&mut self, time: u32, location: Point<f64, Logical>) -> bool {
        const INTERVAL: u32 = 400;
        const SLOP: f64 = 6.0;
        let double = self.last_click.is_some_and(|(last_time, last_at)| {
            time.saturating_sub(last_time) <= INTERVAL
                && (location.x - last_at.x).abs() <= SLOP
                && (location.y - last_at.y).abs() <= SLOP
        });
        // A double click is not the first half of a triple one: forgetting
        // it here is what stops three clicks zooming twice.
        self.last_click = if double {
            None
        } else {
            Some((time, location))
        };
        double
    }

    /// Start dragging a window.
    ///
    /// The grab is created by the compositor rather than at a client's
    /// request, so there is no client serial to validate: BitUI saw the press
    /// with `Super` held, which is the authorisation.
    pub(crate) fn start_move_grab(
        &mut self,
        window: &Window,
        location: Point<f64, Logical>,
        serial: Serial,
        time: u32,
    ) {
        // Dragging a zoomed window restores it first, so it can be moved at
        // all — a maximised window that follows the pointer while still
        // filling the screen is not useful.
        if self.is_zoomed(window) {
            self.zoom_window(window, false);
        }

        let Some(window_location) = self.space.element_location(window) else {
            return;
        };
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };

        let grab = MoveGrab {
            start_data: GrabStartData {
                focus: None,
                button: BTN_LEFT,
                location,
            },
            window: window.clone(),
            offset: location - window_location.to_f64(),
        };
        let _ = time;
        pointer.set_grab(self, grab, serial, Focus::Clear);
    }

    /// Start resizing a window from its invisible halo.
    fn start_resize_grab(
        &mut self,
        window: &Window,
        edges: crate::shell::controls::geometry::ResizeEdgeBits,
        location: Point<f64, Logical>,
        serial: Serial,
        time: u32,
    ) {
        // A zoomed window is not resizable: its size is the work area's.
        if self.is_zoomed(window) {
            return;
        }
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        if toplevel
            .with_pending_state(|state| state.states.contains(ToplevelState::Fullscreen))
        {
            return;
        }
        let Some(window_location) = self.space.element_location(window) else {
            return;
        };
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };

        let (min_size, max_size) = with_states(toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            (current.min_size, current.max_size)
        });

        let grab = ResizeGrab {
            start_data: GrabStartData {
                focus: None,
                button: BTN_LEFT,
                location,
            },
            window: window.clone(),
            edges: edges.to_resize_edge(),
            initial_geometry: Rectangle::new(window_location, window.geometry().size),
            min_size,
            max_size,
            last_sent: None,
        };
        let _ = time;
        pointer.set_grab(self, grab, serial, Focus::Clear);
    }

    /// Act on a key while the modal dialog is open.
    pub fn on_dialog_key(&mut self, key: DialogKey) {
        match key {
            DialogKey::Cancel => self.cancel_confirmation(),
            DialogKey::Activate => {
                if let Some(selected) = self.confirm.as_ref().map(|d| d.appearance.selected) {
                    self.activate_confirmation(selected);
                }
            }
            DialogKey::Next => self.cycle_confirmation(),
            DialogKey::Select(button) => self.select_confirmation(button),
            DialogKey::Swallow => {}
        }
    }
}

/// Which dialog action a keysym means, or `None` if the dialog is not open.
///
/// A free function, so the mapping can be checked without a compositor.
pub fn dialog_key_for(keysym: smithay::input::keyboard::Keysym) -> DialogKey {
    use smithay::input::keyboard::keysyms;

    match keysym.raw() {
        keysyms::KEY_Escape => DialogKey::Cancel,
        keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space => DialogKey::Activate,
        keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab => DialogKey::Next,
        // The buttons are stacked, so up and down are the natural keys; left
        // and right are accepted too, because muscle memory from a side-by-side
        // dialog should not select the destructive answer by surprise.
        keysyms::KEY_Up | keysyms::KEY_Left => DialogKey::Select(ConfirmButton::Cancel),
        keysyms::KEY_Down | keysyms::KEY_Right => DialogKey::Select(ConfirmButton::ForceKill),
        _ => DialogKey::Swallow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::input::keyboard::{keysyms, Keysym};

    #[test]
    fn escape_cancels_and_return_activates() {
        assert_eq!(
            dialog_key_for(Keysym::new(keysyms::KEY_Escape)),
            DialogKey::Cancel
        );
        assert_eq!(
            dialog_key_for(Keysym::new(keysyms::KEY_Return)),
            DialogKey::Activate
        );
        assert_eq!(
            dialog_key_for(Keysym::new(keysyms::KEY_KP_Enter)),
            DialogKey::Activate
        );
    }

    #[test]
    fn tab_moves_between_the_buttons_and_the_arrows_pick_one() {
        assert_eq!(dialog_key_for(Keysym::new(keysyms::KEY_Tab)), DialogKey::Next);
        for safe in [keysyms::KEY_Up, keysyms::KEY_Left] {
            assert_eq!(
                dialog_key_for(Keysym::new(safe)),
                DialogKey::Select(ConfirmButton::Cancel)
            );
        }
        for destructive in [keysyms::KEY_Down, keysyms::KEY_Right] {
            assert_eq!(
                dialog_key_for(Keysym::new(destructive)),
                DialogKey::Select(ConfirmButton::ForceKill)
            );
        }
    }

    #[test]
    fn an_ordinary_key_is_swallowed_rather_than_reaching_the_application() {
        // The dialog is modal. Typing into the window behind a confirmation
        // that is about to destroy it would be worse than useless.
        for raw in [keysyms::KEY_a, keysyms::KEY_F5, keysyms::KEY_y, keysyms::KEY_n] {
            assert_eq!(dialog_key_for(Keysym::new(raw)), DialogKey::Swallow);
        }
    }

    #[test]
    fn no_key_maps_to_force_quit_on_its_own() {
        // There must be no single keystroke that force-kills: the selection
        // starts on Cancel, so Return is safe, and nothing else activates.
        let dangerous = (0x20..0x200u32)
            .chain([keysyms::KEY_Return, keysyms::KEY_KP_Enter, keysyms::KEY_space])
            .filter(|raw| {
                matches!(
                    dialog_key_for(Keysym::new(*raw)),
                    DialogKey::Select(ConfirmButton::ForceKill)
                )
            })
            .count();
        // Only the right arrow, which selects without activating.
        assert_eq!(dangerous, 0, "a printable key selects Force Quit");
    }
}
