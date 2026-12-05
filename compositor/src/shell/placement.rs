//! Window placement policy.
//!
//! Pure geometry: no Wayland, no GPU, so it is unit-tested directly. The
//! compositor's handlers call into this rather than computing positions
//! inline, which is what makes the policy reviewable and testable.

use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::config::Layout;

/// Cascade a new window inside `zone`.
///
/// `zone` is the area actually available to windows — the output minus any
/// exclusive layer-shell surfaces, so a window is never placed under the
/// global menu bar or behind the Dock.
///
/// Windows step down-right by `cascade_offset` as `index` grows, and the
/// cascade restarts once the next step would push the window's bottom-right
/// outside the zone. A window larger than the zone is pinned to the zone
/// origin rather than placed off-screen.
pub fn cascade(
    zone: Rectangle<i32, Logical>,
    window_size: Size<i32, Logical>,
    index: usize,
    layout: &Layout,
) -> Point<i32, Logical> {
    let margin = layout.placement_margin.max(0);
    let offset = layout.cascade_offset.max(1);

    let origin = Point::from((zone.loc.x + margin, zone.loc.y + margin));

    // Space available for the top-left corner before the window would stick
    // out of the far edge of the zone.
    let slack_x = zone.size.w - window_size.w - 2 * margin;
    let slack_y = zone.size.h - window_size.h - 2 * margin;

    if slack_x <= 0 || slack_y <= 0 {
        // Does not fit with margins: pin it to the origin and let the user
        // move or zoom it. Better than hiding part of it off-screen.
        return origin;
    }

    let steps_x = (slack_x / offset) + 1;
    let steps_y = (slack_y / offset) + 1;
    let steps = steps_x.min(steps_y).max(1) as usize;
    let step = (index % steps) as i32;

    Point::from((origin.x + step * offset, origin.y + step * offset))
}

/// Centre a window in `zone`, clamped so its top-left never leaves the zone.
/// Used for dialogs and for zoom-restore of a window with no saved geometry.
pub fn centre(
    zone: Rectangle<i32, Logical>,
    window_size: Size<i32, Logical>,
) -> Point<i32, Logical> {
    Point::from((
        zone.loc.x + ((zone.size.w - window_size.w) / 2).max(0),
        zone.loc.y + ((zone.size.h - window_size.h) / 2).max(0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> Rectangle<i32, Logical> {
        // A 1920x1080 output with a 28px menu bar claimed at the top.
        Rectangle::new(Point::from((0, 28)), Size::from((1920, 1052)))
    }

    fn layout() -> Layout {
        Layout {
            placement_margin: 24,
            cascade_offset: 32,
        }
    }

    #[test]
    fn first_window_respects_the_margin_and_the_menu_bar() {
        let p = cascade(zone(), Size::from((800, 600)), 0, &layout());
        assert_eq!(p, Point::from((24, 52)));
        assert!(p.y >= 28, "must not be placed under the menu bar");
    }

    #[test]
    fn windows_cascade() {
        let l = layout();
        let a = cascade(zone(), Size::from((800, 600)), 0, &l);
        let b = cascade(zone(), Size::from((800, 600)), 1, &l);
        assert_eq!(b.x - a.x, 32);
        assert_eq!(b.y - a.y, 32);
    }

    #[test]
    fn cascade_stays_inside_the_zone_and_wraps() {
        let z = zone();
        let size = Size::from((800, 600));
        let l = layout();
        for index in 0..200 {
            let p = cascade(z, size, index, &l);
            assert!(p.x >= z.loc.x, "index {index} left the zone");
            assert!(p.y >= z.loc.y, "index {index} went above the zone");
            assert!(
                p.x + size.w <= z.loc.x + z.size.w,
                "index {index} overflows the right edge"
            );
            assert!(
                p.y + size.h <= z.loc.y + z.size.h,
                "index {index} overflows the bottom edge"
            );
        }
    }

    #[test]
    fn cascade_actually_wraps_rather_than_growing_forever() {
        let l = layout();
        let z = zone();
        let size = Size::from((800, 600));
        let first = cascade(z, size, 0, &l);
        let wrapped = (1..200).map(|i| cascade(z, size, i, &l)).any(|p| p == first);
        assert!(wrapped, "the cascade must return to its origin");
    }

    #[test]
    fn window_larger_than_the_zone_is_pinned_not_hidden() {
        let z = zone();
        let p = cascade(z, Size::from((4000, 4000)), 7, &layout());
        assert_eq!(p, Point::from((24, 52)));
    }

    #[test]
    fn centres_within_the_zone() {
        let p = centre(zone(), Size::from((800, 600)));
        assert_eq!(p, Point::from((560, 254)));
        assert!(p.y >= 28);
    }

    #[test]
    fn centre_clamps_an_oversized_window_to_the_zone_origin() {
        let z = zone();
        let p = centre(z, Size::from((4000, 4000)));
        assert_eq!(p, z.loc);
    }

    #[test]
    fn zero_offset_config_does_not_divide_by_zero() {
        let l = Layout {
            placement_margin: 0,
            cascade_offset: 0,
        };
        let p = cascade(zone(), Size::from((800, 600)), 3, &l);
        assert!(p.x >= 0 && p.y >= 28);
    }
}
