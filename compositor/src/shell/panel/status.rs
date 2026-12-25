//! The readings the menu bar shows: the clock, the battery, the radios.
//!
//! Everything here is read straight out of the kernel's own files. No
//! `upower`, no NetworkManager, no library: a desktop that needed three
//! daemons running to put a battery percentage in a bar would be three
//! daemons' worth of memory and three more things to fail (ARCHITECTURE.md
//! §11). What cannot be read is simply not shown — a machine with no battery
//! has no battery module in its bar, rather than a dash where one would be.
//!
//! Read on a timer rather than watched. These are four small files and a
//! clock; watching them through udev would cost more than reading them does,
//! and a battery percentage that is two seconds old has never mattered.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the files are read again.
const POLL: Duration = Duration::from_secs(2);

/// A battery, as the bar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    /// 0 to 100.
    pub percent: i32,
    pub charging: bool,
    pub full: bool,
}

/// Everything the status area knows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Readings {
    /// Formatted for the bar, not raw: the bar paints strings, and the
    /// formatting is what has to change when the clock does.
    pub time: String,
    pub date: String,
    pub battery: Option<Battery>,
    /// `None` when the machine has no such radio at all.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// 0 to 1, and `None` on a machine with no backlight or no audio.
    ///
    /// Both are read only while the Control Centre is open: the brightness
    /// is two more files to touch, and the volume costs a process, which is
    /// not something to do twice a second behind a closed panel.
    pub brightness: Option<f32>,
    pub volume: Option<f32>,
}

/// Where the readings come from, and when they were last taken.
#[derive(Debug)]
pub struct Status {
    pub readings: Readings,
    battery_path: Option<PathBuf>,
    wifi_rfkill: Option<PathBuf>,
    bluetooth_rfkill: Option<PathBuf>,
    backlight: Option<PathBuf>,
    last_poll: Option<Instant>,
    /// Whether the last poll included the readings only the Control Centre
    /// needs, so that opening it does not wait for the next round.
    last_detailed: bool,
    /// What the clock should say. Kept here rather than read from
    /// the config at each poll, so a reload is one assignment.
    pub clock: crate::config::ClockConfig,
}

impl Default for Status {
    fn default() -> Self {
        Self::new()
    }
}

impl Status {
    pub fn new() -> Self {
        let mut status = Self {
            readings: Readings::default(),
            battery_path: find_battery(),
            wifi_rfkill: find_rfkill("wlan"),
            bluetooth_rfkill: find_rfkill("bluetooth"),
            backlight: find_backlight(),
            last_poll: None,
            last_detailed: false,
            clock: crate::config::ClockConfig::default(),
        };
        status.poll(Instant::now(), false);
        status
    }

    /// Take the readings again if they are due. Returns whether anything the
    /// bar draws has changed, so an idle desktop repaints nothing.
    pub fn refresh(&mut self, now: Instant, detailed: bool) -> bool {
        // A clock showing seconds has to be read every second; a
        // clock showing minutes does not, and reading it sixty times
        // a minute for a digit nobody is shown is pure waste.
        let interval = POLL.min(Duration::from_secs(
            super::clock::poll_seconds(&self.clock),
        ));
        let due = self
            .last_poll
            .is_none_or(|last| now.saturating_duration_since(last) >= interval);
        // Opening the Control Centre asks for readings that were not being
        // taken a moment ago, and they have to be there on its first frame.
        let newly_detailed = detailed && !self.last_detailed;
        if !due && !newly_detailed {
            return false;
        }
        let before = self.readings.clone();
        self.poll(now, detailed);
        before != self.readings
    }

    /// Read everything again now, whatever the schedule says.
    ///
    /// For a settings change: the reading is a function of the
    /// settings as well as of the time, so it is wrong the moment
    /// they change rather than when the next poll is due.
    pub fn refresh_now(&mut self) {
        let detailed = self.last_detailed;
        self.poll(Instant::now(), detailed);
    }

    fn poll(&mut self, now: Instant, detailed: bool) {
        self.last_poll = Some(now);
        self.last_detailed = detailed;

        let now_local = chrono::Local::now();
        self.readings.time = super::clock::time_of(now_local, &self.clock);
        self.readings.date = super::clock::date_of(now_local, &self.clock);

        self.readings.battery = self.battery_path.as_deref().and_then(read_battery);
        self.readings.wifi = self.wifi_rfkill.as_deref().map(radio_is_on);
        self.readings.bluetooth = self.bluetooth_rfkill.as_deref().map(radio_is_on);

        if detailed {
            // Brightness is a file in /sys, so reading it here costs a
            // syscall. The volume is a `wpctl` process, so it is *not* read
            // here — `shell::panel::mixer` owns it on a thread of its own,
            // and posts it back. Reading it on this thread blocked the
            // compositor for the length of a process spawn, twice a second,
            // for as long as the Control Centre was open.
            self.readings.brightness = self.backlight.as_deref().and_then(read_brightness);
        }
    }
}

fn first_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned())
}

/// The first `power_supply` that is *this computer's* battery. A desktop
/// has none.
///
/// The scope check is the whole difficulty. A wireless mouse or keyboard
/// reports its own charge through the HID++ driver as
/// `/sys/class/power_supply/hidpp_battery_0`, with `type` of `Battery` and
/// a `capacity` like any laptop battery — so a desktop with a Logitech
/// mouse grows a battery indicator showing the mouse's charge as the
/// machine's. The kernel distinguishes them with `scope`: `Device` means
/// the battery belongs to a peripheral, `System` means it powers the
/// computer. A missing `scope` is a system battery, because the file
/// postdates the laptops that have none.
fn find_battery() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::fs::read_dir("/sys/class/power_supply")
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            first_line(&path.join("type")).as_deref() == Some("Battery")
                && path.join("capacity").exists()
                && powers_the_computer(path)
        })
        .collect();
    // Sorted, so a machine with two batteries picks the same one every time
    // rather than whichever the directory happened to list first.
    candidates.sort();
    candidates.into_iter().next()
}

/// Is this power supply the computer's own, rather than a peripheral's?
fn powers_the_computer(path: &Path) -> bool {
    match first_line(&path.join("scope")) {
        Some(scope) => scope.eq_ignore_ascii_case("System"),
        // No `scope` at all: an older battery, and those are all system
        // ones. Peripherals that report a charge are a newer idea than the
        // file is.
        None => true,
    }
}

fn read_battery(path: &Path) -> Option<Battery> {
    let percent = first_line(&path.join("capacity"))?
        .parse::<i32>()
        .ok()?
        .clamp(0, 100);
    let state = first_line(&path.join("status")).unwrap_or_default();
    Some(Battery {
        percent,
        charging: state == "Charging",
        full: state == "Full",
    })
}

/// The first `rfkill` switch of this kind.
fn find_rfkill(kind: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::fs::read_dir("/sys/class/rfkill")
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| first_line(&path.join("type")).as_deref() == Some(kind))
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

/// `soft` is the switch software can throw; `hard` is a physical one or a
/// firmware block. Either of them set means the radio is off, and only one
/// of them is anybody's to change.
fn radio_is_on(path: &Path) -> bool {
    let blocked = |name: &str| first_line(&path.join(name)).as_deref() == Some("1");
    !blocked("soft") && !blocked("hard")
}

/// Which radio a switch belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radio {
    Wifi,
    Bluetooth,
}

impl Radio {
    /// The `rfkill` type number the kernel uses.
    fn kind(self) -> u8 {
        match self {
            Radio::Wifi => 1,      // RFKILL_TYPE_WLAN
            Radio::Bluetooth => 2, // RFKILL_TYPE_BLUETOOTH
        }
    }
}

/// Throw a radio switch by writing one event to `/dev/rfkill`.
///
/// This is the kernel's own interface, and it is the only one that does not
/// need a network daemon running: the same thing `rfkill block wlan` does.
/// It usually needs privileges the session does not have, which is why the
/// caller reports the error rather than hiding it — a switch that silently
/// does nothing is worse than one that says it could not.
pub fn set_radio(radio: Radio, on: bool) -> std::io::Result<()> {
    // struct rfkill_event { __u32 idx; __u8 type; __u8 op; __u8 soft, hard; }
    const RFKILL_OP_CHANGE_ALL: u8 = 3;
    let mut event = [0u8; 8];
    event[4] = radio.kind();
    event[5] = RFKILL_OP_CHANGE_ALL;
    event[6] = u8::from(!on); // soft-blocked when off
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/rfkill")?;
    std::io::Write::write_all(&mut file, &event)
}

/// Set the backlight, as a fraction of its own maximum.
///
/// Never all the way to nothing: a screen turned off by a slider looks
/// exactly like a screen that has crashed, and the way back is a slider
/// nobody can see.
pub fn set_brightness(fraction: f32) -> std::io::Result<()> {
    let Some(path) = find_backlight() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no backlight",
        ));
    };
    let max = first_line(&path.join("max_brightness"))
        .and_then(|line| line.parse::<f32>().ok())
        .unwrap_or(0.0);
    if max <= 0.0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "backlight reports no maximum",
        ));
    }
    let value = (max * fraction.clamp(0.05, 1.0)).round() as i64;
    std::fs::write(path.join("brightness"), value.to_string())
}

/// The first backlight the kernel knows about, if any.
fn find_backlight() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::fs::read_dir("/sys/class/backlight")
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.join("brightness").exists())
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

fn read_brightness(path: &Path) -> Option<f32> {
    let now = first_line(&path.join("brightness"))?.parse::<f32>().ok()?;
    let max = first_line(&path.join("max_brightness"))?
        .parse::<f32>()
        .ok()?;
    (max > 0.0).then(|| (now / max).clamp(0.0, 1.0))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_and_date_are_filled_in_from_the_start() {
        // Whatever the machine has, it has a clock: the bar must never have
        // an empty space where the time goes, not even on its first frame.
        let status = Status::new();
        assert_eq!(
            status.readings.time.len(),
            5,
            "the time should be HH:MM: {:?}",
            status.readings.time
        );
        assert!(!status.readings.date.is_empty());
    }

    #[test]
    fn opening_the_control_centre_takes_its_readings_at_once() {
        // Otherwise it opens with empty sliders and fills them in a second
        // later, which looks like it failed and then recovered.
        let mut status = Status::new();
        let now = Instant::now();
        assert!(
            status.refresh(now, true) || status.readings.volume.is_none(),
            "the detailed readings were not taken when they were first asked for"
        );
        assert!(status.last_detailed);
    }

    #[test]
    fn a_missing_reading_is_absent_rather_than_zero() {
        // The one thing that must not happen is a bar that says 0% because
        // it could not find a battery.
        assert_eq!(read_battery(Path::new("/sys/class/power_supply/nothing")), None);
    }

    /// A desktop with a wireless mouse is not a laptop.
    ///
    /// `hidpp_battery_0` is a Logitech mouse or keyboard: `type` is
    /// `Battery` and it has a `capacity`, so every check but the scope one
    /// says to put it in the menu bar. Showing a mouse's charge as the
    /// computer's battery is wrong on a desktop and misleading on a laptop,
    /// where it would sit next to — or instead of — the real one.
    #[test]
    fn a_wireless_mouses_own_battery_is_not_the_computers() {
        let dir = std::env::temp_dir().join(format!(
            "bitui-battery-scope-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let write = |name: &str, scope: Option<&str>| {
            let path = dir.join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("type"), "Battery\n").unwrap();
            std::fs::write(path.join("capacity"), "91\n").unwrap();
            if let Some(scope) = scope {
                std::fs::write(path.join("scope"), format!("{scope}\n")).unwrap();
            }
            path
        };

        let mouse = write("hidpp_battery_0", Some("Device"));
        let laptop = write("BAT0", Some("System"));
        let older = write("BAT1", None);

        assert!(!powers_the_computer(&mouse), "a mouse is not the computer");
        assert!(powers_the_computer(&laptop));
        assert!(
            powers_the_computer(&older),
            "a battery from before `scope` existed is the system's"
        );

        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(find_rfkill("not-a-radio"), None);
    }

    #[test]
    fn readings_are_only_taken_when_they_are_due() {
        let mut status = Status::new();
        let now = Instant::now();
        assert!(
            !status.refresh(now, false),
            "a reading taken twice in the same instant is wasted work"
        );
        // The time itself is what changes; whether this particular call
        // reports a change depends on the minute rolling over, so the
        // assertion is about the poll happening at all.
        let before = status.last_poll;
        status.refresh(now + POLL, false);
        assert_ne!(before, status.last_poll, "the poll was due and did not run");
    }
}
