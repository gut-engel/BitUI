//! Keeping the Dock out of the way until it is wanted.
//!
//! The rule people expect, from having used a desktop that does this: the
//! Dock is not there, you put the pointer at the bottom of the screen, you
//! wait a moment, and it comes out. The moment matters. Without it the Dock
//! leaps out every time the pointer crosses the bottom of the screen on its
//! way somewhere else, which is worse than not hiding it at all — and how
//! long that moment should be is a matter of taste and of pointing device,
//! so it is configurable.
//!
//! The whole decision is here, as arithmetic over a clock and a pointer
//! position, so it can be tested without a compositor, a screen or a mouse.

use std::time::{Duration, Instant};

/// How the Dock behaves when it is out of the way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Whether to hide it at all. Off, everything below is bypassed and
    /// the Dock is simply always out.
    pub enabled: bool,
    /// How long the pointer must stay in the strip before it comes out.
    pub reveal_delay: Duration,
    /// How long after the pointer leaves before it goes away again.
    ///
    /// Not zero: the gap between the Dock and the bottom of the screen,
    /// and the moment between leaving the strip and arriving on the Dock,
    /// would both read as "left" and snatch it away mid-reach.
    pub hide_delay: Duration,
    /// How tall the strip along the bottom edge is, in logical pixels.
    pub trigger: i32,
    /// How long the slide takes, out or back.
    pub slide: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            reveal_delay: Duration::from_millis(300),
            hide_delay: Duration::from_millis(400),
            trigger: 4,
            slide: Duration::from_millis(180),
        }
    }
}

/// What the pointer is doing, as far as the Dock is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// In the strip along the bottom edge, or on the Dock itself.
    Calling,
    /// Somewhere else, or nowhere — no pointer on this screen at all.
    Away,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Away,
    /// In the strip, waiting out `reveal_delay`.
    Waiting(Instant),
    Out,
    /// Gone from the strip, waiting out `hide_delay`.
    Leaving(Instant),
}

/// The Dock's hiding, over time.
#[derive(Debug, Clone)]
pub struct Hiding {
    phase: Phase,
    /// 0.0 fully hidden, 1.0 fully out. Animated, so it is rarely either.
    shown: f32,
    last: Option<Instant>,
}

impl Default for Hiding {
    fn default() -> Self {
        Self {
            phase: Phase::Away,
            // Out to begin with: a desktop that starts by hiding its Dock
            // has hidden it from somebody who has not asked for anything
            // yet and does not know it is there.
            shown: 1.0,
            last: None,
        }
    }
}

impl Hiding {
    /// How much of the Dock is out, 0.0 to 1.0.
    pub fn shown(&self) -> f32 {
        self.shown
    }

    /// Is any of it visible? Nothing need be drawn when it is not.
    pub fn visible(&self) -> bool {
        self.shown > 0.0
    }

    /// Advance to `now`. Returns true when the amount shown changed, which
    /// is the compositor's cue that this screen needs drawing again.
    pub fn update(&mut self, now: Instant, pointer: Pointer, settings: &Settings) -> bool {
        let before = self.shown;

        if !settings.enabled {
            self.phase = Phase::Out;
            self.shown = 1.0;
            self.last = Some(now);
            return before != self.shown;
        }

        self.phase = match (self.phase, pointer) {
            // Arriving in the strip starts the wait. Arriving again
            // while already waiting does not restart it, or a hand that
            // is not quite still would never get there.
            (Phase::Away, Pointer::Calling) => Phase::Waiting(now),
            (Phase::Waiting(since), Pointer::Calling) => {
                if now.saturating_duration_since(since) >= settings.reveal_delay {
                    Phase::Out
                } else {
                    Phase::Waiting(since)
                }
            }
            // Leaving before the wait is up abandons it entirely: the
            // pointer was passing through, which is the case this delay
            // exists for.
            (Phase::Waiting(_), Pointer::Away) => Phase::Away,
            (Phase::Out, Pointer::Away) => Phase::Leaving(now),
            (Phase::Leaving(since), Pointer::Away) => {
                if now.saturating_duration_since(since) >= settings.hide_delay {
                    Phase::Away
                } else {
                    Phase::Leaving(since)
                }
            }
            // Coming back during the grace period: it never left.
            (Phase::Leaving(_), Pointer::Calling) => Phase::Out,
            (phase, _) => phase,
        };

        let target = match self.phase {
            Phase::Out | Phase::Leaving(_) => 1.0,
            Phase::Away | Phase::Waiting(_) => 0.0,
        };

        let elapsed = self
            .last
            .map(|last| now.saturating_duration_since(last))
            .unwrap_or_default();
        self.last = Some(now);

        let step = if settings.slide.is_zero() {
            1.0
        } else {
            (elapsed.as_secs_f32() / settings.slide.as_secs_f32()).clamp(0.0, 1.0)
        };
        if (target - self.shown).abs() <= step {
            self.shown = target;
        } else if target > self.shown {
            self.shown += step;
        } else {
            self.shown -= step;
        }

        self.shown != before
    }
}

/// Is the pointer asking for the Dock?
///
/// Either inside the Dock, or in the strip along the bottom of this
/// screen. The strip spans the full width rather than only the Dock's own
/// span: aiming at the bottom edge is a gesture, not a click, and people
/// do it with the pointer well to one side.
pub fn pointer_state(
    pointer: Option<smithay::utils::Point<f64, smithay::utils::Logical>>,
    screen: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
    dock: Option<smithay::utils::Rectangle<i32, smithay::utils::Logical>>,
    visible: bool,
    settings: &Settings,
) -> Pointer {
    let Some(point) = pointer else {
        return Pointer::Away;
    };
    if !screen.to_f64().contains(point) {
        return Pointer::Away;
    }
    // Only when it is actually out: the Dock's rectangle is where it
    // would be, and hovering empty space it has vacated should not hold
    // it open.
    if visible {
        if let Some(dock) = dock {
            if dock.to_f64().contains(point) {
                return Pointer::Calling;
            }
        }
    }
    let bottom = (screen.loc.y + screen.size.h) as f64;
    let trigger = settings.trigger.max(1) as f64;
    if point.y >= bottom - trigger {
        return Pointer::Calling;
    }
    Pointer::Away
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::{Point, Rectangle, Size};

    fn settings() -> Settings {
        Settings {
            enabled: true,
            reveal_delay: Duration::from_millis(300),
            hide_delay: Duration::from_millis(400),
            trigger: 4,
            // Instant, so these tests are about the decision and not
            // about the animation.
            slide: Duration::ZERO,
        }
    }

    fn screen() -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((0, 0)), Size::from((1920, 1080)))
    }

    use smithay::utils::Logical;

    #[test]
    fn switched_off_it_is_simply_always_there() {
        let mut hiding = Hiding::default();
        let mut set = settings();
        set.enabled = false;
        let now = Instant::now();
        hiding.update(now, Pointer::Away, &set);
        assert_eq!(hiding.shown(), 1.0, "nothing hides a Dock nobody hid");
    }

    #[test]
    fn it_does_not_leap_out_at_a_pointer_passing_through() {
        let mut hiding = Hiding::default();
        let set = settings();
        let start = Instant::now();

        // Get it hidden first.
        hiding.update(start, Pointer::Away, &set);
        assert_eq!(hiding.shown(), 0.0);

        // Pointer clips the bottom edge and is gone again well inside
        // the delay — which is the whole reason for the delay.
        hiding.update(start + Duration::from_millis(10), Pointer::Calling, &set);
        hiding.update(start + Duration::from_millis(100), Pointer::Away, &set);
        assert_eq!(hiding.shown(), 0.0, "it was on its way somewhere else");

        // And the abandoned wait does not count towards the next one.
        hiding.update(start + Duration::from_millis(110), Pointer::Calling, &set);
        hiding.update(start + Duration::from_millis(350), Pointer::Calling, &set);
        assert_eq!(
            hiding.shown(),
            0.0,
            "240ms of a 300ms wait, not 340ms of one: the clock restarted"
        );
    }

    #[test]
    fn waiting_at_the_edge_brings_it_out() {
        let mut hiding = Hiding::default();
        let set = settings();
        let start = Instant::now();
        hiding.update(start, Pointer::Away, &set);

        hiding.update(start + Duration::from_millis(10), Pointer::Calling, &set);
        assert_eq!(hiding.shown(), 0.0, "not yet");
        hiding.update(start + Duration::from_millis(311), Pointer::Calling, &set);
        assert_eq!(hiding.shown(), 1.0, "300ms in the strip, so out it comes");
    }

    #[test]
    fn it_does_not_snatch_itself_away_as_the_pointer_reaches_for_it() {
        let mut hiding = Hiding::default();
        let set = settings();
        let start = Instant::now();
        hiding.update(start, Pointer::Away, &set);
        hiding.update(start + Duration::from_millis(10), Pointer::Calling, &set);
        hiding.update(start + Duration::from_millis(400), Pointer::Calling, &set);
        assert_eq!(hiding.shown(), 1.0);

        // The gap between the strip and the Dock itself reads as "away"
        // for a frame or two. It must not take the Dock with it.
        hiding.update(start + Duration::from_millis(420), Pointer::Away, &set);
        assert_eq!(hiding.shown(), 1.0, "still reaching");
        hiding.update(start + Duration::from_millis(500), Pointer::Calling, &set);
        assert_eq!(hiding.shown(), 1.0, "arrived");

        // And the grace period does not carry over: having come back,
        // leaving properly starts a fresh one.
        hiding.update(start + Duration::from_millis(600), Pointer::Away, &set);
        assert_eq!(hiding.shown(), 1.0);
        hiding.update(start + Duration::from_millis(1100), Pointer::Away, &set);
        assert_eq!(hiding.shown(), 0.0, "gone for good this time");
    }

    #[test]
    fn the_slide_takes_the_time_it_is_given() {
        let mut hiding = Hiding::default();
        let mut set = settings();
        set.slide = Duration::from_millis(200);
        let start = Instant::now();

        // The first update only sets the clock running; there is no
        // previous frame to have moved since.
        hiding.update(start, Pointer::Away, &set);
        assert_eq!(hiding.shown(), 1.0, "nothing has elapsed yet");

        hiding.update(start + Duration::from_millis(100), Pointer::Away, &set);
        assert!(hiding.shown() < 1.0, "half the slide has gone by");
        assert!(hiding.shown() > 0.0, "but only half");

        // Long enough for any animation to have finished.
        hiding.update(start + Duration::from_secs(1), Pointer::Away, &set);
        assert_eq!(hiding.shown(), 0.0);
        // Settled: a further tick reports no movement, so the backend is
        // not asked to redraw the screen for a Dock that is not moving.
        assert!(
            !hiding.update(start + Duration::from_secs(2), Pointer::Away, &set),
            "nothing more to draw for its sake"
        );
    }

    #[test]
    fn a_pointer_on_another_screen_is_not_asking_for_this_ones_dock() {
        let set = settings();
        let elsewhere = Point::from((2500.0, 1079.0));
        assert_eq!(
            pointer_state(Some(elsewhere), screen(), None, false, &set),
            Pointer::Away,
            "at the bottom edge, but of a different monitor"
        );
    }

    #[test]
    fn the_strip_runs_the_full_width_not_just_under_the_dock() {
        let set = settings();
        let dock = Rectangle::new(Point::from((800, 1000)), Size::from((320, 70)));
        // Far to the left of the Dock, hard against the bottom.
        let corner = Point::from((20.0, 1079.0));
        assert_eq!(
            pointer_state(Some(corner), screen(), Some(dock), false, &set),
            Pointer::Calling,
            "throwing the pointer at the bottom of the screen is the gesture"
        );
    }

    #[test]
    fn a_hidden_docks_empty_space_does_not_hold_it_open() {
        let set = settings();
        let dock = Rectangle::new(Point::from((800, 1000)), Size::from((320, 70)));
        let over_where_it_would_be = Point::from((900.0, 1010.0));
        assert_eq!(
            pointer_state(Some(over_where_it_would_be), screen(), Some(dock), false, &set),
            Pointer::Away,
            "there is nothing there to hover"
        );
        assert_eq!(
            pointer_state(Some(over_where_it_would_be), screen(), Some(dock), true, &set),
            Pointer::Calling,
            "but once it is out, hovering it keeps it out"
        );
    }

    #[test]
    fn no_pointer_at_all_is_not_a_pointer_at_the_edge() {
        let set = settings();
        assert_eq!(
            pointer_state(None, screen(), None, false, &set),
            Pointer::Away
        );
    }
}
