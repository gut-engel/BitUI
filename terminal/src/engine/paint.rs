//! Drawing a terminal screen.
//!
//! The grid says what is on the screen; this says what it looks like. Kept
//! apart so that the colour scheme and the cell geometry can be tested
//! without a font, a window or a shell.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use bitui_draw::text::Font;
use smithay::utils::{Logical, Point, Rectangle, Size};

use super::grid::{Cell, Colour, Grid};

/// The sixteen, the default foreground and background, and the cursor.
///
/// BitUI's own scheme rather than a copy of someone else's: a little
/// desaturated, so a screen full of colour is still comfortable to read,
/// and with enough contrast between the normal and bright halves that
/// programs which use both are legible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Rgba,
    pub foreground: Rgba,
    pub cursor: Rgba,
    /// Normal 0-7 then bright 8-15.
    pub ansi: [Rgba; 16],
    /// What a selected cell is washed with.
    pub selection: Rgba,
}

impl Palette {
    pub fn dark() -> Palette {
        Palette {
            background: Rgba::new(0.071, 0.078, 0.094, 1.0),
            foreground: Rgba::new(0.871, 0.886, 0.914, 1.0),
            cursor: Rgba::new(0.400, 0.639, 1.000, 1.0),
            selection: Rgba::new(0.400, 0.639, 1.000, 0.30),
            ansi: [
                Rgba::new(0.157, 0.169, 0.196, 1.0), // black
                Rgba::new(0.937, 0.400, 0.400, 1.0), // red
                Rgba::new(0.486, 0.816, 0.502, 1.0), // green
                Rgba::new(0.918, 0.761, 0.420, 1.0), // yellow
                Rgba::new(0.427, 0.651, 0.976, 1.0), // blue
                Rgba::new(0.780, 0.580, 0.925, 1.0), // magenta
                Rgba::new(0.400, 0.788, 0.820, 1.0), // cyan
                Rgba::new(0.800, 0.816, 0.843, 1.0), // white
                Rgba::new(0.314, 0.337, 0.384, 1.0), // bright black
                Rgba::new(1.000, 0.533, 0.522, 1.0),
                Rgba::new(0.620, 0.890, 0.616, 1.0),
                Rgba::new(0.976, 0.855, 0.549, 1.0),
                Rgba::new(0.580, 0.757, 1.000, 1.0),
                Rgba::new(0.871, 0.698, 0.973, 1.0),
                Rgba::new(0.533, 0.886, 0.898, 1.0),
                Rgba::new(0.945, 0.957, 0.976, 1.0),
            ],
        }
    }

    pub fn light() -> Palette {
        Palette {
            background: Rgba::new(0.988, 0.988, 0.992, 1.0),
            foreground: Rgba::new(0.141, 0.153, 0.180, 1.0),
            cursor: Rgba::new(0.000, 0.388, 0.859, 1.0),
            selection: Rgba::new(0.000, 0.388, 0.859, 0.22),
            ansi: [
                Rgba::new(0.220, 0.235, 0.263, 1.0),
                Rgba::new(0.780, 0.173, 0.173, 1.0),
                Rgba::new(0.157, 0.525, 0.212, 1.0),
                Rgba::new(0.631, 0.459, 0.047, 1.0),
                Rgba::new(0.075, 0.392, 0.804, 1.0),
                Rgba::new(0.561, 0.275, 0.737, 1.0),
                Rgba::new(0.071, 0.502, 0.541, 1.0),
                Rgba::new(0.859, 0.871, 0.886, 1.0),
                Rgba::new(0.400, 0.424, 0.463, 1.0),
                Rgba::new(0.871, 0.263, 0.263, 1.0),
                Rgba::new(0.204, 0.616, 0.267, 1.0),
                Rgba::new(0.729, 0.549, 0.090, 1.0),
                Rgba::new(0.141, 0.478, 0.890, 1.0),
                Rgba::new(0.647, 0.361, 0.820, 1.0),
                Rgba::new(0.106, 0.592, 0.635, 1.0),
                Rgba::new(0.961, 0.969, 0.976, 1.0),
            ],
        }
    }

    pub fn for_dark(dark: bool) -> Palette {
        if dark {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    /// Turn a cell's colour into something to draw with.
    ///
    /// `foreground` says which default to use when the cell asks for the
    /// default — the one thing a palette cannot work out on its own.
    pub fn resolve(&self, colour: Colour, foreground: bool) -> Rgba {
        match colour {
            Colour::Default => {
                if foreground {
                    self.foreground
                } else {
                    self.background
                }
            }
            Colour::Indexed(index) => self.ansi[(index as usize).min(15)],
            Colour::Palette(index) => self.palette_256(index),
            Colour::Rgb(r, g, b) => {
                Rgba::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
            }
        }
    }

    /// The xterm 256-colour cube.
    ///
    /// 0-15 are the sixteen above, so a program mixing `38;5;1` and `31`
    /// gets the same red for both. 16-231 are a 6x6x6 cube and 232-255 a
    /// grey ramp.
    pub fn palette_256(&self, index: u8) -> Rgba {
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let value = index as u32 - 16;
                let level = |component: u32| -> f32 {
                    // The cube is not linear: the first step is a big one
                    // and the rest are even. These are xterm's own values.
                    match component {
                        0 => 0.0,
                        other => (55.0 + other as f32 * 40.0) / 255.0,
                    }
                };
                Rgba::new(
                    level(value / 36),
                    level((value / 6) % 6),
                    level(value % 6),
                    1.0,
                )
            }
            _ => {
                let step = (index as u32 - 232) * 10 + 8;
                let grey = step as f32 / 255.0;
                Rgba::new(grey, grey, grey, 1.0)
            }
        }
    }
}

/// How big a cell is, and where the text sits in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub cell_width: i32,
    pub cell_height: i32,
    /// Distance from the top of the cell to the text baseline.
    pub baseline: i32,
    pub font_size: f32,
    /// Space left around the whole screen.
    pub padding: i32,
}

impl Metrics {
    /// Measure a font. `M` is used for the width because every fixed-pitch
    /// face gives it the full advance.
    pub fn measure(font: &mut Font, size: f32) -> Metrics {
        let width = font.measure("M", size).max(1);
        let ascent = font.ascent(size);
        // A little leading, or lines of text touch.
        let height = (size * 1.32).round().max(ascent + 2.0) as i32;
        let ascent = ascent.round() as i32;
        Metrics {
            cell_width: width,
            cell_height: height,
            // The text sits on a baseline with the leading split evenly
            // above and below it, so a line of capitals is centred in its
            // row rather than riding along the top of it.
            baseline: ascent + ((height - ascent) / 2).max(0),
            font_size: size,
            padding: 10,
        }
    }

    /// How many rows and columns fit in a window of this size.
    ///
    /// At least one of each: a terminal with no cells cannot be drawn, and
    /// a window can always be dragged smaller than a character.
    pub fn fit(&self, within: Size<i32, Logical>) -> (usize, usize) {
        let usable_w = (within.w - self.padding * 2).max(0);
        let usable_h = (within.h - self.padding * 2).max(0);
        let columns = (usable_w / self.cell_width.max(1)).max(1);
        let rows = (usable_h / self.cell_height.max(1)).max(1);
        (rows as usize, columns as usize)
    }

    /// How big a window has to be to hold this many rows and columns.
    ///
    /// The inverse of [`Metrics::fit`], so that a terminal can ask for
    /// the 80x24 every shell and every program assumes rather than
    /// opening at whatever the minimum happens to be.
    pub fn size_for(&self, rows: usize, columns: usize) -> Size<i32, Logical> {
        Size::from((
            columns as i32 * self.cell_width + self.padding * 2,
            rows as i32 * self.cell_height + self.padding * 2,
        ))
    }

    /// Where a cell sits, relative to the terminal's own top-left.
    pub fn cell_rect(&self, row: usize, column: usize) -> Rectangle<i32, Logical> {
        Rectangle::new(
            Point::from((
                self.padding + column as i32 * self.cell_width,
                self.padding + row as i32 * self.cell_height,
            )),
            Size::from((self.cell_width, self.cell_height)),
        )
    }

    /// Which cell a point is in. `None` outside the grid.
    pub fn cell_at(
        &self,
        point: Point<f64, Logical>,
        rows: usize,
        columns: usize,
    ) -> Option<(usize, usize)> {
        let x = point.x - self.padding as f64;
        let y = point.y - self.padding as f64;
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let column = (x as i32 / self.cell_width.max(1)) as usize;
        let row = (y as i32 / self.cell_height.max(1)) as usize;
        (row < rows && column < columns).then_some((row, column))
    }
}

/// What a cell is actually drawn in, once inverse and dim are applied.
pub fn colours_of(cell: &Cell, palette: &Palette) -> (Rgba, Rgba) {
    let mut fg = palette.resolve(cell.fg, true);
    let mut bg = palette.resolve(cell.bg, false);
    if cell.style.inverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.style.dim {
        fg = fg.mix(bg, 0.45);
    }
    if cell.style.hidden {
        fg = bg;
    }
    (fg, bg)
}

/// Draw a terminal screen.
///
/// `origin` is where the screen's own top-left sits on the canvas, so the
/// window chrome can reserve a strip above it without this function
/// having to know what a title bar is. `scroll` is how far back through
/// the history to look, in lines.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    canvas: &mut Canvas<'_>,
    grid: &Grid,
    palette: &Palette,
    metrics: &Metrics,
    font: &mut Font,
    origin: Point<i32, Logical>,
    size: Size<i32, Logical>,
    radius: i32,
    scroll: usize,
    focused: bool,
) {
    let cell_rect = |row: usize, column: usize| -> Rectangle<i32, Logical> {
        let rect = metrics.cell_rect(row, column);
        Rectangle::new(rect.loc + origin, rect.size)
    };
    let whole = Rectangle::new(origin, size);
    // The radius has to match the window's. Filling this square inside a
    // rounded window paints four hard corners back over the rounded ones,
    // which is exactly what it used to do.
    canvas.rounded_rect_gradient(
        whole,
        radius,
        Corners::ALL,
        palette.background,
        palette.background,
    );

    let rows = grid.rows();
    for row in 0..rows {
        let line = grid.row_scrolled(scroll, row);
        // Backgrounds first, as runs: a row of one colour is one
        // rectangle rather than eighty.
        let mut run_start = 0usize;
        for column in 0..=line.len() {
            let here = line.get(column).map(|cell| colours_of(cell, palette).1);
            let previous = line.get(run_start).map(|cell| colours_of(cell, palette).1);
            let ends = column == line.len() || here != previous;
            if ends && column > run_start {
                if let Some(colour) = previous {
                    if colour != palette.background {
                        let from = cell_rect(row, run_start);
                        let width = (column - run_start) as i32 * metrics.cell_width;
                        let rect = Rectangle::new(
                            from.loc,
                            Size::from((width, metrics.cell_height)),
                        );
                        canvas.rounded_rect_gradient(rect, 0, Corners::ALL, colour, colour);
                    }
                }
                run_start = column;
            }
        }

        // Then the glyphs.
        for (column, cell) in line.iter().enumerate() {
            if cell.wide_tail || cell.ch == ' ' {
                continue;
            }
            let (fg, _) = colours_of(cell, palette);
            let rect = cell_rect(row, column);
            let mut text = [0u8; 4];
            let text = cell.ch.encode_utf8(&mut text);
            font.draw(
                canvas,
                rect.loc.x,
                rect.loc.y + metrics.baseline,
                text,
                metrics.font_size,
                fg,
            );
            if cell.style.underline {
                let y = rect.loc.y + metrics.baseline + 2;
                let line = Rectangle::new(
                    Point::from((rect.loc.x, y)),
                    Size::from((metrics.cell_width, 1)),
                );
                canvas.rounded_rect_gradient(line, 0, Corners::ALL, fg, fg);
            }
            if cell.style.strike {
                let y = rect.loc.y + metrics.baseline - (metrics.font_size * 0.30) as i32;
                let line = Rectangle::new(
                    Point::from((rect.loc.x, y)),
                    Size::from((metrics.cell_width, 1)),
                );
                canvas.rounded_rect_gradient(line, 0, Corners::ALL, fg, fg);
            }
        }
    }

    // The cursor, last, and only on the live screen: scrolled back into
    // the history there is nothing for it to point at.
    if grid.cursor_visible && scroll == 0 {
        let rect = cell_rect(grid.cursor.row, grid.cursor.column);
        if focused {
            canvas.rounded_rect_gradient(rect, 1, Corners::ALL, palette.cursor, palette.cursor);
            // The character under a filled cursor is redrawn in the
            // background colour, or it disappears.
            if let Some(cell) = grid.cell(grid.cursor.row, grid.cursor.column) {
                if cell.ch != ' ' {
                    let mut text = [0u8; 4];
                    let text = cell.ch.encode_utf8(&mut text);
                    font.draw(
                        canvas,
                        rect.loc.x,
                        rect.loc.y + metrics.baseline,
                        text,
                        metrics.font_size,
                        palette.background,
                    );
                }
            }
        } else {
            // Unfocused terminals show an outline, the way every terminal
            // does: it says "typing will not go here".
            canvas.rounded_rect_stroke(rect, 1, Corners::ALL, 1.0, palette.cursor);
        }
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics {
            cell_width: 9,
            cell_height: 19,
            baseline: 14,
            font_size: 14.0,
            padding: 10,
        }
    }

    /// A window built to hold 80x24 must actually hold 80x24. Off by one
    /// here is a shell that thinks it has a column it cannot draw in.
    #[test]
    fn asking_for_a_size_and_measuring_it_back_agree() {
        let m = metrics();
        for (rows, columns) in [(24, 80), (10, 40), (60, 200), (1, 1)] {
            let size = m.size_for(rows, columns);
            assert_eq!(
                m.fit(size),
                (rows, columns),
                "{rows}x{columns} did not survive the round trip"
            );
        }
    }

    /// And a window a little larger still holds at least as much: the
    /// round trip must not be a knife edge.
    #[test]
    fn a_slightly_larger_window_holds_at_least_as_much() {
        let m = metrics();
        let size = m.size_for(24, 80);
        let bigger = Size::from((size.w + 5, size.h + 5));
        let (rows, columns) = m.fit(bigger);
        assert!(rows >= 24 && columns >= 80, "got {rows}x{columns}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::vt::Terminal;

    #[test]
    fn the_256_colour_cube_matches_xterms() {
        let palette = Palette::dark();
        // The first sixteen are the sixteen, so `38;5;1` and `31` agree.
        assert_eq!(palette.palette_256(1), palette.ansi[1]);
        assert_eq!(palette.palette_256(9), palette.ansi[9]);

        // 16 is the black corner of the cube and 231 the white one.
        let black = palette.palette_256(16);
        assert!(black.r < 0.01 && black.g < 0.01 && black.b < 0.01);
        let white = palette.palette_256(231);
        assert!(white.r > 0.99 && white.g > 0.99 && white.b > 0.99);

        // 196 is the cube's pure red: 5,0,0.
        let red = palette.palette_256(196);
        assert!(red.r > 0.99 && red.g < 0.01 && red.b < 0.01, "196 came out {red:?}");

        // The grey ramp climbs without ever reaching either end.
        let first = palette.palette_256(232);
        let last = palette.palette_256(255);
        assert!(first.r > 0.0 && first.r < 0.1);
        assert!(last.r > 0.9 && last.r < 1.0);
        assert!(last.r > first.r);
    }

    /// The default colours depend on which side of the cell they are.
    #[test]
    fn the_default_colour_means_foreground_or_background_as_asked() {
        let palette = Palette::dark();
        assert_eq!(palette.resolve(Colour::Default, true), palette.foreground);
        assert_eq!(palette.resolve(Colour::Default, false), palette.background);
    }

    #[test]
    fn an_out_of_range_index_does_not_panic() {
        let palette = Palette::dark();
        assert_eq!(palette.resolve(Colour::Indexed(200), true), palette.ansi[15]);
    }

    /// Inverse swaps the two, which is how a shell draws a selected
    /// completion. Getting it wrong makes the text invisible.
    #[test]
    fn inverse_swaps_the_two_colours() {
        let palette = Palette::dark();
        let mut cell = Cell {
            fg: Colour::Indexed(1),
            bg: Colour::Indexed(4),
            ..Cell::default()
        };
        let (fg, bg) = colours_of(&cell, &palette);
        assert_eq!(fg, palette.ansi[1]);
        assert_eq!(bg, palette.ansi[4]);

        cell.style.inverse = true;
        let (fg, bg) = colours_of(&cell, &palette);
        assert_eq!(fg, palette.ansi[4]);
        assert_eq!(bg, palette.ansi[1]);
    }

    #[test]
    fn hidden_text_is_drawn_in_its_own_background() {
        let palette = Palette::dark();
        let cell = Cell {
            fg: Colour::Indexed(1),
            style: super::super::grid::Style { hidden: true, ..Default::default() },
            ..Cell::default()
        };
        let (fg, bg) = colours_of(&cell, &palette);
        assert_eq!(fg, bg, "hidden text was still legible");
    }

    fn metrics() -> Metrics {
        Metrics {
            cell_width: 9,
            cell_height: 19,
            baseline: 14,
            font_size: 14.0,
            padding: 10,
        }
    }

    /// The window size the shell is told about has to match the cells
    /// actually drawn, or everything a full-screen program draws is the
    /// wrong size.
    #[test]
    fn the_cells_that_fit_account_for_the_padding() {
        let m = metrics();
        let (rows, columns) = m.fit(Size::from((200, 200)));
        assert_eq!(columns, (200 - 20) / 9);
        assert_eq!(rows, (200 - 20) / 19);
    }

    /// A window can always be dragged smaller than one character, and a
    /// terminal of zero columns cannot be drawn or reported.
    #[test]
    fn a_window_too_small_for_a_character_still_has_one_cell() {
        let m = metrics();
        assert_eq!(m.fit(Size::from((0, 0))), (1, 1));
        assert_eq!(m.fit(Size::from((5, 5))), (1, 1));
        // Smaller than the padding, so the usable area is negative before
        // it is clamped. A negative `Size` cannot be built at all —
        // smithay panics on one — so that case is the type's problem and
        // not this function's.
        assert_eq!(m.fit(Size::from((1, 1))), (1, 1));
    }

    #[test]
    fn a_cell_is_where_the_hit_test_says_it_is() {
        let m = metrics();
        for (row, column) in [(0usize, 0usize), (3, 7), (12, 40)] {
            let rect = m.cell_rect(row, column);
            // The middle of the drawn cell must hit that same cell.
            let middle = Point::from((
                rect.loc.x as f64 + rect.size.w as f64 / 2.0,
                rect.loc.y as f64 + rect.size.h as f64 / 2.0,
            ));
            assert_eq!(m.cell_at(middle, 50, 100), Some((row, column)));
        }
    }

    #[test]
    fn a_point_in_the_padding_is_not_in_any_cell() {
        let m = metrics();
        assert_eq!(m.cell_at(Point::from((2.0, 2.0)), 10, 10), None);
        // And neither is one past the last row.
        assert_eq!(m.cell_at(Point::from((11.0, 1000.0)), 10, 10), None);
    }

    /// Renders a screen with colour and attributes on it, for a person to
    /// look at.
    #[test]
    fn a_terminal_screen_renders_for_review() {
        let Some(mut font) = bitui_draw::text::Font::discover_mono(None) else {
            eprintln!("no font; skipping the review render");
            return;
        };
        let metrics = Metrics::measure(&mut font, 15.0);
        let (rows, columns) = (14usize, 64usize);
        let mut term = Terminal::new(rows, columns, 100);

        term.feed(b"\x1b[1;32msimon@bitui\x1b[0m:\x1b[1;34m~/devel/BitUI\x1b[0m$ cargo test\r\n");
        term.feed(b"\x1b[2m   Compiling\x1b[0m bitui-compositor v0.1.0\r\n");
        term.feed(b"\x1b[1;32m    Finished\x1b[0m test profile in 3.21s\r\n\r\n");
        term.feed(b"running 486 tests\r\n");
        term.feed(b"test term::grid::a_line_exactly_as_wide_as_the_screen ... \x1b[32mok\x1b[0m\r\n");
        term.feed(b"test term::vt::the_alternate_screen_is_put_back ... \x1b[32mok\x1b[0m\r\n");
        term.feed(b"test term::pty::a_shell_starts_and_answers ... \x1b[32mok\x1b[0m\r\n");
        term.feed(b"\r\n\x1b[1mthe 256-colour cube:\x1b[0m\r\n");
        for index in 0..32u8 {
            term.feed(format!("\x1b[48;5;{}m  \x1b[0m", 16 + index).as_bytes());
        }
        term.feed(b"\r\n");
        term.feed(b"\x1b[4munderlined\x1b[0m \x1b[7minverse\x1b[0m \x1b[2mdim\x1b[0m \x1b[3mitalic\x1b[0m\r\n");
        term.feed(b"\x1b[38;2;255;120;0mtruecolour orange\x1b[0m and \x1b[35mmagenta\x1b[0m\r\n");
        term.feed(b"$ ");

        let width = metrics.padding * 2 + columns as i32 * metrics.cell_width;
        let height = metrics.padding * 2 + rows as i32 * metrics.cell_height;
        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            paint(
                &mut canvas,
                &term.screen.grid,
                &Palette::dark(),
                &metrics,
                &mut font,
                Point::from((0, 0)),
                Size::from((width, height)),
                0,
                0,
                true,
            );
        }
        bitui_draw::canvas::dump_reference_image("terminal", &data, width, height);
    }

    /// The painter must not fall over on an empty or tiny screen.
    #[test]
    fn painting_a_tiny_screen_is_harmless() {
        let Some(mut font) = bitui_draw::text::Font::discover_mono(None) else {
            return;
        };
        let metrics = Metrics::measure(&mut font, 12.0);
        let grid = Grid::new(1, 1, 0);
        let (width, height) = (24, 24);
        let mut data = vec![0u8; (width * height * 4) as usize];
        let mut canvas = Canvas::new(&mut data, width, height).unwrap();
        paint(
            &mut canvas,
            &grid,
            &Palette::light(),
            &metrics,
            &mut font,
            Point::from((0, 0)),
            Size::from((width, height)),
            0,
            0,
            false,
        );
    }
}
