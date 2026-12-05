//! `xdg-decoration`: who draws the window frame.
//!
//! BitUI prefers **server-side** decorations, because the four window controls
//! (RED, GREY, YELLOW, GREEN) are a defining feature and must look and behave
//! identically in every application. A client that insists on drawing its own
//! frame keeps it, and the compositor does not draw a second one on top.
//!
//! The titlebar itself — the controls, their hit-testing and their rendering —
//! is M2. This module settles the negotiation so that M2 has something to draw
//! into, and so clients are not left waiting for a decoration mode.

use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as ToplevelState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::state::BitUiState;

impl XdgDecorationHandler for BitUiState {
    /// A client asked about decorations. Offer server-side.
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(DecorationMode::ServerSide);
        });
        toplevel.send_pending_configure();
    }

    /// A client asked for a specific mode. BitUI grants client-side when it is
    /// explicitly requested — fighting a toolkit that draws its own frame
    /// produces two titlebars, which is worse than one non-BitUI frame.
    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecorationMode) {
        let granted = match mode {
            DecorationMode::ClientSide => DecorationMode::ClientSide,
            _ => DecorationMode::ServerSide,
        };
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(granted);
        });
        toplevel.send_pending_configure();
        tracing::debug!(?mode, ?granted, "decoration mode negotiated");
    }

    /// The client stopped expressing a preference: go back to BitUI's default.
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(DecorationMode::ServerSide);
        });
        toplevel.send_pending_configure();
    }
}

impl BitUiState {
    /// True when BitUI is responsible for drawing this window's frame, and so
    /// for its four controls.
    /// Called by the titlebar renderer in M2, which is what actually draws
    /// the four controls; the negotiation above has to settle first.
    #[allow(dead_code)]
    pub fn draws_decorations(&self, window: &smithay::desktop::Window) -> bool {
        let Some(toplevel) = window.toplevel() else {
            return false;
        };
        // Fullscreen windows are never decorated.
        let fullscreen = toplevel
            .with_pending_state(|state| state.states.contains(ToplevelState::Fullscreen));
        if fullscreen {
            return false;
        }
        toplevel
            .with_pending_state(|state| state.decoration_mode)
            .map(|mode| mode == DecorationMode::ServerSide)
            .unwrap_or(false)
    }
}
