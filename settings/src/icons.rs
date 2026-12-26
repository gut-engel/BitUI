//! The sidebar icons.
//!
//! Drawn rather than loaded. BitUI ships no icon theme of its own, and
//! borrowing the system's would mean a sidebar that changes shape
//! depending on what is installed — or empty boxes where an icon is
//! missing. Seven small shapes are cheaper than that, and they match
//! the rest of the desktop because the same canvas draws both.
//!
//! Each takes a square box and keeps inside it. The box is small, so
//! these are read at a glance rather than studied: a shape that says
//! "screen" or "keyboard" at sixteen pixels, not a picture of one.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use smithay::utils::{Logical, Rectangle};

use crate::ui::{Id, Pane};

/// The side of the box a sidebar icon is drawn in.
pub const SIZE: i32 = 17;
/// The side of the smaller mark drawn beside each row.
pub const ROW_SIZE: i32 = 16;


fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w.max(0), h.max(0)).into())
}

/// Draw `pane`'s icon with its top-left corner at `x, y`.
pub fn draw(canvas: &mut Canvas<'_>, pane: Pane, x: i32, y: i32, colour: Rgba) {
    match pane {
        Pane::Appearance => appearance(canvas, x, y, colour),
        Pane::Themes => themes(canvas, x, y, colour),
        Pane::Wallpaper => wallpaper(canvas, x, y, colour),
        Pane::Desktop => desktop(canvas, x, y, colour),
        Pane::Shortcuts => shortcuts(canvas, x, y, colour),
        Pane::Mouse => mouse(canvas, x, y, colour),
        Pane::Keyboard => keyboard(canvas, x, y, colour),
        Pane::Time => clock(canvas, x, y, colour),
        Pane::Displays => displays(canvas, x, y, colour),
        Pane::Network => network(canvas, x, y, colour),
        Pane::About => about(canvas, x, y, colour),
    }
}

/// A painter's palette: a rounded shape with three wells of colour.
///
/// Three filled dots read as paint at this size where a brush does
/// not — a brush at seventeen pixels is a line with a smudge on it.
fn themes(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let side = SIZE - 2;
    canvas.rounded_rect_stroke(
        rect(x + 1, y + 1, side, side),
        (side / 3).max(3),
        Corners::ALL,
        1.4,
        colour,
    );
    // Three wells, set off-centre so they read as arranged rather
    // than as a grid.
    let dot = (SIZE as f32 / 9.0).max(1.4);
    for (across, down) in [(0.30, 0.34), (0.64, 0.30), (0.42, 0.66)] {
        canvas.fill_circle(
            x as f32 + SIZE as f32 * across,
            y as f32 + SIZE as f32 * down,
            dot,
            colour,
        );
    }
}

/// A circle half filled: the light and dark of it.
fn appearance(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let centre = (x as f32 + SIZE as f32 / 2.0, y as f32 + SIZE as f32 / 2.0);
    let radius = SIZE as f32 / 2.0 - 1.5;
    canvas.stroke_circle(centre.0, centre.1, radius, 1.4, colour);
    // The filled half, as a run of rows rather than a half-disc
    // primitive the canvas does not have.
    let r = radius - 0.6;
    for step in 0..=(r * 2.0) as i32 {
        let dy = step as f32 - r;
        let half = (r * r - dy * dy).max(0.0).sqrt();
        canvas.fill_rect(
            rect(
                centre.0 as i32,
                (centre.1 + dy) as i32,
                half.round() as i32,
                1,
            ),
            colour,
        );
    }
}

/// A picture: a frame with a hill and a sun in it.
fn wallpaper(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let frame = rect(x + 1, y + 2, SIZE - 2, SIZE - 5);
    canvas.rounded_rect_stroke(frame, 2, Corners::ALL, 1.3, colour);
    // A hill, which is what says "picture" rather than "window".
    let base = (frame.loc.y + frame.size.h - 2) as f32;
    canvas.fill_polygon(
        &[
            ((frame.loc.x + 2) as f32, base),
            ((frame.loc.x + 6) as f32, base - 4.0),
            ((frame.loc.x + 10) as f32, base),
        ],
        colour,
    );
    canvas.fill_circle(
        (frame.loc.x + frame.size.w - 4) as f32,
        (frame.loc.y + 4) as f32,
        1.6,
        colour,
    );
}

/// A screen with a row of dots under it: the Dock.
fn desktop(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    canvas.rounded_rect_stroke(rect(x + 1, y + 2, SIZE - 2, SIZE - 7), 2, Corners::ALL, 1.3, colour);
    for index in 0..3 {
        canvas.fill_circle(
            (x + 5 + index * 4) as f32,
            (y + SIZE - 2) as f32,
            1.3,
            colour,
        );
    }
}

/// A keycap with a mark on it.
fn shortcuts(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let key = rect(x + 1, y + 3, SIZE - 2, SIZE - 6);
    canvas.rounded_rect_stroke(key, 3, Corners::ALL, 1.3, colour);
    // The command mark: a short bar, which reads as a keycap legend
    // without pretending to be a particular key.
    canvas.fill_rect(
        rect(key.loc.x + 4, key.loc.y + key.size.h / 2 - 1, key.size.w - 8, 2),
        colour,
    );
}

/// Two screens, the second behind the first.
fn displays(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    canvas.rounded_rect_stroke(rect(x + 4, y + 1, SIZE - 5, SIZE - 8), 2, Corners::ALL, 1.2, colour);
    canvas.rounded_rect_stroke(rect(x, y + 5, SIZE - 5, SIZE - 8), 2, Corners::ALL, 1.3, colour);
}

/// Three arcs and a dot: a signal.
fn network(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let centre = (x as f32 + SIZE as f32 / 2.0, y as f32 + SIZE as f32 - 3.5);
    // `stroke_arc` goes clockwise from the top and takes a sweep, not an
    // end angle, so the fan is a quarter turn starting an eighth before
    // the top. A negative sweep draws nothing at all.
    let start = -std::f32::consts::FRAC_PI_4;
    let sweep = std::f32::consts::FRAC_PI_2;
    for (index, radius) in [3.0_f32, 5.5, 8.0].into_iter().enumerate() {
        // A touch dimmer further out, the way a signal is drawn
        // everywhere, so the shape reads even at this size.
        let fade = 1.0 - index as f32 * 0.12;
        canvas.stroke_arc(
            centre.0,
            centre.1,
            radius,
            start,
            sweep,
            1.3,
            colour.with_alpha(colour.a * fade),
        );
    }
    canvas.fill_circle(centre.0, centre.1, 1.5, colour);
}

/// A ring with a bar in it: information.
fn about(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let centre = (x as f32 + SIZE as f32 / 2.0, y as f32 + SIZE as f32 / 2.0);
    canvas.stroke_circle(centre.0, centre.1, SIZE as f32 / 2.0 - 1.5, 1.3, colour);
    canvas.fill_circle(centre.0, centre.1 - 3.0, 1.0, colour);
    canvas.fill_rect(rect(centre.0 as i32, centre.1 as i32 - 1, 2, 5), colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas_of(side: i32) -> Vec<u8> {
        vec![0; (side * side * 4) as usize]
    }

    /// How many pixels the icon actually put down.
    fn drawn(pane: Pane, side: i32, at: i32) -> usize {
        let mut data = canvas_of(side);
        let mut canvas = Canvas::new(&mut data, side, side).expect("a canvas");
        draw(&mut canvas, pane, at, at, Rgba::hexa(0xFFFFFF, 1.0));
        (0..side)
            .flat_map(|y| (0..side).map(move |x| (x, y)))
            .filter(|(x, y)| canvas.pixel(*x, *y).is_some_and(|pixel| pixel.a > 0.02))
            .count()
    }

    #[test]
    fn every_pane_draws_something() {
        for pane in Pane::ALL {
            let count = drawn(pane, 40, 8);
            assert!(count > 12, "{pane:?} drew only {count} pixels");
        }
    }

    #[test]
    fn every_icon_stays_inside_its_box() {
        // Drawn at the origin of a canvas exactly one pixel larger than
        // the box on each side: anything outside lands in the margin,
        // and the margin must stay empty.
        let side = SIZE + 8;
        for pane in Pane::ALL {
            let mut data = canvas_of(side);
            let mut canvas = Canvas::new(&mut data, side, side).expect("a canvas");
            draw(&mut canvas, pane, 4, 4, Rgba::hexa(0xFFFFFF, 1.0));
            for y in 0..side {
                for x in 0..side {
                    let inside = (4..4 + SIZE).contains(&x) && (4..4 + SIZE).contains(&y);
                    if inside {
                        continue;
                    }
                    let pixel = canvas.pixel(x, y).expect("in range");
                    assert!(
                        pixel.a <= 0.02,
                        "{pane:?} drew outside its box at ({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn every_icon_is_different() {
        // Two panes with the same picture would be worse than no
        // pictures: it would say they are the same page.
        let mut seen: Vec<(Pane, usize)> = Vec::new();
        for pane in Pane::ALL {
            let count = drawn(pane, 40, 8);
            if let Some((other, _)) = seen.iter().find(|(_, had)| *had == count) {
                panic!("{pane:?} and {other:?} drew the same {count} pixels");
            }
            seen.push((pane, count));
        }
    }

    #[test]
    fn an_icon_drawn_off_the_canvas_does_not_panic() {
        let mut data = canvas_of(20);
        let mut canvas = Canvas::new(&mut data, 20, 20).expect("a canvas");
        for pane in Pane::ALL {
            draw(&mut canvas, pane, -30, -30, Rgba::hexa(0xFFFFFF, 1.0));
            draw(&mut canvas, pane, 40, 40, Rgba::hexa(0xFFFFFF, 1.0));
        }
    }
}

/// A palette, small: the same shape as the sidebar icon.
fn palette(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let side = b.side - 3;
    canvas.rounded_rect_stroke(
        rect(b.x + 1, b.y + 2, side, side),
        (side / 3).max(2),
        Corners::ALL,
        1.3,
        colour,
    );
    let dot = (b.side as f32 / 11.0).max(1.2);
    for (across, down) in [(0.32, 0.40), (0.62, 0.36), (0.44, 0.68)] {
        canvas.fill_circle(
            b.x as f32 + b.side as f32 * across,
            b.y as f32 + b.side as f32 * down,
            dot,
            colour,
        );
    }
}

/// An arrow into a tray: something coming from elsewhere onto this
/// machine.
fn download(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let middle = b.x as f32 + b.side as f32 / 2.0;
    let top = b.y as f32 + 2.0;
    let stem = b.y as f32 + b.side as f32 * 0.58;
    canvas.stroke_line(middle, top, middle, stem, 1.4, colour);
    // The head, as two strokes meeting at the point.
    let spread = b.side as f32 * 0.22;
    canvas.stroke_line(middle - spread, stem - spread, middle, stem, 1.4, colour);
    canvas.stroke_line(middle + spread, stem - spread, middle, stem, 1.4, colour);
    // And the tray it lands in.
    let base = b.y + b.side - 2;
    canvas.stroke_line(
        b.x as f32 + 2.0,
        base as f32,
        b.x as f32 + b.side as f32 - 2.0,
        base as f32,
        1.4,
        colour,
    );
}

/// Two letters at different sizes: text, and the size of it.
fn letter(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    // A small A and a large A, drawn as strokes rather than set in
    // the font: at sixteen pixels a glyph would be a smudge.
    let base = b.y as f32 + b.side as f32 - 2.5;
    for (left, height, weight) in [
        (b.x as f32 + 1.5, b.side as f32 * 0.42, 1.2_f32),
        (b.x as f32 + b.side as f32 * 0.52, b.side as f32 * 0.74, 1.4),
    ] {
        let width = height * 0.62;
        let apex = left + width / 2.0;
        canvas.stroke_line(left, base, apex, base - height, weight, colour);
        canvas.stroke_line(apex, base - height, left + width, base, weight, colour);
        // The crossbar.
        canvas.stroke_line(
            left + width * 0.22,
            base - height * 0.32,
            left + width * 0.78,
            base - height * 0.32,
            weight,
            colour,
        );
    }
}

/// A magnifying glass.
fn magnifier(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let radius = b.side as f32 * 0.30;
    let centre = (
        b.x as f32 + b.side as f32 * 0.42,
        b.y as f32 + b.side as f32 * 0.42,
    );
    canvas.stroke_circle(centre.0, centre.1, radius, 1.4, colour);
    // The handle, running out from the rim at forty-five degrees.
    let out = radius * 0.72;
    canvas.stroke_line(
        centre.0 + out,
        centre.1 + out,
        b.x as f32 + b.side as f32 - 2.0,
        b.y as f32 + b.side as f32 - 2.0,
        1.5,
        colour,
    );
}

/// A folder: a tab and a body.
fn folder(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let top = b.y + 4;
    let bottom = b.y + b.side - 3;
    // The tab, over the left third.
    canvas.stroke_line(
        b.x as f32 + 1.5,
        top as f32,
        b.x as f32 + b.side as f32 * 0.42,
        top as f32,
        1.3,
        colour,
    );
    canvas.rounded_rect_stroke(
        rect(b.x + 1, top + 2, b.side - 3, bottom - top - 2),
        2,
        Corners::ALL,
        1.3,
        colour,
    );
}

/// Two arrows crossing: a jumbled order.
fn shuffle(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let left = b.x as f32 + 2.0;
    let right = b.x as f32 + b.side as f32 - 2.0;
    let top = b.y as f32 + b.side as f32 * 0.32;
    let bottom = b.y as f32 + b.side as f32 * 0.68;
    canvas.stroke_line(left, top, right, bottom, 1.3, colour);
    canvas.stroke_line(left, bottom, right, top, 1.3, colour);
    // A head on each, at the right.
    let nib = b.side as f32 * 0.18;
    canvas.stroke_line(right, bottom, right - nib, bottom, 1.3, colour);
    canvas.stroke_line(right, bottom, right, bottom - nib, 1.3, colour);
    canvas.stroke_line(right, top, right - nib, top, 1.3, colour);
    canvas.stroke_line(right, top, right, top + nib, 1.3, colour);
}

/// Which mark goes beside a row.
///
/// Grouped by what the setting *is about* rather than by what kind of
/// control it has: two sliders that change different things should not
/// look like the same setting. Anything without a mark of its own gets
/// none at all, which is better than a row of identical dots.
pub fn row(canvas: &mut Canvas<'_>, id: &Id, x: i32, y: i32, colour: Rgba) {
    let b = Box_ { x, y, side: ROW_SIZE };
    match id {
        Id::Theme => contrast(canvas, b, colour),
        Id::Panels | Id::MenuBar => bar(canvas, b, colour),
        Id::PanelGlass | Id::LiquidGlass => layers(canvas, b, colour),
        Id::DockPlacement | Id::DockAutohide => dock(canvas, b, colour),
        // The two delays are about time, not about the Dock.
        Id::DockRevealDelay | Id::DockHideDelay => clock_mark(canvas, b, colour),
        Id::BarHeight => ruler(canvas, b, colour),
        Id::ControlsReveal => lights(canvas, b, colour),
        Id::ControlsNotch => notch(canvas, b, colour),
        Id::CornerRadius => corner(canvas, b, colour),
        Id::CursorHeight | Id::InvertCursor => arrow(canvas, b, colour),
        Id::Wobbly | Id::WobblyStrength => wave(canvas, b, colour),
        Id::Wallpaper | Id::WallpaperPreview => frame(canvas, b, colour),
        Id::MouseNaturalScroll | Id::MouseSpeed | Id::LeftHanded | Id::MiddleEmulation => {
            mouse_mark(canvas, b, colour)
        }
        Id::NaturalScroll | Id::TouchpadSpeed | Id::TapToClick | Id::DisableWhileTyping => {
            pad(canvas, b, colour)
        }
        Id::KeyboardLayout | Id::KeyboardVariant => keycap(canvas, b, colour),
        Id::RepeatDelay | Id::RepeatRate => repeat(canvas, b, colour),
        Id::TwentyFourHour | Id::ShowSeconds => clock_mark(canvas, b, colour),
        Id::ShowDate | Id::ShowWeekday => calendar(canvas, b, colour),
        Id::NetworkBackend => signal(canvas, b, colour),
        Id::BluetoothBackend => bluetooth(canvas, b, colour),
        Id::ScreenScale(_) | Id::ScreenPrimary(_) | Id::ScreenEnabled(_) => {
            screen(canvas, b, colour)
        }
        Id::Shortcut(_) | Id::ShortcutKeys | Id::ShortcutBuiltin => keycap(canvas, b, colour),
        Id::ShortcutNew | Id::ShortcutSave => plus(canvas, b, colour),
        Id::ShortcutCancel => cross(canvas, b, colour),
        Id::ShortcutTarget => play(canvas, b, colour),
        Id::ShortcutCommand => prompt(canvas, b, colour),
        Id::ThemeManaging | Id::ThemeKind => palette(canvas, b, colour),
        Id::ThemeChosen => contrast(canvas, b, colour),
        Id::ThemeSample => {}
        Id::ThemeCursorSize => arrow(canvas, b, colour),
        Id::ThemeFontSize => letter(canvas, b, colour),
        Id::ThemeInstallPath | Id::ThemeInstall | Id::ThemeDownload => {
            download(canvas, b, colour)
        }
        Id::ThemeRemove => cross(canvas, b, colour),
        Id::ThemeBrowse => signal(canvas, b, colour),
        Id::ThemeSearchText | Id::ThemeSearch | Id::ThemeResult => {
            magnifier(canvas, b, colour)
        }
        Id::WallpaperGallery => frame(canvas, b, colour),
        Id::WallpaperFolder(_) | Id::WallpaperFolderNew | Id::WallpaperFolderAdd => {
            folder(canvas, b, colour)
        }
        Id::WallpaperRotate | Id::WallpaperInterval => repeat(canvas, b, colour),
        Id::WallpaperShuffle => shuffle(canvas, b, colour),
        // About the shape of the screen, so it is the screen.
        Id::WallpaperFit => screen(canvas, b, colour),
        Id::WallpaperWarnLarge => caution(canvas, b, colour),
        Id::Note => {}
    }
}

/// Whether a row has a mark, so the layout knows whether to leave room.
pub fn has_row_icon(id: &Id) -> bool {
    !matches!(id, Id::Note)
}

/// The square an icon is drawn in, so each shape can be written in
/// terms of its own box rather than of the caller's coordinates.
/// A mouse: a rounded body with a scroll wheel at the top.
fn mouse(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let w = SIZE - 6;
    let body = rect(x + 3, y + 1, w, SIZE - 2);
    canvas.rounded_rect_stroke(body, w / 2, Corners::ALL, 1.4, colour);
    // The wheel, and the seam it sits in.
    canvas.fill_rect(rect(x + SIZE / 2, y + 4, 1, 4), colour);
    canvas.fill_rect(rect(x + 3, y + SIZE / 2 - 1, w, 1), colour.with_alpha(colour.a * 0.5));
}

/// A keyboard: a case with three rows of keys.
fn keyboard(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let case = rect(x, y + 3, SIZE, SIZE - 6);
    canvas.rounded_rect_stroke(case, 2, Corners::ALL, 1.3, colour);
    let dim = colour.with_alpha(colour.a * 0.8);
    for row in 0..2 {
        for key in 0..4 {
            canvas.fill_rect(rect(x + 3 + key * 3, y + 6 + row * 3, 2, 2), dim);
        }
    }
    // The space bar.
    canvas.fill_rect(rect(x + 5, y + 12, SIZE - 10, 1), dim);
}

/// A clock face with hands.
fn clock(canvas: &mut Canvas<'_>, x: i32, y: i32, colour: Rgba) {
    let cx = x as f32 + SIZE as f32 / 2.0;
    let cy = y as f32 + SIZE as f32 / 2.0;
    let radius = SIZE as f32 / 2.0 - 1.4;
    canvas.stroke_circle(cx, cy, radius, 1.4, colour);
    // Ten past ten, which is how a clock is always drawn: it leaves
    // the face open rather than striking through it.
    canvas.stroke_line(cx, cy, cx + radius * 0.46, cy - radius * 0.30, 1.3, colour);
    canvas.stroke_line(cx, cy, cx - radius * 0.34, cy - radius * 0.48, 1.3, colour);
}

/// The row mark for a mouse setting: the same shape, smaller.
fn mouse_mark(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let w = b.side - 7;
    canvas.rounded_rect_stroke(b.rect(3, 1, w, b.side - 2), w / 2, Corners::ALL, 1.2, colour);
    canvas.fill_rect(b.rect(b.side / 2 - 1, 3, 1, 3), colour);
}

/// A touchpad: a wide rounded rectangle with a finger on it.
fn pad(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(0, 2, b.side, b.side - 5), 2, Corners::ALL, 1.2, colour);
    let (cx, cy) = b.centre();
    canvas.fill_circle(cx + 1.5, cy, 1.6, colour);
}

/// Two chevrons chasing each other: something that repeats.
fn repeat(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, cy) = b.centre();
    let reach = b.side as f32 * 0.22;
    for step in [-1.0_f32, 1.0] {
        let at = cx + step * reach * 0.9;
        canvas.stroke_line(at - reach * 0.5, cy - reach, at + reach * 0.3, cy, 1.2, colour);
        canvas.stroke_line(at + reach * 0.3, cy, at - reach * 0.5, cy + reach, 1.2, colour);
    }
}

/// The row mark for a clock setting.
fn clock_mark(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, cy) = b.centre();
    let radius = b.side as f32 / 2.0 - 1.4;
    canvas.stroke_circle(cx, cy, radius, 1.2, colour);
    canvas.stroke_line(cx, cy, cx + radius * 0.46, cy - radius * 0.28, 1.1, colour);
    canvas.stroke_line(cx, cy, cx - radius * 0.3, cy - radius * 0.46, 1.1, colour);
}

/// A calendar: a page with its two hanging tabs.
fn calendar(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(1, 3, b.side - 2, b.side - 5), 2, Corners::ALL, 1.2, colour);
    canvas.fill_rect(b.rect(4, 1, 1, 3), colour);
    canvas.fill_rect(b.rect(b.side - 5, 1, 1, 3), colour);
    // The week's rule under the month.
    canvas.fill_rect(b.rect(2, 7, b.side - 4, 1), colour.with_alpha(colour.a * 0.6));
}


#[derive(Clone, Copy)]
struct Box_ {
    x: i32,
    y: i32,
    side: i32,
}

impl Box_ {
    fn rect(self, dx: i32, dy: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        rect(self.x + dx, self.y + dy, w, h)
    }
    fn centre(self) -> (f32, f32) {
        (
            self.x as f32 + self.side as f32 / 2.0,
            self.y as f32 + self.side as f32 / 2.0,
        )
    }
}

fn contrast(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, cy) = b.centre();
    let r = b.side as f32 / 2.0 - 1.5;
    canvas.stroke_circle(cx, cy, r, 1.3, colour);
    let inner = r - 0.6;
    for step in 0..=(inner * 2.0) as i32 {
        let dy = step as f32 - inner;
        let half = (inner * inner - dy * dy).max(0.0).sqrt();
        canvas.fill_rect(
            rect(cx as i32, (cy + dy) as i32, half.round() as i32, 1),
            colour,
        );
    }
}

fn bar(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(1, 3, b.side - 2, b.side - 6), 2, Corners::ALL, 1.2, colour);
    canvas.fill_rect(b.rect(1, 3, b.side - 2, 3), colour);
}

fn layers(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(0, 2, b.side - 4, b.side - 8), 2, Corners::ALL, 1.2, colour);
    canvas.rounded_rect_stroke(b.rect(4, 7, b.side - 4, b.side - 8), 2, Corners::ALL, 1.2, colour);
}

fn dock(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(0, 5, b.side, b.side - 8), 3, Corners::ALL, 1.2, colour);
    for index in 0..3 {
        canvas.fill_rect(b.rect(3 + index * 4, 8, 2, 2), colour);
    }
}

fn ruler(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(1, 4, b.side - 2, b.side - 8), 2, Corners::ALL, 1.2, colour);
    for index in 0..3 {
        canvas.fill_rect(b.rect(4 + index * 4, 4, 1, 3), colour);
    }
}

fn lights(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    for index in 0..3 {
        canvas.fill_circle(
            b.x as f32 + 3.0 + index as f32 * 5.0,
            b.centre().1,
            2.0,
            colour.with_alpha(colour.a * (1.0 - index as f32 * 0.22)),
        );
    }
}

fn notch(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(0, 3, b.side, b.side - 6), 2, Corners::ALL, 1.2, colour);
    // The notch itself: a tab hanging off the top edge, which is the
    // one shape in BitUI that is not borrowed from anywhere.
    canvas.fill_rect(b.rect(b.side / 2 - 3, 3, 6, 4), colour);
}

fn corner(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(
        b.rect(2, 2, b.side - 2, b.side - 2),
        5,
        Corners::ALL,
        1.3,
        colour,
    );
}

fn arrow(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.fill_polygon(
        &[
            (b.x as f32 + 4.0, b.y as f32 + 2.0),
            (b.x as f32 + 4.0, b.y as f32 + b.side as f32 - 3.0),
            (b.x as f32 + 8.0, b.y as f32 + b.side as f32 - 7.0),
            (b.x as f32 + 12.0, b.y as f32 + b.side as f32 - 7.0),
        ],
        colour,
    );
}

fn wave(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    // A line with a kink in it: the shortest way to say "this bends".
    let y = b.centre().1;
    let left = b.x as f32 + 1.0;
    let right = b.x as f32 + b.side as f32 - 1.0;
    let mid = (left + right) / 2.0;
    canvas.stroke_line(left, y + 3.0, mid - 1.0, y - 3.0, 1.3, colour);
    canvas.stroke_line(mid - 1.0, y - 3.0, mid + 1.0, y + 3.0, 1.3, colour);
    canvas.stroke_line(mid + 1.0, y + 3.0, right, y - 3.0, 1.3, colour);
}

fn frame(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let f = b.rect(0, 2, b.side, b.side - 5);
    canvas.rounded_rect_stroke(f, 2, Corners::ALL, 1.2, colour);
    let base = (f.loc.y + f.size.h - 2) as f32;
    canvas.fill_polygon(
        &[
            ((f.loc.x + 2) as f32, base),
            ((f.loc.x + 6) as f32, base - 4.0),
            ((f.loc.x + 10) as f32, base),
        ],
        colour,
    );
}

fn signal(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, _) = b.centre();
    let cy = b.y as f32 + b.side as f32 - 3.0;
    let start = -std::f32::consts::FRAC_PI_4;
    let sweep = std::f32::consts::FRAC_PI_2;
    for radius in [3.0_f32, 6.0] {
        canvas.stroke_arc(cx, cy, radius, start, sweep, 1.2, colour);
    }
    canvas.fill_circle(cx, cy, 1.3, colour);
}

fn bluetooth(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, _) = b.centre();
    let top = b.y as f32 + 2.0;
    let bottom = b.y as f32 + b.side as f32 - 2.0;
    let mid = (top + bottom) / 2.0;
    let w = 3.5;
    canvas.stroke_line(cx, top, cx, bottom, 1.2, colour);
    canvas.stroke_line(cx, top, cx + w, mid - 3.0, 1.2, colour);
    canvas.stroke_line(cx + w, mid - 3.0, cx - w, mid + 3.0, 1.2, colour);
    canvas.stroke_line(cx - w, mid - 3.0, cx + w, mid + 3.0, 1.2, colour);
    canvas.stroke_line(cx + w, mid + 3.0, cx, bottom, 1.2, colour);
}

fn screen(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(0, 2, b.side, b.side - 7), 2, Corners::ALL, 1.2, colour);
    canvas.fill_rect(b.rect(b.side / 2 - 3, b.side - 4, 6, 1), colour);
}

/// A caution triangle: the one mark that has to read as a warning
/// rather than as decoration, so it is the familiar shape and not a
/// cleverer one.
fn caution(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, _) = b.centre();
    let top = b.y as f32 + 2.0;
    let base = b.y as f32 + b.side as f32 - 3.0;
    let half = (b.side as f32) / 2.0 - 1.0;
    canvas.stroke_line(cx, top, cx + half, base, 1.2, colour);
    canvas.stroke_line(cx + half, base, cx - half, base, 1.2, colour);
    canvas.stroke_line(cx - half, base, cx, top, 1.2, colour);
    // The bar and the dot, with a gap between them: without the gap it
    // is a line, and a line in a triangle is not a warning sign.
    canvas.fill_rect(rect(cx as i32, (top + 4.0) as i32, 1, 4), colour);
    canvas.fill_rect(rect(cx as i32, (base - 3.0) as i32, 1, 1), colour);
}

fn keycap(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let key = b.rect(0, 3, b.side, b.side - 6);
    canvas.rounded_rect_stroke(key, 3, Corners::ALL, 1.2, colour);
    canvas.fill_rect(
        rect(key.loc.x + 3, key.loc.y + key.size.h / 2 - 1, key.size.w - 6, 2),
        colour,
    );
}

fn plus(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, cy) = b.centre();
    canvas.fill_rect(rect(cx as i32 - 5, cy as i32 - 1, 11, 2), colour);
    canvas.fill_rect(rect(cx as i32 - 1, cy as i32 - 5, 2, 11), colour);
}

fn cross(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, cy) = b.centre();
    canvas.stroke_line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, 1.4, colour);
    canvas.stroke_line(cx + 4.0, cy - 4.0, cx - 4.0, cy + 4.0, 1.4, colour);
}

fn play(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    let (cx, cy) = b.centre();
    canvas.fill_polygon(
        &[
            (cx - 3.5, cy - 5.0),
            (cx + 5.0, cy),
            (cx - 3.5, cy + 5.0),
        ],
        colour,
    );
}

fn prompt(canvas: &mut Canvas<'_>, b: Box_, colour: Rgba) {
    canvas.rounded_rect_stroke(b.rect(0, 2, b.side, b.side - 5), 2, Corners::ALL, 1.2, colour);
    // A chevron and a line: a prompt waiting for a command.
    canvas.stroke_line(
        b.x as f32 + 3.0,
        b.y as f32 + 6.0,
        b.x as f32 + 6.0,
        b.y as f32 + 8.5,
        1.2,
        colour,
    );
    canvas.stroke_line(
        b.x as f32 + 6.0,
        b.y as f32 + 8.5,
        b.x as f32 + 3.0,
        b.y as f32 + 11.0,
        1.2,
        colour,
    );
    canvas.fill_rect(b.rect(8, 10, 5, 1), colour);
}
