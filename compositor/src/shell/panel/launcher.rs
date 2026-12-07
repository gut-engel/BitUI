//! Every application on the machine, in a grid.
//!
//! The index and the icons come from [`apps`](super::apps); this is where
//! they are arranged, drawn and clicked. Like the menu bar and the Dock it
//! is the compositor's own surface: it opens instantly because there is no
//! process to start, and it cannot be left on screen by something that hung.
//!
//! It is a grid of pages rather than a scrolling list, which is both what
//! the desktop it is modelled on does and the easier of the two to make
//! feel right: a page either is or is not on screen, where a scroll
//! position has momentum, rubber-banding and a scrollbar to get wrong.

use smithay::utils::{Logical, Point, Rectangle, Size};

use super::apps::{App, IconCache};
use super::backdrop::Glassware;
use super::paint::Fonts;
use crate::shell::draw::canvas::{Canvas, Corners, Rgba};

/// How the grid is proportioned. Everything is derived from the screen, so
/// the launcher fills a small display and does not become a wall of icons
/// on a large one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub columns: i32,
    pub rows: i32,
    /// The square each application gets, icon and name together.
    pub cell: Size<i32, Logical>,
    /// Where the grid starts, screen-local.
    pub origin: Point<i32, Logical>,
    pub icon: i32,
    pub text: i32,
}

impl Grid {
    /// Work out a grid for this screen.
    pub fn for_screen(screen: Size<i32, Logical>, bar_height: i32) -> Self {
        // Seven columns is what a wide screen reads comfortably; a narrow
        // one gets fewer rather than smaller icons.
        let columns = (screen.w / 220).clamp(3, 7);
        let margin_x = screen.w / 10;
        let top = bar_height + screen.h / 8;
        let bottom = screen.h / 10;
        let cell_w = (screen.w - margin_x * 2) / columns;
        let icon = (cell_w / 2).clamp(32, 96);
        let cell_h = icon + icon / 2;
        let rows = ((screen.h - top - bottom) / cell_h).clamp(1, 6);
        Self {
            columns,
            rows,
            cell: Size::from((cell_w, cell_h)),
            origin: Point::from((
                (screen.w - cell_w * columns) / 2,
                top,
            )),
            icon,
            text: (icon / 5).clamp(9, 15),
        }
    }

    pub fn per_page(&self) -> usize {
        (self.columns * self.rows).max(1) as usize
    }

    /// How many pages `count` applications need.
    pub fn pages(&self, count: usize) -> usize {
        count.div_ceil(self.per_page()).max(1)
    }

    /// Where the `index`-th cell of a page goes, screen-local.
    pub fn cell_rect(&self, index: usize) -> Rectangle<i32, Logical> {
        let index = index as i32;
        let column = index % self.columns;
        let row = index / self.columns;
        Rectangle::new(
            Point::from((
                self.origin.x + column * self.cell.w,
                self.origin.y + row * self.cell.h,
            )),
            self.cell,
        )
    }

    /// Which cell of the page a point is in, if any.
    pub fn cell_at(&self, point: Point<f64, Logical>, on_page: usize) -> Option<usize> {
        (0..on_page).find(|index| self.cell_rect(*index).to_f64().contains(point))
    }
}

/// One application as the grid draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub name: String,
    /// The icon name to look up, or `None` for a lettered tile.
    pub icon: Option<String>,
    /// Which entry in the full list this is, so a click knows what to run.
    pub index: usize,
}

/// Everything about the launcher that reaches the pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appearance {
    pub width: i32,
    pub height: i32,
    pub grid: Grid,
    pub tiles: Vec<Tile>,
    pub query: String,
    pub page: usize,
    pub pages: usize,
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
    pub on_dark: bool,
    /// The fade, in whole steps — a float would never compare equal and the
    /// surface would repaint for ever (see `shell::controls::paint::STEPS`).
    pub fade: u8,
}

/// How many steps the open animation is quantised to.
pub const STEPS: u8 = 24;

pub fn steps(progress: f32) -> u8 {
    (progress.clamp(0.0, 1.0) * STEPS as f32).round() as u8
}

fn fraction(steps_in: u8) -> f32 {
    steps_in as f32 / STEPS as f32
}

/// Paint the launcher over the whole screen.
pub fn paint(
    canvas: &mut Canvas<'_>,
    appearance: &Appearance,
    icons: &mut IconCache,
    fonts: &mut Fonts<'_>,
) {
    canvas.clear();
    let progress = fraction(appearance.fade);
    if progress <= 0.0 {
        return;
    }
    let dress = Glassware::for_appearance(appearance.on_dark);
    let screen = Rectangle::new(
        Point::from((0, 0)),
        Size::from((appearance.width, appearance.height)),
    );

    // A scrim rather than a blur: blurring the whole screen would mean
    // reading all of it back off the GPU every frame, which is megabytes a
    // frame for a background nobody is looking at. The desktop still shows
    // through, so it is plainly the same desktop underneath.
    let scrim = dress.tint.with_alpha(0.78 * progress);
    canvas.fill_rect(screen, scrim);

    // The grid rises very slightly as it fades in, which is what makes it
    // feel like it came towards you rather than simply appeared.
    let lift = ((1.0 - progress) * appearance.grid.icon as f32 * 0.20).round() as i32;
    canvas.shift_down(-lift);
    canvas.set_alpha(progress);

    paint_search(canvas, appearance, &dress, fonts);
    for (index, tile) in appearance.tiles.iter().enumerate() {
        paint_tile(canvas, appearance, &dress, index, tile, icons, fonts);
    }
    paint_pages(canvas, appearance, &dress);

    canvas.shift_down(0);
    canvas.set_alpha(1.0);
}

fn paint_search(
    canvas: &mut Canvas<'_>,
    appearance: &Appearance,
    dress: &Glassware,
    fonts: &mut Fonts<'_>,
) {
    let width = (appearance.width / 4).clamp(160, 420);
    let height = (appearance.grid.text * 2).max(22);
    let rect = Rectangle::new(
        Point::from((
            (appearance.width - width) / 2,
            (appearance.grid.origin.y - height * 2).max(8),
        )),
        Size::from((width, height)),
    );
    let face = dress.label.with_alpha(0.12);
    canvas.rounded_rect_gradient(rect, height / 2, Corners::ALL, face, face);

    let size = appearance.grid.text as f32 * 1.1;
    let Some(font) = fonts.body.as_deref_mut() else {
        return;
    };
    let baseline = rect.loc.y + (rect.size.h + font.ascent(size).round() as i32) / 2 - 1;
    // The typed query, or what to do with the field.
    let (text, colour) = if appearance.query.is_empty() {
        ("Search", dress.label.with_alpha(0.40))
    } else {
        (appearance.query.as_str(), dress.label)
    };
    let text_width = font.measure(text, size);
    font.draw(
        canvas,
        rect.loc.x + (rect.size.w - text_width) / 2,
        baseline,
        text,
        size,
        colour,
    );
}

fn paint_tile(
    canvas: &mut Canvas<'_>,
    appearance: &Appearance,
    dress: &Glassware,
    index: usize,
    tile: &Tile,
    icons: &mut IconCache,
    fonts: &mut Fonts<'_>,
) {
    let grid = appearance.grid;
    let cell = grid.cell_rect(index);
    let pressed = appearance.pressed == Some(index);
    let hovered = appearance.hovered == Some(index);

    if hovered || pressed {
        let halo = dress.label.with_alpha(if pressed { 0.18 } else { 0.10 });
        canvas.rounded_rect_gradient(
            Rectangle::new(
                Point::from((cell.loc.x + 4, cell.loc.y + 2)),
                Size::from((cell.size.w - 8, cell.size.h - 4)),
            ),
            (grid.icon / 5).max(6),
            Corners::ALL,
            halo,
            halo,
        );
    }

    // A pressed tile sinks a little, as every icon in this kind of grid
    // does: it is the only feedback between the click and the window.
    let shrink = if pressed { grid.icon / 14 } else { 0 };
    let icon_size = grid.icon - shrink * 2;
    let icon_at = Point::from((
        cell.loc.x + (cell.size.w - icon_size) / 2,
        cell.loc.y + shrink,
    ));

    let drawn = tile.icon.as_ref().and_then(|name| {
        icons.get(name, grid.icon).map(|icon| {
            (icon.size, icon.pixels.clone())
        })
    });
    match drawn {
        Some((size, pixels)) => {
            let offset = (icon_size - size) / 2;
            canvas.blend_rgba(
                icon_at.x + offset,
                icon_at.y + offset,
                size,
                size,
                &pixels,
                1.0,
            );
        }
        // Nothing installed an icon: the same lettered tile the Dock draws
        // for a window it has no icon for.
        None => {
            let face = super::paint::hue_colour(
                super::paint::hue_for(&tile.name),
                appearance.on_dark,
            );
            let rect = Rectangle::new(icon_at, Size::from((icon_size, icon_size)));
            canvas.rounded_rect_gradient(
                rect,
                (icon_size as f32 * 0.22).round() as i32,
                Corners::ALL,
                face.lighten(0.08),
                face,
            );
            if let Some(font) = fonts.strong.as_deref_mut().or(fonts.body.as_deref_mut()) {
                let letter: String = tile
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_owned());
                let size = icon_size as f32 * 0.46;
                let width = font.measure(&letter, size);
                font.draw(
                    canvas,
                    rect.loc.x + (icon_size - width) / 2,
                    rect.loc.y + (icon_size + font.ascent(size).round() as i32) / 2 - 1,
                    &letter,
                    size,
                    Rgba::hexa(0xFFFFFF, 0.92),
                );
            }
        }
    }

    // The name under it, cut short rather than wrapped: two lines of name
    // under one icon makes a grid of unequal cells.
    if let Some(font) = fonts.body.as_deref_mut() {
        let size = grid.text as f32;
        let mut name = tile.name.clone();
        let room = cell.size.w - 8;
        while font.measure(&name, size) > room && name.chars().count() > 1 {
            name.pop();
        }
        if name != tile.name {
            name.pop();
            name.push('…');
        }
        let width = font.measure(&name, size);
        font.draw(
            canvas,
            cell.loc.x + (cell.size.w - width) / 2,
            cell.loc.y + grid.icon + grid.text + 6,
            &name,
            size,
            dress.label,
        );
    }
}

/// The page dots along the bottom.
fn paint_pages(canvas: &mut Canvas<'_>, appearance: &Appearance, dress: &Glassware) {
    if appearance.pages <= 1 {
        return;
    }
    let radius = (appearance.grid.text as f32 * 0.25).max(2.0);
    let gap = radius * 4.0;
    let total = (appearance.pages as f32 - 1.0) * gap;
    let y = (appearance.grid.origin.y + appearance.grid.cell.h * appearance.grid.rows) as f32
        + radius * 6.0;
    let start = appearance.width as f32 / 2.0 - total / 2.0;
    for page in 0..appearance.pages {
        let colour = if page == appearance.page {
            dress.label
        } else {
            dress.label.with_alpha(dress.label.a * 0.30)
        };
        canvas.fill_circle(start + page as f32 * gap, y, radius, colour);
    }
}

/// The tiles for one page of a filtered list.
pub fn page_tiles(apps: &[&App], grid: &Grid, page: usize) -> Vec<Tile> {
    apps.iter()
        .enumerate()
        .skip(page * grid.per_page())
        .take(grid.per_page())
        .map(|(index, app)| Tile {
            name: app.name.clone(),
            icon: app.icon.clone(),
            index,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Size<i32, Logical> {
        Size::from((1920, 1080))
    }

    #[test]
    fn the_grid_fits_the_screen_it_is_given() {
        let grid = Grid::for_screen(screen(), 28);
        assert!(grid.columns >= 3 && grid.columns <= 7);
        assert!(grid.rows >= 1);
        let last = grid.cell_rect(grid.per_page() - 1);
        assert!(
            last.loc.y + last.size.h < 1080,
            "the last row runs off the bottom: {last:?}"
        );
        assert!(last.loc.x + last.size.w <= 1920);
        // ...and it starts below the menu bar, which is still there.
        assert!(grid.origin.y > 28);
    }

    #[test]
    fn a_narrow_screen_gets_fewer_columns_not_smaller_ones() {
        let wide = Grid::for_screen(screen(), 28);
        let narrow = Grid::for_screen(Size::from((900, 600)), 28);
        assert!(narrow.columns < wide.columns);
        assert!(narrow.icon >= 32);
    }

    #[test]
    fn every_application_lands_on_exactly_one_page() {
        let grid = Grid::for_screen(screen(), 28);
        let count = grid.per_page() * 2 + 3;
        assert_eq!(grid.pages(count), 3);
        assert_eq!(grid.pages(0), 1, "an empty launcher still has a page");
        assert_eq!(grid.pages(grid.per_page()), 1, "an exact fit is one page");
    }

    #[test]
    fn a_click_lands_on_the_tile_it_is_over() {
        let grid = Grid::for_screen(screen(), 28);
        for index in [0usize, 1, grid.columns as usize, grid.per_page() - 1] {
            let rect = grid.cell_rect(index);
            let middle = Point::from((
                rect.loc.x as f64 + rect.size.w as f64 / 2.0,
                rect.loc.y as f64 + rect.size.h as f64 / 2.0,
            ));
            assert_eq!(grid.cell_at(middle, grid.per_page()), Some(index));
        }
        // Above the grid is the search field, not a tile.
        assert_eq!(grid.cell_at(Point::from((960.0, 40.0)), grid.per_page()), None);
        // ...and a half-full page has no tile in its empty cells.
        assert_eq!(
            grid.cell_at(
                {
                    let rect = grid.cell_rect(5);
                    Point::from((rect.loc.x as f64 + 4.0, rect.loc.y as f64 + 4.0))
                },
                3
            ),
            None
        );
    }

    #[test]
    fn a_page_shows_its_own_slice_of_the_list() {
        let apps: Vec<App> = (0..40)
            .map(|i| App {
                name: format!("App {i}"),
                icon: None,
                command: "x".into(),
                terminal: false,
                id: format!("app{i}"),
                wm_class: None,
            })
            .collect();
        let refs: Vec<&App> = apps.iter().collect();
        let grid = Grid::for_screen(screen(), 28);
        let first = page_tiles(&refs, &grid, 0);
        assert_eq!(first[0].index, 0);
        assert!(first.len() <= grid.per_page());
        let second = page_tiles(&refs, &grid, 1);
        if !second.is_empty() {
            assert_eq!(second[0].index, grid.per_page());
        }
        // A page past the end is empty rather than wrapping round.
        assert!(page_tiles(&refs, &grid, 99).is_empty());
    }
}
