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
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::{LoopHandle, LoopSignal};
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
use smithay::wayland::shell::kde::decoration::KdeDecorationState;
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
use crate::shell::confirm::ConfirmDialog;
use crate::shell::painted::Painted;
use crate::shell::controls::geometry::{Control, Metrics};
use crate::shell::controls::paint::{ControlsState, Palette};
use crate::shell::cursor::Cursor;
use crate::shell::draw::text::Font;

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
    /// The id the shell refers to this window by, assigned on first use and
    /// never reused.
    pub id: Option<u32>,
    /// The colour of this window's own top edge, read out of the rendered
    /// frame, which the notch above it is painted in so the two read as one
    /// surface. `None` until the first sample. See `backend::edge`.
    pub edge: Option<crate::shell::controls::paint::Rgba8>,
    /// True once the window has been given its initial position. Placement
    /// waits for the first committed buffer, because only then is the
    /// window's real size known.
    pub placed: bool,
    /// The window's three controls: their painted pixels and the interaction
    /// state those depend on. `None` for a window BitUI does not decorate
    /// (one that insisted on drawing its own frame, or a fullscreen one), so
    /// an undecorated window costs nothing.
    pub controls: Option<Controls>,
}

/// A window's three controls, as the compositor holds them.
#[derive(Debug, Default)]
pub struct Controls {
    /// The control the pointer is over, if any.
    pub hovered: Option<Control>,
    /// The control the pointer went down on, and so the one that will be
    /// activated if the pointer comes back up on it. Press-and-release on the
    /// same control is what every other desktop does, and what lets a user
    /// change their mind about RED by sliding off it before letting go.
    pub pressed: Option<Control>,
    /// When RED went down, as long as the pointer has stayed on it. This is
    /// the hold that force-quits: see
    /// [`HOLD_TO_KILL`](crate::shell::controls::HOLD_TO_KILL).
    pub pressed_at: Option<std::time::Instant>,
    /// Whether the pointer is near this window's controls, which is what
    /// makes the three glyphs appear as a group.
    pub pointer_over: bool,
    /// How far out the notch has slid, from 0 (hidden behind the window's own
    /// top edge) to 1. The controls are not there until the pointer goes for
    /// them.
    pub reveal: f32,
    /// The painted overlay, repainted only when the appearance changes.
    pub surface: Painted<ControlsState>,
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
    /// For scheduling work, such as the delay between a force-kill's SIGTERM
    /// and its SIGKILL.
    pub loop_handle: LoopHandle<'static, Self>,
    pub start_time: Instant,
    pub config: Config,
    pub keymap: Keymap,

    /// The window space: which windows exist, where they are, on which output.
    pub space: Space<Window>,
    /// Popups (menus, tooltips) for both xdg and layer-shell parents.
    pub popups: PopupManager,
    /// Every input device currently plugged in.
    ///
    /// Device settings used to be applied once, when a device
    /// appeared, so changing the pointer speed or the scroll
    /// direction in Settings did nothing until the mouse was
    /// unplugged and plugged back in. Holding them lets a reload
    /// reach the devices that are already here.
    pub input_devices: Vec<smithay::reexports::input::Device>,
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
    /// The *other* decoration protocol, KDE's. GTK 4 never learnt
    /// `xdg-decoration`, so for a large family of applications this is the
    /// only way to say "I will draw your frame"; see `shell::decoration`.
    pub kde_decoration_state: KdeDecorationState,
    pub shm_state: ShmState,
    pub seat_state: SeatState<Self>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub foreign_toplevel_list_state: ForeignToplevelListState,

    pub seat: Seat<Self>,
    pub pointer_location: Point<f64, Logical>,

    /// How many windows have been placed, to step the cascade.
    pub placement_counter: usize,
    /// Counter for unique systemd scope names.
    pub launch_counter: u64,
    /// Next id to hand out for a window on the D-Bus interface. A `Cell`
    /// because ids are assigned lazily from `&self`.
    pub next_window_id: std::cell::Cell<u32>,
    /// The session bus connection, when there is one. Used to emit signals;
    /// requests arrive through a calloop channel instead. `None` when no
    /// session bus was reachable, which is normal in a test harness.
    pub dbus: Option<zbus::blocking::Connection>,
    /// The last notch position announced to the shell, so the signal is only
    /// emitted when it actually changes. `None` until the first frame.
    pub last_notch: Option<crate::dbus::NotchInfo>,
    /// When the last frame's state was worked out, so that an animation can
    /// be advanced by the time that actually passed rather than by a frame.
    /// When and where the last pointer press landed, for double clicks.
    pub last_click: Option<(u32, smithay::utils::Point<f64, smithay::utils::Logical>)>,
    pub last_frame: std::time::Instant,
    /// When the panels were last refreshed, which is what their animations
    /// are stepped by.
    pub last_panel_frame: std::time::Instant,

    /// Control proportions, derived once from the configured band height.
    pub controls_metrics: Metrics,
    /// Control and dialog colours.
    /// What the Wi-Fi menu shows, as the backend last reported it, and the
    /// handle commands go back out through.
    pub wifi: crate::net::Wifi,
    pub radio: Option<crate::net::Radio>,
    pub bluetooth: crate::bt::Bluetooth,
    pub bt_radio: Option<crate::bt::Radio>,
    /// The volume, set and read on a thread of its own so that dragging the
    /// Sound slider never forks a process on the compositor's own thread
    /// (`shell::panel::mixer`).
    pub mixer: Option<crate::shell::panel::mixer::Mixer>,
    pub palette: Palette,
    /// Which appearance [`Self::palette`] is for, so that Automatic can
    /// notice when the desktop has crossed from light to dark.
    pub palette_is_dark: bool,

    /// The menu bar and the Dock: BitUI's own, drawn by the compositor, as
    /// much a part of it as the window controls (`shell::panel`).
    pub panels: crate::shell::panel::Panels,
    /// The shader that cuts window corners, compiled once the renderer
    /// exists. `None` if it would not compile, in which case windows keep
    /// square corners rather than not being drawn.
    pub corner_shader: Option<smithay::backend::renderer::gles::GlesTexProgram>,
    /// The pointer BitUI draws. The compositor draws its own rather than
    /// relying on a cursor theme, so the desktop looks like itself before any
    /// application has started. See `shell::cursor`.
    pub cursor: Cursor,
    /// The drop shadow every window shares, as a nine-slice atlas.
    ///
    /// One small buffer for the whole desktop rather than one per window:
    /// see [`crate::shell::shadow`] for why.
    pub shadow: crate::shell::painted::Painted<crate::shell::shadow::Metrics>,
    /// The desktop itself, painted small and stretched over each screen.
    pub wallpaper: crate::shell::painted::Painted<crate::shell::wallpaper::Key>,
    /// The lock screen, when the session is locked. `None` is the
    /// normal state; its presence is what "locked" means, so there is
    /// no separate flag that could disagree with it.
    pub lock: Option<crate::shell::lock::Lock>,
    /// Per-window wobble, for the windows that are currently wobbling.
    ///
    /// Only windows actually in motion have an entry: a settled one is
    /// removed, so an idle desktop holds none of these.
    pub wobbles: Vec<(Window, crate::shell::wobble::Wobble)>,
    /// Which windows the dragged one already overlaps, so that a window
    /// already sat on is not bumped again every frame — only the moment
    /// of contact counts.
    pub wobble_touching: Vec<Window>,
    /// When the wobbles were last stepped.
    pub wobble_clock: Option<std::time::Instant>,
    /// What the lock screen is drawn into, one buffer per screen.
    pub lock_surfaces: Vec<crate::shell::painted::Painted<crate::shell::lock::LockKeyFrame>>,
    /// The decoded desktop picture, when one is configured and loaded:
    /// its path, a number that changes when the file does, and the
    /// pixels. Held once for the whole desktop and cropped per screen,
    /// so two monitors of different shapes share one copy.
    /// The decoded picture, held only between reading it and painting
    /// it into the buffer above. Released immediately afterwards: the
    /// painted buffer is what puts the desktop on the screen, and
    /// keeping the pixels as well cost seven megabytes for nothing.
    pub wallpaper_photo: Option<(std::path::PathBuf, u64, bitui_draw::picture::Picture)>,
    /// The picture's size, kept after the pixels are released, because
    /// cropping it to each screen's shape needs it.
    pub wallpaper_size: Option<smithay::utils::Size<i32, smithay::utils::Logical>>,
    /// Which picture is in the buffer: the path and a number that
    /// changes when the file does.
    pub wallpaper_chosen: Option<(std::path::PathBuf, u64)>,
    /// Where the rotation has got to, when one is running.
    pub wallpaper_rotation: crate::shell::wallpaper::Rotation,
    /// A picture whose decode cost more than the whole memory budget,
    /// waiting to be shown to the user. Cleared once they have been
    /// told, and never set at all once they have said not to.
    pub wallpaper_warning: Option<crate::shell::wallpaper::TooLarge>,
    /// What the client under the pointer last asked for: a named shape, its
    /// own surface of pixels, or nothing at all. See `SeatHandler::cursor_image`.
    pub cursor_status: CursorImageStatus,
    /// The pointer BitUI wants regardless of the client, because the pointer
    /// is over something the compositor owns — a window's resize halo, or its
    /// controls. `None` when the client under the pointer decides.
    pub frame_cursor: Option<crate::shell::cursor::Shape>,
    /// When the windows' edge colours were last read out of the frame, so the
    /// notch can continue the window it hangs from. See `backend::edge`.
    pub edge_sampler: crate::backend::edge::EdgeSampler,
    /// The font the compositor draws body text with.
    /// `None` when no font could be found, in which case BitUI draws its
    /// frames without text rather than refusing to start.
    pub font: Option<Font>,
    /// A heavier face, for dialog headings. Falls back to the regular face
    /// when the system has only one weight installed.
    pub font_strong: Option<Font>,

    /// The open force-kill confirmation dialog, if any. At most one: it is
    /// modal, because agreeing to destroy work should not be something that
    /// happens in a stack.
    pub confirm: Option<ConfirmDialog>,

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
        loop_handle: LoopHandle<'static, Self>,
        socket_name: String,
        config: Config,
    ) -> Self {
        let dh = dh.clone();

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        // Announced as `Server`, which is what a client that never asks gets
        // told the default is.
        let kde_decoration_state = KdeDecorationState::new::<Self>(
            &dh,
            smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode::Server,
        );
        let shm_state = ShmState::new::<Self>(&dh, Vec::new());
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let foreign_toplevel_list_state = ForeignToplevelListState::new::<Self>(&dh);
        let mut seat_state = SeatState::new();

        // One seat for now. Multi-seat is not a BitUI goal: a desktop that
        // supports two people at one machine costs complexity everywhere and
        // is used by almost nobody.
        let mut seat = seat_state.new_wl_seat(&dh, "bitui-seat0");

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
        let mut controls_metrics = Metrics::new(config.appearance.controls_height);
        if let Some(halo) = config.appearance.resize_halo {
            controls_metrics.resize_halo = halo.clamp(0, 64);
        }

        let palette = Palette::for_theme(config.appearance.theme);
        let panels = crate::shell::panel::Panels::new(
            config.appearance.bar_height,
            config.themes.font_size,
        );
        // Automatic starts dark and corrects itself on the first frame that
        // has a backdrop to read, which is a twentieth of a second later.
        let starts_dark = config.appearance.is_dark(None);

        let font = Font::discover(config.appearance.font.as_deref());
        match &font {
            Some(font) => tracing::info!(path = ?font.path(), "ui font"),
            None => tracing::warn!(
                "no usable font found, so the force-kill dialog will be drawn \
                 without text. Set appearance.font in compositor.toml to a \
                 font file."
            ),
        }
        let font_strong = font
            .as_ref()
            .and_then(|_| Font::discover_strong(config.appearance.font_strong.as_deref()));
        if let Some(strong) = &font_strong {
            tracing::debug!(path = ?strong.path(), "ui font, heavier weight");
        }

        Self {
            display_handle: dh,
            loop_signal,
            loop_handle,
            start_time: Instant::now(),
            config,
            keymap,
            space: Space::default(),
            popups: PopupManager::default(),
            input_devices: Vec::new(),
            minimized: Vec::new(),
            compositor_state,
            xdg_shell_state,
            layer_shell_state,
            xdg_decoration_state,
            kde_decoration_state,
            shm_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            foreign_toplevel_list_state,
            seat,
            pointer_location: (0.0, 0.0).into(),
            placement_counter: 0,
            launch_counter: 0,
            // 1 rather than 0, so an uninitialised id in a caller is obvious.
            next_window_id: std::cell::Cell::new(1),
            dbus: None,
            last_notch: None,
            last_click: None,
            last_frame: std::time::Instant::now(),
            last_panel_frame: std::time::Instant::now(),
            controls_metrics,
            wifi: crate::net::Wifi::default(),
            radio: None,
            bluetooth: crate::bt::Bluetooth::default(),
            bt_radio: None,
            mixer: None,
            palette,
            palette_is_dark: starts_dark,
            panels,
            corner_shader: None,
            cursor: Cursor::default(),
            shadow: crate::shell::painted::Painted::new(),
            wallpaper: crate::shell::painted::Painted::new(),
            lock: None,
            wobbles: Vec::new(),
            wobble_touching: Vec::new(),
            wobble_clock: None,
            lock_surfaces: Vec::new(),
            wallpaper_photo: None,
            wallpaper_size: None,
            wallpaper_chosen: None,
            wallpaper_rotation: Default::default(),
            wallpaper_warning: None,
            cursor_status: CursorImageStatus::default_named(),
            frame_cursor: None,
            edge_sampler: crate::backend::edge::EdgeSampler::new(),
            font,
            font_strong,
            confirm: None,
            socket_name,
            output_manager_state,
        }
    }

    /// The output the pointer is on, or the first one as a fallback.
    /// Read the configuration file again and apply it to the running
    /// desktop.
    ///
    /// Everything the config feeds has to be re-derived here, because the
    /// values were copied out of it at startup rather than read through it
    /// on every frame — which is the right trade for something read sixty
    /// times a second and changed twice a year, but it does mean this
    /// function is the one place that has to stay in step with
    /// `BitUiState::new`.
    ///
    /// Returns what went wrong, if anything. A config that no longer parses
    /// leaves the running desktop exactly as it was: a typo in a file
    /// should not take the session down with it.
    pub fn reload_config(&mut self) -> Result<(), String> {
        let config = crate::config::Config::load_checked().map_err(|error| error.to_string())?;

        // Keyboard: the layout and the repeat rate are the seat's, not
        // ours, so they have to be pushed back into it.
        if let Some(keyboard) = self.seat.get_keyboard() {
            let xkb = smithay::input::keyboard::XkbConfig {
                rules: "",
                model: "",
                layout: &config.input.keyboard_layout,
                variant: &config.input.keyboard_variant,
                options: config.input.keyboard_options.clone(),
            };
            if let Err(error) = keyboard.set_xkb_config(self, xkb) {
                tracing::warn!(%error, "the new keyboard layout was refused; keeping the old one");
            }
            keyboard.change_repeat_info(config.input.repeat_rate, config.input.repeat_delay_ms);
        }

        self.keymap = crate::input::bindings::Keymap::from_config(&config.keybindings);

        // Pointer speed, scroll direction, tap-to-click: properties
        // of each device, pushed back into libinput. Without this a
        // change in Settings waited for the device to be unplugged.
        for device in &mut self.input_devices {
            crate::input::devices::apply(device, &config.input);
        }

        let mut controls_metrics =
            crate::shell::controls::geometry::Metrics::new(config.appearance.controls_height);
        if let Some(halo) = config.appearance.resize_halo {
            controls_metrics.resize_halo = halo.clamp(0, 64);
        }
        self.controls_metrics = controls_metrics;

        self.palette = Palette::for_theme(config.appearance.theme);
        self.palette_is_dark = config.appearance.is_dark(None);

        // The clock, and a reading taken straight away: waiting for
        // the next poll would leave the bar showing the old format
        // for up to ten seconds after the setting changed.
        self.panels.status.clock = config.clock;
        self.panels.status.refresh_now();

        // The bar's height changes every measurement the panels are built
        // from, so the metrics and the menu shape are rebuilt. The strips
        // themselves are left alone: `sync_strips` rebuilds them against
        // the outputs on the next refresh, and throwing them away here
        // would drop the frosted backdrops with them.
        let bar = crate::shell::panel::layout::Metrics::new(
            config.appearance.bar_height,
            config.themes.font_size,
        );
        self.panels.shape = crate::shell::panel::popover::Shape::new(&bar);
        self.panels.metrics = bar;
        // Whatever is open was laid out against the old metrics.
        self.close_popover();
        for strip in &mut self.panels.strips {
            strip.bar_surface.invalidate();
            strip.dock_surface.invalidate();
        }

        self.config = config;

        // These read `self.config`, so they come after it is replaced.
        self.refresh_cursor();
        // Before `refresh_wallpaper`, which paints whatever this loads.
        // Decoding is tens of milliseconds, and it happens only when the
        // configured path or the file behind it has actually changed.
        self.reload_wallpaper_photo();
        self.refresh_wallpaper();
        self.refresh_shadow();
        self.refresh_controls();
        self.outputs_changed();

        tracing::info!("configuration reloaded");
        Ok(())
    }

    pub fn active_output(&self) -> Option<Output> {
        self.space
            .output_under(self.pointer_location)
            .next()
            .or_else(|| self.space.outputs().next())
            .cloned()
    }

    /// Every screen's rectangle in global logical space.
    ///
    /// The desktop is not a rectangle once there are two of them, so anything
    /// that has to keep something on a screen works against this list rather
    /// than against its bounding box (`shell::outputs`).
    pub fn screen_rects(&self) -> Vec<Rectangle<i32, Logical>> {
        self.space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .collect()
    }

    /// The screen a window is on: the one holding the centre of it, or the
    /// nearest one when it is between screens or off the edge of all of them.
    ///
    /// Used in place of [`Self::active_output`] wherever the question is
    /// about a particular window. The pointer's screen is the right answer
    /// for "where should a new window go"; it is the wrong answer for "how
    /// far may *this* window be dragged", which is why a window on the second
    /// monitor used to be clamped into the first one's work area whenever
    /// anything reflowed the layout.
    pub fn output_for_window(&self, window: &Window) -> Option<Output> {
        let location = self.space.element_location(window)?;
        let size = window.geometry().size;
        let centre = Point::from((
            location.x as f64 + size.w as f64 / 2.0,
            location.y as f64 + size.h as f64 / 2.0,
        ));
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        let rects: Vec<_> = outputs
            .iter()
            .filter_map(|output| self.space.output_geometry(output))
            .collect();
        crate::shell::outputs::screen_at_or_nearest(&rects, centre)
            .and_then(|index| outputs.get(index).cloned())
    }

    /// The set of screens, or their arrangement, changed.
    ///
    /// Re-arranges every screen's layer surfaces, re-fits zoomed windows to
    /// their new work area, and brings back anything that was left on a
    /// screen that is no longer there. A window on an unplugged monitor is
    /// not closed and not forgotten: it is moved somewhere the user can see
    /// it, which is the only behaviour that does not lose work.
    pub fn outputs_changed(&mut self) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in &outputs {
            self.reflow_output(output);
        }

        let screens = self.screen_rects();
        if !screens.is_empty() {
            let stranded: Vec<_> = self
                .space
                .elements()
                .filter(|window| {
                    self.space
                        .element_location(window)
                        .map(|location| {
                            let size = window.geometry().size;
                            let centre = Point::from((
                                location.x as f64 + size.w as f64 / 2.0,
                                location.y as f64 + size.h as f64 / 2.0,
                            ));
                            crate::shell::outputs::screen_at(&screens, centre).is_none()
                        })
                        .unwrap_or(false)
                })
                .cloned()
                .collect();

            for window in stranded {
                let Some(output) = self.output_for_window(&window) else {
                    continue;
                };
                let zone = self.window_zone(&output);
                let size = window.geometry().size;
                let location = crate::shell::placement::centre(zone, size);
                tracing::info!(
                    "a window was left on a screen that is gone; bringing it to {}",
                    output.name()
                );
                self.space.map_element(window, location, false);
            }
        }

        // The pointer may be standing where a screen used to be.
        let confined = crate::shell::outputs::confine(&screens, self.pointer_location);
        if confined != self.pointer_location {
            self.pointer_location = confined;
        }

        // The panels are sized and placed from the screens, so they have to
        // be painted again even if nothing about their content changed.
        self.panels.invalidate();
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

        // BitUI's own menu bar and Dock, which are not layer surfaces and so
        // are not in that map: they are parts of the compositor, and they
        // reserve their strips here for the same reason a panel's exclusive
        // zone is honoured — a window must not be placed under either.
        let (top, bottom) = self.panel_insets(output);
        let taken = (top + bottom).min(zone.size.h.saturating_sub(1).max(0));
        let top = top.min(taken);
        zone.loc.y += top;
        zone.size.h -= taken;
        zone
    }

    /// The window under a point, with the point translated into that window's
    /// own coordinate space. Used for pointer focus and, in M2, for
    /// hit-testing the three window controls.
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

        // Windows are searched front to back by hand rather than
        // through `Space::element_under`, which first asks whether
        // the point is in the *toplevel's* input region. A popup is
        // its own surface and usually hangs outside its toplevel, so
        // that question is answered "no" for every menu that drops
        // below its window — and the menu then received no pointer
        // input at all. Asking each window's whole tree instead,
        // popups included, is what makes an application's own menus
        // work.
        let window_hit = || {
            self.space.elements().rev().find_map(|window| {
                let loc = self.space.element_location(window)?;
                window
                    .surface_under(point - loc.to_f64(), WindowSurfaceType::ALL)
                    .map(|(surface, offset)| {
                        (FocusTarget::window(surface), (loc + offset).to_f64())
                    })
            })
        };

        layer_hit(&upper)
            .or_else(window_hit)
            .or_else(|| layer_hit(&lower))
    }

    /// Give keyboard focus to a window and raise it.
    pub fn focus_window(&mut self, window: &Window, serial: Serial) {
        let already = self.focused_window().as_ref() == Some(window);
        self.space.raise_element(window, true);
        if let Some(keyboard) = self.seat.get_keyboard() {
            let target = window
                .wl_surface()
                .map(|s| FocusTarget::window(s.into_owned()));
            keyboard.set_focus(self, target, serial);
        }
        // The menu bar swaps on this, so it is sent only on a real change:
        // re-announcing the same window would make the bar rebuild itself
        // every time a window is raised.
        if !already {
            self.announce_focus();
        }
    }

    /// Drop keyboard focus entirely.
    pub fn clear_focus(&mut self, serial: Serial) {
        let had_focus = self.focused_window().is_some();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, None, serial);
        }
        if had_focus {
            self.announce_focus();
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

        // A popup has to be told its size before the client will put
        // anything in it. Without this it is tracked, positioned and
        // even rendered — of nothing, because the client never
        // attached a buffer and never will. Every menu an
        // application drew itself was silently empty.
        if let Some(popup) = self.popups.find_popup(surface) {
            match popup {
                smithay::desktop::PopupKind::Xdg(ref xdg) => {
                    if !xdg.is_initial_configure_sent() {
                        // Cannot fail: the initial configure is the
                        // first one, so there is no protocol error to
                        // report here.
                        let _ = xdg.send_configure();
                    }
                }
                smithay::desktop::PopupKind::InputMethod(_) => {}
            }
        }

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

    /// A client asked for a particular pointer.
    ///
    /// Stored rather than acted on: the shape is resolved once a frame in
    /// `refresh_cursor`, because what BitUI itself wants — a resize arrow
    /// over a window edge — can outrank what the client under the pointer
    /// asked for.
    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor_status = image;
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
