//! Where everything in the menu bar and the Dock is.
//!
//! Pure geometry and hit-testing, as with the window controls: a bar whose
//! items are laid out one way and hit-tested another is a bar where clicking
//! the clock opens the Wi-Fi menu, and that is a bug no screenshot shows. So
//! the arrangement lives here on its own, is measured through a closure
//! rather than a font, and is tested directly.

use smithay::utils::{Logical, Point, Rectangle, Size};

/// Everything the menu bar can hold, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Item {
    /// BitUI's own mark, and with it the system menu.
    Mark,
    /// The focused application's name, and its menu.
    App,
    /// The window menu: every window there is.
    Windows,
    /// A status reading on the right-hand side.
    Status(Module),
}

/// The status modules, in the order the bar uses when nothing says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Module {
    Bluetooth,
    Wifi,
    Battery,
    /// The switches: opens the Control Centre.
    Controls,
    Clock,
}

impl Module {
    /// Right to left is how a status area is read, but left to right is how
    /// it is laid out, so this is the order as painted.
    pub const ORDER: [Module; 5] = [
        Module::Bluetooth,
        Module::Wifi,
        Module::Battery,
        Module::Controls,
        Module::Clock,
    ];

    /// The name this module answers to: in the log, and in the shell
    /// interface when a status item has to be named.
    #[allow(dead_code)]
    pub fn name(self) -> &'static str {
        match self {
            Module::Bluetooth => "bluetooth",
            Module::Wifi => "wifi",
            Module::Battery => "battery",
            Module::Controls => "control-centre",
            Module::Clock => "clock",
        }
    }
}

/// One laid-out thing, and where it is in global coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed<T> {
    pub item: T,
    pub rect: Rectangle<i32, Logical>,
}

/// Proportions for both panels, derived from the band height so that a
/// different height scales rather than breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    /// Height of the menu bar.
    pub bar_height: i32,
    /// Padding either side of a bar item's content.
    pub padding: i32,
    /// Gap between the screen edge and the first or last item.
    pub edge: i32,
    /// Text size in the bar.
    pub text: i32,
    /// Size of a status glyph.
    pub glyph: i32,
    /// Corner radius of the highlight behind a bar item.
    pub radius: i32,
    /// The side of one Dock tile.
    pub tile: i32,
    /// Gap between Dock tiles.
    pub tile_gap: i32,
    /// Padding inside the Dock's own pill.
    pub dock_padding: i32,
    /// Gap between the Dock and the bottom of the screen.
    pub dock_margin: i32,
}

impl Metrics {
    /// `font_size` is the interface text size from the Themes page, in
    /// the same points GTK uses, so BitUI's own text matches the
    /// applications' rather than being the one thing on the desktop that
    /// ignores the setting. 0 means "not set": keep the size the bar's
    /// own height implies.
    pub fn new(bar_height: i32, font_size: i32) -> Self {
        let bar_height = bar_height.clamp(20, 64);
        let scale = |reference: i32| (reference * bar_height + 14) / 28;
        // 11 points is the default and must come out at the size the bar
        // has always used, or turning nothing on would still change how
        // the desktop looks.
        let text = if font_size > 0 {
            (font_size * scale(13) + 5) / 11
        } else {
            scale(13)
        };
        // Never taller than the strip it sits in.
        let text = text.clamp(8, (bar_height - 6).max(8));
        Self {
            bar_height,
            padding: scale(8).max(3),
            edge: scale(6).max(2),
            text,
            glyph: scale(15).max(8),
            radius: scale(5).max(2),
            // A Dock tile is about twice the height of the menu bar: big
            // enough to be a target rather than a status light, small
            // enough that ten of them do not fill the screen.
            tile: scale(54).max(16),
            tile_gap: scale(9).max(2),
            dock_padding: scale(7).max(2),
            dock_margin: scale(9).max(2),
        }
    }

    /// How tall the Dock's pill is.
    pub fn dock_height(&self) -> i32 {
        self.tile + self.dock_padding * 2
    }

    /// How much of the screen the Dock keeps for itself, pill and margin.
    pub fn dock_zone(&self) -> i32 {
        self.dock_height() + self.dock_margin * 2
    }

    /// Room above the pill for a magnified icon to grow into.
    ///
    /// Tiles swell *upwards* out of the Dock, so the Dock's surface has to
    /// be taller than its pill or the top of a magnified icon is simply cut
    /// off at the buffer's edge. The strip is transparent, costs a window
    /// nothing — `dock_zone` does not count it — and nothing is drawn in it
    /// except the icon that is growing.
    pub fn magnify_headroom(&self) -> i32 {
        (self.tile as f32 * MAGNIFY).ceil() as i32
    }
}

/// Lay the menu bar out across `bar`, in global coordinates.
///
/// `left_inset` is the room a docked notch needs at the left-hand end: with
/// a window zoomed, the window controls' notch rises into the bar's own
/// strip, and the bar's first item starts to the right of it.
///
/// `width_of` measures an item's content, which is the one thing this
/// function cannot work out for itself — it depends on a font.
pub fn lay_out_bar(
    metrics: &Metrics,
    bar: Rectangle<i32, Logical>,
    left_inset: i32,
    left: &[Item],
    right: &[Item],
    mut width_of: impl FnMut(Item) -> i32,
) -> Vec<Placed<Item>> {
    let mut placed: Vec<Placed<Item>> = Vec::with_capacity(left.len() + right.len());

    let mut x = bar.loc.x + left_inset.max(metrics.edge);
    for item in left {
        let width = width_of(*item) + metrics.padding * 2;
        placed.push(Placed {
            item: *item,
            rect: Rectangle::new(
                Point::from((x, bar.loc.y)),
                Size::from((width, bar.size.h)),
            ),
        });
        x += width;
    }

    // The right-hand side is laid out from the right edge backwards, so that
    // the clock stays put when something to its left changes width — a bar
    // whose clock jitters as the battery percentage changes is a bar nobody
    // can read.
    let mut right_edge = bar.loc.x + bar.size.w - metrics.edge;
    for item in right.iter().rev() {
        let width = width_of(*item) + metrics.padding * 2;
        right_edge -= width;
        placed.push(Placed {
            item: *item,
            rect: Rectangle::new(
                Point::from((right_edge, bar.loc.y)),
                Size::from((width, bar.size.h)),
            ),
        });
    }

    // Anything that would have to overlap is dropped rather than drawn on
    // top of its neighbour: on a narrow screen the bar loses menu titles,
    // which can be reached another way, rather than running the clock into
    // the application's name and making both unreadable.
    let left_end = x;
    let right_start = right_edge;
    let mut kept = Vec::with_capacity(placed.len());
    for (index, item) in placed.into_iter().enumerate() {
        let right_hand = index >= left.len();
        let fits = if right_hand {
            item.rect.loc.x >= left_end.min(right_start)
        } else {
            item.rect.loc.x + item.rect.size.w <= right_start
        };
        if fits && item.rect.loc.x >= bar.loc.x {
            kept.push(item);
        }
    }
    kept
}

/// Where the Dock's pill goes: centred along the bottom of `zone`.
pub fn dock_rect(
    metrics: &Metrics,
    zone: Rectangle<i32, Logical>,
    tiles: usize,
) -> Option<Rectangle<i32, Logical>> {
    if tiles == 0 {
        return None;
    }
    let tiles = tiles as i32;
    let width =
        metrics.dock_padding * 2 + tiles * metrics.tile + (tiles - 1) * metrics.tile_gap;
    let height = metrics.dock_height();
    let x = zone.loc.x + (zone.size.w - width) / 2;
    let y = zone.loc.y + zone.size.h - metrics.dock_margin - height;
    Some(Rectangle::new(
        Point::from((x, y)),
        Size::from((width, height)),
    ))
}

/// Where each tile in the Dock goes, in global coordinates.
/// How much bigger a tile gets at the height of its magnification.
///
/// A third again: enough to be unmistakable, little enough that the row
/// still reads as a row.
pub const MAGNIFY: f32 = 0.34;

/// How much a tile swells when the pointer is `distance` tiles away from it.
///
/// A short, smooth falloff: the tile under the pointer takes all of it, its
/// neighbour about a third, and the one past that almost none. Anything
/// wider turns the whole Dock into a wave, which is a famous way of making
/// a Dock you cannot click anything in.
pub fn magnify(distance: f32) -> f32 {
    let falloff = (1.0 - (distance / 2.2).abs()).clamp(0.0, 1.0);
    // Smoothstep, so there is no corner at the point the pointer crosses
    // from one tile to the next.
    falloff * falloff * (3.0 - 2.0 * falloff)
}

/// The magnification of each tile, quantised to a byte.
///
/// Quantised because it goes into the Dock's repaint key: a float that is
/// never quite equal to the last one is a surface that repaints for ever
/// (the same reason the window controls quantise theirs).
pub fn lifts(count: usize, pointer: Option<f32>, animated: f32) -> Vec<u8> {
    (0..count)
        .map(|index| match pointer {
            Some(pointer) => {
                let lift = magnify(index as f32 - pointer) * animated.clamp(0.0, 1.0);
                (lift * 255.0).round() as u8
            }
            None => 0,
        })
        .collect()
}

/// Back from the quantised lift to a fraction.
pub fn lift_fraction(lift: u8) -> f32 {
    lift as f32 / 255.0
}

/// Which tile a point is over, as a fractional tile index: 0.0 is the
/// middle of the first tile, 1.5 the gap between the second and third.
/// `None` when the pointer is not over the Dock at all.
pub fn pointer_tile(
    metrics: &Metrics,
    dock: Rectangle<i32, Logical>,
    point: Point<f64, Logical>,
) -> Option<f32> {
    if !dock.to_f64().contains(point) {
        return None;
    }
    let stride = (metrics.tile + metrics.tile_gap) as f64;
    let along = point.x - (dock.loc.x + metrics.dock_padding) as f64 - metrics.tile as f64 / 2.0;
    Some((along / stride) as f32)
}

pub fn lay_out_dock<T: Copy>(
    metrics: &Metrics,
    dock: Rectangle<i32, Logical>,
    items: &[T],
) -> Vec<Placed<T>> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let x = dock.loc.x
                + metrics.dock_padding
                + index as i32 * (metrics.tile + metrics.tile_gap);
            Placed {
                item: *item,
                rect: Rectangle::new(
                    Point::from((x, dock.loc.y + metrics.dock_padding)),
                    Size::from((metrics.tile, metrics.tile)),
                ),
            }
        })
        .collect()
}

/// What is under a point, if anything.
pub fn item_at<T: Copy>(
    placed: &[Placed<T>],
    point: Point<f64, Logical>,
) -> Option<T> {
    placed
        .iter()
        .find(|item| item.rect.to_f64().contains(point))
        .map(|item| item.item)
}

#[cfg(test)]
mod magnification_tests {
    use super::*;

    #[test]
    fn the_tile_under_the_pointer_swells_most_and_the_far_ones_not_at_all() {
        assert!((magnify(0.0) - 1.0).abs() < 0.001);
        assert!(magnify(1.0) > 0.1 && magnify(1.0) < 0.9, "{}", magnify(1.0));
        assert!(magnify(2.0) < 0.1);
        assert_eq!(magnify(3.0), 0.0, "a Dock-wide wave is unclickable");
        // Symmetric: a tile does not care which side the pointer is on.
        assert_eq!(magnify(-1.0), magnify(1.0));
    }

    #[test]
    fn with_the_pointer_away_from_the_dock_nothing_is_swollen() {
        assert_eq!(lifts(4, None, 1.0), vec![0, 0, 0, 0]);
        // ...and the animation scales the whole row, so a Dock half way
        // into its magnification is half magnified.
        let full = lifts(4, Some(0.0), 1.0);
        let half = lifts(4, Some(0.0), 0.5);
        assert!(half[0].abs_diff(full[0] / 2) <= 1, "{} {}", half[0], full[0]);
    }

    #[test]
    fn the_pointer_lands_on_the_tile_it_is_over() {
        let metrics = Metrics::new(28, 0);
        let dock = Rectangle::new(Point::from((100, 900)), Size::from((400, metrics.dock_height())));
        let first = Point::from((
            (dock.loc.x + metrics.dock_padding + metrics.tile / 2) as f64,
            (dock.loc.y + 10) as f64,
        ));
        let on_first = pointer_tile(&metrics, dock, first).unwrap();
        assert!(on_first.abs() < 0.05, "{on_first}");
        let second = Point::from((
            first.x + (metrics.tile + metrics.tile_gap) as f64,
            first.y,
        ));
        assert!((pointer_tile(&metrics, dock, second).unwrap() - 1.0).abs() < 0.05);
        // Off the Dock entirely.
        assert_eq!(pointer_tile(&metrics, dock, Point::from((0.0, 0.0))), None);
    }
}

#[cfg(test)]
mod tests {
    use super::Metrics as TextMetrics;

    /// The interface text size has to reach BitUI's own text.
    ///
    /// It used to be written to the GTK settings and nowhere else, so
    /// every application on the desktop changed size and the desktop
    /// itself did not — which reads as a setting that does nothing.
    #[test]
    fn the_interface_text_size_changes_the_bars_text() {
        let unset = TextMetrics::new(28, 0).text;
        let default = TextMetrics::new(28, 11).text;
        assert_eq!(
            default, unset,
            "11 points is the default and must look exactly as it always \
             did, or leaving the setting alone would still change the desktop"
        );

        let bigger = TextMetrics::new(28, 16).text;
        let smaller = TextMetrics::new(28, 8).text;
        assert!(bigger > default, "asking for bigger text must give bigger text");
        assert!(smaller < default, "and asking for smaller must give smaller");
    }

    #[test]
    fn text_never_grows_taller_than_the_bar_it_sits_in() {
        let huge = TextMetrics::new(24, 40).text;
        assert!(
            huge <= 24 - 6,
            "a 40 point request in a 24 pixel bar has to be refused, or the \
             clock runs off the top and bottom of its own strip: got {huge}"
        );
        assert!(huge >= 8, "and never so small it cannot be read");
    }


    use super::*;

    fn bar() -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((0, 0)), Size::from((1920, 28)))
    }

    fn screen() -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((0, 0)), Size::from((1920, 1080)))
    }

    /// Every item is 50 wide, so the arithmetic is the only thing under test.
    fn fixed(_: Item) -> i32 {
        50
    }

    #[test]
    fn the_left_hand_items_run_from_the_left_in_order() {
        let metrics = Metrics::new(28, 0);
        let placed = lay_out_bar(
            &metrics,
            bar(),
            0,
            &[Item::Mark, Item::App, Item::Windows],
            &[],
            fixed,
        );
        assert_eq!(placed.len(), 3);
        assert!(placed[0].rect.loc.x >= metrics.edge);
        assert!(placed[1].rect.loc.x > placed[0].rect.loc.x);
        assert_eq!(
            placed[1].rect.loc.x,
            placed[0].rect.loc.x + placed[0].rect.size.w,
            "bar items have to touch: a gap between them is a dead stripe \
             the pointer falls into"
        );
    }

    #[test]
    fn a_docked_notch_pushes_the_bar_clear_of_it() {
        let metrics = Metrics::new(28, 0);
        let plain = lay_out_bar(&metrics, bar(), 0, &[Item::Mark], &[], fixed);
        let docked = lay_out_bar(&metrics, bar(), 105, &[Item::Mark], &[], fixed);
        assert_eq!(plain[0].rect.loc.x, metrics.edge);
        assert_eq!(
            docked[0].rect.loc.x, 105,
            "the first menu must start where the notch ends, not under it"
        );
    }

    #[test]
    fn the_clock_sits_at_the_right_hand_edge_whatever_is_beside_it() {
        let metrics = Metrics::new(28, 0);
        let right = [
            Item::Status(Module::Battery),
            Item::Status(Module::Clock),
        ];
        let narrow = lay_out_bar(&metrics, bar(), 0, &[], &right, |_| 20);
        let wide = lay_out_bar(&metrics, bar(), 0, &[], &right, |_| 80);
        let clock_of = |placed: &[Placed<Item>]| {
            placed
                .iter()
                .find(|p| p.item == Item::Status(Module::Clock))
                .map(|p| p.rect.loc.x + p.rect.size.w)
                .unwrap()
        };
        assert_eq!(
            clock_of(&narrow),
            clock_of(&wide),
            "the clock's right edge must not move when the battery changes width"
        );
        assert_eq!(clock_of(&narrow), 1920 - metrics.edge);
    }

    #[test]
    fn nothing_in_the_bar_overlaps_anything_else() {
        let metrics = Metrics::new(28, 0);
        let placed = lay_out_bar(
            &metrics,
            bar(),
            0,
            &[Item::Mark, Item::App, Item::Windows],
            &Module::ORDER.map(Item::Status),
            fixed,
        );
        for (i, a) in placed.iter().enumerate() {
            for b in &placed[i + 1..] {
                assert!(
                    a.rect.intersection(b.rect).is_none(),
                    "{:?} and {:?} overlap",
                    a.item,
                    b.item
                );
            }
        }
    }

    #[test]
    fn the_status_items_are_all_there_on_a_bar_with_room_for_them() {
        // The bug this is here for: a right-hand group laid out from the
        // right edge backwards, and then dropped by the overlap check that
        // was supposed to protect it — a menu bar with no clock on it.
        let metrics = Metrics::new(28, 0);
        let right: Vec<Item> = Module::ORDER.into_iter().map(Item::Status).collect();
        let placed = lay_out_bar(&metrics, bar(), 0, &[Item::Mark, Item::App], &right, fixed);
        for module in Module::ORDER {
            assert!(
                placed.iter().any(|p| p.item == Item::Status(module)),
                "{} is missing from the bar",
                module.name()
            );
        }
        assert_eq!(placed.len(), 2 + right.len());
    }

    #[test]
    fn a_bar_too_narrow_for_everything_keeps_the_readings() {
        let metrics = Metrics::new(28, 0);
        let narrow = Rectangle::new(Point::from((0, 0)), Size::from((240, 28)));
        let right: Vec<Item> = Module::ORDER.into_iter().map(Item::Status).collect();
        let placed = lay_out_bar(
            &metrics,
            narrow,
            0,
            &[Item::Mark, Item::App, Item::Windows],
            &right,
            fixed,
        );
        assert!(
            placed.iter().any(|p| p.item == Item::Status(Module::Clock)),
            "the clock is the last thing a bar should lose"
        );
        for (i, a) in placed.iter().enumerate() {
            for b in &placed[i + 1..] {
                assert!(a.rect.intersection(b.rect).is_none(), "{a:?} over {b:?}");
            }
        }
    }

    #[test]
    fn a_point_in_the_bar_hits_the_item_drawn_there() {
        let metrics = Metrics::new(28, 0);
        let placed = lay_out_bar(
            &metrics,
            bar(),
            0,
            &[Item::Mark, Item::App],
            &[Item::Status(Module::Clock)],
            fixed,
        );
        for item in &placed {
            let middle = Point::from((
                item.rect.loc.x as f64 + item.rect.size.w as f64 / 2.0,
                item.rect.loc.y as f64 + item.rect.size.h as f64 / 2.0,
            ));
            assert_eq!(item_at(&placed, middle), Some(item.item));
        }
        // Between the left-hand group and the clock there is bar and nothing
        // else, and a click there must not activate anything.
        assert_eq!(item_at(&placed, Point::from((900.0, 14.0))), None);
    }

    #[test]
    fn the_dock_is_centred_and_grows_both_ways() {
        let metrics = Metrics::new(28, 0);
        let two = dock_rect(&metrics, screen(), 2).unwrap();
        let five = dock_rect(&metrics, screen(), 5).unwrap();
        // Within a pixel: a pill of odd width cannot sit exactly in the
        // middle of a screen of even width, and rounding it the same way
        // every time matters more than which way it rounds.
        let centre = |rect: Rectangle<i32, Logical>| rect.loc.x + rect.size.w / 2;
        assert!(
            (centre(two) - centre(five)).abs() <= 1,
            "the Dock drifted off centre: {} against {}",
            centre(two),
            centre(five)
        );
        assert!(five.size.w > two.size.w);
        assert_eq!(
            two.loc.y + two.size.h,
            1080 - metrics.dock_margin,
            "the Dock must sit its own margin off the bottom of the screen"
        );
    }

    #[test]
    fn an_empty_dock_is_not_drawn_at_all() {
        // Nothing running, nothing to show: an empty pill floating at the
        // bottom of the screen is chrome for its own sake.
        assert_eq!(dock_rect(&Metrics::new(28, 0), screen(), 0), None);
    }

    #[test]
    fn dock_tiles_are_square_evenly_spaced_and_inside_their_pill() {
        let metrics = Metrics::new(28, 0);
        let dock = dock_rect(&metrics, screen(), 3).unwrap();
        let tiles = lay_out_dock(&metrics, dock, &[1u32, 2, 3]);
        assert_eq!(tiles.len(), 3);
        for tile in &tiles {
            assert_eq!(tile.rect.size.w, tile.rect.size.h);
            assert!(
                dock.contains_rect(tile.rect),
                "a tile escaped the Dock: {:?} in {dock:?}",
                tile.rect
            );
        }
        assert_eq!(
            tiles[1].rect.loc.x - (tiles[0].rect.loc.x + metrics.tile),
            metrics.tile_gap
        );
    }
}
