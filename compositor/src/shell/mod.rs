//! Shell: the protocols that define how windows and panels behave.
//!
//! * [`xdg`] — application windows and popups
//! * [`layer`] — `wlr-layer-shell`, which BitUI's own shell is built from
//! * [`foreign`] — `ext-foreign-toplevel-list-v1`, the window list
//! * [`decoration`] — who draws the window frame
//! * [`grab`] — interactive move and resize
//! * [`placement`] — where a new window goes
//!
//! Window-management *policy* lives in these modules rather than in
//! `state.rs`, so it can be read and changed in one place.

pub mod decoration;
pub mod foreign;
pub mod grab;
pub mod layer;
pub mod placement;
pub mod xdg;

use smithay::{
    delegate_foreign_toplevel_list, delegate_layer_shell, delegate_xdg_decoration,
    delegate_xdg_shell,
};

use crate::state::BitUiState;

delegate_xdg_shell!(BitUiState);
delegate_layer_shell!(BitUiState);
delegate_xdg_decoration!(BitUiState);
delegate_foreign_toplevel_list!(BitUiState);
