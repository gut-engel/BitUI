//! Multi-output policy: where screens sit, and what that means for anything
//! that has to stay on one.
//!
//! Pure geometry, like [`super::placement`]: no Wayland, no GPU, no live
//! display, so all of it is unit-tested directly. The backends and the input
//! path call in here rather than working positions out inline, which is what
//! makes a two-screen desktop reviewable without two screens.
//!
//! # The one thing a multi-output desktop has to get right
//!
//! The desktop is not a rectangle. Two screens of different heights side by
//! side make an L, and two screens of different widths stacked make a T:
//! there are points inside the *bounding box* of the desktop that are not on
//! any screen at all. Anything that clamps to that bounding box — a pointer,
//! a window, a menu — can be put somewhere the user cannot see it. Every
//! function here works against the set of screen rectangles, never against
//! their union's bounds.

use std::cmp::Ordering;

use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

use crate::config::{OutputConfig, Placement};

/// One screen, as a backend found it, before it has been placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    /// The connector name (`eDP-1`, `DP-2`), which is what the user names in
    /// the config and what survives a reboot. Hotplug order does not.
    pub name: String,
    /// The mode's size, in the physical pixels the hardware scans out.
    pub pixels: Size<i32, Physical>,
    /// The scale factor applied to it.
    pub scale: f64,
}

impl Head {
    /// The size this screen takes up in the global logical space windows are
    /// placed in — the mode divided by the scale, rounded down so a window
    /// sized to the zone can never be a fraction of a pixel too wide.
    pub fn logical_size(&self) -> Size<i32, Logical> {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        Size::from((
            ((self.pixels.w as f64) / scale).floor() as i32,
            ((self.pixels.h as f64) / scale).floor() as i32,
        ))
    }
}

/// A screen that has been given a place in the global space.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub name: String,
    pub rect: Rectangle<i32, Logical>,
    pub scale: f64,
}

/// Lay screens out in one global logical space.
///
/// The default arrangement is left to right in connector-name order, aligned
/// along their top edges. Name order rather than the order the kernel handed
/// them over, because that order changes between boots and with every
/// hotplug: a desktop whose screens swap sides when a cable is re-seated is
/// one the user has to re-learn every time.
///
/// A screen the config gives an explicit `position` is put exactly there and
/// takes no part in the flow, so the user's own arrangement is reproduced
/// rather than approximated. Overlap is not prevented: two screens at the
/// same position is how mirroring is asked for.
pub fn arrange(heads: &[Head], config: &[OutputConfig]) -> Vec<Placed> {
    let mut ordered: Vec<&Head> = heads.iter().collect();
    ordered.sort_by(|a, b| a.name.cmp(&b.name));

    let mut placed = Vec::with_capacity(ordered.len());
    let mut next_x = 0;

    for head in ordered {
        let size = head.logical_size();
        let settings = config.iter().find(|entry| entry.name == head.name);

        let loc = match settings.and_then(|entry| entry.position) {
            Some((x, y)) => Point::from((x, y)),
            None => {
                let loc = Point::from((next_x, 0));
                next_x += size.w;
                loc
            }
        };

        placed.push(Placed {
            name: head.name.clone(),
            rect: Rectangle::new(loc, size),
            scale: head.scale,
        });
    }

    placed
}

/// The scale the config asks for on this connector, or 1.0.
///
/// Separate from [`arrange`] because the backend needs it *before* it knows
/// the logical size — the scale is what turns a mode into a logical size.
pub fn scale_for(name: &str, config: &[OutputConfig]) -> f64 {
    config
        .iter()
        .find(|entry| entry.name == name)
        .and_then(|entry| entry.scale)
        .filter(|scale| *scale > 0.0)
        .unwrap_or(1.0)
}

/// Which screen is the primary one.
///
/// The one marked `primary = true` in the config if it is actually present,
/// and otherwise the first in name order — the same order [`arrange`] places
/// them in, so "primary" means the leftmost screen by default rather than
/// whichever one the kernel happened to report first.
pub fn primary(names: &[String], config: &[OutputConfig]) -> Option<String> {
    config
        .iter()
        .find(|entry| entry.primary && names.contains(&entry.name))
        .map(|entry| entry.name.clone())
        .or_else(|| names.iter().min().cloned())
}

/// Does a panel with this placement appear on this screen?
///
/// The one rule, in one place, because two of them are asked the question:
/// the code that *draws* a panel on a screen and the code that *reserves* its
/// strip out of that screen's window zone. If those two ever disagreed, a
/// screen would get a dead band along its edge with no panel in it, or a
/// panel overlapping the windows underneath.
pub fn shows_on(
    placement: Placement,
    name: &str,
    primary: Option<&str>,
    active: Option<&str>,
) -> bool {
    match placement {
        Placement::Every => true,
        Placement::Primary => primary == Some(name),
        // With no screen yet claimed by the pointer, the primary one stands
        // in: a Dock that is nowhere is worse than a Dock in the usual place.
        Placement::Active => match active {
            Some(active) => active == name,
            None => primary == Some(name),
        },
    }
}

/// Is this connector switched off in the config?
pub fn is_disabled(name: &str, config: &[OutputConfig]) -> bool {
    config
        .iter()
        .find(|entry| entry.name == name)
        .is_some_and(|entry| entry.disabled)
}

/// The refresh rate this screen is pinned to, if the config pins one.
///
/// A rate that is zero or negative is treated as not set: it can only
/// be a mistake, and refusing to drive the screen over it would turn a
/// typo into a dark monitor.
pub fn refresh_for(name: &str, config: &[OutputConfig]) -> Option<f64> {
    config
        .iter()
        .find(|entry| entry.name == name)
        .and_then(|entry| entry.refresh)
        .filter(|rate| *rate > 0.0 && rate.is_finite())
}

/// The far edge of a rectangle, as the furthest point still *on* it.
///
/// A pixel short of the boundary, so the pointer can still reach the last
/// column — which is where a window's resize halo is.
fn far(origin: i32, extent: i32) -> f64 {
    ((origin + extent) as f64 - 1.0).max(origin as f64)
}

/// Is this point on this screen?
fn holds(rect: &Rectangle<i32, Logical>, point: Point<f64, Logical>) -> bool {
    point.x >= rect.loc.x as f64
        && point.y >= rect.loc.y as f64
        && point.x <= far(rect.loc.x, rect.size.w)
        && point.y <= far(rect.loc.y, rect.size.h)
}

/// The closest point to `point` that is on this screen.
fn onto(rect: &Rectangle<i32, Logical>, point: Point<f64, Logical>) -> Point<f64, Logical> {
    Point::from((
        point
            .x
            .clamp(rect.loc.x as f64, far(rect.loc.x, rect.size.w)),
        point
            .y
            .clamp(rect.loc.y as f64, far(rect.loc.y, rect.size.h)),
    ))
}

fn distance_squared(a: Point<f64, Logical>, b: Point<f64, Logical>) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

/// Keep a point on a screen.
///
/// Returns `target` untouched when it is already on one. Otherwise it is
/// pulled onto whichever screen is nearest — not into the bounding box of
/// all of them, which on any arrangement but a single screen or two
/// identical ones contains places there is no screen to show.
///
/// This is what stops a relative pointing device walking the pointer into the
/// dead corner of an L-shaped desktop, where it is invisible and every click
/// lands on nothing.
pub fn confine(
    screens: &[Rectangle<i32, Logical>],
    target: Point<f64, Logical>,
) -> Point<f64, Logical> {
    if screens.is_empty() || screens.iter().any(|rect| holds(rect, target)) {
        return target;
    }

    screens
        .iter()
        .map(|rect| onto(rect, target))
        .min_by(|a, b| {
            distance_squared(*a, target)
                .partial_cmp(&distance_squared(*b, target))
                .unwrap_or(Ordering::Equal)
        })
        .unwrap_or(target)
}

/// Which screen a point is on, as an index into `screens`.
///
/// `None` when it is on none of them. The first match wins, so for mirrored
/// screens that is the earlier one in the list.
pub fn screen_at(
    screens: &[Rectangle<i32, Logical>],
    point: Point<f64, Logical>,
) -> Option<usize> {
    screens.iter().position(|rect| holds(rect, point))
}

/// Which screen a point is on, or the nearest one if it is on none.
///
/// For the things that must always name a screen — where a new window goes,
/// which screen the Dock is on — because "nowhere" is not an answer the user
/// can be shown.
pub fn screen_at_or_nearest(
    screens: &[Rectangle<i32, Logical>],
    point: Point<f64, Logical>,
) -> Option<usize> {
    if screens.is_empty() {
        return None;
    }
    screen_at(screens, point).or_else(|| {
        screens
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                distance_squared(onto(a, point), point)
                    .partial_cmp(&distance_squared(onto(b, point), point))
                    .unwrap_or(Ordering::Equal)
            })
            .map(|(index, _)| index)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(name: &str, w: i32, h: i32) -> Head {
        Head {
            name: name.to_owned(),
            pixels: Size::from((w, h)),
            scale: 1.0,
        }
    }

    fn scaled(name: &str, w: i32, h: i32, scale: f64) -> Head {
        Head {
            name: name.to_owned(),
            pixels: Size::from((w, h)),
            scale,
        }
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((x, y)), Size::from((w, h)))
    }

    fn at(x: f64, y: f64) -> Point<f64, Logical> {
        Point::from((x, y))
    }

    #[test]
    fn one_screen_sits_at_the_origin() {
        let placed = arrange(&[head("eDP-1", 1920, 1080)], &[]);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].rect, rect(0, 0, 1920, 1080));
    }

    #[test]
    fn screens_are_laid_out_left_to_right_in_name_order() {
        let placed = arrange(
            &[head("HDMI-A-1", 1280, 1024), head("eDP-1", 1920, 1080)],
            &[],
        );
        // Name order, not the order they arrived in: HDMI-A-1 sorts first.
        assert_eq!(placed[0].name, "HDMI-A-1");
        assert_eq!(placed[0].rect, rect(0, 0, 1280, 1024));
        assert_eq!(placed[1].name, "eDP-1");
        assert_eq!(placed[1].rect, rect(1280, 0, 1920, 1080));
    }

    #[test]
    fn hotplug_order_does_not_move_a_screen() {
        let a = arrange(&[head("DP-1", 1920, 1080), head("DP-2", 1920, 1080)], &[]);
        let b = arrange(&[head("DP-2", 1920, 1080), head("DP-1", 1920, 1080)], &[]);
        assert_eq!(a, b, "the same screens must land in the same places");
    }

    #[test]
    fn a_scaled_screen_takes_its_logical_size_in_the_layout() {
        let heads = [scaled("eDP-1", 3840, 2160, 2.0), head("HDMI-A-1", 1920, 1080)];
        let placed = arrange(&heads, &[]);
        // HDMI-A-1 sorts first and is unscaled.
        assert_eq!(placed[0].rect, rect(0, 0, 1920, 1080));
        // The 4K panel at 2x is 1920x1080 of logical space, not 3840x2160.
        assert_eq!(placed[1].rect, rect(1920, 0, 1920, 1080));
    }

    #[test]
    fn an_explicit_position_is_honoured_exactly() {
        let config = vec![OutputConfig {
            name: "DP-2".into(),
            position: Some((0, -1080)),
            scale: None,
            disabled: false,
            primary: false,
                    refresh: None,
        }];
        let placed = arrange(&[head("DP-1", 1920, 1080), head("DP-2", 1920, 1080)], &config);
        assert_eq!(placed[0].rect, rect(0, 0, 1920, 1080), "DP-1 still flows");
        assert_eq!(
            placed[1].rect,
            rect(0, -1080, 1920, 1080),
            "DP-2 is where the user put it: above, in negative space"
        );
    }

    #[test]
    fn a_positioned_screen_leaves_no_hole_in_the_flow() {
        // DP-1 is placed by hand, so it must not also reserve a column that
        // the flowed screens then skip over.
        let config = vec![OutputConfig {
            name: "DP-1".into(),
            position: Some((5000, 0)),
            scale: None,
            disabled: false,
            primary: false,
                    refresh: None,
        }];
        let placed = arrange(&[head("DP-1", 1920, 1080), head("DP-2", 1280, 1024)], &config);
        assert_eq!(placed[1].rect, rect(0, 0, 1280, 1024));
    }

    #[test]
    fn scale_and_disabled_are_read_from_the_config() {
        let config = vec![OutputConfig {
            name: "eDP-1".into(),
            position: None,
            scale: Some(1.5),
            disabled: true,
            primary: false,
                    refresh: None,
        }];
        assert_eq!(scale_for("eDP-1", &config), 1.5);
        assert_eq!(scale_for("DP-9", &config), 1.0, "unnamed screens are 1x");
        assert!(is_disabled("eDP-1", &config));
        assert!(!is_disabled("DP-9", &config));
    }

    #[test]
    fn a_nonsense_scale_is_ignored_rather_than_dividing_by_zero() {
        let config = vec![OutputConfig {
            name: "eDP-1".into(),
            position: None,
            scale: Some(0.0),
            disabled: false,
            primary: false,
                    refresh: None,
        }];
        assert_eq!(scale_for("eDP-1", &config), 1.0);

        let zero = scaled("eDP-1", 1920, 1080, 0.0);
        assert_eq!(zero.logical_size(), Size::from((1920, 1080)));
    }

    #[test]
    fn the_primary_screen_is_the_configured_one_or_the_first_by_name() {
        let names = vec!["HDMI-A-1".to_owned(), "eDP-1".to_owned()];
        assert_eq!(primary(&names, &[]).as_deref(), Some("HDMI-A-1"), "first by name");

        let config = vec![OutputConfig {
            name: "eDP-1".into(),
            position: None,
            scale: None,
            disabled: false,
            primary: true,
                    refresh: None,
        }];
        assert_eq!(primary(&names, &config).as_deref(), Some("eDP-1"));

        // A primary screen that is not plugged in cannot be the primary one.
        let absent = vec!["HDMI-A-1".to_owned()];
        assert_eq!(primary(&absent, &config).as_deref(), Some("HDMI-A-1"));
        assert_eq!(primary(&[], &config), None);
    }

    #[test]
    fn a_panel_set_to_every_screen_is_on_every_screen() {
        for name in ["eDP-1", "DP-2"] {
            assert!(shows_on(Placement::Every, name, Some("eDP-1"), Some("DP-2")));
        }
    }

    #[test]
    fn a_panel_set_to_primary_stays_put_as_the_pointer_moves() {
        let on = |active| shows_on(Placement::Primary, "eDP-1", Some("eDP-1"), active);
        assert!(on(Some("eDP-1")));
        assert!(on(Some("DP-2")), "the bar does not follow the pointer away");
        assert!(on(None));
        assert!(!shows_on(Placement::Primary, "DP-2", Some("eDP-1"), Some("DP-2")));
    }

    #[test]
    fn a_panel_set_to_active_follows_the_pointer() {
        assert!(shows_on(Placement::Active, "DP-2", Some("eDP-1"), Some("DP-2")));
        assert!(!shows_on(Placement::Active, "eDP-1", Some("eDP-1"), Some("DP-2")));
    }

    #[test]
    fn an_active_panel_falls_back_to_the_primary_screen() {
        // Before the pointer has been anywhere there is no active screen.
        // The Dock still has to be somewhere findable.
        assert!(shows_on(Placement::Active, "eDP-1", Some("eDP-1"), None));
        assert!(!shows_on(Placement::Active, "DP-2", Some("eDP-1"), None));
    }

    #[test]
    fn with_no_primary_screen_a_primary_panel_is_nowhere_rather_than_everywhere() {
        // Defensive: `primary` only returns `None` when there are no screens
        // at all, and a panel on no screen is better than one on all of them.
        assert!(!shows_on(Placement::Primary, "eDP-1", None, Some("eDP-1")));
    }

    #[test]
    fn a_point_on_a_screen_is_left_alone() {
        let screens = [rect(0, 0, 1920, 1080), rect(1920, 0, 1280, 1024)];
        assert_eq!(confine(&screens, at(100.5, 200.5)), at(100.5, 200.5));
        assert_eq!(confine(&screens, at(2000.0, 500.0)), at(2000.0, 500.0));
    }

    #[test]
    fn the_pointer_can_still_reach_the_last_column() {
        // The resize halo lives there, so the far edge has to be reachable.
        let screens = [rect(0, 0, 1920, 1080)];
        assert_eq!(confine(&screens, at(5000.0, 5000.0)), at(1919.0, 1079.0));
    }

    #[test]
    fn the_pointer_cannot_be_lost_in_the_notch_of_an_l_shaped_desktop() {
        // A tall screen beside a short one. The bounding box is 3200x1080,
        // but the region below the short screen is not on any screen at all:
        // clamping to the bounding box would leave the pointer there.
        let screens = [rect(0, 0, 1920, 1080), rect(1920, 0, 1280, 768)];
        let lost = at(2500.0, 1000.0);
        assert!(
            screen_at(&screens, lost).is_none(),
            "this test is only meaningful if the point really is off-screen"
        );
        let confined = confine(&screens, lost);
        assert!(
            screen_at(&screens, confined).is_some(),
            "the pointer was left at {confined:?}, which is on no screen"
        );
        // Nearest is straight up onto the short screen's bottom edge.
        assert_eq!(confined, at(2500.0, 767.0));
    }

    #[test]
    fn the_pointer_cannot_be_lost_in_a_gap_between_screens() {
        // Two screens with a hole between them, as an explicit position can
        // make. The midpoint belongs to neither.
        let screens = [rect(0, 0, 1000, 1000), rect(2000, 0, 1000, 1000)];
        let confined = confine(&screens, at(1500.0, 500.0));
        assert!(screen_at(&screens, confined).is_some());
        // Equidistant; whichever is chosen must be a real place.
        assert!(confined.x == 999.0 || confined.x == 2000.0, "{confined:?}");
    }

    #[test]
    fn a_point_diagonally_off_a_corner_comes_back_to_that_corner() {
        let screens = [rect(0, 0, 800, 600)];
        assert_eq!(confine(&screens, at(-50.0, -70.0)), at(0.0, 0.0));
        assert_eq!(confine(&screens, at(900.0, -70.0)), at(799.0, 0.0));
    }

    #[test]
    fn screens_in_negative_space_work_like_any_other() {
        // A screen placed above the origin has negative coordinates, which
        // is ordinary once positions are configurable.
        let screens = [rect(0, 0, 1920, 1080), rect(0, -1080, 1920, 1080)];
        assert_eq!(screen_at(&screens, at(10.0, -500.0)), Some(1));
        assert_eq!(confine(&screens, at(10.0, -2000.0)), at(10.0, -1080.0));
    }

    #[test]
    fn with_no_screens_at_all_a_point_is_returned_unchanged() {
        // Every screen unplugged. Nothing to clamp to, and refusing to
        // answer would mean the pointer stops working when one comes back.
        assert_eq!(confine(&[], at(10.0, 10.0)), at(10.0, 10.0));
        assert_eq!(screen_at(&[], at(10.0, 10.0)), None);
        assert_eq!(screen_at_or_nearest(&[], at(10.0, 10.0)), None);
    }

    #[test]
    fn the_nearest_screen_is_named_even_for_a_point_on_none() {
        let screens = [rect(0, 0, 1920, 1080), rect(1920, 0, 1280, 768)];
        assert_eq!(screen_at_or_nearest(&screens, at(500.0, 500.0)), Some(0));
        assert_eq!(screen_at_or_nearest(&screens, at(2500.0, 100.0)), Some(1));
        // In the dead notch: the short screen is directly above it.
        assert_eq!(screen_at_or_nearest(&screens, at(2500.0, 1000.0)), Some(1));
        // Far off to the left of everything.
        assert_eq!(screen_at_or_nearest(&screens, at(-9000.0, 10.0)), Some(0));
    }

    #[test]
    fn a_zero_sized_screen_does_not_panic_or_swallow_the_pointer() {
        // A connector that reported a 0x0 mode. It should never win, but it
        // must not crash the arithmetic either.
        let screens = [rect(0, 0, 0, 0), rect(100, 100, 800, 600)];
        let confined = confine(&screens, at(500.0, 500.0));
        assert_eq!(confined, at(500.0, 500.0), "the real screen holds it");
        assert!(screen_at(&screens, at(5000.0, 5000.0)).is_none());
        let pulled = confine(&screens, at(5000.0, 5000.0));
        assert_eq!(pulled, at(899.0, 699.0));
    }
}
