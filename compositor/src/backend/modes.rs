//! Choosing which mode to drive a screen at.
//!
//! Kept apart from the DRM code and free of any DRM type, because the
//! rule is a judgement about what a person wants from their monitor
//! rather than anything about the hardware, and a judgement is worth
//! testing.
//!
//! The rule, in order of precedence:
//!
//! 1. **The panel's native resolution**, which is the one the display
//!    flags as preferred. Nothing below ever changes this.
//! 2. **The fastest refresh rate offered at that resolution.**
//! 3. **Unless the configuration names a rate**, in which case the
//!    closest rate to it *at that same resolution* wins — and if the
//!    screen offers nothing near it, the fastest is used and the
//!    mismatch is logged rather than passed over.
//!
//! Resolution outranks rate deliberately. A smaller mode can often go
//! faster, and taking it would mean running a panel below its own
//! resolution — a soft picture on precisely the hardware where
//! sharpness is most obvious. Speed is not worth that trade, and
//! nobody who buys a fast monitor wants it driven at the wrong size.
//!
//! BitUI used to take the mode the display flags as preferred and stop
//! there. That is right about the resolution and usually wrong about
//! the rate: a high-refresh monitor commonly flags its native
//! resolution at a slow rate and lists the fast ones separately, so a
//! compositor that believes the flag drives the screen at a fraction
//! of what it can do, and the whole desktop feels like it.
//!
//! The resolution still comes from the flag rather than from "largest",
//! because the largest mode can be an interpolated one the panel
//! scales — a soft picture on precisely the hardware where sharpness
//! is most obvious.

/// One mode a connector offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub width: i32,
    pub height: i32,
    /// Refresh in millihertz, as DRM counts it: 180 Hz is 180_000.
    pub refresh: i32,
    /// Whether the display flags this one as preferred.
    pub preferred: bool,
}

impl Candidate {
    fn pixels(&self) -> i64 {
        self.width as i64 * self.height as i64
    }
}

/// How close a rate has to be to count as the one that was asked for,
/// in millihertz. Panels report 59.94 when they mean 60 and 143.98
/// when they mean 144, so a request has to be met with a tolerance or
/// it is never met at all.
const TOLERANCE: i32 = 1_500;

/// Pick the mode to drive a screen at.
///
/// `wanted` is a rate from the configuration, in hertz. When it is
/// given and some mode at the chosen resolution is close to it, that
/// one wins; when nothing matches it, the fastest is used and the
/// caller is expected to say so rather than silently ignore it.
pub fn choose(modes: &[Candidate], wanted: Option<f64>) -> Option<Candidate> {
    if modes.is_empty() {
        return None;
    }

    // The resolution to run at: the flagged one, or the largest if no
    // mode is flagged.
    let (width, height) = modes
        .iter()
        .find(|mode| mode.preferred)
        .map(|mode| (mode.width, mode.height))
        .unwrap_or_else(|| {
            let largest = modes
                .iter()
                .max_by_key(|mode| (mode.pixels(), mode.refresh))
                .expect("not empty");
            (largest.width, largest.height)
        });

    let at_resolution: Vec<&Candidate> = modes
        .iter()
        .filter(|mode| mode.width == width && mode.height == height)
        .collect();
    // Can only be empty if the resolution came from nowhere, which it
    // cannot, but a fallback costs one line and a panic costs a session.
    let pool: &[&Candidate] = if at_resolution.is_empty() {
        return modes.iter().max_by_key(|mode| mode.refresh).copied();
    } else {
        &at_resolution
    };

    if let Some(wanted) = wanted {
        let wanted_mhz = millihertz(wanted);
        let asked = pool
            .iter()
            .filter(|mode| (mode.refresh - wanted_mhz).abs() <= TOLERANCE)
            // More than one within tolerance: take the closest.
            .min_by_key(|mode| (mode.refresh - wanted_mhz).abs());
        if let Some(asked) = asked {
            return Some(**asked);
        }
    }

    pool.iter().max_by_key(|mode| mode.refresh).copied().copied()
}

/// A rate in hertz as millihertz, saturating rather than wrapping: a
/// nonsense number in a config file must not become a plausible one.
fn millihertz(hertz: f64) -> i32 {
    let scaled = (hertz * 1000.0).round();
    if !scaled.is_finite() {
        return 0;
    }
    scaled.clamp(0.0, i32::MAX as f64) as i32
}

/// Whether a rate was asked for and could not be given, so the caller
/// can say which rates there are instead of failing quietly.
pub fn unmet(modes: &[Candidate], wanted: Option<f64>, chosen: &Candidate) -> bool {
    let Some(wanted) = wanted else {
        return false;
    };
    let _ = modes;
    let wanted_mhz = millihertz(wanted);
    (chosen.refresh - wanted_mhz).abs() > TOLERANCE
}

/// The rates available at a chosen mode's resolution, in hertz, for a
/// message that tells someone what they could have asked for.
pub fn rates_at(modes: &[Candidate], chosen: &Candidate) -> Vec<f64> {
    let mut rates: Vec<f64> = modes
        .iter()
        .filter(|mode| mode.width == chosen.width && mode.height == chosen.height)
        .map(|mode| (mode.refresh as f64 / 1000.0 * 100.0).round() / 100.0)
        .collect();
    rates.sort_by(|a, b| b.partial_cmp(a).expect("no NaN from an integer"));
    rates.dedup();
    rates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: i32, height: i32, hz: i32, preferred: bool) -> Candidate {
        Candidate {
            width,
            height,
            refresh: hz * 1000,
            preferred,
        }
    }

    /// A high-refresh monitor as they usually report themselves:
    /// native resolution flagged preferred at a slow rate, with the
    /// fast ones listed separately and not flagged, plus a smaller
    /// resolution that goes faster still.
    fn high_refresh() -> Vec<Candidate> {
        vec![
            mode(2560, 1440, 60, true),
            mode(2560, 1440, 120, false),
            mode(2560, 1440, 144, false),
            mode(2560, 1440, 180, false),
            mode(1920, 1080, 240, false),
            mode(1920, 1080, 60, false),
        ]
    }

    #[test]
    fn a_screen_is_driven_at_the_fastest_rate_it_offers() {
        let chosen = choose(&high_refresh(), None).expect("a mode");
        assert_eq!((chosen.width, chosen.height), (2560, 1440));
        assert_eq!(chosen.refresh, 180_000, "the fastest at the native resolution");
    }

    /// A display that flags a slow rate as preferred and lists its
    /// fast ones separately. This is the ordinary shape of a
    /// high-refresh monitor's mode list, and believing the flag is
    /// what ran such a screen at a third of its rate.
    #[test]
    fn the_fastest_rate_wins_even_when_a_slower_one_is_flagged() {
        let modes = vec![
            Candidate { width: 3840, height: 2160, refresh: 59_970, preferred: true },
            Candidate { width: 3840, height: 2160, refresh: 239_760, preferred: false },
            Candidate { width: 3840, height: 2160, refresh: 143_970, preferred: false },
            Candidate { width: 3840, height: 2160, refresh: 119_990, preferred: false },
        ];
        let chosen = choose(&modes, None).expect("a mode");
        assert_eq!((chosen.width, chosen.height), (3840, 2160));
        assert_eq!(chosen.refresh, 239_760);

        // Every rate it offers can still be asked for by the round
        // number a person would write, including the ones that report
        // themselves a hundredth of a hertz short of it.
        for (asked, expected) in [
            (240.0, 239_760),
            (144.0, 143_970),
            (120.0, 119_990),
            (60.0, 59_970),
        ] {
            let chosen = choose(&modes, Some(asked)).expect("a mode");
            assert_eq!(chosen.refresh, expected, "asked for {asked} Hz");
            assert!(!unmet(&modes, Some(asked), &chosen), "{asked} Hz should be met");
        }
    }

    #[test]
    fn the_native_resolution_wins_over_a_faster_smaller_one() {
        // 1920x1080 offers 240 Hz here. Taking it would be faster and
        // would also mean running a 1440p panel at 1080p, which is the
        // soft picture this rule exists to avoid.
        let chosen = choose(&high_refresh(), None).expect("a mode");
        assert_eq!((chosen.width, chosen.height), (2560, 1440));
    }

    #[test]
    fn a_configured_rate_never_changes_the_resolution() {
        // 240 Hz exists here, but only at a smaller resolution.
        // Asking for it must not drop the panel below its own size:
        // resolution outranks rate, including a rate asked for by
        // name. The request goes unmet and is reported instead.
        let modes = high_refresh();
        let chosen = choose(&modes, Some(240.0)).expect("a mode");
        assert_eq!(
            (chosen.width, chosen.height),
            (2560, 1440),
            "a configured rate pulled the screen off its native resolution"
        );
        assert_eq!(chosen.refresh, 180_000, "fell back to the fastest native rate");
        assert!(unmet(&modes, Some(240.0), &chosen));
    }

    #[test]
    fn a_rate_from_the_configuration_is_honoured() {
        let chosen = choose(&high_refresh(), Some(120.0)).expect("a mode");
        assert_eq!(chosen.refresh, 120_000);
        assert!(!unmet(&high_refresh(), Some(120.0), &chosen));
    }

    #[test]
    fn a_rate_that_is_not_offered_falls_back_to_the_fastest_and_says_so() {
        let modes = high_refresh();
        let chosen = choose(&modes, Some(75.0)).expect("a mode");
        assert_eq!(chosen.refresh, 180_000);
        assert!(
            unmet(&modes, Some(75.0), &chosen),
            "asking for 75 on a screen that has none must be reported"
        );
    }

    #[test]
    fn a_panel_that_reports_59_94_satisfies_a_request_for_60() {
        let modes = vec![Candidate {
            width: 1920,
            height: 1080,
            refresh: 59_940,
            preferred: true,
        }];
        let chosen = choose(&modes, Some(60.0)).expect("a mode");
        assert_eq!(chosen.refresh, 59_940);
        assert!(!unmet(&modes, Some(60.0), &chosen), "59.94 is 60");
    }

    #[test]
    fn the_closest_of_two_near_rates_is_taken() {
        let modes = vec![
            mode(1920, 1080, 144, true),
            Candidate {
                width: 1920,
                height: 1080,
                refresh: 143_980,
                preferred: false,
            },
        ];
        let chosen = choose(&modes, Some(144.0)).expect("a mode");
        assert_eq!(chosen.refresh, 144_000);
    }

    #[test]
    fn with_nothing_flagged_the_largest_resolution_is_used() {
        let modes = vec![
            mode(1280, 720, 144, false),
            mode(1920, 1080, 60, false),
            mode(1920, 1080, 100, false),
        ];
        let chosen = choose(&modes, None).expect("a mode");
        assert_eq!((chosen.width, chosen.height), (1920, 1080));
        assert_eq!(chosen.refresh, 100_000);
    }

    #[test]
    fn a_screen_with_one_mode_gets_that_mode() {
        let modes = vec![mode(1024, 768, 60, true)];
        assert_eq!(choose(&modes, None), Some(modes[0]));
        assert_eq!(choose(&modes, Some(240.0)), Some(modes[0]));
    }

    #[test]
    fn a_connector_reporting_no_modes_chooses_nothing() {
        assert_eq!(choose(&[], None), None);
        assert_eq!(choose(&[], Some(60.0)), None);
    }

    #[test]
    fn a_nonsense_rate_does_not_panic_or_win() {
        let modes = high_refresh();
        for wanted in [0.0, -144.0, f64::MAX] {
            let chosen = choose(&modes, Some(wanted)).expect("a mode");
            assert_eq!(chosen.refresh, 180_000, "asked for {wanted}");
        }
    }

    #[test]
    fn the_rates_offered_are_listed_largest_first_without_repeats() {
        let modes = high_refresh();
        let chosen = choose(&modes, None).expect("a mode");
        assert_eq!(rates_at(&modes, &chosen), vec![180.0, 144.0, 120.0, 60.0]);
    }

    #[test]
    fn choosing_is_stable_whatever_order_the_modes_arrive_in() {
        // DRM hands them back in the order the driver feels like.
        let mut reversed = high_refresh();
        reversed.reverse();
        assert_eq!(choose(&high_refresh(), None), choose(&reversed, None));
    }
}
