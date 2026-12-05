//! Backends: how the compositor reaches real hardware, or doesn't.
//!
//! * [`nested`] — runs BitUI as a window inside an existing Wayland or X11
//!   session. This is the development loop: a crash costs a window, not a
//!   session, and no VM or second machine is needed.
//!
//! [`capture`] reads a rendered frame back out of the GPU, which is how the
//! parts of the compositor that draw are checked against a real frame rather
//! than only on the CPU.
//!
//! [`render`] builds the list of things to draw and is shared by every
//! backend, because the ordering of windows, their titlebars, the layer
//! surfaces and the compositor's own dialog is policy rather than hardware.
//!
//! A DRM/KMS backend (BitUI on bare metal) and a headless backend (CI
//! integration tests) land in M1; see ROADMAP.md.

pub mod capture;
pub mod nested;
pub mod render;
pub mod rounded;
