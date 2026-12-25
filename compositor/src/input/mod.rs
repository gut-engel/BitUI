//! Input: keyboard and pointer routing, and BitUI's own keybindings.
//!
//! * [`bindings`] — parsing and matching configured keybindings
//! * [`dispatch`] — routing real events to clients, and intercepting first
//! * [`frame`] — the pointer on the surfaces the compositor owns: the four
//!   window controls, the titlebar, the resize halo and the modal dialog

pub mod bindings;
pub mod devices;
pub mod dispatch;
pub mod frame;
