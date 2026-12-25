//! The status icons, drawn rather than themed.
//!
//! BitUI draws its own icons for the same reason it draws its own pointer:
//! an icon theme is a dependency on whatever the distribution happened to
//! install, and one missing icon in a menu bar looks broken in a way nothing
//! else does. These are a handful of shapes on the same canvas the window
//! controls are painted on, sized from the bar's own metrics.
//!
//! Drawn in the language of macOS system icons: thick, uniform strokes with
//! rounded caps, organic rounded shapes, and proportions from the SF Symbols
//! grid. No icon theme is required, and every icon reads at a glance.

use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::shell::draw::canvas::{Canvas, Rgba};

/// Draw a Wi-Fi fan: three arcs and a dot, centred in `box_`.
///
/// `on` dims the whole thing rather than changing its shape: an icon that
/// means "off" by being a different icon is one the eye has to read twice.
pub fn wifi(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba, on: bool) {
    let colour = if on { colour } else { colour.with_alpha(colour.a * 0.35) };
    let size = box_.size.w.min(box_.size.h) as f32;
    let cx = box_.loc.x as f32 + box_.size.w as f32 / 2.0;
    // The fan is struck from a point below the icon, so that the arcs sit in
    // the box rather than the circles they are cut from.
    let origin = box_.loc.y as f32 + size * 0.88;
    let thickness = (size * 0.10).max(1.0);

    for step in 0..3 {
        let radius = size * (0.22 + 0.22 * step as f32);
        canvas.stroke_arc(
            cx,
            origin,
            radius,
            -std::f32::consts::FRAC_PI_4,
            std::f32::consts::FRAC_PI_2,
            thickness,
            colour,
        );
    }
    canvas.fill_circle(cx, origin, (size * 0.08).max(1.0), colour);

    if !on {
        // A single stroke through it, so "off" is legible in one look and
        // not only by brightness.
        canvas.stroke_line(
            box_.loc.x as f32 + size * 0.14,
            box_.loc.y as f32 + size * 0.14,
            box_.loc.x as f32 + size * 0.86,
            box_.loc.y as f32 + size * 0.86,
            thickness,
            colour,
        );
    }
}

/// The Bluetooth rune: a macOS-style stylised B.
pub fn bluetooth(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba, on: bool) {
    let colour = if on { colour } else { colour.with_alpha(colour.a * 0.35) };
    let size = box_.size.h as f32;
    let cx = box_.loc.x as f32 + box_.size.w as f32 / 2.0;
    let top = box_.loc.y as f32 + size * 0.10;
    let bottom = box_.loc.y as f32 + size * 0.90;
    let height = bottom - top;
    let middle = (top + bottom) / 2.0;
    // The rune is a bind-rune of two Nordic letters, and its proportions
    // are not free: the spine is the full height, the two triangles meet
    // the spine at the quarter and three-quarter marks, and their points
    // reach the same distance to the right as a quarter of the height. Get
    // those wrong and it stops reading as the Bluetooth mark and starts
    // reading as an arrow, which is what it did — the crossings were at the
    // top and the middle rather than at the quarters, so the upper half had
    // no triangle in it at all.
    let reach = height * 0.26;
    let quarter = top + height * 0.25;
    let three_quarter = top + height * 0.75;
    let thickness = (size * 0.095).max(1.0);
    let _ = middle;

    // The spine.
    canvas.stroke_line(cx, top, cx, bottom, thickness, colour);
    // The upper triangle: up the spine to the top, out to the point, back
    // to the spine at the quarter mark.
    canvas.stroke_line(cx, top, cx + reach, quarter, thickness, colour);
    canvas.stroke_line(cx + reach, quarter, cx - reach * 0.6, three_quarter, thickness, colour);
    // The lower triangle, the mirror of it.
    canvas.stroke_line(cx, bottom, cx + reach, three_quarter, thickness, colour);
    canvas.stroke_line(cx + reach, three_quarter, cx - reach * 0.6, quarter, thickness, colour);
}

/// The battery: an outline, a nub, a fill as wide as the charge left — and
/// a bolt through it when it is charging.
///
/// Charging has to be legible in one glance and without reading a number,
/// which is why it is two signals rather than one: the fill turns green and
/// a bolt is cut out of it in the colour of whatever the icon is drawn on.
/// A bolt alone disappears at a low charge, because there is no fill left
/// to put it in; a colour alone is lost on anyone who cannot tell green
/// from grey.
///
/// Returns its own width, which depends on the height it was given.
#[allow(clippy::too_many_arguments)]
pub fn battery(
    canvas: &mut Canvas<'_>,
    at: Point<i32, Logical>,
    height: i32,
    percent: i32,
    charging: bool,
    colour: Rgba,
    low: Rgba,
    charged: Rgba,
    behind: Rgba,
) -> i32 {
    let height = height.max(6);
    let body_w = (height as f32 * 1.95).round() as i32;
    let nub_w = (height as f32 * 0.14).round().max(1.0) as i32;
    let body = Rectangle::new(at, Size::from((body_w, height)));

    // macOS battery: a rounded capsule outline with a smaller nub.
    canvas.rounded_rect_stroke(
        body,
        (height as f32 * 0.28).round() as i32,
        crate::shell::draw::canvas::Corners::ALL,
        1.2,
        colour.with_alpha(colour.a * 0.60),
    );
    canvas.fill_rect(
        Rectangle::new(
            Point::from((at.x + body_w + 1, at.y + height / 3)),
            Size::from((nub_w, (height - 2 * (height / 3)).max(1))),
        ),
        colour.with_alpha(colour.a * 0.60),
    );

    // The charge itself. Never narrower than it is tall.
    let inset = (height as f32 * 0.18).round().max(1.0) as i32;
    let track = (body_w - inset * 2).max(1);
    let percent = percent.clamp(0, 100);
    let filled = if charging {
        track
    } else {
        ((track as f32 * percent as f32 / 100.0).round() as i32).clamp(1, track)
    };
    let fill_colour = if charging {
        charged
    } else if percent <= 20 {
        low
    } else {
        colour
    };
    let fill = Rectangle::new(
        Point::from((at.x + inset, at.y + inset)),
        Size::from((filled, (height - inset * 2).max(1))),
    );
    canvas.rounded_rect_gradient(
        fill,
        ((height - inset * 2) / 2).max(1),
        crate::shell::draw::canvas::Corners::ALL,
        fill_colour,
        fill_colour,
    );

    if charging {
        // Cut out of the fill: the bolt is drawn in the colour of whatever
        // is behind the icon, so it reads as a hole in the charge.
        bolt(canvas, body, behind);
    }

    body_w + nub_w + 1
}

/// The charging bolt, as a filled polygon inside `box_`.
fn bolt(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let x = box_.loc.x as f32 + box_.size.w as f32 * 0.5;
    let y = box_.loc.y as f32;
    let h = box_.size.h as f32;
    let w = box_.size.w as f32 * 0.44;
    canvas.fill_polygon(
        &[
            (x + w * 0.20, y + h * 0.06),
            (x - w * 0.42, y + h * 0.54),
            (x - w * 0.06, y + h * 0.54),
            (x - w * 0.26, y + h * 0.94),
            (x + w * 0.44, y + h * 0.44),
            (x + w * 0.06, y + h * 0.44),
        ],
        colour,
    );
}

/// The Control Centre's own button: two switches.
///
/// macOS toggles: pill tracks with circular knobs, one on and one off.
pub fn switches(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let size = box_.size.h as f32;
    let width = box_.size.w as f32 * 0.88;
    let height = (size * 0.30).max(2.0);
    let left = box_.loc.x as f32 + (box_.size.w as f32 - width) / 2.0;
    let gap = size * 0.18;
    let top = box_.loc.y as f32 + (size - height * 2.0 - gap) / 2.0;

    for row in 0..2 {
        let y = top + row as f32 * (height + gap);
        let rect = Rectangle::new(
            Point::from((left.round() as i32, y.round() as i32)),
            Size::from((width.round() as i32, height.round() as i32)),
        );
        canvas.rounded_rect_stroke(
            rect,
            (height / 2.0).round() as i32,
            crate::shell::draw::canvas::Corners::ALL,
            1.4,
            colour,
        );
        // The top switch is on and the bottom one off, so the icon reads as
        // switches rather than as two empty pills.
        let knob = height * 0.40;
        let knob_x = if row == 0 {
            left + width - height * 0.5
        } else {
            left + height * 0.5
        };
        canvas.fill_circle(knob_x, y + height / 2.0, knob, colour);
    }
}

/// BitUI's mark: the ghost.
///
/// Drawn rather than loaded, like everything else in the bar, so it is one
/// shape at every size and never a missing icon. Three parts: a dome for the
/// head, a body under it, and three bumps along the bottom with the gaps
/// between them left empty — which is what makes the eye read "sheet" rather
/// than "rounded rectangle".
///
/// The eyes are painted in `eye`, the colour of the glass behind the ghost,
/// rather than cut out of it: a hole would show whatever is behind the menu
//  bar through the ghost's face, which at a bar's size is noise.
pub fn ghost(
    canvas: &mut Canvas<'_>,
    box_: Rectangle<i32, Logical>,
    colour: Rgba,
    eye: Rgba,
) {
    let size = box_.size.w.min(box_.size.h) as f32;
    // A ghost is taller than it is wide: an outline as wide as it is tall
    // reads as a bell.
    let width = size * 0.82;
    let left = box_.loc.x as f32 + (box_.size.w as f32 - width) / 2.0;
    let top = box_.loc.y as f32 + (box_.size.h as f32 - size) / 2.0;
    let cx = left + width / 2.0;
    let radius = width / 2.0;

    // The bumps along the hem, and the body that sits on them.
    let bump = width / 6.0;
    let hem = top + size - bump;

    canvas.fill_circle(cx, top + radius, radius, colour);
    canvas.fill_rect(
        Rectangle::new(
            Point::from((left.round() as i32, (top + radius).round() as i32)),
            Size::from((
                width.round().max(1.0) as i32,
                (hem - top - radius).round().max(1.0) as i32,
            )),
        ),
        colour,
    );
    for index in 0..3 {
        canvas.fill_circle(left + bump * (1.0 + 2.0 * index as f32), hem, bump, colour);
    }

    // Two eyes, high and wide apart: that spacing is most of what makes a
    // shape look like a face rather than a bag.
    let eye_radius = (width * 0.115).max(0.9);
    let eye_y = top + radius * 0.92;
    canvas.fill_circle(cx - width * 0.20, eye_y, eye_radius, eye);
    canvas.fill_circle(cx + width * 0.20, eye_y, eye_radius, eye);
}

/// Signal strength as four rising bars, `filled` of them solid.
///
/// The empty ones are drawn too, faintly: four bars with one lit says "this
/// is a weak network", where one lone bar says "this is a short icon".
pub fn signal(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, filled: u8, colour: Rgba) {
    let count = 4;
    let gap = (box_.size.w as f32 * 0.10).max(1.0);
    let width = ((box_.size.w as f32 - gap * (count - 1) as f32) / count as f32).max(1.0);
    let bottom = (box_.loc.y + box_.size.h) as f32;
    for bar in 0..count {
        // The shortest bar is a third of the tallest, so even an empty
        // signal has a shape rather than a dot.
        let height = box_.size.h as f32 * (0.30 + 0.23 * bar as f32);
        let x = box_.loc.x as f32 + bar as f32 * (width + gap);
        let rect = Rectangle::new(
            Point::from((x.round() as i32, (bottom - height).round() as i32)),
            Size::from((width.round().max(1.0) as i32, height.round().max(1.0) as i32)),
        );
        let lit = bar < filled as i32;
        canvas.rounded_rect_gradient(
            rect,
            (width * 0.5).round() as i32,
            crate::shell::draw::canvas::Corners::ALL,
            colour.with_alpha(if lit { colour.a } else { colour.a * 0.20 }),
            colour.with_alpha(if lit { colour.a } else { colour.a * 0.20 }),
        );
    }
}

/// A padlock: a shackle over a body. For a network that wants a password.
///
/// macOS lock: a rounded body with a shackle arc over the top.
pub fn padlock(canvas: &mut Canvas<'_>, box_: Rectangle<i32, Logical>, colour: Rgba) {
    let width = box_.size.w as f32;
    let height = box_.size.h as f32;
    // The body is the bottom three fifths; the shackle arcs over the rest.
    let body_height = height * 0.55;
    let body = Rectangle::new(
        Point::from((
            box_.loc.x,
            (box_.loc.y as f32 + height - body_height).round() as i32,
        )),
        Size::from((
            width.round().max(1.0) as i32,
            body_height.round().max(1.0) as i32,
        )),
    );
    canvas.rounded_rect_gradient(
        body,
        (width * 0.20).round().max(1.0) as i32,
        crate::shell::draw::canvas::Corners::ALL,
        colour,
        colour,
    );

    // The shackle: a half ring, drawn as an arc of a stroked circle.
    let thickness = (width * 0.16).max(1.0);
    let radius = width * 0.28;
    let centre_x = box_.loc.x as f32 + width / 2.0;
    let centre_y = box_.loc.y as f32 + height - body_height;
    // Zero is twelve o'clock and the sweep is clockwise, so the shackle
    // starts at nine and comes round the top to three.
    canvas.stroke_arc(
        centre_x,
        centre_y,
        radius,
        std::f32::consts::PI * 1.5,
        std::f32::consts::PI,
        thickness,
        colour,
    );
}

#[cfg(test)]
mod tests {
    /// The Bluetooth rune is symmetric about its waist.
    ///
    /// It is a bind-rune of two letters, one above the other, and the
    /// giveaway that the proportions have gone wrong is that it stops
    /// being. It had its crossings at the top and the middle rather than
    /// at the quarters, which left no triangle at all in the upper half
    /// and made it read as an arrow.
    #[test]
    fn the_bluetooth_rune_is_the_same_the_other_way_up() {
        let side = 96;
        let mut data = vec![0u8; (side * side * 4) as usize];
        let box_ = Rectangle::new(Point::from((8, 8)), Size::from((side - 16, side - 16)));
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            bluetooth(&mut canvas, box_, Rgba::new(1.0, 1.0, 1.0, 1.0), true);
        }
        let canvas = Canvas::new(&mut data, side, side).unwrap();
        let ink = |x: i32, y: i32| canvas.pixel(x, y).map_or(0.0, |p| p.a);

        let rows: Vec<f32> = (0..side)
            .map(|y| (0..side).map(|x| ink(x, y)).sum())
            .collect();
        let total: f32 = rows.iter().sum();
        assert!(total > 50.0, "almost nothing was drawn: {total}");

        // Weigh each half against its mirror image rather than comparing
        // pixel by pixel: antialiasing never mirrors exactly.
        let middle = side / 2;
        for offset in 1..(side / 2 - 10) {
            let up = rows[(middle - offset) as usize];
            let down = rows[(middle + offset - 1) as usize];
            let apart = (up - down).abs();
            assert!(
                apart <= 2.5 + 0.12 * up.max(down),
                "row {offset} above the waist has {up} of ink and the one \
                 below has {down}: the rune is not symmetric"
            );
        }
    }

    /// Renders the glyphs large, for a person to look at.
    ///
    /// Only writes anything when `BITUI_REFERENCE_IMAGES` names a
    /// directory. Drawing is the one thing a test cannot judge.
    #[test]
    fn the_glyphs_render_for_review() {
        let side = 96;
        let mut data = vec![0u8; (side * side * 4) as usize];
        let colour = Rgba::new(1.0, 1.0, 1.0, 1.0);
        let box_ = Rectangle::new(Point::from((8, 8)), Size::from((side - 16, side - 16)));

        for (name, draw) in [
            ("glyph-bluetooth", 0),
            ("glyph-wifi", 1),
        ] {
            data.iter_mut().for_each(|byte| *byte = 0);
            {
                let mut canvas = Canvas::new(&mut data, side, side).unwrap();
                match draw {
                    0 => bluetooth(&mut canvas, box_, colour, true),
                    _ => wifi(&mut canvas, box_, colour, true),
                }
            }
            bitui_draw::canvas::dump_reference_image(name, &data, side, side);
        }
    }

    use super::*;
    use crate::shell::draw::canvas::BYTES_PER_PIXEL;

    struct Surface {
        data: Vec<u8>,
        width: i32,
        height: i32,
    }

    impl Surface {
        fn new(width: i32, height: i32) -> Self {
            Self {
                data: vec![0u8; width as usize * height as usize * BYTES_PER_PIXEL],
                width,
                height,
            }
        }

        fn canvas(&mut self) -> Canvas<'_> {
            Canvas::new(&mut self.data, self.width, self.height).unwrap()
        }

        fn pixel(&mut self, x: i32, y: i32) -> Rgba {
            self.canvas().pixel(x, y).unwrap()
        }
    }

    const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);
    const GREEN: Rgba = Rgba::new(0.188, 0.820, 0.345, 1.0);
    const RED: Rgba = Rgba::new(1.0, 0.27, 0.23, 1.0);
    const BEHIND: Rgba = Rgba::new(0.11, 0.11, 0.12, 1.0);

    fn draw(percent: i32, charging: bool) -> Surface {
        let mut surface = Surface::new(48, 24);
        {
            let mut canvas = surface.canvas();
            battery(
                &mut canvas,
                Point::from((4, 8)),
                10,
                percent,
                charging,
                WHITE,
                RED,
                GREEN,
                BEHIND,
            );
        }
        surface
    }

    #[test]
    fn a_charging_battery_is_green_and_a_flat_one_is_not() {
        // The whole point of the symbol: which of the two it is has to be
        // readable without reading the number beside it.
        let mut charging = draw(40, true);
        let mut flat = draw(40, false);
        let green = charging.pixel(8, 13);
        let plain = flat.pixel(8, 13);
        assert!(
            green.g > green.r + 0.2 && green.g > green.b + 0.2,
            "a charging battery should be green: {green:?}"
        );
        assert!(
            plain.g <= plain.r + 0.2,
            "a battery that is not charging must not look like one that is: {plain:?}"
        );
    }

    #[test]
    fn the_bolt_is_a_hole_in_the_charge() {
        // Colour alone is not enough — it has to be a shape too, or a
        // charging battery and a full one look the same to anyone who
        // cannot tell green from grey.
        let mut charging = draw(100, true);
        let mut full = draw(100, false);
        let mut found = false;
        for y in 9..19 {
            for x in 5..24 {
                let pixel = charging.pixel(x, y);
                let dark = pixel.r < 0.3 && pixel.g < 0.4 && pixel.b < 0.3;
                if dark && full.pixel(x, y).g > 0.5 {
                    found = true;
                }
            }
        }
        assert!(found, "no bolt was cut out of a charging battery's fill");
    }

    #[test]
    fn a_nearly_flat_battery_shows_it_in_red() {
        let mut low = draw(8, false);
        let mut fine = draw(80, false);
        let red = low.pixel(6, 13);
        assert!(red.r > red.g + 0.2, "a flat battery should be red: {red:?}");
        let ok = fine.pixel(6, 13);
        assert!(ok.r <= ok.g + 0.2, "a healthy battery must not be red: {ok:?}");
    }

    #[test]
    fn a_charging_battery_is_filled_whatever_its_charge() {
        // Charging at 5% still means power going in, and a sliver of green
        // in an outline says nothing at a glance.
        let mut charging = draw(5, true);
        let far_end = charging.pixel(20, 13);
        assert!(far_end.a > 0.5, "the fill should run the whole way: {far_end:?}");
    }
}
