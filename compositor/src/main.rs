//! BitUI compositor.
//!
//! A Wayland compositor for the BitUI desktop environment. Window management
//! policy, the three window controls, and the privileged protocols the BitUI
//! shell needs all live here.
//!
//! Run nested inside an existing session for development:
//! ```text
//! cargo run --release
//! ```
//! The socket name it binds is printed on startup. `scripts/dev-run.sh` reads
//! it from the log and launches clients against it.

mod backend;
mod bt;
mod config;
mod dbus;
mod focus;
mod input;
mod net;
mod process;
mod shell;
mod state;

use std::sync::Arc;

use anyhow::{Context, Result};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode as CalloopMode, PostAction};
use smithay::reexports::wayland_server::Display;
use smithay::wayland::socket::ListeningSocketSource;

use crate::state::{BitUiState, ClientState};

fn main() -> Result<()> {
    // Smithay logs the full GL and EGL extension lists at info, which is
    // hundreds of lines of noise on every start, so those modules are turned
    // down by default. `BITUI_LOG` overrides the whole filter.
    const DEFAULT_LOG: &str = "info,\
smithay::backend::renderer::gles=warn,\
smithay::backend::egl=warn,\
smithay::backend::allocator=warn";

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("BITUI_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(DEFAULT_LOG)),
        )
        .init();

    tracing::info!("BitUI compositor {}", env!("CARGO_PKG_VERSION"));

    // `--greeter` runs the login screen instead of a session: the same
    // compositor, with nothing but the greeter on it. That is what gives
    // the login screen the desktop's own look rather than a separate
    // toolkit's idea of it.
    let greeter = std::env::args().any(|arg| arg == "--greeter");

    let mut event_loop: EventLoop<BitUiState> =
        EventLoop::try_new().context("failed to create event loop")?;
    let display: Display<BitUiState> =
        Display::new().context("failed to create Wayland display")?;
    let display_handle = display.handle();

    // Bind the Wayland socket and accept clients from the event loop.
    let listening_socket =
        ListeningSocketSource::new_auto().context("failed to bind a Wayland socket")?;
    let socket_name = listening_socket.socket_name().to_string_lossy().to_string();

    let mut config = crate::config::Config::load();
    if greeter {
        // No menu bar and no Dock on a login screen: there is no session
        // to put in them, and nothing on them would do anything.
        config.appearance.panels = false;
    }
    let mut state = BitUiState::new(
        &display_handle,
        event_loop.get_signal(),
        event_loop.handle(),
        socket_name.clone(),
        config,
    );

    event_loop
        .handle()
        .insert_source(listening_socket, |client_stream, _, state| {
            if let Err(err) = state
                .display_handle
                .insert_client(client_stream, Arc::new(ClientState::default()))
            {
                tracing::warn!("failed to accept client: {err}");
            }
        })
        .map_err(|e| anyhow::anyhow!("failed to insert socket source: {e}"))?;

    // calloop owns the Display and dispatches client requests when the socket
    // becomes readable.
    event_loop
        .handle()
        .insert_source(
            Generic::new(display, Interest::READ, CalloopMode::Level),
            |_, display, state| {
                // SAFETY: the Display is only ever touched inside this callback.
                unsafe { display.get_mut() }.dispatch_clients(state)?;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| anyhow::anyhow!("failed to insert display source: {e}"))?;

    // The interface the shell drives the compositor through. Started after
    // the Wayland socket, so a session bus that is slow to answer delays the
    // shell rather than every client.
    state.dbus = dbus::start(&event_loop.handle());

    // The Wi-Fi backend, on its own thread: it talks to a daemon that can
    // take seconds to answer, and nothing here may wait for it.
    state.radio = net::start(&event_loop.handle(), state.config.network.backend);
    // And the Bluetooth backend, for the same reason: pairing and
    // connecting both take seconds of radio time.
    state.bt_radio = bt::start(&event_loop.handle(), state.config.bluetooth.backend);
    state.mixer = shell::panel::mixer::start(&event_loop.handle());

    tracing::info!("listening on WAYLAND_DISPLAY={socket_name}");

    if greeter {
        // Launched once the socket is up, so it has something to connect
        // to. If it cannot start there is nothing else on the screen, so
        // the failure is logged loudly rather than left to look like a
        // hang.
        let program = shell::panel::greeter_binary();
        tracing::info!("starting the login screen: {program}");
        state.spawn(&program);
    }

    // NOTE: do *not* set WAYLAND_DISPLAY in our own environment here. The
    // nested backend is itself a Wayland client, and it connects using this
    // process's WAYLAND_DISPLAY — which must stay pointing at the *host*
    // session. Overwriting it makes the compositor try to connect to its own
    // socket and deadlock on the single-threaded event loop, with no error.
    // Children that should talk to BitUI get the variable set on their own
    // Command (see `BitUiState::socket_name`), never process-wide.

    // Select backend: DRM/KMS for bare metal, nested for development
    let backend = std::env::var("BITUI_BACKEND").unwrap_or_else(|_| "nested".to_string());
    match backend.as_str() {
        "drm" => backend::drm::run(&mut event_loop, &mut state)?,
        _ => backend::nested::run(&mut event_loop, &mut state)?,
    }

    tracing::info!("BitUI compositor exiting");
    Ok(())
}
