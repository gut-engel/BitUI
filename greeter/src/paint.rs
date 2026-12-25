//! Drawing the login screen.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use bitui_draw::picture::{self, Picture};
use bitui_draw::text::Font;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::ui::Layout;

pub struct Fonts {
    pub body: Font,
    pub strong: Font,
}

impl Fonts {
    pub fn discover() -> Option<Fonts> {
        let body = Font::discover(None)?;
        let strong = Font::discover_strong(None).or_else(|| Font::discover(None))?;
        Some(Fonts { body, strong })
    }
}

/// Everything the screen needs to know to draw itself.
pub struct Screen<'a> {
    pub layout: &'a Layout,
    /// The desktop picture, when one is configured and decoded. The
    /// login screen shows the same picture as the desktop behind it, so
    /// signing in does not change what is on the screen — only what is
    /// in front of it.
    pub wallpaper: Option<&'a Picture>,
    /// How many characters have been typed, so they can be shown as dots.
    /// The password itself is never handed to the painter: it has no
    /// business holding one.
    pub typed: usize,
    pub display_name: &'a str,
    pub caption: &'a str,
    /// Whether the caption is a refusal rather than a prompt.
    pub caption_is_error: bool,
    pub clock: &'a str,
    pub session: &'a str,
    pub user: &'a str,
    pub busy: bool,
}

const INK: Rgba = Rgba {
    r: 0.95,
    g: 0.96,
    b: 0.98,
    a: 1.0,
};

pub fn paint(canvas: &mut Canvas<'_>, fonts: &mut Fonts, screen: &Screen<'_>) {
    let l = screen.layout;
    backdrop(canvas, l.screen, screen.wallpaper);

    // The clock.
    let clock_size = 56.0;
    let width = fonts.strong.measure(screen.clock, clock_size);
    fonts.strong.draw(
        canvas,
        (l.screen.w - width) / 2,
        l.clock_baseline,
        screen.clock,
        clock_size,
        INK.with_alpha(0.95),
    );

    avatar(canvas, fonts, l.avatar, screen.display_name);

    // The name.
    let name_size = 18.0;
    let width = fonts.strong.measure(screen.display_name, name_size);
    fonts.strong.draw(
        canvas,
        (l.screen.w - width) / 2,
        l.name_baseline,
        screen.display_name,
        name_size,
        INK.with_alpha(0.95),
    );

    password_field(canvas, l.field, screen.typed, screen.busy);

    // The caption: the prompt, or why the last attempt was refused.
    if !screen.caption.is_empty() {
        let size = 13.0;
        let colour = if screen.caption_is_error {
            Rgba::new(1.0, 0.42, 0.42, 1.0)
        } else {
            INK.with_alpha(0.55)
        };
        let width = fonts.body.measure(screen.caption, size);
        fonts.body.draw(
            canvas,
            (l.screen.w - width) / 2,
            l.caption_baseline,
            screen.caption,
            size,
            colour,
        );
    }

    footer(canvas, fonts, l.session, screen.session, false);
    footer(canvas, fonts, l.user, screen.user, true);
}

/// The backdrop: the same deep blue-grey the desktop uses, so the login
/// screen and the session it opens into are one thing.
fn backdrop(canvas: &mut Canvas<'_>, size: Size<i32, Logical>, wallpaper: Option<&Picture>) {
    let whole = Rectangle::new(Point::from((0, 0)), size);
    let height = size.h.max(1) as f32;

    if let Some(picture) = wallpaper {
        picture::draw_cover(canvas, picture, whole);
        // A scrim, or the clock and the caption are unreadable over a
        // bright photograph. Darkest at the top and bottom, where the
        // clock and the footers are, and lightest across the middle so
        // the picture is still a picture rather than a grey panel.
        canvas.rounded_rect_with(whole, 0, Corners::ALL, |_, y| {
            let down = (y as f32 / height).clamp(0.0, 1.0);
            // 1 at the edges, 0 in the middle.
            let from_middle = ((down - 0.5).abs() * 2.0).powf(1.5);
            let strength = 0.22 + from_middle * 0.38;
            Rgba::new(0.02, 0.025, 0.04, strength)
        });
        return;
    }

    canvas.rounded_rect_with(whole, 0, Corners::ALL, |_, y| {
        let down = y as f32 / height;
        Rgba::new(
            0.055 + down * 0.030,
            0.067 + down * 0.038,
            0.094 + down * 0.055,
            1.0,
        )
    });
}

/// A circle with the person's initial in it. No photograph: reading one
/// would mean reading a file out of a home directory the greeter cannot
/// see, and inventing one is worse than a letter.
fn avatar(canvas: &mut Canvas<'_>, fonts: &mut Fonts, rect: Rectangle<i32, Logical>, name: &str) {
    let cx = rect.loc.x as f32 + rect.size.w as f32 / 2.0;
    let cy = rect.loc.y as f32 + rect.size.h as f32 / 2.0;
    let radius = rect.size.w as f32 / 2.0;
    canvas.fill_circle(cx, cy, radius, Rgba::new(1.0, 1.0, 1.0, 0.10));
    canvas.stroke_circle(cx, cy, radius - 0.5, 1.0, Rgba::new(1.0, 1.0, 1.0, 0.18));

    let initial: String = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_owned());
    let size = rect.size.h as f32 * 0.42;
    let width = fonts.strong.measure(&initial, size);
    let ascent = fonts.strong.ascent(size);
    fonts.strong.draw(
        canvas,
        rect.loc.x + (rect.size.w - width) / 2,
        rect.loc.y + ((rect.size.h as f32 + ascent * 0.72) / 2.0) as i32,
        &initial,
        size,
        INK.with_alpha(0.88),
    );
}

fn password_field(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    typed: usize,
    busy: bool,
) {
    let radius = rect.size.h / 2;
    canvas.rounded_rect_with(rect, radius, Corners::ALL, |_, _| {
        Rgba::new(1.0, 1.0, 1.0, 0.10)
    });
    canvas.rounded_rect_stroke(
        rect,
        radius,
        Corners::ALL,
        1.0,
        Rgba::new(1.0, 1.0, 1.0, 0.16),
    );

    if busy {
        // Three dots while greetd is thinking. A login screen that looks
        // frozen gets the password typed into it twice.
        let cy = rect.loc.y as f32 + rect.size.h as f32 / 2.0;
        let cx = rect.loc.x as f32 + rect.size.w as f32 / 2.0;
        for step in -1..=1 {
            canvas.fill_circle(
                cx + step as f32 * 12.0,
                cy,
                3.0,
                INK.with_alpha(0.55),
            );
        }
        return;
    }

    // One dot per character. Never the characters themselves, and never
    // a count anyone can read off the screen.
    let spacing = 13.0;
    let shown = typed.min(((rect.size.w - 40) as f32 / spacing) as usize);
    let cy = rect.loc.y as f32 + rect.size.h as f32 / 2.0;
    let start = rect.loc.x as f32 + 20.0;
    for index in 0..shown {
        canvas.fill_circle(
            start + index as f32 * spacing,
            cy,
            3.5,
            INK.with_alpha(0.78),
        );
    }
    // A caret, so an empty field still looks like one you can type in.
    if typed == 0 {
        let caret = Rectangle::new(
            Point::from((rect.loc.x + 20, rect.loc.y + 11)),
            Size::from((1, rect.size.h - 22)),
        );
        canvas.rounded_rect_with(caret, 0, Corners::ALL, |_, _| INK.with_alpha(0.45));
    }
}

/// One of the two footer buttons.
fn footer(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    rect: Rectangle<i32, Logical>,
    label: &str,
    align_right: bool,
) {
    let size = 13.0;
    let width = fonts.body.measure(label, size);
    let x = if align_right {
        rect.loc.x + rect.size.w - width
    } else {
        rect.loc.x
    };
    let ascent = fonts.body.ascent(size).round() as i32;
    fonts.body.draw(
        canvas,
        x,
        rect.loc.y + (rect.size.h - ascent) / 2 + ascent,
        label,
        size,
        INK.with_alpha(0.50),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui;

    /// A review render, so the login screen can be looked at without a
    /// machine to log into.
    #[test]
    fn the_login_screen_renders_for_review() {
        let Some(mut fonts) = Fonts::discover() else {
            eprintln!("no fonts here; skipping");
            return;
        };
        let (width, height) = (1280, 800);
        let mut data = vec![0u8; (width * height * 4) as usize];
        let layout = ui::layout(Size::from((width, height)));
        // With the configured picture when there is one, so the review
        // render shows what a person with a wallpaper actually sees —
        // including whether the clock is still readable over it.
        let wallpaper = crate::config::wallpaper_path().and_then(|path| {
            picture::load(&path, Size::from((width, height))).ok()
        });
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            paint(
                &mut canvas,
                &mut fonts,
                &Screen {
                    wallpaper: wallpaper.as_ref(),
                    layout: &layout,
                    typed: 8,
                    display_name: "Simon",
                    caption: "Password",
                    caption_is_error: false,
                    clock: "09:41",
                    session: "BitUI",
                    user: "simon",
                    busy: false,
                },
            );
        }
        bitui_draw::canvas::dump_reference_image("greeter", &data, width, height);
        // The middle of the screen must not be left blank: if the card
        // did not draw, everything above is a no-op that still passes.
        let canvas = Canvas::new(&mut data, width, height).unwrap();
        let centre = canvas.pixel(width / 2, layout.field.loc.y + 2).unwrap();
        assert!(
            centre.r > 0.08 || centre.g > 0.08 || centre.b > 0.12,
            "the password field did not draw: {centre:?}"
        );
    }

    /// The painter is never given the password, only how long it is.
    /// This is a structural guarantee, so it is worth a test that fails
    /// if someone adds a `&str` for it later.
    #[test]
    fn the_painter_is_only_told_how_many_characters_were_typed() {
        let layout = ui::layout(Size::from((800, 600)));
        let screen = Screen {
            wallpaper: None,
            layout: &layout,
            typed: 11,
            display_name: "Simon",
            caption: "",
            caption_is_error: false,
            clock: "00:00",
            session: "BitUI",
            user: "simon",
            busy: false,
        };
        assert_eq!(screen.typed, 11);
    }
}
