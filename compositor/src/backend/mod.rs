//! Backends: how the compositor reaches real hardware, or doesn't.
//!
//! * [`nested`] — runs BitUI as a window inside an existing Wayland or X11
//!   session. This is the development loop: a crash costs a window, not a
//!   session, and no VM or second machine is needed.
//!
//! * [`drm`] — runs BitUI directly on Linux KMS/DRM hardware. This is the
//!   production path: a TTY, a GPU, and nothing in between.
//!
//! [`capture`] reads a rendered frame back out of the GPU, which is how the
//! parts of the compositor that draw are checked against a real frame rather
//! than only on the CPU.
//!
//! [`render`] builds the list of things to draw and is shared by every
//! backend, because the ordering of windows, their layer surfaces, their
//! controls and the compositor's own dialog is policy rather than hardware.
//!
//! [`edge`] reads a window's own top-edge colour back out of the finished
//! frame, which is what lets the notch above it continue that window rather
//! than sit on it. It lives here rather than with the painting because which
//! way up a frame is, and when it is safe to read one, are facts about the
//! backend.
//!
//! [`rounded`] is the shader that cuts a window's corners.

pub mod backdrop;
pub mod capture;
pub mod drm;
pub mod edge;
pub mod modes;
pub mod nested;
pub mod render;
pub mod rounded;

/// Which backend to run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// A window inside an existing Wayland or X11 session.
    Nested,
    /// Straight onto the hardware, from a TTY.
    Drm,
}

/// Decide which backend to use.
///
/// This defaulted to `Nested`, which is wrong everywhere except a
/// developer's desktop and was wrong in the one place it mattered
/// most. Started by greetd on a bare TTY there is no session to
/// nest inside, so the compositor chose a backend that cannot work,
/// failed to initialise an event loop and exited — leaving a
/// machine with no login screen at all and no obvious way back.
/// A desktop that will not start is worse than any bug it might
/// have had once it did.
///
/// So the default is now what the environment actually says. The
/// host display variables are the whole question: if this process
/// was handed a Wayland or X11 display, there is a session to nest
/// inside; if it was not, there is hardware and nothing else.
///
/// `requested` is `BITUI_BACKEND`, which still wins — being able to
/// force either one is how both get tested.
pub fn choose(
    requested: Option<&str>,
    host_wayland: Option<&str>,
    host_x11: Option<&str>,
) -> Choice {
    match requested.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("drm") | Some("kms") | Some("tty") => return Choice::Drm,
        Some("nested") | Some("winit") | Some("window") => return Choice::Nested,
        // "auto", empty, or something nobody recognises: work it
        // out. An unknown value must not mean "nested", which is
        // how a typo would have bricked a login screen too.
        _ => {}
    }
    let present = |value: Option<&str>| value.is_some_and(|value| !value.trim().is_empty());
    if present(host_wayland) || present(host_x11) {
        Choice::Nested
    } else {
        Choice::Drm
    }
}

#[cfg(test)]
mod choice_tests {
    use super::*;

    #[test]
    fn a_bare_tty_runs_on_the_hardware() {
        // greetd starting the login screen: no session of any kind.
        // This is the case that used to pick the nested backend and
        // leave the machine with no way to log in.
        assert_eq!(choose(None, None, None), Choice::Drm);
        // Set but empty is the same as unset: a shell that exported
        // an empty variable has not given us a display.
        assert_eq!(choose(None, Some(""), Some("  ")), Choice::Drm);
    }

    #[test]
    fn a_developers_session_still_runs_in_a_window() {
        assert_eq!(choose(None, Some("wayland-0"), None), Choice::Nested);
        assert_eq!(choose(None, None, Some(":0")), Choice::Nested);
        assert_eq!(choose(None, Some("wayland-0"), Some(":0")), Choice::Nested);
    }

    #[test]
    fn asking_for_one_gets_it_whatever_the_session_is() {
        // Forcing DRM from inside a session, which is how the real
        // backend gets tested at all.
        assert_eq!(choose(Some("drm"), Some("wayland-0"), None), Choice::Drm);
        // And forcing nested from a TTY, which is how the nested
        // one gets tested without a desktop.
        assert_eq!(choose(Some("nested"), None, None), Choice::Nested);
        // Spelled the other ways people would reasonably spell it.
        assert_eq!(choose(Some("KMS"), Some("wayland-0"), None), Choice::Drm);
        assert_eq!(choose(Some(" tty "), None, None), Choice::Drm);
        assert_eq!(choose(Some("winit"), None, None), Choice::Nested);
    }

    #[test]
    fn a_value_nobody_recognises_falls_back_to_looking_rather_than_guessing() {
        // A typo in BITUI_BACKEND must not be the thing that stops
        // a machine booting to a desktop.
        assert_eq!(choose(Some("dmr"), None, None), Choice::Drm);
        assert_eq!(choose(Some("dmr"), Some("wayland-0"), None), Choice::Nested);
        assert_eq!(choose(Some("auto"), None, None), Choice::Drm);
        assert_eq!(choose(Some(""), None, None), Choice::Drm);
    }
}
