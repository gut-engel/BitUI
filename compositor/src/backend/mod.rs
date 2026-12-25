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
