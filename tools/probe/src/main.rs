//! `bitui-probe` — a development Wayland client that exercises BitUI's
//! protocols and reports, in machine-readable lines, what it actually
//! observed.
//!
//! It exists because "the compositor started and nothing crashed" is not
//! evidence that a protocol works. The probe connects as a real client, asks
//! for real surfaces, and prints what the compositor told it:
//!
//! ```text
//! GLOBAL wl_compositor v6
//! HAVE zwlr_layer_shell_v1
//! LAYER-CONFIGURE 1920x28
//! TOPLEVEL-CONFIGURE 800x600
//! OK
//! ```
//!
//! Modes:
//! * `globals` — list every global, then report which protocols BitUI's own
//!   shell will need
//! * `toplevel` — map an `xdg_toplevel`, draw into it, report configures
//! * `layer` — map a layer surface with an anchor and an exclusive zone, which
//!   is how the menu bar and Dock are built
//! * `toplevels` — enumerate the compositor's window list over
//!   `ext-foreign-toplevel-list-v1`, as the Dock will
//!
//! Exit status is 0 only if the mode's expectations were met, so it works as a
//! test as well as a tool.

use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, FrameCallbackData};
use smithay_client_toolkit::foreign_toplevel_list::{
    ForeignToplevelList, ForeignToplevelListHandler,
};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output, wl_shm, wl_surface};
use wayland_client::{Connection, Proxy, QueueHandle};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1;

/// Protocols BitUI's shell, Dock and menu bar depend on. Listed here so the
/// probe reports a missing one by name instead of failing obscurely later.
const REQUIRED_FOR_SHELL: &[&str] = &[
    "wl_compositor",
    "wl_shm",
    "wl_seat",
    "wl_output",
    "xdg_wm_base",
    "zwlr_layer_shell_v1",
];

/// Protocols that are expected but not fatal yet; reported as MISSING-OPTIONAL
/// so a milestone gap is visible without failing the probe.
const OPTIONAL: &[&str] = &[
    "zxdg_decoration_manager_v1",
    "wl_data_device_manager",
    "zwp_primary_selection_device_manager_v1",
    "zwlr_foreign_toplevel_manager_v1",
];

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "globals".to_owned());

    // Remaining args: key=value
    let mut anchor = "top".to_owned();
    let mut exclusive: i32 = 0;
    let mut width: u32 = 800;
    let mut height: u32 = 600;
    let mut timeout_ms: u64 = 4000;
    let mut maximize = false;
    let mut hold_ms: u64 = 0;
    for arg in args {
        let Some((key, value)) = arg.split_once('=') else {
            continue;
        };
        match key {
            "anchor" => anchor = value.to_owned(),
            "exclusive" => exclusive = value.parse().unwrap_or(0),
            "width" => width = value.parse().unwrap_or(800),
            "height" => height = value.parse().unwrap_or(600),
            "timeout" => timeout_ms = value.parse().unwrap_or(4000),
            "maximize" => maximize = value != "0",
            // Stay alive this long after the first frame, so another probe
            // can run against a compositor that still holds this surface.
            "hold" => hold_ms = value.parse().unwrap_or(0),
            _ => {}
        }
    }

    let conn = Connection::connect_to_env()
        .context("cannot connect to a Wayland compositor (is WAYLAND_DISPLAY set?)")?;
    let (globals, mut queue) = registry_queue_init(&conn).context("registry init failed")?;
    let qh = queue.handle();

    // Report everything the compositor advertises.
    let mut names: Vec<(String, u32)> = globals
        .contents()
        .clone_list()
        .into_iter()
        .map(|g| (g.interface, g.version))
        .collect();
    names.sort();
    for (interface, version) in &names {
        println!("GLOBAL {interface} v{version}");
    }

    let has = |interface: &str| names.iter().any(|(n, _)| n == interface);

    let mut missing_required = Vec::new();
    for interface in REQUIRED_FOR_SHELL {
        if has(interface) {
            println!("HAVE {interface}");
        } else {
            println!("MISSING {interface}");
            missing_required.push(*interface);
        }
    }
    for interface in OPTIONAL {
        if has(interface) {
            println!("HAVE {interface}");
        } else {
            println!("MISSING-OPTIONAL {interface}");
        }
    }

    if mode == "toplevels" {
        // The window list needs its own event queue, because an event queue
        // is typed to one client state and the watcher is a different one.
        drop(queue);
        return run_toplevels(&conn, timeout_ms);
    }

    if mode == "globals" {
        if missing_required.is_empty() {
            println!("OK");
            return Ok(());
        }
        return Err(anyhow!(
            "missing required protocols: {}",
            missing_required.join(", ")
        ));
    }

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| anyhow!("wl_compositor unavailable: {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| anyhow!("wl_shm unavailable: {e}"))?;
    let pool = SlotPool::new(1920 * 1080 * 4, &shm).context("cannot create an shm pool")?;

    let mut probe = Probe {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        width,
        height,
        configures: 0,
        presented: 0,
        closed: false,
        drawn: false,
        kind: String::new(),
        layer: None,
        window: None,
    };

    match mode.as_str() {
        "layer" => {
            let shell = LayerShell::bind(&globals, &qh)
                .map_err(|e| anyhow!("zwlr_layer_shell_v1 unavailable: {e}"))?;
            let surface = compositor.create_surface(&qh);
            let layer =
                shell.create_layer_surface(&qh, surface, Layer::Top, Some("bitui-probe"), None);
            layer.set_anchor(match anchor.as_str() {
                "bottom" => Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                "left" => Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
                "right" => Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
                _ => Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            });
            // Width 0 means "span the anchored edge", exactly as the menu bar
            // and the Dock ask for.
            layer.set_size(0, height);
            layer.set_exclusive_zone(exclusive);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.commit();
            probe.kind = "LAYER".to_owned();
            probe.layer = Some(layer);
        }
        "toplevel" => {
            let shell =
                XdgShell::bind(&globals, &qh).map_err(|e| anyhow!("xdg_wm_base unavailable: {e}"))?;
            let surface = compositor.create_surface(&qh);
            // Ask for server-side decorations, so the probe also reports
            // whether BitUI is drawing the three window controls.
            let window =
                shell.create_window(surface, WindowDecorations::RequestServer, &qh);
            window.set_title("BitUI probe");
            window.set_app_id("org.bitui.Probe");
            window.set_min_size(Some((200, 150)));
            if maximize {
                // Zoom: the compositor should fit this to the window zone,
                // which excludes any exclusive layer-shell zone.
                window.set_maximized();
            }
            window.commit();
            probe.kind = "TOPLEVEL".to_owned();
            probe.window = Some(window);
        }
        other => {
            return Err(anyhow!(
                "unknown mode {other:?}; use globals, toplevel, layer or toplevels"
            ))
        }
    }

    // Two different clocks, and conflating them made `hold` a lie. The
    // timeout is how long to wait for the compositor to configure the
    // surface at all; the hold is how long to stay mapped once it has.
    // While there was only one, `hold=25000` with the default four-second
    // timeout exited after four seconds — and a test capturing a frame at
    // about that moment got the window roughly half the time.
    let mut deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut settled_at: Option<Instant> = None;
    while Instant::now() < deadline && !probe.closed {
        queue
            .blocking_dispatch(&mut probe)
            .context("dispatch failed")?;

        if probe.configures > 0 && probe.drawn && settled_at.is_none() {
            let now = Instant::now();
            settled_at = Some(now);
            // From here the hold decides how long to stay, not the
            // timeout that was only ever about getting this far.
            deadline = now + Duration::from_millis(hold_ms.max(250)) + Duration::from_secs(1);
        }
        // Once the surface is up, linger only as long as asked, so the probe
        // can be used both as a quick check and as a surface that stays
        // mapped while another probe runs.
        if let Some(settled) = settled_at {
            if settled.elapsed() > Duration::from_millis(hold_ms.max(250)) {
                break;
            }
        }
    }

    if probe.configures == 0 {
        return Err(anyhow!(
            "{} was never configured within {timeout_ms}ms — the compositor \
             accepted the surface but never told the client its size",
            probe.kind
        ));
    }

    println!("CONFIGURES {}", probe.configures);
    println!("PRESENTED-FRAMES {}", probe.presented);
    println!("OK");
    Ok(())
}

struct Probe {
    registry_state: RegistryState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    width: u32,
    height: u32,
    configures: u32,
    presented: u32,
    closed: bool,
    drawn: bool,
    kind: String,
    layer: Option<LayerSurface>,
    window: Option<Window>,
}

impl Probe {
    /// Fill the surface with a flat colour so there is something real to
    /// composite — a mapped surface with no buffer proves much less.
    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let (width, height) = (self.width.max(1), self.height.max(1));
        let stride = width as i32 * 4;

        let Ok((buffer, canvas)) = self.pool.create_buffer(
            width as i32,
            height as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) else {
            eprintln!("DRAW-FAILED could not allocate a buffer");
            return;
        };

        // Opaque mid-grey, so it is obvious on screen.
        for pixel in canvas.as_chunks_mut::<4>().0 {
            *pixel = [0x60, 0x60, 0x60, 0xFF];
        }

        let surface: &wl_surface::WlSurface = if let Some(layer) = &self.layer {
            layer.wl_surface()
        } else if let Some(window) = &self.window {
            window.wl_surface()
        } else {
            return;
        };

        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.frame(qh, FrameCallbackData(surface.clone()));
        if buffer.attach_to(surface).is_err() {
            eprintln!("DRAW-FAILED could not attach the buffer");
            return;
        }
        surface.commit();
        self.drawn = true;
        println!("{}-DRAWN {}x{}", self.kind, width, height);
    }
}

impl CompositorHandler for Probe {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        println!("SCALE {factor}");
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        // A frame callback means the compositor actually presented our buffer.
        self.presented += 1;
        if self.presented == 1 {
            println!("{}-PRESENTED", self.kind);
        }

        // Ask for another one. This keeps events arriving, so the dispatch
        // loop below returns regularly and can honour its deadline — and it
        // doubles as proof that presentation keeps happening rather than
        // stopping after the first frame.
        surface.frame(qh, FrameCallbackData(surface.clone()));
        surface.commit();
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        println!("ENTER-OUTPUT {}", output.id());
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for Probe {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        println!("LAYER-CLOSED");
        self.closed = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let (w, h) = configure.new_size;
        println!("LAYER-CONFIGURE {w}x{h}");
        if w > 0 {
            self.width = w;
        }
        if h > 0 {
            self.height = h;
        }
        self.configures += 1;
        self.draw(qh);
    }
}

impl WindowHandler for Probe {
    fn request_close(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _window: &Window) {
        println!("TOPLEVEL-CLOSE-REQUESTED");
        self.closed = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        _window: &Window,
        configure: WindowConfigure,
        _serial: u32,
    ) {
        let w = configure.new_size.0.map(|v| v.get()).unwrap_or(self.width);
        let h = configure.new_size.1.map(|v| v.get()).unwrap_or(self.height);
        println!("TOPLEVEL-CONFIGURE {w}x{h}");
        println!("TOPLEVEL-DECORATION {:?}", configure.decoration_mode);
        println!("TOPLEVEL-STATE {:?}", configure.state);
        self.width = w;
        self.height = h;
        self.configures += 1;
        self.draw(qh);
    }
}

impl OutputHandler for Probe {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(info) = self.output_state.info(&output) {
            let mode = info
                .modes
                .iter()
                .find(|m| m.current)
                .map(|m| format!("{}x{}", m.dimensions.0, m.dimensions.1))
                .unwrap_or_else(|| "unknown".to_owned());
            println!(
                "OUTPUT {} {} scale={}",
                info.name.unwrap_or_default(),
                mode,
                info.scale_factor
            );
        }
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl ShmHandler for Probe {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Probe {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_registry!(Probe);
// SCTK 0.21 routes every protocol through one blanket `Dispatch`, keyed on the
// per-object user data type, so a single delegate covers compositor, shm,
// output, xdg-shell and layer-shell.
delegate_dispatch2!(Probe);


/// `toplevels` mode: reads the compositor's window list the way the Dock will.
/// `toplevels` mode: enumerate the compositor's window list.
fn run_toplevels(conn: &Connection, timeout_ms: u64) -> Result<()> {
    let (globals, mut queue) =
        registry_queue_init(conn).context("registry init failed for the toplevel watcher")?;
    let qh = queue.handle();

    let advertised = globals
        .contents()
        .clone_list()
        .into_iter()
        .any(|g| g.interface == "ext_foreign_toplevel_list_v1");
    if !advertised {
        return Err(anyhow!("ext_foreign_toplevel_list_v1 is not advertised"));
    }

    let mut watcher = ToplevelWatcher {
        registry_state: RegistryState::new(&globals),
        foreign_toplevel_list: ForeignToplevelList::new(&globals, &qh),
        seen: 0,
        done: false,
    };

    // A roundtrip sends a sync and returns once the server has replied, so it
    // cannot block forever the way `blocking_dispatch` does when no further
    // events are coming. Two are needed: the first binds the manager and gets
    // the toplevel handles, the second delivers each handle's title and
    // app-id.
    let _ = timeout_ms;
    for _ in 0..2 {
        queue
            .roundtrip(&mut watcher)
            .context("roundtrip failed while reading the toplevel list")?;
    }

    println!("TOPLEVELS {}", watcher.seen);
    println!("OK");
    Ok(())
}

struct ToplevelWatcher {
    registry_state: RegistryState,
    foreign_toplevel_list: ForeignToplevelList,
    seen: u32,
    done: bool,
}

impl ForeignToplevelListHandler for ToplevelWatcher {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelList {
        &mut self.foreign_toplevel_list
    }

    fn new_toplevel(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        handle: ExtForeignToplevelHandleV1,
    ) {
        if let Some(info) = self.foreign_toplevel_list.info(&handle) {
            println!(
                "TOPLEVEL-LISTED id={} app_id={:?} title={:?}",
                info.identifier, info.app_id, info.title
            );
            self.seen += 1;
        }
    }

    fn update_toplevel(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        handle: ExtForeignToplevelHandleV1,
    ) {
        if let Some(info) = self.foreign_toplevel_list.info(&handle) {
            println!(
                "TOPLEVEL-UPDATED id={} app_id={:?} title={:?}",
                info.identifier, info.app_id, info.title
            );
        }
    }

    fn toplevel_closed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _handle: ExtForeignToplevelHandleV1,
    ) {
        println!("TOPLEVEL-GONE");
    }

    fn finished(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>) {
        self.done = true;
    }
}

impl ProvidesRegistryState for ToplevelWatcher {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![];
}

delegate_registry!(ToplevelWatcher);
delegate_dispatch2!(ToplevelWatcher);
