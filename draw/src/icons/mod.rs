//! Icons from whatever icon theme is installed.
//!
//! The freedesktop.org Icon Theme Specification — the index files,
//! the directory sizes, the inheritance chain — and the rendering
//! of what it finds, SVG or bitmap, into pixels this crate can
//! draw.
//!
//! Here rather than in the file manager that first needed it
//! because Settings needs it too: a page that lets you choose an
//! icon theme and then shows you nothing but its name is a page
//! that makes you install a theme to find out what it looks like.

pub mod loaded;
pub mod theme;

pub use loaded::{Cache, Icon};
pub use theme::{Theme, Themes};
