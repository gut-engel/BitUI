//! Wobbly windows.
//!
//! A window is drawn as four corners. Normally they sit exactly on the
//! window's real corners and nothing happens. When the window is
//! dragged, the corners are left behind and then pulled back by a
//! spring, which is what makes the thing look like it is made of
//! something rather than printed on the screen.
//!
//! Three rules this follows, because breaking any of them turns a toy
//! into an annoyance:
//!
//! 1. **The window's real position never changes.** The wobble is
//!    entirely a drawing effect. Clicks, resizes, tiling and every
//!    other part of the compositor see a rectangle exactly where the
//!    person put it. A window whose buttons are not where they look is
//!    broken, however good it looks while moving.
//! 2. **It always settles.** The spring is damped hard enough that
//!    the corners come to rest, and below a threshold they are snapped
//!    flat and the window stops asking for frames. A desktop that
//!    repaints forever because something is wobbling by a thousandth
//!    of a pixel is a desktop with a flat battery.
//! 3. **At strength zero it does nothing at all**, and costs nothing:
//!    no springs are integrated and no shader uniforms change.

use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle, Size};

/// Corner order, clockwise from the top-left.
///
/// The shader's bilinear interpolation reads the four offsets in this
/// order, so it is a contract between this file and the GLSL in
/// `backend::rounded`. Named here so that changing one without the
/// other is a visible mistake rather than a subtle one.
#[allow(dead_code)]
pub const TOP_LEFT: usize = 0;
#[allow(dead_code)]
pub const TOP_RIGHT: usize = 1;
#[allow(dead_code)]
pub const BOTTOM_RIGHT: usize = 2;
#[allow(dead_code)]
pub const BOTTOM_LEFT: usize = 3;

/// How hard the spring pulls a corner back, per second squared.
const STIFFNESS: f64 = 220.0;
/// How hard it is damped. Chosen just under critical for the stiffness
/// above, so there is one visible overshoot and then stillness: a
/// spring that never overshoots does not read as wobbly, and one that
/// rings six times reads as broken.
const DAMPING: f64 = 19.0;
/// Below this, in pixels and pixels per second, a corner is at rest.
const AT_REST: f64 = 0.35;
/// No corner may stray further than this from where it belongs, in
/// pixels at full strength. A bound rather than a hope: without it a
/// fast drag on a slow frame can throw a corner across the screen.
const MAX_OFFSET: f64 = 34.0;
/// The longest step the springs are integrated with. A frame that took
/// longer than this — a stall, a resume from sleep — is integrated in
/// several of these rather than in one jump, which would put energy
/// into the spring that was never there.
const MAX_STEP: f64 = 1.0 / 120.0;

/// A window's four corners, and how fast they are moving.
#[derive(Debug, Clone, Default)]
pub struct Wobble {
    /// How far each corner is from where it belongs, in logical pixels.
    offset: [Point<f64, Logical>; 4],
    velocity: [Point<f64, Logical>; 4],
}

impl Wobble {
    /// Whether everything is still. A settled wobble draws nothing and
    /// asks for no frames.
    pub fn settled(&self) -> bool {
        self.offset
            .iter()
            .zip(&self.velocity)
            .all(|(offset, velocity)| {
                offset.x.abs() < AT_REST
                    && offset.y.abs() < AT_REST
                    && velocity.x.abs() < AT_REST
                    && velocity.y.abs() < AT_REST
            })
    }

    /// The window moved. Leave the corners behind in proportion to how
    /// far each is from the point being dragged, which is what makes a
    /// window dragged by its left edge trail its right edge.
    ///
    /// `grab` is where the pointer has hold of the window, in the
    /// window's own coordinates. `strength` is 0 to 1.
    pub fn dragged(
        &mut self,
        from: Point<i32, Logical>,
        to: Point<i32, Logical>,
        size: Size<i32, Logical>,
        grab: Point<f64, Logical>,
        strength: f64,
    ) {
        if strength <= 0.0 {
            return;
        }
        let delta = (
            (to.x - from.x) as f64,
            (to.y - from.y) as f64,
        );
        if delta.0 == 0.0 && delta.1 == 0.0 {
            return;
        }
        for (index, corner) in corners_of(size).into_iter().enumerate() {
            // Far from the hand, more lag. The nearest corner barely
            // moves relative to the window and the far one trails.
            let lag = lag_for(corner, grab, size) * strength;
            self.offset[index].x -= delta.0 * lag;
            self.offset[index].y -= delta.1 * lag;
        }
        self.clamp(strength);
    }

    /// Something bumped into this window from `direction`, a unit-ish
    /// vector pointing the way the push was going.
    ///
    /// The window does not move — that is the whole point — but its
    /// corners are shoved and spring back, so it reads as having been
    /// knocked.
    pub fn bumped(&mut self, direction: Point<f64, Logical>, strength: f64) {
        if strength <= 0.0 {
            return;
        }
        let length = (direction.x * direction.x + direction.y * direction.y).sqrt();
        if length < f64::EPSILON {
            return;
        }
        // Speed, not distance: a bump is an impulse, and letting the
        // spring turn it into displacement is what makes it look like
        // a knock rather than a teleport.
        let speed = 420.0 * strength;
        let push = (direction.x / length * speed, direction.y / length * speed);
        // The leading corners take more of it, so the window rocks
        // away from the push instead of sliding flat.
        for (index, weight) in [0.65, 1.0, 0.65, 1.0].into_iter().enumerate() {
            let side = if (index == TOP_LEFT || index == BOTTOM_LEFT) == (push.0 < 0.0) {
                1.0
            } else {
                0.55
            };
            self.velocity[index].x += push.0 * weight * side;
            self.velocity[index].y += push.1 * weight * side;
        }
    }

    /// Move the springs on by `elapsed`.
    pub fn step(&mut self, elapsed: Duration, strength: f64) {
        if strength <= 0.0 {
            *self = Self::default();
            return;
        }
        let mut remaining = elapsed.as_secs_f64();
        // A pause longer than a second is not a frame that took a long
        // time, it is a session that was not being drawn. Starting from
        // rest is better than integrating a thousand steps.
        if remaining > 1.0 {
            *self = Self::default();
            return;
        }
        while remaining > 0.0 {
            let step = remaining.min(MAX_STEP);
            remaining -= step;
            for index in 0..4 {
                let offset = self.offset[index];
                let velocity = self.velocity[index];
                let ax = -STIFFNESS * offset.x - DAMPING * velocity.x;
                let ay = -STIFFNESS * offset.y - DAMPING * velocity.y;
                self.velocity[index].x += ax * step;
                self.velocity[index].y += ay * step;
                self.offset[index].x += self.velocity[index].x * step;
                self.offset[index].y += self.velocity[index].y * step;
            }
        }
        self.clamp(strength);
        if self.settled() {
            self.offset = Default::default();
            self.velocity = Default::default();
        }
    }

    /// The corner offsets, in logical pixels, clockwise from top-left.
    pub fn offsets(&self) -> [Point<f64, Logical>; 4] {
        self.offset
    }

    /// The furthest any corner has strayed, which is how much room the
    /// drawing needs around the window.
    pub fn reach(&self) -> f64 {
        self.offset
            .iter()
            .map(|offset| offset.x.abs().max(offset.y.abs()))
            .fold(0.0, f64::max)
    }

    /// Hold the offsets inside the limit **without flattening the
    /// shape they describe**.
    ///
    /// Clamping each corner on its own was wrong, and wrong in a way
    /// that hid the whole effect. A quick drag pushes every corner
    /// past the limit, and clamping each one separately then sets
    /// them all to exactly the limit — four equal offsets, which is a
    /// pure translation. The window slid about inside its own frame
    /// and never bent at all, which is precisely what was reported.
    ///
    /// Scaling the whole set by one factor keeps the differences
    /// between corners, which is the bend, and only reduces how far
    /// it goes.
    fn clamp(&mut self, strength: f64) {
        let limit = MAX_OFFSET * strength.clamp(0.0, 1.0);
        if limit <= 0.0 {
            self.offset = Default::default();
            return;
        }
        // The furthest any one corner has gone, measured as a
        // distance rather than per axis: clamping x and y apart would
        // square off a diagonal pull.
        let furthest = self
            .offset
            .iter()
            .map(|offset| offset.x.hypot(offset.y))
            .fold(0.0_f64, f64::max);
        if furthest <= limit || !furthest.is_finite() {
            return;
        }
        let scale = limit / furthest;
        for offset in &mut self.offset {
            offset.x *= scale;
            offset.y *= scale;
        }
    }
}

/// The four corners of a window of this size, in its own coordinates.
fn corners_of(size: Size<i32, Logical>) -> [Point<f64, Logical>; 4] {
    let (w, h) = (size.w as f64, size.h as f64);
    [
        (0.0, 0.0).into(),
        (w, 0.0).into(),
        (w, h).into(),
        (0.0, h).into(),
    ]
}

/// How much a corner lags, from how far it is from the hand.
///
/// Zero at the grab point and one at the opposite end of the window, so
/// the corner being held keeps up and the far one trails.
fn lag_for(
    corner: Point<f64, Logical>,
    grab: Point<f64, Logical>,
    size: Size<i32, Logical>,
) -> f64 {
    let diagonal = ((size.w as f64).powi(2) + (size.h as f64).powi(2)).sqrt();
    if diagonal < 1.0 {
        return 0.0;
    }
    let distance = ((corner.x - grab.x).powi(2) + (corner.y - grab.y).powi(2)).sqrt();
    (distance / diagonal).clamp(0.0, 1.0)
}

/// Whether two rectangles touch at all.
pub fn touching(a: Rectangle<i32, Logical>, b: Rectangle<i32, Logical>) -> bool {
    a.overlaps(b)
}

/// Which way `mover` is pushing `other`, from where their centres are.
///
/// Used to decide which way a bumped window rocks. Taken from the
/// centres rather than from the direction of travel, so a window shoved
/// into another from the left always knocks it leftward, however
/// wandering the pointer's path was.
pub fn push_direction(
    mover: Rectangle<i32, Logical>,
    other: Rectangle<i32, Logical>,
) -> Point<f64, Logical> {
    let centre = |rect: Rectangle<i32, Logical>| {
        (
            rect.loc.x as f64 + rect.size.w as f64 / 2.0,
            rect.loc.y as f64 + rect.size.h as f64 / 2.0,
        )
    };
    let (mx, my) = centre(mover);
    let (ox, oy) = centre(other);
    let (dx, dy) = (ox - mx, oy - my);
    if dx == 0.0 && dy == 0.0 {
        // Exactly concentric: no direction is more right than any
        // other, so push down and let the spring do the rest.
        return (0.0, 1.0).into();
    }
    (dx, dy).into()
}

use crate::state::BitUiState;

impl BitUiState {
    /// How much windows wobble, 0 to 1. Zero means the feature is off.
    pub fn wobble_strength(&self) -> f64 {
        if !self.config.appearance.wobbly_windows {
            return 0.0;
        }
        f64::from(self.config.appearance.wobbly_strength.min(100)) / 100.0
    }

    /// A window was dragged from `from` to `to`.
    ///
    /// Called by the move grab, which has already put the window where
    /// it belongs: this only decides how it is drawn on the way.
    pub fn window_dragged(
        &mut self,
        window: &smithay::desktop::Window,
        from: Point<i32, Logical>,
        to: Point<i32, Logical>,
        grab: Point<f64, Logical>,
    ) {
        let strength = self.wobble_strength();
        if strength <= 0.0 {
            return;
        }
        let size = window.geometry().size;
        self.wobble_for(window).dragged(from, to, size, grab, strength);
        self.bump_others(window, to, size, strength);
    }

    /// The wobble for a window, started if it has none.
    ///
    /// A list rather than a map: a desktop has tens of windows, not
    /// thousands, and `Window` is not a type to use as a hash key —
    /// it has interior mutability, so its hash is only as stable as
    /// the state it happens to hash.
    fn wobble_for(&mut self, window: &smithay::desktop::Window) -> &mut Wobble {
        if let Some(index) = self
            .wobbles
            .iter()
            .position(|(have, _)| have == window)
        {
            return &mut self.wobbles[index].1;
        }
        self.wobbles.push((window.clone(), Wobble::default()));
        let last = self.wobbles.len() - 1;
        &mut self.wobbles[last].1
    }

    /// Knock any window the dragged one has just run into.
    ///
    /// Only the moment of contact counts. A window that is already
    /// overlapped stays in `wobble_touching` and is left alone, so
    /// dragging a window around on top of another does not set the one
    /// underneath shaking for as long as the drag lasts.
    fn bump_others(
        &mut self,
        window: &smithay::desktop::Window,
        at: Point<i32, Logical>,
        size: Size<i32, Logical>,
        strength: f64,
    ) {
        let moving = Rectangle::new(at, size);
        let others: Vec<(smithay::desktop::Window, Rectangle<i32, Logical>)> = self
            .space
            .elements()
            .filter(|other| *other != window)
            .filter_map(|other| {
                let rect = self.space.element_geometry(other)?;
                Some((other.clone(), rect))
            })
            .collect();

        let mut now_touching = Vec::new();
        let mut to_bump = Vec::new();
        for (other, rect) in others {
            if !touching(moving, rect) {
                continue;
            }
            if !self.wobble_touching.contains(&other) {
                to_bump.push((other.clone(), push_direction(moving, rect)));
            }
            now_touching.push(other);
        }
        self.wobble_touching = now_touching;

        for (other, direction) in to_bump {
            self.wobble_for(&other).bumped(direction, strength);
        }
    }

    /// A drag finished. The springs keep going; this only forgets what
    /// was being sat on, so the next drag bumps afresh.
    pub fn window_drag_finished(&mut self) {
        self.wobble_touching.clear();
    }

    /// How far the drawn top-left of a window has moved from its real
    /// top-left, in logical pixels.
    ///
    /// Anything drawn as a continuation of that corner has to move by
    /// the same amount or the join opens up. The notch is exactly
    /// that: it is not decoration beside the window, it is the
    /// window's own top-left corner, supplied by the compositor so
    /// there is one curve there instead of two. A notch that stays
    /// put while the window leans is a seam, which is the one thing
    /// the notch exists to avoid.
    ///
    /// Both halves of the drawing are in here: the corner's own
    /// offset, and the inset every wobbling window is drawn with to
    /// leave itself room to overshoot.
    pub fn wobble_corner_shift(
        &self,
        window: &smithay::desktop::Window,
    ) -> Option<Point<f64, Logical>> {
        let wobble = self.wobble_of(window)?;
        if wobble.settled() {
            return None;
        }
        let corner = wobble.offsets()[TOP_LEFT];
        let inset = wobble.reach();
        Some((corner.x + inset, corner.y + inset).into())
    }

    /// The wobble for a window, if it has one, for drawing.
    pub fn wobble_of(&self, window: &smithay::desktop::Window) -> Option<&Wobble> {
        self.wobbles
            .iter()
            .find(|(have, _)| have == window)
            .map(|(_, wobble)| wobble)
    }

    /// Move every wobble on, and forget the ones that have stopped.
    ///
    /// Returns whether anything is still moving, which is what tells
    /// the backend to ask for another frame.
    pub fn refresh_wobbles(&mut self, now: std::time::Instant) -> bool {
        if self.wobbles.is_empty() {
            // Nothing moving, so the clock restarts from the next
            // wobble rather than measuring from whenever the last one
            // ended, which could be hours ago.
            self.wobble_clock = None;
            return false;
        }
        let elapsed = match self.wobble_clock.replace(now) {
            Some(last) => now.saturating_duration_since(last),
            // The first frame of a wobble has no previous frame to
            // measure from. One frame at 60Hz is the right guess and
            // the only one available.
            None => Duration::from_millis(16),
        };
        let strength = self.wobble_strength();
        // A window that has closed must not keep an entry: the list
        // holds a reference to each, and keeping a dead one alive
        // would be a leak that grows with every window ever opened.
        let alive: Vec<smithay::desktop::Window> = self.space.elements().cloned().collect();
        self.wobbles.retain_mut(|(window, wobble)| {
            if !alive.contains(window) {
                return false;
            }
            wobble.step(elapsed, strength);
            !wobble.settled()
        });
        self.wobble_touching
            .retain(|window| alive.contains(window));
        !self.wobbles.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point<f64, Logical> {
        (x, y).into()
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn size(w: i32, h: i32) -> Size<i32, Logical> {
        (w, h).into()
    }

    /// Run the springs until they stop, or give up.
    fn settle(wobble: &mut Wobble) -> usize {
        for frame in 0..2000 {
            wobble.step(Duration::from_millis(8), 1.0);
            if wobble.settled() {
                return frame;
            }
        }
        panic!("the wobble never settled; reach {}", wobble.reach());
    }

    #[test]
    fn a_window_at_rest_does_not_wobble() {
        let wobble = Wobble::default();
        assert!(wobble.settled());
        assert_eq!(wobble.reach(), 0.0);
    }

    #[test]
    fn dragging_leaves_the_corners_behind() {
        let mut wobble = Wobble::default();
        wobble.dragged(
            (0, 0).into(),
            (40, 0).into(),
            size(400, 300),
            point(0.0, 0.0),
            1.0,
        );
        // Held at the top-left, so that corner keeps up and the far one
        // trails behind, which is the whole look.
        let offsets = wobble.offsets();
        assert!(
            offsets[TOP_LEFT].x.abs() < offsets[BOTTOM_RIGHT].x.abs(),
            "the held corner lagged as much as the far one: {offsets:?}"
        );
        assert!(
            offsets[BOTTOM_RIGHT].x < 0.0,
            "the far corner should trail behind a rightward drag"
        );
        assert!(!wobble.settled());
    }

    #[test]
    fn a_grab_along_the_top_actually_bends_the_window() {
        // The property the whole effect depends on, and the one that a
        // centre grab silently fails to produce: the corners near the
        // hand must lag less than the corners away from it. Four equal
        // offsets are a translation, and a window that slides inside
        // its own frame without changing shape is not a wobble.
        let mut wobble = Wobble::default();
        let size = size(600, 400);
        wobble.dragged((0, 0).into(), (0, 50).into(), size, point(300.0, 0.0), 1.0);
        let offsets = wobble.offsets();
        let top = offsets[TOP_LEFT].y.abs().max(offsets[TOP_RIGHT].y.abs());
        let bottom = offsets[BOTTOM_LEFT].y.abs().min(offsets[BOTTOM_RIGHT].y.abs());
        assert!(
            bottom > top * 1.5,
            "the far corners barely lagged more than the held ones: {offsets:?}"
        );
    }

    #[test]
    fn a_grab_in_the_exact_centre_cannot_bend_a_four_corner_mesh() {
        // Written down because it is a real limit of this model rather
        // than a bug to hunt later: from the centre every corner is the
        // same distance away, so they lag equally and the window
        // translates. Nothing drags from the exact centre — the pointer
        // grabs where it grabs, and the shell interface takes hold of
        // the top — but if something ever does, this is what it gets.
        let mut wobble = Wobble::default();
        let size = size(600, 400);
        wobble.dragged((0, 0).into(), (40, 0).into(), size, point(300.0, 200.0), 1.0);
        let offsets = wobble.offsets();
        for corner in &offsets[1..] {
            assert!(
                (corner.x - offsets[0].x).abs() < 0.001,
                "a centre grab should lag every corner alike: {offsets:?}"
            );
        }
    }

    #[test]
    fn a_wobbling_window_is_both_leaning_and_inset() {
        // The two things anything joined to the window's corner — the
        // notch above all — has to follow. Following only the lean
        // would still leave the notch parted from the window by the
        // width of the inset.
        let mut wobble = Wobble::default();
        wobble.dragged((0, 0).into(), (0, 40).into(), size(600, 400), point(300.0, 0.0), 1.0);
        assert!(
            wobble.offsets()[TOP_LEFT].y.abs() > 0.0,
            "the corner should have leaned"
        );
        assert!(wobble.reach() > 0.0, "a wobbling window is drawn inset");
    }

    /// A drag far enough to push every corner past the limit still
    /// bends the window.
    ///
    /// This is the one that was broken in use. The earlier test
    /// dragged a short distance, so no corner reached the limit and
    /// the lag between them survived. A real drag is not short: it
    /// pushed every corner past the limit, each was clamped on its
    /// own to exactly the limit, and four equal offsets are a
    /// translation, not a bend. The window slid inside its frame and
    /// never wobbled.
    #[test]
    fn a_long_drag_bends_the_window_instead_of_sliding_it() {
        let size = size(680, 470);
        let mut wobble = Wobble::default();
        // Far enough that the uncapped lag of every corner is well
        // past MAX_OFFSET.
        wobble.dragged((0, 0).into(), (0, 400).into(), size, point(340.0, 0.0), 1.0);

        let offsets = wobble.offsets();
        let near = offsets[TOP_LEFT].y.abs();
        let far = offsets[BOTTOM_LEFT].y.abs();
        assert!(near > 0.0, "the near corner should have moved");
        assert!(
            far > near * 1.2,
            "a drag from the top should leave the bottom trailing: \
             near {near:.1}, far {far:.1}"
        );

        // And still within the limit it is given.
        for offset in offsets {
            assert!(
                offset.x.hypot(offset.y) <= MAX_OFFSET + 0.001,
                "a corner reached {:.1}, past the limit of {MAX_OFFSET}",
                offset.x.hypot(offset.y),
            );
        }
    }

    /// However far it is dragged, the shape stays the same shape.
    #[test]
    fn the_limit_scales_the_bend_rather_than_squaring_it_off() {
        let size = size(680, 470);
        let ratio_at = |distance: i32| {
            let mut wobble = Wobble::default();
            wobble.dragged((0, 0).into(), (0, distance).into(), size, point(340.0, 0.0), 1.0);
            let offsets = wobble.offsets();
            offsets[BOTTOM_LEFT].y.abs() / offsets[TOP_LEFT].y.abs()
        };
        // Short enough not to reach the limit, and long enough to go
        // far past it.
        let gentle = ratio_at(20);
        let hard = ratio_at(600);
        assert!(
            (gentle - hard).abs() < 0.01,
            "the bend changed shape when it hit the limit: {gentle:.3} then {hard:.3}"
        );
    }

    #[test]
    fn a_wobble_always_comes_to_rest() {
        let mut wobble = Wobble::default();
        wobble.dragged(
            (0, 0).into(),
            (60, 45).into(),
            size(500, 400),
            point(10.0, 10.0),
            1.0,
        );
        let frames = settle(&mut wobble);
        // Long enough to be seen, short enough not to be a nuisance.
        assert!(
            (5..180).contains(&frames),
            "settled after {frames} frames of 8ms"
        );
        assert_eq!(wobble.reach(), 0.0, "a settled wobble must be exactly flat");
    }

    #[test]
    fn it_overshoots_once_so_it_reads_as_a_spring() {
        let mut wobble = Wobble::default();
        wobble.dragged(
            (0, 0).into(),
            (50, 0).into(),
            size(400, 300),
            point(0.0, 0.0),
            1.0,
        );
        let mut signs = Vec::new();
        let mut last = wobble.offsets()[BOTTOM_RIGHT].x;
        for _ in 0..200 {
            wobble.step(Duration::from_millis(8), 1.0);
            let now = wobble.offsets()[BOTTOM_RIGHT].x;
            if (now > 0.0) != (last > 0.0) && now.abs() > 0.2 {
                signs.push(now);
            }
            last = now;
            if wobble.settled() {
                break;
            }
        }
        assert!(
            !signs.is_empty(),
            "the corner never crossed back: that is a slump, not a spring"
        );
        assert!(
            signs.len() <= 3,
            "it rang {} times, which reads as broken",
            signs.len()
        );
    }

    #[test]
    fn no_corner_ever_strays_further_than_the_limit() {
        let mut wobble = Wobble::default();
        // A drag far larger than any real frame, repeated.
        for _ in 0..50 {
            wobble.dragged(
                (0, 0).into(),
                (4000, 4000).into(),
                size(400, 300),
                point(0.0, 0.0),
                1.0,
            );
        }
        assert!(
            wobble.reach() <= MAX_OFFSET + 0.001,
            "a corner reached {}",
            wobble.reach()
        );
    }

    #[test]
    fn strength_scales_how_far_it_goes() {
        let mut gentle = Wobble::default();
        let mut full = Wobble::default();
        gentle.dragged((0, 0).into(), (60, 0).into(), size(400, 300), point(0.0, 0.0), 0.25);
        full.dragged((0, 0).into(), (60, 0).into(), size(400, 300), point(0.0, 0.0), 1.0);
        assert!(
            gentle.reach() < full.reach(),
            "gentle {} was not less than full {}",
            gentle.reach(),
            full.reach()
        );
    }

    #[test]
    fn at_zero_strength_nothing_happens_at_all() {
        let mut wobble = Wobble::default();
        wobble.dragged((0, 0).into(), (90, 90).into(), size(400, 300), point(0.0, 0.0), 0.0);
        assert!(wobble.settled());
        assert_eq!(wobble.reach(), 0.0);
    }

    #[test]
    fn a_bump_moves_the_corners_but_never_the_window() {
        // The window's own position is not this type's to change: it
        // holds only offsets, and the compositor reads them for
        // drawing and nothing else. What this checks is that a bump
        // disturbs the corners at all, and that it is an impulse —
        // velocity now, displacement later — rather than a jump.
        let mut wobble = Wobble::default();
        wobble.bumped(point(1.0, 0.0), 1.0);
        assert_eq!(wobble.reach(), 0.0, "a bump must not teleport a corner");
        assert!(!wobble.settled(), "a bump must set something moving");
        wobble.step(Duration::from_millis(16), 1.0);
        assert!(wobble.reach() > 0.0, "the impulse never became movement");
        settle(&mut wobble);
    }

    #[test]
    fn a_bump_settles_too() {
        let mut wobble = Wobble::default();
        wobble.bumped(point(-1.0, 0.3), 1.0);
        let frames = settle(&mut wobble);
        assert!(frames < 180, "a bump took {frames} frames to settle");
    }

    #[test]
    fn a_bump_with_no_direction_is_ignored() {
        let mut wobble = Wobble::default();
        wobble.bumped(point(0.0, 0.0), 1.0);
        assert!(wobble.settled());
    }

    #[test]
    fn a_long_pause_starts_from_rest_rather_than_exploding() {
        let mut wobble = Wobble::default();
        wobble.dragged((0, 0).into(), (40, 0).into(), size(400, 300), point(0.0, 0.0), 1.0);
        wobble.step(Duration::from_secs(90), 1.0);
        assert!(wobble.settled());
        assert_eq!(wobble.reach(), 0.0);
    }

    #[test]
    fn a_slow_frame_is_integrated_in_pieces() {
        // One 100ms step and twelve 8ms steps should end up in roughly
        // the same place. Integrated in one jump they would not.
        let mut chunked = Wobble::default();
        let mut stepped = Wobble::default();
        for wobble in [&mut chunked, &mut stepped] {
            wobble.dragged((0, 0).into(), (40, 0).into(), size(400, 300), point(0.0, 0.0), 1.0);
        }
        chunked.step(Duration::from_millis(96), 1.0);
        for _ in 0..12 {
            stepped.step(Duration::from_millis(8), 1.0);
        }
        let a = chunked.offsets()[BOTTOM_RIGHT].x;
        let b = stepped.offsets()[BOTTOM_RIGHT].x;
        assert!(
            (a - b).abs() < 2.0,
            "one long step gave {a} and twelve short ones {b}"
        );
    }

    #[test]
    fn the_push_is_away_from_the_window_doing_the_pushing() {
        // Mover on the left, other on the right: the push is rightward.
        let direction = push_direction(rect(0, 0, 100, 100), rect(80, 0, 100, 100));
        assert!(direction.x > 0.0, "{direction:?}");
        assert_eq!(direction.y, 0.0);

        let upward = push_direction(rect(0, 100, 100, 100), rect(0, 20, 100, 100));
        assert!(upward.y < 0.0, "{upward:?}");
    }

    #[test]
    fn two_windows_in_the_same_place_still_give_a_direction() {
        let direction = push_direction(rect(0, 0, 100, 100), rect(0, 0, 100, 100));
        assert!(direction.x != 0.0 || direction.y != 0.0);
    }

    #[test]
    fn touching_is_only_true_when_they_actually_overlap() {
        assert!(touching(rect(0, 0, 100, 100), rect(50, 50, 100, 100)));
        assert!(!touching(rect(0, 0, 100, 100), rect(200, 0, 100, 100)));
        // Edge to edge is not an overlap: a window placed exactly
        // beside another must not set it wobbling.
        assert!(!touching(rect(0, 0, 100, 100), rect(100, 0, 100, 100)));
    }
}
