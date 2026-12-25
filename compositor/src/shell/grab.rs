//! Interactive window move and resize.
//!
//! Both are pointer grabs: while one is active the pointer is owned by the
//! compositor, not by any client, so the window follows the cursor even as it
//! passes over other surfaces.
//!
//! The resize arithmetic is a pure function ([`resize_geometry`]) so the part
//! that is easy to get wrong — which edge moves which corner, and clamping to
//! the client's own size limits — is unit-tested without a display.

use smithay::desktop::Window;
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
    GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
    GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
    RelativeMotionEvent,
};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{
    self, ResizeEdge, State as ToplevelState,
};
use smithay::utils::{IsAlive, Logical, Point, Rectangle, Size};

use crate::state::BitUiState;

/// Forward the pointer-grab methods a window grab does not care about.
///
/// `PointerGrab` has no default methods, so every grab must implement all
/// fourteen. Only motion and button matter for move and resize; the rest are
/// passed through unchanged so gestures and scrolling keep working.
macro_rules! forward_uninteresting_grab_methods {
    () => {
        fn relative_motion(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            focus: Option<(
                <BitUiState as smithay::input::SeatHandler>::PointerFocus,
                Point<f64, Logical>,
            )>,
            event: &RelativeMotionEvent,
        ) {
            handle.relative_motion(data, focus, event);
        }

        fn axis(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            details: AxisFrame,
        ) {
            handle.axis(data, details);
        }

        fn frame(&mut self, data: &mut BitUiState, handle: &mut PointerInnerHandle<'_, BitUiState>) {
            handle.frame(data);
        }

        fn gesture_swipe_begin(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GestureSwipeBeginEvent,
        ) {
            handle.gesture_swipe_begin(data, event);
        }

        fn gesture_swipe_update(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GestureSwipeUpdateEvent,
        ) {
            handle.gesture_swipe_update(data, event);
        }

        fn gesture_swipe_end(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GestureSwipeEndEvent,
        ) {
            handle.gesture_swipe_end(data, event);
        }

        fn gesture_pinch_begin(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GesturePinchBeginEvent,
        ) {
            handle.gesture_pinch_begin(data, event);
        }

        fn gesture_pinch_update(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GesturePinchUpdateEvent,
        ) {
            handle.gesture_pinch_update(data, event);
        }

        fn gesture_pinch_end(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GesturePinchEndEvent,
        ) {
            handle.gesture_pinch_end(data, event);
        }

        fn gesture_hold_begin(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GestureHoldBeginEvent,
        ) {
            handle.gesture_hold_begin(data, event);
        }

        fn gesture_hold_end(
            &mut self,
            data: &mut BitUiState,
            handle: &mut PointerInnerHandle<'_, BitUiState>,
            event: &GestureHoldEndEvent,
        ) {
            handle.gesture_hold_end(data, event);
        }

        fn start_data(&self) -> &GrabStartData<BitUiState> {
            &self.start_data
        }
    };
}

/// Drag a window by its titlebar or with the move keybinding.
pub struct MoveGrab {
    pub start_data: GrabStartData<BitUiState>,
    pub window: Window,
    /// Pointer position, relative to the window's top-left, when the grab
    /// started. Keeping this fixed is what makes the window not jump.
    pub offset: Point<f64, Logical>,
}

impl PointerGrab<BitUiState> for MoveGrab {
    fn motion(
        &mut self,
        data: &mut BitUiState,
        handle: &mut PointerInnerHandle<'_, BitUiState>,
        _focus: Option<(
            <BitUiState as smithay::input::SeatHandler>::PointerFocus,
            Point<f64, Logical>,
        )>,
        event: &MotionEvent,
    ) {
        // While moving, the pointer belongs to the compositor: pass `None` as
        // focus so the window under the cursor gets no enter/leave events.
        handle.motion(data, None, event);

        if !self.window.alive() {
            handle.unset_grab(self, data, event.serial, event.time, true);
            return;
        }

        // Clamped, so a window can never be dragged to where its own
        // titlebar is unreachable (`BitUiState::clamp_window_location`).
        let location = (event.location - self.offset).to_i32_round();
        let location = data.clamp_window_location(&self.window, location);
        let before = data
            .space
            .element_location(&self.window)
            .unwrap_or(location);
        data.space.map_element(self.window.clone(), location, true);
        // After the move, not before: the wobble is a drawing effect
        // laid over wherever the window actually ended up.
        data.window_dragged(&self.window, before, location, self.offset);
    }

    fn button(
        &mut self,
        data: &mut BitUiState,
        handle: &mut PointerInnerHandle<'_, BitUiState>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        // Grab ends when every button is released.
        if handle.current_pressed().is_empty() {
            // Let go of what was being sat on, so the next drag bumps
            // these windows again rather than treating them as already
            // touched. The springs carry on; only the contact list is
            // forgotten.
            data.window_drag_finished();
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, _data: &mut BitUiState) {}

    forward_uninteresting_grab_methods!();
}

/// Drag a window edge or corner to resize it.
pub struct ResizeGrab {
    pub start_data: GrabStartData<BitUiState>,
    pub window: Window,
    pub edges: ResizeEdge,
    /// Window geometry when the grab started.
    pub initial_geometry: Rectangle<i32, Logical>,
    /// Size limits the client declared, if any.
    pub min_size: Size<i32, Logical>,
    pub max_size: Size<i32, Logical>,
    /// The size last sent to the client, so we only configure on a change.
    pub last_sent: Option<Size<i32, Logical>>,
}

impl PointerGrab<BitUiState> for ResizeGrab {
    fn motion(
        &mut self,
        data: &mut BitUiState,
        handle: &mut PointerInnerHandle<'_, BitUiState>,
        _focus: Option<(
            <BitUiState as smithay::input::SeatHandler>::PointerFocus,
            Point<f64, Logical>,
        )>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);

        if !self.window.alive() {
            handle.unset_grab(self, data, event.serial, event.time, true);
            return;
        }

        let delta = event.location - self.start_data.location;
        let geometry = resize_geometry(
            self.initial_geometry,
            self.edges,
            delta,
            self.min_size,
            self.max_size,
        );

        // Ask the client for the new size. The window is only moved once the
        // client has actually committed that size, which is handled on commit
        // in `shell::xdg`; moving it now would tear the drag.
        if self.last_sent != Some(geometry.size) {
            self.last_sent = Some(geometry.size);
            if let Some(toplevel) = self.window.toplevel() {
                toplevel.with_pending_state(|state| {
                    state.states.set(ToplevelState::Resizing);
                    state.size = Some(geometry.size);
                });
                toplevel.send_pending_configure();
            }
        }

        // Edges that move the top-left corner need the window repositioned as
        // it shrinks or grows.
        data.space
            .map_element(self.window.clone(), geometry.loc, false);
    }

    fn button(
        &mut self,
        data: &mut BitUiState,
        handle: &mut PointerInnerHandle<'_, BitUiState>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if handle.current_pressed().is_empty() {
            if let Some(toplevel) = self.window.toplevel() {
                toplevel.with_pending_state(|state| {
                    state.states.unset(ToplevelState::Resizing);
                });
                toplevel.send_pending_configure();
            }
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, _data: &mut BitUiState) {}

    forward_uninteresting_grab_methods!();
}

/// Work out a window's new geometry during a resize drag.
///
/// `delta` is how far the pointer has moved since the grab started. Which
/// edges are being dragged decides whether the top-left corner moves: pulling
/// the left edge right makes the window narrower *and* moves its left side,
/// while pulling the right edge only changes the width.
///
/// The result is clamped to the client's declared minimum and maximum size. A
/// zero component in `max_size` means "no maximum", as in xdg-shell.
pub fn resize_geometry(
    initial: Rectangle<i32, Logical>,
    edges: ResizeEdge,
    delta: Point<f64, Logical>,
    min_size: Size<i32, Logical>,
    max_size: Size<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let dx = delta.x.round() as i32;
    let dy = delta.y.round() as i32;

    let left = matches!(
        edges,
        ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft
    );
    let right = matches!(
        edges,
        ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight
    );
    let top = matches!(
        edges,
        ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight
    );
    let bottom = matches!(
        edges,
        ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight
    );

    // A sane floor even when the client declares nothing: a window that can
    // be resized to nothing cannot be resized back.
    let min_w = min_size.w.max(64);
    let min_h = min_size.h.max(48);
    let max_w = if max_size.w > 0 { max_size.w } else { i32::MAX };
    let max_h = if max_size.h > 0 { max_size.h } else { i32::MAX };

    let mut width = initial.size.w;
    let mut height = initial.size.h;
    if left {
        width = initial.size.w - dx;
    } else if right {
        width = initial.size.w + dx;
    }
    if top {
        height = initial.size.h - dy;
    } else if bottom {
        height = initial.size.h + dy;
    }

    let width = width.clamp(min_w, max_w);
    let height = height.clamp(min_h, max_h);

    // Only the edges that drag the top-left corner move the origin, and they
    // move it by however much the size actually changed after clamping — so
    // the opposite edge stays put even when the drag hits a size limit.
    let x = if left {
        initial.loc.x + (initial.size.w - width)
    } else {
        initial.loc.x
    };
    let y = if top {
        initial.loc.y + (initial.size.h - height)
    } else {
        initial.loc.y
    };

    Rectangle::new(Point::from((x, y)), Size::from((width, height)))
}

/// Check that a grab request really came from a press the client saw, so a
/// client cannot start a drag out of nowhere.
pub fn check_grab(
    state: &BitUiState,
    surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    serial: smithay::utils::Serial,
) -> Option<GrabStartData<BitUiState>> {
    use smithay::wayland::compositor::get_parent;

    let pointer = state.seat.get_pointer()?;
    if !pointer.has_grab(serial) {
        return None;
    }
    let start_data = pointer.grab_start_data()?;
    let (focus, _) = start_data.focus.as_ref()?;

    // The press must have landed on this surface or one of its children.
    let mut root = focus.surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    if root != *surface {
        return None;
    }

    Some(start_data)
}

// Keep the xdg_toplevel import used even if the enum path changes upstream.
const _: fn() = || {
    let _ = xdg_toplevel::ResizeEdge::None;
};

#[cfg(test)]
mod tests {
    use super::*;

    fn initial() -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((100, 100)), Size::from((800, 600)))
    }

    /// "No minimum declared" and "no maximum declared", as xdg-shell spells
    /// them: a zero component means unset.
    fn no_min() -> Size<i32, Logical> {
        Size::from((0, 0))
    }
    fn no_max() -> Size<i32, Logical> {
        Size::from((0, 0))
    }

    #[test]
    fn dragging_the_right_edge_only_changes_width() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::Right,
            Point::from((50.0, 0.0)),
            no_min(),
            no_max(),
        );
        assert_eq!(g.loc, initial().loc, "origin must not move");
        assert_eq!(g.size, Size::from((850, 600)));
    }

    #[test]
    fn dragging_the_bottom_edge_only_changes_height() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::Bottom,
            Point::from((0.0, -100.0)),
            no_min(),
            no_max(),
        );
        assert_eq!(g.loc, initial().loc);
        assert_eq!(g.size, Size::from((800, 500)));
    }

    #[test]
    fn dragging_the_left_edge_moves_the_origin_and_keeps_the_right_edge_still() {
        let before = initial();
        let g = resize_geometry(
            before,
            ResizeEdge::Left,
            Point::from((50.0, 0.0)),
            no_min(),
            no_max(),
        );
        assert_eq!(g.loc.x, 150);
        assert_eq!(g.size.w, 750);
        assert_eq!(
            g.loc.x + g.size.w,
            before.loc.x + before.size.w,
            "the right edge must stay where it was"
        );
    }

    #[test]
    fn dragging_the_top_left_corner_moves_both_axes() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::TopLeft,
            Point::from((40.0, 30.0)),
            no_min(),
            no_max(),
        );
        assert_eq!(g.loc, Point::from((140, 130)));
        assert_eq!(g.size, Size::from((760, 570)));
    }

    #[test]
    fn respects_a_declared_minimum_size() {
        // Dragging only the right edge clamps the width at the declared
        // minimum and leaves the height alone.
        let g = resize_geometry(
            initial(),
            ResizeEdge::Right,
            Point::from((-10_000.0, 0.0)),
            Size::from((300, 200)),
            no_max(),
        );
        assert_eq!(g.size, Size::from((300, 600)));
    }

    #[test]
    fn a_corner_drag_clamps_both_axes_to_the_declared_minimum() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::BottomRight,
            Point::from((-10_000.0, -10_000.0)),
            Size::from((300, 200)),
            no_max(),
        );
        assert_eq!(g.size, Size::from((300, 200)));
    }

    #[test]
    fn respects_a_declared_maximum_size() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::Right,
            Point::from((10_000.0, 0.0)),
            no_min(),
            Size::from((1000, 700)),
        );
        assert_eq!(g.size.w, 1000);
    }

    #[test]
    fn a_clamped_left_drag_keeps_the_right_edge_fixed() {
        // This is the bug a naive implementation has: clamp the width but move
        // the origin by the raw pointer delta, and the window slides sideways
        // once it hits its minimum.
        let before = initial();
        let g = resize_geometry(
            before,
            ResizeEdge::Left,
            Point::from((10_000.0, 0.0)),
            Size::from((300, 200)),
            no_max(),
        );
        assert_eq!(g.size.w, 300);
        assert_eq!(
            g.loc.x + g.size.w,
            before.loc.x + before.size.w,
            "right edge must stay put even when the drag is clamped"
        );
    }

    #[test]
    fn never_collapses_to_nothing_without_a_declared_minimum() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::BottomRight,
            Point::from((-10_000.0, -10_000.0)),
            no_min(),
            no_max(),
        );
        assert!(g.size.w >= 64 && g.size.h >= 48, "got {:?}", g.size);
    }

    #[test]
    fn no_edges_means_no_change() {
        let g = resize_geometry(
            initial(),
            ResizeEdge::None,
            Point::from((100.0, 100.0)),
            no_min(),
            no_max(),
        );
        assert_eq!(g, initial());
    }

    #[test]
    fn opposite_edges_are_symmetric() {
        let before = initial();
        let grow_right = resize_geometry(
            before,
            ResizeEdge::Right,
            Point::from((60.0, 0.0)),
            no_min(),
            no_max(),
        );
        let grow_left = resize_geometry(
            before,
            ResizeEdge::Left,
            Point::from((-60.0, 0.0)),
            no_min(),
            no_max(),
        );
        assert_eq!(
            grow_right.size, grow_left.size,
            "dragging either edge outward by the same amount must give the same size"
        );
    }
}
