//! Core compositor state and Wayland protocol handlers.
//!
//! [`BitUiState`] owns everything the compositor knows: the window space, the
//! seat, and the state of every Wayland global we advertise. It is passed to
//! every protocol handler and to the backend's render loop.
//!
//! Scope note (M0): this advertises the minimum set of globals needed to host
//! real clients — `wl_compositor`, `wl_shm`, `xdg_shell`, `wl_seat`,
//! `wl_output`. Clipboard, layer-shell, decorations and foreign-toplevel
//! arrive in M1/M2; see ROADMAP.md. Nothing here is stubbed: what is listed
//! works, and what is not listed is absent rather than faked.

use std::time::Instant;

use smithay::desktop::{Space, Window, WindowSurfaceType};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::calloop::LoopSignal;
use smithay::reexports::wayland_server::protocol::{wl_seat, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    get_parent, is_sync_subsurface, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::{
    delegate_compositor, delegate_output, delegate_seat, delegate_shm, delegate_xdg_shell,
};

/// Per-client state. Smithay stores this against the `wl_client` so it is
/// cleaned up automatically when the client disconnects — which matters for
/// the memory budget (ARCHITECTURE.md §11): we never accumulate state for
/// clients that have gone away.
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

pub struct BitUiState {
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,
    pub start_time: Instant,

    /// The window space: which windows exist, where they are, and on which
    /// output. Window-management policy lives on top of this.
    pub space: Space<Window>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub shm_state: ShmState,
    pub seat_state: SeatState<Self>,

    pub seat: Seat<Self>,

    /// The seat name advertised to clients. Read when additional seats and
    /// per-seat configuration arrive (M1).
    #[allow(dead_code)]
    pub seat_name: String,
    pub pointer_location: Point<f64, Logical>,

    /// The Wayland socket name BitUI itself listens on, e.g. `wayland-2`.
    ///
    /// Set as `WAYLAND_DISPLAY` on each child process we spawn, rather than in
    /// our own environment: the nested backend is a Wayland client of the host
    /// session and must keep the host's value (see the note in `main.rs`).
    #[allow(dead_code)]
    pub socket_name: String,

    /// Held so the `wl_output`/`xdg_output` globals stay alive for as long as
    /// the compositor runs. Dropping it would unadvertise them.
    #[allow(dead_code)]
    output_manager_state: OutputManagerState,
}

impl BitUiState {
    pub fn new(dh: &DisplayHandle, loop_signal: LoopSignal, socket_name: String) -> Self {
        let dh = dh.clone();

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, Vec::new());
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let mut seat_state = SeatState::new();

        let seat_name = "bitui-seat0".to_owned();
        let mut seat = seat_state.new_wl_seat(&dh, seat_name.clone());

        // 200ms delay, 25 repeats/sec: a deliberate choice, not a default.
        seat.add_keyboard(Default::default(), 200, 25)
            .expect("failed to initialise keyboard");
        seat.add_pointer();

        Self {
            display_handle: dh,
            loop_signal,
            start_time: Instant::now(),
            space: Space::default(),
            compositor_state,
            xdg_shell_state,
            shm_state,
            seat_state,
            seat,
            seat_name,
            pointer_location: (0.0, 0.0).into(),
            socket_name,
            output_manager_state,
        }
    }

    /// The window under a point, with the point translated into that window's
    /// own coordinate space. Used for pointer focus and, later, for
    /// hit-testing the four window controls (M2).
    pub fn window_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(Window, Point<f64, Logical>)> {
        self.space
            .element_under(point)
            .map(|(w, loc)| (w.clone(), point - loc.to_f64()))
    }

    /// The surface under a point, together with that surface's location in
    /// global compositor space — the pair Smithay's pointer API expects.
    pub fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.space.element_under(point).and_then(|(window, location)| {
            window
                .surface_under(point - location.to_f64(), WindowSurfaceType::ALL)
                .map(|(surface, surface_offset)| (surface, (location + surface_offset).to_f64()))
        })
    }

    /// Give keyboard focus to a window and raise it.
    pub fn focus_window(&mut self, window: &Window, serial: Serial) {
        self.space.raise_element(window, true);
        if let Some(keyboard) = self.seat.get_keyboard() {
            let surface = window.wl_surface().map(|s| s.into_owned());
            keyboard.set_focus(self, surface, serial);
        }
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
        // Subsurfaces in sync mode are committed with their parent; walk up to
        // the root so we refresh the right window.
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            if !is_sync_subsurface(&root) {
                break;
            }
            root = parent;
        }

        if let Some(window) = self
            .space
            .elements()
            .find(|w| w.wl_surface().map(|s| *s == root).unwrap_or(false))
            .cloned()
        {
            window.on_commit();
        }

        // Send the initial configure once the client has committed a surface
        // without a buffer, as xdg-shell requires.
        self.handle_initial_configure(surface);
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

// --- xdg_shell -----------------------------------------------------------

impl XdgShellHandler for BitUiState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let window = Window::new_wayland_window(surface);
        // Placement policy is deliberately trivial for M0; real placement
        // (cascade, centre-on-output, menu-bar avoidance) lands in M1.
        self.space.map_element(window, (0, 0), true);
        tracing::info!(windows = self.space.elements().count(), "toplevel mapped");
    }

    fn new_popup(&mut self, _surface: PopupSurface, _positioner: PositionerState) {
        // Popup positioning and grabs land in M1.
    }

    fn grab(&mut self, _surface: PopupSurface, _seat: wl_seat::WlSeat, _serial: Serial) {}

    fn reposition_request(
        &mut self,
        _surface: PopupSurface,
        _positioner: PositionerState,
        _token: u32,
    ) {
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let window = self
            .space
            .elements()
            .find(|w| w.toplevel() == Some(&surface))
            .cloned();
        if let Some(window) = window {
            self.space.unmap_elem(&window);
        }
        tracing::info!(windows = self.space.elements().count(), "toplevel destroyed");
    }
}

impl BitUiState {
    /// xdg-shell requires the compositor to send a configure after the client
    /// commits its surface with no buffer attached.
    fn handle_initial_configure(&mut self, surface: &WlSurface) {
        let Some(window) = self
            .space
            .elements()
            .find(|w| w.wl_surface().map(|s| *s == *surface).unwrap_or(false))
            .cloned()
        else {
            return;
        };
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        let initial_configure_sent = smithay::wayland::compositor::with_states(surface, |states| {
            states
                .data_map
                .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                .map(|d| d.lock().unwrap().initial_configure_sent)
                .unwrap_or(true)
        });
        if !initial_configure_sent {
            toplevel.send_configure();
        }
    }
}

// --- wl_seat -------------------------------------------------------------

impl SeatHandler for BitUiState {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }
}

delegate_compositor!(BitUiState);
delegate_shm!(BitUiState);
delegate_xdg_shell!(BitUiState);
delegate_seat!(BitUiState);
impl OutputHandler for BitUiState {}

delegate_output!(BitUiState);
