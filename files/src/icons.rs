//! The icons, drawn rather than loaded.
//!
//! A file manager shows a great many small pictures and this one
//! ships no image files: every icon here is a few dozen primitives
//! on the same canvas the rest of BitUI draws with. That keeps the
//! binary small, makes every icon sharp at any size, and means the
//! icons match the desktop because they are made of the same
//! material.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::entry::Kind;
use crate::places::Sort;

/// A rectangle that cannot have a negative size.
///
/// Several of these icons inset a shape by a fixed number of
/// pixels, which goes negative once the icon is smaller than the
/// inset. `Size::from` panics on a negative size, so it is clamped
/// here: the canvas already draws nothing for an empty rectangle,
/// which is the right outcome for a detail too small to see.
fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(Point::from((x, y)), Size::from((w.max(0), h.max(0))))
}

/// A corner radius as a fraction of a side, never less than one
/// pixel: a radius of zero turns a rounded icon into a sharp box.
fn radius_of(side: i32, fraction: f32) -> i32 {
    ((side as f32 * fraction).round() as i32).max(1)
}

/// The colour a kind of file is drawn in.
///
/// Folders take the accent so the thing you click most is the thing
/// that stands out; the rest are muted and told apart by shape, not
/// by a rainbow.
pub fn tint(kind: Kind, accent: Rgba, plain: Rgba) -> Rgba {
    match kind {
        Kind::Folder => accent,
        Kind::Image => Rgba::hexa(0x4BAE6A, 1.0),
        Kind::Audio => Rgba::hexa(0xC06BD8, 1.0),
        Kind::Video => Rgba::hexa(0xD8734B, 1.0),
        Kind::Archive => Rgba::hexa(0xC9A227, 1.0),
        Kind::Code => Rgba::hexa(0x4B9FD8, 1.0),
        Kind::Program => Rgba::hexa(0x6E7681, 1.0),
        _ => plain,
    }
}

/// Draw the icon for a kind of entry, filling a square of `side`.
pub fn kind_icon(
    canvas: &mut Canvas<'_>,
    at: Point<i32, Logical>,
    side: i32,
    kind: Kind,
    colour: Rgba,
    is_link: bool,
) {
    match kind {
        Kind::Folder => folder(canvas, at, side, colour),
        Kind::Image => image(canvas, at, side, colour),
        Kind::Audio => audio(canvas, at, side, colour),
        Kind::Video => video(canvas, at, side, colour),
        Kind::Archive => archive(canvas, at, side, colour),
        Kind::Code => code(canvas, at, side, colour),
        Kind::Program => program(canvas, at, side, colour),
        _ => page(canvas, at, side, colour),
    }
    if is_link {
        link_mark(canvas, at, side, colour);
    }
}

/// A folder: a back panel with a tab, and a front that overlaps it.
fn folder(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let w = side;
    let h = (side as f32 * 0.78).round() as i32;
    let top = at.y + (side - h) / 2;
    let radius = radius_of(side, 0.14);

    // The tab, drawn first and rounded only at the top so it reads
    // as part of the same shape.
    let tab_w = (w as f32 * 0.42).round() as i32;
    canvas.rounded_rect_with(
        rect(at.x, top, tab_w, (h as f32 * 0.3).round() as i32 + 3),
        (radius * 7 / 10).max(1),
        Corners::TOP,
        |_, _| colour.darken(0.18),
    );
    // The body.
    let body_top = top + (h as f32 * 0.18).round() as i32;
    canvas.rounded_rect_gradient(
        rect(at.x, body_top, w, h - (body_top - top)),
        radius,
        Corners::ALL,
        colour.lighten(0.06),
        colour.darken(0.1),
    );
    // A lip along the top of the body, so the two parts separate
    // even when the icon is sixteen pixels across.
    canvas.fill_rect(
        rect(at.x + 2, body_top, w - 4, 1),
        Rgba::hexa(0xFFFFFF, 0.22),
    );
}

/// A page with a folded corner. The base for anything document-like.
fn page_shape(
    canvas: &mut Canvas<'_>,
    at: Point<i32, Logical>,
    side: i32,
    colour: Rgba,
) -> (i32, i32, i32, i32) {
    let w = (side as f32 * 0.78).round() as i32;
    let h = side;
    let x = at.x + (side - w) / 2;
    let y = at.y;
    let radius = radius_of(side, 0.1);
    canvas.rounded_rect_gradient(
        rect(x, y, w, h),
        radius,
        Corners::ALL,
        colour.lighten(0.05),
        colour.darken(0.08),
    );
    // The fold: a darker triangle in the top-right.
    let fold = (w as f32 * 0.34).round();
    let right = (x + w) as f32;
    canvas.fill_polygon(
        &[
            (right - fold, y as f32),
            (right, y as f32 + fold),
            (right - fold, y as f32 + fold),
        ],
        Rgba::hexa(0x000000, 0.25),
    );
    (x, y, w, h)
}

fn page(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let (x, y, w, h) = page_shape(canvas, at, side, colour);
    // Three lines of writing, which is what makes it read as a
    // document rather than a blank card.
    let line = Rgba::hexa(0xFFFFFF, 0.30);
    let left = x + (w as f32 * 0.18).round() as i32;
    let width = (w as f32 * 0.5).round() as i32;
    for index in 0..3 {
        let top = y + (h as f32 * (0.52 + 0.14 * index as f32)).round() as i32;
        if top + 1 >= y + h {
            break;
        }
        canvas.fill_rect(rect(left, top, width, 1), line);
    }
}

fn code(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let (x, y, w, h) = page_shape(canvas, at, side, colour);
    // Angle brackets.
    let ink = Rgba::hexa(0xFFFFFF, 0.78);
    let mid_y = (y + h * 3 / 5) as f32;
    let reach = (w as f32 * 0.17).max(2.0);
    let thickness = (side as f32 * 0.075).max(1.0);
    let left = (x + w / 2) as f32 - reach * 1.4;
    let right = (x + w / 2) as f32 + reach * 1.4;
    canvas.stroke_line(left, mid_y, left - reach, mid_y - reach, thickness, ink);
    canvas.stroke_line(left, mid_y, left - reach, mid_y + reach, thickness, ink);
    canvas.stroke_line(right, mid_y, right + reach, mid_y - reach, thickness, ink);
    canvas.stroke_line(right, mid_y, right + reach, mid_y + reach, thickness, ink);
}

/// A photograph: a frame with a horizon and a sun.
fn image(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let w = side;
    let h = (side as f32 * 0.82).round() as i32;
    let y = at.y + (side - h) / 2;
    let radius = radius_of(side, 0.12);
    canvas.rounded_rect_gradient(
        rect(at.x, y, w, h),
        radius,
        Corners::ALL,
        colour.lighten(0.08),
        colour.darken(0.12),
    );
    // A hill, cut off at the frame's foot.
    let base = (y + h) as f32 - 1.0;
    let peak = y as f32 + h as f32 * 0.42;
    canvas.fill_polygon(
        &[
            (at.x as f32 + w as f32 * 0.12, base),
            (at.x as f32 + w as f32 * 0.46, peak),
            (at.x as f32 + w as f32 * 0.80, base),
        ],
        Rgba::hexa(0xFFFFFF, 0.55),
    );
    canvas.fill_circle(
        at.x as f32 + w as f32 * 0.72,
        y as f32 + h as f32 * 0.3,
        (side as f32 * 0.09).max(1.0),
        Rgba::hexa(0xFFFFFF, 0.8),
    );
}

/// A note: a filled head and a stem.
fn audio(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let (x, y, w, h) = page_shape(canvas, at, side, colour);
    let ink = Rgba::hexa(0xFFFFFF, 0.85);
    let head_r = (side as f32 * 0.11).max(1.5);
    let cx = x as f32 + w as f32 * 0.38;
    let cy = y as f32 + h as f32 * 0.72;
    canvas.fill_circle(cx, cy, head_r, ink);
    let stem = (side as f32 * 0.055).max(1.0);
    canvas.stroke_line(
        cx + head_r - stem / 2.0,
        cy,
        cx + head_r - stem / 2.0,
        y as f32 + h as f32 * 0.42,
        stem,
        ink,
    );
    // The flag.
    canvas.stroke_line(
        cx + head_r - stem / 2.0,
        y as f32 + h as f32 * 0.42,
        x as f32 + w as f32 * 0.72,
        y as f32 + h as f32 * 0.5,
        stem,
        ink,
    );
}

/// A play triangle on a frame.
fn video(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let w = side;
    let h = (side as f32 * 0.74).round() as i32;
    let y = at.y + (side - h) / 2;
    canvas.rounded_rect_gradient(
        rect(at.x, y, w, h),
        radius_of(side, 0.12),
        Corners::ALL,
        colour.lighten(0.08),
        colour.darken(0.12),
    );
    let cx = at.x as f32 + w as f32 * 0.42;
    let cy = y as f32 + h as f32 * 0.5;
    let reach = (side as f32 * 0.17).max(2.0);
    canvas.fill_polygon(
        &[
            (cx - reach * 0.6, cy - reach),
            (cx + reach, cy),
            (cx - reach * 0.6, cy + reach),
        ],
        Rgba::hexa(0xFFFFFF, 0.9),
    );
}

/// A box with a strap, which is what everyone draws an archive as.
fn archive(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let w = side;
    let h = (side as f32 * 0.8).round() as i32;
    let y = at.y + (side - h) / 2;
    let radius = radius_of(side, 0.12);
    canvas.rounded_rect_gradient(
        rect(at.x, y, w, h),
        radius,
        Corners::ALL,
        colour.lighten(0.08),
        colour.darken(0.14),
    );
    // The lid.
    canvas.fill_rect(
        rect(at.x + 1, y + (h as f32 * 0.32).round() as i32, w - 2, 1),
        Rgba::hexa(0x000000, 0.3),
    );
    // The strap down the middle.
    let strap = (side as f32 * 0.16).max(2.0).round() as i32;
    canvas.fill_rect(
        rect(at.x + (w - strap) / 2, y, strap, h),
        Rgba::hexa(0xFFFFFF, 0.22),
    );
    // The clasp.
    canvas.fill_rect(
        rect(
            at.x + (w - strap) / 2,
            y + (h as f32 * 0.38).round() as i32,
            strap,
            (h as f32 * 0.2).max(2.0).round() as i32,
        ),
        Rgba::hexa(0xFFFFFF, 0.55),
    );
}

/// Something runnable: a rounded square with a chevron, like a
/// terminal prompt.
fn program(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, colour: Rgba) {
    let w = side;
    let h = (side as f32 * 0.84).round() as i32;
    let y = at.y + (side - h) / 2;
    canvas.rounded_rect_gradient(
        rect(at.x, y, w, h),
        radius_of(side, 0.2),
        Corners::ALL,
        colour.lighten(0.1),
        colour.darken(0.15),
    );
    let ink = Rgba::hexa(0xFFFFFF, 0.9);
    let thickness = (side as f32 * 0.08).max(1.0);
    let x0 = at.x as f32 + w as f32 * 0.26;
    let mid = y as f32 + h as f32 * 0.5;
    let reach = (side as f32 * 0.14).max(1.5);
    canvas.stroke_line(x0, mid - reach, x0 + reach, mid, thickness, ink);
    canvas.stroke_line(x0 + reach, mid, x0, mid + reach, thickness, ink);
    canvas.fill_rect(
        rect(
            (x0 + reach * 1.6) as i32,
            (mid + reach * 0.5) as i32,
            (w as f32 * 0.3) as i32,
            thickness.max(1.0) as i32,
        ),
        ink,
    );
}

/// The alias mark on its own, for an icon from a theme.
///
/// A theme's own picture for a file says nothing about the file
/// being a link, so the mark is added over the top — the same one
/// the drawn icons use, so the two kinds of icon are marked alike.
pub fn link_mark_on(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32) {
    link_mark(canvas, at, side, Rgba::hexa(0xFFFFFF, 1.0));
}

/// The little arrow that marks an alias.
fn link_mark(canvas: &mut Canvas<'_>, at: Point<i32, Logical>, side: i32, _colour: Rgba) {
    let r = (side as f32 * 0.26).max(3.0);
    let cx = at.x as f32 + side as f32 - r;
    let cy = at.y as f32 + side as f32 - r;
    canvas.fill_circle(cx, cy, r, Rgba::hexa(0x15171B, 0.9));
    canvas.stroke_circle(cx, cy, r, 1.0, Rgba::hexa(0xFFFFFF, 0.35));
    let ink = Rgba::hexa(0xFFFFFF, 0.95);
    let reach = r * 0.5;
    let thickness = (r * 0.28).max(1.0);
    // An arrow pointing up and to the right.
    canvas.stroke_line(cx - reach * 0.6, cy + reach * 0.6, cx + reach * 0.6, cy - reach * 0.6, thickness, ink);
    canvas.stroke_line(cx + reach * 0.6, cy - reach * 0.6, cx - reach * 0.1, cy - reach * 0.6, thickness, ink);
    canvas.stroke_line(cx + reach * 0.6, cy - reach * 0.6, cx + reach * 0.6, cy + reach * 0.1, thickness, ink);
}

/// A sidebar icon.
pub fn place_icon(
    canvas: &mut Canvas<'_>,
    at: Point<i32, Logical>,
    side: i32,
    sort: Sort,
    colour: Rgba,
) {
    let w = side as f32;
    let x = at.x as f32;
    let y = at.y as f32;
    let thickness = (w * 0.09).max(1.0);
    match sort {
        Sort::Home => {
            // A roof and a wall.
            canvas.stroke_line(x + w * 0.1, y + w * 0.45, x + w * 0.5, y + w * 0.12, thickness, colour);
            canvas.stroke_line(x + w * 0.5, y + w * 0.12, x + w * 0.9, y + w * 0.45, thickness, colour);
            canvas.stroke_line(x + w * 0.22, y + w * 0.42, x + w * 0.22, y + w * 0.86, thickness, colour);
            canvas.stroke_line(x + w * 0.78, y + w * 0.42, x + w * 0.78, y + w * 0.86, thickness, colour);
            canvas.stroke_line(x + w * 0.22, y + w * 0.86, x + w * 0.78, y + w * 0.86, thickness, colour);
        }
        Sort::Desktop => {
            canvas.rounded_rect_stroke(
                rect(at.x, at.y + (side as f32 * 0.14) as i32, side, (w * 0.56) as i32),
                radius_of(side, 0.12),
                Corners::ALL,
                thickness,
                colour,
            );
            canvas.stroke_line(x + w * 0.3, y + w * 0.86, x + w * 0.7, y + w * 0.86, thickness, colour);
        }
        Sort::Documents => {
            canvas.rounded_rect_stroke(
                rect(at.x + (w * 0.16) as i32, at.y, (w * 0.68) as i32, side),
                radius_of(side, 0.1),
                Corners::ALL,
                thickness,
                colour,
            );
            for index in 0..3 {
                let line = y + w * (0.32 + 0.18 * index as f32);
                canvas.stroke_line(x + w * 0.3, line, x + w * 0.7, line, thickness * 0.8, colour);
            }
        }
        Sort::Downloads => {
            canvas.stroke_line(x + w * 0.5, y + w * 0.12, x + w * 0.5, y + w * 0.62, thickness, colour);
            canvas.stroke_line(x + w * 0.5, y + w * 0.62, x + w * 0.26, y + w * 0.4, thickness, colour);
            canvas.stroke_line(x + w * 0.5, y + w * 0.62, x + w * 0.74, y + w * 0.4, thickness, colour);
            canvas.stroke_line(x + w * 0.16, y + w * 0.86, x + w * 0.84, y + w * 0.86, thickness, colour);
        }
        Sort::Music => {
            let r = w * 0.15;
            canvas.fill_circle(x + w * 0.3, y + w * 0.76, r, colour);
            canvas.fill_circle(x + w * 0.72, y + w * 0.66, r, colour);
            canvas.stroke_line(x + w * 0.3 + r - thickness / 2.0, y + w * 0.76, x + w * 0.3 + r - thickness / 2.0, y + w * 0.2, thickness, colour);
            canvas.stroke_line(x + w * 0.72 + r - thickness / 2.0, y + w * 0.66, x + w * 0.72 + r - thickness / 2.0, y + w * 0.1, thickness, colour);
            canvas.stroke_line(x + w * 0.3 + r - thickness / 2.0, y + w * 0.2, x + w * 0.72 + r - thickness / 2.0, y + w * 0.1, thickness, colour);
        }
        Sort::Pictures => {
            canvas.rounded_rect_stroke(
                rect(at.x, at.y + (w * 0.14) as i32, side, (w * 0.72) as i32),
                radius_of(side, 0.12),
                Corners::ALL,
                thickness,
                colour,
            );
            canvas.fill_circle(x + w * 0.32, y + w * 0.38, w * 0.08, colour);
            canvas.fill_polygon(
                &[
                    (x + w * 0.16, y + w * 0.78),
                    (x + w * 0.48, y + w * 0.42),
                    (x + w * 0.84, y + w * 0.78),
                ],
                colour,
            );
        }
        Sort::Videos => {
            canvas.rounded_rect_stroke(
                rect(at.x, at.y + (w * 0.2) as i32, side, (w * 0.6) as i32),
                radius_of(side, 0.12),
                Corners::ALL,
                thickness,
                colour,
            );
            canvas.fill_polygon(
                &[
                    (x + w * 0.4, y + w * 0.36),
                    (x + w * 0.66, y + w * 0.5),
                    (x + w * 0.4, y + w * 0.64),
                ],
                colour,
            );
        }
        Sort::Trash => {
            canvas.stroke_line(x + w * 0.16, y + w * 0.26, x + w * 0.84, y + w * 0.26, thickness, colour);
            canvas.stroke_line(x + w * 0.38, y + w * 0.26, x + w * 0.38, y + w * 0.14, thickness, colour);
            canvas.stroke_line(x + w * 0.62, y + w * 0.26, x + w * 0.62, y + w * 0.14, thickness, colour);
            canvas.stroke_line(x + w * 0.38, y + w * 0.14, x + w * 0.62, y + w * 0.14, thickness, colour);
            canvas.stroke_line(x + w * 0.24, y + w * 0.3, x + w * 0.3, y + w * 0.88, thickness, colour);
            canvas.stroke_line(x + w * 0.76, y + w * 0.3, x + w * 0.7, y + w * 0.88, thickness, colour);
            canvas.stroke_line(x + w * 0.3, y + w * 0.88, x + w * 0.7, y + w * 0.88, thickness, colour);
        }
        Sort::Computer | Sort::Disk => {
            canvas.rounded_rect_stroke(
                rect(at.x, at.y + (w * 0.22) as i32, side, (w * 0.56) as i32),
                radius_of(side, 0.14),
                Corners::ALL,
                thickness,
                colour,
            );
            canvas.fill_circle(x + w * 0.74, y + w * 0.5, (w * 0.07).max(1.0), colour);
        }
        Sort::Server => {
            for row in 0..2 {
                canvas.rounded_rect_stroke(
                    rect(
                        at.x,
                        at.y + (w * (0.16 + 0.38 * row as f32)) as i32,
                        side,
                        (w * 0.3) as i32,
                    ),
                    radius_of(side, 0.08),
                    Corners::ALL,
                    thickness,
                    colour,
                );
                canvas.fill_circle(
                    x + w * 0.24,
                    y + w * (0.31 + 0.38 * row as f32),
                    (w * 0.06).max(1.0),
                    colour,
                );
            }
        }
    }
}

/// A toolbar glyph, drawn inside a square of `side`.
pub fn button_icon(
    canvas: &mut Canvas<'_>,
    at: Point<i32, Logical>,
    side: i32,
    button: crate::ui::Button,
    colour: Rgba,
) {
    use crate::ui::Button;
    let w = side as f32;
    let x = at.x as f32;
    let y = at.y as f32;
    let thickness = (w * 0.1).max(1.2);
    let cx = x + w / 2.0;
    let cy = y + w / 2.0;
    match button {
        Button::Back | Button::Forward => {
            // Back points left, so its tip is on the left and its
            // two ends on the right.
            let direction = if button == Button::Back { 1.0 } else { -1.0 };
            let reach = w * 0.17;
            canvas.stroke_line(cx + reach * direction, cy - reach, cx - reach * direction * 0.4, cy, thickness, colour);
            canvas.stroke_line(cx - reach * direction * 0.4, cy, cx + reach * direction, cy + reach, thickness, colour);
        }
        Button::Up => {
            canvas.stroke_line(cx, cy + w * 0.2, cx, cy - w * 0.2, thickness, colour);
            canvas.stroke_line(cx, cy - w * 0.2, cx - w * 0.15, cy - w * 0.04, thickness, colour);
            canvas.stroke_line(cx, cy - w * 0.2, cx + w * 0.15, cy - w * 0.04, thickness, colour);
        }
        Button::NewFolder => {
            canvas.stroke_line(cx - w * 0.18, cy, cx + w * 0.18, cy, thickness, colour);
            canvas.stroke_line(cx, cy - w * 0.18, cx, cy + w * 0.18, thickness, colour);
        }
        Button::View => {
            // Four squares: the icon-view glyph.
            let cell = (w * 0.14).max(2.0).round() as i32;
            let gap = (w * 0.07).max(1.0).round() as i32;
            let left = (cx - (cell as f32 + gap as f32 / 2.0)) as i32;
            let top = (cy - (cell as f32 + gap as f32 / 2.0)) as i32;
            for row in 0..2 {
                for column in 0..2 {
                    canvas.fill_rect(
                        rect(
                            left + column * (cell + gap),
                            top + row * (cell + gap),
                            cell,
                            cell,
                        ),
                        colour,
                    );
                }
            }
        }
        Button::Hidden => {
            // An eye.
            canvas.stroke_arc(cx, cy + w * 0.16, w * 0.26, -0.9, 1.8, thickness, colour);
            canvas.stroke_arc(cx, cy - w * 0.16, w * 0.26, 2.24, 1.8, thickness, colour);
            canvas.fill_circle(cx, cy, (w * 0.08).max(1.0), colour);
        }
        Button::Search => {
            let r = w * 0.17;
            canvas.stroke_circle(cx - w * 0.04, cy - w * 0.04, r, thickness, colour);
            canvas.stroke_line(
                cx - w * 0.04 + r * 0.7,
                cy - w * 0.04 + r * 0.7,
                cx + w * 0.2,
                cy + w * 0.2,
                thickness,
                colour,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Button;

    /// Paint into a buffer and say how many pixels were touched.
    fn drawn(side: i32, paint: impl FnOnce(&mut Canvas<'_>)) -> usize {
        let pad = side * 2;
        let mut data = vec![0u8; (pad * pad * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, pad, pad).expect("a canvas");
            paint(&mut canvas);
        }
        data.chunks_exact(4).filter(|px| px[3] > 0).count()
    }

    #[test]
    fn every_kind_of_file_draws_something() {
        for kind in [
            Kind::Folder,
            Kind::Link,
            Kind::Image,
            Kind::Audio,
            Kind::Video,
            Kind::Document,
            Kind::Archive,
            Kind::Code,
            Kind::Program,
            Kind::Other,
        ] {
            let painted = drawn(32, |canvas| {
                kind_icon(
                    canvas,
                    Point::from((8, 8)),
                    32,
                    kind,
                    Rgba::hexa(0x4B9FD8, 1.0),
                    false,
                );
            });
            assert!(painted > 50, "{kind:?} drew almost nothing: {painted} px");
        }
    }

    #[test]
    fn an_icon_stays_inside_the_square_it_is_given() {
        // Painted at the very corner of a canvas exactly the size
        // of the icon: anything that spilled would be clipped away
        // and the count would drop, but more usefully this is the
        // case that panics if a primitive is given a negative size.
        for kind in [Kind::Folder, Kind::Image, Kind::Archive, Kind::Program] {
            let mut data = vec![0u8; 24 * 24 * 4];
            let mut canvas = Canvas::new(&mut data, 24, 24).expect("a canvas");
            kind_icon(
                &mut canvas,
                Point::from((0, 0)),
                24,
                kind,
                Rgba::hexa(0x4B9FD8, 1.0),
                true,
            );
        }
    }

    #[test]
    fn an_alias_is_marked_and_an_ordinary_file_is_not() {
        let plain = drawn(32, |canvas| {
            kind_icon(
                canvas,
                Point::from((8, 8)),
                32,
                Kind::Document,
                Rgba::hexa(0x888888, 1.0),
                false,
            );
        });
        let linked = drawn(32, |canvas| {
            kind_icon(
                canvas,
                Point::from((8, 8)),
                32,
                Kind::Document,
                Rgba::hexa(0x888888, 1.0),
                true,
            );
        });
        assert!(
            linked > plain,
            "the alias mark should add pixels: {plain} then {linked}"
        );
    }

    #[test]
    fn every_sidebar_icon_draws_something() {
        for sort in [
            Sort::Home,
            Sort::Desktop,
            Sort::Documents,
            Sort::Downloads,
            Sort::Music,
            Sort::Pictures,
            Sort::Videos,
            Sort::Trash,
            Sort::Computer,
            Sort::Disk,
            Sort::Server,
        ] {
            let painted = drawn(16, |canvas| {
                place_icon(
                    canvas,
                    Point::from((4, 4)),
                    16,
                    sort,
                    Rgba::hexa(0xFFFFFF, 1.0),
                );
            });
            assert!(painted > 10, "{sort:?} drew almost nothing: {painted} px");
        }
    }

    #[test]
    fn every_toolbar_glyph_draws_something() {
        for button in Button::LEFT.iter().chain(Button::RIGHT.iter()) {
            let painted = drawn(26, |canvas| {
                button_icon(
                    canvas,
                    Point::from((6, 6)),
                    26,
                    *button,
                    Rgba::hexa(0xFFFFFF, 1.0),
                );
            });
            assert!(painted > 10, "{button:?} drew almost nothing: {painted} px");
        }
    }

    /// Back points left and Forward points right.
    ///
    /// Drawn the wrong way round once: the two arrows were mirror
    /// images of each other, so the test that only compared them
    /// passed while both were backwards.
    #[test]
    fn the_arrows_point_the_way_they_go() {
        let side = 26;
        let weight = |button: Button| {
            let mut data = vec![0u8; (side * side * 4) as usize];
            {
                let mut canvas = Canvas::new(&mut data, side, side).expect("a canvas");
                button_icon(
                    &mut canvas,
                    Point::from((0, 0)),
                    side,
                    button,
                    Rgba::hexa(0xFFFFFF, 1.0),
                );
            }
            // Where the tip is, not where the mass is: a chevron
            // has two arms and one point, so most of its ink is
            // *behind* the tip. Measuring mass alone says the
            // opposite of the truth. The tip is the ink on the
            // middle row; the arms are the ink everywhere else.
            let mut tip = (0u64, 0u64);
            let mut arms = (0u64, 0u64);
            for y in 0..side {
                let middle = (y - side / 2).abs() <= 1;
                for x in 0..side {
                    let alpha = data[((y * side + x) * 4 + 3) as usize] as u64;
                    if alpha == 0 {
                        continue;
                    }
                    let into = if middle { &mut tip } else { &mut arms };
                    into.0 += x as u64 * alpha;
                    into.1 += alpha;
                }
            }
            assert!(tip.1 > 0 && arms.1 > 0, "{button:?} drew no chevron");
            (tip.0 as f64 / tip.1 as f64, arms.0 as f64 / arms.1 as f64)
        };
        let (tip, arms) = weight(Button::Back);
        assert!(
            tip < arms,
            "Back should point left: its tip is at {tip:.1} and its arms at {arms:.1}"
        );
        let (tip, arms) = weight(Button::Forward);
        assert!(
            tip > arms,
            "Forward should point right: its tip is at {tip:.1} and its arms at {arms:.1}"
        );
    }

    #[test]
    fn back_and_forward_are_mirror_images_not_the_same_picture() {
        let shot = |button: Button| {
            let mut data = vec![0u8; 26 * 26 * 4];
            {
                let mut canvas = Canvas::new(&mut data, 26, 26).expect("a canvas");
                button_icon(
                    &mut canvas,
                    Point::from((0, 0)),
                    26,
                    button,
                    Rgba::hexa(0xFFFFFF, 1.0),
                );
            }
            data
        };
        assert_ne!(
            shot(Button::Back),
            shot(Button::Forward),
            "the two arrows should not be identical"
        );
    }

    #[test]
    fn a_folder_is_tinted_with_the_accent_and_a_plain_file_is_not() {
        let accent = Rgba::hexa(0x3B74E8, 1.0);
        let plain = Rgba::hexa(0x9BA0AA, 1.0);
        assert_eq!(tint(Kind::Folder, accent, plain), accent);
        assert_eq!(tint(Kind::Other, accent, plain), plain);
        assert_eq!(tint(Kind::Document, accent, plain), plain);
        // The ones that do get a colour of their own are all
        // different, or the colour would say nothing.
        let coloured: Vec<Rgba> = [Kind::Image, Kind::Audio, Kind::Video, Kind::Archive, Kind::Code]
            .into_iter()
            .map(|kind| tint(kind, accent, plain))
            .collect();
        for (index, one) in coloured.iter().enumerate() {
            for other in coloured.iter().skip(index + 1) {
                assert_ne!(
                    (one.r, one.g, one.b),
                    (other.r, other.g, other.b),
                    "two kinds share a colour"
                );
            }
        }
    }

    #[test]
    fn a_tiny_icon_does_not_panic() {
        // Every `max` in here exists because some primitive
        // divides by the size.
        for side in 1..=10 {
            let _ = drawn(side, |canvas| {
                kind_icon(
                    canvas,
                    Point::from((0, 0)),
                    side,
                    Kind::Folder,
                    Rgba::hexa(0xFFFFFF, 1.0),
                    true,
                );
                place_icon(canvas, Point::from((0, 0)), side, Sort::Home, Rgba::hexa(0xFFFFFF, 1.0));
                button_icon(canvas, Point::from((0, 0)), side, Button::Search, Rgba::hexa(0xFFFFFF, 1.0));
            });
        }
    }
}
