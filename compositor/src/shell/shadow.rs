//! The drop shadow under a window.
//!
//! # Why a window needs one
//!
//! BitUI draws no frame around a window: no titlebar, no border, nothing but
//! the application's own pixels with their corners rounded off. That is the
//! point of a seamless window, and it leaves one problem behind. A grey
//! editor in front of a grey editor, or any window at all in front of a
//! wallpaper close to its own colour, has nothing to say where one ends and
//! the next begins. The shadow is the only thing left doing that job, which
//! is why ARCHITECTURE.md §4 calls it a correctness requirement rather than
//! decoration.
//!
//! # Why it is a nine-slice
//!
//! The obvious implementation — paint each window a shadow its own size —
//! costs a buffer bigger than the window for every window on screen. A
//! 1600×1000 window would carry six megabytes of mostly-transparent pixels,
//! and BitUI's entire budget is twenty-five (ARCHITECTURE.md §11).
//!
//! So the shadow is painted *once*, into a square atlas a few dozen pixels on
//! a side, and drawn as nine pieces: four corners at their natural size, four
//! edges each stretched from a single row or column, and a middle that is
//! never drawn at all because the window covers it. Every window on every
//! screen shares the one atlas. It costs about fourteen kilobytes, and it
//! does not grow when a window is resized — only the destination rectangles
//! change, and those are integers.
//!
//! # Why it is computed rather than blurred
//!
//! There is no blur in [`crate::shell::draw`], and a Gaussian over even a
//! small atlas is a lot of passes to write and to run. A shadow is a shape
//! whose distance field is known exactly, so each pixel's alpha is evaluated
//! straight from the distance to the rounded rectangle. That is one pass, it
//! is exact at every radius, and it cannot band the way a cheap iterated box
//! blur does.

use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::shell::draw::canvas::{Canvas, Rgba};

/// The shape and softness of the shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// The corner radius of the shadow's own shape.
    ///
    /// The window's corner radius plus [`Self::spread`], so the shadow's
    /// curve sits concentric with the window's rather than cutting across
    /// it.
    pub radius: i32,
    /// How far the shadow fades out beyond its shape.
    pub blur: i32,
    /// How much larger than the window the shape is, before blurring.
    pub spread: i32,
    /// How far down the shadow is offset, so the light reads as overhead.
    pub offset_y: i32,
    /// The darkest the shadow ever gets, under the centre of the window.
    pub alpha: f32,
}

impl Metrics {
    /// The shadow for a window with this corner radius, in a theme this
    /// dark.
    ///
    /// `offset_y` is clamped to the window's corner radius. Past that the
    /// shadow's bottom edge strip would begin below the window's own bottom
    /// edge, leaving an undrawn band between the two — the middle of the
    /// nine-slice is skipped, so nothing else would cover it. See
    /// [`pieces`].
    pub fn new(window_corner: i32, dark: bool) -> Self {
        let spread = 1;
        Self {
            radius: window_corner.max(0) + spread,
            blur: 18,
            spread,
            offset_y: 7.min(window_corner.max(0)),
            // A shadow on a dark desktop has less room to darken before it
            // reads as a black smear, and needs less to separate a light
            // window from what is behind it.
            alpha: if dark { 0.44 } else { 0.26 },
        }
    }

    /// How big a corner tile is: the curve plus the whole fade beyond it.
    pub fn corner(&self) -> i32 {
        self.radius + self.blur
    }

    /// The atlas is square, two corners plus the one stretchable pixel
    /// between them.
    pub fn atlas_side(&self) -> i32 {
        2 * self.corner() + 1
    }

    /// How far the shadow reaches outside the window on each side.
    pub fn reach(&self) -> i32 {
        self.blur + self.spread
    }
}

/// The rectangle the whole shadow occupies, for a window at `frame`.
pub fn outer(frame: Rectangle<i32, Logical>, m: &Metrics) -> Rectangle<i32, Logical> {
    let reach = m.reach();
    Rectangle::new(
        Point::from((frame.loc.x - reach, frame.loc.y - reach + m.offset_y)),
        Size::from((frame.size.w + 2 * reach, frame.size.h + 2 * reach)),
    )
}

/// One piece of the nine-slice: where to read it, and where to put it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    /// Where in the atlas this piece comes from.
    pub src: Rectangle<i32, Logical>,
    /// Where on the screen it goes. For an edge this is longer than `src`,
    /// and the renderer stretches the single row or column to fill it.
    pub dst: Rectangle<i32, Logical>,
}

/// The pieces to draw for a window at `frame`.
///
/// Eight of them in the ordinary case. The middle is left out: the window is
/// drawn over it, so filling it would be invisible at best, and would darken
/// the window itself if it happened to be translucent.
///
/// A window too small to hold two corner tiles gets the whole atlas scaled
/// into place as a single piece instead. Slicing it would need edge pieces
/// of negative length, and the alternative — overlapping the corners — makes
/// the shadow twice as dark where they meet.
pub fn pieces(frame: Rectangle<i32, Logical>, m: &Metrics) -> Vec<Piece> {
    let out = outer(frame, m);
    let c = m.corner();
    let side = m.atlas_side();

    if out.size.w <= 2 * c || out.size.h <= 2 * c {
        return vec![Piece {
            src: Rectangle::new(Point::from((0, 0)), Size::from((side, side))),
            dst: out,
        }];
    }

    // The atlas is [corner | 1 | corner] on each axis.
    let far = c + 1;
    let mid_w = out.size.w - 2 * c;
    let mid_h = out.size.h - 2 * c;
    let (l, t) = (out.loc.x, out.loc.y);
    let (r, b) = (out.loc.x + out.size.w - c, out.loc.y + out.size.h - c);

    let at = |sx, sy, sw, sh, dx, dy, dw, dh| Piece {
        src: Rectangle::new(Point::from((sx, sy)), Size::from((sw, sh))),
        dst: Rectangle::new(Point::from((dx, dy)), Size::from((dw, dh))),
    };

    vec![
        // Corners, at their own size.
        at(0, 0, c, c, l, t, c, c),
        at(far, 0, c, c, r, t, c, c),
        at(0, far, c, c, l, b, c, c),
        at(far, far, c, c, r, b, c, c),
        // Edges, each stretched from one row or column.
        at(c, 0, 1, c, l + c, t, mid_w, c),
        at(c, far, 1, c, l + c, b, mid_w, c),
        at(0, c, c, 1, l, t + c, c, mid_h),
        at(far, c, c, 1, r, t + c, c, mid_h),
    ]
}

/// How dark the shadow is `distance` outside its shape.
///
/// One at the shape's edge and inside it, nothing at all once the fade has
/// run its course, and smooth at both ends — a linear ramp leaves a visible
/// crease where it meets the untouched desktop.
fn falloff(distance: f32, blur: f32) -> f32 {
    if blur <= 0.0 {
        return if distance <= 0.0 { 1.0 } else { 0.0 };
    }
    let t = (1.0 - distance / blur).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Signed distance from `p` to a rounded rectangle centred on the origin.
///
/// Negative inside it. The standard formulation: push the point into the
/// first quadrant, measure against the rectangle shrunk by the corner
/// radius, then subtract the radius back off.
fn rounded_rect_distance(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let qx = px.abs() - (half_w - radius);
    let qy = py.abs() - (half_h - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

/// Paint the atlas.
///
/// The shape sits inset by `blur` on every side, so the fade has exactly its
/// own width to run out in before it reaches the edge of the buffer and gets
/// cut off.
pub fn paint_atlas(canvas: &mut Canvas<'_>, m: &Metrics) {
    canvas.clear();
    let side = m.atlas_side() as f32;
    let centre = side / 2.0;
    // The shape spans `blur`..`side - blur`, so its half-extent is what is
    // left after taking the fade off both sides.
    let half = centre - m.blur as f32;
    let radius = (m.radius as f32).clamp(0.0, half.max(0.0));
    let blur = m.blur as f32;

    for y in 0..m.atlas_side() {
        for x in 0..m.atlas_side() {
            let distance = rounded_rect_distance(
                x as f32 + 0.5 - centre,
                y as f32 + 0.5 - centre,
                half,
                half,
                radius,
            );
            let alpha = m.alpha * falloff(distance, blur);
            if alpha > 0.0 {
                canvas.blend(x, y, Rgba::new(0.0, 0.0, 0.0, alpha));
            }
        }
    }
}

/// Where the notch is on screen, for a window at `frame` revealed this far.
///
/// `None` when there is no notch out to cast a shadow at all.
///
/// This has to mirror `controls::paint::paint_controls` exactly, because a
/// shadow is only ever right if it is the shadow of what was actually
/// drawn. That painter does two things this one must copy. It returns
/// without drawing anything when the quantised reveal is zero — so a hidden
/// notch casts nothing, rather than casting the shadow of a notch that is
/// not there. And it slides the notch up out of the window's own top edge
/// as the reveal runs, so how much of it is showing, and therefore how much
/// of it can cast, depends on how far out it is.
///
/// The reveal must be the *quantised* one the painter used
/// ([`crate::shell::controls::paint::quantised`]), or the shadow describes
/// a notch a pixel or two from the one on screen.
pub fn notch_rect(
    frame: Rectangle<i32, Logical>,
    controls: &crate::shell::controls::geometry::Metrics,
    reveal: f32,
) -> Option<Rectangle<i32, Logical>> {
    if reveal <= 0.0 {
        return None;
    }
    let height = controls.height;
    let shift = crate::shell::controls::reveal_shift(height, reveal);
    let showing = height - shift;
    if showing <= 0 {
        return None;
    }
    Some(Rectangle::new(
        Point::from((frame.loc.x, frame.loc.y - showing)),
        Size::from((controls.notch_rect().size.w.max(1), showing)),
    ))
}

impl crate::state::BitUiState {
    /// The shadow metrics in force, or `None` when shadows are off.
    ///
    /// Keyed off the window corner radius and the theme, both of which can
    /// change while the compositor is running.
    pub fn shadow_metrics(&self) -> Option<Metrics> {
        if !self.config.appearance.window_shadow {
            return None;
        }
        Some(Metrics::new(
            self.config.appearance.window_corner_radius,
            self.palette_is_dark,
        ))
    }

    /// Paint the shadow atlas if it is not already the one wanted.
    ///
    /// Called once a frame beside the other refreshes. Repaints only when
    /// the radius or the theme changes, so on an ordinary frame it does
    /// nothing at all.
    pub fn refresh_shadow(&mut self) {
        let Some(metrics) = self.shadow_metrics() else {
            return;
        };
        let side = metrics.atlas_side();
        self.shadow.ensure(side, side, &metrics, |canvas| {
            paint_atlas(canvas, &metrics);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((200, 150)), Size::from((w, h)))
    }

    fn metrics() -> Metrics {
        Metrics::new(10, true)
    }

    /// The whole reason the shadow is not painted per window: the atlas is a
    /// fixed, tiny cost no matter how big the desktop or the windows get.
    #[test]
    fn the_atlas_stays_small_however_big_the_window_is() {
        let m = metrics();
        let bytes = m.atlas_side() * m.atlas_side() * 4;
        assert!(
            bytes < 32 * 1024,
            "{} bytes is too much to pay per theme",
            bytes
        );
    }

    #[test]
    fn the_pieces_cover_the_whole_shadow_but_never_the_middle_of_it() {
        let m = metrics();
        let f = frame(800, 600);
        let out = outer(f, &m);
        let pieces = pieces(f, &m);
        assert_eq!(pieces.len(), 8);

        for piece in &pieces {
            assert!(piece.src.loc.x >= 0 && piece.src.loc.y >= 0);
            assert!(
                piece.src.loc.x + piece.src.size.w <= m.atlas_side(),
                "{piece:?} reads off the atlas"
            );
            assert!(piece.src.loc.y + piece.src.size.h <= m.atlas_side());
            assert!(piece.dst.size.w > 0 && piece.dst.size.h > 0, "{piece:?}");
            // Every piece lies inside the shadow's own bounds.
            assert!(piece.dst.loc.x >= out.loc.x && piece.dst.loc.y >= out.loc.y);
            assert!(piece.dst.loc.x + piece.dst.size.w <= out.loc.x + out.size.w);
            assert!(piece.dst.loc.y + piece.dst.size.h <= out.loc.y + out.size.h);
        }

        // The four edges and four corners between them reach every side.
        let left = pieces.iter().map(|p| p.dst.loc.x).min().unwrap();
        let top = pieces.iter().map(|p| p.dst.loc.y).min().unwrap();
        let right = pieces.iter().map(|p| p.dst.loc.x + p.dst.size.w).max().unwrap();
        let bottom = pieces.iter().map(|p| p.dst.loc.y + p.dst.size.h).max().unwrap();
        assert_eq!((left, top), (out.loc.x, out.loc.y));
        assert_eq!(right, out.loc.x + out.size.w);
        assert_eq!(bottom, out.loc.y + out.size.h);
    }

    /// The middle is skipped because the window covers it — so the pieces
    /// must actually reach the window on every side, or there is a band of
    /// missing shadow where neither the window nor a piece is drawn.
    #[test]
    fn no_band_of_shadow_is_left_undrawn_around_the_window() {
        for corner in [0, 4, 10, 16, 24] {
            let m = Metrics::new(corner, true);
            let f = frame(640, 480);
            let pieces = pieces(f, &m);
            let covers = |x: i32, y: i32| {
                pieces
                    .iter()
                    .any(|p| p.dst.contains(Point::<i32, Logical>::from((x, y))))
            };
            let inside_window = |x: i32, y: i32| f.contains(Point::<i32, Logical>::from((x, y)));

            let out = outer(f, &m);
            for x in out.loc.x..out.loc.x + out.size.w {
                for y in out.loc.y..out.loc.y + out.size.h {
                    assert!(
                        covers(x, y) || inside_window(x, y),
                        "corner {corner}: ({x},{y}) is neither shadow nor window"
                    );
                }
            }
        }
    }

    /// A window smaller than two corner tiles cannot be sliced, and must not
    /// produce pieces of negative length.
    #[test]
    fn a_tiny_window_gets_the_atlas_scaled_rather_than_sliced() {
        let m = metrics();
        let pieces = pieces(frame(8, 8), &m);
        assert_eq!(pieces.len(), 1, "one scaled piece, not eight broken ones");
        assert_eq!(pieces[0].dst, outer(frame(8, 8), &m));
    }

    #[test]
    fn every_window_size_produces_pieces_that_make_sense() {
        let m = metrics();
        for w in [1, 2, 20, 59, 60, 61, 120, 3840] {
            for h in [1, 2, 20, 59, 60, 61, 120, 2160] {
                for piece in pieces(frame(w, h), &m) {
                    assert!(piece.src.size.w > 0 && piece.src.size.h > 0, "{w}x{h}");
                    assert!(piece.dst.size.w > 0 && piece.dst.size.h > 0, "{w}x{h}");
                }
            }
        }
    }

    /// The shadow hangs below the window rather than ringing it evenly,
    /// which is what makes it read as a window lifted off the desktop
    /// rather than a glow.
    #[test]
    fn the_shadow_sits_lower_than_the_window_it_belongs_to() {
        let m = metrics();
        let f = frame(400, 300);
        let out = outer(f, &m);
        let above = f.loc.y - out.loc.y;
        let below = (out.loc.y + out.size.h) - (f.loc.y + f.size.h);
        assert!(below > above, "{below} below vs {above} above");
    }

    /// The offset cannot be allowed past the corner radius: the bottom
    /// strip would start below the window's own bottom edge and leave a gap
    /// the skipped middle does not cover.
    #[test]
    fn the_offset_never_opens_a_gap_under_the_window() {
        for corner in [0, 1, 3, 7, 10, 40] {
            let m = Metrics::new(corner, true);
            assert!(
                m.offset_y + m.spread <= m.radius,
                "corner {corner}: offset {} would leave a gap",
                m.offset_y
            );
        }
    }

    #[test]
    fn the_shadow_is_darkest_in_the_middle_and_gone_at_the_edge() {
        let m = metrics();
        let side = m.atlas_side();
        let mut data = vec![0u8; (side * side * 4) as usize];
        let mut canvas = Canvas::new(&mut data, side, side).unwrap();
        paint_atlas(&mut canvas, &m);

        let middle = canvas.pixel(side / 2, side / 2).unwrap();
        let corner = canvas.pixel(0, 0).unwrap();
        assert!(
            (middle.a - m.alpha).abs() < 0.02,
            "the middle should be the full {} , was {}",
            m.alpha,
            middle.a
        );
        assert!(corner.a < 0.01, "the corner should have faded out: {}", corner.a);
    }

    /// Banding and hard edges are what a cheap shadow looks like. Stepping
    /// along the fade, the alpha has to fall without ever jumping.
    #[test]
    fn the_fade_is_smooth_the_whole_way_out() {
        let m = metrics();
        let side = m.atlas_side();
        let mut data = vec![0u8; (side * side * 4) as usize];
        let mut canvas = Canvas::new(&mut data, side, side).unwrap();
        paint_atlas(&mut canvas, &m);

        let mid = side / 2;
        let mut last = canvas.pixel(mid, mid).unwrap().a;
        for y in mid..side {
            let a = canvas.pixel(mid, y).unwrap().a;
            assert!(a <= last + 0.01, "alpha rose at y={y}: {last} then {a}");
            assert!(
                (last - a) < 0.1,
                "a step of {} at y={y} would band visibly",
                last - a
            );
            last = a;
        }
        assert!(last < 0.01, "the fade should reach nothing by the edge");
    }

    /// A notch nobody can see must not cast anything.
    ///
    /// The painter draws nothing at all at a reveal of zero, so a shadow
    /// there is the shadow of an object that is not on screen — a dark
    /// smudge floating above the top-left corner of every window with the
    /// controls hidden, which is the default.
    #[test]
    fn a_hidden_notch_casts_no_shadow() {
        let controls = crate::shell::controls::geometry::Metrics::new(28);
        let frame = frame(800, 600);
        assert_eq!(notch_rect(frame, &controls, 0.0), None);
        assert_eq!(notch_rect(frame, &controls, -1.0), None);
        assert!(notch_rect(frame, &controls, 0.05).is_some(), "but a notch on its way out does");
    }

    /// And the further out it is, the more of it there is to cast.
    #[test]
    fn the_notch_casts_more_the_further_out_it_comes() {
        let controls = crate::shell::controls::geometry::Metrics::new(28);
        let frame = frame(800, 600);
        let mut last = 0;
        for step in 1..=32 {
            let reveal = step as f32 / 32.0;
            let rect = notch_rect(frame, &controls, reveal).expect("out at {reveal}");
            assert!(rect.size.h >= last, "shrank at {reveal}");
            // Its bottom edge never parts from the window's top edge.
            assert_eq!(rect.loc.y + rect.size.h, frame.loc.y);
            last = rect.size.h;
        }
        assert_eq!(last, controls.height, "fully out, it is the whole band");
    }

    #[test]
    fn a_light_desktop_gets_a_lighter_shadow_than_a_dark_one() {
        assert!(Metrics::new(10, false).alpha < Metrics::new(10, true).alpha);
    }
}
