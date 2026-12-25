//! Where the login screen's pieces go.
//!
//! Pure layout: no drawing and no Wayland, so the arithmetic that decides
//! whether the password field is reachable can be tested.

use smithay::utils::{Logical, Point, Rectangle, Size};

/// The card the login sits on.
pub const CARD_WIDTH: i32 = 360;
pub const FIELD_HEIGHT: i32 = 40;
pub const AVATAR: i32 = 88;

/// Everything on the screen, in screen coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub screen: Size<i32, Logical>,
    pub avatar: Rectangle<i32, Logical>,
    pub name_baseline: i32,
    pub field: Rectangle<i32, Logical>,
    /// The caption under the field: the prompt, or why the last attempt
    /// was refused.
    pub caption_baseline: i32,
    /// The clock, up near the top.
    pub clock_baseline: i32,
    /// Which session will start, bottom left. Clicking it cycles.
    pub session: Rectangle<i32, Logical>,
    /// Who is logging in, bottom right. Clicking it cycles.
    pub user: Rectangle<i32, Logical>,
}

/// What a press landed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Field,
    Session,
    User,
}

pub fn layout(screen: Size<i32, Logical>) -> Layout {
    let middle = screen.w / 2;
    // The card sits a little above centre. Dead centre looks low,
    // because the eye reads the middle of a screen as higher than it is.
    let centre = (screen.h as f32 * 0.42) as i32;

    let avatar = Rectangle::new(
        Point::from((middle - AVATAR / 2, centre - AVATAR - 54)),
        Size::from((AVATAR, AVATAR)),
    );
    let name_baseline = avatar.loc.y + AVATAR + 32;
    let field = Rectangle::new(
        Point::from((middle - CARD_WIDTH / 2, name_baseline + 18)),
        Size::from((CARD_WIDTH, FIELD_HEIGHT)),
    );
    let caption_baseline = field.loc.y + FIELD_HEIGHT + 26;

    let edge = 24;
    let footer_height = 30;
    let footer_y = screen.h - edge - footer_height;
    Layout {
        screen,
        avatar,
        name_baseline,
        field,
        caption_baseline,
        clock_baseline: (screen.h as f32 * 0.14) as i32,
        session: Rectangle::new(
            Point::from((edge, footer_y)),
            Size::from((200, footer_height)),
        ),
        user: Rectangle::new(
            Point::from((screen.w - edge - 200, footer_y)),
            Size::from((200, footer_height)),
        ),
    }
}

impl Layout {
    pub fn hit(&self, point: Point<i32, Logical>) -> Option<Hit> {
        if self.field.contains(point) {
            return Some(Hit::Field);
        }
        if self.session.contains(point) {
            return Some(Hit::Session);
        }
        if self.user.contains(point) {
            return Some(Hit::User);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: i32, h: i32) -> Layout {
        layout(Size::from((w, h)))
    }

    /// Everything must be on the screen. A password field drawn past the
    /// bottom edge is a login screen nobody can use, and there is no
    /// second way in.
    #[test]
    fn everything_fits_on_every_reasonable_screen() {
        for (w, h) in [
            (1024, 768),
            (1280, 720),
            (1920, 1080),
            (3440, 1440),
            (2560, 1600),
            (800, 600),
        ] {
            let l = screen(w, h);
            for (name, rect) in [
                ("avatar", l.avatar),
                ("field", l.field),
                ("session", l.session),
                ("user", l.user),
            ] {
                assert!(
                    rect.loc.x >= 0 && rect.loc.y >= 0,
                    "{name} is off the top or left at {w}x{h}: {rect:?}"
                );
                assert!(
                    rect.loc.x + rect.size.w <= w && rect.loc.y + rect.size.h <= h,
                    "{name} runs off the edge at {w}x{h}: {rect:?}"
                );
            }
            assert!(l.caption_baseline < h, "the caption is off the bottom at {w}x{h}");
            assert!(l.clock_baseline > 0, "the clock is off the top at {w}x{h}");
        }
    }

    /// The footer must not overlap the field, or clicking the field
    /// would change the session instead of typing in it.
    #[test]
    fn nothing_overlaps_the_password_field() {
        for (w, h) in [(1024, 768), (1920, 1080), (800, 600)] {
            let l = screen(w, h);
            let bottom_of_field = l.field.loc.y + l.field.size.h;
            assert!(
                l.session.loc.y > bottom_of_field,
                "the footer overlaps the field at {w}x{h}"
            );
        }
    }

    #[test]
    fn the_card_is_centred_horizontally() {
        let l = screen(1920, 1080);
        let left = l.field.loc.x;
        let right = 1920 - (l.field.loc.x + l.field.size.w);
        assert!((left - right).abs() <= 1, "not centred: {left} against {right}");
    }

    #[test]
    fn the_three_things_that_can_be_clicked_are_found() {
        let l = screen(1920, 1080);
        let in_field = Point::from((l.field.loc.x + 10, l.field.loc.y + 10));
        assert_eq!(l.hit(in_field), Some(Hit::Field));
        assert_eq!(
            l.hit(Point::from((l.session.loc.x + 5, l.session.loc.y + 5))),
            Some(Hit::Session)
        );
        assert_eq!(
            l.hit(Point::from((l.user.loc.x + 5, l.user.loc.y + 5))),
            Some(Hit::User)
        );
        assert_eq!(l.hit(Point::from((1, 1))), None);
    }
}
