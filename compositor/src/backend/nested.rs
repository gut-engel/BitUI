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

pub fn run(event_loop: &mut EventLoop<'static, BitUiState>, state: &mut BitUiState) -> Result<()> {
    let (mut graphics, mut winit_events) =
        winit::init::<GlesRenderer>().map_err(|e| anyhow!("winit backend init failed: {e}"))?;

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

    // The nested window is one screen, named so the configuration can reach
    // it: `[[outputs]] name = "BitUI-nested"` sets its scale like any other.
    // Several screens nested in one host window is not possible — a winit
    // window is one surface and one framebuffer — so multi-screen behaviour
    // is exercised by the unit tests in `shell::outputs` and on the DRM
    // backend, which drives every connector the card has.
    const NESTED: &str = "BitUI-nested";
    let scale = crate::shell::outputs::scale_for(NESTED, &state.config.outputs);

    let output = Output::new(
        NESTED.to_owned(),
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
    state.space.map_output(&output, (0, 0));
    state.outputs_changed();

    let mut damage_tracker = OutputDamageTracker::from_output(&output);
    // Only ever Some when a developer asked for a frame with BITUI_CAPTURE.
    let mut capture = Capture::from_env();

    // Pump winit and render on a timer, rather than spinning: an idle BitUI
    // must not burn CPU.
    event_loop
        .handle()
        .insert_source(Timer::immediate(), move |_, _, state| {
            let status = winit_events.dispatch_new_events(|event| match event {
                WinitEvent::Resized { size, .. } => {
                    let mode = Mode {
                        size,
                        refresh: 60_000,
                    };
                    output.change_current_state(Some(mode), None, None, None);
                    output.set_preferred(mode);
                }
                WinitEvent::Input(event) => state.process_input_event(event),
                WinitEvent::CloseRequested => state.loop_signal.stop(),
                _ => {}
            });

            if let PumpStatus::Exit(_) = status {
                state.loop_signal.stop();
                return TimeoutAction::Drop;
            }

            // Repaint the compositor's own surfaces before collecting
            // elements. Both of these return immediately when nothing about
            // their appearance has changed, which is the usual case.
            state.refresh_wallpaper();
            state.refresh_shadow();
            state.refresh_controls();
            state.refresh_panels(std::time::Instant::now());
            state.refresh_cursor();
            state.refresh_confirmation();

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
