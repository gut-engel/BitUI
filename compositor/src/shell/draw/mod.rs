//! Software drawing, for the few surfaces the compositor paints itself.
//!
//! * [`canvas`] — a premultiplied Argb8888 surface with antialiased primitives
//! * [`text`] — a small glyph rasteriser and cache
//!
//! BitUI's compositor has no toolkit, by design: pulling one in for four
//! circles and a confirmation dialog would cost more memory than the whole
//! compositor is budgeted (ARCHITECTURE.md §11). What it draws is small
//! enough to draw by hand, and everything here is painted once into a buffer
//! that is then uploaded and cached — never redrawn per frame.

pub mod canvas;
pub mod text;
