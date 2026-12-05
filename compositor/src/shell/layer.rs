//! `wlr-layer-shell`: the surfaces BitUI's own shell is built from.
//!
//! The global menu bar, the Dock, the search overlay and the wallpaper are all
//! layer surfaces. This is the protocol the whole desktop shell stands on, so
//! it has to be right before any of M3, M4 or M5 can be real.
//!
//! Exclusive zones are the important part: a surface that claims one shrinks
//! the area available to ordinary windows, which is what stops a maximized
//! window sliding under the menu bar.

use smithay::desktop::{layer_map_for_output, LayerSurface};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface as WlrLayerSurface, WlrLayerShellHandler, WlrLayerShellState,
};

use crate::focus::FocusTarget;
use crate::state::BitUiState;

impl WlrLayerShellHandler for BitUiState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        wl_output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let output = wl_output
            .as_ref()
            .and_then(Output::from_resource)
            .or_else(|| self.active_output());

        let Some(output) = output else {
            // No output to put it on: tell the client rather than leaving it
            // waiting for a configure that will never come.
            tracing::warn!(
                namespace = %namespace,
                "layer surface requested but there is no output; closing it"
            );
            surface.send_close();
            return;
        };

        let layer_surface = LayerSurface::new(surface, namespace.clone());
        {
            let mut map = layer_map_for_output(&output);
            if let Err(err) = map.map_layer(&layer_surface) {
                tracing::warn!(namespace = %namespace, "cannot map layer surface: {err}");
                return;
            }
        }

        tracing::info!(
            namespace = %namespace,
            output = output.name(),
            "layer surface mapped"
        );

        // An exclusive zone changes how much room windows have, so re-apply
        // the layout for anything already open.
        self.reflow_output(&output);
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let mut affected = None;
        for output in self.space.outputs() {
            let mut map = layer_map_for_output(output);
            let found = map
                .layers()
                .find(|l| l.layer_surface() == &surface)
                .cloned();
            if let Some(layer) = found {
                map.unmap_layer(&layer);
                affected = Some(output.clone());
                break;
            }
        }
        if let Some(output) = affected {
            self.reflow_output(&output);
        }
    }
}

impl BitUiState {
    /// Re-arrange layer surfaces on an output and re-fit anything that was
    /// sized to the old zone.
    pub fn reflow_output(&mut self, output: &Output) {
        {
            let mut map = layer_map_for_output(output);
            map.arrange();
        }

        // A zoomed window was sized to the previous zone, so resize it to the
        // new one. Floating windows keep their geometry, but they may now be
        // sitting under a panel that just appeared, so they get clamped back.
        let zoomed: Vec<_> = self
            .space
            .elements()
            .filter(|w| self.is_zoomed(w))
            .cloned()
            .collect();

        for window in zoomed {
            self.fit_zoomed_window(output, &window);
        }

        let floating: Vec<_> = self
            .space
            .elements()
            .filter(|w| !self.is_zoomed(w))
            .cloned()
            .collect();

        for window in floating {
            if let Some(location) = self.space.element_location(&window) {
                let clamped = self.clamp_window_location(&window, location);
                if clamped != location {
                    self.space.map_element(window, clamped, false);
                }
            }
        }
    }

    /// The layer surface that owns a `wl_surface`, if any.
    pub fn layer_for_surface(&self, surface: &WlSurface) -> Option<(Output, LayerSurface)> {
        for output in self.space.outputs() {
            let map = layer_map_for_output(output);
            if let Some(layer) = map.layer_for_surface(
                surface,
                smithay::desktop::WindowSurfaceType::ALL,
            ) {
                return Some((output.clone(), layer.clone()));
            }
        }
        None
    }

    /// Give keyboard focus to a layer surface — used by the search overlay
    /// (M5) and by menus in the menu bar (M3). Only honoured if the surface
    /// asked for keyboard interactivity.
    #[allow(dead_code)]
    pub fn focus_layer(&mut self, layer: &LayerSurface, serial: smithay::utils::Serial) {
        if !layer.can_receive_keyboard_focus() {
            return;
        }
        if let Some(keyboard) = self.seat.get_keyboard() {
            let target = FocusTarget::layer(layer.wl_surface().clone());
            keyboard.set_focus(self, Some(target), serial);
        }
    }
}

/// Per-commit work for layer surfaces: send the initial configure, and
/// re-arrange if the surface's exclusive zone or anchors changed.
pub fn handle_commit(state: &mut BitUiState, surface: &WlSurface) {
    let Some((output, layer)) = state.layer_for_surface(surface) else {
        return;
    };

    let initial_configure_sent = smithay::wayland::compositor::with_states(surface, |states| {
        states
            .data_map
            .get::<smithay::wayland::shell::wlr_layer::LayerSurfaceData>()
            .map(|d| d.lock().unwrap().initial_configure_sent)
            .unwrap_or(true)
    });

    {
        let mut map = layer_map_for_output(&output);
        map.arrange();
    }

    if !initial_configure_sent {
        layer.layer_surface().send_configure();
    }

    state.reflow_output(&output);
}
