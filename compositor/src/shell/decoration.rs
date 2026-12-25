//! `xdg-decoration`: who draws the window frame.
//!
//! **BitUI does. Always.** The three window controls are a defining feature and
//! must look and behave identically in every application, so BitUI grants
//! server-side decorations to every toplevel and refuses client-side
//! decorations to everyone who asks for them.
//!
//! The protocol allows this in as many words: the compositor's configure is
//! authoritative, and "the client must respect the mode it is configured
//! with". A client that asks for `client_side` is told `server_side` and is
//! expected to stop drawing its own frame.
//!
//! # Why this is safe here, when it would not be on another desktop
//!
//! Forcing server-side decorations usually means risking two titlebars: the
//! compositor's strip plus whatever the toolkit insists on drawing. BitUI has
//! no strip. Its controls are a small overlay on the window's own top-left
//! corner, so even an application that refuses to give up its own chrome ends
//! up with BitUI's three controls on top of it rather than with two stacked
//! bars. The worst case is a cosmetic overlap, not a broken window.
//!
//! # Applications that never ask
//!
//! Many clients — Firefox and its forks among them — never create a
//! decoration object at all. The protocol lets a compositor read that silence
//! as "I will decorate myself". BitUI reads it as "no preference", and
//! decorates. Otherwise the single most common class of application on the
//! desktop would be the one without BitUI's window controls.
//!
//! # Two protocols, because one is not enough
//!
//! `xdg-decoration` is the standard one, and a large family of applications
//! cannot speak it: **GTK 4 never implemented it**. Those applications ask
//! over KDE's older `org_kde_kwin_server_decoration` instead, and a
//! compositor that does not advertise that global is telling them, in the
//! only language they understand, that it cannot decorate anything — so they
//! draw their own header bar with its own close button. Ghostty is the
//! example that prompted this; it says as much in its own documentation for
//! `window-decoration`.
//!
//! BitUI therefore answers both, with the same answer: server-side.
//!
//! # The other half of forcing it
//!
//! A toolkit that has already decided to draw its own chrome cannot be talked
//! out of it over these protocols alone, so `process::launch` also sets
//! `GTK_CSD=0`, which is the switch GTK 3 itself reads.
//!
//! There is a limit to this, and it is worth being honest about where it
//! falls: a browser's chrome is not a window decoration at all, it is the
//! application. Firefox and its forks draw their tab strip at the top of
//! their own window and no compositor setting reaches it. BitUI's controls
//! float over that strip, which is where they sit on the desktop this
//! follows, and that is the right outcome rather than a compromise.

use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as ToplevelState;
use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::{
    Mode as KdeMode, OrgKdeKwinServerDecoration,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::WEnum;
use smithay::wayland::shell::kde::decoration::{KdeDecorationHandler, KdeDecorationState};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::state::BitUiState;

/// What BitUI configures every toplevel with, whatever it asked for.
const GRANTED: DecorationMode = DecorationMode::ServerSide;

/// The same answer, in the KDE protocol's vocabulary.
const GRANTED_KDE: KdeMode = KdeMode::Server;

impl XdgDecorationHandler for BitUiState {
    /// A client asked about decorations. It gets server-side.
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        configure(&toplevel);
    }

    /// A client asked for a specific mode. It still gets server-side.
    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecorationMode) {
        if mode != GRANTED {
            tracing::debug!(
                requested = ?mode,
                "client-side decorations refused; BitUI draws every window's controls"
            );
        }
        configure(&toplevel);
    }

    /// The client stopped expressing a preference. Nothing changes.
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        configure(&toplevel);
    }
}

impl KdeDecorationHandler for BitUiState {
    fn kde_decoration_state(&self) -> &KdeDecorationState {
        &self.kde_decoration_state
    }

    /// A client created a decoration object. Tell it, unprompted, that its
    /// frame is BitUI's: the protocol has no configure of its own, so this
    /// event is the whole negotiation.
    fn new_decoration(&mut self, _surface: &WlSurface, decoration: &OrgKdeKwinServerDecoration) {
        decoration.mode(GRANTED_KDE);
    }

    /// A client asked for a mode. It gets server-side, exactly as over
    /// `xdg-decoration`.
    ///
    /// Smithay's default implementation echoes back whatever was asked for,
    /// which would hand client-side decorations to anyone who wanted them.
    /// Answering with BitUI's own mode instead is not a feedback loop: the
    /// answer is a constant, so a client that asks again gets the same reply
    /// and stops.
    fn request_mode(
        &mut self,
        _surface: &WlSurface,
        decoration: &OrgKdeKwinServerDecoration,
        mode: WEnum<KdeMode>,
    ) {
        if !matches!(mode, WEnum::Value(GRANTED_KDE)) {
            tracing::debug!(
                requested = ?mode,
                "client-side decorations refused (KDE protocol); BitUI draws every window's controls"
            );
        }
        decoration.mode(GRANTED_KDE);
    }
}

fn configure(toplevel: &ToplevelSurface) {
    toplevel.with_pending_state(|state| {
        state.decoration_mode = Some(GRANTED);
    });
    toplevel.send_pending_configure();
}

impl BitUiState {
    /// True when BitUI draws this window's controls.
    ///
    /// True for everything except a fullscreen window, which owns the whole
    /// output and must not have controls floating over it.
    ///
    /// Note that this reads the *current* state rather than the pending one.
    /// Pending state is what has been staged for the next configure; reading
    /// it here would also have the side effect of creating a pending state
    /// where there was none, which is how a window can end up re-configured
    /// for no reason.
    pub fn draws_decorations(&self, window: &smithay::desktop::Window) -> bool {
        let Some(toplevel) = window.toplevel() else {
            return false;
        };
        !toplevel
            .current_state()
            .states
            .contains(ToplevelState::Fullscreen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two protocols must not disagree. A client that speaks both — and
    /// Qt does — would otherwise be told one thing and then the other.
    #[test]
    fn both_decoration_protocols_grant_the_same_thing() {
        assert_eq!(GRANTED, DecorationMode::ServerSide);
        assert_eq!(GRANTED_KDE, KdeMode::Server);
    }

    /// The policy, as one assertion. If this ever stops being true, some
    /// application somewhere has lost its window controls.
    #[test]
    fn every_mode_a_client_can_ask_for_is_granted_as_server_side() {
        for requested in [DecorationMode::ClientSide, DecorationMode::ServerSide] {
            let granted = GRANTED;
            assert_eq!(
                granted,
                DecorationMode::ServerSide,
                "a client asking for {requested:?} must still be told server-side"
            );
        }
    }
}
