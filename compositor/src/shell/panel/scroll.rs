//! What a scroll wheel does over BitUI's own surfaces.
//!
//! Before this existed, every scroll went straight to whatever client had
//! the pointer. Over the menu bar, the Dock, a menu or the Control Centre
//! that meant two wrong things at once: nothing on the shell responded, and
//! the window *underneath* the open menu got the scroll instead — so
//! flicking the wheel over a menu quietly scrolled the document behind it.
//!
//! The policy lives here, apart from the event plumbing, because it is all
//! decisions and no Wayland: what a surface does with a notch, and which
//! surfaces swallow one they have no use for.

use super::popover::{Hit, Slider};
use super::PanelHit;

/// How much of a slider one notch of the wheel moves.
///
/// A sixteenth: ten notches to cross the track. Fine enough to land on a
/// volume you meant, coarse enough that crossing the whole range does not
/// need a minute of scrolling.
pub const SLIDER_STEP: f32 = 1.0 / 16.0;

/// What a scroll over the shell should do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    /// Not over anything of BitUI's. The client under the pointer gets it,
    /// exactly as before.
    Pass,
    /// Over one of BitUI's surfaces, which has nothing to do with a scroll
    /// — but it must not fall through to the window behind it.
    Swallow,
    /// Turn the launcher's pages. Positive is forwards.
    Page(i32),
    /// Nudge a Control Centre slider by this much, as a fraction of its
    /// track. Positive is louder, or brighter.
    Slide(Slider, f32),
}

/// Decide what a scroll does.
///
/// `notches` is how far the wheel has turned since this last fired, in
/// whole steps: positive is the direction a wheel turns when pulled
/// towards you, which scrolls a document *down* and so moves a slider
/// *down* too.
pub fn action(hit: Option<PanelHit>, notches: i32) -> Scroll {
    let Some(hit) = hit else {
        return Scroll::Pass;
    };
    match hit {
        // The grid of applications. Scrolling is how a page of icons is
        // expected to move, and it is the one place here with more content
        // than fits.
        PanelHit::Launcher(_) => {
            if notches == 0 {
                Scroll::Swallow
            } else {
                Scroll::Page(notches)
            }
        }
        // A slider under the pointer takes the scroll, the way the volume
        // slider on a menu bar has always worked. Scrolling down turns it
        // down, so the number follows the direction of the wheel.
        PanelHit::Popover(Hit::Slider(slider, _)) => {
            if notches == 0 {
                Scroll::Swallow
            } else {
                Scroll::Slide(slider, -(notches as f32) * SLIDER_STEP)
            }
        }
        // Everything else of BitUI's: the bar, the Dock, a menu's rows, the
        // Control Centre's tiles. None of them scrolls, and all of them are
        // in front of a window that must not be scrolled through them.
        PanelHit::Bar(_)
        | PanelHit::BarSurface
        | PanelHit::Dock(_)
        | PanelHit::DockSurface
        | PanelHit::Popover(_) => Scroll::Swallow,
    }
}

/// Turns a stream of scroll deltas into whole notches.
///
/// A mouse wheel arrives in discrete steps, but a touchpad arrives as a
/// fine drizzle of pixels, and something that acts on each one turns a
/// gentle two-finger swipe into forty page turns. This gathers the drizzle
/// up and reports a notch only once enough of it has fallen.
#[derive(Debug, Default)]
pub struct Wheel {
    carried: f32,
}

impl Wheel {
    /// Feed in a delta and take out whole notches, keeping the remainder
    /// for next time.
    ///
    /// `step` is how much delta makes one notch.
    pub fn feed(&mut self, delta: f32, step: f32) -> i32 {
        if !delta.is_finite() || step <= 0.0 {
            return 0;
        }
        // Reversing direction starts again rather than spending what was
        // gathered going the other way: a flick back the way you came
        // should answer at once, not after undoing the last one.
        if self.carried != 0.0 && (self.carried < 0.0) != (delta < 0.0) {
            self.carried = 0.0;
        }
        self.carried += delta;
        let notches = (self.carried / step).trunc();
        self.carried -= notches * step;
        notches as i32
    }

    /// Forget whatever has been gathered. Called when the pointer leaves
    /// the thing it was gathering for, so that half a notch of scrolling
    /// over the Dock does not later turn a page of the launcher.
    pub fn reset(&mut self) {
        self.carried = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_under_the_pointer_leaves_the_scroll_to_the_client() {
        assert_eq!(action(None, 3), Scroll::Pass);
    }

    /// The bug this module exists for: a menu is in front of a window, so
    /// a scroll over the menu must stop there. It used to go straight
    /// through to the document behind.
    #[test]
    fn the_shells_own_surfaces_never_let_a_scroll_through() {
        let through = [
            PanelHit::Bar(super::super::layout::Item::Windows),
            PanelHit::BarSurface,
            PanelHit::DockSurface,
            PanelHit::Popover(Hit::Row(2)),
            PanelHit::Popover(Hit::Switch(0)),
            PanelHit::Popover(Hit::Surface),
        ];
        for hit in through {
            assert_eq!(
                action(Some(hit), 2),
                Scroll::Swallow,
                "{hit:?} let a scroll reach the window behind it"
            );
        }
    }

    #[test]
    fn the_launcher_turns_its_pages() {
        assert_eq!(action(Some(PanelHit::Launcher(None)), 1), Scroll::Page(1));
        assert_eq!(action(Some(PanelHit::Launcher(Some(4))), -2), Scroll::Page(-2));
        // A scroll too small to make a notch still must not fall through.
        assert_eq!(action(Some(PanelHit::Launcher(None)), 0), Scroll::Swallow);
    }

    /// Scrolling down over the volume slider turns it down. Getting this
    /// backwards is the kind of thing nobody writes a test for and
    /// everybody notices.
    #[test]
    fn a_slider_follows_the_direction_of_the_wheel() {
        let down = action(Some(PanelHit::Popover(Hit::Slider(Slider::Sound, 0.5))), 1);
        let Scroll::Slide(slider, delta) = down else {
            panic!("scrolling a slider did something else: {down:?}");
        };
        assert_eq!(slider, Slider::Sound);
        assert!(delta < 0.0, "scrolling down made it louder");

        let up = action(Some(PanelHit::Popover(Hit::Slider(Slider::Display, 0.5))), -1);
        let Scroll::Slide(_, delta) = up else {
            panic!("scrolling up did something else: {up:?}");
        };
        assert!(delta > 0.0, "scrolling up made it dimmer");
    }

    /// A touchpad's drizzle has to add up before anything happens.
    #[test]
    fn a_touchpad_has_to_push_a_whole_notch_before_anything_moves() {
        let mut wheel = Wheel::default();
        let step = 40.0;
        let mut fired = 0;
        for _ in 0..7 {
            fired += wheel.feed(5.0, step);
        }
        assert_eq!(fired, 0, "35 pixels of a 40-pixel notch turned a page");
        fired += wheel.feed(5.0, step);
        assert_eq!(fired, 1, "40 pixels did not make a notch");
    }

    /// And a big shove is worth more than one notch, rather than being
    /// thrown away down to one.
    #[test]
    fn a_hard_flick_is_worth_every_notch_in_it() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.feed(130.0, 40.0), 3);
        // The leftover 10 carries, so another 30 completes a fourth.
        assert_eq!(wheel.feed(30.0, 40.0), 1);
    }

    /// Turning back the other way answers immediately.
    #[test]
    fn changing_direction_does_not_have_to_undo_what_was_gathered() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.feed(30.0, 40.0), 0, "not yet a notch");
        // Without the reset this would need 70 the other way to register.
        assert_eq!(wheel.feed(-40.0, 40.0), -1);
    }

    #[test]
    fn nonsense_deltas_do_nothing() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.feed(f32::NAN, 40.0), 0);
        assert_eq!(wheel.feed(10.0, 0.0), 0);
        assert_eq!(wheel.feed(10.0, -1.0), 0);
    }

    #[test]
    fn a_reset_forgets_what_was_gathered() {
        let mut wheel = Wheel::default();
        wheel.feed(39.0, 40.0);
        wheel.reset();
        assert_eq!(wheel.feed(39.0, 40.0), 0, "the old remainder was still there");
    }
}
