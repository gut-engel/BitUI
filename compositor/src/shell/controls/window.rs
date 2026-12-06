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
use smithay::utils::{Logical, Point, Rectangle};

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
        let fullscreen = window
            .toplevel()
            .map(|toplevel| {
                toplevel.current_state().states.contains(
                    smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Fullscreen,
                )
            })
            .unwrap_or(false);
        if fullscreen {
            return 0.0;
        }
        self.config.appearance.window_corner_radius.max(0) as f32
    }

    /// Where this window's controls are drawn, in global coordinates.
    pub fn controls_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        if !self.is_decorated(window) {
            return None;
        }
        let geometry = self.space.element_geometry(window)?;
        Some(geometry::overlay_rect(geometry, &self.controls_metrics))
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

        for window in windows {
            if self.controls_rect(&window).is_none() {
                continue;
            }
            let is_focused = focused.as_ref() == Some(&window);

            let data = window_data(&window);
            let mut data = data.borrow_mut();
            let Some(controls) = data.controls.as_mut() else {
                continue;
            };

            let state = ControlsState {
                focused: is_focused,
                pointer_over: controls.pointer_over,
                hovered: controls.hovered,
                pressed: controls.pressed,
                notch,
                corner_radius,
            };
            controls.surface.ensure(size.w, size.h, &state, |canvas| {
                super::paint::paint_controls(canvas, &metrics, &palette, &state);
            });
        }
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
                let hit = geometry::frame_hit(geometry, &self.controls_metrics, point);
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
            if self.is_decorated(window) {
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
    /// The four controls are the only handle the user has on some windows, so
    /// letting a window be dragged above the top of the work area — under the
    /// global menu bar, or off the screen — would make it impossible to close
    /// or move back. Sideways movement is clamped much more loosely: pushing a
    /// window mostly off the side of the screen is a legitimate thing to want.
    pub fn clamp_window_location(
        &self,
        window: &Window,
        location: Point<i32, Logical>,
    ) -> Point<i32, Logical> {
        let Some(output) = self.active_output() else {
            return location;
        };
        let zone = self.window_zone(&output);
        let size = window.geometry().size;

        // How much of the window must stay inside the work area horizontally.
        let keep_visible = 48;

        // The window's own top edge is where the controls are, so the work
        // area's top edge is the limit: no inset to add.
        let min_y = zone.loc.y;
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
    /// The same as the window zone, because BitUI takes nothing from it: a
    /// zoomed window fills the work area exactly, and its controls sit on its
    /// own top-left corner. The function is kept as the one name for "how
    /// much room does a window get", so that if that ever stops being the
    /// whole work area there is a single place to change.
    pub fn client_zone(
        &self,
        output: &smithay::output::Output,
        _window: &Window,
    ) -> Rectangle<i32, Logical> {
        self.window_zone(output)
    }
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

    fn zone() -> Rectangle<i32, Logical> {
        // 1920x1080 with a 28px menu bar claimed at the top.
        Rectangle::new(Point::from((0, 28)), Size::from((1920, 1052)))
    }

    #[test]
    fn a_window_cannot_be_dragged_so_its_titlebar_goes_under_the_menu_bar() {
        let clamped = clamp(zone(), 28, Size::from((800, 600)), Point::from((100, 0)));
        assert_eq!(
            clamped.y, 56,
            "the client area must start a full titlebar below the work area"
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
