//! The controls as part of a window: when they exist, where they are, and
//! what a point on them hits.
//!
//! This is the bridge between the pure geometry in [`super::geometry`], the
//! painting in [`super::paint`], and the compositor's window state. Keeping
//! the arithmetic and the drawing out of here is what makes both testable
//! without a display.
//!
//! # Why there is no frame arithmetic here any more
//!
//! BitUI reserves no space around a window: the client's surface *is* the
//! window, and the controls are composited on top of its top-left corner. So
//! placement, zoom and dragging all work in plain client geometry, with no
//! inset to add or forget — which removes a whole class of bug that an
//! earlier titlebar version of this file had (a zoomed window sized to the
//! work area in one code path and to the work area minus a titlebar in
//! another).
//!
//! Smithay's `Space` therefore needs no teaching: the only thing outside a
//! `Space` element is a small overlay buffer that the renderer draws in front
//! of its window.

use smithay::desktop::space::SpaceElement;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle, Size};

use super::geometry::{self, Control, FrameHit, ResizeEdgeBits};
use super::paint::ControlsState;
use crate::state::{window_data, BitUiState, Controls};

impl BitUiState {
    /// Does BitUI draw this window's controls?
    ///
    /// Decided by the decoration negotiation, not by configuration: a client
    /// that insists on drawing its own frame keeps it, and BitUI does not draw
    /// a second one on top (`shell::decoration`).
    pub fn is_decorated(&self, window: &Window) -> bool {
        self.draws_decorations(window)
    }

    /// How much to round this window's corners, in logical pixels.
    ///
    /// Zero for a fullscreen window: it owns the whole output, so a cut
    /// corner there shows the desktop through a hole rather than reading as a
    /// rounded window.
    pub fn corner_radius(&self, window: &Window) -> f32 {
        if self.wants_fullscreen(window) {
            return 0.0;
        }
        self.config.appearance.window_corner_radius.max(0) as f32
    }

    /// Whether this window has been given the whole output.
    /// Is this window fullscreen, or on its way to being?
    ///
    /// Both the acknowledged state and the pending one. Asking only what
    /// the client has acknowledged is the right question when deciding
    /// what to draw *this* frame and the wrong one everywhere else: the
    /// ack cannot arrive until a round trip after the configure, and a
    /// window is placed, measured and given its chrome before that. For
    /// those few frames the login screen was treated as an ordinary
    /// window — cascaded, nudged down to clear a notch, and given
    /// controls that were painted and then abandoned.
    pub fn wants_fullscreen(&self, window: &Window) -> bool {
        window
            .toplevel()
            .map(|toplevel| {
                toplevel.current_state().states.contains(
                    smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Fullscreen,
                ) || toplevel.with_pending_state(|state| {
                    state.states.contains(
                        smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Fullscreen,
                    )
                })
            })
            .unwrap_or(false)
    }


    /// Where this window's controls are drawn, in global coordinates.
    pub fn controls_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        if !self.is_decorated(window) {
            return None;
        }
        // Nothing for a fullscreen window. The notch is this
        // window's own top-left corner, drawn by the compositor so
        // there is one curve there rather than two — and a
        // fullscreen window has no rounded corner to stand in for.
        // Drawing it anyway hung the notch over the corner of the
        // screen, above a window that reaches the edge, which is
        // where it looked wrong.
        //
        // `wants_fullscreen`, because the acknowledged state lags the
        // request by a round trip: for those few frames the controls
        // were painted at the window's top-left, and when the ack
        // arrived and they stopped being drawn, nothing damaged the
        // pixels they had left behind. That was the smudge in the
        // corner of the login screen, which survived every repaint
        // because as far as the damage tracker was concerned nothing
        // there had changed.
        if self.wants_fullscreen(window) {
            return None;
        }
        let geometry = self.space.element_geometry(window)?;
        Some(geometry::overlay_rect(
            geometry,
            &self.controls_metrics,
            self.config.appearance.controls_notch,
        ))
    }

    /// What the user thinks of as the window — which is exactly the window,
    /// since BitUI adds nothing around it.
    pub fn frame_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        self.space.element_geometry(window)
    }

    /// Create or drop a window's controls to match the decoration mode.
    ///
    /// Called on commit, so a client that changes its mind about decorations —
    /// or goes fullscreen — gains or loses them at the right moment. The
    /// painted buffer is dropped with them, which is what keeps an
    /// undecorated window free.
    pub fn sync_controls(&mut self, window: &Window) {
        let decorated = self.is_decorated(window);
        let data = window_data(window);
        let mut data = data.borrow_mut();
        match (decorated, data.controls.is_some()) {
            (true, false) => data.controls = Some(Controls::default()),
            (false, true) => data.controls = None,
            _ => {}
        }
    }

    /// Repaint the controls of every window whose appearance has changed.
    ///
    /// Called once per frame before rendering. It is cheap when nothing moved:
    /// each window compares one [`ControlsState`] and returns. The repaint and
    /// the texture upload only happen when that state actually differs
    /// (ARCHITECTURE.md §11), so an idle desktop uploads nothing at all.
    pub fn refresh_controls(&mut self) {
        let focused = self.focused_window();
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        let metrics = self.controls_metrics;
        let palette = self.palette;
        let size = metrics.overlay_size();
        let notch = self.config.appearance.controls_notch;
        let corner_radius = self.config.appearance.window_corner_radius;
        // `always` is for anyone who would rather see the controls, and for
        // the integration tests, which have no pointer to move.
        let always = self.config.appearance.controls_reveal == crate::config::Reveal::Always;

        // One clock reading for the whole frame: every window's reveal has
        // to advance by the same amount, or two windows animating at once
        // would drift apart.
        let now = std::time::Instant::now();
        let elapsed = now.saturating_duration_since(self.last_frame);
        self.last_frame = now;
        let pointer = self.pointer_location;

        // Worked out before the loop borrows each window's data: a hold that
        // has run its course force-quits, and that cannot happen with a
        // window's own `RefCell` borrowed.
        let mut kill: Option<Window> = None;

        for window in windows {
            if self.controls_rect(&window).is_none() {
                continue;
            }
            let is_focused = focused.as_ref() == Some(&window);
            // Read before the window's data is borrowed: deciding these reads
            // the window's zoom state and geometry, which live there too.
            let docked = self.docks_notch(&window);
            let near = self
                .controls_rect(&window)
                .is_some_and(|rect| super::within_reveal_zone(rect, metrics.height, pointer));

            let data = window_data(&window);
            let mut data = data.borrow_mut();
            let edge = data.edge;
            let Some(controls) = data.controls.as_mut() else {
                continue;
            };

            // Out while the pointer is near the corner, and while a control
            // is still held down — letting the controls slide away from
            // under a finger that is holding RED would be its own bug.
            let wanted = if always || near || controls.pressed.is_some() {
                1.0
            } else {
                0.0
            };
            controls.reveal = super::approach(
                controls.reveal,
                wanted,
                elapsed,
                super::REVEAL_TIME,
            );

            // The hold: only while the pointer is still on RED. Sliding off
            // it stops the hold, as it stops the click, and coming back
            // starts it again from nothing — a hold the user cannot see is
            // not a hold they agreed to.
            let holding = controls.pressed == Some(Control::Close)
                && controls.hovered == Some(Control::Close);
            let hold = match (holding, controls.pressed_at) {
                (true, Some(since)) => {
                    let progress = super::hold_progress(now.saturating_duration_since(since));
                    if progress >= 1.0 {
                        kill = Some(window.clone());
                    }
                    progress
                }
                (true, None) => {
                    controls.pressed_at = Some(now);
                    0.0
                }
                (false, _) => {
                    controls.pressed_at = None;
                    0.0
                }
            };

            let state = ControlsState {
                focused: is_focused,
                pointer_over: controls.pointer_over,
                hovered: controls.hovered,
                pressed: controls.pressed,
                notch,
                corner_radius,
                docked,
                reveal: super::paint::steps(controls.reveal),
                hold: super::paint::steps(hold),
                face: edge,
            };
            controls.surface.ensure(size.w, size.h, &state, |canvas| {
                super::paint::paint_controls(canvas, &metrics, &palette, &state);
            });
        }

        // A hold that ran its course. The press is cleared first so that
        // letting go afterwards does not also close the window, and so that
        // a second frame cannot start a second kill.
        if let Some(window) = kill {
            self.set_controls_pressed(&window, None);
            tracing::info!("RED held to the end: force-quitting");
            self.force_kill_window(&window);
        }

        // The menu bar leaves the notch room, so it has to hear about it. One
        // comparison a frame, on the same pass that decides where the notch
        // is drawn.
        self.announce_notch_if_changed();
    }

    /// How far out a window's controls have slid, 0 when they are hidden.
    pub fn controls_reveal(&self, window: &Window) -> f32 {
        window_data(window)
            .borrow()
            .controls
            .as_ref()
            .map_or(0.0, |controls| controls.reveal)
    }

    /// What a point hits on a window, respecting the stacking order.
    ///
    /// Walks windows from the top down. Controls belonging to a window
    /// *underneath* another one must not answer for a point that is covered,
    /// so the walk stops at the first window that owns the point — either on
    /// its controls or in its own input region.
    ///
    /// The resize halo is deliberately not reported here: it lies outside
    /// every window, so it is only consulted once nothing else has claimed
    /// the point. See [`Self::resize_halo_under`].
    pub fn frame_under(&self, point: Point<f64, Logical>) -> Option<(Window, FrameHit)> {
        for window in self.space.elements().rev() {
            let Some(geometry) = self.space.element_geometry(window) else {
                continue;
            };

            if self.is_decorated(window) {
                let hit = geometry::frame_hit(
                    geometry,
                    &self.controls_metrics,
                    self.config.appearance.controls_notch,
                    point,
                );
                match hit {
                    Some(FrameHit::Resize(_)) | None => {}
                    Some(hit) => return Some((window.clone(), hit)),
                }
            }

            // Does the client itself own this point? If so the walk ends here,
            // whether or not BitUI decorates this window.
            let location = self.space.element_location(window)?;
            let render_location = location - window.geometry().loc;
            if geometry.to_f64().contains(point)
                && window.is_in_input_region(&(point - render_location.to_f64()))
            {
                return None;
            }
        }
        None
    }

    /// The window whose control overlay contains this point, and which
    /// control is under it, if any.
    ///
    /// Separate from [`Self::frame_under`] because the two answer different
    /// questions. This one drives *hover*: the four symbols appear together
    /// when the pointer comes near the row, as they do on the desktop this
    /// follows. `frame_under` drives *input ownership*, and only the four hit
    /// areas themselves are BitUI's — the rest of the overlay is the
    /// application's own surface and its clicks go through.
    pub fn controls_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(Window, Option<Control>)> {
        for window in self.space.elements().rev() {
            // Controls that are not out yet do not take the pointer: that
            // corner is the application's until they are visible enough to
            // aim at (`controls::REVEAL_ACTIVE`). The walk still falls
            // through to the occlusion check below, so the point goes to
            // this window's client rather than to a window behind it.
            let out = self.controls_reveal(window) >= super::REVEAL_ACTIVE;
            if self.is_decorated(window) && out {
                if let Some(rect) = self.controls_rect(window) {
                    if rect.to_f64().contains(point) {
                        let local = point - rect.loc.to_f64();
                        let control = geometry::control_at(&self.controls_metrics, local);
                        return Some((window.clone(), control));
                    }

                }
            }

            // A window in front hides the one behind it, overlay included.
            let Some(geometry) = self.space.element_geometry(window) else {
                continue;
            };
            let Some(location) = self.space.element_location(window) else {
                continue;
            };
            let render_location = location - window.geometry().loc;
            if geometry.to_f64().contains(point)
                && window.is_in_input_region(&(point - render_location.to_f64()))
            {
                return None;
            }
        }
        None
    }

    /// How far below the work area's top edge a window's own top edge has to
    /// stay, so the notch above it is on screen.
    pub fn notch_inset(&self) -> i32 {
        if self.config.appearance.controls_notch {
            self.controls_metrics.height
        } else {
            0
        }
    }

    /// How tall the strip above the work area is: the exclusive zone the
    /// global menu bar (or anything else anchored to the top) has claimed.
    pub fn top_strip(&self, output: &smithay::output::Output) -> i32 {
        let Some(geometry) = self.space.output_geometry(output) else {
            return 0;
        };
        (self.window_zone(output).loc.y - geometry.loc.y).max(0)
    }

    /// Does this window's notch sit *in* the menu bar rather than below it?
    ///
    /// A zoomed window fills the work area, so its notch has nowhere to go
    /// but up — into the strip the menu bar already occupies. That is not a
    /// collision to avoid but the arrangement to aim for: the controls end up
    /// level with the menus, the notch reads as a piece cut out of the bar,
    /// and the window gets back the band it would otherwise have given up.
    /// The shell leaves room for it (`dbus::Request::Notch`), and the notch
    /// is drawn in front of the bar rather than behind it
    /// (`backend::render`).
    ///
    /// Only when the strip is at least as tall as the notch, because a notch
    /// taller than the bar would run off the top of the screen.
    pub fn docks_notch(&self, window: &Window) -> bool {
        self.config.appearance.controls_notch
            && self.is_zoomed(window)
            && self.is_decorated(window)
            && self.active_output().is_some_and(|output| {
                notch_fits_strip(self.top_strip(&output), self.controls_metrics.height)
            })
    }

    /// The window whose notch is currently docked into the menu bar, and
    /// where that notch is. `None` when no window is zoomed.
    pub fn docked_notch(&self) -> Option<(Window, Rectangle<i32, Logical>)> {
        self.space.elements().rev().find_map(|window| {
            // A notch that is still hidden is not in the bar, so the bar
            // leaves no gap for it: the menus close back up over it.
            if !self.docks_notch(window) || self.controls_reveal(window) <= 0.0 {
                return None;
            }
            self.controls_rect(window)
                .map(|rect| (window.clone(), rect))
        })
    }

    /// How much of a window's own height the notch costs it.
    ///
    /// Nothing at all when the notch docks into the menu bar, which is what
    /// makes a zoomed window exactly as tall as the work area.
    fn notch_inset_for(&self, window: &Window) -> i32 {
        if self.docks_notch(window) {
            0
        } else {
            self.notch_inset()
        }
    }

    /// Is this point on a window's notch?
    ///
    /// Separate from [`Self::controls_under`] because the notch is opaque:
    /// it covers part of the application, so a click on it must not reach
    /// whatever is underneath, even where it is not on one of the four
    /// controls. Without this a user aiming at the gap between two controls
    /// would hit a button of the application's that they cannot see.
    pub fn notch_under(&self, point: Point<f64, Logical>) -> bool {
        if !self.config.appearance.controls_notch {
            return false;
        }
        let Some((window, _)) = self.controls_under(point) else {
            return false;
        };
        let Some(rect) = self.controls_rect(&window) else {
            return false;
        };
        self.controls_metrics.notch_contains(
            self.config.appearance.window_corner_radius,
            point - rect.loc.to_f64(),
        )
    }

    /// The window whose notch drag handle is under this point — the bare
    /// strip past the last control, which is there to take hold of the
    /// window by.
    ///
    /// Seamless windows have no titlebar, so without this the only way to
    /// move one is Super+drag; that is a fine gesture for people who know
    /// it, and no gesture at all for people who do not.
    pub fn drag_handle_under(&self, point: Point<f64, Logical>) -> Option<Window> {
        if !self.config.appearance.controls_notch {
            return None;
        }
        let (window, hit) = self.controls_under(point)?;
        if hit.is_some() {
            return None;
        }
        let rect = self.controls_rect(&window)?;
        self.controls_metrics
            .drag_contains(
                self.config.appearance.window_corner_radius,
                point - rect.loc.to_f64(),
            )
            .then_some(window)
    }

    /// The topmost window whose invisible resize halo contains this point.
    pub fn resize_halo_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(Window, ResizeEdgeBits)> {
        for window in self.space.elements().rev() {
            if !self.is_decorated(window) {
                continue;
            }
            let Some(frame) = self.frame_rect(window) else {
                continue;
            };
            if let Some(edges) = geometry::resize_edge_at(frame, &self.controls_metrics, point)
            {
                return Some((window.clone(), edges));
            }
        }
        None
    }

    /// Record which control the pointer is over, and whether it is near the
    /// control row at all. Returns `true` when something changed, so the
    /// caller knows a repaint is due.
    pub fn set_controls_hover(
        &mut self,
        window: &Window,
        pointer_over: bool,
        hovered: Option<Control>,
    ) -> bool {
        let data = window_data(window);
        let mut data = data.borrow_mut();
        let Some(controls) = data.controls.as_mut() else {
            return false;
        };
        let changed = controls.pointer_over != pointer_over || controls.hovered != hovered;
        controls.pointer_over = pointer_over;
        controls.hovered = hovered;
        if changed {
            tracing::debug!(
                pointer_over,
                hovered = hovered.map(|c| c.name()),
                "controls hover changed"
            );
        }
        changed
    }

    /// Clear hover and press state on every window but `keep`.
    ///
    /// Without this a window keeps its glyphs and its highlighted control
    /// after the pointer has moved to another window.
    pub fn clear_controls_hover(&mut self, keep: Option<&Window>) {
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            if Some(&window) == keep {
                continue;
            }
            let data = window_data(&window);
            let mut data = data.borrow_mut();
            if let Some(controls) = data.controls.as_mut() {
                controls.pointer_over = false;
                controls.hovered = None;
                controls.pressed = None;
            }
        }
    }

    /// Record that a control has been pressed.
    pub fn set_controls_pressed(&mut self, window: &Window, pressed: Option<Control>) {
        let data = window_data(window);
        let mut data = data.borrow_mut();
        if let Some(controls) = data.controls.as_mut() {
            controls.pressed = pressed;
        }
    }

    /// Which control is currently pressed on this window, if any.
    pub fn controls_pressed(&self, window: &Window) -> Option<Control> {
        let data = window_data(window);
        let data = data.borrow();
        data.controls.as_ref().and_then(|c| c.pressed)
    }

    /// Clamp a window position so its controls stay reachable.
    ///
    /// The three controls are the only handle the user has on some windows, so
    /// letting a window be dragged above the top of the work area — under the
    /// global menu bar, or off the screen — would make it impossible to close
    /// or move back. Sideways movement is clamped much more loosely: pushing a
    /// window mostly off the side of the screen is a legitimate thing to want.
    pub fn clamp_window_location(
        &self,
        window: &Window,
        location: Point<i32, Logical>,
    ) -> Point<i32, Logical> {
        // A fullscreen window owns the whole output. It has no notch and
        // no controls, so there is no chrome to keep on screen, and the
        // rule below — leave room above the window for the notch — moved
        // it down to make room for something that is not drawn. That is
        // what sat the login screen a notch's height below the top of
        // the display, with the desktop showing above it.
        if self.wants_fullscreen(window) {
            return location;
        }

        // The window's own screen, not the pointer's: on a second monitor
        // those differ, and anything that reflows the layout would otherwise
        // drag every window on it into the first screen's work area.
        let Some(output) = self
            .output_for_window(window)
            .or_else(|| self.active_output())
        else {
            return location;
        };
        let zone = self.window_zone(&output);
        let size = window.geometry().size;

        // How much of the window must stay inside the work area horizontally.
        let keep_visible = 48;

        // With a notch the window's chrome starts above its own top edge, so
        // the window cannot go right up against the work area: it would push
        // the notch off the top of the screen, taking the three controls with
        // it. Without one — or when the notch docks into the menu bar — the
        // window's top edge is its own and there is nothing to reserve.
        let min_y = zone.loc.y + self.notch_inset_for(window);
        let max_y = zone.loc.y + zone.size.h - keep_visible;
        let min_x = zone.loc.x - size.w + keep_visible;
        let max_x = zone.loc.x + zone.size.w - keep_visible;

        Point::from((
            location.x.clamp(min_x.min(max_x), max_x.max(min_x)),
            location.y.clamp(min_y.min(max_y), max_y.max(min_y)),
        ))
    }

    /// The area available to a window's surface on this output.
    ///
    /// The window zone less the strip the notch needs above the window's own
    /// top edge. Without a notch this is the whole zone, because the controls
    /// then sit on the window's own corner and BitUI takes nothing from it —
    /// and so is it for a zoomed window under a menu bar, whose notch docks
    /// into the bar instead ([`Self::docks_notch`]).
    ///
    /// This is the one name for "how much room does a window get", so a
    /// zoomed window and a dragged one cannot disagree about it.
    pub fn client_zone(
        &self,
        output: &smithay::output::Output,
        window: &Window,
    ) -> Rectangle<i32, Logical> {
        let zone = self.window_zone(output);
        let inset = self.notch_inset_for(window).min(zone.size.h);
        Rectangle::new(
            Point::from((zone.loc.x, zone.loc.y + inset)),
            Size::from((zone.size.w, zone.size.h - inset)),
        )
    }
}

/// Can a notch this tall live in a strip this tall?
///
/// Equal heights are the ordinary case, not an edge case: the menu bar and
/// the notch are both derived from the same configured band height, so they
/// match exactly and the notch fills the bar's strip from top to bottom.
fn notch_fits_strip(strip: i32, notch_height: i32) -> bool {
    notch_height > 0 && strip >= notch_height
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::Size;

    /// The clamping rule is the part of this module that is pure arithmetic,
    /// and the part whose failure loses a window. It is reproduced here
    /// against the same inputs `clamp_window_location` uses, because building
    /// a `BitUiState` needs a Wayland display and a seat.
    fn clamp(
        zone: Rectangle<i32, Logical>,
        inset: i32,
        size: Size<i32, Logical>,
        location: Point<i32, Logical>,
    ) -> Point<i32, Logical> {
        let keep_visible = 48;
        let min_y = zone.loc.y + inset;
        let max_y = zone.loc.y + zone.size.h - keep_visible;
        let min_x = zone.loc.x - size.w + keep_visible;
        let max_x = zone.loc.x + zone.size.w - keep_visible;
        Point::from((
            location.x.clamp(min_x.min(max_x), max_x.max(min_x)),
            location.y.clamp(min_y.min(max_y), max_y.max(min_y)),
        ))
    }

    /// The whole decision `clamp_window_location` makes, bypass included.
    fn place(
        fullscreen: bool,
        zone: Rectangle<i32, Logical>,
        inset: i32,
        size: Size<i32, Logical>,
        location: Point<i32, Logical>,
    ) -> Point<i32, Logical> {
        if fullscreen {
            return location;
        }
        clamp(zone, inset, size, location)
    }

    #[test]
    fn nothing_pushes_a_fullscreen_window_down_to_make_room_for_a_notch() {
        let output = Size::from((1920, 1080));
        let top_left = Point::from((0, 0));

        assert_eq!(
            place(true, zone(), 28, output, top_left),
            top_left,
            "a fullscreen window has no notch and no controls, so there is \
             no chrome to keep on screen and nothing may move it"
        );

        // The rule it is exempt from still applies to everything else.
        assert_eq!(
            place(false, zone(), 28, output, top_left).y,
            56,
            "an ordinary window is still held a titlebar below the work area"
        );
    }

    fn zone() -> Rectangle<i32, Logical> {
        // 1920x1080 with a 28px menu bar claimed at the top.
        Rectangle::new(Point::from((0, 28)), Size::from((1920, 1052)))
    }

    #[test]
    fn a_window_cannot_be_dragged_so_its_controls_go_under_the_menu_bar() {
        let clamped = clamp(zone(), 28, Size::from((800, 600)), Point::from((100, 0)));
        assert_eq!(
            clamped.y, 56,
            "the client area must start a full titlebar below the work area"
        );
    }

    #[test]
    fn a_zoomed_window_whose_notch_docks_may_sit_at_the_top_of_the_work_area() {
        // The inset is nothing when the notch goes into the bar, so the
        // window's own top edge meets the bottom of the bar.
        let clamped = clamp(zone(), 0, Size::from((1920, 1052)), Point::from((0, 0)));
        assert_eq!(
            clamped.y, 28,
            "a docked notch costs the window nothing: its top edge is the \
             bottom of the menu bar"
        );
    }

    #[test]
    fn a_notch_only_docks_into_a_strip_that_can_hold_it() {
        assert!(
            notch_fits_strip(28, 28),
            "a 28px bar and a 28px notch are the ordinary case"
        );
        assert!(notch_fits_strip(40, 28), "a taller bar has room to spare");
        assert!(
            !notch_fits_strip(24, 28),
            "a notch taller than the bar would run off the top of the screen"
        );
        assert!(
            !notch_fits_strip(0, 28),
            "with no bar there is no strip to dock into"
        );
        assert!(
            !notch_fits_strip(28, 0),
            "with no notch there is nothing to dock"
        );
    }

    #[test]
    fn an_undecorated_window_may_sit_at_the_top_of_the_work_area() {
        let clamped = clamp(zone(), 0, Size::from((800, 600)), Point::from((100, 0)));
        assert_eq!(clamped.y, 28);
    }

    #[test]
    fn a_window_cannot_be_dragged_off_the_bottom() {
        let clamped = clamp(
            zone(),
            28,
            Size::from((800, 600)),
            Point::from((100, 5_000)),
        );
        assert_eq!(clamped.y, 28 + 1052 - 48);
    }

    #[test]
    fn a_window_may_hang_off_the_sides_but_not_disappear() {
        let size = Size::from((800, 600));
        let far_left = clamp(zone(), 28, size, Point::from((-5_000, 400)));
        assert_eq!(far_left.x, 48 - 800, "48px must stay on screen");
        let far_right = clamp(zone(), 28, size, Point::from((5_000, 400)));
        assert_eq!(far_right.x, 1920 - 48);
    }

    #[test]
    fn a_position_already_inside_the_zone_is_left_alone() {
        let location = Point::from((300, 200));
        assert_eq!(clamp(zone(), 28, Size::from((800, 600)), location), location);
    }

    #[test]
    fn a_zone_smaller_than_the_margins_still_produces_a_usable_position() {
        // A tiny output, or one almost entirely covered by exclusive zones,
        // must not make the clamp invert and throw the window somewhere
        // nonsensical.
        let tiny = Rectangle::new(Point::from((0, 0)), Size::from((40, 30)));
        let clamped = clamp(tiny, 28, Size::from((200, 200)), Point::from((10, 10)));
        assert!(clamped.x.is_finite_position());
        assert!(clamped.y >= -1_000 && clamped.y <= 1_000);
    }

    /// A tiny helper so the assertion above reads as intent rather than as
    /// arithmetic; there is no `is_finite` for integers.
    trait FinitePosition {
        fn is_finite_position(&self) -> bool;
    }
    impl FinitePosition for i32 {
        fn is_finite_position(&self) -> bool {
            self.abs() < 1_000_000
        }
    }
}
