//! The screen a terminal keeps: cells, a cursor, and scrollback.
//!
//! Pure. No pty, no escape parsing, no drawing — those are [`super::vt`],
//! [`super::pty`] and the painter. Everything here is "what should the
//! screen look like after this happens", which is the part of a terminal
//! that is easy to get subtly wrong and easy to test.
//!
//! # What this is not
//!
//! Not a complete VT220. It is the subset that the programs people
//! actually run need: colour, bold, the cursor, erase, insert and delete,
//! scrolling regions, and the alternate screen. Things like double-width
//! line attributes and the many flavours of national character set are
//! deliberately absent, and a terminal that does not claim them in its
//! `TERM` entry will not be asked for them.

/// A colour a cell can be.
///
/// Kept as an index where the program gave an index, rather than resolved
/// to RGB straight away: the palette is a setting, and a screen already
/// full of text has to change colour when the theme does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colour {
    /// The theme's own foreground or background, whichever this cell is.
    #[default]
    Default,
    /// One of the sixteen, 0-7 normal and 8-15 bright.
    Indexed(u8),
    /// One of the 256, for programs that ask by number.
    Palette(u8),
    Rgb(u8, u8, u8),
}

/// How a cell is drawn, beyond its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Swap foreground and background when drawing.
    pub inverse: bool,
    pub hidden: bool,
}

/// Everything about one character cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Colour,
    pub bg: Colour,
    pub style: Style,
    /// Set on the cell *after* a double-width character, which owns no
    /// glyph of its own and must not be drawn over.
    pub wide_tail: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            fg: Colour::Default,
            bg: Colour::Default,
            style: Style::default(),
            wide_tail: false,
        }
    }
}

impl Cell {
    /// A blank in the given colours. Erasing paints the current background
    /// rather than resetting to the default one, which is what makes a
    /// program that clears the screen with a colour set keep that colour.
    fn blank(bg: Colour) -> Cell {
        Cell {
            bg,
            ..Cell::default()
        }
    }

}

/// Where the cursor is, and what it would write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub row: usize,
    pub column: usize,
    pub fg: Colour,
    pub bg: Colour,
    pub style: Style,
    /// Set when the cursor has run past the last column but nothing has
    /// been written yet.
    ///
    /// A terminal does not wrap when the last column is *filled*; it wraps
    /// when the next character arrives. Without this, a line exactly as
    /// wide as the screen leaves a stray blank line after it — which is
    /// the single most visible way to get a terminal wrong.
    pub pending_wrap: bool,
}

/// Which part of the screen an erase covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erase {
    /// From the cursor to the end.
    ToEnd,
    /// From the start up to and including the cursor.
    ToStart,
    All,
}

/// The screen.
#[derive(Debug, Clone)]
pub struct Grid {
    rows: usize,
    columns: usize,
    /// `rows * columns`, row-major.
    cells: Vec<Cell>,
    pub cursor: Cursor,
    /// Lines that have scrolled off the top, newest last.
    scrollback: Vec<Vec<Cell>>,
    limit: usize,
    /// The scrolling region, as inclusive row indices.
    top: usize,
    bottom: usize,
    /// The saved cursor, for the save/restore pair.
    saved: Option<Cursor>,
    pub cursor_visible: bool,
    /// Set while the alternate screen is in use, where there is no
    /// scrollback: a full-screen program that scrolls must not fill the
    /// history with its own redraws.
    pub alternate: bool,
}

impl Grid {
    pub fn new(rows: usize, columns: usize, limit: usize) -> Grid {
        let (rows, columns) = (rows.max(1), columns.max(1));
        Grid {
            rows,
            columns,
            cells: vec![Cell::default(); rows * columns],
            cursor: Cursor::default(),
            scrollback: Vec::new(),
            limit,
            top: 0,
            bottom: rows - 1,
            saved: None,
            cursor_visible: true,
            alternate: false,
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    pub fn cell(&self, row: usize, column: usize) -> Option<&Cell> {
        if row >= self.rows || column >= self.columns {
            return None;
        }
        self.cells.get(row * self.columns + column)
    }

    /// One row of the screen.
    pub fn row(&self, row: usize) -> &[Cell] {
        let start = row.min(self.rows - 1) * self.columns;
        &self.cells[start..start + self.columns]
    }

    /// A row counted back through the scrollback: 0 is the top of the
    /// screen, -1 the line that scrolled off most recently.
    pub fn row_scrolled(&self, offset: usize, row: usize) -> &[Cell] {
        if offset == 0 {
            return self.row(row);
        }
        let from_top = self.scrollback.len().saturating_sub(offset);
        let index = from_top + row;
        match self.scrollback.get(index) {
            Some(line) => line,
            None => self.row(index - self.scrollback.len()),
        }
    }

    /// The row as text, trailing blanks removed.
    ///
    /// Only the tests read this today; copying a selection out of the
    /// terminal is what it is for, and that is not built yet.
    #[cfg(test)]
    pub fn line(&self, row: usize) -> String {
        let text: String = self
            .row(row)
            .iter()
            .filter(|cell| !cell.wide_tail)
            .map(|cell| cell.ch)
            .collect();
        text.trim_end().to_owned()
    }

    fn index(&self, row: usize, column: usize) -> usize {
        row * self.columns + column
    }

    // --- writing ----------------------------------------------------------

    /// Put a character at the cursor and move on.
    pub fn put(&mut self, ch: char, width: usize) {
        if width == 0 {
            // A combining mark: it belongs to whatever was written last.
            let (row, column) = (self.cursor.row, self.cursor.column);
            if column > 0 {
                let index = self.index(row, column - 1);
                if let Some(cell) = self.cells.get_mut(index) {
                    // Keeping only the base character is a simplification,
                    // but it is a far better one than drawing the mark as
                    // a separate cell and shifting the whole line.
                    let _ = cell;
                }
            }
            return;
        }

        if self.cursor.pending_wrap {
            self.newline();
            self.cursor.column = 0;
            self.cursor.pending_wrap = false;
        }
        // A double-width character will not straddle the edge: it moves to
        // the next line whole.
        if width == 2 && self.cursor.column + 1 >= self.columns {
            self.newline();
            self.cursor.column = 0;
        }

        let (row, column) = (self.cursor.row, self.cursor.column);
        let cell = Cell {
            ch,
            fg: self.cursor.fg,
            bg: self.cursor.bg,
            style: self.cursor.style,
            wide_tail: false,
        };
        let index = self.index(row, column);
        if let Some(slot) = self.cells.get_mut(index) {
            *slot = cell;
        }
        if width == 2 {
            let index = self.index(row, column + 1);
            if let Some(slot) = self.cells.get_mut(index) {
                *slot = Cell {
                    wide_tail: true,
                    ..cell
                };
            }
        }

        let advance = width.max(1);
        if column + advance >= self.columns {
            // Sit on the last column and remember that the next character
            // wraps. See `Cursor::pending_wrap`.
            self.cursor.column = self.columns - 1;
            self.cursor.pending_wrap = true;
        } else {
            self.cursor.column = column + advance;
        }
    }

    /// Down one line, scrolling the region if there is nowhere to go.
    pub fn newline(&mut self) {
        self.cursor.pending_wrap = false;
        if self.cursor.row == self.bottom {
            self.scroll_up(1);
        } else if self.cursor.row + 1 < self.rows {
            self.cursor.row += 1;
        }
    }

    /// Up one line, scrolling the region backwards at the top.
    pub fn reverse_newline(&mut self) {
        self.cursor.pending_wrap = false;
        if self.cursor.row == self.top {
            self.scroll_down(1);
        } else if self.cursor.row > 0 {
            self.cursor.row -= 1;
        }
    }

    pub fn carriage_return(&mut self) {
        self.cursor.column = 0;
        self.cursor.pending_wrap = false;
    }

    /// Scroll the region up, which is what happens at the bottom of the
    /// screen. Lines leaving the top of a full-height region are kept.
    pub fn scroll_up(&mut self, lines: usize) {
        let lines = lines.min(self.bottom - self.top + 1);
        let whole_screen = self.top == 0 && self.bottom == self.rows - 1;
        for _ in 0..lines {
            let row: Vec<Cell> = self.row(self.top).to_vec();
            if whole_screen && !self.alternate {
                self.push_scrollback(row);
            }
            for row in self.top..self.bottom {
                let (from, to) = (self.index(row + 1, 0), self.index(row, 0));
                for column in 0..self.columns {
                    self.cells[to + column] = self.cells[from + column];
                }
            }
            let last = self.index(self.bottom, 0);
            let blank = Cell::blank(self.cursor.bg);
            for column in 0..self.columns {
                self.cells[last + column] = blank;
            }
        }
    }

    /// Scroll the region down: blank lines appear at the top.
    pub fn scroll_down(&mut self, lines: usize) {
        let lines = lines.min(self.bottom - self.top + 1);
        for _ in 0..lines {
            for row in (self.top..self.bottom).rev() {
                let (from, to) = (self.index(row, 0), self.index(row + 1, 0));
                for column in 0..self.columns {
                    self.cells[to + column] = self.cells[from + column];
                }
            }
            let first = self.index(self.top, 0);
            let blank = Cell::blank(self.cursor.bg);
            for column in 0..self.columns {
                self.cells[first + column] = blank;
            }
        }
    }

    fn push_scrollback(&mut self, row: Vec<Cell>) {
        if self.limit == 0 {
            return;
        }
        self.scrollback.push(row);
        if self.scrollback.len() > self.limit {
            let excess = self.scrollback.len() - self.limit;
            self.scrollback.drain(0..excess);
        }
    }

    // --- moving -----------------------------------------------------------

    /// Put the cursor somewhere, clamped to the screen.
    pub fn goto(&mut self, row: usize, column: usize) {
        self.cursor.row = row.min(self.rows - 1);
        self.cursor.column = column.min(self.columns - 1);
        self.cursor.pending_wrap = false;
    }

    pub fn move_up(&mut self, lines: usize) {
        self.cursor.row = self.cursor.row.saturating_sub(lines).max(self.top.min(self.cursor.row));
        self.cursor.pending_wrap = false;
    }

    pub fn move_down(&mut self, lines: usize) {
        self.cursor.row = (self.cursor.row + lines).min(self.rows - 1);
        self.cursor.pending_wrap = false;
    }

    pub fn move_left(&mut self, columns: usize) {
        self.cursor.column = self.cursor.column.saturating_sub(columns);
        self.cursor.pending_wrap = false;
    }

    pub fn move_right(&mut self, columns: usize) {
        self.cursor.column = (self.cursor.column + columns).min(self.columns - 1);
        self.cursor.pending_wrap = false;
    }

    /// The next tab stop. Every eight columns, which is what everything
    /// assumes unless it has set its own.
    pub fn tab(&mut self) {
        let next = (self.cursor.column / 8 + 1) * 8;
        self.cursor.column = next.min(self.columns - 1);
        self.cursor.pending_wrap = false;
    }

    pub fn save_cursor(&mut self) {
        self.saved = Some(self.cursor);
    }

    pub fn restore_cursor(&mut self) {
        if let Some(saved) = self.saved {
            self.cursor = saved;
            self.cursor.row = self.cursor.row.min(self.rows - 1);
            self.cursor.column = self.cursor.column.min(self.columns - 1);
        }
    }

    /// Set the scrolling region, as inclusive zero-based rows.
    pub fn set_region(&mut self, top: usize, bottom: usize) {
        if top >= bottom || bottom >= self.rows {
            self.top = 0;
            self.bottom = self.rows - 1;
        } else {
            self.top = top;
            self.bottom = bottom;
        }
        self.goto(self.top, 0);
    }

    /// The scrolling region. Read by the tests that check it is set
    /// from the right end of a `CSI r`.
    #[cfg(test)]
    pub fn region(&self) -> (usize, usize) {
        (self.top, self.bottom)
    }

    // --- erasing ----------------------------------------------------------

    pub fn erase_line(&mut self, what: Erase) {
        let row = self.cursor.row;
        let (from, to) = match what {
            Erase::ToEnd => (self.cursor.column, self.columns),
            Erase::ToStart => (0, (self.cursor.column + 1).min(self.columns)),
            Erase::All => (0, self.columns),
        };
        let blank = Cell::blank(self.cursor.bg);
        let base = self.index(row, 0);
        for column in from..to {
            self.cells[base + column] = blank;
        }
    }

    pub fn erase_screen(&mut self, what: Erase) {
        let blank = Cell::blank(self.cursor.bg);
        match what {
            Erase::All => self.cells.fill(blank),
            Erase::ToEnd => {
                self.erase_line(Erase::ToEnd);
                let from = self.index(self.cursor.row + 1, 0).min(self.cells.len());
                self.cells[from..].fill(blank);
            }
            Erase::ToStart => {
                self.erase_line(Erase::ToStart);
                let to = self.index(self.cursor.row, 0);
                self.cells[..to].fill(blank);
            }
        }
    }

    /// Blank cells at the cursor without moving anything else.
    ///
    /// Different from both insert and delete: the line does not shift, so
    /// a program clearing a field leaves everything around it where it
    /// was. This is `ECH`.
    pub fn erase_cells(&mut self, count: usize) {
        let (row, column) = (self.cursor.row, self.cursor.column);
        let count = count.min(self.columns - column);
        let blank = Cell::blank(self.cursor.bg);
        let base = self.index(row, 0);
        for target in column..column + count {
            self.cells[base + target] = blank;
        }
    }

    /// Insert blank cells at the cursor, pushing the rest of the line right.
    pub fn insert_cells(&mut self, count: usize) {
        let (row, column) = (self.cursor.row, self.cursor.column);
        let count = count.min(self.columns - column);
        let base = self.index(row, 0);
        for target in (column + count..self.columns).rev() {
            self.cells[base + target] = self.cells[base + target - count];
        }
        let blank = Cell::blank(self.cursor.bg);
        for target in column..column + count {
            self.cells[base + target] = blank;
        }
    }

    /// Delete cells at the cursor, pulling the rest of the line left.
    pub fn delete_cells(&mut self, count: usize) {
        let (row, column) = (self.cursor.row, self.cursor.column);
        let count = count.min(self.columns - column);
        let base = self.index(row, 0);
        for target in column..self.columns - count {
            self.cells[base + target] = self.cells[base + target + count];
        }
        let blank = Cell::blank(self.cursor.bg);
        for target in self.columns - count..self.columns {
            self.cells[base + target] = blank;
        }
    }

    /// Insert blank lines at the cursor, within the scrolling region.
    pub fn insert_lines(&mut self, count: usize) {
        if self.cursor.row < self.top || self.cursor.row > self.bottom {
            return;
        }
        let was = (self.top, self.bottom);
        self.top = self.cursor.row;
        self.scroll_down(count);
        self.top = was.0;
    }

    /// Delete lines at the cursor, within the scrolling region.
    pub fn delete_lines(&mut self, count: usize) {
        if self.cursor.row < self.top || self.cursor.row > self.bottom {
            return;
        }
        let was = (self.top, self.bottom);
        self.top = self.cursor.row;
        self.scroll_up(count);
        self.top = was.0;
    }

    // --- shape ------------------------------------------------------------

    /// Resize the screen, keeping what is on it.
    ///
    /// Lines are kept against the top-left rather than reflowed. Reflowing
    /// wrapped lines properly needs a record of which line breaks were the
    /// program's and which were the terminal's, which this grid does not
    /// keep — and guessing produces worse results than not trying.
    pub fn resize(&mut self, rows: usize, columns: usize) {
        let (rows, columns) = (rows.max(1), columns.max(1));
        if rows == self.rows && columns == self.columns {
            return;
        }
        let mut cells = vec![Cell::default(); rows * columns];
        // When the screen gets shorter, keep the *bottom*: that is where
        // the prompt is, and a shell whose prompt vanished upward on every
        // resize would be unusable.
        let keep = self.rows.min(rows);
        let first = self.rows - keep;
        for row in 0..keep {
            for column in 0..self.columns.min(columns) {
                cells[row * columns + column] = self.cells[(first + row) * self.columns + column];
            }
        }
        self.cells = cells;
        self.rows = rows;
        self.columns = columns;
        self.top = 0;
        self.bottom = rows - 1;
        self.cursor.row = self.cursor.row.saturating_sub(first).min(rows - 1);
        self.cursor.column = self.cursor.column.min(columns - 1);
        self.cursor.pending_wrap = false;
        self.saved = None;
    }

    /// Wipe the screen for the alternate buffer, or on a full reset.
    pub fn reset(&mut self) {
        self.cells.fill(Cell::default());
        self.cursor = Cursor::default();
        self.top = 0;
        self.bottom = self.rows - 1;
        self.saved = None;
        self.cursor_visible = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        Grid::new(5, 10, 100)
    }

    fn write(grid: &mut Grid, text: &str) {
        for ch in text.chars() {
            grid.put(ch, 1);
        }
    }

    #[test]
    fn text_lands_where_it_was_written() {
        let mut grid = grid();
        write(&mut grid, "hello");
        assert_eq!(grid.line(0), "hello");
        assert_eq!(grid.cursor.column, 5);
        assert_eq!(grid.cursor.row, 0);
    }

    /// The single most visible way to get a terminal wrong.
    ///
    /// A terminal does not wrap when the last column is filled. It wraps
    /// when the *next* character arrives. Wrapping eagerly leaves a blank
    /// line after every line that happens to be exactly as wide as the
    /// screen — which, for a program drawing a full-width box, is every
    /// line it draws.
    #[test]
    fn a_line_exactly_as_wide_as_the_screen_does_not_leave_a_blank_one() {
        let mut grid = grid();
        write(&mut grid, "0123456789");
        assert_eq!(grid.line(0), "0123456789");
        assert_eq!(grid.cursor.row, 0, "the cursor wrapped before it had to");
        assert!(grid.cursor.pending_wrap);

        // Now the next character arrives, and only now does it wrap.
        write(&mut grid, "x");
        assert_eq!(grid.cursor.row, 1);
        assert_eq!(grid.cursor.column, 1);
        assert_eq!(grid.line(1), "x");
    }

    #[test]
    fn a_carriage_return_cancels_a_pending_wrap() {
        let mut grid = grid();
        write(&mut grid, "0123456789");
        grid.carriage_return();
        assert!(!grid.cursor.pending_wrap);
        write(&mut grid, "A");
        assert_eq!(grid.line(0), "A123456789", "the overwrite went to the wrong row");
        assert_eq!(grid.cursor.row, 0);
    }

    #[test]
    fn the_screen_scrolls_at_the_bottom_and_keeps_what_left() {
        let mut grid = grid();
        for line in 0..5 {
            write(&mut grid, &format!("line{line}"));
            grid.carriage_return();
            grid.newline();
        }
        // Five lines written on a five-row screen: the first has gone.
        assert_eq!(grid.line(0), "line1");
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(
            grid.row_scrolled(1, 0).iter().map(|c| c.ch).collect::<String>().trim_end(),
            "line0",
            "the line that scrolled off was not kept"
        );
    }

    /// Scrollback has to be bounded, or a build log eats the machine.
    #[test]
    fn scrollback_stops_at_its_limit() {
        let mut grid = Grid::new(2, 8, 4);
        for line in 0..20 {
            write(&mut grid, &format!("{line}"));
            grid.carriage_return();
            grid.newline();
        }
        assert_eq!(grid.scrollback_len(), 4, "the history grew past its limit");
        // And it kept the newest, not the oldest. "19" is still on the
        // screen — each newline scrolls the line *above* the cursor off —
        // so the most recent line in the history is "18".
        let newest = grid.row_scrolled(1, 0).iter().map(|c| c.ch).collect::<String>();
        assert_eq!(newest.trim_end(), "18");
        assert_eq!(grid.line(0), "19", "the newest line should still be on screen");
    }

    /// A full-screen program must not fill the history with its redraws.
    #[test]
    fn the_alternate_screen_keeps_no_history() {
        let mut grid = Grid::new(2, 8, 100);
        grid.alternate = true;
        for line in 0..10 {
            write(&mut grid, &format!("{line}"));
            grid.carriage_return();
            grid.newline();
        }
        assert_eq!(grid.scrollback_len(), 0);
    }

    /// Erasing paints the colour the program set, not the default one.
    /// A program that clears the screen with a blue background and gets
    /// black back has been ignored.
    #[test]
    fn erasing_paints_the_background_that_is_in_force() {
        let mut grid = grid();
        grid.cursor.bg = Colour::Indexed(4);
        grid.erase_screen(Erase::All);
        assert_eq!(grid.cell(2, 3).unwrap().bg, Colour::Indexed(4));
        assert_eq!(grid.cell(2, 3).unwrap().ch, ' ');
    }

    #[test]
    fn erase_to_end_leaves_what_came_before_the_cursor() {
        let mut grid = grid();
        write(&mut grid, "abcdef");
        grid.goto(0, 3);
        grid.erase_line(Erase::ToEnd);
        assert_eq!(grid.line(0), "abc");
    }

    #[test]
    fn erase_to_start_clears_the_cursor_cell_too() {
        let mut grid = grid();
        write(&mut grid, "abcdef");
        grid.goto(0, 2);
        grid.erase_line(Erase::ToStart);
        // a, b and c gone; d, e, f remain where they were.
        assert_eq!(grid.line(0), "   def");
    }

    #[test]
    fn inserting_cells_pushes_the_rest_of_the_line_right() {
        let mut grid = grid();
        write(&mut grid, "abcdef");
        grid.goto(0, 2);
        grid.insert_cells(2);
        assert_eq!(grid.line(0), "ab  cdef");
    }

    #[test]
    fn deleting_cells_pulls_the_rest_of_the_line_left() {
        let mut grid = grid();
        write(&mut grid, "abcdef");
        grid.goto(0, 2);
        grid.delete_cells(2);
        assert_eq!(grid.line(0), "abef");
    }

    /// Insert and delete past the end of the line must not run off it.
    #[test]
    fn inserting_or_deleting_more_than_fits_is_harmless() {
        let mut grid = grid();
        write(&mut grid, "abcdef");
        grid.goto(0, 8);
        grid.insert_cells(100);
        grid.delete_cells(100);
        assert_eq!(grid.line(0), "abcdef");
    }

    /// A scrolling region is how every pager and editor keeps a status
    /// line still while the text moves.
    #[test]
    fn a_scrolling_region_leaves_the_rest_of_the_screen_alone() {
        let mut grid = grid();
        for row in 0..5 {
            grid.goto(row, 0);
            write(&mut grid, &format!("row{row}"));
        }
        // Rows 1 to 3 scroll; rows 0 and 4 must not move.
        grid.set_region(1, 3);
        grid.goto(3, 0);
        grid.newline();
        assert_eq!(grid.line(0), "row0", "the top line moved");
        assert_eq!(grid.line(4), "row4", "the bottom line moved");
        assert_eq!(grid.line(1), "row2");
        assert_eq!(grid.line(2), "row3");
        assert_eq!(grid.line(3), "", "no blank line appeared at the bottom of the region");
    }

    /// Scrolling inside a region must not pour lines into the history:
    /// they have not left the screen.
    #[test]
    fn a_region_that_scrolls_adds_nothing_to_the_history() {
        let mut grid = grid();
        grid.set_region(1, 3);
        grid.goto(3, 0);
        for _ in 0..10 {
            grid.newline();
        }
        assert_eq!(grid.scrollback_len(), 0);
    }

    #[test]
    fn a_region_can_be_cleared_back_to_the_whole_screen() {
        let mut grid = grid();
        grid.set_region(1, 3);
        assert_eq!(grid.region(), (1, 3));
        // A nonsensical region resets it, which is what the standard says.
        grid.set_region(4, 2);
        assert_eq!(grid.region(), (0, 4));
    }

    #[test]
    fn reverse_newline_scrolls_backwards_at_the_top() {
        let mut grid = grid();
        grid.goto(0, 0);
        write(&mut grid, "first");
        grid.goto(0, 0);
        grid.reverse_newline();
        assert_eq!(grid.line(1), "first", "the screen did not move down");
        assert_eq!(grid.line(0), "");
        assert_eq!(grid.cursor.row, 0);
    }

    #[test]
    fn the_cursor_can_be_saved_and_put_back() {
        let mut grid = grid();
        grid.goto(2, 4);
        grid.cursor.fg = Colour::Indexed(2);
        grid.save_cursor();
        grid.goto(0, 0);
        grid.cursor.fg = Colour::Default;
        grid.restore_cursor();
        assert_eq!((grid.cursor.row, grid.cursor.column), (2, 4));
        assert_eq!(grid.cursor.fg, Colour::Indexed(2), "the colour was not restored");
    }

    #[test]
    fn tabs_land_every_eight_columns() {
        let mut grid = Grid::new(2, 40, 0);
        grid.tab();
        assert_eq!(grid.cursor.column, 8);
        grid.tab();
        assert_eq!(grid.cursor.column, 16);
        grid.goto(0, 9);
        grid.tab();
        assert_eq!(grid.cursor.column, 16);
    }

    #[test]
    fn a_tab_at_the_end_of_the_line_stops_there() {
        let mut grid = grid();
        grid.goto(0, 9);
        grid.tab();
        assert_eq!(grid.cursor.column, 9);
    }

    /// A double-width character owns two cells, and the second must not be
    /// drawn over: doing so prints the right half of a CJK glyph twice.
    #[test]
    fn a_wide_character_takes_two_cells() {
        let mut grid = grid();
        grid.put('世', 2);
        assert_eq!(grid.cell(0, 0).unwrap().ch, '世');
        assert!(grid.cell(0, 1).unwrap().wide_tail);
        assert_eq!(grid.cursor.column, 2);
        assert_eq!(grid.line(0), "世");
    }

    /// And it moves to the next line whole rather than being split.
    #[test]
    fn a_wide_character_does_not_straddle_the_edge() {
        let mut grid = grid();
        grid.goto(0, 9);
        grid.put('世', 2);
        assert_eq!(grid.cursor.row, 1);
        assert_eq!(grid.cell(1, 0).unwrap().ch, '世');
    }

    /// Shrinking keeps the bottom of the screen, because that is where the
    /// prompt is. Keeping the top would scroll the prompt away every time
    /// the window was made smaller.
    #[test]
    fn making_the_screen_shorter_keeps_the_prompt() {
        let mut grid = grid();
        for row in 0..5 {
            grid.goto(row, 0);
            write(&mut grid, &format!("row{row}"));
        }
        grid.goto(4, 4);
        grid.resize(3, 10);
        assert_eq!(grid.rows(), 3);
        assert_eq!(grid.line(2), "row4", "the last line was lost");
        assert_eq!(grid.line(0), "row2");
        assert_eq!(grid.cursor.row, 2, "the cursor did not follow its line");
    }

    #[test]
    fn making_the_screen_wider_keeps_the_text() {
        let mut grid = grid();
        write(&mut grid, "hello");
        grid.resize(5, 20);
        assert_eq!(grid.columns(), 20);
        assert_eq!(grid.line(0), "hello");
    }

    #[test]
    fn a_resize_clamps_the_cursor_inside_the_new_screen() {
        let mut grid = grid();
        grid.goto(4, 9);
        grid.resize(2, 4);
        assert!(grid.cursor.row < 2 && grid.cursor.column < 4);
    }

    #[test]
    fn a_zero_sized_screen_is_refused_rather_than_panicking() {
        let mut grid = Grid::new(0, 0, 10);
        assert_eq!((grid.rows(), grid.columns()), (1, 1));
        write(&mut grid, "abc");
        grid.resize(0, 0);
        assert_eq!((grid.rows(), grid.columns()), (1, 1));
    }

    #[test]
    fn insert_and_delete_lines_work_inside_the_region() {
        let mut grid = grid();
        for row in 0..5 {
            grid.goto(row, 0);
            write(&mut grid, &format!("row{row}"));
        }
        grid.goto(1, 0);
        grid.delete_lines(1);
        assert_eq!(grid.line(0), "row0", "deleting a line disturbed the one above");
        assert_eq!(grid.line(1), "row2");
        grid.goto(1, 0);
        grid.insert_lines(1);
        assert_eq!(grid.line(1), "");
        assert_eq!(grid.line(2), "row2");
    }
}
