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
//! # The set
//!
//! BitUI draws one silhouette per *job* rather than one per protocol name:
//! an arrow, an I-beam, a pointing hand, four double-headed resize arrows, a
//! four-way move arrow, a crosshair, and a barred circle. See [`Shape`].
//! Every name a client can ask for maps onto one of those, and a name with no
//! drawing of its own falls back to the arrow.
//!
//! # Where the shape comes from
//!
//! Two places, in this order:
//!
//! 1. The client, through `wl_pointer.set_cursor`. A client may ask for a
//!    name, which BitUI draws in its own style, or hand over a surface of its
//!    own pixels, which BitUI shows as-is — a client's custom pointer is its
//!    own artwork and is not something to override.
//! 2. BitUI itself, when the pointer is over something the compositor owns:
//!    the resize halo around a window gets the resize arrow for that edge,
//!    and the window controls get the plain arrow.
//!
//! A client that has never said anything gets the arrow.

use smithay::input::pointer::{CursorIcon, CursorImageStatus};
use smithay::utils::{Physical, Point};

use crate::shell::controls::geometry::ResizeEdgeBits;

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

// --- the shape set -------------------------------------------------------

/// Which pointer is being drawn.
///
/// One entry per *silhouette*, not per cursor name: a dozen protocol names
/// map onto these, because `n-resize` and `s-resize` are the same
/// double-headed arrow and drawing them twice would only create two things to
/// keep in step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Shape {
    /// The arrow. Everything that is not something else.
    #[default]
    Arrow,
    /// The I-beam, over selectable text.
    Text,
    /// The pointing hand, over a link.
    Hand,
    /// Double-headed arrows, over a resizable edge or corner.
    ResizeEw,
    ResizeNs,
    ResizeNesw,
    ResizeNwse,
    /// The four-way arrow, over something draggable in any direction.
    Move,
    /// The crosshair, over a canvas that wants a precise point.
    Crosshair,
    /// The barred circle, over a drop target that will refuse.
    NotAllowed,
}

impl Shape {
    /// The silhouette a client's requested cursor name is drawn as.
    ///
    /// Names BitUI has no drawing for fall back to the arrow rather than to
    /// nothing: a pointer that is occasionally too generic is a great deal
    /// better than a pointer that disappears.
    pub fn from_icon(icon: CursorIcon) -> Self {
        match icon {
            CursorIcon::Text | CursorIcon::VerticalText => Self::Text,
            // Grab and grabbing are a hand in BitUI's set. An open and a
            // closed fist are two more drawings to maintain for a difference
            // the user reads as "the hand changed slightly".
            CursorIcon::Pointer
            | CursorIcon::Grab
            | CursorIcon::Grabbing
            | CursorIcon::Alias
            | CursorIcon::Copy => Self::Hand,
            CursorIcon::Crosshair | CursorIcon::Cell => Self::Crosshair,
            CursorIcon::Move | CursorIcon::AllScroll => Self::Move,
            CursorIcon::NotAllowed | CursorIcon::NoDrop => Self::NotAllowed,
            CursorIcon::EResize
            | CursorIcon::WResize
            | CursorIcon::EwResize
            | CursorIcon::ColResize => Self::ResizeEw,
            CursorIcon::NResize
            | CursorIcon::SResize
            | CursorIcon::NsResize
            | CursorIcon::RowResize => Self::ResizeNs,
            CursorIcon::NeResize | CursorIcon::SwResize | CursorIcon::NeswResize => {
                Self::ResizeNesw
            }
            CursorIcon::NwResize | CursorIcon::SeResize | CursorIcon::NwseResize => {
                Self::ResizeNwse
            }
            _ => Self::Arrow,
        }
    }

    /// The pointer for a window edge or corner being resized.
    pub fn for_resize(edges: ResizeEdgeBits) -> Self {
        let top = edges.contains(ResizeEdgeBits::TOP);
        let bottom = edges.contains(ResizeEdgeBits::BOTTOM);
        let left = edges.contains(ResizeEdgeBits::LEFT);
        let right = edges.contains(ResizeEdgeBits::RIGHT);
        match (top, bottom, left, right) {
            // Corners first: a corner is both an edge pair and a diagonal,
            // and the diagonal is the one that tells the user what will move.
            (true, _, true, _) | (_, true, _, true) => Self::ResizeNwse,
            (true, _, _, true) | (_, true, true, _) => Self::ResizeNesw,
            (true, _, _, _) | (_, true, _, _) => Self::ResizeNs,
            (_, _, true, _) | (_, _, _, true) => Self::ResizeEw,
            _ => Self::Arrow,
        }
    }
}

/// What a contour is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Part of the pointer's body: shadowed, outlined, and filled.
    Body,
    /// A piece taken back out of the body, painted in the edge colour. This
    /// is how the bar across [`Shape::NotAllowed`] is drawn.
    Cut,
}

/// One closed outline of a pointer.
struct Contour {
    points: Vec<(f32, f32)>,
    radii: Vec<f32>,
    role: Role,
}

impl Contour {
    /// A contour with the same rounding at every joint.
    fn even(points: &[(f32, f32)], radius: f32, role: Role) -> Self {
        Self {
            points: points.to_vec(),
            radii: vec![radius; points.len()],
            role,
        }
    }
}

/// A pointer's drawing: its outlines, how big it is, and where it points.
struct Glyph {
    contours: Vec<Contour>,
    /// Bounding box of the drawing, in reference units.
    size: (f32, f32),
    /// The point the user aims with, in the same units.
    hotspot: (f32, f32),
}

/// A circle as a closed polygon.
fn circle(cx: f32, cy: f32, radius: f32) -> Vec<(f32, f32)> {
    const STEPS: usize = 32;
    (0..STEPS)
        .map(|i| {
            let angle = i as f32 / STEPS as f32 * std::f32::consts::TAU;
            (cx + radius * angle.cos(), cy + radius * angle.sin())
        })
        .collect()
}

/// Rotate a drawing about its own centre and re-seat it against the origin.
///
/// The diagonal resize pointers are the horizontal one turned; drawing them
/// out by hand would be three more lists of coordinates that have to agree
/// with the first one.
fn rotated(glyph: Glyph, degrees: f32) -> Glyph {
    let radians = degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    let (cx, cy) = (glyph.size.0 / 2.0, glyph.size.1 / 2.0);
    let turn = |(x, y): (f32, f32)| {
        let (dx, dy) = (x - cx, y - cy);
        (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
    };

    let contours: Vec<Contour> = glyph
        .contours
        .into_iter()
        .map(|contour| Contour {
            points: contour.points.into_iter().map(turn).collect(),
            radii: contour.radii,
            role: contour.role,
        })
        .collect();
    let hotspot = turn(glyph.hotspot);

    // Rotation moves the drawing off the origin; shift it back so the buffer
    // is no larger than the shape needs.
    let all = || contours.iter().flat_map(|c| c.points.iter().copied());
    let min_x = all().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let min_y = all().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let max_x = all().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
    let max_y = all().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);

    Glyph {
        contours: contours
            .into_iter()
            .map(|contour| Contour {
                points: contour
                    .points
                    .into_iter()
                    .map(|(x, y)| (x - min_x, y - min_y))
                    .collect(),
                ..contour
            })
            .collect(),
        size: (max_x - min_x, max_y - min_y),
        hotspot: (hotspot.0 - min_x, hotspot.1 - min_y),
    }
}

/// The horizontal double-headed arrow, which the other three are turns of.
fn resize_bar() -> Glyph {
    const BAR: [(f32, f32); 10] = [
        (0.0, 4.0),   // left tip
        (4.5, 0.0),   // head, top left
        (4.5, 2.5),
        (13.5, 2.5),
        (13.5, 0.0),  // head, top right
        (18.0, 4.0),  // right tip
        (13.5, 8.0),
        (13.5, 5.5),
        (4.5, 5.5),
        (4.5, 8.0),
    ];
    // The tips stay nearly sharp — they are what says "this direction" — and
    // everything behind them rounds.
    const RADII: [f32; 10] = [0.5, 0.7, 0.5, 0.5, 0.7, 0.5, 0.7, 0.5, 0.5, 0.7];
    Glyph {
        contours: vec![Contour {
            points: BAR.to_vec(),
            radii: RADII.to_vec(),
            role: Role::Body,
        }],
        size: (18.0, 8.0),
        hotspot: (9.0, 4.0),
    }
}

/// The drawing for a shape, in reference units.
fn glyph(shape: Shape) -> Glyph {
    match shape {
        Shape::Arrow => Glyph {
            contours: vec![Contour {
                points: ARROW.to_vec(),
                radii: JOINT_RADII.to_vec(),
                role: Role::Body,
            }],
            size: (12.2, REFERENCE_HEIGHT),
            hotspot: (0.0, 0.0),
        },

        // The I-beam: a stem with a serif at each end, so it reads as a text
        // cursor rather than as a stray vertical line in the page.
        Shape::Text => {
            const BEAM: [(f32, f32); 12] = [
                (0.0, 0.0),
                (7.0, 0.0),
                (7.0, 1.5),
                (4.3, 1.5),
                (4.3, 14.5),
                (7.0, 14.5),
                (7.0, 16.0),
                (0.0, 16.0),
                (0.0, 14.5),
                (2.7, 14.5),
                (2.7, 1.5),
                (0.0, 1.5),
            ];
            Glyph {
                contours: vec![Contour::even(&BEAM, 0.3, Role::Body)],
                size: (7.0, 16.0),
                // An I-beam is aimed with its middle, not its top.
                hotspot: (3.5, 8.0),
            }
        }

        // The pointing hand: index finger up, thumb out to the left, the
        // other three knuckles rolled under.
        Shape::Hand => {
            const HAND: [(f32, f32); 16] = [
                (2.4, 0.0),   // fingertip, left
                (4.6, 0.0),   // fingertip, right
                (4.6, 7.5),   // down the finger to the knuckles
                (6.0, 6.8),
                (7.4, 7.2),
                (8.8, 7.0),
                (10.2, 7.6),
                (11.4, 8.6),  // outside of the hand
                (11.4, 14.0),
                (10.4, 17.5), // wrist
                (3.9, 17.5),
                (2.6, 14.5),
                (1.4, 11.0),  // base of the thumb
                (0.0, 9.4),   // thumb tip
                (0.8, 8.2),
                (2.4, 9.0),
            ];
            const RADII: [f32; 16] = [
                1.1, 1.1, 0.8, 0.8, 0.8, 0.8, 0.8, 1.0, 1.0, 1.2, 1.2, 1.0, 0.9, 0.9, 0.9, 0.9,
            ];
            Glyph {
                contours: vec![Contour {
                    points: HAND.to_vec(),
                    radii: RADII.to_vec(),
                    role: Role::Body,
                }],
                size: (11.4, 17.5),
                // The fingertip, between the two points that form it.
                hotspot: (3.5, 0.0),
            }
        }

        Shape::ResizeEw => resize_bar(),
        Shape::ResizeNs => rotated(resize_bar(), 90.0),
        // Screen coordinates run down, so a positive turn goes clockwise:
        // north-east to south-west is the bar turned up to the right.
        Shape::ResizeNesw => rotated(resize_bar(), -45.0),
        Shape::ResizeNwse => rotated(resize_bar(), 45.0),

        // The four-way arrow. The heads are deliberately small and set well
        // out towards the tips: with larger ones the four arms close up into
        // a diamond with four holes punched in it rather than reading as
        // four arrows at all.
        Shape::Move => {
            const SHAFT: f32 = 1.4; // half-width of each arm
            const HEAD: f32 = 3.0; // half-height of an arrowhead at its base
            const LENGTH: f32 = 4.2; // how far back the head reaches from the tip
            const SPAN: f32 = 19.0;
            let mid = SPAN / 2.0;
            // One arm, written once and turned four times: the top arm, from
            // the tip clockwise to where it meets the arm on its right.
            let arm: [(f32, f32); 6] = [
                (mid, 0.0),
                (mid + HEAD, LENGTH),
                (mid + SHAFT, LENGTH),
                (mid + SHAFT, mid - SHAFT),
                (mid + (mid - SHAFT), mid - SHAFT),
                (mid + (mid - SHAFT), mid - HEAD),
            ];
            let mut points = Vec::with_capacity(24);
            for quarter in 0..4 {
                let turn = |(x, y): (f32, f32)| {
                    let (dx, dy) = (x - mid, y - mid);
                    match quarter {
                        0 => (mid + dx, mid + dy),
                        1 => (mid - dy, mid + dx),
                        2 => (mid - dx, mid - dy),
                        _ => (mid + dy, mid - dx),
                    }
                };
                points.extend(arm.iter().copied().map(turn));
            }
            Glyph {
                contours: vec![Contour::even(&points, 0.45, Role::Body)],
                size: (SPAN, SPAN),
                hotspot: (mid, mid),
            }
        }

        Shape::Crosshair => {
            const PLUS: [(f32, f32); 12] = [
                (8.3, 0.0),
                (9.7, 0.0),
                (9.7, 8.3),
                (18.0, 8.3),
                (18.0, 9.7),
                (9.7, 9.7),
                (9.7, 18.0),
                (8.3, 18.0),
                (8.3, 9.7),
                (0.0, 9.7),
                (0.0, 8.3),
                (8.3, 8.3),
            ];
            Glyph {
                contours: vec![Contour::even(&PLUS, 0.25, Role::Body)],
                size: (18.0, 18.0),
                hotspot: (9.0, 9.0),
            }
        }

        // A disc with a bar struck through it. The bar is a cut rather than a
        // second body so it comes out in the edge colour, which is what makes
        // it read as a hole in the disc instead of a smudge on it.
        Shape::NotAllowed => {
            let bar = rotated(
                Glyph {
                    contours: vec![Contour::even(
                        &[(2.0, 7.7), (16.0, 7.7), (16.0, 10.3), (2.0, 10.3)],
                        0.4,
                        Role::Cut,
                    )],
                    size: (18.0, 18.0),
                    hotspot: (9.0, 9.0),
                },
                -45.0,
            );
            // `rotated` re-seats its result against the origin; put the bar
            // back onto the disc's centre.
            let shift_x = 9.0 - bar.hotspot.0;
            let shift_y = 9.0 - bar.hotspot.1;
            let mut contours = vec![Contour::even(&circle(9.0, 9.0, 8.6), 0.0, Role::Body)];
            contours.extend(bar.contours.into_iter().map(|contour| Contour {
                points: contour
                    .points
                    .into_iter()
                    .map(|(x, y)| (x + shift_x, y + shift_y))
                    .collect(),
                ..contour
            }));
            Glyph {
                contours,
                size: (18.0, 18.0),
                hotspot: (9.0, 9.0),
            }
        }
    }
}

/// Everything the pointer's appearance depends on, so an unchanged pointer is
/// never repainted or re-uploaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    /// Height of the arrow in pixels, rounded, so the key is comparable.
    ///
    /// Every shape is scaled against the arrow rather than against its own
    /// height, so the I-beam and the resize arrows come out in proportion to
    /// it instead of all being stretched to the same size.
    pub height: u32,
    /// Whether the dark theme's pointer is in use.
    pub dark: bool,
    /// Which pointer to draw.
    pub shape: Shape,
}

/// The pointer: its painted pixels and the state they were painted for.
#[derive(Debug, Default)]
pub struct Cursor {
    surface: Painted<CursorState>,
}

impl Cursor {
    /// The buffer a pointer of this shape and height needs, and where its
    /// hotspot falls inside it, all in pixels.
    fn layout(state: CursorState) -> (i32, i32, Point<f64, Physical>) {
        let scale = state.height as f32 / REFERENCE_HEIGHT;
        let glyph = glyph(state.shape);
        let width = (glyph.size.0 * scale).ceil() as i32 + 2 * MARGIN;
        let height = (glyph.size.1 * scale).ceil() as i32 + 2 * MARGIN;
        let hotspot = Point::<f64, Physical>::from((
            (glyph.hotspot.0 * scale) as f64 + MARGIN as f64,
            (glyph.hotspot.1 * scale) as f64 + MARGIN as f64,
        ));
        (width.max(1), height.max(1), hotspot)
    }

    /// The size of buffer a pointer of this state needs.
    fn buffer_size(state: CursorState) -> (i32, i32) {
        let (width, height, _) = Self::layout(state);
        (width, height)
    }

    /// Repaint if the pointer's appearance has changed.
    pub fn ensure(&mut self, state: CursorState) {
        let (width, height) = Self::buffer_size(state);
        self.surface.ensure(width, height, &state, |canvas| {
            paint(canvas, state);
        });
    }

    /// A render element for the pointer, with its hotspot at `location`.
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
        // The buffer has a margin around the drawing so the shadow has
        // somewhere to go, and each shape aims from a different place — the
        // arrow from its tip, the I-beam from its middle. Both are in the
        // hotspot, so the buffer is drawn up and left by exactly that.
        let hotspot = Self::layout(*self.surface.key()?).2;
        self.surface.element(renderer, location - hotspot)
    }
}

/// Paint the pointer.
fn paint(canvas: &mut Canvas<'_>, state: CursorState) {
    canvas.clear();

    let scale = state.height as f32 / REFERENCE_HEIGHT;
    let shift = MARGIN as f32;
    let glyph = glyph(state.shape);

    // Each contour, scaled into the buffer and with its joints rounded.
    let outlines: Vec<(Vec<(f32, f32)>, Role)> = glyph
        .contours
        .iter()
        .map(|contour| {
            let points: Vec<(f32, f32)> = contour
                .points
                .iter()
                .map(|(x, y)| (x * scale + shift, y * scale + shift))
                .collect();
            let radii: Vec<f32> = contour.radii.iter().map(|r| r * scale).collect();
            (round_corners(&points, &radii), contour.role)
        })
        .collect();
    let bodies = || {
        outlines
            .iter()
            .filter(|(_, role)| *role == Role::Body)
            .map(|(points, _)| points)
    };

    // Light mode draws a black pointer with a white edge; dark mode inverts
    // it, because a black pointer disappears over a dark window just as a
    // white one does over a page.
    let (fill, edge) = if state.dark {
        (Rgba::grey(1.0), Rgba::grey(0.0))
    } else {
        (Rgba::grey(0.0), Rgba::grey(1.0))
    };

    // The passes run across every contour before moving on, so one part of a
    // shape never casts a shadow onto another part of the same shape.

    // The shadow: the same silhouette, offset down and faint. Three passes at
    // decreasing offsets and rising opacity stand in for a blur, which at
    // this size is all the softness the shape can carry.
    for (drop, alpha) in [(2.2, 0.10), (1.4, 0.12), (0.7, 0.14)] {
        let shadow = Rgba::new(0.0, 0.0, 0.0, alpha);
        for points in bodies() {
            let offset: Vec<(f32, f32)> = points
                .iter()
                .map(|(x, y)| (*x, *y + drop * scale))
                .collect();
            canvas.fill_polygon(&offset, shadow);
        }
    }

    // The edge, drawn by stroking the outline and then filling over it, so
    // the band sits outside the shape rather than eating into it. A definite
    // band rather than a hairline: it is what keeps the pointer readable over
    // a busy window, and it is the most recognisable part of the modern
    // pointer's look.
    let band = (1.3 * scale).max(1.0);
    for points in bodies() {
        for pair in 0..points.len() {
            let (x0, y0) = points[pair];
            let (x1, y1) = points[(pair + 1) % points.len()];
            canvas.stroke_line(x0, y0, x1, y1, band * 2.0, edge);
        }
    }
    for points in bodies() {
        canvas.fill_polygon(points, fill);
    }

    // Cuts last, in the edge colour, so they read as holes in the body
    // rather than as marks on top of it.
    for (points, role) in &outlines {
        if *role == Role::Cut {
            canvas.fill_polygon(points, edge);
        }
    }
}

impl crate::state::BitUiState {
    /// Repaint the pointer if its appearance changed. Called once a frame; it
    /// does nothing at all when nothing changed.
    pub fn refresh_cursor(&mut self) {
        let state = CursorState {
            height: self.config.appearance.cursor_height.clamp(8, 128) as u32,
            dark: matches!(self.config.appearance.theme, crate::config::Theme::Dark),
            shape: self.cursor_shape(),
        };
        self.cursor.ensure(state);
    }

    /// Which pointer to draw right now.
    ///
    /// BitUI's own shape wins over the client's. That is not the usual
    /// arrangement, but the only time BitUI sets one is when the pointer is
    /// over something that belongs to the compositor rather than to the
    /// client — the resize halo, the window controls — and there the client's
    /// idea of the pointer is about a part of its window the user is not
    /// actually pointing at.
    fn cursor_shape(&self) -> Shape {
        if let Some(shape) = self.frame_cursor {
            return shape;
        }
        match &self.cursor_status {
            CursorImageStatus::Named(icon) => Shape::from_icon(*icon),
            // A client drawing its own pointer is handled in the renderer,
            // which shows that surface instead of this one; the shape here is
            // only what BitUI would fall back to.
            CursorImageStatus::Surface(_) | CursorImageStatus::Hidden => Shape::Arrow,
        }
    }

    /// Does the renderer draw BitUI's pointer this frame?
    ///
    /// No, when the client under the pointer has hidden it or supplied its
    /// own surface — and yes regardless of either of those when the pointer
    /// is over something BitUI owns, because a client cannot be allowed to
    /// hide the pointer while the user is reaching for a window edge.
    pub fn draws_own_cursor(&self) -> bool {
        if self.frame_cursor.is_some() || self.confirm.is_some() {
            return true;
        }
        matches!(self.cursor_status, CursorImageStatus::Named(_))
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
        let (width, height) = Cursor::buffer_size(state);
        let mut data = vec![0u8; width as usize * height as usize * BYTES_PER_PIXEL];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            paint(&mut canvas, state);
        }
        (data, width, height)
    }

    fn pixel(data: &mut [u8], width: i32, height: i32, x: i32, y: i32) -> Option<Rgba> {
        Canvas::new(data, width, height).unwrap().pixel(x, y)
    }

    /// The same, for a point known to be inside the buffer.
    fn pixel_at(data: &mut [u8], width: i32, height: i32, x: i32, y: i32) -> Rgba {
        pixel(data, width, height, x, y).expect("({x}, {y}) is outside the buffer")
    }

    fn light() -> CursorState {
        CursorState {
            height: 19,
            dark: false,
            shape: Shape::Arrow,
        }
    }

    /// The tip is what the user aims with: if the hotspot is not opaque ink,
    /// the pointer appears to click from somewhere it is not.
    #[test]
    fn the_tip_is_painted_at_the_hotspot() {
        let (mut data, w, h) = render(light());
        let tip = pixel_at(&mut data, w, h, MARGIN + 1, MARGIN + 1);
        assert!(
            tip.a > 0.5,
            "nothing is painted at the arrow's tip: {tip:?}"
        );
    }

    #[test]
    fn the_arrow_is_dark_with_a_light_edge_in_light_mode() {
        let (mut data, w, h) = render(light());
        // Inside the body of the arrow, a third of the way down.
        let inside = pixel_at(&mut data, w, h, MARGIN + 2, MARGIN + 7);
        assert!(inside.a > 0.9, "the arrow's body is not filled: {inside:?}");
        assert!(inside.r < 0.3, "the arrow is not dark: {inside:?}");

        // Just outside its left edge, where the white band must be.
        let edge = pixel_at(&mut data, w, h, MARGIN - 1, MARGIN + 7);
        assert!(edge.a > 0.5, "there is no edge around the arrow: {edge:?}");
        assert!(edge.r > 0.6, "the edge is not light: {edge:?}");
    }

    #[test]
    fn the_dark_pointer_inverts_so_it_reads_on_a_dark_window() {
        let (mut data, w, h) = render(CursorState {
            dark: true,
            ..light()
        });
        let inside = pixel_at(&mut data, w, h, MARGIN + 2, MARGIN + 7);
        assert!(inside.r > 0.7, "the dark-mode arrow is not light: {inside:?}");
    }

    #[test]
    fn the_corners_stay_transparent() {
        // The pointer is composited over everything on screen, so any opaque
        // pixel outside the arrow is a square box following the mouse around.
        let (mut data, w, h) = render(light());
        for (x, y) in [(w - 1, 0), (w - 1, h - 1), (0, h - 1)] {
            let corner = pixel_at(&mut data, w, h, x, y);
            assert_eq!(corner.a, 0.0, "({x}, {y}) is painted {corner:?}");
        }
    }

    #[test]
    fn every_size_paints_without_panicking() {
        for height in [8u32, 12, 19, 24, 48, 96] {
            let _ = render(CursorState {
                height,
                dark: false,
                shape: Shape::Arrow,
            });
        }
    }

    /// Every shape BitUI can be asked for, so a new one cannot be added
    /// without at least being drawn once.
    const EVERY_SHAPE: [Shape; 10] = [
        Shape::Arrow,
        Shape::Text,
        Shape::Hand,
        Shape::ResizeEw,
        Shape::ResizeNs,
        Shape::ResizeNesw,
        Shape::ResizeNwse,
        Shape::Move,
        Shape::Crosshair,
        Shape::NotAllowed,
    ];

    #[test]
    fn every_shape_paints_ink_at_its_own_hotspot() {
        // A pointer whose hotspot lands on empty space appears to click from
        // somewhere it visibly is not. Every shape aims from a different
        // place, so this has to hold for each of them separately.
        for shape in EVERY_SHAPE {
            let state = CursorState { shape, ..light() };
            let (mut data, w, h) = render(state);
            let (_, _, hotspot) = Cursor::layout(state);
            // The crosshair and the I-beam aim from a point their own ink
            // surrounds rather than covers, so look in a small neighbourhood.
            let (hx, hy) = (hotspot.x as i32, hotspot.y as i32);
            let found = (-2..=2).any(|dy| {
                (-2..=2).any(|dx| {
                    pixel(&mut data, w, h, hx + dx, hy + dy)
                        .map(|p| p.a > 0.4)
                        .unwrap_or(false)
                })
            });
            assert!(found, "{shape:?} paints nothing at its hotspot");
        }
    }

    #[test]
    fn every_shape_fits_inside_its_buffer() {
        // Any ink on the outermost row or column means the drawing was
        // clipped, which at pointer sizes looks like a shape with a flat
        // side bitten out of it.
        for shape in EVERY_SHAPE {
            let state = CursorState { shape, ..light() };
            let (mut data, w, h) = render(state);
            for x in 0..w {
                for y in [0, h - 1] {
                    let p = pixel_at(&mut data, w, h, x, y);
                    assert_eq!(p.a, 0.0, "{shape:?} is clipped at ({x}, {y})");
                }
            }
            for y in 0..h {
                for x in [0, w - 1] {
                    let p = pixel_at(&mut data, w, h, x, y);
                    assert_eq!(p.a, 0.0, "{shape:?} is clipped at ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn every_shape_paints_at_every_size_without_panicking() {
        for shape in EVERY_SHAPE {
            for height in [8u32, 12, 19, 24, 48, 96] {
                let _ = render(CursorState {
                    height,
                    dark: false,
                    shape,
                });
            }
        }
    }

    /// The names clients actually use have to reach a drawing that means the
    /// same thing. A mapping error here is silent: the pointer is simply the
    /// wrong one, forever.
    #[test]
    fn protocol_names_map_to_the_silhouette_that_means_the_same_thing() {
        use CursorIcon::*;
        for (icon, expected) in [
            (Default, Shape::Arrow),
            (Text, Shape::Text),
            (VerticalText, Shape::Text),
            (Pointer, Shape::Hand),
            (Grab, Shape::Hand),
            (Grabbing, Shape::Hand),
            (Crosshair, Shape::Crosshair),
            (Move, Shape::Move),
            (AllScroll, Shape::Move),
            (NotAllowed, Shape::NotAllowed),
            (NoDrop, Shape::NotAllowed),
            (EResize, Shape::ResizeEw),
            (WResize, Shape::ResizeEw),
            (ColResize, Shape::ResizeEw),
            (NResize, Shape::ResizeNs),
            (RowResize, Shape::ResizeNs),
            (NeResize, Shape::ResizeNesw),
            (SwResize, Shape::ResizeNesw),
            (NwResize, Shape::ResizeNwse),
            (SeResize, Shape::ResizeNwse),
            // Nothing is drawn for these yet; the arrow is the fallback, and
            // a missing pointer would be far worse than a generic one.
            (Wait, Shape::Arrow),
            (Progress, Shape::Arrow),
            (Help, Shape::Arrow),
        ] {
            assert_eq!(
                Shape::from_icon(icon),
                expected,
                "{icon:?} draws the wrong pointer"
            );
        }
    }

    /// A window edge must show the arrow that matches the direction it will
    /// actually move in, or the halo teaches the user the wrong thing.
    #[test]
    fn a_window_edge_shows_the_arrow_for_the_direction_it_moves() {
        use ResizeEdgeBits as E;
        for (edges, expected) in [
            (E::TOP, Shape::ResizeNs),
            (E::BOTTOM, Shape::ResizeNs),
            (E::LEFT, Shape::ResizeEw),
            (E::RIGHT, Shape::ResizeEw),
            // Corners run along their own diagonal: top-left and
            // bottom-right share one, top-right and bottom-left the other.
            (E::TOP.with(E::LEFT), Shape::ResizeNwse),
            (E::BOTTOM.with(E::RIGHT), Shape::ResizeNwse),
            (E::TOP.with(E::RIGHT), Shape::ResizeNesw),
            (E::BOTTOM.with(E::LEFT), Shape::ResizeNesw),
            (E::NONE, Shape::Arrow),
        ] {
            assert_eq!(
                Shape::for_resize(edges),
                expected,
                "the wrong arrow for edges {:?}",
                edges.0
            );
        }
    }

    /// With `BITUI_REFERENCE_IMAGES` set, leaves the pointers on disk to look
    /// at; see `docs/BUILDING.md`.
    #[test]
    fn the_pointer_renders_for_review() {
        let big: u32 = std::env::var("BITUI_REFERENCE_CURSOR_HEIGHT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(19);
        for shape in EVERY_SHAPE {
            for (suffix, dark) in [("light", false), ("dark", true)] {
                let state = CursorState {
                    shape,
                    dark,
                    height: big,
                };
                let (data, width, height) = render(state);
                let name = format!("cursor-{shape:?}-{suffix}").to_lowercase();
                crate::shell::draw::canvas::dump_reference_image(
                    &name, &data, width, height,
                );
            }
        }
    }
}
