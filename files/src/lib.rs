//! BitUI's file manager, as a library so its parts can be tested.
pub mod entry;
pub mod history;
pub mod ops;
pub mod disk;
pub mod archive;
pub mod remote;
pub mod places;
pub mod ui;
pub mod iconnames;
pub mod icons;

/// The icon theme machinery, which now lives in `bitui-draw` so
/// Settings can show what a theme looks like too.
pub use bitui_draw::icons::{loaded, theme};
pub mod paint;
