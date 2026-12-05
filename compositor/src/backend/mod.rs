//! Backends: how the compositor reaches real hardware, or doesn't.
//!
//! * [`nested`] — runs BitUI as a window inside an existing Wayland or X11
//!   session. This is the development loop: a crash costs a window, not a
//!   session, and no VM or second machine is needed.
//!
//! A DRM/KMS backend (BitUI on bare metal) and a headless backend (CI
//! integration tests) land in M1; see ROADMAP.md.

pub mod nested;
