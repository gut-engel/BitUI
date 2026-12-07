//! The iwd backend: `net.connman.iwd` on the system bus.
//!
//! iwd's object model, as far as BitUI needs it:
//!
//! ```text
//! /net/connman/iwd/0/3          Device, Station
//! /net/connman/iwd/0/3/48656../psk   Network
//! ```
//!
//! A *device* is a wireless card and carries `Powered`. A *station* is that
//! card acting as a client, and answers `GetOrderedNetworks`, which is the
//! list the menu shows — already sorted by iwd, strongest first. A *network*
//! is an SSID the station can see, and `Connect` joins it.
//!
//! # Passwords
//!
//! Joining a network BitUI has never joined needs a passphrase, and iwd asks
//! for one by calling back into a registered *agent*. The compositor
//! deliberately does not register one: a passphrase field belongs in
//! Settings, which is a separate process with a text field in it, and an
//! agent registered by the compositor would mean typing a password into a
//! surface drawn by the window manager. Until then, joining an unknown
//! network reports what is needed rather than hanging.
//!
//! # Permissions
//!
//! iwd's D-Bus policy only lets `root`, `wheel` and `network` talk to it. A
//! user outside those groups gets `Access denied` on every call, which this
//! module reports once, in words that say what to do about it, rather than
//! retrying silently for the length of the session.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use smithay::reexports::calloop::channel::Sender;
use zbus::blocking::{Connection, Proxy};
use zvariant::{OwnedObjectPath, OwnedValue};

use super::{bars_for, AccessPoint, Command, Security, Wifi};

const SERVICE: &str = "net.connman.iwd";
const STATION: &str = "net.connman.iwd.Station";
const DEVICE: &str = "net.connman.iwd.Device";
const NETWORK: &str = "net.connman.iwd.Network";

/// How often the list is refreshed while nothing is happening.
///
/// Scanning is the expensive part and is only asked for when a menu is
/// opened; this is the much cheaper "what does iwd think now" poll, which
/// is what catches a connection coming up or dropping.
const POLL: Duration = Duration::from_secs(4);

/// How long to wait before looking for iwd again after not finding it.
const RETRY: Duration = Duration::from_secs(15);

/// Run the backend until the compositor drops its end of the channel.
pub fn run(snapshots: Sender<Wifi>, orders: mpsc::Receiver<Command>, required: bool) {
    let connection = match Connection::system() {
        Ok(connection) => connection,
        Err(error) => {
            tracing::info!(%error, "no system bus, so no Wi-Fi menu");
            let _ = snapshots.send(Wifi::default());
            return;
        }
    };

    let mut last: Option<Wifi> = None;
    let mut announced_missing = false;

    loop {
        let wifi = match read(&connection) {
            Ok(wifi) => {
                announced_missing = false;
                wifi
            }
            Err(error) => {
                // Not finding iwd is ordinary on a machine that uses
                // something else; being refused by it is not, and the fix
                // is a group membership the user has to make themselves.
                if !announced_missing {
                    announced_missing = true;
                    if is_denied(&error) {
                        tracing::warn!(
                            "iwd refused BitUI: this user is not in the `network` \
                             group. `sudo usermod -aG network $USER`, then log in \
                             again, and the Wi-Fi menu will work."
                        );
                    } else if required {
                        tracing::warn!(%error, "the configured Wi-Fi backend (iwd) is not answering");
                    } else {
                        tracing::info!(%error, "no iwd on the system bus; the Wi-Fi menu will be empty");
                    }
                }
                Wifi {
                    message: Some(friendly(&error)),
                    ..Wifi::default()
                }
            }
        };

        if last.as_ref() != Some(&wifi) {
            if snapshots.send(wifi.clone()).is_err() {
                return; // the compositor has gone
            }
            last = Some(wifi.clone());
        }

        let wait = if wifi.available { POLL } else { RETRY };
        match orders.recv_timeout(wait) {
            Ok(command) => {
                if let Err(error) = act(&connection, &command) {
                    tracing::warn!(?command, %error, "the Wi-Fi command failed");
                    let failed = Wifi {
                        message: Some(friendly(&error)),
                        ..wifi.clone()
                    };
                    let _ = snapshots.send(failed.clone());
                    last = Some(failed);
                }
                // Whatever it was, the picture has probably changed: fall
                // through to a read rather than waiting out the poll.
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Everything the menu shows, in one pass over iwd's objects.
fn read(connection: &Connection) -> Result<Wifi, String> {
    let objects = managed_objects(connection)?;

    // The first station is the one BitUI shows. A machine with two wireless
    // cards is rare enough that picking the first is better than a menu
    // that asks which card you meant before it will show you a network.
    let Some((path, interfaces)) = objects
        .iter()
        .find(|(_, interfaces)| interfaces.contains_key(STATION))
    else {
        return Ok(Wifi::default());
    };

    let powered = interfaces
        .get(DEVICE)
        .and_then(|device| device.get("Powered"))
        .and_then(|powered| bool::try_from(powered.clone()).ok())
        .unwrap_or(false);
    let state = interfaces
        .get(STATION)
        .and_then(|station| station.get("State"))
        .and_then(|state| String::try_from(state.clone()).ok())
        .unwrap_or_default();
    let scanning = interfaces
        .get(STATION)
        .and_then(|station| station.get("Scanning"))
        .and_then(|scanning| bool::try_from(scanning.clone()).ok())
        .unwrap_or(false);

    let mut networks = Vec::new();
    if powered {
        let station = proxy(connection, path.as_str(), STATION)?;
        let ordered: Vec<(OwnedObjectPath, i16)> = station
            .call("GetOrderedNetworks", &())
            .map_err(|error| error.to_string())?;
        for (network_path, signal) in ordered {
            // iwd reports signal in hundredths of a dBm.
            let dbm = signal as f32 / 100.0;
            let properties = objects.get(&network_path).and_then(|i| i.get(NETWORK));
            let (name, kind, connected, known) = match properties {
                Some(properties) => (
                    properties
                        .get("Name")
                        .and_then(|name| String::try_from(name.clone()).ok())
                        .unwrap_or_default(),
                    properties
                        .get("Type")
                        .and_then(|kind| String::try_from(kind.clone()).ok())
                        .unwrap_or_default(),
                    properties
                        .get("Connected")
                        .and_then(|connected| bool::try_from(connected.clone()).ok())
                        .unwrap_or(false),
                    properties.contains_key("KnownNetwork"),
                ),
                None => continue,
            };
            if name.is_empty() {
                continue; // a hidden network: nothing to put in a menu
            }
            networks.push(AccessPoint {
                id: network_path.as_str().to_owned(),
                name,
                bars: bars_for(dbm),
                security: security_for(&kind),
                known,
                connected,
            });
        }
    }

    // iwd already orders by signal; this only lifts the connected network
    // to the top, where every Wi-Fi menu puts it.
    networks.sort_by_key(|network| !network.connected);

    Ok(Wifi {
        available: true,
        powered,
        scanning: scanning || state == "connecting",
        networks,
        message: None,
    })
}

fn act(connection: &Connection, command: &Command) -> Result<(), String> {
    match command {
        Command::Scan => {
            let Some(station) = first_station(connection)? else {
                return Ok(());
            };
            let proxy = proxy(connection, &station, STATION)?;
            // "Already scanning" is not a failure worth showing anybody.
            match proxy.call::<_, _, ()>("Scan", &()) {
                Ok(()) => Ok(()),
                Err(error) if error.to_string().contains("InProgress") => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }
        Command::Disconnect => {
            let Some(station) = first_station(connection)? else {
                return Ok(());
            };
            proxy(connection, &station, STATION)?
                .call::<_, _, ()>("Disconnect", &())
                .map_err(|error| error.to_string())
        }
        Command::Connect(id) => proxy(connection, id, NETWORK)?
            .call::<_, _, ()>("Connect", &())
            .map_err(|error| error.to_string()),
        Command::SetPowered(on) => {
            let Some(station) = first_station(connection)? else {
                return Ok(());
            };
            proxy(connection, &station, DEVICE)?
                .set_property("Powered", *on)
                .map_err(|error| error.to_string())
        }
    }
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn managed_objects(connection: &Connection) -> Result<Objects, String> {
    let proxy = Proxy::new(
        connection,
        SERVICE,
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .map_err(|error| error.to_string())?;
    proxy
        .call("GetManagedObjects", &())
        .map_err(|error| error.to_string())
}

fn first_station(connection: &Connection) -> Result<Option<String>, String> {
    Ok(managed_objects(connection)?
        .into_iter()
        .find(|(_, interfaces)| interfaces.contains_key(STATION))
        .map(|(path, _)| path.as_str().to_owned()))
}

fn proxy<'a>(
    connection: &'a Connection,
    path: &str,
    interface: &'static str,
) -> Result<Proxy<'a>, String> {
    Proxy::new(connection, SERVICE, path.to_owned(), interface).map_err(|error| error.to_string())
}

/// iwd's `Type` property, as the menu thinks of it.
pub fn security_for(kind: &str) -> Security {
    match kind {
        "open" => Security::Open,
        "psk" => Security::Passphrase,
        // "8021x", and anything iwd grows later: treat it as the one that
        // BitUI cannot join on its own, which is the safe way round.
        _ => Security::Enterprise,
    }
}

/// Did iwd refuse us outright?
///
/// D-Bus spells this several ways depending on which end refused — the bus
/// policy, or iwd itself — and the fix is the same for all of them.
pub fn is_denied(error: &str) -> bool {
    error.contains("AccessDenied")
        || error.contains("Access denied")
        || error.contains("not authorized")
        || error.contains("not allowed")
}

/// A D-Bus error, in words that say what to do.
pub fn friendly(error: &str) -> String {
    if is_denied(error) {
        "Not allowed to talk to iwd — add this user to the `network` group".to_owned()
    } else if error.contains("ServiceUnknown") || error.contains("was not provided") {
        "No Wi-Fi service is running (iwd).".to_owned()
    } else if error.contains("NoAgent") || error.contains("not registered") {
        "That network needs a password. Open Network settings to join it.".to_owned()
    } else if error.contains("Failed") {
        "Could not join that network.".to_owned()
    } else {
        error.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iwds_network_types_map_to_what_the_menu_asks_about() {
        assert_eq!(security_for("open"), Security::Open);
        assert_eq!(security_for("psk"), Security::Passphrase);
        assert_eq!(security_for("8021x"), Security::Enterprise);
        // Anything new is treated as the kind BitUI cannot join by itself,
        // which fails safely rather than pretending.
        assert_eq!(security_for("something-new"), Security::Enterprise);
    }

    #[test]
    fn errors_come_out_as_something_a_person_can_act_on() {
        // The two ways the bus actually words it, which are not the same.
        for text in [
            "org.freedesktop.DBus.Error.AccessDenied: Access denied",
            "org.freedesktop.DBus.Error.AccessDenied: Sender is not authorized to send message",
        ] {
            let denied = friendly(text);
            assert!(denied.contains("`network` group"), "{denied}");
        }
        assert!(friendly("net.connman.iwd.NoAgent").contains("password"));
        assert!(friendly(
            "org.freedesktop.DBus.Error.ServiceUnknown: The name net.connman.iwd was not provided"
        )
        .contains("Wi-Fi service"));
        // Anything unrecognised is passed through rather than swallowed:
        // a strange error on screen beats a reassuring lie.
        assert_eq!(friendly("something odd"), "something odd");
    }
}
