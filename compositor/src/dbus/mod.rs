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

/// What the shell asked the compositor to do.
///
/// Everything that reads state carries its own reply channel, because the
/// answer can only be computed on the compositor's thread.
#[derive(Debug)]
pub enum Request {
    ListWindows(mpsc::Sender<Vec<WindowInfo>>),
    FocusedWindow(mpsc::Sender<Option<WindowInfo>>),
    /// Activate one of the four window controls, by the same path a click on
    /// it takes. `control` is one of `force-kill`, `close`, `minimize`,
    /// `zoom`; an unknown name is refused rather than guessed at.
    ActivateControl {
        id: u32,
        control: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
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
    match connection.request_name_with_flags(BUS_NAME, flags) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner) => {}
        Ok(other) => {
            tracing::info!(
                ?other,
                name = BUS_NAME,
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

    tracing::info!(name = BUS_NAME, path = OBJECT_PATH, "D-Bus interface ready");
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
