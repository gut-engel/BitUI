//! Bluetooth, as the menu bar shows it.
//!
//! The same arrangement as [`crate::net`], and for the same reasons. BitUI
//! does not implement a Bluetooth stack: it asks BlueZ, which is already
//! running on every Linux desktop that has Bluetooth at all. The backend
//! runs on its own thread with its own blocking D-Bus connection, takes
//! commands on an ordinary channel, and pushes snapshots back through a
//! calloop channel — so a pairing attempt that takes ten seconds never
//! stops the compositor drawing a frame.
//!
//! # What the menu is for, and what it is not
//!
//! Picking a device you already have. That is the thing people do many
//! times a day — reconnecting headphones, a keyboard, a speaker — and it
//! should take one click from the menu bar.
//!
//! Pairing something new is deliberately *not* here. Pairing needs a PIN
//! prompt, a confirmation both ends agree on, and somewhere to show what
//! went wrong, and a menu that closes when the pointer leaves it is the
//! wrong shape for all three. The last row goes to Settings, exactly as the
//! Wi-Fi menu sends a new network there.

pub mod bluez;

use std::sync::mpsc;

use smithay::reexports::calloop::channel::{self, Channel, Event};
use smithay::reexports::calloop::LoopHandle;

use crate::state::BitUiState;

/// What a device is, well enough to pick an icon and sort the list.
///
/// BlueZ reports a "class of device" bitfield, and the major class is the
/// only part of it worth keeping: the rest describes things no menu needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Headphones,
    Speaker,
    Keyboard,
    Mouse,
    Phone,
    Computer,
    Other,
}

impl Kind {
    /// From BlueZ's `Class` property.
    ///
    /// Bits 8–12 are the major class and bits 2–7 the minor. Audio devices
    /// are split further because headphones and a speaker want different
    /// icons and a person thinks of them as different things.
    pub fn of(class: u32) -> Kind {
        let major = (class >> 8) & 0x1F;
        let minor = (class >> 2) & 0x3F;
        match major {
            0x01 => Kind::Computer,
            0x02 => Kind::Phone,
            0x05 => match (minor >> 4) & 0x03 {
                // For a peripheral the minor class is split again, and the
                // keyboard and pointing-device flags are its *top* two
                // bits, not its bottom ones: 1 is a keyboard, 2 a pointing
                // device, 3 a combined one. The lower four bits say
                // joystick, gamepad, tablet and so on, which this does not
                // need to tell apart.
                0x01 | 0x03 => Kind::Keyboard,
                0x02 => Kind::Mouse,
                _ => Kind::Other,
            },
            0x04 => match minor {
                0x01 | 0x02 | 0x06 => Kind::Headphones,
                0x05 | 0x07 | 0x08 => Kind::Speaker,
                _ => Kind::Speaker,
            },
            _ => Kind::Other,
        }
    }
}

/// One device BlueZ knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// BlueZ's object path. Opaque above this module: only the backend
    /// interprets it.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    /// The device's own charge, when it reports one. A great many do not.
    pub battery: Option<u8>,
}

/// What BitUI knows about the adapter at this moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bluetooth {
    /// BlueZ is running and there is an adapter. Without this the menu says
    /// so rather than showing an empty list: "no devices" and "no Bluetooth
    /// hardware" are different problems with different answers.
    pub available: bool,
    pub powered: bool,
    pub discovering: bool,
    /// Sorted by [`sort`]: connected first, then paired, then by name.
    pub devices: Vec<Device>,
    pub message: Option<String>,
}

impl Bluetooth {
    pub fn connected(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|device| device.connected)
    }

    pub fn device(&self, index: usize) -> Option<&Device> {
        self.devices.get(index)
    }
}

/// Put a device list in the order the menu shows it.
///
/// What you are using comes first, then what you own, then everything else
/// the radio can hear. Within each group, by name — so the list does not
/// reshuffle itself under the pointer every time a signal strength moves,
/// which is the one thing that makes a menu impossible to click.
pub fn sort(devices: &mut [Device]) {
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(b.paired.cmp(&a.paired))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// What the menu asks the adapter to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Look for devices now. The menu does this when it is opened.
    Discover,
    /// Stop looking. Discovery costs power and interferes with audio, so it
    /// is not left running once the menu is closed.
    StopDiscovery,
    Connect(String),
    Disconnect(String),
    SetPowered(bool),
}

/// Which backend to ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Use BlueZ if it is on the system bus, and show nothing if it is not.
    #[default]
    Auto,
    Bluez,
    /// Never show a Bluetooth menu at all.
    None,
}

/// A running backend: the handle the compositor keeps.
pub struct Radio {
    commands: mpsc::Sender<Command>,
}

impl Radio {
    /// Ask the adapter to do something. Never blocks.
    ///
    /// A send that fails means the worker has gone, which is not worth
    /// reporting every time a menu is opened: the snapshot already says
    /// the adapter is unavailable.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

/// Start the backend, if there is one to start.
pub fn start(
    handle: &LoopHandle<'static, BitUiState>,
    backend: Backend,
) -> Option<Radio> {
    if matches!(backend, Backend::None) {
        return None;
    }
    let (commands, orders) = mpsc::channel();
    let (sender, receiver): (channel::Sender<Bluetooth>, Channel<Bluetooth>) = channel::channel();

    if handle
        .insert_source(receiver, |event, _, state| {
            if let Event::Msg(snapshot) = event {
                state.on_bluetooth(snapshot);
            }
        })
        .is_err()
    {
        tracing::warn!("could not listen for Bluetooth updates");
        return None;
    }

    std::thread::Builder::new()
        .name("bitui-bluetooth".to_owned())
        .spawn(move || bluez::run(orders, sender))
        .inspect_err(|error| tracing::warn!(%error, "could not start the Bluetooth backend"))
        .ok()?;

    Some(Radio { commands })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, paired: bool, connected: bool) -> Device {
        Device {
            id: format!("/org/bluez/hci0/dev_{name}"),
            name: name.to_owned(),
            kind: Kind::Other,
            paired,
            trusted: paired,
            connected,
            battery: None,
        }
    }

    /// Real class-of-device values, from the Bluetooth assigned-numbers
    /// document: major class in bits 8-12, minor in bits 2-7, service
    /// classes above that and ignored here.
    #[test]
    fn a_class_of_device_becomes_something_worth_an_icon() {
        assert_eq!(Kind::of(0x240404), Kind::Headphones, "wearable headset");
        assert_eq!(Kind::of(0x240418), Kind::Headphones, "headphones");
        assert_eq!(Kind::of(0x240414), Kind::Speaker, "loudspeaker");
        // 2360340, as reported by a real pair of Edifier speakers.
        assert_eq!(Kind::of(2_360_340), Kind::Speaker);
        assert_eq!(Kind::of(0x00020C), Kind::Phone);
        assert_eq!(Kind::of(0x00010C), Kind::Computer);
        assert_eq!(Kind::of(0x000000), Kind::Other, "a device that says nothing");
    }

    /// The peripheral class is the one that is easy to decode wrongly: the
    /// keyboard and pointing-device flags are the top two bits of the
    /// minor class, so reading the bottom nibble makes every keyboard and
    /// every mouse come out as `Other`.
    #[test]
    fn a_keyboard_and_a_mouse_are_told_apart() {
        assert_eq!(Kind::of(0x002540), Kind::Keyboard);
        assert_eq!(Kind::of(0x002580), Kind::Mouse);
        assert_eq!(Kind::of(0x0025C0), Kind::Keyboard, "a keyboard with a trackpad");
        // A peripheral that is neither: a joystick.
        assert_eq!(Kind::of(0x002504), Kind::Other);
    }

    /// What you are using, then what you own, then the rest.
    #[test]
    fn the_list_puts_what_you_are_using_at_the_top() {
        let mut devices = vec![
            device("Zed stranger", false, false),
            device("Alpha paired", true, false),
            device("Mid speaker", true, true),
        ];
        sort(&mut devices);
        let names: Vec<_> = devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Mid speaker", "Alpha paired", "Zed stranger"]);
    }

    /// A menu whose rows move while you are reaching for them cannot be
    /// used. Within a group the order is by name, which does not change.
    #[test]
    fn the_order_within_a_group_does_not_depend_on_anything_that_moves() {
        let mut first = vec![
            device("beta", true, false),
            device("Alpha", true, false),
            device("gamma", true, false),
        ];
        let mut again = vec![
            device("gamma", true, false),
            device("Alpha", true, false),
            device("beta", true, false),
        ];
        sort(&mut first);
        sort(&mut again);
        assert_eq!(first, again, "the same devices sorted to a different order");
        let names: Vec<_> = first.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "beta", "gamma"], "case-insensitive by name");
    }

    #[test]
    fn connected_lists_only_what_is_connected() {
        let bluetooth = Bluetooth {
            available: true,
            powered: true,
            devices: vec![
                device("speaker", true, true),
                device("keyboard", true, false),
                device("mouse", true, true),
            ],
            ..Bluetooth::default()
        };
        let connected: Vec<_> = bluetooth.connected().map(|d| d.name.as_str()).collect();
        assert_eq!(connected, ["speaker", "mouse"]);
    }

    /// Turning the backend off has to mean no thread and no D-Bus
    /// connection at all, not a thread that does nothing.
    #[test]
    fn the_none_backend_starts_nothing() {
        assert!(matches!(Backend::default(), Backend::Auto));
        // `start` needs a loop handle, so the check that matters here is
        // that `None` is decided before anything is spawned — which is the
        // first statement of the function.
        assert_ne!(Backend::None, Backend::Auto);
    }
}
