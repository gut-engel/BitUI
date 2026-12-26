//! Software drawing, for the surfaces BitUI paints itself.
//!
//! * [`canvas`] — a premultiplied Argb8888 surface with antialiased primitives
//! * [`text`] — a small glyph rasteriser and cache
//!
//! BitUI has no toolkit, by design: pulling one in for four circles, a menu
//! bar and a settings window would cost more memory than the whole
//! compositor is budgeted (ARCHITECTURE.md §11). What it draws is small
//! enough to draw by hand, and everything here is painted once into a
//! buffer that is then uploaded and cached — never redrawn per frame.
//!
//! Both BitUI processes draw with this: the compositor, and Settings. That
//! is the point of it being a crate rather than a module.

#[cfg(feature = "icons")]
pub mod icons;

pub mod canvas;
pub mod picture;
pub mod text;
