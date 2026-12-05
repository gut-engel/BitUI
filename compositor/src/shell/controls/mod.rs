//! BitUI's four window controls: RED → GREY → YELLOW → GREEN.
//!
//! * [`geometry`] — where the controls are and what a point hits (pure, tested)
//! * [`paint`] — the controls themselves, drawn
//! * [`window`] — the controls as part of a window: lifecycle and hit-testing
//!
//! **There is no titlebar.** BitUI reserves no space above a window: the
//! application's own surface runs to the top edge, and the controls are drawn
//! as a small overlay on top of its top-left corner. A strip of compositor
//! chrome with a separator line under it is a seam, and BitUI has no seams.
//! What follows from that:
//!
//! * The window has no title text, because there is nowhere to put it. The
//!   title belongs in the global menu bar, with the focused application's
//!   menus (M3).
//! * There is no area to drag a window by, so windows are moved with
//!   `Super`+drag and resized with `Super`+right-drag, alongside the invisible
//!   resize halo around the window edge.
//! * The controls are drawn *in front of* the window, not behind it, and they
//!   carry their own faint contact shadow so they stay legible over whatever
//!   the application happens to draw underneath.
//!
//! The compositor draws them rather than each application, because the four
//! controls are a defining BitUI feature and must behave identically
//! everywhere. `shell::decoration` settles the negotiation that gets BitUI the
//! right to draw them.

pub mod geometry;
pub mod paint;
pub mod window;
