//! What the menu bar's clock says.
//!
//! Kept apart from the panel that draws it, and from the system
//! clock, so the choices can be checked against a known instant
//! rather than against whatever time the tests happen to run at.
//!
//! Only the shape of the reading is decided here. Where it goes and
//! how it is drawn belong to [`super::paint`].

use chrono::{DateTime, Local};

use crate::config::ClockConfig;

/// The strftime pattern for the time, given the settings.
///
/// Twelve-hour time carries am/pm, because "1:05" alone is ambiguous
/// in a way "13:05" is not, and a bar that has room for the hour has
/// room for two more characters.
pub fn time_pattern(config: &ClockConfig) -> String {
    let mut pattern = String::new();
    if config.twenty_four_hour {
        pattern.push_str(if config.show_seconds {
            "%H:%M:%S"
        } else {
            "%H:%M"
        });
    } else {
        pattern.push_str(if config.show_seconds {
            "%-I:%M:%S"
        } else {
            "%-I:%M"
        });
        pattern.push_str(" %p");
    }
    pattern
}

/// The strftime pattern for the date, or nothing when it is off.
pub fn date_pattern(config: &ClockConfig) -> Option<&'static str> {
    if !config.show_date {
        return None;
    }
    Some(if config.show_weekday {
        "%a %-d %b"
    } else {
        "%-d %b"
    })
}

/// The time as the bar should show it.
pub fn time_of(at: DateTime<Local>, config: &ClockConfig) -> String {
    // chrono renders %p as "AM"/"PM"; a bar reads better in the
    // lower case every other desktop uses.
    let shown = at.format(&time_pattern(config)).to_string();
    if config.twenty_four_hour {
        shown
    } else {
        shown.replace("AM", "am").replace("PM", "pm")
    }
}

/// The date and the time, as one piece of text for the bar.
///
/// Two spaces between them rather than one: a single space reads as a
/// date and time that have run together, and a separator character
/// would be one more thing to look at in a bar that is meant to be
/// quiet. Just the time when the date is off.
pub fn bar_text(date: &str, time: &str) -> String {
    if date.is_empty() {
        return time.to_owned();
    }
    format!("{date}  {time}")
}

/// The date as the bar should show it, or nothing when it is off.
pub fn date_of(at: DateTime<Local>, config: &ClockConfig) -> String {
    match date_pattern(config) {
        Some(pattern) => at.format(pattern).to_string(),
        None => String::new(),
    }
}

/// How often the clock has to be read for its own reading to be right.
///
/// Showing seconds means every second; otherwise every ten is plenty
/// and costs a tenth as much. The bar is redrawn only when the
/// reading actually changes, so a slow poll is not a stale clock.
pub fn poll_seconds(config: &ClockConfig) -> u64 {
    if config.show_seconds {
        1
    } else {
        10
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// An afternoon, so twelve-hour time has something to convert.
    fn afternoon() -> DateTime<Local> {
        Local.with_ymd_and_hms(2024, 3, 9, 13, 5, 7).unwrap()
    }

    /// Just past midnight, where twelve-hour time most often goes
    /// wrong: the hour is 0, and "0:05 am" is not a time anybody
    /// writes.
    fn after_midnight() -> DateTime<Local> {
        Local.with_ymd_and_hms(2024, 3, 9, 0, 5, 7).unwrap()
    }

    fn config() -> ClockConfig {
        ClockConfig::default()
    }

    #[test]
    fn the_default_is_a_plain_twenty_four_hour_clock() {
        let config = config();
        assert!(config.twenty_four_hour);
        assert!(!config.show_seconds);
        assert_eq!(time_of(afternoon(), &config), "13:05");
    }

    #[test]
    fn twelve_hour_time_says_which_half_of_the_day_it_is() {
        let config = ClockConfig {
            twenty_four_hour: false,
            ..config()
        };
        assert_eq!(time_of(afternoon(), &config), "1:05 pm");
        // Midnight is twelve, not zero.
        assert_eq!(time_of(after_midnight(), &config), "12:05 am");
    }

    #[test]
    fn seconds_appear_only_when_they_are_asked_for() {
        let mut config = config();
        assert_eq!(time_of(afternoon(), &config), "13:05");
        config.show_seconds = true;
        assert_eq!(time_of(afternoon(), &config), "13:05:07");

        config.twenty_four_hour = false;
        assert_eq!(time_of(afternoon(), &config), "1:05:07 pm");
    }

    #[test]
    fn the_bar_shows_the_date_beside_the_time() {
        assert_eq!(bar_text("Sat 9 Mar", "14:32"), "Sat 9 Mar  14:32");
    }

    #[test]
    fn with_the_date_off_the_bar_shows_the_time_alone() {
        assert_eq!(
            bar_text("", "14:32"),
            "14:32",
            "and no stray spaces where the date would have been"
        );
    }

    #[test]
    fn the_date_can_be_turned_off_and_shortened() {
        let mut config = config();
        assert_eq!(date_of(afternoon(), &config), "Sat 9 Mar");

        config.show_weekday = false;
        assert_eq!(date_of(afternoon(), &config), "9 Mar");

        config.show_date = false;
        assert_eq!(date_of(afternoon(), &config), "");
        assert_eq!(date_pattern(&config), None);
    }

    /// A clock without seconds is read a tenth as often. It is still
    /// right, because the bar redraws on a change of reading rather
    /// than on a poll.
    #[test]
    fn showing_seconds_is_what_makes_the_clock_poll_every_second() {
        assert_eq!(poll_seconds(&config()), 10);
        assert_eq!(
            poll_seconds(&ClockConfig {
                show_seconds: true,
                ..config()
            }),
            1
        );
    }

}
