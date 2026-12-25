//! Tabs: where they are drawn, which one a click lands on, and which one
//! is left in front when one goes away.
//!
//! Pure. The tabs themselves — the shells behind them — live in `main`;
//! none of the rules here need one.

use smithay::utils::{Logical, Point, Rectangle, Size};

/// How tall the tab strip is. Nothing is drawn at all with one tab, so a
/// terminal only pays for this once a second one exists.
pub const STRIP_HEIGHT: i32 = 30;

/// The widest a tab gets. Past this they stay put and the text elides,
/// rather than three tabs spreading across a 3440px screen.
pub const MAX_TAB_WIDTH: i32 = 220;
pub const MIN_TAB_WIDTH: i32 = 70;

/// The square at the right-hand end that opens another tab.
pub const NEW_TAB_WIDTH: i32 = 30;

/// How tall the strip is for a window showing this many tabs.
pub fn strip_height(tabs: usize) -> i32 {
    if tabs > 1 {
        STRIP_HEIGHT
    } else {
        0
    }
}

/// Where each tab sits, left to right.
pub fn tab_rects(width: i32, tabs: usize) -> Vec<Rectangle<i32, Logical>> {
    if tabs <= 1 {
        return Vec::new();
    }
    let available = (width - NEW_TAB_WIDTH).max(0);
    // Integer division would leave a sliver of unpainted background at the
    // right-hand end, so the remainder is handed out a pixel at a time.
    let each = (available / tabs as i32).clamp(MIN_TAB_WIDTH.min(available), MAX_TAB_WIDTH);
    let mut rects = Vec::with_capacity(tabs);
    let mut x = 0;
    for index in 0..tabs as i32 {
        let extra = if each == available / tabs.max(1) as i32 && index < available % tabs as i32 {
            1
        } else {
            0
        };
        let w = each + extra;
        rects.push(Rectangle::new(
            Point::from((x, 0)),
            Size::from((w, STRIP_HEIGHT)),
        ));
        x += w;
    }
    rects
}

/// The button that opens another tab.
pub fn new_tab_rect(width: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(
        Point::from(((width - NEW_TAB_WIDTH).max(0), 0)),
        Size::from((NEW_TAB_WIDTH, STRIP_HEIGHT)),
    )
}

/// The little cross inside a tab, which only appears on the active one —
/// a close button on every tab is a close button you hit by accident.
pub fn close_rect(tab: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    let side = 16;
    Rectangle::new(
        Point::from((
            tab.loc.x + tab.size.w - side - 7,
            tab.loc.y + (tab.size.h - side) / 2,
        )),
        Size::from((side, side)),
    )
}

/// What a press on the strip means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Tab(usize),
    Close(usize),
    New,
}

/// Which part of the strip a point is on, if any.
pub fn hit(width: i32, tabs: usize, active: usize, point: Point<i32, Logical>) -> Option<Hit> {
    if tabs <= 1 || point.y >= STRIP_HEIGHT || point.y < 0 {
        return None;
    }
    if new_tab_rect(width).contains(point) {
        return Some(Hit::New);
    }
    for (index, rect) in tab_rects(width, tabs).into_iter().enumerate() {
        if !rect.contains(point) {
            continue;
        }
        // The cross is only on the active tab, so only there can it be hit.
        if index == active && close_rect(rect).contains(point) {
            return Some(Hit::Close(index));
        }
        return Some(Hit::Tab(index));
    }
    None
}

/// Which tab is in front after one is closed.
///
/// Closing the active tab moves to the one on its right, which is what
/// every browser does; closing the last one moves left instead.
pub fn after_close(active: usize, closed: usize, count: usize) -> usize {
    // `count` is how many there were before the close.
    let remaining = count.saturating_sub(1);
    if remaining == 0 {
        return 0;
    }
    if closed < active {
        // Everything after it shifted down by one.
        active - 1
    } else if closed > active {
        active
    } else {
        // The active one went. Stay at the same index, which is now the
        // tab that was to its right, unless it was the last.
        active.min(remaining - 1)
    }
}

/// The next tab along, wrapping. Ctrl-Tab.
pub fn next(active: usize, count: usize, backwards: bool) -> usize {
    if count == 0 {
        return 0;
    }
    if backwards {
        (active + count - 1) % count
    } else {
        (active + 1) % count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One tab gets no strip at all: a terminal nobody has opened a
    /// second tab in should look like a plain terminal.
    #[test]
    fn a_single_tab_shows_no_strip() {
        assert_eq!(strip_height(1), 0);
        assert_eq!(strip_height(0), 0);
        assert!(tab_rects(800, 1).is_empty());
        assert_eq!(hit(800, 1, 0, Point::from((10, 10))), None);
    }

    #[test]
    fn two_tabs_get_a_strip() {
        assert_eq!(strip_height(2), STRIP_HEIGHT);
        assert_eq!(tab_rects(800, 2).len(), 2);
    }

    /// Tabs must not overlap and must not leave gaps: either shows as a
    /// seam in the strip.
    #[test]
    fn tabs_sit_edge_to_edge() {
        for count in 2..9 {
            let rects = tab_rects(900, count);
            for pair in rects.windows(2) {
                assert_eq!(
                    pair[0].loc.x + pair[0].size.w,
                    pair[1].loc.x,
                    "a gap or an overlap with {count} tabs"
                );
            }
        }
    }

    /// Tabs stop growing rather than stretching across a wide screen.
    #[test]
    fn tabs_do_not_stretch_without_limit() {
        let rects = tab_rects(3440, 2);
        for rect in rects {
            assert!(rect.size.w <= MAX_TAB_WIDTH, "a tab grew to {}", rect.size.w);
        }
    }

    #[test]
    fn clicking_a_tab_selects_it() {
        let rects = tab_rects(800, 3);
        let middle = rects[1];
        let point = Point::from((middle.loc.x + 10, 15));
        assert_eq!(hit(800, 3, 0, point), Some(Hit::Tab(1)));
    }

    /// The cross is only on the active tab. Hitting where it would be on
    /// an inactive one selects that tab instead of closing it.
    #[test]
    fn the_cross_belongs_to_the_active_tab_alone() {
        let rects = tab_rects(800, 3);
        let on_second = close_rect(rects[1]);
        let point = Point::from((on_second.loc.x + 8, on_second.loc.y + 8));
        assert_eq!(hit(800, 3, 1, point), Some(Hit::Close(1)));
        assert_eq!(
            hit(800, 3, 0, point),
            Some(Hit::Tab(1)),
            "an inactive tab's cross was clickable"
        );
    }

    #[test]
    fn the_plus_opens_another_tab() {
        let point = Point::from((800 - 15, 15));
        assert_eq!(hit(800, 2, 0, point), Some(Hit::New));
    }

    /// Below the strip is the terminal, and a click there must reach it.
    #[test]
    fn a_click_below_the_strip_is_not_the_strips() {
        assert_eq!(hit(800, 3, 0, Point::from((100, STRIP_HEIGHT))), None);
        assert_eq!(hit(800, 3, 0, Point::from((100, 400))), None);
    }

    /// Closing a tab to the left of the active one must not change which
    /// tab the user is looking at.
    #[test]
    fn closing_a_tab_on_the_left_keeps_you_where_you_are() {
        assert_eq!(after_close(2, 0, 4), 1);
        assert_eq!(after_close(3, 1, 5), 2);
    }

    #[test]
    fn closing_a_tab_on_the_right_changes_nothing() {
        assert_eq!(after_close(1, 3, 5), 1);
    }

    /// Closing the active tab lands on the one to its right.
    #[test]
    fn closing_the_active_tab_moves_right() {
        assert_eq!(after_close(1, 1, 4), 1);
    }

    /// Unless it was the last, in which case there is nothing to the
    /// right and it has to move left.
    #[test]
    fn closing_the_last_tab_moves_left() {
        assert_eq!(after_close(3, 3, 4), 2);
        assert_eq!(after_close(1, 1, 2), 0);
    }

    #[test]
    fn closing_the_only_tab_leaves_nothing_selected() {
        assert_eq!(after_close(0, 0, 1), 0);
    }

    #[test]
    fn ctrl_tab_wraps_around_in_both_directions() {
        assert_eq!(next(0, 3, false), 1);
        assert_eq!(next(2, 3, false), 0);
        assert_eq!(next(0, 3, true), 2);
        assert_eq!(next(1, 3, true), 0);
        assert_eq!(next(0, 0, false), 0);
    }
}
