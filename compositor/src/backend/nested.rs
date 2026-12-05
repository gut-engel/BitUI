//! Nested backend — BitUI inside an existing Wayland/X11 session.
//!
//! Uses Smithay's winit backend for the window and input, and GLES for
//! rendering. Rendering is damage-tracked: only regions that actually changed
//! are redrawn, and no full-screen scratch copy is kept per frame. That is a
//! memory decision as much as a performance one (ARCHITECTURE.md §11).

use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::winit::{self, WinitEvent};
use smithay::desktop::layer_map_for_output;
use smithay::desktop::space::render_output;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::winit::platform::pump_events::PumpStatus;
use smithay::utils::{Rectangle, Transform};

use crate::state::BitUiState;

/// Target frame interval. 60Hz for the nested development backend; the DRM
/// backend will drive off real output refresh instead (M1).
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Background colour behind all windows: a neutral desktop grey. The real
/// BitUI wallpaper engine arrives in M6.
const CLEAR_COLOR: [f32; 4] = [0.10, 0.11, 0.13, 1.0];

pub fn run(event_loop: &mut EventLoop<'static, BitUiState>, state: &mut BitUiState) -> Result<()> {
    let (mut graphics, mut winit_events) =
        winit::init::<GlesRenderer>().map_err(|e| anyhow!("winit backend init failed: {e}"))?;

    let size = graphics.window_size();
    let mode = Mode {
        size,
        refresh: 60_000,
    };

    let output = Output::new(
        "BitUI-nested".to_owned(),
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
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));

    let mut damage_tracker = OutputDamageTracker::from_output(&output);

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

            if let Err(err) = render(state, &mut graphics, &output, &mut damage_tracker) {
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
) -> Result<()> {
    // On the very first frame the EGL surface has never been swapped, so
    // eglQuerySurface(EGL_BUFFER_AGE_EXT) fails and Smithay logs one
    // EGL_BAD_SURFACE error. That is expected: Smithay documents treating a
    // buffer-age error as 0, which means "assume everything is damaged", and
    // a full first frame is exactly right. From the second frame on the
    // backend is still bound from the previous one, so the age is valid —
    // which is when damage tracking actually matters.
    let age = graphics.buffer_age().unwrap_or(0);

    let (renderer, mut framebuffer) = graphics
        .bind()
        .map_err(|e| anyhow!("failed to bind framebuffer: {e}"))?;

    let result = render_output::<_, WaylandSurfaceRenderElement<GlesRenderer>, _, _>(
        output,
        renderer,
        &mut framebuffer,
        1.0,
        age,
        [&state.space],
        &[],
        damage_tracker,
        CLEAR_COLOR,
    )
    .map_err(|e| anyhow!("render_output failed: {e:?}"))?;

    let damage = result.damage.cloned();
    drop(framebuffer);

    // Submit only the damaged regions. `None` means "everything changed".
    let submit_damage: Option<Vec<Rectangle<i32, smithay::utils::Physical>>> = damage;
    graphics
        .submit(submit_damage.as_deref())
        .map_err(|e| anyhow!("failed to submit frame: {e}"))?;

    Ok(())
}
