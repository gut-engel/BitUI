//! Drawing the lock screen.
//!
//! Deliberately the same picture as the login screen: the same clock in
//! the same place, the same circle with the same initial, the same pill
//! for the password. Locking and logging in are the same act from the
//! person's side, and a desktop that draws them two different ways is
//! telling them something untrue about the machine.
//!
//! The painter is never given the password — only how many characters
//! have been typed. There is no reason for drawing code to hold a
//! secret, and the easiest way to be sure it never leaks one is not to
//! give it one.

use crate::shell::draw::canvas::{Canvas, Corners, Rgba};
use crate::shell::draw::text::Font;
use smithay::utils::{Logical, Point, Rectangle, Size};

const INK: Rgba = Rgba {
    r: 0.93,
    g: 0.94,
    b: 0.96,
    a: 1.0,
};

/// Everything the painter needs, and nothing it does not.
pub struct Screen<'a> {
    pub size: Size<i32, Logical>,
    /// How many characters are in the password, to draw as dots.
    pub typed: usize,
    pub display_name: &'a str,
    pub caption: &'a str,
    pub caption_is_error: bool,
    pub clock: &'a str,
    pub busy: bool,
    /// 0 while sliding in, 1 once fully locked.
    pub reveal: f32,
    /// Sideways offset for the "that was wrong" shake, in pixels.
    pub shake: f32,
}

/// Where each piece goes. Pure arithmetic, so it can be tested without
/// a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub screen: Size<i32, Logical>,
    pub clock_baseline: i32,
    pub avatar: Rectangle<i32, Logical>,
    pub name_baseline: i32,
    pub field: Rectangle<i32, Logical>,
    pub caption_baseline: i32,
}

pub const FIELD_WIDTH: i32 = 360;
pub const FIELD_HEIGHT: i32 = 36;
const AVATAR: i32 = 88;

pub fn layout(screen: Size<i32, Logical>) -> Layout {
    let centre_x = screen.w / 2;
    // The group sits a little above the middle. Dead centre reads as
    // lower than centre once there is a clock above it.
    let group_top = (screen.h as f32 * 0.34) as i32;

    let avatar = Rectangle::new(
        Point::from((centre_x - AVATAR / 2, group_top)),
        Size::from((AVATAR, AVATAR)),
    );
    let name_baseline = avatar.loc.y + AVATAR + 28;
    let field = Rectangle::new(
        Point::from((centre_x - FIELD_WIDTH / 2, name_baseline + 14)),
        Size::from((FIELD_WIDTH, FIELD_HEIGHT)),
    );

    Layout {
        screen,
        // Clipped to the top of the screen on a very short one.
        clock_baseline: (screen.h as f32 * 0.16).max(48.0) as i32,
        avatar,
        name_baseline,
        field,
        caption_baseline: field.loc.y + FIELD_HEIGHT + 26,
    }
}

pub fn paint(
    canvas: &mut Canvas<'_>,
    font: &mut Font,
    strong: &mut Font,
    screen: &Screen<'_>,
) {
    let l = layout(screen.size);
    let whole = Rectangle::from_size(screen.size);

    // Start from nothing. `Painted` hands back the same buffer it used
    // last time and does not clear it, which is right for a painter
    // that covers its whole surface opaquely and wrong for this one:
    // the scrim is translucent, so without this each repaint blended
    // another layer over the last. Over the course of a fade-in that
    // reached full opacity, and the wallpaper this is supposed to sit
    // over disappeared behind a flat dark rectangle.
    canvas.clear();

    // The desktop picture is *not* drawn here. The renderer puts the
    // wallpaper behind this surface and composites nothing else of the
    // session while the screen is locked, so this is a scrim over a
    // picture that is already on the glass. Drawing it again would hold
    // a second copy of several megabytes for as long as the session
    // lasts, and it measured as the difference between meeting the
    // memory budget and missing it.
    let height = screen.size.h.max(1) as f32;

    // The scrim is also the animation: it deepens as the screen locks,
    // so the desktop recedes rather than being replaced. It never
    // reaches full opacity — the picture stays a picture.
    let depth = 0.40 + 0.52 * screen.reveal;
    canvas.rounded_rect_with(whole, 0, Corners::ALL, |_, y| {
        let down = (y as f32 / height).clamp(0.0, 1.0);
        let from_middle = ((down - 0.5).abs() * 2.0).powf(1.5);
        Rgba::new(0.016, 0.020, 0.031, (depth * (0.80 + from_middle * 0.28)).min(0.97))
    });

    // Everything after this fades in, and slides a little as it does.
    // Nothing else on the screen moves, which is the whole point: the
    // one thing that moved is the thing that wants attention.
    canvas.set_alpha(screen.reveal);
    let rise = ((1.0 - screen.reveal) * 14.0) as i32;
    let shake = screen.shake.round() as i32;

    // The clock.
    let clock_size = 56.0;
    let clock_width = strong.measure(screen.clock, clock_size);
    strong.draw(
        canvas,
        (screen.size.w - clock_width) / 2,
        l.clock_baseline + rise,
        screen.clock,
        clock_size,
        INK.with_alpha(0.95),
    );

    // The circle, with the initial of whoever is logged in.
    let avatar = Rectangle::new(
        Point::from((l.avatar.loc.x + shake, l.avatar.loc.y + rise)),
        l.avatar.size,
    );
    let cx = avatar.loc.x as f32 + avatar.size.w as f32 / 2.0;
    let cy = avatar.loc.y as f32 + avatar.size.h as f32 / 2.0;
    let radius = avatar.size.w as f32 / 2.0;
    canvas.fill_circle(cx, cy, radius, Rgba::new(1.0, 1.0, 1.0, 0.10));
    canvas.stroke_circle(cx, cy, radius - 0.5, 1.0, Rgba::new(1.0, 1.0, 1.0, 0.18));

    let initial: String = screen
        .display_name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_owned());
    let initial_size = 34.0;
    let initial_width = font.measure(&initial, initial_size);
    font.draw(
        canvas,
        avatar.loc.x + (avatar.size.w - initial_width) / 2,
        avatar.loc.y + (avatar.size.h + initial_size as i32) / 2 - 4,
        &initial,
        initial_size,
        INK.with_alpha(0.88),
    );

    // The name.
    let name_size = 15.0;
    let name_width = font.measure(screen.display_name, name_size);
    font.draw(
        canvas,
        (screen.size.w - name_width) / 2 + shake,
        l.name_baseline + rise,
        screen.display_name,
        name_size,
        INK.with_alpha(0.92),
    );

    // The password field: a pill with one dot per character.
    let field = Rectangle::new(
        Point::from((l.field.loc.x + shake, l.field.loc.y + rise)),
        l.field.size,
    );
    canvas.rounded_rect_gradient(
        field,
        FIELD_HEIGHT / 2,
        Corners::ALL,
        Rgba::new(1.0, 1.0, 1.0, 0.12),
        Rgba::new(1.0, 1.0, 1.0, 0.08),
    );
    let edge = if screen.caption_is_error {
        Rgba::new(1.0, 0.42, 0.40, 0.55)
    } else {
        Rgba::new(1.0, 1.0, 1.0, 0.18)
    };
    canvas.rounded_rect_stroke(field, FIELD_HEIGHT / 2, Corners::ALL, 1.0, edge);

    if screen.busy {
        // Three dots while PAM is thinking, rather than a count that
        // would say how long the password is.
        let cy = field.loc.y as f32 + FIELD_HEIGHT as f32 / 2.0;
        for index in 0..3 {
            let cx = field.loc.x as f32 + field.size.w as f32 / 2.0 - 14.0 + index as f32 * 14.0;
            canvas.fill_circle(cx, cy, 3.0, INK.with_alpha(0.55));
        }
    } else {
        let cy = field.loc.y as f32 + FIELD_HEIGHT as f32 / 2.0;
        // Capped, so a long password does not run out of the pill.
        let shown = screen.typed.min(24);
        for index in 0..shown {
            let cx = field.loc.x as f32 + 18.0 + index as f32 * 13.0;
            canvas.fill_circle(cx, cy, 3.2, INK.with_alpha(0.80));
        }
    }

    // The caption: a prompt, or why the last attempt failed.
    let caption_size = 12.0;
    let caption_width = font.measure(screen.caption, caption_size);
    let caption_colour = if screen.caption_is_error {
        Rgba::new(1.0, 0.52, 0.49, 0.95)
    } else {
        INK.with_alpha(0.55)
    };
    font.draw(
        canvas,
        (screen.size.w - caption_width) / 2,
        l.caption_baseline + rise,
        screen.caption,
        caption_size,
        caption_colour,
    );

    canvas.set_alpha(1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scrim_is_dark_enough_to_hide_what_is_behind_it() {
        // The lock does not paint the wallpaper — the renderer leaves
        // it behind this surface — so this surface must be dark enough
        // that a bright picture cannot be read through it, and dark
        // everywhere rather than only in the middle.
        use crate::shell::draw::canvas::Canvas;
        let (w, h) = (320, 240);
        let mut data = vec![0u8; (w * h * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, w, h).unwrap();
            let whole = Rectangle::from_size(Size::from((w, h)));
            let height = h as f32;
            let depth: f32 = 0.40 + 0.52;
            canvas.rounded_rect_with(whole, 0, Corners::ALL, |_, y| {
                let down = (y as f32 / height).clamp(0.0, 1.0);
                let from_middle = ((down - 0.5).abs() * 2.0).powf(1.5);
                Rgba::new(0.016, 0.020, 0.031, (depth * (0.80 + from_middle * 0.28)).min(0.97))
            });
        }
        let canvas = Canvas::new(&mut data, w, h).unwrap();
        for y in [0, h / 4, h / 2, h * 3 / 4, h - 1] {
            let pixel = canvas.pixel(w / 2, y).expect("a pixel");
            assert!(
                pixel.a > 0.70,
                "scrim at y={y} is only {:.2} opaque; the desktop would show through",
                pixel.a
            );
        }
    }

    #[test]
    fn everything_fits_on_the_screens_people_have() {
        for (w, h) in [
            (800, 600),
            (1280, 800),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
        ] {
            let l = layout(Size::from((w, h)));
            assert!(l.clock_baseline > 0, "{w}x{h}: clock above the screen");
            assert!(
                l.caption_baseline < h,
                "{w}x{h}: caption below the screen at {}",
                l.caption_baseline
            );
            assert!(l.avatar.loc.x >= 0, "{w}x{h}: avatar off the left");
            assert!(
                l.field.loc.x >= 0 && l.field.loc.x + l.field.size.w <= w,
                "{w}x{h}: field off the side"
            );
            // The clock must not collide with the avatar.
            assert!(
                l.clock_baseline < l.avatar.loc.y,
                "{w}x{h}: clock overlaps the avatar"
            );
        }
    }

    #[test]
    fn the_group_is_centred_horizontally() {
        for w in [800, 1280, 1921, 3440] {
            let l = layout(Size::from((w, 1080)));
            let avatar_centre = l.avatar.loc.x + l.avatar.size.w / 2;
            let field_centre = l.field.loc.x + l.field.size.w / 2;
            assert!((avatar_centre - w / 2).abs() <= 1, "avatar at {w}");
            assert!((field_centre - w / 2).abs() <= 1, "field at {w}");
        }
    }

    #[test]
    fn the_pieces_are_in_reading_order_down_the_screen() {
        let l = layout(Size::from((1280, 800)));
        assert!(l.clock_baseline < l.avatar.loc.y);
        assert!(l.avatar.loc.y + l.avatar.size.h < l.name_baseline);
        assert!(l.name_baseline < l.field.loc.y);
        assert!(l.field.loc.y + l.field.size.h < l.caption_baseline);
    }
}
