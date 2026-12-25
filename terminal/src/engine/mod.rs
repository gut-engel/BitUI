//! The terminal engine: everything that makes a terminal a terminal, and
//! nothing that makes it a window.
//!
//! No Wayland and no drawing surface, so all of it is tested directly.

pub mod grid;
pub mod keys;
pub mod paint;
pub mod pty;
pub mod vt;
