//! DRM/KMS backend — BitUI on the hardware itself.
//!
//! A TTY, a GPU, and nothing in between: BitUI takes the display over with
//! kernel modesetting, allocates its buffers through GBM, renders with GLES
//! into them, and scans them out directly. This is the path a real session
//! runs on; [`super::nested`] is the development loop.
//!
//! # The three things a KMS backend has to get right
//!
//! 1. **One frame in flight.** A frame is queued, the hardware shows it at
//!    the next vertical blank, and only then is its buffer free to draw into
//!    again. Smithay tracks that for us, but only if it is *told* the flip
//!    happened: [`DrmCompositor::frame_submitted`] must be called from the
//!    vblank handler. Without it the swapchain runs out of buffers after two
//!    or three frames and the screen stops updating — which looks exactly
//!    like a compositor that crashed, except nothing crashed.
//! 2. **Formats the renderer and the display agree on.** The swapchain is
//!    negotiated from the formats the EGL context can render into; hard-coding
//!    one modifier works on one driver and produces a black screen on the
//!    next.
//! 3. **Input.** There is no host compositor here to deliver events, so the
//!    backend opens the input devices itself through libinput.
//!
//! # Privilege, and what is not here yet
//!
//! Modesetting needs DRM master, which means either root or a seat manager
//! (logind or seatd) handing over the device. BitUI does the first today: it
//! opens the card and takes the master lock itself, which is why
//! `scripts/run-tty.sh` uses `sudo`. The consequence is that VT switching is
//! not handled — there is no session to tell us the device was taken away —
//! so switching away from BitUI's VT and back is not supported yet. The seat
//! manager, and with it unprivileged start-up and VT switching, belongs with
//! the login manager (ROADMAP M8).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use smithay::backend::allocator::dmabuf::AsDmabuf;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBuffer, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::compositor::{
    DrmCompositor, FrameFlags, PrimaryPlaneElement, RenderFrameResult,
};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::Framebuffer;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent};
use smithay::backend::egl::context::EGLContext;
use smithay::backend::egl::display::EGLDisplay;
use smithay::backend::libinput::LibinputInputBackend;
use smithay::backend::udev::{UdevBackend, UdevEvent};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::Bind;
use smithay::desktop::layer_map_for_output;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::drm::control::{connector, crtc, Device as ControlDevice, ModeTypeFlags};
use smithay::reexports::drm::Device as DrmControlDevice;
use smithay::reexports::input::{Libinput, LibinputInterface};
use smithay::backend::allocator::Format as DrmFormat;
use smithay::output::Scale;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Buffer as BufferCoords, DeviceFd, Size, Transform};

use crate::backend::edge::FrameOrigin;
use crate::config::OutputConfig;
use crate::backend::render::output_elements;
use crate::backend::rounded;
use crate::state::BitUiState;

/// Background colour behind all windows: a neutral desktop grey, as in the
/// nested backend. The real BitUI wallpaper engine arrives in M6.
fn clear_colour(state: &crate::state::BitUiState) -> [f32; 4] {
    state
        .config
        .appearance
        .background(state.desktop_is_dark())
}

/// The compositor type, spelled once: four type parameters that have to match
/// between construction, rendering and the vblank handler.
type Screen = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    (),
    DrmDeviceFd,
>;

/// One screen BitUI is driving, and everything needed to put a frame on it.
struct Driven {
    name: String,
    output: Output,
    /// The `wl_output` global, so it can be taken away again when the screen
    /// is unplugged. A client left holding a global for a screen that is gone
    /// will ask about a mode nothing can answer.
    global: GlobalId,
    compositor: Screen,
    connector: connector::Handle,
    crtc: crtc::Handle,
    /// True between queueing a frame and the page flip that puts it on the
    /// glass. While it is set, nothing new may be rendered: the buffer being
    /// scanned out is still in use.
    ///
    /// Per screen, not per GPU: two displays flip independently, and making
    /// one wait for the other's vblank is what pins a 144 Hz monitor to the
    /// refresh rate of the 60 Hz one beside it.
    awaiting_flip: bool,
    /// How many windows were on this screen the last time it was drawn.
    ///
    /// Damage tracking only repaints what changed, which is the whole
    /// point of it, and it is right about every frame but the ones where
    /// what is *behind* a window changes — a window appearing or going
    /// away. There the tracker is reasoning about buffers it has history
    /// for, and the history belongs to a screen that had different things
    /// on it.
    ///
    /// Starts at `usize::MAX` so the first frame on a new screen is always
    /// a full one: before BitUI draws anything the framebuffer holds
    /// whatever the kernel console left there, and the tracker has no
    /// reason to know that.
    windows_shown: usize,
    /// Frames still to be drawn in full, whatever the damage says.
    ///
    /// A screen does not start empty. Whatever the kernel console last
    /// printed is in the framebuffer, and on the first frame the damage
    /// tracker has no history to tell it so. One full frame ought to be
    /// enough, and is not always: the swapchain holds several buffers and
    /// a frame only fills the one it is given, so content can sit in a
    /// buffer that has not come round yet. Filling every buffer once
    /// costs a handful of frames at start-up and nothing afterwards.
    full_repaints_left: u8,
}

/// What the frame timer, the vblank handler and the hotplug handler all need.
///
/// Shared through an `Rc<RefCell<_>>` rather than being put on `BitUiState`:
/// it is backend-local, the event loop is single-threaded, and the state
/// struct has no business knowing what a swapchain is.
struct Gpu {
    device: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    /// One renderer for every screen on this card. They share a GL context
    /// because they share a GPU; a renderer per screen would mean a context
    /// per screen and no way to share a texture between them.
    renderer: GlesRenderer,
    render_formats: Vec<DrmFormat>,
    cursor_size: Size<u32, BufferCoords>,
    driven: Vec<Driven>,
}

pub fn run(event_loop: &mut EventLoop<'static, BitUiState>, state: &mut BitUiState) -> Result<()> {
    let (device_fd, path) = open_card()?;

    // `true`: start with every connector disabled, so a connector BitUI is
    // not driving cannot be left showing whatever the last session left in
    // its scanout buffer.
    let (device, vblanks) =
        DrmDevice::new(device_fd.clone(), true).context("this is not a usable DRM device")?;

    let gbm = GbmDevice::new(device_fd.clone())
        .context("the GPU driver would not give us a GBM device")?;

    // SAFETY: the GBM device outlives the EGL display — both live until this
    // function returns, and the event loop below only ends with the session.
    let egl_display =
        unsafe { EGLDisplay::new(gbm.clone()) }.context("no EGL display for this GPU")?;
    let egl_context = EGLContext::new(&egl_display).context("no EGL context for this GPU")?;
    // SAFETY: the context is current on this thread and stays on it; the
    // event loop is single-threaded.
    let mut renderer =
        unsafe { GlesRenderer::new(egl_context) }.context("no GLES renderer for this GPU")?;

    // Needs a live GL context, which only exists now.
    state.corner_shader = rounded::compile(&mut renderer);

    // What the renderer can actually draw into. Asking the hardware rather
    // than naming a format is the difference between working on one driver
    // and working on all of them.
    let render_formats = renderer
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .copied()
        .collect::<Vec<_>>();

    let cursor_size = device.cursor_size();
    let chosen = discover(&device, &state.config.outputs)?;

    let mut gpu = Gpu {
        device,
        gbm,
        renderer,
        render_formats,
        cursor_size,
        driven: Vec::new(),
    };

    for choice in &chosen {
        match bring_up(&mut gpu, state, choice) {
            Ok(screen) => gpu.driven.push(screen),
            // One screen refusing a modeset must not take the session with
            // it: the others are still usable, and a desktop on one screen
            // beats a black TTY and a backtrace.
            Err(err) => tracing::error!(connector = %choice.name, "cannot drive this screen: {err}"),
        }
    }
    if gpu.driven.is_empty() {
        return Err(anyhow!(
            "no screen on {} could be brought up; see the errors above",
            path.display()
        ));
    }
    rearrange(&mut gpu, state);

    tracing::info!(
        card = %path.display(),
        screens = gpu.driven.len(),
        "driving {}",
        list(&gpu.driven.iter().map(|s| s.name.clone()).collect::<Vec<_>>())
    );

    // The pointer starts in the middle of the first screen rather than at a
    // corner: on real hardware there is no host pointer position to inherit,
    // and a pointer in the top-left corner sits on a window control.
    if let Some(first) = gpu.driven.first() {
        if let Some(geometry) = state.space.output_geometry(&first.output) {
            state.pointer_location = (
                geometry.loc.x as f64 + geometry.size.w as f64 / 2.0,
                geometry.loc.y as f64 + geometry.size.h as f64 / 2.0,
            )
                .into();
        }
    }

    // The timer is paced by the fastest screen, so a 144 Hz monitor is not
    // held to 60 by the panel beside it. A screen still waiting on its own
    // flip is skipped, which is what keeps the slower one at its own rate.
    let frame_interval = chosen
        .iter()
        .map(|choice| refresh_interval(choice.mode.refresh))
        .min()
        .unwrap_or_else(|| refresh_interval(60_000));

    tracing::info!(
        interval_ms = frame_interval.as_millis() as u64,
        fps = format!("{:.1}", 1.0 / frame_interval.as_secs_f64()),
        "pacing frames"
    );

    let gpu = Rc::new(RefCell::new(gpu));

    // Input, before the first frame: a compositor that draws before it can be
    // typed at is a compositor you cannot get out of.
    start_input(event_loop, state)?;
    start_hotplug(event_loop, gpu.clone(), &path)?;

    // The page flip happened: the buffer just shown is free again, and the
    // next frame can be drawn straight away, which is what paces BitUI to the
    // display's own refresh rate.
    let on_vblank = gpu.clone();
    event_loop
        .handle()
        .insert_source(vblanks, move |event, _metadata, state| match event {
            DrmEvent::VBlank(crtc) => {
                let mut gpu = on_vblank.borrow_mut();
                let Gpu {
                    renderer, driven, ..
                } = &mut *gpu;
                let Some(screen) = driven.iter_mut().find(|screen| screen.crtc == crtc) else {
                    // A flip for a screen that has since been unplugged.
                    return;
                };
                screen.awaiting_flip = false;
                if let Err(err) = screen.compositor.frame_submitted() {
                    tracing::error!(screen = %screen.name, "the page flip could not be acknowledged: {err}");
                }
                repaint_surfaces(state);
                render_screen(state, renderer, screen);
                finish_frame(state);
            }
            DrmEvent::Error(err) => tracing::error!("DRM error: {err}"),
        })
        .map_err(|e| anyhow!("failed to listen for page flips: {e}"))?;

    // The idle path. Nothing wakes the loop when a frame produced no damage
    // and so was never queued, so a timer keeps coming back to look. A frame
    // with nothing to redraw costs one damage comparison, and a frame that is
    // still waiting on its flip costs nothing at all.
    let on_timer = gpu.clone();
    event_loop
        .handle()
        .insert_source(Timer::immediate(), move |_, _, state| {
            let mut gpu = on_timer.borrow_mut();
            let Gpu {
                renderer, driven, ..
            } = &mut *gpu;
            repaint_surfaces(state);
            for screen in driven.iter_mut() {
                if !screen.awaiting_flip {
                    render_screen(state, renderer, screen);
                }
            }
            finish_frame(state);
            TimeoutAction::ToDuration(frame_interval)
        })
        .map_err(|e| anyhow!("failed to insert the frame timer: {e}"))?;

    tracing::info!("BitUI compositor running (DRM/KMS backend)");
    event_loop
        .run(None, state, |state| {
            if let Err(err) = state.display_handle.flush_clients() {
                tracing::error!("failed to flush clients: {err}");
            }
        })
        .context("event loop failed")?;

    // Hand the display back, so whatever started BitUI gets a usable console
    // rather than a dark screen.
    let _ = device_fd.release_master_lock();
    Ok(())
}

/// Bring one connector up: a mode, a scanout surface, and a `wl_output`.
///
/// Does not place the output — [`rearrange`] does that for all of them at
/// once, because where one screen sits depends on how wide the others are.
fn bring_up(gpu: &mut Gpu, state: &mut BitUiState, choice: &Choice) -> Result<Driven> {
    let scale = crate::shell::outputs::scale_for(&choice.name, &state.config.outputs);

    let output = Output::new(
        choice.name.clone(),
        PhysicalProperties {
            size: choice.physical_size.into(),
            subpixel: Subpixel::Unknown,
            make: "BitUI".into(),
            model: choice.name.clone(),
        },
    );
    let global = output.create_global::<BitUiState>(&state.display_handle);
    output.change_current_state(
        Some(choice.mode),
        // The hardware scans out top-down, so unlike the nested backend there
        // is nothing to flip.
        Some(Transform::Normal),
        Some(Scale::Fractional(scale)),
        None,
    );
    output.set_preferred(choice.mode);

    let surface = gpu
        .device
        .create_surface(choice.crtc, choice.drm_mode, &[choice.connector])
        .context("the display would not take a scanout surface")?;

    let compositor = Screen::new(
        &output,
        surface,
        // `None`: let Smithay find this CRTC's planes itself, including the
        // cursor plane.
        None,
        GbmAllocator::new(
            gpu.gbm.clone(),
            GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
        ),
        GbmFramebufferExporter::new(gpu.gbm.clone(), None),
        // Opaque first: the desktop has nothing behind it, and an opaque
        // primary plane is what lets the hardware skip blending.
        [Fourcc::Xrgb8888, Fourcc::Argb8888],
        gpu.render_formats.clone(),
        gpu.cursor_size,
        Some(gpu.gbm.clone()),
    )
    .map_err(|err| anyhow!("failed to set up the scanout compositor: {err}"))?;

    tracing::info!(
        connector = %choice.name,
        mode = %format!(
            "{}x{}@{:.2}Hz",
            choice.mode.size.w,
            choice.mode.size.h,
            choice.mode.refresh as f32 / 1000.0
        ),
        scale,
        "screen up"
    );

    Ok(Driven {
        name: choice.name.clone(),
        output,
        global,
        compositor,
        connector: choice.connector,
        crtc: choice.crtc,
        awaiting_flip: false,
        windows_shown: usize::MAX,
        full_repaints_left: 4,
    })
}

/// Put every screen in its place in the one global logical space.
///
/// Called whenever the set of screens changes, because an arrangement is a
/// property of the set: unplugging the left-hand monitor moves the right-hand
/// one, and a window that was on it has to come back somewhere visible.
fn rearrange(gpu: &mut Gpu, state: &mut BitUiState) {
    let heads: Vec<crate::shell::outputs::Head> = gpu
        .driven
        .iter()
        .map(|screen| crate::shell::outputs::Head {
            name: screen.name.clone(),
            pixels: screen
                .output
                .current_mode()
                .map(|mode| mode.size)
                .unwrap_or_default(),
            scale: screen.output.current_scale().fractional_scale(),
        })
        .collect();

    for placed in crate::shell::outputs::arrange(&heads, &state.config.outputs) {
        let Some(screen) = gpu.driven.iter().find(|s| s.name == placed.name) else {
            continue;
        };
        state.space.map_output(&screen.output, placed.rect.loc);
        tracing::info!(screen = %placed.name, at = ?placed.rect, "placed");
    }

    state.outputs_changed();
    // Now that the screens exist and their sizes are known: the
    // picture is decoded no larger than the largest of them.
    state.reload_wallpaper_photo();
}

/// Watch for a screen being plugged in or pulled out.
///
/// udev reports a connector change as a *device* change on the card, so there
/// is nothing to do but ask the card again what is connected and reconcile.
fn start_hotplug(
    event_loop: &mut EventLoop<'static, BitUiState>,
    gpu: Rc<RefCell<Gpu>>,
    card: &Path,
) -> Result<()> {
    let seat = std::env::var("XDG_SEAT").unwrap_or_else(|_| "seat0".to_owned());
    let udev = match UdevBackend::new(&seat) {
        Ok(udev) => udev,
        Err(err) => {
            // Not fatal: the screens that were there at start-up still work,
            // and saying so beats refusing to start.
            tracing::warn!("no udev monitor ({err}); hotplug will not be noticed");
            return Ok(());
        }
    };

    let Ok(card_id) = rustix::fs::stat(card).map(|stat| stat.st_rdev) else {
        tracing::warn!("cannot identify {}; hotplug will not be noticed", card.display());
        return Ok(());
    };

    event_loop
        .handle()
        .insert_source(udev, move |event, _, state| {
            // Only this card. A change on the other GPU is not ours.
            let changed = match event {
                UdevEvent::Changed { device_id } => device_id == card_id,
                _ => false,
            };
            if !changed {
                return;
            }
            let mut gpu = gpu.borrow_mut();
            reconcile(&mut gpu, state);
        })
        .map_err(|e| anyhow!("failed to listen for hotplug: {e}"))?;
    Ok(())
}

/// Bring the set of screens into line with what is actually plugged in.
fn reconcile(gpu: &mut Gpu, state: &mut BitUiState) {
    let found = match discover(&gpu.device, &state.config.outputs) {
        Ok(found) => found,
        Err(err) => {
            // Every screen unplugged. Keep the session alive and wait for one
            // to come back: pulling the only cable out must not end the
            // desktop and everything running on it.
            tracing::warn!("no usable screen after a hotplug: {err}");
            Vec::new()
        }
    };

    // Gone: unmap, drop the global, drop the scanout surface.
    let present: Vec<connector::Handle> = found.iter().map(|c| c.connector).collect();
    let mut removed = Vec::new();
    gpu.driven.retain(|screen| {
        if present.contains(&screen.connector) {
            return true;
        }
        tracing::info!(screen = %screen.name, "unplugged");
        state.space.unmap_output(&screen.output);
        state.display_handle.remove_global::<BitUiState>(screen.global.clone());
        removed.push(screen.name.clone());
        false
    });

    // New: bring up anything that was not already being driven.
    let mut added = Vec::new();
    for choice in &found {
        if gpu.driven.iter().any(|s| s.connector == choice.connector) {
            continue;
        }
        match bring_up(gpu, state, choice) {
            Ok(screen) => {
                added.push(screen.name.clone());
                gpu.driven.push(screen);
            }
            Err(err) => tracing::error!(connector = %choice.name, "cannot drive this screen: {err}"),
        }
    }

    if removed.is_empty() && added.is_empty() {
        return;
    }
    gpu.driven.sort_by(|a, b| a.name.cmp(&b.name));
    rearrange(gpu, state);
}

/// Repaint the compositor's own surfaces, once for the whole desktop.
///
/// All four return immediately when nothing about their appearance has
/// changed, which is the usual case. Separate from [`render_screen`] because
/// these are properties of the desktop, not of a screen: doing them per
/// screen would repaint the menu bar once per monitor every frame.
fn repaint_surfaces(state: &mut BitUiState) {
    state.refresh_wallpaper();
    state.refresh_shadow();
    state.refresh_controls();
    // Before the panels are laid out, not after: the Dock's rectangle
    // is built from how far out it is, so settling that afterwards lays
    // it out with the previous frame's answer.
    state.refresh_dock_hiding(std::time::Instant::now());
    state.refresh_panels(std::time::Instant::now());
    state.refresh_cursor();
    state.refresh_confirmation();
    // The lock screen, and whatever it is animating.
    let now = std::time::Instant::now();
    state.refresh_lock(now);
    state.refresh_lock_surfaces(now);
    state.refresh_wobbles(now);
}

/// Draw one frame for one screen and, if anything changed, put it on screen.
///
/// Returns without queueing anything when the frame is identical to the one
/// already being scanned out, which is the usual case on an idle desktop: no
/// page flip, no buffer, no power.
fn render_screen(state: &mut BitUiState, renderer: &mut GlesRenderer, screen: &mut Driven) {
    let Driven {
        compositor,
        output,
        awaiting_flip,
        name,
        windows_shown,
        full_repaints_left,
        ..
    } = screen;

    // When a window appears or disappears, throw away the damage history
    // and draw the whole screen once. Without this the login screen came
    // up with a band of the desktop still across the top of it, which no
    // later frame repainted: as far as the tracker was concerned nothing
    // in that band had changed since it last drew it, and it was right —
    // what changed was that a window now covers it.
    let windows_now = state.space.elements().count();
    if *windows_shown != windows_now || *full_repaints_left > 0 {
        compositor.reset_buffer_ages();
        *windows_shown = windows_now;
        *full_repaints_left = full_repaints_left.saturating_sub(1);
    }

    let elements = output_elements(state, renderer, output);
    let clear = clear_colour(state);
    match compositor.render_frame(renderer, &elements, clear, FrameFlags::DEFAULT) {
        Ok(result) => {
            sample_edges(state, renderer, output, &result);
            if !result.is_empty {
                match compositor.queue_frame(()) {
                    Ok(()) => *awaiting_flip = true,
                    Err(err) => tracing::error!(screen = %name, "failed to queue a frame: {err}"),
                }
            }
        }
        Err(err) => tracing::error!(screen = %name, "render failed: {err}"),
    }

    // Tell clients their frame was presented, so they draw the next one. This
    // must include layer surfaces, or the menu bar draws once and freezes.
    //
    // Only the clients actually on this screen: `send_frame`'s callback
    // returns the output a surface is presented on, and a window spanning two
    // monitors is told once per screen it touches, which is what the protocol
    // asks for.
    let now = state.start_time.elapsed();
    state.space.elements().for_each(|window| {
        window.send_frame(output, now, Some(Duration::ZERO), |_, _| Some(output.clone()));
    });
    {
        let mut layers = layer_map_for_output(output);
        layers.cleanup();
        for layer in layers.layers() {
            layer.send_frame(output, now, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }
}

/// The per-frame bookkeeping that belongs to the desktop rather than to one
/// screen.
fn finish_frame(state: &mut BitUiState) {
    state.popups.cleanup();
    state.space.refresh();
    if let Err(err) = state.display_handle.flush_clients() {
        tracing::error!("failed to flush clients: {err}");
    }
}

/// Read each window's own top-edge colour back out of the frame just
/// composited, so the notch above it can be painted in that colour on the
/// next one (`backend::edge`).
///
/// Unlike the nested backend there is no framebuffer lying around to read: the
/// scanout buffer has to be exported and bound again. That is why this is
/// guarded rather than simply called — the whole thing is skipped when the
/// frame went straight to scan-out without being composited at all, which is
/// what happens for a single fullscreen window, and a fullscreen window has
/// no notch to colour anyway.
fn sample_edges<F, E>(
    state: &mut BitUiState,
    renderer: &mut GlesRenderer,
    output: &Output,
    result: &RenderFrameResult<'_, GbmBuffer, F, E>,
) where
    F: Framebuffer,
{
    if !state.edge_sampler.due(std::time::Instant::now()) {
        return;
    }
    let PrimaryPlaneElement::Swapchain(element) = &result.primary_element else {
        return;
    };
    let Ok(mut buffer) = element.buffer().export() else {
        return;
    };
    let Ok(framebuffer) = renderer.bind(&mut buffer) else {
        return;
    };
    // BitUI rendered into this buffer itself, so its first row is the top of
    // the screen — unlike the window surface the nested backend draws into.
    let pending = state.read_window_edges(renderer, &framebuffer, output, FrameOrigin::TopLeft);
    // The glass behind the menu bar and the Dock, on its own slower clock.
    state.read_panel_backdrops(renderer, &framebuffer, output, FrameOrigin::TopLeft);
    drop(framebuffer);
    state.store_window_edges(renderer, pending);
}

/// How long one frame lasts, from a refresh rate in millihertz.
///
/// Worth its own function because getting it wrong is silent: treat the
/// millihertz as hertz and the compositor renders one frame a minute, which
/// looks precisely like a compositor that has hung.
fn refresh_interval(refresh_mhz: i32) -> Duration {
    // Clamped to a rate a display could actually have, because the
    // number comes from the hardware and the hardware sometimes
    // declines to say. A mode with no pixel clock used to come out of
    // `mode_refresh_mhz` as 0, and `max(1)` turned one millihertz into
    // a frame interval of a thousand seconds: a compositor that
    // repaints once every seventeen minutes looks exactly like one
    // whose input has died.
    let mhz = refresh_mhz.clamp(MIN_REFRESH_MHZ, MAX_REFRESH_MHZ) as u64;
    Duration::from_nanos(1_000_000_000_000 / mhz)
}

/// The slowest refresh BitUI will pace itself to: 10 Hz.
///
/// Not a rate any monitor runs at — it is the floor for a *nonsense*
/// rate. Ten frames a second is poor and perfectly usable; a thousand
/// seconds a frame is a hang.
const MIN_REFRESH_MHZ: i32 = 10_000;

/// And the fastest: 1000 Hz. Above this the number is wrong, not fast.
const MAX_REFRESH_MHZ: i32 = 1_000_000;

/// A connected display and how to drive it.
#[derive(Debug, Clone)]
struct Choice {
    name: String,
    connector: connector::Handle,
    crtc: crtc::Handle,
    drm_mode: smithay::reexports::drm::control::Mode,
    mode: Mode,
    physical_size: (i32, i32),
}

/// Every connected display on this card, in connector-name order.
///
/// `BITUI_DRM_CONNECTOR` narrows it to one (`eDP-1`, `HDMI-A-1`), and a
/// screen the config disables is skipped — both are ways to say "not that
/// one" without unplugging anything.
///
/// A CRTC can drive only one connector at a time, so each screen takes one
/// out of the pool. A card with three outputs plugged in and two CRTCs
/// drives two of them and says which it left out, rather than failing to
/// start: a desktop on one screen beats no desktop at all.
fn discover(device: &DrmDevice, config: &[OutputConfig]) -> Result<Vec<Choice>> {
    let fd = device.device_fd();
    let resources = fd
        .resource_handles()
        .context("could not read the display's resources")?;
    let wanted = std::env::var("BITUI_DRM_CONNECTOR").ok();

    let mut connected = Vec::new();
    let mut found = Vec::new();
    let mut taken_crtcs: Vec<crtc::Handle> = Vec::new();
    let mut undriveable = Vec::new();

    for handle in resources.connectors() {
        let Ok(info) = fd.get_connector(*handle, true) else {
            continue;
        };
        if info.state() != connector::State::Connected {
            continue;
        }
        let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
        connected.push(name.clone());

        if wanted.as_deref().is_some_and(|w| w != name) {
            continue;
        }
        if crate::shell::outputs::is_disabled(&name, config) {
            tracing::info!(connector = %name, "disabled in the configuration; leaving it dark");
            continue;
        }

        // The panel's own resolution, at the fastest rate it will do
        // that resolution. See `backend::modes` for why the display's
        // "preferred" flag is trusted about the one and not the other.
        let wanted = crate::shell::outputs::refresh_for(&name, config);
        let candidates: Vec<crate::backend::modes::Candidate> = info
            .modes()
            .iter()
            .map(|mode| crate::backend::modes::Candidate {
                width: mode.size().0 as i32,
                height: mode.size().1 as i32,
                refresh: mode_refresh_mhz(mode),
                preferred: mode.mode_type().contains(ModeTypeFlags::PREFERRED),
            })
            .collect();
        let Some(pick) = crate::backend::modes::choose(&candidates, wanted) else {
            tracing::warn!(connector = %name, "connected, but reports no mode");
            continue;
        };
        if crate::backend::modes::unmet(&candidates, wanted, &pick) {
            tracing::warn!(
                connector = %name,
                asked = wanted.unwrap_or_default(),
                offered = ?crate::backend::modes::rates_at(&candidates, &pick),
                "that refresh rate is not offered; using the fastest there is"
            );
        }
        // Back to the DRM mode the pick came from.
        let Some(drm_mode) = info
            .modes()
            .iter()
            .find(|mode| {
                mode.size().0 as i32 == pick.width
                    && mode.size().1 as i32 == pick.height
                    && mode_refresh_mhz(mode) == pick.refresh
            })
            .copied()
        else {
            tracing::warn!(connector = %name, "the chosen mode vanished between reads");
            continue;
        };
        tracing::info!(
            connector = %name,
            "{}x{} at {:.2} Hz",
            pick.width,
            pick.height,
            pick.refresh as f64 / 1000.0
        );

        // A CRTC that can drive this connector and is not already spoken
        // for. Without the second half, two connectors whose encoders share
        // a CRTC both claim it and the second modeset fails.
        let crtc = info
            .encoders()
            .iter()
            .filter_map(|encoder| fd.get_encoder(*encoder).ok())
            .flat_map(|encoder| resources.filter_crtcs(encoder.possible_crtcs()))
            .find(|crtc| !taken_crtcs.contains(crtc));
        let Some(crtc) = crtc else {
            tracing::warn!(
                connector = %name,
                "connected, but every CRTC that could drive it is already in use"
            );
            undriveable.push(name);
            continue;
        };
        taken_crtcs.push(crtc);

        let (width_mm, height_mm) = info.size().unwrap_or((0, 0));
        found.push(Choice {
            name,
            connector: *handle,
            crtc,
            drm_mode,
            mode: Mode {
                size: (drm_mode.size().0 as i32, drm_mode.size().1 as i32).into(),
                refresh: mode_refresh_mhz(&drm_mode),
            },
            physical_size: (width_mm as i32, height_mm as i32),
        });
    }

    if !undriveable.is_empty() {
        tracing::warn!(
            "this card has no CRTC left for {} — those screens stay dark",
            list(&undriveable)
        );
    }

    // Name order here too, so the arrangement in `shell::outputs` and the
    // order BitUI reports screens in agree.
    found.sort_by(|a, b| a.name.cmp(&b.name));

    if !found.is_empty() {
        return Ok(found);
    }

    match (wanted, connected.is_empty()) {
        (Some(wanted), _) => Err(anyhow!(
            "no connected display called {wanted}; this card has {}",
            list(&connected)
        )),
        (None, true) => Err(anyhow!(
            "no display is connected to this card. If the machine has more \
             than one GPU, name the right card with BITUI_DRM_CARD."
        )),
        (None, false) => Err(anyhow!(
            "no connected display could be driven: {}",
            list(&connected)
        )),
    }
}

/// A mode's refresh rate in millihertz, worked out from its timings.
///
/// `vrefresh` is rounded to whole hertz by the kernel, and the difference
/// between 60 Hz and 59.94 Hz is a frame lost every seventeen seconds.
fn mode_refresh_mhz(mode: &smithay::reexports::drm::control::Mode) -> i32 {
    let (_, _, htotal) = mode.hsync();
    let (_, _, vtotal) = mode.vsync();
    let pixels = htotal as u64 * vtotal as u64;
    // The clock is in kHz, so this is clock * 1e6 / (htotal * vtotal) mHz.
    let from_clock = if pixels == 0 {
        0
    } else {
        (mode.clock() as u64 * 1_000_000 / pixels) as i32
    };
    if (MIN_REFRESH_MHZ..=MAX_REFRESH_MHZ).contains(&from_clock) {
        return from_clock;
    }
    // No usable clock. A dumb framebuffer often has none: it is not
    // driving a real timing generator, so there is nothing to divide.
    // Fall back to what the kernel rounded off, and to 60 Hz when even
    // that is missing, rather than to a number that stops the desktop.
    let from_vrefresh = mode.vrefresh() as i32 * 1000;
    if (MIN_REFRESH_MHZ..=MAX_REFRESH_MHZ).contains(&from_vrefresh) {
        return from_vrefresh;
    }
    tracing::warn!(
        mode = %mode.name().to_string_lossy(),
        clock = mode.clock(),
        vrefresh = mode.vrefresh(),
        "this display reports no usable refresh rate; pacing to 60 Hz"
    );
    60_000
}

/// Open the GPU to drive, and take the display away from whatever had it.
///
/// `BITUI_DRM_CARD` names one (`1`, `card1` or a full path). Otherwise the
/// first card with a connected display wins, which is what picks the laptop
/// panel's GPU on a machine whose other GPU has nothing plugged into it.
fn open_card() -> Result<(DrmDeviceFd, PathBuf)> {
    let candidates: Vec<PathBuf> = match std::env::var("BITUI_DRM_CARD") {
        Ok(value) => vec![card_path(&value)],
        Err(_) => {
            let mut cards: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
                .context("no /dev/dri: this kernel has no DRM devices")?
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("card"))
                })
                .collect();
            cards.sort();
            cards
        }
    };

    if candidates.is_empty() {
        return Err(anyhow!("no DRM device found under /dev/dri"));
    }

    // Which card to use is decided before any master lock is taken: a card
    // BitUI is not going to drive must be left exactly as it was found, or
    // starting BitUI would disturb whatever is driving that one.
    let mut errors = Vec::new();
    let mut usable = None;
    for path in &candidates {
        match open_one(path) {
            Ok(fd) if has_connected_display(&fd) => {
                usable = Some((fd, path.clone()));
                break;
            }
            Ok(_) => tracing::debug!(card = %path.display(), "no display connected; skipping"),
            Err(err) => errors.push(err),
        }
    }

    let Some((fd, path)) = usable else {
        // Being unable to open a card is the interesting failure; having
        // nothing plugged into one is ordinary on a two-GPU laptop.
        return Err(match errors.into_iter().next() {
            Some(err) => err,
            None => anyhow!(
                "no display is connected to any of {}. If this machine has more \
                 than one GPU, name the right card with BITUI_DRM_CARD.",
                list(
                    &candidates
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                )
            ),
        });
    };

    // Only now, with the card chosen, take the display away from whatever
    // had it.
    fd.acquire_master_lock().map_err(|err| {
        anyhow!(
            "cannot take the display from {}: {err}. Something else is already \
             driving it — run BitUI from a TTY, not from inside another desktop.",
            path.display()
        )
    })?;
    Ok((fd, path))
}

/// Open one card, without claiming anything.
fn open_one(path: &Path) -> Result<DrmDeviceFd> {
    use rustix::fs::{Mode as FileMode, OFlags};

    let fd = rustix::fs::open(
        path,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        FileMode::empty(),
    )
    .map_err(|err| {
        if err == rustix::io::Errno::ACCESS {
            anyhow!(
                "not allowed to open {} — the DRM/KMS backend needs root, or a \
                 seat manager (see scripts/run-tty.sh)",
                path.display()
            )
        } else {
            anyhow!("cannot open {}: {err}", path.display())
        }
    })?;

    Ok(DrmDeviceFd::new(DeviceFd::from(fd)))
}

/// Is anything plugged into this card?
fn has_connected_display(fd: &DrmDeviceFd) -> bool {
    let Ok(resources) = fd.resource_handles() else {
        return false;
    };
    resources.connectors().iter().any(|handle| {
        fd.get_connector(*handle, false)
            .is_ok_and(|info| info.state() == connector::State::Connected)
    })
}

/// `1`, `card1` or `/dev/dri/card1` — all three mean the same card.
fn card_path(value: &str) -> PathBuf {
    if value.starts_with('/') {
        PathBuf::from(value)
    } else if value.starts_with("card") {
        PathBuf::from("/dev/dri").join(value)
    } else {
        PathBuf::from(format!("/dev/dri/card{value}"))
    }
}

/// Names in an error message, as a human would write them.
fn list(names: &[String]) -> String {
    match names {
        [] => "none".to_owned(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Keyboards, mice and touchpads, straight from the kernel.
///
/// libinput enumerates them through udev and opens them itself, which is why
/// it is handed an interface rather than a list of devices.
fn start_input(event_loop: &mut EventLoop<'static, BitUiState>, state: &BitUiState) -> Result<()> {
    let seat = std::env::var("XDG_SEAT").unwrap_or_else(|_| "seat0".to_owned());
    let mut libinput = Libinput::new_with_udev(DeviceOpener);
    libinput
        .udev_assign_seat(&seat)
        .map_err(|_| anyhow!("no input devices on {seat}"))?;

    let backend = LibinputInputBackend::new(libinput);
    event_loop
        .handle()
        .insert_source(backend, |event, _, state| {
            // Set a device up the moment it appears, and again if it is
            // unplugged and plugged back in. Doing it here rather than in
            // `process_input_event` is what keeps the generic input path
            // free of libinput: this is the one place the concrete device
            // type is known.
            if let smithay::backend::input::InputEvent::DeviceAdded { device } = &event {
                let mut device = device.clone();
                crate::input::devices::apply(&mut device, &state.config.input);
                state.input_devices.push(device);
            }
            if let smithay::backend::input::InputEvent::DeviceRemoved { device } = &event {
                state.input_devices.retain(|held| held != device);
            }
            state.process_input_event(event);
        })
        .map_err(|e| anyhow!("failed to listen for input: {e}"))?;

    // The configured layout and repeat rate were applied to the seat when the
    // state was built; nothing to do here but say the seat is live.
    tracing::info!(seat, keyboard = state.seat.get_keyboard().is_some(), "input ready");
    Ok(())
}

/// How libinput opens the device nodes it finds.
///
/// With a seat manager this would ask it for each device. BitUI has none yet
/// (see the module docs), so it opens them directly, which works because the
/// process is root.
struct DeviceOpener;

impl LibinputInterface for DeviceOpener {
    fn open_restricted(&mut self, path: &Path, flags: i32) -> Result<std::os::fd::OwnedFd, i32> {
        use rustix::fs::{Mode as FileMode, OFlags};
        // libinput passes the raw `open(2)` flags it wants.
        let flags = OFlags::from_bits_retain(flags as u32) | OFlags::CLOEXEC;
        rustix::fs::open(path, flags, FileMode::empty()).map_err(|err| {
            tracing::warn!("cannot open input device {}: {err}", path.display());
            err.raw_os_error()
        })
    }

    fn close_restricted(&mut self, fd: std::os::fd::OwnedFd) {
        drop(fd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refresh_rate_in_millihertz_becomes_a_frame_in_milliseconds() {
        // The bug this guards: reading the millihertz as hertz gives one
        // frame a minute.
        let sixty = refresh_interval(60_000);
        assert!(
            (sixty.as_secs_f64() - 1.0 / 60.0).abs() < 0.0005,
            "60Hz should be about 16.7ms, got {sixty:?}"
        );
        assert!(refresh_interval(144_000) < sixty, "144Hz is faster than 60");
    }

    /// The original of this test asserted only that the interval was
    /// greater than zero, which a thousand seconds satisfies. The
    /// assertion is now about being *usable*, not merely non-zero.
    #[test]
    fn a_nonsensical_refresh_rate_becomes_a_usable_one() {
        for nonsense in [0, -1, i32::MIN, 1, 999, i32::MAX] {
            let interval = refresh_interval(nonsense);
            assert!(
                interval <= Duration::from_millis(100),
                "{nonsense} mHz gave {interval:?}, which is slower than 10 fps"
            );
            assert!(
                interval >= Duration::from_millis(1),
                "{nonsense} mHz gave {interval:?}, which is faster than 1000 fps"
            );
        }
    }

    /// A real rate is still used exactly as given.
    #[test]
    fn a_sensible_refresh_rate_is_left_alone() {
        let sixty = refresh_interval(60_000);
        assert!((sixty.as_secs_f64() - 1.0 / 60.0).abs() < 0.0005);
        let one_forty_four = refresh_interval(144_000);
        assert!((one_forty_four.as_secs_f64() - 1.0 / 144.0).abs() < 0.0005);
        // And the slowest real display anybody runs: 24 Hz cinema mode.
        let twenty_four = refresh_interval(24_000);
        assert!((twenty_four.as_secs_f64() - 1.0 / 24.0).abs() < 0.001);
    }

    #[test]
    fn a_card_can_be_named_three_ways() {
        let expected = PathBuf::from("/dev/dri/card1");
        assert_eq!(card_path("1"), expected);
        assert_eq!(card_path("card1"), expected);
        assert_eq!(card_path("/dev/dri/card1"), expected);
    }

    #[test]
    fn names_are_listed_the_way_a_person_would_say_them() {
        assert_eq!(list(&[]), "none");
        assert_eq!(list(&["eDP-1".into()]), "eDP-1");
        assert_eq!(
            list(&["eDP-1".into(), "HDMI-A-1".into(), "DP-2".into()]),
            "eDP-1, HDMI-A-1 and DP-2"
        );
    }
}
