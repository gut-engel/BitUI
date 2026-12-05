//! Focus targets.
//!
//! Smithay asks the compositor to name the types that can hold keyboard and
//! pointer focus. BitUI uses one type for both, [`FocusTarget`], which wraps
//! the focused `wl_surface` and records *what kind of thing* it is.
//!
//! Why not just use `WlSurface`? Two reasons:
//!
//! * `PopupManager::grab_popup` requires the focus type to be constructible
//!   from a `PopupKind`, which the orphan rule forbids implementing for
//!   `WlSurface`. Without it, popup menus cannot take a proper grab and so
//!   never dismiss correctly when you click away.
//! * The global menu bar (M3) and search (M5) are layer surfaces that need
//!   keyboard focus, and focus policy has to tell a panel apart from an
//!   application window — a layer surface taking focus must not be treated as
//!   the "active application" whose menus are shown.
//!
//! Every protocol method delegates to the wrapped surface, so this costs a
//! tag and nothing else at runtime.

use std::borrow::Cow;

use smithay::desktop::{LayerSurface, PopupKind, Window};
use smithay::input::keyboard::{KeyboardTarget, KeysymHandle, ModifiersState};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
    GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
    GestureSwipeUpdateEvent, MotionEvent, PointerTarget, RelativeMotionEvent,
};
use smithay::input::touch::{
    DownEvent, OrientationEvent, ShapeEvent, TouchTarget, UpEvent, MotionEvent as TouchMotionEvent,
};
use smithay::input::Seat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Serial};
use smithay::wayland::seat::WaylandFocus;

use crate::state::BitUiState;

/// What kind of surface holds focus. Focus *policy* keys off this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusKind {
    /// An ordinary application window.
    Window,
    /// A layer-shell surface: the menu bar, the Dock, the search overlay.
    Layer,
    /// A popup: a menu or tooltip belonging to a window or a layer surface.
    Popup,
}

/// The thing that currently has keyboard or pointer focus.
#[derive(Debug, Clone)]
pub struct FocusTarget {
    pub surface: WlSurface,
    pub kind: FocusKind,
}

impl FocusTarget {
    pub fn window(surface: WlSurface) -> Self {
        Self {
            surface,
            kind: FocusKind::Window,
        }
    }

    pub fn layer(surface: WlSurface) -> Self {
        Self {
            surface,
            kind: FocusKind::Layer,
        }
    }

    pub fn popup(surface: WlSurface) -> Self {
        Self {
            surface,
            kind: FocusKind::Popup,
        }
    }

    /// True when focus is on an application window — the case that decides
    /// which application the global menu bar represents.
    pub fn is_window(&self) -> bool {
        self.kind == FocusKind::Window
    }
}

/// Focus identity is surface identity. The kind is a classification of the
/// same surface, so two targets naming one surface are the same focus; if
/// they compared differently, Smithay would send spurious leave/enter pairs.
impl PartialEq for FocusTarget {
    fn eq(&self, other: &Self) -> bool {
        self.surface == other.surface
    }
}

impl IsAlive for FocusTarget {
    fn alive(&self) -> bool {
        self.surface.alive()
    }
}

impl WaylandFocus for FocusTarget {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        Some(Cow::Borrowed(&self.surface))
    }
}

impl From<PopupKind> for FocusTarget {
    fn from(popup: PopupKind) -> Self {
        Self::popup(popup.wl_surface().clone())
    }
}

impl From<Window> for FocusTarget {
    fn from(window: Window) -> Self {
        // A window without a surface cannot be focused; callers check first.
        Self::window(
            window
                .wl_surface()
                .map(|s| s.into_owned())
                .expect("focusing a window with no surface"),
        )
    }
}

impl From<LayerSurface> for FocusTarget {
    fn from(layer: LayerSurface) -> Self {
        Self::layer(layer.wl_surface().clone())
    }
}

/// Delegate a set of trait methods to the wrapped surface.
macro_rules! delegate_to_surface {
    ($trait:ident, $( fn $name:ident ( &self, seat, data $(, $arg:ident : $ty:ty )* ); )* ) => {
        $(
            fn $name(&self, seat: &Seat<BitUiState>, data: &mut BitUiState $(, $arg: $ty)*) {
                $trait::<BitUiState>::$name(&self.surface, seat, data $(, $arg)*)
            }
        )*
    };
}

impl KeyboardTarget<BitUiState> for FocusTarget {
    delegate_to_surface! {
        KeyboardTarget,
        fn enter(&self, seat, data, keys: Vec<KeysymHandle<'_>>, serial: Serial);
        fn leave(&self, seat, data, serial: Serial);
        fn key(
            &self, seat, data,
            key: KeysymHandle<'_>,
            state: smithay::backend::input::KeyState,
            serial: Serial,
            time: u32
        );
        fn modifiers(&self, seat, data, modifiers: ModifiersState, serial: Serial);
    }
}

impl PointerTarget<BitUiState> for FocusTarget {
    delegate_to_surface! {
        PointerTarget,
        fn enter(&self, seat, data, event: &MotionEvent);
        fn motion(&self, seat, data, event: &MotionEvent);
        fn relative_motion(&self, seat, data, event: &RelativeMotionEvent);
        fn button(&self, seat, data, event: &ButtonEvent);
        fn axis(&self, seat, data, frame: AxisFrame);
        fn frame(&self, seat, data);
        fn gesture_swipe_begin(&self, seat, data, event: &GestureSwipeBeginEvent);
        fn gesture_swipe_update(&self, seat, data, event: &GestureSwipeUpdateEvent);
        fn gesture_swipe_end(&self, seat, data, event: &GestureSwipeEndEvent);
        fn gesture_pinch_begin(&self, seat, data, event: &GesturePinchBeginEvent);
        fn gesture_pinch_update(&self, seat, data, event: &GesturePinchUpdateEvent);
        fn gesture_pinch_end(&self, seat, data, event: &GesturePinchEndEvent);
        fn gesture_hold_begin(&self, seat, data, event: &GestureHoldBeginEvent);
        fn gesture_hold_end(&self, seat, data, event: &GestureHoldEndEvent);
        fn leave(&self, seat, data, serial: Serial, time: u32);
    }
}

impl TouchTarget<BitUiState> for FocusTarget {
    delegate_to_surface! {
        TouchTarget,
        fn down(&self, seat, data, event: &DownEvent, seq: Serial);
        fn up(&self, seat, data, event: &UpEvent, seq: Serial);
        fn motion(&self, seat, data, event: &TouchMotionEvent, seq: Serial);
        fn frame(&self, seat, data, seq: Serial);
        fn cancel(&self, seat, data, seq: Serial);
        fn shape(&self, seat, data, event: &ShapeEvent, seq: Serial);
        fn orientation(&self, seat, data, event: &OrientationEvent, seq: Serial);
    }
}

/// Needed by `PopupManager::grab_popup`, which requires the pointer focus type
/// to be constructible from the keyboard focus type. They are the same type
/// here, so this is the identity — but the bound still has to be satisfied by
/// a concrete `From`, which the blanket `impl From<T> for T` provides.
const _: fn() = || {
    fn assert_from<T: From<FocusTarget>>() {}
    assert_from::<FocusTarget>();
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_distinguishable() {
        // Focus policy depends on telling a panel from a window.
        assert_ne!(FocusKind::Window, FocusKind::Layer);
        assert_ne!(FocusKind::Layer, FocusKind::Popup);
    }
}
