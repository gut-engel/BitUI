//! Where everything is on screen, and what a click there means.
//!
//! Pure geometry over plain numbers: no canvas, no Wayland, no
//! disk. Laying out and hit testing are the same arithmetic read
//! two ways, so they live together — a toolbar button that is drawn
//! somewhere its click is not would be a bug nothing else could
//! catch.

use crate::entry::{Entry, SortBy};
use crate::places::Place;

/// A rectangle, in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// The same rectangle, pulled in on every side.
    pub fn inset(&self, by: i32) -> Rect {
        Rect::new(
            self.x + by,
            self.y + by,
            (self.w - by * 2).max(0),
            (self.h - by * 2).max(0),
        )
    }
}

/// The smallest the window is allowed to be.
///
/// Below this the sidebar and the toolbar cannot both fit, and
/// rather than let them overlap the window simply does not go
/// smaller.
pub const MIN_WIDTH: i32 = 640;
pub const MIN_HEIGHT: i32 = 420;

/// The strip of buttons and the path, down the top.
pub const TOOLBAR: i32 = 46;
/// The column headings in list view.
pub const HEADER: i32 = 26;
/// The status line along the bottom.
pub const STATUS: i32 = 24;
pub const SIDEBAR: i32 = 180;
/// How tall one row of the list is.
pub const ROW: i32 = 26;
/// One cell in icon view.
pub const TILE_W: i32 = 104;
pub const TILE_H: i32 = 96;
pub const PAD: i32 = 10;

/// How the files are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    List,
    Icons,
}

/// Something that can be clicked in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Back,
    Forward,
    Up,
    NewFolder,
    View,
    Hidden,
    Search,
}

impl Button {
    /// In the order they are drawn, left to right.
    pub const LEFT: [Button; 3] = [Button::Back, Button::Forward, Button::Up];
    pub const RIGHT: [Button; 4] = [
        Button::Search,
        Button::Hidden,
        Button::View,
        Button::NewFolder,
    ];
}

/// What was clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    Button(Button),
    /// A sidebar row, by its index.
    Place(usize),
    /// A path crumb, by its index.
    Crumb(usize),
    /// A column heading, which sorts by it.
    Column(SortBy),
    /// A file, by its index in the arranged list.
    Item(usize),
    /// The empty area below the files: clears the selection, and is
    /// where a drag of the window itself begins.
    Background,
    /// The search box.
    Search,
}

/// Everything's position, worked out once a frame.
#[derive(Debug, Clone)]
pub struct Layout {
    pub window: Rect,
    pub toolbar: Rect,
    pub sidebar: Rect,
    /// Where the files are, not counting the header.
    pub content: Rect,
    pub header: Rect,
    pub status: Rect,
    pub buttons: Vec<(Button, Rect)>,
    pub search: Rect,
    pub crumbs: Vec<Rect>,
    pub places: Vec<Rect>,
    /// Column boundaries in list view: name, size, kind, modified.
    pub columns: Vec<(SortBy, Rect)>,
    /// One rectangle per shown entry, already scrolled.
    pub items: Vec<Rect>,
    /// How tall the content would be if it all fitted.
    pub reach: i32,
    pub view: View,
}

impl Layout {
    /// The furthest the content can be scrolled.
    pub fn furthest(&self) -> i32 {
        (self.reach - self.content.h).max(0)
    }
}

/// Work out where everything goes.
///
/// `scroll` is clamped here rather than by the caller, so no caller
/// can scroll the list off its own end.
#[allow(clippy::too_many_arguments)]
pub fn layout(
    width: i32,
    height: i32,
    places: &[Place],
    crumb_widths: &[i32],
    shown: usize,
    view: View,
    scroll: i32,
    searching: bool,
) -> Layout {
    let width = width.max(MIN_WIDTH);
    let height = height.max(MIN_HEIGHT);
    let window = Rect::new(0, 0, width, height);
    let toolbar = Rect::new(0, 0, width, TOOLBAR);
    let sidebar = Rect::new(0, TOOLBAR, SIDEBAR, height - TOOLBAR - STATUS);
    let status = Rect::new(0, height - STATUS, width, STATUS);

    // The toolbar: round buttons at each end, the path between.
    let size = 26;
    let gap = 6;
    let top = (TOOLBAR - size) / 2;
    let mut buttons = Vec::new();
    let mut x = PAD;
    for button in Button::LEFT {
        buttons.push((button, Rect::new(x, top, size, size)));
        x += size + gap;
    }
    let left_edge = x + gap;

    let mut right = width - PAD;
    for button in Button::RIGHT {
        right -= size;
        buttons.push((button, Rect::new(right, top, size, size)));
        right -= gap;
    }

    // The search box, when it is open, takes the room the path
    // would have used rather than overlapping it.
    let search_width = if searching { 170 } else { 0 };
    let search = if searching {
        let at = right - search_width;
        right = at - gap;
        Rect::new(at, top, search_width, size)
    } else {
        Rect::new(right, top, 0, size)
    };

    // The crumbs, from the left, dropping the ones that will not
    // fit. The last is always kept: where you are matters more than
    // how you got there.
    let room = (right - left_edge).max(0);
    let crumbs = place_crumbs(crumb_widths, left_edge, top, size, room);

    let content_x = SIDEBAR;
    let content_w = (width - SIDEBAR).max(0);
    let header_h = if view == View::List { HEADER } else { 0 };
    let header = Rect::new(content_x, TOOLBAR, content_w, header_h);
    let content = Rect::new(
        content_x,
        TOOLBAR + header_h,
        content_w,
        (height - TOOLBAR - header_h - STATUS).max(0),
    );

    let columns = if view == View::List {
        columns_for(header)
    } else {
        Vec::new()
    };

    let reach = match view {
        View::List => shown as i32 * ROW + PAD,
        View::Icons => {
            let per_row = ((content.w - PAD) / TILE_W).max(1);
            let rows = shown.div_ceil(per_row as usize) as i32;
            rows * TILE_H + PAD
        }
    };
    let furthest = (reach - content.h).max(0);
    let scroll = scroll.clamp(0, furthest);

    let items = match view {
        View::List => (0..shown)
            .map(|index| {
                Rect::new(
                    content.x,
                    content.y + index as i32 * ROW - scroll,
                    content.w,
                    ROW,
                )
            })
            .collect(),
        View::Icons => {
            let per_row = ((content.w - PAD) / TILE_W).max(1);
            (0..shown)
                .map(|index| {
                    let column = index as i32 % per_row;
                    let row = index as i32 / per_row;
                    Rect::new(
                        content.x + PAD / 2 + column * TILE_W,
                        content.y + PAD / 2 + row * TILE_H - scroll,
                        TILE_W,
                        TILE_H,
                    )
                })
                .collect()
        }
    };

    // The sidebar rows, below a little breathing room.
    let mut places_rects = Vec::with_capacity(places.len());
    let mut y = sidebar.y + PAD;
    for _ in places {
        places_rects.push(Rect::new(sidebar.x + 6, y, sidebar.w - 12, ROW));
        y += ROW;
    }

    Layout {
        window,
        toolbar,
        sidebar,
        content,
        header,
        status,
        buttons,
        search,
        crumbs,
        places: places_rects,
        columns,
        items,
        reach,
        view,
    }
}

/// Lay the crumbs out, dropping from the left when they do not fit.
///
/// A path like `/home/someone/Projects/bitui/compositor/src` is
/// wider than any window, and the part worth keeping is the end.
fn place_crumbs(widths: &[i32], left: i32, top: i32, height: i32, room: i32) -> Vec<Rect> {
    if widths.is_empty() {
        return Vec::new();
    }
    let separator = 10;
    let total: i32 = widths.iter().sum::<i32>() + separator * (widths.len() as i32 - 1);

    // How many from the end fit.
    let mut first = 0;
    if total > room {
        let mut running = 0;
        first = widths.len();
        for index in (0..widths.len()).rev() {
            let extra = widths[index] + if running == 0 { 0 } else { separator };
            if running + extra > room && index != widths.len() - 1 {
                break;
            }
            running += extra;
            first = index;
        }
    }

    // Rectangles for every crumb; the ones scrolled off the left
    // get a zero width so their indices still line up with the
    // path and nothing has to be renumbered.
    let mut rects = vec![Rect::new(left, top, 0, height); widths.len()];
    let mut x = left;
    for index in first..widths.len() {
        rects[index] = Rect::new(x, top, widths[index], height);
        x += widths[index] + separator;
    }
    rects
}

/// The four columns of the list header.
///
/// Name takes whatever is left, because a filename is the one of
/// the four that can be any length.
fn columns_for(header: Rect) -> Vec<(SortBy, Rect)> {
    let size = 90;
    let kind = 90;
    let modified = 110;
    let fixed = size + kind + modified;
    let name = (header.w - fixed - PAD * 2).max(80);
    let mut x = header.x + PAD;
    let mut columns = Vec::new();
    for (by, w) in [
        (SortBy::Name, name),
        (SortBy::Size, size),
        (SortBy::Kind, kind),
        (SortBy::Modified, modified),
    ] {
        columns.push((by, Rect::new(x, header.y, w, header.h)));
        x += w;
    }
    columns
}

/// What is at this point.
///
/// Order matters: the toolbar sits above the sidebar, which sits
/// beside the content, and an item is only hit inside the content
/// so a row scrolled under the header is not clickable.
pub fn hit(layout: &Layout, point: (i32, i32)) -> Option<Hit> {
    let (x, y) = point;

    if layout.toolbar.contains(x, y) {
        for (button, rect) in &layout.buttons {
            if rect.contains(x, y) {
                return Some(Hit::Button(*button));
            }
        }
        if layout.search.w > 0 && layout.search.contains(x, y) {
            return Some(Hit::Search);
        }
        for (index, rect) in layout.crumbs.iter().enumerate() {
            if rect.w > 0 && rect.contains(x, y) {
                return Some(Hit::Crumb(index));
            }
        }
        // The rest of the toolbar is somewhere to take hold of the
        // window, not a dead strip.
        return Some(Hit::Background);
    }

    if layout.sidebar.contains(x, y) {
        for (index, rect) in layout.places.iter().enumerate() {
            if rect.contains(x, y) {
                return Some(Hit::Place(index));
            }
        }
        return Some(Hit::Background);
    }

    if layout.header.h > 0 && layout.header.contains(x, y) {
        for (by, rect) in &layout.columns {
            if rect.contains(x, y) {
                return Some(Hit::Column(*by));
            }
        }
        return Some(Hit::Background);
    }

    if layout.content.contains(x, y) {
        for (index, rect) in layout.items.iter().enumerate() {
            // Clipped to the content, so half a row showing under
            // the header is not clickable where it is not drawn.
            if rect.contains(x, y) {
                return Some(Hit::Item(index));
            }
        }
        return Some(Hit::Background);
    }

    Some(Hit::Background)
}

/// Which items a rubber-band from `from` to `to` covers.
pub fn band(layout: &Layout, from: (i32, i32), to: (i32, i32)) -> Vec<usize> {
    let left = from.0.min(to.0);
    let right = from.0.max(to.0);
    let top = from.1.min(to.1);
    let bottom = from.1.max(to.1);
    layout
        .items
        .iter()
        .enumerate()
        .filter(|(_, rect)| {
            rect.x < right && rect.right() > left && rect.y < bottom && rect.bottom() > top
        })
        .map(|(index, _)| index)
        .collect()
}

/// The words along the bottom.
pub fn status_line(shown: &[Entry], selected: usize, filtered: bool) -> String {
    if selected > 0 {
        let bytes: u64 = shown.iter().map(|entry| entry.size).sum();
        if selected == 1 {
            let only = shown.first();
            let size = only
                .filter(|entry| !entry.is_dir)
                .map(|entry| format!(", {}", crate::entry::size_label(entry.size)))
                .unwrap_or_default();
            return format!("1 of {} selected{size}", shown.len());
        }
        return format!(
            "{selected} selected, {}",
            crate::entry::size_label(bytes)
        );
    }
    let what = if shown.len() == 1 { "item" } else { "items" };
    if filtered {
        format!("{} {what} found", shown.len())
    } else {
        format!("{} {what}", shown.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::{Place, Sort};
    use std::path::PathBuf;

    fn places(count: usize) -> Vec<Place> {
        (0..count)
            .map(|index| Place {
                name: format!("Place {index}"),
                path: PathBuf::from(format!("/p{index}")),
                sort: Sort::Home,
                removable: false,
            })
            .collect()
    }

    fn laid(width: i32, height: i32, shown: usize, view: View, scroll: i32) -> Layout {
        layout(
            width,
            height,
            &places(5),
            &[60, 70, 80],
            shown,
            view,
            scroll,
            false,
        )
    }

    #[test]
    fn nothing_is_laid_out_on_top_of_anything_else() {
        let layout = laid(900, 600, 10, View::List, 0);
        // The four bands down the window meet exactly, with no gap
        // and no overlap.
        assert_eq!(layout.toolbar.bottom(), layout.header.y);
        assert_eq!(layout.header.bottom(), layout.content.y);
        assert_eq!(layout.content.bottom(), layout.status.y);
        assert_eq!(layout.status.bottom(), 600);
        // And the sidebar stops where the status line starts.
        assert_eq!(layout.sidebar.bottom(), layout.status.y);
        assert_eq!(layout.sidebar.right(), layout.content.x);
    }

    #[test]
    fn every_toolbar_button_can_be_clicked_where_it_is_drawn() {
        let layout = laid(900, 600, 0, View::List, 0);
        assert_eq!(
            layout.buttons.len(),
            Button::LEFT.len() + Button::RIGHT.len()
        );
        for (button, rect) in &layout.buttons {
            let middle = (rect.x + rect.w / 2, rect.y + rect.h / 2);
            assert_eq!(
                hit(&layout, middle),
                Some(Hit::Button(*button)),
                "{button:?} is not clickable at {middle:?}"
            );
        }
    }

    #[test]
    fn no_two_toolbar_buttons_overlap() {
        let layout = laid(MIN_WIDTH, MIN_HEIGHT, 0, View::List, 0);
        for (one, (_, a)) in layout.buttons.iter().enumerate() {
            for (_, b) in layout.buttons.iter().skip(one + 1) {
                let apart = a.right() <= b.x || b.right() <= a.x;
                assert!(apart, "two buttons overlap: {a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_path_never_runs_under_the_buttons() {
        // A path with far more in it than can fit.
        let widths: Vec<i32> = (0..30).map(|_| 70).collect();
        let layout = layout(
            MIN_WIDTH,
            MIN_HEIGHT,
            &places(3),
            &widths,
            0,
            View::List,
            0,
            false,
        );
        let left_most_right_button = layout
            .buttons
            .iter()
            .filter(|(button, _)| Button::RIGHT.contains(button))
            .map(|(_, rect)| rect.x)
            .min()
            .unwrap();
        for crumb in &layout.crumbs {
            if crumb.w == 0 {
                continue;
            }
            assert!(
                crumb.right() <= left_most_right_button,
                "a crumb reaches {} and the buttons start at {left_most_right_button}",
                crumb.right()
            );
        }
    }

    #[test]
    fn where_you_are_is_always_shown_however_long_the_path() {
        let widths: Vec<i32> = (0..40).map(|_| 90).collect();
        let layout = layout(
            MIN_WIDTH,
            MIN_HEIGHT,
            &[],
            &widths,
            0,
            View::List,
            0,
            false,
        );
        let last = layout.crumbs.last().unwrap();
        assert!(last.w > 0, "the folder you are in must still be shown");
        let middle = (last.x + last.w / 2, last.y + last.h / 2);
        assert_eq!(hit(&layout, middle), Some(Hit::Crumb(39)));
    }

    #[test]
    fn a_crumb_that_is_shown_is_clickable_and_one_that_is_not_is_not() {
        let widths: Vec<i32> = (0..30).map(|_| 70).collect();
        let layout = layout(
            MIN_WIDTH,
            MIN_HEIGHT,
            &[],
            &widths,
            0,
            View::List,
            0,
            false,
        );
        let mut shown = 0;
        for (index, crumb) in layout.crumbs.iter().enumerate() {
            if crumb.w == 0 {
                continue;
            }
            shown += 1;
            let middle = (crumb.x + crumb.w / 2, crumb.y + crumb.h / 2);
            assert_eq!(hit(&layout, middle), Some(Hit::Crumb(index)));
        }
        assert!(shown > 0, "some of the path should be shown");
        assert!(shown < 30, "not all of it can fit");
    }

    #[test]
    fn the_search_box_takes_room_rather_than_overlapping_the_path() {
        let widths = vec![60, 70, 80];
        let without = layout(900, 600, &[], &widths, 0, View::List, 0, false);
        let with = layout(900, 600, &[], &widths, 0, View::List, 0, true);
        assert!(with.search.w > 0);
        assert!(without.search.w == 0);
        for crumb in with.crumbs.iter().filter(|c| c.w > 0) {
            assert!(
                crumb.right() <= with.search.x,
                "a crumb runs under the search box"
            );
        }
        let middle = (
            with.search.x + with.search.w / 2,
            with.search.y + with.search.h / 2,
        );
        assert_eq!(hit(&with, middle), Some(Hit::Search));
    }

    #[test]
    fn every_sidebar_row_can_be_clicked() {
        let places = places(7);
        let layout = layout(900, 600, &places, &[60], 0, View::List, 0, false);
        assert_eq!(layout.places.len(), places.len());
        for (index, rect) in layout.places.iter().enumerate() {
            let middle = (rect.x + rect.w / 2, rect.y + rect.h / 2);
            assert_eq!(hit(&layout, middle), Some(Hit::Place(index)));
            assert!(
                rect.right() <= SIDEBAR,
                "a sidebar row reaches into the file list"
            );
        }
    }

    #[test]
    fn every_column_heading_sorts_by_itself() {
        let layout = laid(900, 600, 3, View::List, 0);
        assert_eq!(layout.columns.len(), 4);
        for (by, rect) in &layout.columns {
            let middle = (rect.x + rect.w / 2, rect.y + rect.h / 2);
            assert_eq!(hit(&layout, middle), Some(Hit::Column(*by)));
        }
        // And they fill the header without overlapping.
        for pair in layout.columns.windows(2) {
            assert_eq!(pair[0].1.right(), pair[1].1.x);
        }
        let last = layout.columns.last().unwrap().1;
        assert!(last.right() <= layout.header.right());
    }

    #[test]
    fn there_are_no_column_headings_in_icon_view() {
        let layout = laid(900, 600, 3, View::Icons, 0);
        assert_eq!(layout.header.h, 0);
        assert!(layout.columns.is_empty());
        // And the files start right under the toolbar instead.
        assert_eq!(layout.content.y, TOOLBAR);
    }

    #[test]
    fn every_file_can_be_clicked_where_it_is_drawn() {
        for view in [View::List, View::Icons] {
            let layout = laid(900, 600, 12, view, 0);
            assert_eq!(layout.items.len(), 12);
            for (index, rect) in layout.items.iter().enumerate() {
                if rect.bottom() > layout.content.bottom() {
                    continue; // below the fold
                }
                let middle = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                assert_eq!(
                    hit(&layout, middle),
                    Some(Hit::Item(index)),
                    "{view:?} item {index} at {rect:?}"
                );
            }
        }
    }

    #[test]
    fn files_stay_inside_the_content_area() {
        for view in [View::List, View::Icons] {
            let layout = laid(900, 600, 40, view, 0);
            for rect in &layout.items {
                assert!(
                    rect.x >= layout.content.x,
                    "{view:?}: an item starts left of the content at {rect:?}"
                );
                assert!(
                    rect.right() <= layout.content.right(),
                    "{view:?}: an item reaches {} past {}",
                    rect.right(),
                    layout.content.right()
                );
            }
        }
    }

    #[test]
    fn the_list_cannot_be_scrolled_past_its_own_end() {
        let layout = laid(900, 600, 200, View::List, 1_000_000);
        let last = layout.items.last().unwrap();
        assert!(
            last.bottom() >= layout.content.bottom() - ROW - PAD,
            "scrolling to the end should leave the last item in view, not above it"
        );
        // And not before its beginning.
        let back = laid(900, 600, 200, View::List, -500);
        assert_eq!(back.items[0].y, back.content.y);
    }

    #[test]
    fn a_list_that_fits_does_not_scroll_at_all() {
        let layout = laid(900, 600, 3, View::List, 400);
        assert_eq!(layout.furthest(), 0);
        assert_eq!(layout.items[0].y, layout.content.y);
    }

    #[test]
    fn icons_wrap_into_as_many_columns_as_fit() {
        let wide = laid(1200, 600, 20, View::Icons, 0);
        let narrow = laid(MIN_WIDTH, 600, 20, View::Icons, 0);
        let columns = |layout: &Layout| {
            layout
                .items
                .iter()
                .filter(|rect| rect.y == layout.items[0].y)
                .count()
        };
        assert!(
            columns(&wide) > columns(&narrow),
            "a wider window should fit more icons across"
        );
        assert!(columns(&narrow) >= 1);
        // A narrow window needs more rows, so it reaches further.
        assert!(narrow.reach > wide.reach);
    }

    #[test]
    fn a_rubber_band_catches_what_it_covers_and_nothing_else() {
        let layout = laid(900, 600, 10, View::List, 0);
        let first = layout.items[0];
        let third = layout.items[2];
        let caught = band(
            &layout,
            (first.x + 5, first.y + 2),
            (third.x + 20, third.bottom() - 2),
        );
        assert_eq!(caught, vec![0, 1, 2]);

        // A band over nothing catches nothing.
        assert!(band(&layout, (0, 0), (1, 1)).is_empty());
    }

    #[test]
    fn empty_space_is_somewhere_to_take_hold_of_the_window() {
        let layout = laid(900, 600, 2, View::List, 0);
        // Below the two files.
        let empty = (layout.content.x + 40, layout.content.bottom() - 10);
        assert_eq!(hit(&layout, empty), Some(Hit::Background));
        // And a gap in the toolbar, which is the usual place to
        // drag a window from.
        let gap = (layout.toolbar.w / 2, 4);
        assert!(matches!(
            hit(&layout, gap),
            Some(Hit::Background) | Some(Hit::Crumb(_))
        ));
    }

    #[test]
    fn the_window_never_lays_out_smaller_than_it_can_hold() {
        let tiny = laid(10, 10, 5, View::List, 0);
        assert_eq!(tiny.window.w, MIN_WIDTH);
        assert_eq!(tiny.window.h, MIN_HEIGHT);
        assert!(tiny.content.w > 0 && tiny.content.h > 0);
        // Still coherent: nothing has a negative size.
        for rect in [tiny.toolbar, tiny.sidebar, tiny.content, tiny.status] {
            assert!(rect.w >= 0 && rect.h >= 0, "{rect:?}");
        }
    }

    #[test]
    fn a_click_anywhere_lands_on_something() {
        let layout = laid(900, 600, 30, View::List, 0);
        for x in (0..900).step_by(17) {
            for y in (0..600).step_by(13) {
                assert!(
                    hit(&layout, (x, y)).is_some(),
                    "nothing at ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn the_status_line_says_what_is_there() {
        let entries: Vec<Entry> = Vec::new();
        assert_eq!(status_line(&entries, 0, false), "0 items");

        let one = vec![crate::entry::Entry {
            name: "a.txt".to_owned(),
            path: PathBuf::from("/a.txt"),
            kind: crate::entry::Kind::Document,
            size: 2048,
            modified: 0,
            hidden: false,
            is_dir: false,
            is_link: false,
            executable: false,
        }];
        assert_eq!(status_line(&one, 0, false), "1 item");
        assert_eq!(status_line(&one, 0, true), "1 item found");
        assert_eq!(status_line(&one, 1, false), "1 of 1 selected, 2.0 KB");
    }
}

// ---------------------------------------------------------------
// The menu that comes up on a right click.
// ---------------------------------------------------------------

/// Everything the menu can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    Rename,
    Copy,
    Cut,
    Paste,
    CompressZip,
    CompressTarGz,
    Extract,
    Trash,
    Delete,
    NewFolder,
    NewFile,
    SelectAll,
    Refresh,
    ToggleHidden,
    ConnectServer,
    Properties,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Open => "Open",
            Action::Rename => "Rename",
            Action::Copy => "Copy",
            Action::Cut => "Cut",
            Action::Paste => "Paste",
            Action::CompressZip => "Compress to Zip",
            Action::CompressTarGz => "Compress to Tar.gz",
            Action::Extract => "Extract Here",
            Action::Trash => "Move to Trash",
            Action::Delete => "Delete Immediately",
            Action::NewFolder => "New Folder",
            Action::NewFile => "New File",
            Action::SelectAll => "Select All",
            Action::Refresh => "Refresh",
            Action::ToggleHidden => "Show Hidden Files",
            Action::ConnectServer => "Connect to Server…",
            Action::Properties => "Properties",
        }
    }

    /// The keys that do the same thing, shown on the right.
    pub fn shortcut(self) -> &'static str {
        match self {
            Action::Open => "Return",
            Action::Rename => "F2",
            Action::Copy => "Ctrl C",
            Action::Cut => "Ctrl X",
            Action::Paste => "Ctrl V",
            Action::Trash => "Delete",
            Action::Delete => "Shift Delete",
            Action::NewFolder => "Ctrl Shift N",
            Action::SelectAll => "Ctrl A",
            Action::Refresh => "F5",
            Action::ToggleHidden => "Ctrl H",
            Action::Properties => "Ctrl I",
            _ => "",
        }
    }
}

/// One line of the menu. `None` is a separator.
pub type MenuLine = Option<Action>;

/// What the context menu should offer.
///
/// Built from what was clicked, so the menu never offers something
/// that cannot happen: Extract only on an archive, Paste only with
/// something on the clipboard, and nothing about a file when the
/// click was on empty space.
pub fn menu_for(
    on_item: bool,
    is_archive: bool,
    selected: usize,
    clipboard_has_something: bool,
    showing_hidden: bool,
) -> Vec<MenuLine> {
    let _ = showing_hidden;
    let mut lines: Vec<MenuLine> = Vec::new();
    if on_item {
        lines.push(Some(Action::Open));
        if is_archive {
            lines.push(Some(Action::Extract));
        }
        lines.push(None);
        // Renaming two things at once has no sensible meaning.
        if selected <= 1 {
            lines.push(Some(Action::Rename));
        }
        lines.push(Some(Action::Copy));
        lines.push(Some(Action::Cut));
        if clipboard_has_something {
            lines.push(Some(Action::Paste));
        }
        lines.push(None);
        lines.push(Some(Action::CompressZip));
        lines.push(Some(Action::CompressTarGz));
        lines.push(None);
        lines.push(Some(Action::Trash));
        lines.push(Some(Action::Delete));
        lines.push(None);
        lines.push(Some(Action::Properties));
    } else {
        lines.push(Some(Action::NewFolder));
        lines.push(Some(Action::NewFile));
        if clipboard_has_something {
            lines.push(None);
            lines.push(Some(Action::Paste));
        }
        lines.push(None);
        lines.push(Some(Action::SelectAll));
        lines.push(Some(Action::ToggleHidden));
        lines.push(Some(Action::Refresh));
        lines.push(None);
        lines.push(Some(Action::ConnectServer));
    }
    lines
}

pub const MENU_ROW: i32 = 24;
pub const MENU_SEPARATOR: i32 = 7;
pub const MENU_PAD: i32 = 6;

/// How tall a menu of these lines is.
pub fn menu_height(lines: &[MenuLine]) -> i32 {
    MENU_PAD * 2
        + lines
            .iter()
            .map(|line| if line.is_some() { MENU_ROW } else { MENU_SEPARATOR })
            .sum::<i32>()
}

/// Where the menu goes, given where the pointer was.
///
/// It must stay on screen: a menu whose bottom half is past the
/// edge of the window cannot be clicked at all. It flips up or left
/// rather than being pushed, which is what every desktop does, and
/// is pushed only when flipping would not be enough either.
pub fn menu_rect(at: (i32, i32), width: i32, height: i32, window: Rect) -> Rect {
    let mut x = at.0;
    let mut y = at.1;
    if x + width > window.right() {
        // Flip to the left of the pointer.
        x = at.0 - width;
    }
    if y + height > window.bottom() {
        y = at.1 - height;
    }
    // If flipping was not enough — a menu taller than the window —
    // push it inside, which at least leaves the top of it usable.
    x = x.clamp(window.x, (window.right() - width).max(window.x));
    y = y.clamp(window.y, (window.bottom() - height).max(window.y));
    Rect::new(x, y, width, height)
}

/// The rectangle of each line, in order.
pub fn menu_rows(menu: Rect, lines: &[MenuLine]) -> Vec<Rect> {
    let mut rows = Vec::with_capacity(lines.len());
    let mut y = menu.y + MENU_PAD;
    for line in lines {
        let h = if line.is_some() { MENU_ROW } else { MENU_SEPARATOR };
        rows.push(Rect::new(menu.x, y, menu.w, h));
        y += h;
    }
    rows
}

/// Which action is at this point, if any.
pub fn menu_hit(menu: Rect, lines: &[MenuLine], point: (i32, i32)) -> Option<Action> {
    if !menu.contains(point.0, point.1) {
        return None;
    }
    for (row, line) in menu_rows(menu, lines).iter().zip(lines) {
        if row.contains(point.0, point.1) {
            return *line;
        }
    }
    None
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    fn window() -> Rect {
        Rect::new(0, 0, 900, 600)
    }

    #[test]
    fn a_menu_on_a_file_offers_what_can_be_done_to_it() {
        let lines = menu_for(true, false, 1, false, false);
        let actions: Vec<Action> = lines.iter().flatten().copied().collect();
        for wanted in [
            Action::Open,
            Action::Rename,
            Action::Copy,
            Action::Cut,
            Action::Trash,
            Action::CompressZip,
        ] {
            assert!(actions.contains(&wanted), "{wanted:?} should be offered");
        }
        // Not things that make no sense on a file.
        assert!(!actions.contains(&Action::NewFolder));
        assert!(!actions.contains(&Action::ConnectServer));
    }

    #[test]
    fn extract_is_offered_only_on_an_archive() {
        let plain: Vec<Action> = menu_for(true, false, 1, false, false)
            .iter()
            .flatten()
            .copied()
            .collect();
        assert!(!plain.contains(&Action::Extract));

        let zipped: Vec<Action> = menu_for(true, true, 1, false, false)
            .iter()
            .flatten()
            .copied()
            .collect();
        assert!(zipped.contains(&Action::Extract));
    }

    #[test]
    fn paste_is_offered_only_when_there_is_something_to_paste() {
        for on_item in [true, false] {
            let empty: Vec<Action> = menu_for(on_item, false, 1, false, false)
                .iter()
                .flatten()
                .copied()
                .collect();
            assert!(
                !empty.contains(&Action::Paste),
                "nothing is on the clipboard"
            );
            let full: Vec<Action> = menu_for(on_item, false, 1, true, false)
                .iter()
                .flatten()
                .copied()
                .collect();
            assert!(full.contains(&Action::Paste));
        }
    }

    #[test]
    fn renaming_is_not_offered_for_a_whole_pile_of_files() {
        let many: Vec<Action> = menu_for(true, false, 7, false, false)
            .iter()
            .flatten()
            .copied()
            .collect();
        assert!(!many.contains(&Action::Rename));
        // But the rest still is.
        assert!(many.contains(&Action::Trash));
    }

    #[test]
    fn a_menu_on_empty_space_is_about_the_folder() {
        let actions: Vec<Action> = menu_for(false, false, 0, false, false)
            .iter()
            .flatten()
            .copied()
            .collect();
        assert!(actions.contains(&Action::NewFolder));
        assert!(actions.contains(&Action::SelectAll));
        assert!(actions.contains(&Action::ConnectServer));
        assert!(!actions.contains(&Action::Trash), "there is nothing to delete");
    }

    #[test]
    fn every_line_of_every_menu_can_be_clicked() {
        for on_item in [true, false] {
            for archive in [true, false] {
                let lines = menu_for(on_item, archive, 1, true, false);
                let height = menu_height(&lines);
                let menu = menu_rect((100, 100), 220, height, window());
                for (row, line) in menu_rows(menu, &lines).iter().zip(&lines) {
                    let middle = (row.x + row.w / 2, row.y + row.h / 2);
                    assert_eq!(
                        menu_hit(menu, &lines, middle),
                        *line,
                        "the line at {row:?} does not answer where it is drawn"
                    );
                }
            }
        }
    }

    #[test]
    fn a_menu_near_the_edge_stays_on_screen() {
        let lines = menu_for(true, true, 1, true, false);
        let height = menu_height(&lines);
        // Every corner, and the middle of every edge.
        for at in [
            (0, 0),
            (899, 0),
            (0, 599),
            (899, 599),
            (450, 599),
            (899, 300),
            (880, 580),
        ] {
            let menu = menu_rect(at, 220, height, window());
            assert!(menu.x >= 0, "{at:?} put the menu at x={}", menu.x);
            assert!(menu.y >= 0, "{at:?} put the menu at y={}", menu.y);
            assert!(
                menu.right() <= 900,
                "{at:?} ran the menu to {}",
                menu.right()
            );
            assert!(
                menu.bottom() <= 600,
                "{at:?} ran the menu to {}",
                menu.bottom()
            );
        }
    }

    #[test]
    fn a_menu_taller_than_the_window_still_starts_inside_it() {
        let many: Vec<MenuLine> = (0..80).map(|_| Some(Action::Open)).collect();
        let height = menu_height(&many);
        assert!(height > 600);
        let menu = menu_rect((400, 300), 220, height, window());
        assert_eq!(menu.y, 0, "the top of it must be reachable");
        assert!(menu.x >= 0 && menu.right() <= 900);
    }

    #[test]
    fn a_separator_is_not_an_action() {
        let lines = menu_for(true, false, 1, false, false);
        assert!(lines.iter().any(|line| line.is_none()), "no separators");
        let menu = menu_rect((10, 10), 220, menu_height(&lines), window());
        for (row, line) in menu_rows(menu, &lines).iter().zip(&lines) {
            if line.is_none() {
                let middle = (row.x + row.w / 2, row.y + row.h / 2);
                assert_eq!(
                    menu_hit(menu, &lines, middle),
                    None,
                    "a separator answered a click"
                );
            }
        }
    }

    #[test]
    fn a_click_outside_the_menu_is_not_in_it() {
        let lines = menu_for(true, false, 1, false, false);
        let menu = menu_rect((100, 100), 220, menu_height(&lines), window());
        assert_eq!(menu_hit(menu, &lines, (10, 10)), None);
        assert_eq!(menu_hit(menu, &lines, (menu.right() + 5, menu.y + 5)), None);
    }

    #[test]
    fn every_action_has_something_to_show_for_itself() {
        for action in [
            Action::Open,
            Action::Rename,
            Action::Copy,
            Action::Cut,
            Action::Paste,
            Action::CompressZip,
            Action::CompressTarGz,
            Action::Extract,
            Action::Trash,
            Action::Delete,
            Action::NewFolder,
            Action::NewFile,
            Action::SelectAll,
            Action::Refresh,
            Action::ToggleHidden,
            Action::ConnectServer,
            Action::Properties,
        ] {
            assert!(!action.label().is_empty(), "{action:?} has no label");
        }
    }
}

// ---------------------------------------------------------------
// Dragging files about.
// ---------------------------------------------------------------

/// What a drop would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    Move,
    Copy,
}

impl Drop {
    /// The word for the status bar while a drag is in the air.
    pub fn verb(self) -> &'static str {
        match self {
            Drop::Move => "Move",
            Drop::Copy => "Copy",
        }
    }
}

/// Where a drag would land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landing {
    /// Into a folder in the list, by its index.
    Item(usize),
    /// Into a sidebar place, by its index.
    Place(usize),
    /// Into the folder being shown, which only means something
    /// when the files came from elsewhere.
    Here,
    /// Nowhere: the drop would do nothing.
    Nowhere,
}

/// What a drop at this point would do, given what is being dragged.
///
/// `is_folder` says, for each index in the list, whether that entry
/// can be dropped into — only a folder can. Dropping a file onto
/// itself, or a folder into itself, is refused here rather than
/// later, so the highlight never promises something that will then
/// fail.
pub fn landing(
    layout: &Layout,
    point: (i32, i32),
    dragged: &[usize],
    is_folder: &dyn Fn(usize) -> bool,
) -> Landing {
    match hit(layout, point) {
        Some(Hit::Item(index)) => {
            // Onto one of the files being dragged: nothing.
            if dragged.contains(&index) {
                return Landing::Nowhere;
            }
            if is_folder(index) {
                Landing::Item(index)
            } else {
                // Onto a file, which means into the folder it is
                // in — which is this one, so nothing.
                Landing::Nowhere
            }
        }
        Some(Hit::Place(index)) => Landing::Place(index),
        Some(Hit::Background) => {
            // The empty part of the file list is this folder.
            if layout.content.contains(point.0, point.1) {
                Landing::Here
            } else {
                Landing::Nowhere
            }
        }
        _ => Landing::Nowhere,
    }
}

/// Whether the pointer has moved far enough from where it went down
/// for this to be a drag rather than a click.
///
/// Without a threshold every click with an unsteady hand starts a
/// drag, and a file manager that moves a folder because somebody
/// twitched while selecting it is a file manager nobody can trust.
pub const DRAG_THRESHOLD: i32 = 5;

pub fn far_enough(from: (i32, i32), to: (i32, i32)) -> bool {
    (from.0 - to.0).abs() >= DRAG_THRESHOLD || (from.1 - to.1).abs() >= DRAG_THRESHOLD
}

/// What a drag does by default, and what the modifiers change it to.
///
/// The convention every desktop shares: within one filesystem a
/// drag moves, and Ctrl makes it copy. Across filesystems it copies,
/// because moving would be a copy and a delete and people do not
/// expect a drag to a USB stick to empty the original folder.
pub fn drop_action(same_filesystem: bool, ctrl: bool, shift: bool) -> Drop {
    if ctrl {
        return Drop::Copy;
    }
    if shift {
        return Drop::Move;
    }
    if same_filesystem {
        Drop::Move
    } else {
        Drop::Copy
    }
}

#[cfg(test)]
mod drag_tests {
    use super::*;
    use crate::places::{Place, Sort};
    use std::path::PathBuf;

    fn places(count: usize) -> Vec<Place> {
        (0..count)
            .map(|index| Place {
                name: format!("Place {index}"),
                path: PathBuf::from(format!("/p{index}")),
                sort: Sort::Home,
                removable: false,
            })
            .collect()
    }

    fn laid(shown: usize, view: View) -> Layout {
        layout(900, 600, &places(5), &[60, 70], shown, view, 0, false)
    }

    /// The first three entries are folders, the rest files.
    fn folders_first(index: usize) -> bool {
        index < 3
    }

    #[test]
    fn a_drag_onto_a_folder_lands_in_it() {
        let layout = laid(10, View::List);
        let row = layout.items[1];
        let middle = (row.x + row.w / 2, row.y + row.h / 2);
        assert_eq!(
            landing(&layout, middle, &[5], &folders_first),
            Landing::Item(1)
        );
    }

    #[test]
    fn a_drag_onto_a_file_lands_nowhere() {
        let layout = laid(10, View::List);
        // Index 7 is a file, not a folder.
        let row = layout.items[7];
        let middle = (row.x + row.w / 2, row.y + row.h / 2);
        assert_eq!(
            landing(&layout, middle, &[1], &folders_first),
            Landing::Nowhere,
            "a file is not somewhere to put things"
        );
    }

    #[test]
    fn a_folder_cannot_be_dropped_on_itself() {
        let layout = laid(10, View::List);
        let row = layout.items[2];
        let middle = (row.x + row.w / 2, row.y + row.h / 2);
        // Dragging entry 2 onto entry 2.
        assert_eq!(
            landing(&layout, middle, &[2], &folders_first),
            Landing::Nowhere
        );
        // And onto any of the others being dragged with it.
        assert_eq!(
            landing(&layout, middle, &[0, 2, 5], &folders_first),
            Landing::Nowhere
        );
    }

    #[test]
    fn a_drag_onto_the_sidebar_lands_in_that_place() {
        let layout = laid(10, View::List);
        for (index, rect) in layout.places.iter().enumerate() {
            let middle = (rect.x + rect.w / 2, rect.y + rect.h / 2);
            assert_eq!(
                landing(&layout, middle, &[1], &folders_first),
                Landing::Place(index)
            );
        }
    }

    #[test]
    fn a_drag_onto_empty_space_lands_in_the_folder_being_shown() {
        let layout = laid(2, View::List);
        let empty = (
            layout.content.x + 50,
            layout.content.bottom() - 20,
        );
        assert_eq!(
            landing(&layout, empty, &[0], &folders_first),
            Landing::Here
        );
    }

    #[test]
    fn a_drag_onto_the_toolbar_lands_nowhere() {
        let layout = laid(5, View::List);
        assert_eq!(
            landing(&layout, (450, 10), &[0], &folders_first),
            Landing::Nowhere
        );
        // And on the status bar.
        assert_eq!(
            landing(&layout, (450, 595), &[0], &folders_first),
            Landing::Nowhere
        );
    }

    #[test]
    fn dragging_works_the_same_in_icon_view() {
        let layout = laid(10, View::Icons);
        let tile = layout.items[1];
        let middle = (tile.x + tile.w / 2, tile.y + tile.h / 2);
        assert_eq!(
            landing(&layout, middle, &[5], &folders_first),
            Landing::Item(1)
        );
        let tile = layout.items[7];
        let middle = (tile.x + tile.w / 2, tile.y + tile.h / 2);
        assert_eq!(
            landing(&layout, middle, &[5], &folders_first),
            Landing::Nowhere
        );
    }

    #[test]
    fn a_twitch_is_not_a_drag() {
        assert!(!far_enough((100, 100), (100, 100)));
        assert!(!far_enough((100, 100), (103, 102)));
        assert!(far_enough((100, 100), (106, 100)));
        assert!(far_enough((100, 100), (100, 94)));
        // Either direction counts.
        assert!(far_enough((100, 100), (95, 100)));
    }

    #[test]
    fn a_drag_moves_within_a_disk_and_copies_between_them() {
        assert_eq!(drop_action(true, false, false), Drop::Move);
        assert_eq!(drop_action(false, false, false), Drop::Copy);
    }

    #[test]
    fn the_modifiers_override_what_a_drag_would_have_done() {
        // Ctrl always copies, even within one disk.
        assert_eq!(drop_action(true, true, false), Drop::Copy);
        assert_eq!(drop_action(false, true, false), Drop::Copy);
        // Shift always moves, even between disks.
        assert_eq!(drop_action(false, false, true), Drop::Move);
        // Both: copy wins, because it is the one that cannot lose
        // anything.
        assert_eq!(drop_action(true, true, true), Drop::Copy);
    }

    #[test]
    fn every_landing_says_something_a_person_could_be_told() {
        assert_eq!(Drop::Move.verb(), "Move");
        assert_eq!(Drop::Copy.verb(), "Copy");
    }
}
