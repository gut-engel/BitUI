//! `xdg_shell`: application windows and their popups.

use smithay::desktop::{
    find_popup_root_surface, PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy,
    Window,
};
use smithay::output::Output;
use smithay::input::pointer::Focus;
use smithay::input::Seat;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{
    ResizeEdge, State as ToplevelState,
};
use smithay::reexports::wayland_server::protocol::{wl_seat, wl_surface::WlSurface};
use smithay::utils::{Rectangle, Serial};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
    XdgShellState, XdgToplevelSurfaceData,
};

use crate::shell::grab::{check_grab, MoveGrab, ResizeGrab};
use crate::shell::placement;
use crate::state::{window_data, BitUiState};

impl XdgShellHandler for BitUiState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let window = Window::new_wayland_window(surface);

        // Place it, but only commit the position once we know its real size:
        // at this point the client has not been configured, so the size is
        // still zero. The position is finalised in `handle_commit`.
        self.space.map_element(window.clone(), (0, 0), false);
        tracing::debug!(windows = self.space.elements().count(), "toplevel created");
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.position_popup(&surface);
        if let Err(err) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::warn!("cannot track popup: {err}");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.positioner = positioner;
        });
        self.position_popup(&surface);
        surface.send_repositioned(token);
    }

    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Self>::from_resource(&seat) else {
            return;
        };
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else {
            return;
        };
        // The grab's root is whatever owns the popup chain: a window, or a
        // layer surface such as the Dock's context menu.
        let root_target = self
            .window_for_surface(&root)
            .map(crate::focus::FocusTarget::from)
            .unwrap_or_else(|| crate::focus::FocusTarget::layer(root));

        match self.popups.grab_popup(root_target, kind, &seat, serial) {
            Ok(mut grab) => {
                if let Some(keyboard) = seat.get_keyboard() {
                    if keyboard.is_grabbed()
                        && !(keyboard.has_grab(serial)
                            || keyboard.has_grab(grab.previous_serial().unwrap_or(serial)))
                    {
                        grab.ungrab(PopupUngrabStrategy::All);
                        return;
                    }
                    keyboard.set_focus(self, grab.current_grab(), serial);
                    keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
                }
                if let Some(pointer) = seat.get_pointer() {
                    if pointer.is_grabbed()
                        && !(pointer.has_grab(serial)
                            || pointer.has_grab(grab.previous_serial().unwrap_or(serial)))
                    {
                        grab.ungrab(PopupUngrabStrategy::All);
                        return;
                    }
                    pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
                }
            }
            Err(err) => tracing::debug!("popup grab refused: {err}"),
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: wl_seat::WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Self>::from_resource(&seat) else {
            return;
        };
        let wl_surface = surface.wl_surface().clone();
        let Some(start_data) = check_grab(self, &wl_surface, serial) else {
            return;
        };
        let Some(window) = self.window_for_surface(&wl_surface) else {
            return;
        };
        let Some(location) = self.space.element_location(&window) else {
            return;
        };

        let offset = start_data.location - location.to_f64();
        let grab = MoveGrab {
            start_data,
            window,
            offset,
        };
        if let Some(pointer) = seat.get_pointer() {
            pointer.set_grab(self, grab, serial, Focus::Clear);
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        seat: wl_seat::WlSeat,
        serial: Serial,
        edges: ResizeEdge,
    ) {
        let Some(seat) = Seat::<Self>::from_resource(&seat) else {
            return;
        };
        let wl_surface = surface.wl_surface().clone();
        let Some(start_data) = check_grab(self, &wl_surface, serial) else {
            return;
        };
        let Some(window) = self.window_for_surface(&wl_surface) else {
            return;
        };
        let Some(location) = self.space.element_location(&window) else {
            return;
        };

        let (min_size, max_size) = with_states(&wl_surface, |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            (current.min_size, current.max_size)
        });

        let grab = ResizeGrab {
            start_data,
            window: window.clone(),
            edges,
            initial_geometry: Rectangle::new(location, window.geometry().size),
            min_size,
            max_size,
            last_sent: None,
        };
        if let Some(pointer) = seat.get_pointer() {
            pointer.set_grab(self, grab, serial, Focus::Clear);
        }
    }

    /// GREEN, and the client's own maximize request: zoom.
    fn maximize_request(&mut self, surface: ToplevelSurface) {
        let Some(window) = self.window_for_surface(surface.wl_surface()) else {
            surface.send_configure();
            return;
        };
        self.zoom_window(&window, true);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        let Some(window) = self.window_for_surface(surface.wl_surface()) else {
            surface.send_configure();
            return;
        };
        self.zoom_window(&window, false);
    }

    fn fullscreen_request(
        &mut self,
        surface: ToplevelSurface,
        _output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
    ) {
        let Some(output) = self.active_output() else {
            surface.send_configure();
            return;
        };
        // Fullscreen covers the whole output, including the menu bar — unlike
        // zoom, which respects it.
        let Some(geometry) = self.space.output_geometry(&output) else {
            surface.send_configure();
            return;
        };

        // The state and the size go out whether or not there is a window
        // yet. A client may ask for fullscreen before its first commit,
        // and the login screen does: it asks in the same breath as
        // creating its surface. That arrived before the window existed,
        // so the whole request used to be dropped on the floor and the
        // greeter was laid out like an ordinary window — which is to say
        // inset, with the desktop visible around it.
        surface.with_pending_state(|state| {
            state.states.set(ToplevelState::Fullscreen);
            state.size = Some(geometry.size);
        });

        let Some(window) = self.window_for_surface(surface.wl_surface()) else {
            // No window to remember or to move yet. The configure above
            // still goes out, and the commit that maps it will put it on
            // the output rather than cascade it.
            surface.send_configure();
            return;
        };

        let mut data = window_data(&window).borrow_mut();
        if data.pre_zoom_geometry.is_none() {
            data.pre_zoom_geometry = self
                .space
                .element_location(&window)
                .map(|loc| Rectangle::new(loc, window.geometry().size));
        }
        drop(data);

        surface.send_pending_configure();
        self.space.map_element(window, geometry.loc, true);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        let Some(window) = self.window_for_surface(surface.wl_surface()) else {
            surface.send_configure();
            return;
        };
        let restore = window_data(&window).borrow_mut().pre_zoom_geometry.take();
        surface.with_pending_state(|state| {
            state.states.unset(ToplevelState::Fullscreen);
            state.size = restore.map(|r| r.size);
        });
        surface.send_pending_configure();
        if let Some(restore) = restore {
            self.space.map_element(window, restore.loc, true);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            self.minimize_window(&window);
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let window = self
            .space
            .elements()
            .chain(self.minimized.iter())
            .find(|w| w.toplevel() == Some(&surface))
            .cloned();
        if let Some(window) = &window {
            self.announce_window_removed(self.window_id(window));
        }
        let window = self
            .space
            .elements()
            .find(|w| w.toplevel() == Some(&surface))
            .cloned();
        if let Some(window) = window {
            self.withdraw_toplevel(&window);
            self.space.unmap_elem(&window);
        }
        let gone: Vec<_> = self
            .minimized
            .iter()
            .filter(|w| w.toplevel() == Some(&surface))
            .cloned()
            .collect();
        for window in gone {
            self.withdraw_toplevel(&window);
        }
        self.minimized.retain(|w| w.toplevel() != Some(&surface));

        // Hand focus to whatever is now on top, so closing a window does not
        // leave the keyboard pointing at nothing.
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        let next = self.space.elements().next_back().cloned();
        match next {
            Some(next) => self.focus_window(&next, serial),
            None => self.clear_focus(serial),
        }
        tracing::debug!(windows = self.space.elements().count(), "toplevel destroyed");
    }
}

impl BitUiState {
    /// Keep a popup inside the output it belongs to.
    fn position_popup(&self, popup: &PopupSurface) {
        let Some(output) = self.active_output() else {
            return;
        };
        let Some(output_geometry) = self.space.output_geometry(&output) else {
            return;
        };
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(output_geometry);
        });
    }

    /// GREEN: zoom to fill the window zone, or restore to the saved geometry.
    ///
    /// Zoom deliberately respects exclusive layer-shell zones, so a zoomed
    /// window sits below the global menu bar rather than under it. Fullscreen
    /// is the one that covers everything.
    ///
    /// Resize and move an already-zoomed window to fit the current work area.
    ///
    /// Every path that zooms a window goes through here, so there is one
    /// answer to "how big is a zoomed window": the work area minus the
    /// titlebar BitUI draws above it. Getting that wrong in only one of the
    /// callers is how a zoomed window ends up with its own titlebar hidden
    /// behind the menu bar.
    pub fn fit_zoomed_window(&mut self, output: &Output, window: &Window) {
        let zone = self.client_zone(output, window);
        if let Some(toplevel) = window.toplevel() {
            toplevel.with_pending_state(|state| state.size = Some(zone.size));
            toplevel.send_pending_configure();
        }
        self.space.map_element(window.clone(), zone.loc, false);
    }

    pub fn zoom_window(&mut self, window: &Window, zoomed: bool) {
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        let Some(output) = self.active_output() else {
            return;
        };

        if zoomed {
            let current = self
                .space
                .element_location(window)
                .map(|loc| Rectangle::new(loc, window.geometry().size));
            window_data(window).borrow_mut().pre_zoom_geometry = current;

            toplevel.with_pending_state(|state| {
                state.states.set(ToplevelState::Maximized);
            });
            self.fit_zoomed_window(&output, window);
        } else {
            let restore = window_data(window).borrow_mut().pre_zoom_geometry.take();
            toplevel.with_pending_state(|state| {
                state.states.unset(ToplevelState::Maximized);
                state.size = restore.map(|r| r.size);
            });
            toplevel.send_pending_configure();
            if let Some(restore) = restore {
                self.space.map_element(window.clone(), restore.loc, true);
            }
        }
    }

    /// Is this window currently zoomed?
    pub fn is_zoomed(&self, window: &Window) -> bool {
        window
            .toplevel()
            .map(|t| {
                t.with_pending_state(|state| state.states.contains(ToplevelState::Maximized))
            })
            .unwrap_or(false)
    }

    /// YELLOW: minimize. The window is unmapped but kept, so it stays
    /// reachable through window cycling now and the Dock in M4.
    pub fn minimize_window(&mut self, window: &Window) {
        if window_data(window).borrow().minimized {
            return;
        }
        let location = self.space.element_location(window);
        {
            let data = window_data(window);
            let mut data = data.borrow_mut();
            data.minimized = true;
            data.pre_minimize_location = location;
        }
        self.space.unmap_elem(window);
        self.minimized.push(window.clone());

        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        let next = self.space.elements().next_back().cloned();
        match next {
            Some(next) => self.focus_window(&next, serial),
            None => self.clear_focus(serial),
        }
        tracing::debug!(minimized = self.minimized.len(), "window minimized");
    }

    /// Bring a minimized window back.
    pub fn unminimize_window(&mut self, window: &Window) {
        let location = {
            let data = window_data(window);
            let mut data = data.borrow_mut();
            if !data.minimized {
                return;
            }
            data.minimized = false;
            data.pre_minimize_location.take()
        };
        self.minimized.retain(|w| w != window);

        let location = location.unwrap_or_else(|| {
            self.active_output()
                .map(|output| {
                    placement::centre(
                        self.client_zone(&output, window),
                        window.geometry().size,
                    )
                })
                .unwrap_or_default()
        });
        self.space.map_element(window.clone(), location, true);

        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        self.focus_window(window, serial);
    }

    /// GREY: ask the window to close, leaving its lifecycle to the
    /// application. This is *not* force-kill; that is RED, and it lands in M2.
    pub fn close_window(&self, window: &Window) {
        if let Some(toplevel) = window.toplevel() {
            toplevel.send_close();
        }
    }
}

/// Per-commit work for xdg surfaces: send the initial configure, and finish
/// placement once a window has a real size.
pub fn handle_commit(state: &mut BitUiState, surface: &WlSurface) {
    let Some(window) = state.window_for_surface(surface) else {
        return;
    };
    let Some(toplevel) = window.toplevel().cloned() else {
        return;
    };

    let initial_configure_sent = with_states(surface, |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| d.lock().unwrap().initial_configure_sent)
            .unwrap_or(true)
    });

    if !initial_configure_sent {
        toplevel.send_configure();
        return;
    }

    // The client has committed a buffer. If this window has not been placed
    // yet, place it now that its size is known, and give it focus.
    //
    // `placed` is only set once the window actually *has* a size. An earlier
    // version set it on the first commit regardless, so a client whose first
    // post-configure commit still had zero size was never placed, focused or
    // announced to the window list — it rendered, but the Dock would never
    // have seen it.
    let already_placed = window_data(&window).borrow().placed;
    tracing::trace!(already_placed, geometry = ?window.geometry(), "xdg commit");

    // The decoration mode has settled by now, so the window either has a
    // BitUI titlebar from here on or draws its own frame. Placement needs to
    // know which, because a decorated window needs room above it.
    state.sync_controls(&window);

    if !already_placed && window.geometry().size.w > 0 {
        window_data(&window).borrow_mut().placed = true;
        if let Some(output) = state.active_output() {
            // A window that asked to be fullscreen before it had a size
            // is not cascaded into the work area like an ordinary one:
            // it owns the output, origin included.
            let whole_output = state
                .wants_fullscreen(&window)
                .then(|| state.space.output_geometry(&output))
                .flatten();
            let location = match whole_output {
                Some(geometry) => geometry.loc,
                None => {
                    let zone = state.client_zone(&output, &window);
                    let index = state.placement_counter;
                    state.placement_counter = state.placement_counter.wrapping_add(1);
                    placement::cascade(zone, window.geometry().size, index, &state.config.layout)
                }
            };
            state.space.map_element(window.clone(), location, true);
        }
        state.announce_toplevel(&window);
        state.announce_window_added(&window);
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        state.focus_window(&window, serial);
        tracing::debug!(windows = state.space.elements().count(), "toplevel mapped");
    } else if already_placed {
        // Title and app-id usually arrive after the first map.
        state.refresh_toplevel_identity(&window);
        state.announce_window_changed(&window);
    }

    // A window that has moved — or that just gained a titlebar — may now have
    // its frame off the top of the work area. Pull it back rather than leave
    // a window that cannot be dragged.
    if let Some(location) = state.space.element_location(&window) {
        let clamped = state.clamp_window_location(&window, location);
        if clamped != location {
            state.space.map_element(window.clone(), clamped, false);
        }
    }
}
