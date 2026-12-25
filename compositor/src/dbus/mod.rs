//! BitUI's own D-Bus interface, which is how the shell drives the compositor.
//!
//! * [`interface`] — the `org.bitui.Compositor1` object itself
//! * [`handler`] — the compositor's half: answering and announcing
//!
//! # Why D-Bus and not a Wayland protocol
//!
//! The Dock needs to activate, close and minimize windows, and the global menu
//! bar needs to know which window has focus and which process owns it. The
//! obvious Wayland answer, `wlr-foreign-toplevel-management-v1`, is deprecated
//! and absent from Smithay 0.7; the standardised replacement BitUI does
//! implement, `ext-foreign-toplevel-list-v1`, deliberately carries no actions.
//! D-Bus was already the architecture's IPC choice and the shell is a
//! first-party component, so the actions go here. See ARCHITECTURE.md §2.
//!
//! # Threading
//!
//! The compositor is a single-threaded calloop loop and must never block on
//! anything. zbus runs its connection on its own thread, so:
//!
//! * **Requests** travel in on a calloop channel and are handled in the
//!   compositor's own loop, like any other event source. A request that needs
//!   an answer carries a one-shot sender, and the D-Bus thread waits on it
//!   with a timeout — so a wedged compositor turns into a D-Bus error rather
//!   than a wedged shell.
//! * **Signals** are emitted straight from the compositor thread through a
//!   shared connection handle. Emitting is a write to a socket, not a
//!   round-trip, so it does not block the loop.

pub mod handler;
pub mod interface;

use std::sync::mpsc;
use std::time::Duration;

use smithay::reexports::calloop::channel::{self, Channel, Event};
use smithay::reexports::calloop::LoopHandle;

use crate::state::BitUiState;

/// The bus name and object BitUI's shell talks to.
pub const BUS_NAME: &str = "org.bitui.Compositor1";
pub const OBJECT_PATH: &str = "/org/bitui/Compositor1";

/// The name this compositor claims, which is [`BUS_NAME`] unless
/// `BITUI_DBUS_NAME` says otherwise.
///
/// Only one process can own a bus name, so a second BitUI started beside a
/// running one is silent on the bus: its calls go to the first, which is a
/// confusing way to find out that two are running. The override is for
/// exactly that case — the integration suite drives a second compositor
/// with the panels turned on while the first is still up.
pub fn bus_name() -> String {
    std::env::var("BITUI_DBUS_NAME").unwrap_or_else(|_| BUS_NAME.to_owned())
}

/// How long a D-Bus caller waits for the compositor to answer a query.
///
/// Long enough that an ordinary busy frame is never mistaken for a hang,
/// short enough that the shell stays responsive if the compositor is wedged.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// One window, as the shell sees it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, zvariant::Type)]
pub struct WindowInfo {
    /// Stable for the window's whole life, and never reused.
    pub id: u32,
    pub app_id: String,
    pub title: String,
    /// The process that owns the window, for the menu bar's registrar lookup.
    pub pid: u32,
    pub focused: bool,
    pub minimized: bool,
    pub zoomed: bool,
}

/// Where the window controls' notch is, as the menu bar needs to know it.
///
/// The bar reads this to leave the notch room: with a window zoomed, the
/// notch rises into the bar's own strip and the bar's first menu starts to
/// the right of it (ARCHITECTURE.md §4). The sizes are reported whether or
/// not anything is docked, so the bar can size itself to fit a notch before
/// one appears — `docked` alone says whether to leave the gap now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, zvariant::Type)]
pub struct NotchInfo {
    /// Whether a window's notch is in the bar's strip at this moment.
    pub docked: bool,
    /// The notch's left edge, in logical pixels from the output's left edge.
    /// Where it *would* be when nothing is docked.
    pub x: i32,
    /// How wide the gap has to be, fillet included.
    pub width: i32,
    /// How tall the notch is. A bar shorter than this cannot host one, and
    /// the compositor will not dock into it.
    pub height: i32,
}

/// What the shell asked the compositor to do.
///
/// Everything that reads state carries its own reply channel, because the
/// answer can only be computed on the compositor's thread.
#[derive(Debug)]
pub enum Request {
    ListWindows(mpsc::Sender<Vec<WindowInfo>>),
    /// Where the notch is, so the menu bar can leave room for it.
    Notch(mpsc::Sender<NotchInfo>),
    FocusedWindow(mpsc::Sender<Option<WindowInfo>>),
    /// Activate one of the three window controls, by the same path a click on
    /// it takes. `control` is one of `force-kill`, `close`, `minimize`,
    /// `zoom`; an unknown name is refused rather than guessed at.
    ActivateControl {
        id: u32,
        control: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Move a window to a position on the desktop.
    ///
    /// The same path a drag takes, clamping included, so a window can
    /// never be put where its own controls cannot be reached. It
    /// wobbles on the way if wobbling is on, because a window moved by
    /// a script is still a window being moved.
    MoveWindow {
        id: u32,
        x: i32,
        y: i32,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Put the pointer somewhere and optionally scroll there.
    ///
    /// A test hook. BitUI has no way to synthesise pointer input
    /// otherwise, so faults that only appear under a real pointer —
    /// a scroll that never reaches a client, a window that will not
    /// bend while it is dragged — could be argued about but not
    /// settled. It goes down the same paths a mouse does.
    Pointer {
        x: f64,
        y: f64,
        vertical: f64,
        horizontal: f64,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Press or release a pointer button where the pointer is.
    ///
    /// The other half of the pointer test hook: with it a drag, a
    /// click on a menu and a click through to a client can all be
    /// exercised, none of which can be synthesised otherwise.
    Click {
        button: u32,
        pressed: bool,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Open one of the menu bar's own menus, or close whatever is open.
    ///
    /// `name` is `bitui`, `app`, `window`, `control-centre`, or `none` to
    /// close. This is the same path a press on the title takes. It exists
    /// because the menus are the compositor's, so there is otherwise no way
    /// to open one without a pointer — which is what the integration suite
    /// has to do, and what a keyboard-driven shell will need (M3).
    OpenMenu {
        name: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Switch the whole desktop between light and dark, which is the
    /// Control Centre's appearance tile. `theme` is `light` or `dark`.
    SetTheme {
        theme: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Which of the two is in force, for a shell that has just started.
    Theme(mpsc::Sender<String>),
    /// Read the configuration file again and apply it to the running
    /// desktop. This is what Settings calls after it writes, so that a
    /// change takes effect while you are looking at it rather than at the
    /// next login.
    ReloadConfig {
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Open or close BitUI's own terminal.
    Terminal {
        open: bool,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Lock the screen.
    Lock {
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// End the session: the same thing the quit keybinding does. The shell's
    /// Log Out asks for this rather than ending the session itself, so that
    /// "log out" means the same thing on a TTY as it does nested inside
    /// another desktop, where it must close BitUI and nothing else.
    Quit,
    /// Raise and focus a window, as clicking its Dock icon does.
    ActivateWindow {
        id: u32,
        reply: mpsc::Sender<Result<(), String>>,
    },
}

/// Start serving the interface, if a session bus is reachable.
///
/// Returns the connection, which the compositor keeps so it can emit signals.
/// A missing session bus is *not* an error: BitUI must still run nested, in a
/// test harness, or on a system without one. The shell is what needs this
/// interface, and the shell needs a session bus anyway.
pub fn start(
    loop_handle: &LoopHandle<'static, BitUiState>,
) -> Option<zbus::blocking::Connection> {
    let (sender, channel) = channel::channel::<Request>();

    // The object is served before the name is requested, so there is never a
    // moment where a caller can find the name and not the object.
    let connection = match zbus::blocking::connection::Builder::session()
        .and_then(|builder| {
            builder.serve_at(OBJECT_PATH, interface::Compositor::new(sender))
        })
        .and_then(|builder| builder.build())
    {
        Ok(connection) => connection,
        Err(error) => {
            tracing::info!(
                %error,
                "no session bus, so no D-Bus interface: the shell will not be \
                 able to drive the compositor, but everything else works"
            );
            return None;
        }
    };

    // Deliberately neither replacing an existing owner nor queueing behind
    // one. One session has one compositor, and a second instance — a nested
    // development run, or the frame-capture harness — must not take the name
    // away from the one the user is actually logged into, nor silently
    // inherit it later when that one exits.
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue.into();
    let name = bus_name();
    match connection.request_name_with_flags(name.as_str(), flags) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner) => {}
        Ok(other) => {
            tracing::info!(
                ?other,
                name = %name,
                "another compositor already owns the shell interface; running \
                 without it"
            );
            return None;
        }
        Err(error) => {
            tracing::info!(%error, "could not claim the shell interface");
            return None;
        }
    }

    if let Err(error) = insert_channel(loop_handle, channel) {
        tracing::warn!(%error, "could not watch the D-Bus request channel");
        return None;
    }

    tracing::info!(name = %name, path = OBJECT_PATH, "D-Bus interface ready");
    Some(connection)
}

fn insert_channel(
    loop_handle: &LoopHandle<'static, BitUiState>,
    channel: Channel<Request>,
) -> Result<(), Box<dyn std::error::Error>> {
    loop_handle
        .insert_source(channel, |event, _, state| {
            if let Event::Msg(request) = event {
                state.handle_dbus_request(request);
            }
        })
        .map_err(|error| Box::new(error) as Box<dyn std::error::Error>)?;
    Ok(())
}
