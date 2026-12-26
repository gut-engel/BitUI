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
    // Known before the logger exists, because it decides how loud the
    // logger is.
    let greeter = std::env::args().any(|arg| arg == "--greeter");

    // Before anything touches EGL, which is where Mesa reads this.
    settle_shader_cache();

    // Smithay logs the full GL and EGL extension lists at info, which is
    // hundreds of lines of noise on every start, so those modules are turned
    // down by default. `BITUI_LOG` overrides the whole filter.
    const DEFAULT_LOG: &str = "info,\
smithay::backend::renderer::gles=warn,\
smithay::backend::egl=warn,\
smithay::backend::allocator=warn";

    // The login screen has nowhere to log but the screen it is drawing
    // on. greetd hands the session the TTY, so every info line lands on
    // top of the login screen as it comes up, which looks like a machine
    // that has failed rather than one that is starting. Warnings and
    // errors still go through — the point is to be quiet when all is
    // well, not to hide a problem — and BITUI_LOG overrides either way.
    const GREETER_LOG: &str = "warn";

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("BITUI_LOG").unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new(if greeter {
                    GREETER_LOG
                } else {
                    DEFAULT_LOG
                })
            }),
        )
        .init();

    tracing::info!("BitUI compositor {}", env!("CARGO_PKG_VERSION"));

    // `--greeter` runs the login screen instead of a session: the same
    // compositor, with nothing but the greeter on it. That is what gives
    // the login screen the desktop's own look rather than a separate
    // toolkit's idea of it.
    // `--check` answers "would this start?" and exits. The installer
    // runs it before enabling greetd, because enabling a login
    // manager that cannot start is how a machine ends up with no way
    // to log in — which is exactly what happened: the compositor
    // needed a font the machine did not have, and the first anyone
    // knew of it was a black screen after a reboot.
    if std::env::args().any(|arg| arg == "--check") {
        return match preflight() {
            Ok(notes) => {
                for note in notes {
                    println!("ok: {note}");
                }
                println!("BitUI can start on this machine.");
                Ok(())
            }
            Err(trouble) => {
                eprintln!("BitUI cannot start on this machine:");
                eprintln!("  {trouble}");
                std::process::exit(1);
            }
        };
    }

    // The session this process was started from, read before
    // anything else runs. Which backend to use depends on whether
    // there is one, and the compositor goes on to create a display
    // of its own — so this has to be the first thing asked, while
    // the answer is still about the host.
    let host_wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let host_x11 = std::env::var("DISPLAY").ok();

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

    // DRM on bare metal, nested inside an existing session. Worked
    // out from the host display captured at startup, never from the
    // environment as it stands now: by this point the compositor has
    // a socket of its own, and reading WAYLAND_DISPLAY here would
    // eventually mean reading its own.
    let choice = backend::choose(
        std::env::var("BITUI_BACKEND").ok().as_deref(),
        host_wayland.as_deref(),
        host_x11.as_deref(),
    );
    tracing::info!(?choice, "backend chosen");
    match choice {
        backend::Choice::Drm => backend::drm::run(&mut event_loop, &mut state)?,
        backend::Choice::Nested => backend::nested::run(&mut event_loop, &mut state)?,
    }

    tracing::info!("BitUI compositor exiting");
    Ok(())
}

/// Whether this machine has what the compositor needs to draw.
///
/// Deliberately cheap and side-effect free: it opens no device and
/// takes over no screen, so it can be run from an installer or over
/// SSH. It checks the things whose absence stops the compositor
/// dead rather than degrading it.
fn preflight() -> std::result::Result<Vec<String>, String> {
    let mut notes = Vec::new();

    // A font. Without one nothing can be drawn at all, and a
    // minimal Arch install ships none: this is the one that bit.
    match bitui_draw::text::Font::discover(None) {
        Some(font) => notes.push(format!("font: {}", font.path().display())),
        None => {
            return Err(
                "no font was found. BitUI draws its own text and cannot start \
                 without one.\n  Install any family, for example:\n    \
                 Arch:   sudo pacman -S ttf-dejavu\n    \
                 Debian: sudo apt install fonts-dejavu-core"
                    .to_owned(),
            )
        }
    }

    // Somewhere to render. Nested inside a session is fine; from a
    // TTY it needs a DRM device, and a machine with none is a
    // machine with no graphics.
    let host = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::env::var("DISPLAY")
                .ok()
                .filter(|value| !value.trim().is_empty())
        });
    match host {
        Some(display) => notes.push(format!("display: nesting inside {display}")),
        None => {
            let cards: Vec<String> = std::fs::read_dir("/dev/dri")
                .map(|entries| {
                    entries
                        .flatten()
                        .filter_map(|entry| entry.file_name().into_string().ok())
                        .filter(|name| name.starts_with("card"))
                        .collect()
                })
                .unwrap_or_default();
            if cards.is_empty() {
                return Err(
                    "no display to nest inside and no DRM device in /dev/dri, so \
                     there is nowhere to draw.\n  If this is a virtual machine, \
                     give it a virtio-gpu or QXL display."
                        .to_owned(),
                );
            }
            notes.push(format!("display: DRM, {}", cards.join(", ")));
        }
    }

    // Something to type on. BitUI opens the evdev nodes itself, so
    // reading them is a matter of group membership: on Arch they are
    // root:input, and greetd's own user is created in `video` but not
    // in `input`. A login screen nobody can type a password into
    // looks exactly like a broken one.
    let events: Vec<std::path::PathBuf> = std::fs::read_dir("/dev/input")
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("event"))
                })
                .collect()
        })
        .unwrap_or_default();
    let readable = events
        .iter()
        .filter(|path| std::fs::File::open(path).is_ok())
        .count();
    if events.is_empty() {
        notes.push("input: no evdev devices yet (none attached?)".to_owned());
    } else if readable == 0 {
        return Err(format!(
            "none of the {} input devices in /dev/input can be opened as \
             this user, so there would be no keyboard and no mouse.\n  \
             Add the user running BitUI to the `input` group:\n    \
             sudo usermod -aG input <user>",
            events.len()
        ));
    } else {
        notes.push(format!("input: {readable} of {} readable", events.len()));
    }

    Ok(notes)
}

/// Where Mesa should keep its compiled shaders.
///
/// Returns `None` when the environment is already fine and nothing
/// should be changed.
///
/// Mesa keeps compiled shaders under `$XDG_CACHE_HOME`, or `$HOME/.cache`
/// when that is unset. greetd gives its user no home — `HOME` is unset or
/// `/` — so Mesa tried to create `//.cache`, was refused, and turned the
/// cache off, recompiling every shader on every start of the login
/// screen. It also said so on the screen it was drawing.
///
/// Pure, and takes the environment as arguments, so the decision can be
/// tested without a machine that has the problem.
fn shader_cache_dir(
    mesa_dir: Option<&str>,
    cache_home: Option<&str>,
    home: Option<&str>,
    runtime_dir: Option<&str>,
    shared: &std::path::Path,
    writable: &dyn Fn(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    let set = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
    };

    // Somebody has already said where it goes. Their choice, not ours.
    if set(mesa_dir).is_some() || set(cache_home).is_some() {
        return None;
    }

    // An ordinary account: Mesa's own default is right, and writing to a
    // shared directory instead would be worse.
    if let Some(home) = set(home) {
        if home != std::path::Path::new("/") && writable(&home) {
            return None;
        }
    }

    // No usable home. Somewhere that survives a reboot first, so the
    // shaders are compiled once on this machine rather than once per
    // boot; the runtime directory is a tmpfs and only saves repeats
    // within one session.
    if writable(shared) {
        return Some(shared.to_path_buf());
    }
    if let Some(runtime) = set(runtime_dir) {
        if writable(&runtime) {
            return Some(runtime.join("bitui-shader-cache"));
        }
    }
    None
}

/// Apply `shader_cache_dir` to this process.
fn settle_shader_cache() {
    let writable = |path: &std::path::Path| {
        // Writable *by this process*, which is the only question that
        // matters and the one a permissions bit cannot answer on its own.
        let probe = path.join(".bitui-write-test");
        match std::fs::File::create(&probe) {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    };

    let shared = std::path::Path::new(SHARED_SHADER_CACHE);
    let chosen = shader_cache_dir(
        std::env::var("MESA_SHADER_CACHE_DIR").ok().as_deref(),
        std::env::var("XDG_CACHE_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
        std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
        shared,
        &writable,
    );
    let Some(directory) = chosen else { return };
    if std::fs::create_dir_all(&directory).is_err() {
        return;
    }
    std::env::set_var("XDG_CACHE_HOME", &directory);
}

/// A cache the login screen can write to, made by the installer.
const SHARED_SHADER_CACHE: &str = "/var/cache/bitui";

#[cfg(test)]
mod shader_cache {
    use super::shader_cache_dir;
    use std::path::{Path, PathBuf};

    const SHARED: &str = "/var/cache/bitui";

    fn anywhere(_: &Path) -> bool {
        true
    }
    fn nowhere(_: &Path) -> bool {
        false
    }

    #[test]
    fn an_ordinary_account_is_left_alone() {
        assert_eq!(
            shader_cache_dir(
                None,
                None,
                Some("/home/someone"),
                Some("/run/user/1000"),
                Path::new(SHARED),
                &anywhere
            ),
            None,
            "Mesa's default is $HOME/.cache and there is nothing wrong with it"
        );
    }

    #[test]
    fn a_choice_already_made_is_not_overruled() {
        for (mesa, cache) in [(Some("/somewhere"), None), (None, Some("/elsewhere"))] {
            assert_eq!(
                shader_cache_dir(mesa, cache, None, None, Path::new(SHARED), &anywhere),
                None,
                "whoever set it meant it"
            );
        }
    }

    #[test]
    fn the_login_screen_gets_somewhere_that_survives_a_reboot() {
        // greetd's user: HOME unset, or set to a root nobody may write.
        for home in [None, Some("/"), Some("")] {
            assert_eq!(
                shader_cache_dir(
                    None,
                    None,
                    home,
                    Some("/run/user/968"),
                    Path::new(SHARED),
                    &anywhere
                ),
                Some(PathBuf::from(SHARED)),
                "a persistent cache beats a tmpfs one: shaders should be \
                 compiled once on this machine, not once a boot"
            );
        }
    }

    #[test]
    fn without_a_shared_cache_it_falls_back_to_the_session() {
        let only_runtime = |path: &Path| path.starts_with("/run/user");
        assert_eq!(
            shader_cache_dir(
                None,
                None,
                Some("/"),
                Some("/run/user/968"),
                Path::new(SHARED),
                &only_runtime
            ),
            Some(PathBuf::from("/run/user/968/bitui-shader-cache")),
            "better than no cache at all, and it still saves every restart \
             within the session"
        );
    }

    #[test]
    fn a_home_that_cannot_be_written_is_not_used() {
        assert_eq!(
            shader_cache_dir(
                None,
                None,
                Some("/home/locked"),
                None,
                Path::new(SHARED),
                &nowhere
            ),
            None,
            "nowhere is writable, so there is nothing honest to suggest"
        );
    }
}
