//! Core compositor state and the generic Wayland protocol handlers.
//!
//! [`BitUiState`] owns everything the compositor knows. Protocol handlers that
//! amount to real policy live in their own modules under [`crate::shell`];
//! the ones here are the plumbing ones (compositor, shm, seat, output,
//! selections).

use std::cell::RefCell;
use std::time::Instant;

use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{PopupManager, Space, Window, WindowSurfaceType};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::LoopSignal;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    get_parent, is_sync_subsurface, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListState};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState,
};
use smithay::wayland::selection::{SelectionHandler, SelectionTarget};
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::{
    delegate_compositor, delegate_data_device, delegate_output, delegate_primary_selection,
    delegate_seat, delegate_shm,
};

use crate::config::Config;
use crate::focus::FocusTarget;
use crate::input::bindings::Keymap;

/// Per-client state. Smithay stores this against the `wl_client`, so it is
/// cleaned up when the client disconnects and we never accumulate state for
/// clients that have gone away (ARCHITECTURE.md §11).
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl smithay::reexports::wayland_server::backend::ClientData for ClientState {
    fn initialized(&self, _client_id: smithay::reexports::wayland_server::backend::ClientId) {}
    fn disconnected(
        &self,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _reason: smithay::reexports::wayland_server::backend::DisconnectReason,
    ) {
    }
}

/// BitUI's own per-window bookkeeping, stored in the window's user data.
#[derive(Debug, Default)]
pub struct WindowData {
    /// Geometry before GREEN zoomed the window, so restore puts it back
    /// exactly where it was.
    pub pre_zoom_geometry: Option<Rectangle<i32, Logical>>,
    /// True while the window is minimized and therefore unmapped.
    pub minimized: bool,
    /// Position it had before being minimized.
    pub pre_minimize_location: Option<Point<i32, Logical>>,
    /// Handle for `ext-foreign-toplevel-list-v1`, so external tools can see
    /// this window. `None` until the window is mapped.
    pub foreign_handle: Option<ForeignToplevelHandle>,
    /// True once the window has been given its initial position. Placement
    /// waits for the first committed buffer, because only then is the
    /// window's real size known.
    pub placed: bool,
}

/// Fetch (creating on first use) BitUI's data for a window.
pub fn window_data(window: &Window) -> &RefCell<WindowData> {
    window
        .user_data()
        .get_or_insert(|| RefCell::new(WindowData::default()))
}

pub struct BitUiState {
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,
    pub start_time: Instant,
    pub config: Config,
    pub keymap: Keymap,

    /// The window space: which windows exist, where they are, on which output.
    pub space: Space<Window>,
    /// Popups (menus, tooltips) for both xdg and layer-shell parents.
    pub popups: PopupManager,
    /// Windows the user minimized. They are unmapped from the space, so they
    /// are held here to stay reachable (by Alt+Tab now, by the Dock in M4).
    pub minimized: Vec<Window>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub layer_shell_state: WlrLayerShellState,
    /// Held so the `zxdg_decoration_manager_v1` global stays advertised; the
    /// negotiation itself runs through `shell::decoration`.
    #[allow(dead_code)]
    pub xdg_decoration_state: XdgDecorationState,
    pub shm_state: ShmState,
    pub seat_state: SeatState<Self>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub foreign_toplevel_list_state: ForeignToplevelListState,

    pub seat: Seat<Self>,
    pub seat_name: String,
    pub pointer_location: Point<f64, Logical>,

    /// How many windows have been placed, to step the cascade.
    pub placement_counter: usize,

    /// The Wayland socket BitUI listens on, e.g. `wayland-2`.
    ///
    /// Set as `WAYLAND_DISPLAY` on each child we spawn, never in our own
    /// environment: the nested backend is a Wayland client of the host
    /// session and must keep the host's value (see the note in `main.rs`).
    pub socket_name: String,

    /// Held so the `wl_output`/`xdg_output` globals stay alive.
    #[allow(dead_code)]
    output_manager_state: OutputManagerState,
}

impl BitUiState {
    pub fn new(
        dh: &DisplayHandle,
        loop_signal: LoopSignal,
        socket_name: String,
        config: Config,
    ) -> Self {
        let dh = dh.clone();

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, Vec::new());
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let foreign_toplevel_list_state = ForeignToplevelListState::new::<Self>(&dh);
        let mut seat_state = SeatState::new();

        let seat_name = "bitui-seat0".to_owned();
        let mut seat = seat_state.new_wl_seat(&dh, seat_name.clone());

        let xkb_config = smithay::input::keyboard::XkbConfig {
            layout: &config.input.keyboard_layout,
            variant: &config.input.keyboard_variant,
            options: config.input.keyboard_options.clone(),
            ..Default::default()
        };
        if let Err(err) = seat.add_keyboard(
            xkb_config,
            config.input.repeat_delay_ms,
            config.input.repeat_rate,
        ) {
            tracing::error!(
                "keyboard layout {:?} rejected ({err}); falling back to the system default",
                config.input.keyboard_layout
            );
            seat.add_keyboard(
                Default::default(),
                config.input.repeat_delay_ms,
                config.input.repeat_rate,
            )
            .expect("the default keyboard layout must load");
        }
        seat.add_pointer();

        let keymap = Keymap::from_config(&config.keybindings);

        Self {
            display_handle: dh,
            loop_signal,
            start_time: Instant::now(),
            config,
            keymap,
            space: Space::default(),
            popups: PopupManager::default(),
            minimized: Vec::new(),
            compositor_state,
            xdg_shell_state,
            layer_shell_state,
            xdg_decoration_state,
            shm_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            foreign_toplevel_list_state,
            seat,
            seat_name,
            pointer_location: (0.0, 0.0).into(),
            placement_counter: 0,
            socket_name,
            output_manager_state,
        }
    }

    /// The output the pointer is on, or the first one as a fallback.
    pub fn active_output(&self) -> Option<Output> {
        self.space
            .output_under(self.pointer_location)
            .next()
            .or_else(|| self.space.outputs().next())
            .cloned()
    }

    /// The area of `output` available to ordinary windows: the output minus
    /// any exclusive layer-shell zones, so nothing is ever placed under the
    /// global menu bar or behind the Dock.
    pub fn window_zone(&self, output: &Output) -> Rectangle<i32, Logical> {
        let output_geometry = self
            .space
            .output_geometry(output)
            .unwrap_or_else(|| Rectangle::new(Point::from((0, 0)), Size::from((1920, 1080))));

        let mut zone = smithay::desktop::layer_map_for_output(output).non_exclusive_zone();
        // `non_exclusive_zone` is output-relative; place it in global space.
        zone.loc += output_geometry.loc;
        zone
    }

    /// The window under a point, with the point translated into that window's
    /// own coordinate space. Used for pointer focus and, in M2, for
    /// hit-testing the four window controls.
    pub fn window_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(Window, Point<f64, Logical>)> {
        self.space
            .element_under(point)
            .map(|(w, loc)| (w.clone(), point - loc.to_f64()))
    }

    /// The surface under a point, together with that surface's location in
    /// global space — the pair Smithay's pointer API expects.
    ///
    /// Checks, in the order the user sees them: popups, then overlay and top
    /// layer surfaces, then windows, then bottom and background layers.
    pub fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(FocusTarget, Point<f64, Logical>)> {
        use smithay::wayland::shell::wlr_layer::Layer;

        let output = self.active_output()?;
        let output_geometry = self.space.output_geometry(&output)?;
        let layers = smithay::desktop::layer_map_for_output(&output);
        let output_relative = point - output_geometry.loc.to_f64();

        let upper = [Layer::Overlay, Layer::Top];
        let lower = [Layer::Bottom, Layer::Background];

        let layer_hit = |which: &[Layer]| {
            which
                .iter()
                .flat_map(|l| layers.layers_on(*l))
                .find_map(|layer| {
                    let geometry = layers.layer_geometry(layer)?;
                    let local = output_relative - geometry.loc.to_f64();
                    layer
                        .surface_under(local, WindowSurfaceType::ALL)
                        .map(|(surface, offset)| {
                            (
                                FocusTarget::layer(surface),
                                (geometry.loc + offset).to_f64() + output_geometry.loc.to_f64(),
                            )
                        })
                })
        };

        layer_hit(&upper)
            .or_else(|| {
                self.space.element_under(point).and_then(|(window, loc)| {
                    window
                        .surface_under(point - loc.to_f64(), WindowSurfaceType::ALL)
                        .map(|(surface, offset)| {
                            (FocusTarget::window(surface), (loc + offset).to_f64())
                        })
                })
            })
            .or_else(|| layer_hit(&lower))
    }

    /// Give keyboard focus to a window and raise it.
    pub fn focus_window(&mut self, window: &Window, serial: Serial) {
        self.space.raise_element(window, true);
        if let Some(keyboard) = self.seat.get_keyboard() {
            let target = window
                .wl_surface()
                .map(|s| FocusTarget::window(s.into_owned()));
            keyboard.set_focus(self, target, serial);
        }
    }

    /// Drop keyboard focus entirely.
    pub fn clear_focus(&mut self, serial: Serial) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, None, serial);
        }
    }

    /// The application window that currently holds keyboard focus.
    ///
    /// Returns `None` when focus is on a panel or a popup rather than a
    /// window, which is what keeps the menu bar showing the real active
    /// application rather than the Dock.
    pub fn focused_window(&self) -> Option<Window> {
        let focus = self.seat.get_keyboard()?.current_focus()?;
        if !focus.is_window() {
            return None;
        }
        self.window_for_surface(&focus.surface)
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<Window> {
        self.space
            .elements()
            .find(|w| {
                w.wl_surface()
                    .map(|s| *s == *surface)
                    .unwrap_or(false)
            })
            .cloned()
    }
}

// --- wl_compositor -------------------------------------------------------

impl CompositorHandler for BitUiState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("client without BitUI client state")
            .compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        // This must come first. It records the newly attached buffer against
        // the surface — its size, scale, transform and damage. Without it a
        // surface has no known size, so every window's bounding box stays
        // zero, placement never runs, and the renderer has no buffer to
        // import: the window is mapped but nothing of it is ever drawn.
        on_commit_buffer_handler::<Self>(surface);

        // Subsurfaces in sync mode commit with their parent, so walk up to the
        // root to refresh the right window.
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            if !is_sync_subsurface(&root) {
                break;
            }
            root = parent;
        }

        if let Some(window) = self.window_for_surface(&root) {
            window.on_commit();
        }
        self.popups.commit(surface);

        crate::shell::xdg::handle_commit(self, surface);
        crate::shell::layer::handle_commit(self, surface);

        self.space.refresh();
    }
}

impl BufferHandler for BitUiState {
    fn buffer_destroyed(
        &mut self,
        _buffer: &smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer,
    ) {
    }
}

impl ShmHandler for BitUiState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

// --- wl_seat -------------------------------------------------------------

impl SeatHandler for BitUiState {
    type KeyboardFocus = FocusTarget;
    type PointerFocus = FocusTarget;
    type TouchFocus = FocusTarget;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }
}

impl OutputHandler for BitUiState {}

// --- selections (clipboard, primary) -------------------------------------

impl SelectionHandler for BitUiState {
    type SelectionUserData = ();

    fn new_selection(
        &mut self,
        _ty: SelectionTarget,
        _source: Option<smithay::wayland::selection::SelectionSource>,
        _seat: Seat<Self>,
    ) {
    }
}

impl DataDeviceHandler for BitUiState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for BitUiState {}
impl ServerDndGrabHandler for BitUiState {}

impl PrimarySelectionHandler for BitUiState {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}

delegate_compositor!(BitUiState);
delegate_shm!(BitUiState);
delegate_seat!(BitUiState);
delegate_output!(BitUiState);
delegate_data_device!(BitUiState);
delegate_primary_selection!(BitUiState);
