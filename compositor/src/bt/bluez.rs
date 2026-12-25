//! The BlueZ backend: `org.bluez` on the system bus.
//!
//! BlueZ's object model, as far as BitUI needs it:
//!
//! ```text
//! /org/bluez/hci0                        Adapter1
//! /org/bluez/hci0/dev_C8_24_78_26_94_D7  Device1, Battery1
//! ```
//!
//! The whole tree is read in one call to `GetManagedObjects` on the root,
//! which is both the cheapest way to do it and the only way to pick up a
//! device's `Battery1` interface at the same time as its `Device1` one.
//!
//! # Discovery is not left running
//!
//! `StartDiscovery` makes the adapter hop channels looking for devices. On
//! the 2.4GHz band that is the same airtime an audio stream is using, so
//! leaving it on crackles whatever is playing — and it costs power on a
//! laptop. BitUI starts it when the menu opens and stops it when the menu
//! closes, which is the only time the list is being looked at.
//!
//! # Pairing is not done here
//!
//! Connecting to a device BlueZ has already paired needs no interaction.
//! Pairing a new one needs an agent that can show a PIN and have it
//! confirmed, and a menu is the wrong place for that: see the module
//! documentation of [`super`]. `Connect` on an unpaired device reports what
//! happened rather than hanging on a prompt nobody can answer.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use smithay::reexports::calloop::channel::Sender;
use zbus::blocking::{Connection, Proxy};
use zvariant::{OwnedObjectPath, OwnedValue};

use super::{sort, Bluetooth, Command, Device, Kind};

const SERVICE: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";

/// How often the list is refreshed while nothing is happening.
const POLL: Duration = Duration::from_secs(4);

/// How long to wait before looking for BlueZ again after not finding it.
const RETRY: Duration = Duration::from_secs(15);

/// Everything `GetManagedObjects` returns, in the shape zbus gives it.
type Managed = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

/// Run the backend until the compositor drops its end of the channel.
pub fn run(orders: mpsc::Receiver<Command>, snapshots: Sender<Bluetooth>) {
    let connection = match Connection::system() {
        Ok(connection) => connection,
        Err(error) => {
            tracing::info!(%error, "no system bus, so no Bluetooth menu");
            let _ = snapshots.send(Bluetooth::default());
            return;
        }
    };

    let mut last: Option<Bluetooth> = None;
    let mut announced_missing = false;

    loop {
        let state = match read(&connection) {
            Ok(state) => {
                announced_missing = false;
                state
            }
            Err(error) => {
                // A machine with no Bluetooth hardware is ordinary and not
                // worth a warning every four seconds; being refused by
                // BlueZ is worth saying once.
                let refused = error.to_string().contains("AccessDenied");
                if !announced_missing {
                    announced_missing = true;
                    if refused {
                        tracing::warn!(%error, "BlueZ refused us; the Bluetooth menu will be empty");
                    } else {
                        tracing::debug!(%error, "no BlueZ adapter");
                    }
                }
                Bluetooth {
                    available: false,
                    message: refused.then(|| {
                        "BlueZ will not talk to this user. Add your user to the \
                         `lp` group, or whichever group `bluetooth.conf` allows."
                            .to_owned()
                    }),
                    ..Bluetooth::default()
                }
            }
        };

        if last.as_ref() != Some(&state) {
            tracing::debug!(
                available = state.available,
                powered = state.powered,
                devices = state.devices.len(),
                connected = state.connected().count(),
                "Bluetooth"
            );
            if snapshots.send(state.clone()).is_err() {
                return;
            }
            last = Some(state);
        }

        let wait = if last.as_ref().is_some_and(|state| state.available) {
            POLL
        } else {
            RETRY
        };
        match orders.recv_timeout(wait) {
            Ok(command) => {
                act(&connection, &command);
                // Act, then read straight back: waiting a whole poll to
                // show that a device is connecting makes the menu feel
                // broken even when it is working.
                last = None;
            }
            Err(RecvTimeoutError::Timeout) => {}
            // The compositor has gone.
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Read the whole tree and turn it into a snapshot.
fn read(connection: &Connection) -> zbus::Result<Bluetooth> {
    let root = Proxy::new(
        connection,
        SERVICE,
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )?;
    let managed: Managed = root.call("GetManagedObjects", &())?;

    // The first adapter, by path, so a machine with two of them picks the
    // same one every time rather than whichever the map iterated first.
    let mut adapters: Vec<_> = managed
        .iter()
        .filter(|(_, interfaces)| interfaces.contains_key(ADAPTER))
        .collect();
    adapters.sort_by_key(|(path, _)| path.as_str().to_owned());
    let Some((adapter_path, adapter)) = adapters.first() else {
        return Ok(Bluetooth::default());
    };
    let adapter = &adapter[ADAPTER];

    let powered = boolean(adapter.get("Powered")).unwrap_or(false);
    let discovering = boolean(adapter.get("Discovering")).unwrap_or(false);

    let prefix = format!("{}/", adapter_path.as_str());
    let mut devices: Vec<Device> = managed
        .iter()
        .filter(|(path, _)| path.as_str().starts_with(&prefix))
        .filter_map(|(path, interfaces)| device(path.as_str(), interfaces))
        .collect();
    sort(&mut devices);

    Ok(Bluetooth {
        available: true,
        powered,
        discovering,
        devices,
        message: None,
    })
}

/// One device, from its interfaces.
fn device(path: &str, interfaces: &HashMap<String, HashMap<String, OwnedValue>>) -> Option<Device> {
    let properties = interfaces.get(DEVICE)?;

    // A device with no name at all is one the radio has heard but learned
    // nothing about. Its address is not a name, and a menu full of
    // hex is a menu nobody can use — but it is better than a blank row, so
    // the address is the fallback rather than a reason to drop it.
    let name = text(properties.get("Alias"))
        .or_else(|| text(properties.get("Name")))
        .or_else(|| text(properties.get("Address")))?;

    Some(Device {
        id: path.to_owned(),
        name,
        kind: number(properties.get("Class")).map(Kind::of).unwrap_or(Kind::Other),
        paired: boolean(properties.get("Paired")).unwrap_or(false),
        trusted: boolean(properties.get("Trusted")).unwrap_or(false),
        connected: boolean(properties.get("Connected")).unwrap_or(false),
        battery: interfaces
            .get(BATTERY)
            .and_then(|battery| number(battery.get("Percentage")))
            .map(|percent| percent.min(100) as u8),
    })
}

/// Carry out one command.
fn act(connection: &Connection, command: &Command) {
    let result = match command {
        Command::Discover => adapter_call(connection, "StartDiscovery"),
        Command::StopDiscovery => adapter_call(connection, "StopDiscovery"),
        Command::SetPowered(on) => set_powered(connection, *on),
        Command::Connect(path) => device_call(connection, path, "Connect"),
        Command::Disconnect(path) => device_call(connection, path, "Disconnect"),
    };
    if let Err(error) = result {
        // Reported rather than retried: a device that is out of range
        // fails the same way however many times it is asked.
        tracing::info!(?command, %error, "the Bluetooth command did not work");
    }
}

fn adapter_path(connection: &Connection) -> zbus::Result<String> {
    let root = Proxy::new(
        connection,
        SERVICE,
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )?;
    let managed: Managed = root.call("GetManagedObjects", &())?;
    let mut adapters: Vec<String> = managed
        .iter()
        .filter(|(_, interfaces)| interfaces.contains_key(ADAPTER))
        .map(|(path, _)| path.as_str().to_owned())
        .collect();
    adapters.sort();
    adapters
        .into_iter()
        .next()
        .ok_or_else(|| zbus::Error::Failure("no Bluetooth adapter".to_owned()))
}

fn adapter_call(connection: &Connection, method: &str) -> zbus::Result<()> {
    let path = adapter_path(connection)?;
    let proxy = Proxy::new(connection, SERVICE, path.as_str(), ADAPTER)?;
    proxy.call::<_, _, ()>(method, &())?;
    Ok(())
}

fn set_powered(connection: &Connection, on: bool) -> zbus::Result<()> {
    let path = adapter_path(connection)?;
    let proxy = Proxy::new(connection, SERVICE, path.as_str(), ADAPTER)?;
    proxy.set_property("Powered", on)?;
    Ok(())
}

fn device_call(connection: &Connection, path: &str, method: &str) -> zbus::Result<()> {
    let proxy = Proxy::new(connection, SERVICE, path, DEVICE)?;
    proxy.call::<_, _, ()>(method, &())?;
    Ok(())
}

// D-Bus gives everything back as a variant, and a property that is missing
// is not an error — plenty of them are optional. These three turn "maybe a
// variant of roughly this type" into "a value, or not".

fn boolean(value: Option<&OwnedValue>) -> Option<bool> {
    bool::try_from(value?.try_clone().ok()?).ok()
}

fn text(value: Option<&OwnedValue>) -> Option<String> {
    let text = String::try_from(value?.try_clone().ok()?).ok()?;
    (!text.trim().is_empty()).then_some(text)
}

fn number(value: Option<&OwnedValue>) -> Option<u32> {
    let value = value?.try_clone().ok()?;
    // BlueZ gives `Class` as a uint32 and `Percentage` as a byte.
    u32::try_from(&value)
        .ok()
        .or_else(|| u8::try_from(&value).ok().map(u32::from))
        .or_else(|| u16::try_from(&value).ok().map(u32::from))
}
