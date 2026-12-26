//! Nested backend — BitUI inside an existing Wayland/X11 session.
//!
//! Uses Smithay's winit backend for the window and input, and GLES for
//! rendering. Rendering is damage-tracked: only regions that actually changed
//! are redrawn, and no full-screen scratch copy is kept per frame. That is a
//! memory decision as much as a performance one (ARCHITECTURE.md §11).

use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Frame, Renderer};
use smithay::backend::winit::{self, WinitEvent};
use smithay::desktop::layer_map_for_output;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::winit::platform::pump_events::PumpStatus;
use smithay::utils::{Rectangle, Transform};

use crate::backend::capture::Capture;
use crate::backend::edge::FrameOrigin;
use crate::backend::render::output_elements;
use crate::state::BitUiState;

/// Target frame interval. 60Hz for the nested development backend; the DRM
/// backend will drive off real output refresh instead (M1).
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// What the screen is cleared to behind every window: the configured
/// background, or one that follows the appearance when there is none. The
/// real BitUI wallpaper engine arrives in M6.
fn clear_colour(state: &crate::state::BitUiState) -> [f32; 4] {
    state
        .config
        .appearance
        .background(state.desktop_is_dark())
}

/// What a nested screen is called. The first keeps the name it has always
/// had, so existing configuration and existing tests still address it.
fn nested_name(index: usize) -> String {
    if index == 0 {
        "BitUI-nested".to_owned()
    } else {
        format!("BitUI-nested-{}", index + 1)
    }
}

/// How many screens to pretend the host window is.
///
/// Capped: each one is a full set of panels and a damage tracker, and
/// nobody is testing a sixteen-headed desktop nested in one window.
fn outputs_wanted() -> usize {
    std::env::var("BITUI_OUTPUTS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 4)
}

/// Which screen the host window draws, counted from zero.
fn shown_output(wanted: usize) -> usize {
    std::env::var("BITUI_SHOW_OUTPUT")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(wanted - 1)
}

pub fn run(event_loop: &mut EventLoop<'static, BitUiState>, state: &mut BitUiState) -> Result<()> {
    let (mut graphics, mut winit_events) =
        winit::init::<GlesRenderer>().map_err(|e| {
            // The message smithay gives here is "Failed to initialize
            // an event loop", which says nothing about the actual
            // problem: this backend is a window, and there is no
            // session to put a window in. Somebody reading it on a
            // black screen after their machine stopped booting to a
            // desktop deserves better than that.
            anyhow!(
                "the nested backend needs an existing Wayland or X11 session to \
                 open a window inside, and there is none here ({e}).\n\
                 \n\
                 If this is a TTY or a login screen, BitUI should be running \
                 straight on the hardware instead. That is the default now; \
                 BITUI_BACKEND=drm forces it."
            )
        })?;

    // BitUI draws its own pointer, so the host's must go: otherwise two
    // pointers follow the mouse around the nested window.
    graphics.window().set_cursor_visible(false);

    // Compiled here because it needs a live GL context, which only exists
    // once the backend is up.
    state.corner_shader = super::rounded::compile(graphics.renderer());

    let size = graphics.window_size();
    let mode = Mode {
        size,
        refresh: 60_000,
    };

    // The nested window is one screen, named so the configuration can
    // reach it: `[[outputs]] name = "BitUI-nested"` sets its scale like
    // any other.
    //
    // It can be several screens. One winit window is one framebuffer, so
    // only one of them can be *shown* at a time — but a screen is mostly
    // not its framebuffer. It is an entry in the space, a position in the
    // layout, somewhere panels are placed and windows are put, and all of
    // that is real whether or not the host window is displaying it. So
    // `BITUI_OUTPUTS` makes as many as asked for, side by side in the
    // order a real pair would be, and `BITUI_SHOW_OUTPUT` picks which one
    // the host window draws.
    //
    // This is what lets the suite capture a frame of the *second* screen
    // and assert on it. Before it existed, every rendered-frame assertion
    // BitUI had ran on a single screen, and "multi-screen support" rested
    // entirely on unit tests of the arithmetic.
    let wanted = outputs_wanted();
    let shown = shown_output(wanted);

    let mut outputs: Vec<Output> = Vec::new();
    for index in 0..wanted {
        let name = nested_name(index);
        let scale = crate::shell::outputs::scale_for(&name, &state.config.outputs);
        let output = Output::new(
            name,
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "BitUI".into(),
                model: "Nested".into(),
            },
        );
        output.create_global::<BitUiState>(&state.display_handle);
        output.change_current_state(
            Some(mode),
            Some(Transform::Flipped180),
            Some(smithay::output::Scale::Fractional(scale)),
            Some((0, 0).into()),
        );
        output.set_preferred(mode);
        // Laid out left to right. `outputs_changed` reflows everything
        // that depends on where they are.
        let logical_width = (size.w as f64 / scale).round() as i32;
        state.space.map_output(&output, (index as i32 * logical_width, 0));
        outputs.push(output);
    }
    state.outputs_changed();
    // Now that the screens exist and their sizes are known: the
    // picture is decoded no larger than the largest of them.
    state.reload_wallpaper_photo();

    if wanted > 1 {
        tracing::info!(
            "nested backend: {wanted} screens, showing {} ({})",
            shown + 1,
            nested_name(shown)
        );
    }

    // The one the host window draws. Every other screen is live in the
    // space but off the glass, exactly as a monitor that is switched off
    // would be.
    let output = outputs[shown].clone();
    let mut damage_tracker = OutputDamageTracker::from_output(&output);
    // Only ever Some when a developer asked for a frame with BITUI_CAPTURE.
    let mut capture = Capture::from_env();
    // Moved into the render closure so a resize can reach every screen.
    let all_outputs = outputs;

    // Pump winit and render on a timer, rather than spinning: an idle BitUI
    // must not burn CPU.
    event_loop
        .handle()
        .insert_source(Timer::immediate(), move |_, _, state| {
            // Collected inside the event closure, applied after it: the
            // closure cannot touch `state`'s space and the window list at
            // the same time.
            let resized = &all_outputs;
            let mut moved: Vec<(Output, i32)> = Vec::new();
            let status = winit_events.dispatch_new_events(|event| match event {
                WinitEvent::Resized { size, .. } => {
                    let mode = Mode {
                        size,
                        refresh: 60_000,
                    };
                    // Every screen follows the host window, and they are
                    // laid out again: a resize changes how wide each one
                    // is, so where the next one starts moves too.
                    for (index, output) in resized.iter().enumerate() {
                        output.change_current_state(Some(mode), None, None, None);
                        output.set_preferred(mode);
                        let scale = output.current_scale().fractional_scale();
                        let logical_width = (size.w as f64 / scale).round() as i32;
                        moved.push((output.clone(), index as i32 * logical_width));
                    }
                }
                WinitEvent::Input(event) => state.process_input_event(event),
                WinitEvent::CloseRequested => state.loop_signal.stop(),
                _ => {}
            });

            if let PumpStatus::Exit(_) = status {
                state.loop_signal.stop();
                return TimeoutAction::Drop;
            }

            if !moved.is_empty() {
                for (output, x) in moved {
                    state.space.map_output(&output, (x, 0));
                }
                state.outputs_changed();
            }

            // Repaint the compositor's own surfaces before collecting
            // elements. Both of these return immediately when nothing about
            // their appearance has changed, which is the usual case.
            state.refresh_wallpaper();
            state.refresh_shadow();
            state.refresh_controls();
            // Before the panels are laid out, not after: the Dock's
            // rectangle is built from how far out it is, so settling that
            // afterwards lays it out with the previous frame's answer.
            state.refresh_dock_hiding(std::time::Instant::now());
            state.refresh_panels(std::time::Instant::now());
            state.refresh_cursor();
            state.refresh_confirmation();
            // The lock screen, and whatever it is animating.
            let now_for_lock = std::time::Instant::now();
            state.refresh_lock(now_for_lock);
            state.refresh_lock_surfaces(now_for_lock);
            state.refresh_wobbles(now_for_lock);

            if let Err(err) = render(
                state,
                &mut graphics,
                &output,
                &mut damage_tracker,
                capture.as_mut(),
            ) {
                tracing::error!("render failed: {err}");
            }

            // Tell clients their frame was presented, so they draw the next
            // one. This must include layer surfaces: a surface that never
            // gets a frame callback draws once and then freezes, which for
            // the Dock or the menu bar means an animation that stops dead.
            let now = state.start_time.elapsed();
            state.space.elements().for_each(|window| {
                window.send_frame(&output, now, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            });
            {
                let mut layers = layer_map_for_output(&output);
                layers.cleanup();
                for layer in layers.layers() {
                    layer.send_frame(&output, now, Some(Duration::ZERO), |_, _| {
                        Some(output.clone())
                    });
                }
            }
            state.popups.cleanup();
            state.space.refresh();

            TimeoutAction::ToDuration(FRAME_INTERVAL)
        })
        .map_err(|e| anyhow!("failed to insert render timer: {e}"))?;

    tracing::info!("BitUI compositor running (nested backend)");
    event_loop
        .run(None, state, |state| {
            // Flush pending Wayland events to clients each loop iteration.
            if let Err(err) = state.display_handle.flush_clients() {
                tracing::error!("failed to flush clients: {err}");
            }
        })
        .context("event loop failed")?;

    Ok(())
}

fn render(
    state: &mut BitUiState,
    graphics: &mut smithay::backend::winit::WinitGraphicsBackend<GlesRenderer>,
    output: &Output,
    damage_tracker: &mut OutputDamageTracker,
    capture: Option<&mut Capture>,
) -> Result<()> {
    // On the very first frame the EGL surface has never been swapped, so
    // eglQuerySurface(EGL_BUFFER_AGE_EXT) fails and Smithay logs one
    // EGL_BAD_SURFACE error. That is expected: Smithay documents treating a
    // buffer-age error as 0, which means "assume everything is damaged", and
    // a full first frame is exactly right. From the second frame on the
    // backend is still bound from the previous one, so the age is valid —
    // which is when damage tracking actually matters.
    let age = graphics.buffer_age().unwrap_or(0);
    let clear = clear_colour(state);

    let (renderer, mut framebuffer) = graphics
        .bind()
        .map_err(|e| anyhow!("failed to bind framebuffer: {e}"))?;

    // Windows, their titlebars, the layer surfaces and the compositor's own
    // dialog, in the order they must be drawn (`backend::render`).
    let elements = output_elements(state, renderer, output);

    let result = damage_tracker
        .render_output(renderer, &mut framebuffer, age, &elements, clear)
        .map_err(|e| anyhow!("render_output failed: {e:?}"))?;

    // Only the regions the damage tracker actually redrew. Adding anything
    // else here would publish a region of the back buffer that was never
    // painted this frame — which is a trail of stale pixels, not a repair.
    // Elements that moved, including a window's controls, are the damage
    // tracker's own business: it damages both where they were and where they
    // now are.
    let damage = result.damage.cloned();

    let captured = match capture {
        Some(capture) => {
            let size = output.current_mode().map(|mode| mode.size).unwrap_or_default();
            capture.after_frame(renderer, &framebuffer, (size.w, size.h).into())
        }
        None => false,
    };

    // Read each window's own top-edge colour back out of the frame just
    // drawn, so the notch above it can be painted in that colour on the next
    // one. Throttled hard — see `backend::edge` for what it costs and why it
    // reads the frame rather than the client's buffer. GL addresses this
    // framebuffer from the bottom up: it is a window surface, which is why
    // the output above is rendered flipped.
    //
    // This has to happen before the frame is submitted, and it has to be
    // *finished* before then too: a read is asynchronous, and after the swap
    // the buffer it was reading no longer holds this frame.
    let edges = state.read_window_edges(renderer, &framebuffer, output, FrameOrigin::BottomLeft);
    // ...and the glass behind the menu bar and the Dock, on its own slower
    // clock (`backend::backdrop`).
    let glass =
        state.read_panel_backdrops(renderer, &framebuffer, output, FrameOrigin::BottomLeft);
    let read_back = captured || glass || !edges.is_empty();
    state.store_window_edges(renderer, edges);

    drop(framebuffer);

    // Reading pixels back leaves the GL context current with *no* drawing
    // surface, and everything that touches the window surface afterwards —
    // the swap below, the next frame's buffer-age query — fails while that
    // is true: the frame is dropped and the surface recreated, three times a
    // second, which is a visible hitch exactly when the desktop is busiest.
    // Rendering is what binds the surface again, and a frame with no damage
    // renders nothing at all, so it is bound here rather than left to
    // chance. Nothing is drawn: setting a frame up and finishing it is the
    // public way to say "make this current again".
    if read_back {
        let size = graphics.window_size();
        match graphics.bind() {
            Ok((renderer, mut framebuffer)) => {
                if let Ok(frame) = renderer.render(&mut framebuffer, size, Transform::Normal) {
                    let _ = frame.finish();
                }
            }
            Err(err) => tracing::error!("failed to bind the window surface again: {err}"),
        }
    }

    // Submit only the damaged regions. `None` means "everything changed".
    let submit_damage: Option<Vec<Rectangle<i32, smithay::utils::Physical>>> = damage;
    graphics
        .submit(submit_damage.as_deref())
        .map_err(|e| anyhow!("failed to submit frame: {e}"))?;

    Ok(())
}
