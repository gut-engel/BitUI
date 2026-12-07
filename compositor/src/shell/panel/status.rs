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
        };
        status.poll(Instant::now(), false);
        status
    }

    /// Take the readings again if they are due. Returns whether anything the
    /// bar draws has changed, so an idle desktop repaints nothing.
    pub fn refresh(&mut self, now: Instant, detailed: bool) -> bool {
        let due = self
            .last_poll
            .is_none_or(|last| now.saturating_duration_since(last) >= POLL);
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

    fn poll(&mut self, now: Instant, detailed: bool) {
        self.last_poll = Some(now);
        self.last_detailed = detailed;

        let clock = chrono::Local::now();
        self.readings.time = clock.format("%H:%M").to_string();
        self.readings.date = clock.format("%a %-d %b").to_string();

        self.readings.battery = self.battery_path.as_deref().and_then(read_battery);
        self.readings.wifi = self.wifi_rfkill.as_deref().map(radio_is_on);
        self.readings.bluetooth = self.bluetooth_rfkill.as_deref().map(radio_is_on);

        if detailed {
            self.readings.brightness = self.backlight.as_deref().and_then(read_brightness);
            self.readings.volume = read_volume();
        }
    }
}

fn first_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned())
}

/// The first `power_supply` that is a battery. A desktop has none.
fn find_battery() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::fs::read_dir("/sys/class/power_supply")
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            first_line(&path.join("type")).as_deref() == Some("Battery")
                && path.join("capacity").exists()
        })
        .collect();
    // Sorted, so a machine with two batteries picks the same one every time
    // rather than whichever the directory happened to list first.
    candidates.sort();
    candidates.into_iter().next()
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

/// Set the volume through WirePlumber, which is what owns it.
pub fn set_volume(fraction: f32) -> std::io::Result<()> {
    let value = format!("{:.2}", fraction.clamp(0.0, 1.0));
    std::process::Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &value])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|_| ())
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

/// What the default sink is set to, through WirePlumber's own tool.
///
/// A process per reading, which is why this is only done while the Control
/// Centre is open. Talking to PipeWire directly would mean linking its
/// client library into the compositor for one number.
fn read_volume() -> Option<f32> {
    let out = std::process::Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    parse_volume(&text)
}

/// `wpctl` prints "Volume: 0.42", and "Volume: 0.42 [MUTED]" when muted.
fn parse_volume(text: &str) -> Option<f32> {
    // The first word has to be the label: `wpctl` prints other things too,
    // and "Node 51 not found" read as a number is a volume of 5100%.
    let mut words = text.split_whitespace();
    if words.next()? != "Volume:" {
        return None;
    }
    let volume = words.next()?.parse::<f32>().ok()?;
    Some(volume.clamp(0.0, 1.0))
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
    fn a_volume_is_read_out_of_what_wpctl_prints() {
        assert_eq!(parse_volume("Volume: 0.42\n"), Some(0.42));
        assert_eq!(parse_volume("Volume: 0.35 [MUTED]\n"), Some(0.35));
        // Anything else is no reading at all, rather than a guess.
        assert_eq!(parse_volume(""), None);
        assert_eq!(parse_volume("Node 51 not found\n"), None);
    }

    #[test]
    fn a_missing_reading_is_absent_rather_than_zero() {
        // The one thing that must not happen is a bar that says 0% because
        // it could not find a battery.
        assert_eq!(read_battery(Path::new("/sys/class/power_supply/nothing")), None);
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
