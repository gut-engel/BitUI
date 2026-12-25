//! Shell: the protocols that define how windows and panels behave.
//!
//! * [`xdg`] — application windows and popups
//! * [`layer`] — `wlr-layer-shell`, which BitUI's own shell is built from
//! * [`foreign`] — `ext-foreign-toplevel-list-v1`, the window list
//! * [`confirm`] — the force-kill confirmation dialog
//! * [`controls`] — the three window controls, drawn over the window
//! * [`decoration`] — who draws the window frame
//! * [`draw`] — the compositor's own software drawing and text
//! * [`grab`] — interactive move and resize
//! * [`kill`] — the RED control's force-kill, and the vetting behind it
//! * [`painted`] — the surfaces the compositor draws itself, and their caching
//! * [`placement`] — where a new window goes
//!
//! Window-management *policy* lives in these modules rather than in
//! `state.rs`, so it can be read and changed in one place.

pub mod lock;
pub mod confirm;
pub mod controls;
pub mod cursor;
pub mod decoration;
pub mod draw;
pub mod foreign;
pub mod grab;
pub mod kill;
pub mod layer;
pub mod outputs;
pub mod painted;
pub mod panel;
pub mod placement;
pub mod shadow;
pub mod wallpaper;
pub mod wobble;
pub mod xdg;

use smithay::{
    delegate_foreign_toplevel_list, delegate_kde_decoration, delegate_layer_shell,
    delegate_xdg_decoration, delegate_xdg_shell,
};

use crate::state::BitUiState;

delegate_xdg_shell!(BitUiState);
delegate_layer_shell!(BitUiState);
delegate_xdg_decoration!(BitUiState);
delegate_kde_decoration!(BitUiState);
delegate_foreign_toplevel_list!(BitUiState);
