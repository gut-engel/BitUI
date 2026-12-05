//! BitUI's pointer.
//!
//! The compositor draws the pointer itself, for the same reason it draws the
//! window controls itself: it is part of the desktop's identity and must look
//! the same everywhere, including before any application has started and on
//! the login screen.
//!
//! # Original artwork
//!
//! This is BitUI's own drawing. The arrow is the seven-point polygon in
//! [`ARROW`] below, written out in this file: its joints are rounded, it is
//! filled, outlined, and set on a soft shadow. That silhouette is the common
//! ancestor of every desktop pointer since the 1970s and is nobody's
//! proprietary artwork; nothing here is traced, copied, or extracted from
//! another system's theme. BitUI ships no Apple assets of any kind
//! (ARCHITECTURE.md, non-goals).
//!
//! The *style* follows current macOS rather than the hard-edged arrow of
//! twenty years ago: the joints are rounded rather than mitred to a point,
//! the outline is a definite band rather than a hairline, and the shadow is
//! soft and close. Those three things are what make a pointer look like it
//! belongs to this decade.
//!
//! # What this is not, yet
//!
//! Clients can ask for their own pointer image with `wl_pointer.set_cursor` —
//! an I-beam over text, a resize arrow over a split view. BitUI does not honour
//! that yet, so it draws its own pointer everywhere. Cursor themes and
//! client-set cursors are M1's remaining pointer work; until then a pointer
//! that is always right is better than one that is sometimes missing.

use smithay::utils::{Physical, Point};

use super::draw::canvas::{Canvas, Rgba};
use super::painted::Painted;

/// The arrow, in pixels at the reference size, with the tip at the origin.
///
/// Read clockwise from the tip: down the left edge, out to the left barb, down
/// the tail's left side, across its foot, up its right side, out to the right
/// barb, and back to the tip.
const ARROW: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.0, 16.4),
    (4.3, 12.6),
    (6.9, 18.6),
    (9.9, 17.2),
    (7.2, 11.5),
    (12.2, 11.2),
];

/// How much to round each joint, in the same units as [`ARROW`] and in the
/// same order.
///
/// Not one radius for all of them: the tip keeps its point, because a pointer
/// whose tip is a blob cannot be aimed, while the tail and the barbs round
/// generously because that is where the softness reads.
const JOINT_RADII: [f32; 7] = [0.9, 1.6, 1.1, 1.6, 1.6, 1.1, 1.6];

/// Height of the arrow as drawn above. Scaling is relative to this.
const REFERENCE_HEIGHT: f32 = 18.6;

/// How much room the shadow and outline need around the arrow.
const MARGIN: i32 = 4;

/// Everything the pointer's appearance depends on, so an unchanged pointer is
/// never repainted or re-uploaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    /// Height of the arrow in pixels, rounded, so the key is comparable.
    pub height: u32,
    /// Whether the dark theme's pointer is in use.
    pub dark: bool,
}

/// The pointer: its painted pixels and the state they were painted for.
#[derive(Debug, Default)]
pub struct Cursor {
    surface: Painted<CursorState>,
}

impl Cursor {
    /// The size of buffer a pointer of this height needs.
    fn buffer_size(height: f32) -> (i32, i32) {
        let scale = height / REFERENCE_HEIGHT;
        let width = (12.2 * scale).ceil() as i32 + 2 * MARGIN;
        let height = height.ceil() as i32 + 2 * MARGIN;
        (width.max(1), height.max(1))
    }

    /// Repaint if the pointer's appearance has changed.
    pub fn ensure(&mut self, state: CursorState) {
        let (width, height) = Self::buffer_size(state.height as f32);
        self.surface.ensure(width, height, &state, |canvas| {
            paint(canvas, state);
        });
    }

    /// A render element for the pointer, with its tip at `location`.
    pub fn element<R>(
        &self,
        renderer: &mut R,
        location: Point<f64, Physical>,
    ) -> Option<
        smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement<R>,
    >
    where
        R: smithay::backend::renderer::Renderer + smithay::backend::renderer::ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        // The buffer has a margin around the arrow so the shadow has somewhere
        // to go; the hotspot is the arrow's tip, so the buffer is drawn up and
        // left of the pointer position by exactly that margin.
        let offset = Point::<f64, Physical>::from((-(MARGIN as f64), -(MARGIN as f64)));
        self.surface.element(renderer, location + offset)
    }
}

/// Paint the pointer.
fn paint(canvas: &mut Canvas<'_>, state: CursorState) {
    canvas.clear();

    let scale = state.height as f32 / REFERENCE_HEIGHT;
    let shift = MARGIN as f32;
    let corners: Vec<(f32, f32)> = ARROW
        .iter()
        .map(|(x, y)| (x * scale + shift, y * scale + shift))
        .collect();
    let radii: Vec<f32> = JOINT_RADII.iter().map(|r| r * scale).collect();
    let points = round_corners(&corners, &radii);

    // Light mode draws a black arrow with a white edge; dark mode inverts it,
    // because a black pointer disappears over a dark window just as a white
    // one does over a page.
    let (fill, edge) = if state.dark {
        (Rgba::grey(1.0), Rgba::grey(0.0))
    } else {
        (Rgba::grey(0.0), Rgba::grey(1.0))
    };

    // The shadow: the same silhouette, offset down and faint. Three passes at
    // decreasing offsets and rising opacity stand in for a blur, which at
    // this size is all the softness the shape can carry.
    for (drop, alpha) in [(2.2, 0.10), (1.4, 0.12), (0.7, 0.14)] {
        let shadow = Rgba::new(0.0, 0.0, 0.0, alpha);
        let offset: Vec<(f32, f32)> = points
            .iter()
            .map(|(x, y)| (*x, *y + drop * scale))
            .collect();
        canvas.fill_polygon(&offset, shadow);
    }

    // The edge, drawn by stroking the outline and then filling over it, so
    // the band sits outside the arrow rather than eating into it. A definite
    // band rather than a hairline: it is what keeps the pointer readable over
    // a busy window, and it is the most recognisable part of the modern
    // pointer's look.
    let band = (1.3 * scale).max(1.0);
    for pair in 0..points.len() {
        let (x0, y0) = points[pair];
        let (x1, y1) = points[(pair + 1) % points.len()];
        canvas.stroke_line(x0, y0, x1, y1, band * 2.0, edge);
    }
    canvas.fill_polygon(&points, fill);
}

impl crate::state::BitUiState {
    /// Repaint the pointer if its appearance changed. Called once a frame; it
    /// does nothing at all when nothing changed.
    pub fn refresh_cursor(&mut self) {
        let state = CursorState {
            height: self.config.appearance.cursor_height.clamp(8, 128) as u32,
            dark: matches!(self.config.appearance.theme, crate::config::Theme::Dark),
        };
        self.cursor.ensure(state);
    }
}

/// Round a polygon's corners, replacing each vertex with a small arc.
///
/// `radii` gives one radius per vertex, so a shape can keep a sharp point
/// where it needs one and soften everywhere else. Each radius is capped at
/// what the two adjacent edges can give up, so no amount of rounding can turn
/// the shape inside out.
fn round_corners(points: &[(f32, f32)], radii: &[f32]) -> Vec<(f32, f32)> {
    /// Points per arc. Eight is already smooth at pointer sizes, and the
    /// result is rasterised once into a cached buffer.
    const ARC_STEPS: usize = 8;

    let count = points.len();
    if count < 3 {
        return points.to_vec();
    }

    let mut rounded = Vec::with_capacity(count * (ARC_STEPS + 1));
    for i in 0..count {
        let previous = points[(i + count - 1) % count];
        let corner = points[i];
        let next = points[(i + 1) % count];

        let to_previous = (previous.0 - corner.0, previous.1 - corner.1);
        let to_next = (next.0 - corner.0, next.1 - corner.1);
        let length = |v: (f32, f32)| (v.0 * v.0 + v.1 * v.1).sqrt();
        let (back, forward) = (length(to_previous), length(to_next));
        if back < f32::EPSILON || forward < f32::EPSILON {
            rounded.push(corner);
            continue;
        }

        // Never eat more than half of either edge, or two adjacent arcs would
        // overlap and the outline would cross itself.
        let radius = radii
            .get(i)
            .copied()
            .unwrap_or(0.0)
            .min(back / 2.0)
            .min(forward / 2.0);
        if radius <= 0.0 {
            rounded.push(corner);
            continue;
        }

        let unit = |v: (f32, f32), len: f32| (v.0 / len, v.1 / len);
        let (ux, uy) = unit(to_previous, back);
        let (vx, vy) = unit(to_next, forward);
        let start = (corner.0 + ux * radius, corner.1 + uy * radius);
        let end = (corner.0 + vx * radius, corner.1 + vy * radius);

        // A quadratic Bézier through the corner is indistinguishable from a
        // true arc at this size and needs no angle arithmetic.
        for step in 0..=ARC_STEPS {
            let t = step as f32 / ARC_STEPS as f32;
            let inverse = 1.0 - t;
            rounded.push((
                inverse * inverse * start.0 + 2.0 * inverse * t * corner.0 + t * t * end.0,
                inverse * inverse * start.1 + 2.0 * inverse * t * corner.1 + t * t * end.1,
            ));
        }
    }
    rounded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::draw::canvas::BYTES_PER_PIXEL;

    fn render(state: CursorState) -> (Vec<u8>, i32, i32) {
        let (width, height) = Cursor::buffer_size(state.height as f32);
        let mut data = vec![0u8; width as usize * height as usize * BYTES_PER_PIXEL];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            paint(&mut canvas, state);
        }
        (data, width, height)
    }

    fn pixel(data: &mut [u8], width: i32, height: i32, x: i32, y: i32) -> Rgba {
        Canvas::new(data, width, height).unwrap().pixel(x, y).unwrap()
    }

    fn light() -> CursorState {
        CursorState {
            height: 19,
            dark: false,
        }
    }

    /// The tip is what the user aims with: if the hotspot is not opaque ink,
    /// the pointer appears to click from somewhere it is not.
    #[test]
    fn the_tip_is_painted_at_the_hotspot() {
        let (mut data, w, h) = render(light());
        let tip = pixel(&mut data, w, h, MARGIN + 1, MARGIN + 1);
        assert!(
            tip.a > 0.5,
            "nothing is painted at the arrow's tip: {tip:?}"
        );
    }

    #[test]
    fn the_arrow_is_dark_with_a_light_edge_in_light_mode() {
        let (mut data, w, h) = render(light());
        // Inside the body of the arrow, a third of the way down.
        let inside = pixel(&mut data, w, h, MARGIN + 2, MARGIN + 7);
        assert!(inside.a > 0.9, "the arrow's body is not filled: {inside:?}");
        assert!(inside.r < 0.3, "the arrow is not dark: {inside:?}");

        // Just outside its left edge, where the white band must be.
        let edge = pixel(&mut data, w, h, MARGIN - 1, MARGIN + 7);
        assert!(edge.a > 0.5, "there is no edge around the arrow: {edge:?}");
        assert!(edge.r > 0.6, "the edge is not light: {edge:?}");
    }

    #[test]
    fn the_dark_pointer_inverts_so_it_reads_on_a_dark_window() {
        let (mut data, w, h) = render(CursorState {
            dark: true,
            ..light()
        });
        let inside = pixel(&mut data, w, h, MARGIN + 2, MARGIN + 7);
        assert!(inside.r > 0.7, "the dark-mode arrow is not light: {inside:?}");
    }

    #[test]
    fn the_corners_stay_transparent() {
        // The pointer is composited over everything on screen, so any opaque
        // pixel outside the arrow is a square box following the mouse around.
        let (mut data, w, h) = render(light());
        for (x, y) in [(w - 1, 0), (w - 1, h - 1), (0, h - 1)] {
            let corner = pixel(&mut data, w, h, x, y);
            assert_eq!(corner.a, 0.0, "({x}, {y}) is painted {corner:?}");
        }
    }

    #[test]
    fn every_size_paints_without_panicking() {
        for height in [8u32, 12, 19, 24, 48, 96] {
            let _ = render(CursorState {
                height,
                dark: false,
            });
        }
    }

    /// With `BITUI_REFERENCE_IMAGES` set, leaves the pointer on disk to look
    /// at; see `docs/BUILDING.md`.
    #[test]
    fn the_pointer_renders_for_review() {
        for (name, state) in [
            ("cursor-light", light()),
            (
                "cursor-dark",
                CursorState {
                    dark: true,
                    ..light()
                },
            ),
        ] {
            let (data, width, height) = render(state);
            crate::shell::draw::canvas::dump_reference_image(name, &data, width, height);
        }
    }
}
