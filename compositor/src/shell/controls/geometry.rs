//! Where the four window controls are, and what a point on a window hits.
//!
//! Pure geometry: no Wayland, no GPU, no state. Hit-testing is the part of
//! this that is easy to get subtly wrong — a button one pixel off, or a hit
//! target overlapping its neighbour, means the user force-kills an
//! application when they meant to close a window. So it lives here on its own
//! and is tested directly.
//!
//! BitUI reserves no space above a window (see the module docs): the controls
//! are an overlay on the window's own top-left corner. Rectangles returned by
//! the `button_*` functions are **overlay-local** — relative to the top-left
//! of that overlay, which is also the top-left of the window.

use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge;
use smithay::utils::{Logical, Point, Rectangle, Size};

/// The three controls, in BitUI's fixed order: RED → YELLOW → GREEN.
///
/// The order is a design decision, not a preference, so it is encoded in the
/// type rather than in configuration.
///
/// # Where the fourth one went
///
/// BitUI used to have a fourth control, a grey one, for the ordinary close,
/// with RED reserved for force-quit. Four controls is one more than any
/// window needs, and the grey one read as disabled next to the three
/// coloured ones. So RED is the ordinary close, as it is everywhere else,
/// and force-quit is the same button **held down** — see
/// [`HOLD_TO_KILL`](crate::shell::controls::HOLD_TO_KILL). Holding a button
/// for the best part of two seconds while it fills in front of you is a
/// better confirmation than a dialog that is dismissed by reflex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    /// RED. An ordinary close request; the application decides what happens.
    /// Held down, it force-quits instead.
    Close,
    /// YELLOW. Minimize.
    Minimize,
    /// GREEN. Zoom (maximize / restore).
    Zoom,
}

impl Control {
    /// Left to right, always.
    pub const ORDER: [Control; 3] = [Control::Close, Control::Minimize, Control::Zoom];

    /// Position in the row, 0 for the leftmost.
    pub fn index(self) -> i32 {
        match self {
            Control::Close => 0,
            Control::Minimize => 1,
            Control::Zoom => 2,
        }
    }

    /// For logs and the D-Bus interface.
    pub fn name(self) -> &'static str {
        match self {
            Control::Close => "close",
            Control::Minimize => "minimize",
            Control::Zoom => "zoom",
        }
    }
}

/// What a point on or around a decorated window hits.
///
/// There is no `Titlebar` arm, because there is no titlebar: a point that is
/// not on a control and not in the resize halo belongs to the application.
/// Moving a window is `Super`+drag, handled in `input::frame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameHit {
    /// One of the four controls.
    Control(Control),
    /// The resize halo around the window edge.
    Resize(ResizeEdgeBits),
}

/// A resize edge as a plain bitfield, so it can be compared in tests.
/// `ResizeEdge` itself is a protocol enum without `PartialEq` for combinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizeEdgeBits(pub u32);

impl ResizeEdgeBits {
    pub const NONE: Self = Self(0);
    pub const TOP: Self = Self(1);
    pub const BOTTOM: Self = Self(2);
    pub const LEFT: Self = Self(4);
    pub const RIGHT: Self = Self(8);

    pub fn to_resize_edge(self) -> ResizeEdge {
        ResizeEdge::try_from(self.0).unwrap_or(ResizeEdge::None)
    }

    /// Is `other` among these edges?
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// These edges plus `other`.
    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Control proportions, derived from one configured band height so a user who
/// changes `controls_height` gets controls that still look right rather than
/// ones at the wrong size or spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    /// Height of the band the controls are centred in, measured down from the
    /// top edge of the window. Nothing is painted across it — it exists only
    /// to place the circles and to size their buffer.
    pub height: i32,
    /// Diameter of a control's painted circle.
    pub diameter: i32,
    /// Gap between adjacent circles.
    pub gap: i32,
    /// Distance from the window's left edge to the first circle.
    pub left_margin: i32,
    /// How far outside its circle a control still responds. Generous hit
    /// targets are a usability requirement, not a decoration.
    pub hit_padding: i32,
    /// Width of the invisible band around the window where a drag resizes it.
    /// Server-side decorations are the only frame these windows have, so
    /// without this a client that draws no resize handles of its own could
    /// not be resized at all.
    pub resize_halo: i32,
    /// Radius of the concave fillet where the notch rejoins the window's top
    /// edge. This is the whole difference between a shape that looks grown
    /// out of the window and one that looks stuck onto it.
    pub notch_fillet: i32,
    /// Bare notch to the right of the last control, for dragging the window
    /// by. Every seamless window needs somewhere to take hold of that is
    /// not the application's own content, and this is BitUI's: the strip is
    /// already the compositor's pixels, so a drag there can never be
    /// swallowed by a client that treats the whole of itself as a canvas.
    pub drag_space: i32,
}

/// The band height BitUI was designed against; every proportion below is
/// expressed relative to it so other heights scale rather than break.
const REFERENCE_HEIGHT: i32 = 28;

impl Metrics {
    pub fn new(band_height: i32) -> Self {
        // A band shorter than this cannot hold a legible control row.
        let height = band_height.clamp(18, 200);
        let scale = |reference: i32| {
            // Round to nearest rather than truncating, so a 29px bar does not
            // get the same buttons as a 28px one.
            (reference * height + REFERENCE_HEIGHT / 2) / REFERENCE_HEIGHT
        };
        // 12px circles 8px apart, 13px in from the left edge, within a 28px
        // band: the proportions of a modern macOS window, which is what
        // BitUI's look follows.
        let diameter = scale(12).clamp(8, height - 4);
        Self {
            height,
            diameter,
            gap: scale(8).max(2),
            left_margin: scale(13).max(3),
            hit_padding: scale(3).max(1),
            resize_halo: 6,
            notch_fillet: scale(7).max(2),
            drag_space: scale(40).max(12),
        }
    }

    /// Where the row of controls ends, measured from the window's left edge.
    pub fn controls_width(&self) -> i32 {
        let count = Control::ORDER.len() as i32;
        self.left_margin + count * self.diameter + (count - 1) * self.gap
    }

    /// The notch: the shape the four controls sit on.
    ///
    /// It sits **above** the window's top edge, not over its content, so an
    /// application loses no pixels to it at all. Its origin is therefore
    /// negative in window coordinates: `(0, -height)`.
    ///
    /// Its width is the control row plus a margin on the right to match the
    /// one on the left, so the controls sit centred in it. See
    /// `paint::paint_notch` for the shape and why it exists.
    pub fn notch_rect(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(
            Point::from((0, -self.height)),
            Size::from((
                self.controls_width() + self.left_margin + self.drag_space,
                self.height,
            )),
        )
    }

    /// The part of the notch that is a handle rather than a control: from
    /// the end of the control row to the end of the notch.
    pub fn drag_rect(&self) -> Rectangle<i32, Logical> {
        let notch = self.notch_rect();
        let from = self.controls_width() + self.hit_padding;
        Rectangle::new(
            Point::from((from, notch.loc.y)),
            Size::from(((notch.size.w - from).max(0), notch.size.h)),
        )
    }

    /// Is this overlay-local point on the drag handle — the bare part of
    /// the notch, past the last control?
    pub fn drag_contains(&self, window_corner: i32, point: Point<f64, Logical>) -> bool {
        self.notch_contains(window_corner, point)
            && point.x >= (self.controls_width() + self.hit_padding) as f64
    }

    /// The overlay buffer's size.
    ///
    /// Wider than the notch by one fillet: the concave curve that rejoins the
    /// window's top edge bulges out to the right of the notch proper, and it
    /// has to be painted somewhere.
    pub fn overlay_size(&self) -> Size<i32, Logical> {
        let notch = self.notch_rect().size;
        Size::from((notch.w + self.notch_fillet, notch.h))
    }

    /// The corner radius the notch's top corners should use.
    ///
    /// The window's own, but never more than the notch can carry: a radius
    /// larger than the notch is tall would curve its whole top away and
    /// leave the controls hanging off the edge of it.
    pub fn corner_radius_for(&self, window_corner: i32) -> i32 {
        window_corner.clamp(0, (self.height / 2).max(0))
    }

    /// Is this overlay-local point on the notch?
    ///
    /// Exact against the curves rather than against the bounding box. The
    /// two top corners are cut away, and so is everything right of the notch
    /// except the fillet itself — a click there is a click on the desktop
    /// above the window, not on BitUI's chrome.
    pub fn notch_contains(
        &self,
        window_corner: i32,
        point: Point<f64, Logical>,
    ) -> bool {
        let rect = self.notch_rect();
        let (w, h) = (rect.size.w as f64, rect.size.h as f64);
        let fillet = self.notch_fillet as f64;
        let (x, y) = (point.x, point.y);
        if x < 0.0 || y < 0.0 || y >= h || x >= w + fillet {
            return false;
        }

        // Right of the notch proper only the fillet is BitUI's. The fillet
        // is concave, so its arc is centred on the *far* corner of its own
        // square — at (w + fillet, h - fillet) — and the solid part is the
        // corner outside that circle, nearest where the notch meets the
        // window. Centring it on the near corner would carve out exactly the
        // wedge the fillet is there to fill.
        if x >= w {
            if y < h - fillet {
                return false;
            }
            let (dx, dy) = (x - (w + fillet), y - (h - fillet));
            return dx * dx + dy * dy >= fillet * fillet;
        }

        // The two top corners are convex, so the solid part is inside.
        let corner = self.corner_radius_for(window_corner) as f64;
        if corner > 0.0 {
            for cx in [corner, w - corner] {
                let in_quadrant = if cx < w / 2.0 { x < cx } else { x > cx };
                if in_quadrant && y < corner {
                    let (dx, dy) = (x - cx, y - corner);
                    if dx * dx + dy * dy > corner * corner {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// The painted circle for a control, overlay-local.
pub fn button_circle(m: &Metrics, control: Control) -> Rectangle<i32, Logical> {
    let x = m.left_margin + control.index() * (m.diameter + m.gap);
    let y = (m.height - m.diameter) / 2;
    Rectangle::new(
        Point::from((x, y)),
        Size::from((m.diameter, m.diameter)),
    )
}

/// The area that responds to a click for a control, overlay-local.
///
/// Wider than the circle, but never wide enough to reach a neighbour: the
/// padding is capped at half the gap so two controls can never both claim the
/// same pixel.
pub fn button_hit(m: &Metrics, control: Control) -> Rectangle<i32, Logical> {
    let padding = m.hit_padding.min(m.gap / 2);
    let circle = button_circle(m, control);
    Rectangle::new(
        Point::from((circle.loc.x - padding, circle.loc.y - padding)),
        Size::from((
            circle.size.w + 2 * padding,
            circle.size.h + 2 * padding,
        )),
    )
}

/// Which control, if any, is under an overlay-local point.
pub fn control_at(m: &Metrics, point: Point<f64, Logical>) -> Option<Control> {
    Control::ORDER
        .into_iter()
        .find(|control| button_hit(m, *control).to_f64().contains(point))
}

/// Where the controls are drawn for a window with this geometry.
///
/// Flush with the window's own top-left corner, because the window *is* the
/// frame: BitUI adds nothing above it to be flush with.
pub fn overlay_rect(
    geometry: Rectangle<i32, Logical>,
    m: &Metrics,
    notch: bool,
) -> Rectangle<i32, Logical> {
    if notch {
        // Above the window's top edge, so it covers none of its content.
        Rectangle::new(geometry.loc + m.notch_rect().loc, m.overlay_size())
    } else {
        // Seamless: the controls float on the application's own pixels, and
        // the buffer is only as big as the controls themselves.
        Rectangle::new(
            geometry.loc,
            Size::from((m.controls_width() + m.left_margin, m.height)),
        )
    }
}

/// The frame plus its invisible resize halo.
pub fn halo_rect(frame: Rectangle<i32, Logical>, m: &Metrics) -> Rectangle<i32, Logical> {
    Rectangle::new(
        Point::from((frame.loc.x - m.resize_halo, frame.loc.y - m.resize_halo)),
        Size::from((
            frame.size.w + 2 * m.resize_halo,
            frame.size.h + 2 * m.resize_halo,
        )),
    )
}

/// Which window edge a point in the resize halo is dragging.
///
/// Returns `None` for a point inside the frame or outside the halo. Corners
/// come back as two bits, which is what makes a corner drag move both edges.
pub fn resize_edge_at(
    frame: Rectangle<i32, Logical>,
    m: &Metrics,
    point: Point<f64, Logical>,
) -> Option<ResizeEdgeBits> {
    let halo = halo_rect(frame, m);
    if !halo.to_f64().contains(point) || frame.to_f64().contains(point) {
        return None;
    }

    // Corner zones are as deep as the halo along both axes, so the corner is
    // a square rather than a single pixel.
    let reach = m.resize_halo as f64;
    let mut edges = ResizeEdgeBits::NONE;
    if point.y < frame.loc.y as f64 + reach {
        edges = edges.with(ResizeEdgeBits::TOP);
    }
    if point.y > (frame.loc.y + frame.size.h) as f64 - reach {
        edges = edges.with(ResizeEdgeBits::BOTTOM);
    }
    if point.x < frame.loc.x as f64 + reach {
        edges = edges.with(ResizeEdgeBits::LEFT);
    }
    if point.x > (frame.loc.x + frame.size.w) as f64 - reach {
        edges = edges.with(ResizeEdgeBits::RIGHT);
    }

    (edges != ResizeEdgeBits::NONE).then_some(edges)
}

/// What a point hits on a decorated window, given the window's geometry in
/// the same coordinate space as `point`.
///
/// `None` means the point belongs to the application — which is now almost
/// everywhere, since the only pixels BitUI takes from a window are the four
/// control hit areas in its top-left corner.
pub fn frame_hit(
    geometry: Rectangle<i32, Logical>,
    m: &Metrics,
    notch: bool,
    point: Point<f64, Logical>,
) -> Option<FrameHit> {
    let overlay = overlay_rect(geometry, m, notch);
    if overlay.to_f64().contains(point) {
        let local = point - overlay.loc.to_f64();
        if let Some(control) = control_at(m, local) {
            return Some(FrameHit::Control(control));
        }
    }
    resize_edge_at(geometry, m, point).map(FrameHit::Resize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics::new(28)
    }

    /// A 800x600 client area at (100, 150). Its titlebar is therefore the
    /// strip from y=122 to y=150.
    fn geometry() -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((100, 150)), Size::from((800, 600)))
    }

    #[test]
    fn the_controls_are_in_bitui_order_left_to_right() {
        let m = metrics();
        let xs: Vec<i32> = Control::ORDER
            .into_iter()
            .map(|c| button_circle(&m, c).loc.x)
            .collect();
        assert!(
            xs.windows(2).all(|w| w[0] < w[1]),
            "controls are not left to right: {xs:?}"
        );
        assert_eq!(
            Control::ORDER,
            [Control::Close, Control::Minimize, Control::Zoom],
            "the order RED, YELLOW, GREEN is a design decision and must not change"
        );
    }

    #[test]
    fn the_circles_fit_inside_the_band_and_do_not_touch() {
        let m = metrics();
        for control in Control::ORDER {
            let c = button_circle(&m, control);
            assert!(c.loc.y >= 0 && c.loc.y + c.size.h <= m.height, "{control:?} overflows");
        }
        for pair in Control::ORDER.windows(2) {
            let left = button_circle(&m, pair[0]);
            let right = button_circle(&m, pair[1]);
            assert!(
                left.loc.x + left.size.w < right.loc.x,
                "{:?} and {:?} touch",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn hit_targets_never_overlap_at_any_height() {
        // The dangerous failure: an enlarged hit target reaching its
        // neighbour, so a click meant for GREY lands on RED.
        for height in 18..=120 {
            let m = Metrics::new(height);
            for pair in Control::ORDER.windows(2) {
                let left = button_hit(&m, pair[0]);
                let right = button_hit(&m, pair[1]);
                assert!(
                    left.loc.x + left.size.w <= right.loc.x,
                    "at height {height}, {:?} and {:?} hit areas overlap",
                    pair[0],
                    pair[1]
                );
            }
        }
    }

    #[test]
    fn hit_targets_are_at_least_as_big_as_the_circles() {
        for height in 18..=120 {
            let m = Metrics::new(height);
            for control in Control::ORDER {
                let circle = button_circle(&m, control);
                let hit = button_hit(&m, control);
                assert!(
                    hit.contains_rect(circle),
                    "at height {height}, {control:?}'s hit area misses part of its circle"
                );
            }
        }
    }

    #[test]
    fn a_click_in_the_middle_of_each_circle_finds_that_control() {
        let m = metrics();
        for control in Control::ORDER {
            let circle = button_circle(&m, control);
            let centre = Point::from((
                circle.loc.x as f64 + circle.size.w as f64 / 2.0,
                circle.loc.y as f64 + circle.size.h as f64 / 2.0,
            ));
            assert_eq!(control_at(&m, centre), Some(control));
        }
    }

    #[test]
    fn a_click_right_of_the_controls_is_not_a_control() {
        let m = metrics();
        let point = Point::from((m.controls_width() as f64 + 20.0, m.height as f64 / 2.0));
        assert_eq!(control_at(&m, point), None);
    }

    #[test]
    fn a_click_left_of_the_first_control_is_not_a_control() {
        let m = metrics();
        assert_eq!(control_at(&m, Point::from((0.0, 14.0))), None);
    }

    /// The whole point of the seamless frame: BitUI takes no space above the
    /// window, so the overlay starts exactly at the window's own corner.
    #[test]
    fn the_controls_sit_on_the_windows_own_top_left_corner() {
        let m = metrics();
        let overlay = overlay_rect(geometry(), &m, false);
        assert_eq!(
            overlay.loc,
            geometry().loc,
            "without a notch the controls are on the window's own pixels"
        );
        assert_eq!(
            overlay.size,
            Size::from((m.controls_width() + m.left_margin, m.height)),
            "and the buffer is only as big as the controls"
        );
    }

    /// With a notch the chrome moves off the window's content entirely, into
    /// the strip above it. That is the whole point of the notch: an
    /// application loses no pixels to BitUI at all.
    #[test]
    fn a_notch_sits_above_the_window_rather_than_on_it() {
        let m = metrics();
        let overlay = overlay_rect(geometry(), &m, true);
        assert_eq!(
            overlay.loc,
            Point::from((geometry().loc.x, geometry().loc.y - m.height)),
            "the notch hangs above the window's top edge"
        );
        assert_eq!(
            overlay.loc.y + overlay.size.h,
            geometry().loc.y,
            "and stops exactly where the window starts, with no overlap"
        );
        assert_eq!(
            overlay.size,
            m.overlay_size(),
            "the buffer carries the notch and the fillet beside it"
        );
        assert_eq!(
            overlay.size.w,
            m.notch_rect().size.w + m.notch_fillet,
            "the fillet bulges right of the notch and has to be painted"
        );
    }

    /// A buffer the width of the window would be re-allocated on every resize
    /// and would be mostly empty; this one is a few kilobytes and fixed.
    #[test]
    fn the_overlay_is_only_as_wide_as_the_controls_need() {
        let m = metrics();
        let overlay = overlay_rect(geometry(), &m, false);
        assert!(
            overlay.size.w >= m.controls_width(),
            "the overlay must cover the control row: {overlay:?}"
        );
        assert!(
            overlay.size.w < geometry().size.w / 4,
            "the overlay should be a corner, not a strip: {overlay:?}"
        );
    }

    #[test]
    fn the_frame_is_exactly_the_window() {
        // Nothing is added around a window, so there is no frame rectangle
        // distinct from the window's own geometry. `frame_hit` and
        // `resize_edge_at` both work directly in window coordinates.
        let m = metrics();
        let inside = Point::from((500.0, 400.0));
        assert_eq!(frame_hit(geometry(), &m, false, inside), None);
        assert_eq!(resize_edge_at(geometry(), &m, inside), None);
    }

    #[test]
    fn a_point_in_the_overlay_but_off_the_controls_belongs_to_the_application() {
        let m = metrics();
        let overlay = overlay_rect(geometry(), &m, false);
        // Clear of the last control's hit padding, still inside the buffer.
        let point = Point::from((
            (overlay.loc.x + m.controls_width() + m.hit_padding + 1) as f64,
            (overlay.loc.y + m.height / 2) as f64,
        ));
        assert!(overlay.to_f64().contains(point));
        assert_eq!(
            frame_hit(geometry(), &m, false, point),
            None,
            "BitUI must take only the three hit areas, not the whole corner"
        );
    }

    #[test]
    fn a_point_on_a_control_is_that_control() {
        let m = metrics();
        let bar = overlay_rect(geometry(), &m, false);
        let circle = button_circle(&m, Control::Close);
        let point = Point::from((
            (bar.loc.x + circle.loc.x) as f64 + circle.size.w as f64 / 2.0,
            (bar.loc.y + circle.loc.y) as f64 + circle.size.h as f64 / 2.0,
        ));
        assert_eq!(
            frame_hit(geometry(), &m, false, point),
            Some(FrameHit::Control(Control::Close))
        );
    }

    #[test]
    fn a_point_far_away_hits_nothing() {
        let m = metrics();
        assert_eq!(frame_hit(geometry(), &m, false, Point::from((5.0, 5.0))), None);
    }

    #[test]
    fn every_halo_side_resizes_the_edge_it_is_on() {
        let m = metrics();
        let frame = geometry();
        let mid_x = (frame.loc.x + frame.size.w / 2) as f64;
        let mid_y = (frame.loc.y + frame.size.h / 2) as f64;

        let cases = [
            ((mid_x, frame.loc.y as f64 - 2.0), ResizeEdgeBits::TOP),
            (
                (mid_x, (frame.loc.y + frame.size.h) as f64 + 2.0),
                ResizeEdgeBits::BOTTOM,
            ),
            ((frame.loc.x as f64 - 2.0, mid_y), ResizeEdgeBits::LEFT),
            (
                ((frame.loc.x + frame.size.w) as f64 + 2.0, mid_y),
                ResizeEdgeBits::RIGHT,
            ),
        ];
        for ((x, y), expected) in cases {
            assert_eq!(
                resize_edge_at(frame, &m, Point::from((x, y))),
                Some(expected),
                "({x}, {y}) should resize {expected:?}"
            );
        }
    }

    #[test]
    fn the_corners_of_the_halo_resize_two_edges_at_once() {
        let m = metrics();
        let frame = geometry();
        let cases = [
            (
                (frame.loc.x as f64 - 2.0, frame.loc.y as f64 - 2.0),
                ResizeEdgeBits::TOP.with(ResizeEdgeBits::LEFT),
            ),
            (
                (
                    (frame.loc.x + frame.size.w) as f64 + 2.0,
                    (frame.loc.y + frame.size.h) as f64 + 2.0,
                ),
                ResizeEdgeBits::BOTTOM.with(ResizeEdgeBits::RIGHT),
            ),
        ];
        for ((x, y), expected) in cases {
            assert_eq!(
                resize_edge_at(frame, &m, Point::from((x, y))),
                Some(expected),
                "({x}, {y}) should resize {expected:?}"
            );
        }
    }

    #[test]
    fn the_halo_does_not_reach_inside_the_frame() {
        let m = metrics();
        let frame = geometry();
        let inside = Point::from((
            (frame.loc.x + frame.size.w / 2) as f64,
            (frame.loc.y + frame.size.h / 2) as f64,
        ));
        assert_eq!(resize_edge_at(frame, &m, inside), None);
    }

    #[test]
    fn resize_bits_convert_to_the_protocol_enum() {
        assert_eq!(
            ResizeEdgeBits::TOP
                .with(ResizeEdgeBits::LEFT)
                .to_resize_edge(),
            ResizeEdge::TopLeft
        );
        assert_eq!(ResizeEdgeBits::BOTTOM.to_resize_edge(), ResizeEdge::Bottom);
        assert_eq!(ResizeEdgeBits::NONE.to_resize_edge(), ResizeEdge::None);
    }

    #[test]
    fn metrics_scale_with_the_configured_height() {
        let small = Metrics::new(20);
        let large = Metrics::new(40);
        assert!(small.diameter < large.diameter);
        assert!(small.height == 20 && large.height == 40);
    }

    #[test]
    fn an_absurd_configured_height_is_clamped_rather_than_breaking_the_frame() {
        // A typo in compositor.toml must not produce a negative-sized button
        // or a titlebar taller than the screen.
        for height in [-1000, 0, 1, 17, 10_000] {
            let m = Metrics::new(height);
            assert!(m.height >= 18 && m.height <= 200, "height {height} -> {}", m.height);
            assert!(m.diameter >= 8);
            assert!(m.diameter <= m.height);
            for control in Control::ORDER {
                let c = button_circle(&m, control);
                assert!(c.size.w > 0 && c.size.h > 0);
                assert!(c.loc.y >= 0 && c.loc.y + c.size.h <= m.height);
            }
        }
    }
}
