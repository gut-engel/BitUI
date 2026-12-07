//! Software drawing, re-exported from the `bitui-draw` crate.
//!
//! The code moved out of the compositor when Settings became a process of
//! its own: both draw their own surfaces, and both must do it the same way
//! or BitUI ends up with two looks. The module stays here, as the path the
//! rest of the compositor already uses.

pub use bitui_draw::{canvas, text};
