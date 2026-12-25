//! BitUI's three window controls: RED → YELLOW → GREEN.
//!
//! * [`geometry`] — where the controls are and what a point hits (pure, tested)
//! * [`paint`] — the controls themselves, drawn
//! * [`window`] — the controls as part of a window: lifecycle and hit-testing
//!
//! **They are not there until you go for them.** The notch and its three
//! controls stay hidden behind the window's own top edge and slide out when
//! the pointer comes near that corner, so a window at rest is nothing but
//! the application. See [`REVEAL_WITHIN`] and [`reveal_zone`].
//!
//! **RED closes; RED held force-quits.** There is no separate kill button to
//! hit by accident: holding the close control for [`HOLD_TO_KILL`] while a
//! ring fills around it is the confirmation, and it is a better one than a
//! dialog nobody reads.
//!
//! **There is no titlebar.** BitUI reserves no space above a window: the
//! application's own surface runs to the top edge, and the controls are drawn
//! as a small overlay on top of its top-left corner. A strip of compositor
//! chrome with a separator line under it is a seam, and BitUI has no seams.
//! What follows from that:
//!
//! * The window has no title text, because there is nowhere to put it. The
//!   title belongs in the global menu bar, with the focused application's
//!   menus (M3).
//! * There is no area to drag a window by, so windows are moved with
//!   `Super`+drag and resized with `Super`+right-drag, alongside the invisible
//!   resize halo around the window edge.
//! * The controls are drawn *in front of* the window, not behind it, and they
//!   carry their own faint contact shadow so they stay legible over whatever
//!   the application happens to draw underneath.
//!
//! The compositor draws them rather than each application, because the four
//! controls are a defining BitUI feature and must behave identically
//! everywhere. `shell::decoration` settles the negotiation that gets BitUI the
//! right to draw them.

pub mod geometry;
pub mod paint;
pub mod window;

use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};

/// How long RED has to be held before it force-quits the application.
///
/// Long enough that it cannot be done by accident or by a slipped click,
/// short enough to be worth waiting out rather than giving up on. The ring
/// filling around the control is what makes the wait legible.
pub const HOLD_TO_KILL: Duration = Duration::from_millis(1800);

/// How long the notch takes to slide out, and back in again.
///
/// Fast enough to feel like a response to the pointer rather than an
/// animation being played at the user.
pub const REVEAL_TIME: Duration = Duration::from_millis(130);

/// How far out the controls have to be before they will take the pointer.
///
/// # The bug this fixes
///
/// The controls are hidden until the pointer goes for them, but the notch
/// they live in is opaque and claims every point inside it — so the top-left
/// corner of every window was BitUI's whether or not anything was drawn
/// there. A click in that corner while the controls were still invisible, or
/// a third of the way out, was swallowed: it never reached the application,
/// and it could activate a control the user could not see. Moving the
/// pointer in quickly and clicking — which is most clicks — hit that window
/// every time.
///
/// Past this point the controls are plainly visible and clicking one is a
/// deliberate act. Before it, the corner belongs to the application, as the
/// rest of the window does.
pub const REVEAL_ACTIVE: f32 = 0.6;

/// How far outside the notch the pointer still counts as "going for it",
/// as a multiple of the band height.
///
/// Generous, because the notch is hidden: the user is aiming at a corner
/// they cannot see, and the controls have to be out and still by the time
/// they get there.
pub const REVEAL_WITHIN: f64 = 1.6;

/// Where the pointer has to be for a window's controls to come out.
///
/// The notch's own rectangle, grown on every side. Grown downwards too, so
/// that coming up the window from inside it reveals the controls before the
/// pointer reaches the top edge.
pub fn reveal_zone(
    controls: Rectangle<i32, Logical>,
    band_height: i32,
) -> Rectangle<f64, Logical> {
    let margin = band_height as f64 * REVEAL_WITHIN;
    let mut zone = controls.to_f64();
    zone.loc.x -= margin;
    zone.loc.y -= margin;
    zone.size.w += margin * 2.0;
    zone.size.h += margin * 2.0;
    zone
}

/// How far through a hold the press is, from 0 to 1.
pub fn hold_progress(held: Duration) -> f32 {
    (held.as_secs_f32() / HOLD_TO_KILL.as_secs_f32()).clamp(0.0, 1.0)
}

/// Step an animation from `current` towards `target` over `duration`.
///
/// Linear, and framerate-independent: the same gesture looks the same on a
/// 60Hz panel and a 144Hz one, and a frame that took unusually long moves
/// the animation on by what it actually cost rather than by one step.
pub fn approach(current: f32, target: f32, elapsed: Duration, duration: Duration) -> f32 {
    if duration.is_zero() {
        return target;
    }
    let step = elapsed.as_secs_f32() / duration.as_secs_f32();
    if current < target {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    }
}

/// Where a revealed-by `progress` notch is drawn, relative to where it ends
/// up: a short slide up out of the window's own top edge.
///
/// Short on purpose. The notch hangs above the window, so a long slide would
/// leave a gap of desktop between the two for most of the animation; this
/// way its bottom edge never parts from the window.
pub fn reveal_shift(band_height: i32, progress: f32) -> i32 {
    let travel = band_height as f32 * 0.45;
    (travel * (1.0 - progress.clamp(0.0, 1.0))).round() as i32
}

/// Is this point inside the zone, in global coordinates?
pub fn within_reveal_zone(
    controls: Rectangle<i32, Logical>,
    band_height: i32,
    point: Point<f64, Logical>,
) -> bool {
    reveal_zone(controls, band_height).contains(point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::Size;

    fn controls() -> Rectangle<i32, Logical> {
        // A notch hanging above a window at (400, 300).
        Rectangle::new(Point::from((400, 272)), Size::from((105, 28)))
    }

    #[test]
    fn the_pointer_reveals_the_controls_before_it_reaches_them() {
        // Coming up the window from inside it, and in from the left: both
        // have to arm the reveal early enough for the slide to finish.
        assert!(within_reveal_zone(controls(), 28, Point::from((410.0, 320.0))));
        assert!(within_reveal_zone(controls(), 28, Point::from((370.0, 280.0))));
        // ...but the far side of the window is nowhere near it.
        assert!(!within_reveal_zone(controls(), 28, Point::from((900.0, 500.0))));
        assert!(!within_reveal_zone(controls(), 28, Point::from((410.0, 500.0))));
    }

    #[test]
    fn the_controls_do_not_take_the_pointer_until_they_can_be_seen() {
        // The corner of a window belongs to the application until the
        // controls are plainly out. Before this fix the notch claimed it
        // from the first frame, so a quick move-and-click into the top-left
        // of a window was swallowed by controls that were not yet drawn.
        let frame = Duration::from_millis(16);
        let mut reveal = 0.0f32;
        let mut became_active = None;
        for step in 1..=40 {
            reveal = approach(reveal, 1.0, frame, REVEAL_TIME);
            if reveal >= REVEAL_ACTIVE && became_active.is_none() {
                became_active = Some(frame * step);
            }
        }
        let at = became_active.expect("the controls have to become usable eventually");
        assert!(
            at > Duration::from_millis(50),
            "the controls took the pointer after only {at:?}, before anyone could see them"
        );
        assert!(
            at <= REVEAL_TIME,
            "the controls were still refusing clicks at {at:?}, after the slide had finished"
        );
    }

    #[test]
    fn a_hold_reaches_one_exactly_at_the_threshold() {
        assert_eq!(hold_progress(Duration::ZERO), 0.0);
        assert!((hold_progress(HOLD_TO_KILL / 2) - 0.5).abs() < 0.01);
        assert_eq!(hold_progress(HOLD_TO_KILL), 1.0);
        // A frame that arrives late must not wind it past the end and make
        // the ring overshoot.
        assert_eq!(hold_progress(HOLD_TO_KILL * 3), 1.0);
    }

    #[test]
    fn an_animation_takes_its_duration_whatever_the_frame_rate() {
        // Eight frames of a 60Hz display against one long frame: both land
        // in the same place.
        let frame = Duration::from_millis(16);
        let mut fast = 0.0;
        for _ in 0..8 {
            fast = approach(fast, 1.0, frame, REVEAL_TIME);
        }
        let slow = approach(0.0, 1.0, frame * 8, REVEAL_TIME);
        assert!((fast - slow).abs() < 0.001, "{fast} != {slow}");
        assert!(fast > 0.9, "130ms of reveal should be nearly done: {fast}");
    }

    #[test]
    fn an_animation_stops_dead_on_its_target() {
        assert_eq!(approach(0.9, 1.0, Duration::from_secs(1), REVEAL_TIME), 1.0);
        assert_eq!(approach(0.1, 0.0, Duration::from_secs(1), REVEAL_TIME), 0.0);
    }

    #[test]
    fn a_hidden_notch_is_shifted_by_its_whole_travel_and_a_shown_one_by_none() {
        assert_eq!(reveal_shift(28, 1.0), 0);
        assert!(reveal_shift(28, 0.0) > 0);
        assert!(reveal_shift(28, 0.5) < reveal_shift(28, 0.0));
    }
}
