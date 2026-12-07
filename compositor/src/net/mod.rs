//! Wi-Fi, as the menu bar shows it.
//!
//! BitUI does not implement a supplicant, a DHCP client or a connection
//! manager: it asks one that is already running. Which one is a setting,
//! because Linux has several and a desktop that only works with one of them
//! is a desktop that does not work on half the machines it is installed on.
//!
//! * [`iwd`] — `net.connman.iwd`, the default and the one BitUI is built
//!   against. Small, maintained, and the one Arch installs with
//!   `iwctl`.
//! * NetworkManager is the obvious second backend. It is not written yet;
//!   the point of the [`Backend`] setting and of this module's shape is
//!   that adding it means adding a file, not rewriting the menu.
//!
//! # Threading
//!
//! The same arrangement as [`crate::dbus`], for the same reason: the
//! compositor's loop must never block, and a D-Bus round trip to a daemon
//! that is scanning for networks can take seconds. The backend runs on its
//! own thread with its own blocking connection, takes commands on an
//! ordinary channel, and pushes snapshots back through a calloop channel.
//! Nothing in the compositor's thread ever waits for the radio.

pub mod iwd;

use std::sync::mpsc;

use smithay::reexports::calloop::channel::{self, Channel, Event};
use smithay::reexports::calloop::LoopHandle;

use crate::state::BitUiState;

/// How a network is secured, which is all the menu needs to know about it:
/// whether joining it will need a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    /// A passphrase — WPA2/WPA3 personal.
    Passphrase,
    /// Enterprise, or anything else that needs more than a passphrase.
    Enterprise,
}

/// One network the radio can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    /// Opaque to everything above this module: it is the backend's own
    /// handle for the network, and only the backend interprets it.
    pub id: String,
    pub name: String,
    /// Bars, 0 to 4, the way every Wi-Fi indicator has shown it for twenty
    /// years. The dBm it came from is the backend's business.
    pub bars: u8,
    pub security: Security,
    /// Joined before, so joining again needs no password.
    pub known: bool,
    pub connected: bool,
}

/// What BitUI knows about the radio at this moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wifi {
    /// A backend is running and has a wireless device. Without this the
    /// menu says so instead of showing an empty list, because "no networks"
    /// and "no Wi-Fi daemon" are different problems with different fixes.
    pub available: bool,
    pub powered: bool,
    pub scanning: bool,
    /// Sorted: connected first, then by signal.
    pub networks: Vec<AccessPoint>,
    /// The last thing that went wrong, in words a person can act on.
    pub message: Option<String>,
}

impl Wifi {
    pub fn connected(&self) -> Option<&AccessPoint> {
        self.networks.iter().find(|network| network.connected)
    }

    /// The network at this position in the menu's list.
    pub fn network(&self, index: usize) -> Option<&AccessPoint> {
        self.networks.get(index)
    }
}

/// What the menu asks the radio to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Look for networks now. The menu does this when it is opened: a list
    /// from ten minutes ago is a list of networks that were there once.
    Scan,
    /// Join a network, by the id its [`AccessPoint`] carries.
    Connect(String),
    Disconnect,
    SetPowered(bool),
}

/// Which daemon to ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Use whatever is on the system bus. Today that means iwd if it is
    /// there and nothing otherwise — but it is the honest name for "I do
    /// not want to think about this", which is what the setting should
    /// default to.
    #[default]
    Auto,
    Iwd,
    /// Ask nobody. The indicator then shows what rfkill says and no more,
    /// which is what a machine with no wireless at all should see.
    None,
}

/// The handle the compositor keeps: somewhere to send commands.
///
/// Dropping it ends the backend thread, which is what happens when the
/// compositor exits.
#[derive(Debug)]
pub struct Radio {
    commands: mpsc::Sender<Command>,
}

impl Radio {
    /// Ask the backend to do something. A backend that has gone away is not
    /// an error worth propagating: the menu already shows that the radio is
    /// unavailable, and there is nothing a caller could do differently.
    pub fn send(&self, command: Command) {
        if let Err(error) = self.commands.send(command) {
            tracing::debug!(%error, "the network backend has gone away");
        }
    }
}

/// Start the configured backend, if there is one to start.
pub fn start(loop_handle: &LoopHandle<'static, BitUiState>, backend: Backend) -> Option<Radio> {
    if backend == Backend::None {
        tracing::info!("network backend disabled by configuration");
        return None;
    }

    let (snapshots, channel) = channel::channel::<Wifi>();
    let (commands, orders) = mpsc::channel::<Command>();

    if let Err(error) = insert_channel(loop_handle, channel) {
        tracing::warn!(%error, "could not watch the network channel");
        return None;
    }

    // Auto and Iwd start the same thread; the difference is only what an
    // absent daemon means. With Auto it is ordinary — this machine uses
    // something else — and with Iwd it is worth a warning, because the user
    // asked for iwd by name.
    let required = backend == Backend::Iwd;
    std::thread::Builder::new()
        .name("bitui-net".to_owned())
        .spawn(move || iwd::run(snapshots, orders, required))
        .map_err(|error| tracing::warn!(%error, "could not start the network thread"))
        .ok()?;

    Some(Radio { commands })
}

fn insert_channel(
    loop_handle: &LoopHandle<'static, BitUiState>,
    channel: Channel<Wifi>,
) -> Result<(), Box<dyn std::error::Error>> {
    loop_handle
        .insert_source(channel, |event, _, state| {
            if let Event::Msg(wifi) = event {
                state.on_wifi(wifi);
            }
        })
        .map_err(|error| Box::new(error) as Box<dyn std::error::Error>)?;
    Ok(())
}

/// Bars from a signal strength in dBm.
///
/// The thresholds are the ones every indicator uses: -55 dBm and better is
/// a full house, -75 and worse is one bar and a prayer.
pub fn bars_for(dbm: f32) -> u8 {
    match dbm {
        d if d >= -55.0 => 4,
        d if d >= -65.0 => 3,
        d if d >= -75.0 => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_turns_into_the_bars_people_expect() {
        assert_eq!(bars_for(-30.0), 4, "next to the router");
        assert_eq!(bars_for(-60.0), 3);
        assert_eq!(bars_for(-70.0), 2);
        assert_eq!(bars_for(-90.0), 1, "a network you can see but not use");
        // The boundaries belong to the better side.
        assert_eq!(bars_for(-55.0), 4);
        assert_eq!(bars_for(-65.0), 3);
    }

    #[test]
    fn the_connected_network_is_the_one_marked_connected() {
        let wifi = Wifi {
            available: true,
            powered: true,
            networks: vec![
                AccessPoint {
                    id: "/net/connman/iwd/0/1/aaa".into(),
                    name: "Elsewhere".into(),
                    bars: 2,
                    security: Security::Passphrase,
                    known: false,
                    connected: false,
                },
                AccessPoint {
                    id: "/net/connman/iwd/0/1/bbb".into(),
                    name: "Home".into(),
                    bars: 4,
                    security: Security::Passphrase,
                    known: true,
                    connected: true,
                },
            ],
            ..Wifi::default()
        };
        assert_eq!(wifi.connected().map(|n| n.name.as_str()), Some("Home"));
        assert_eq!(wifi.network(0).map(|n| n.name.as_str()), Some("Elsewhere"));
        assert_eq!(wifi.network(9), None);
        assert_eq!(Wifi::default().connected(), None);
    }

    #[test]
    fn the_backend_setting_reads_the_names_a_person_would_write() {
        #[derive(serde::Deserialize)]
        struct Holder {
            backend: Backend,
        }
        let read = |text: &str| toml::from_str::<Holder>(text).map(|h| h.backend);
        assert_eq!(read("backend = \"iwd\"").unwrap(), Backend::Iwd);
        assert_eq!(read("backend = \"auto\"").unwrap(), Backend::Auto);
        assert_eq!(read("backend = \"none\"").unwrap(), Backend::None);
        assert!(read("backend = \"networkmanager\"").is_err());
    }
}
