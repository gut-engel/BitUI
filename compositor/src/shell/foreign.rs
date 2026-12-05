//! `ext-foreign-toplevel-list-v1`: letting other processes see the window list.
//!
//! The Dock (M4) and the global menu bar (M3) both need to know which windows
//! exist, what they are called, and which one is active.
//!
//! ## Why this protocol, and what it does not do
//!
//! ARCHITECTURE.md originally named `wlr-foreign-toplevel-management-v1` for
//! this. Smithay 0.7 does not implement it, and it has been superseded by the
//! `ext-` family, so BitUI uses the standardised
//! `ext-foreign-toplevel-list-v1` instead.
//!
//! That protocol is deliberately **read-only**: it reports each toplevel's
//! title, app-id and a stable identifier, and nothing more. It cannot
//! activate, close or minimize a window, and it does not say which window is
//! focused. Those are exactly the things the Dock needs, so they travel over
//! BitUI's own D-Bus interface instead — D-Bus is already the architecture's
//! IPC choice, and BitUI's shell is a first-party component, not a third-party
//! panel.
//!
//! What this protocol buys us is that *other* tools — a status bar, a window
//! switcher, a screen reader — can enumerate BitUI's windows without any
//! BitUI-specific code. That is worth having on its own.

use smithay::desktop::Window;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};

use crate::state::{window_data, BitUiState};

impl ForeignToplevelListHandler for BitUiState {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.foreign_toplevel_list_state
    }
}

impl BitUiState {
    /// Announce a newly mapped window to anything watching the toplevel list.
    pub fn announce_toplevel(&mut self, window: &Window) {
        if window_data(window).borrow().foreign_handle.is_some() {
            return;
        }
        let (title, app_id) = window_identity(window);
        let handle = self
            .foreign_toplevel_list_state
            .new_toplevel::<Self>(title, app_id);
        window_data(window).borrow_mut().foreign_handle = Some(handle);
    }

    /// Push a changed title or app-id out to watchers. Called on commit, so it
    /// only sends when something actually changed — a `done` event per frame
    /// would be a lot of needless traffic.
    pub fn refresh_toplevel_identity(&mut self, window: &Window) {
        let (title, app_id) = window_identity(window);

        let handle = window_data(window).borrow().foreign_handle.clone();
        let Some(handle) = handle else {
            return;
        };

        let mut changed = false;
        if handle.title() != title {
            handle.send_title(&title);
            changed = true;
        }
        if handle.app_id() != app_id {
            handle.send_app_id(&app_id);
            changed = true;
        }
        if changed {
            handle.send_done();
        }
    }

    /// Withdraw a window from the toplevel list.
    pub fn withdraw_toplevel(&mut self, window: &Window) {
        let handle = window_data(window).borrow_mut().foreign_handle.take();
        if let Some(handle) = handle {
            self.foreign_toplevel_list_state.remove_toplevel(&handle);
        }
    }

    /// Every window currently in the list, with its title and app-id. This is
    /// the data the Dock and the menu bar will read over D-Bus.
    #[allow(dead_code)]
    pub fn toplevel_identities(&self) -> Vec<(String, String, String)> {
        self.space
            .elements()
            .chain(self.minimized.iter())
            .filter_map(|window| {
                let handle: ForeignToplevelHandle =
                    window_data(window).borrow().foreign_handle.clone()?;
                Some((handle.identifier(), handle.title(), handle.app_id()))
            })
            .collect()
    }
}

/// A window's title and app-id, with sane fallbacks. An empty title is
/// common while a window is starting up, and the Dock must not show a blank
/// label — so the app-id stands in, and only if both are empty do we admit we
/// do not know.
fn window_identity(window: &Window) -> (String, String) {
    let Some(toplevel) = window.toplevel() else {
        return (String::new(), String::new());
    };
    smithay::wayland::compositor::with_states(toplevel.wl_surface(), |states| {
        let data = states
            .data_map
            .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>();
        let Some(data) = data else {
            return (String::new(), String::new());
        };
        let data = data.lock().unwrap();
        let app_id = data.app_id.clone().unwrap_or_default();
        let title = data
            .title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| app_id.clone());
        (title, app_id)
    })
}
