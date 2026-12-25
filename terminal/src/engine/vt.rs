//! Turning a byte stream into operations on a [`Grid`].
//!
//! `vte` does the lexing — it knows where an escape sequence starts and
//! ends and what its parameters are — and this decides what each one
//! means. Keeping those apart is what makes this file testable: feed it
//! bytes, look at the grid.
//!
//! Sequences that are recognised and deliberately ignored are listed with
//! a reason. Sequences that are not recognised at all are dropped
//! silently, which is what a terminal must do: a program probing for a
//! feature should see nothing, not have its probe printed on the screen.

use super::grid::{Colour, Erase, Grid};

/// What the terminal wants to send back up the pty.
///
/// A terminal is not only a screen: programs ask it questions and expect
/// answers, and one that stays silent leaves them waiting.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Replies(pub Vec<u8>);

impl Replies {
    fn push(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }
}

/// The parser and the screen it writes to.
pub struct Terminal {
    parser: vte::Parser,
    pub screen: Screen,
}

/// The grid, plus the bits of terminal state that are not the grid.
pub struct Screen {
    pub grid: Grid,
    /// The screen the program is *not* using, kept so it can go back.
    saved_grid: Option<Grid>,
    pub replies: Replies,
    pub title: Option<String>,
    /// Set by the program to say it wants the cursor keys to send
    /// application sequences rather than plain arrows.
    pub application_cursor_keys: bool,
    /// Bracketed paste: the program wants pasted text fenced off so it
    /// cannot be mistaken for typing.
    pub bracketed_paste: bool,
    /// The program is asking to be told about mouse movement.
    pub mouse_reporting: bool,
    /// Bumped whenever anything visible changes, so the painter can tell
    /// at a glance whether it has to redraw.
    pub generation: u64,
}

impl Screen {
    fn touch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

impl Terminal {
    pub fn new(rows: usize, columns: usize, scrollback: usize) -> Terminal {
        Terminal {
            parser: vte::Parser::new(),
            screen: Screen {
                grid: Grid::new(rows, columns, scrollback),
                saved_grid: None,
                replies: Replies::default(),
                title: None,
                application_cursor_keys: false,
                bracketed_paste: false,
                mouse_reporting: false,
                generation: 0,
            },
        }
    }

    /// Feed the terminal what came out of the pty.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.screen, bytes);
    }

    /// Take whatever the terminal wants to send back.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.screen.replies.0)
    }

    pub fn resize(&mut self, rows: usize, columns: usize) {
        self.screen.grid.resize(rows, columns);
        if let Some(other) = self.screen.saved_grid.as_mut() {
            other.resize(rows, columns);
        }
        self.screen.touch();
    }
}

/// How wide a character is on a terminal screen.
///
/// The full Unicode width tables are large and change with every release.
/// This covers the ranges that actually turn up — the CJK blocks and the
/// emoji — and treats everything else as one column, which is right far
/// more often than it is wrong.
pub fn width_of(ch: char) -> usize {
    let c = ch as u32;
    if ch == '\0' {
        return 0;
    }
    // Combining marks hang off the character before them.
    if (0x0300..=0x036F).contains(&c)
        || (0x1AB0..=0x1AFF).contains(&c)
        || (0x20D0..=0x20FF).contains(&c)
        || (0xFE00..=0xFE0F).contains(&c)
    {
        return 0;
    }
    let wide = (0x1100..=0x115F).contains(&c)      // Hangul Jamo
        || (0x2E80..=0xA4CF).contains(&c)          // CJK, Kangxi, Hiragana...
        || (0xAC00..=0xD7A3).contains(&c)          // Hangul syllables
        || (0xF900..=0xFAFF).contains(&c)          // CJK compatibility
        || (0xFE30..=0xFE6F).contains(&c)          // CJK forms
        || (0xFF00..=0xFF60).contains(&c)          // Fullwidth forms
        || (0xFFE0..=0xFFE6).contains(&c)
        || (0x1F300..=0x1F64F).contains(&c)        // Emoji
        || (0x1F900..=0x1F9FF).contains(&c)
        || (0x20000..=0x3FFFD).contains(&c);
    if wide {
        2
    } else {
        1
    }
}

impl vte::Perform for Screen {
    fn print(&mut self, ch: char) {
        self.grid.put(ch, width_of(ch));
        self.touch();
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            // Bell. There is no sound and there is deliberately no flash:
            // a terminal that strobes the screen is a terminal nobody
            // leaves a build running in.
            0x07 => {}
            0x08 => self.grid.move_left(1),
            0x09 => self.grid.tab(),
            // Line feed, vertical tab and form feed: all three move down.
            0x0A..=0x0C => self.grid.newline(),
            0x0D => self.grid.carriage_return(),
            _ => return,
        }
        self.touch();
    }

    fn csi_dispatch(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let private = intermediates.first() == Some(&b'?');
        // An intermediate byte changes what a final character means.
        // `CSI > 4 ; 2 m` is "set key modifier options", not SGR — and
        // reading it as SGR quietly switches on underline and dim. Only
        // `?` is understood here; anything else carrying an intermediate
        // is not ours and is dropped.
        if !intermediates.is_empty() && !private {
            return;
        }
        // The first parameter, defaulting the way the standard does: an
        // omitted count means one, an omitted position means the top left.
        let at = |index: usize, default: u16| -> usize {
            params
                .iter()
                .nth(index)
                .and_then(|group| group.first().copied())
                .filter(|value| *value != 0)
                .unwrap_or(default) as usize
        };
        let count = at(0, 1);

        match (action, private) {
            ('@', false) => self.grid.insert_cells(count),
            ('A', false) => self.grid.move_up(count),
            ('B', false) | ('e', false) => self.grid.move_down(count),
            ('C', false) | ('a', false) => self.grid.move_right(count),
            ('D', false) => self.grid.move_left(count),
            ('E', false) => {
                self.grid.move_down(count);
                self.grid.carriage_return();
            }
            ('F', false) => {
                self.grid.move_up(count);
                self.grid.carriage_return();
            }
            ('G', false) | ('`', false) => {
                let row = self.grid.cursor.row;
                self.grid.goto(row, count - 1);
            }
            ('H', false) | ('f', false) => self.grid.goto(at(0, 1) - 1, at(1, 1) - 1),
            // The erase selectors default to 0, not 1, so they are read
            // straight rather than through `at`, which treats a missing
            // or zero parameter as one.
            ('J', false) => self.grid.erase_screen(erase_mode(selector(params))),
            ('K', false) => self.grid.erase_line(erase_mode(selector(params))),
            ('L', false) => self.grid.insert_lines(count),
            ('M', false) => self.grid.delete_lines(count),
            ('P', false) => self.grid.delete_cells(count),
            ('S', false) => self.grid.scroll_up(count),
            ('T', false) => self.grid.scroll_down(count),
            ('X', false) => self.grid.erase_cells(count),
            ('d', false) => {
                let column = self.grid.cursor.column;
                self.grid.goto(count - 1, column);
            }
            ('h', false) => self.set_mode(params, true),
            ('l', false) => self.set_mode(params, false),
            ('h', true) => self.set_private_mode(params, true),
            ('l', true) => self.set_private_mode(params, false),
            ('m', false) => self.select_graphic_rendition(params),
            ('n', false) => {
                if at(0, 0) == 6 {
                    // Report the cursor position. A program that asks and
                    // is not answered waits forever.
                    let (row, column) =
                        (self.grid.cursor.row + 1, self.grid.cursor.column + 1);
                    self.replies.push(&format!("\x1b[{row};{column}R"));
                }
            }
            ('r', false) => {
                let bottom = at(1, self.grid.rows() as u16);
                self.grid.set_region(at(0, 1) - 1, bottom - 1);
            }
            ('s', false) => self.grid.save_cursor(),
            ('u', false) => self.grid.restore_cursor(),
            // Window manipulation, device attributes and the rest: not
            // answered, which reads to the program as "not supported".
            _ => return,
        }
        self.touch();
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        if !intermediates.is_empty() {
            // Character-set selection. BitUI's terminal is UTF-8 only, so
            // these are accepted and ignored rather than being printed.
            return;
        }
        match byte {
            b'7' => self.grid.save_cursor(),
            b'8' => self.grid.restore_cursor(),
            b'D' => self.grid.newline(),
            b'E' => {
                self.grid.newline();
                self.grid.carriage_return();
            }
            b'M' => self.grid.reverse_newline(),
            b'c' => {
                self.grid.reset();
                self.title = None;
            }
            _ => return,
        }
        self.touch();
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        // 0 sets both the icon name and the title, 2 the title alone.
        let Some(kind) = params.first() else { return };
        if !matches!(*kind, b"0" | b"2") {
            return;
        }
        if let Some(text) = params.get(1) {
            self.title = Some(String::from_utf8_lossy(text).into_owned());
            self.touch();
        }
    }
}

impl Screen {
    fn set_mode(&mut self, _params: &vte::Params, _on: bool) {
        // Insert mode and the rest of the ANSI modes: no program in
        // ordinary use sets them, and guessing at one is worse than
        // ignoring it.
    }

    fn set_private_mode(&mut self, params: &vte::Params, on: bool) {
        for group in params.iter() {
            let Some(mode) = group.first().copied() else {
                continue;
            };
            match mode {
                1 => self.application_cursor_keys = on,
                25 => self.grid.cursor_visible = on,
                1000 | 1002 | 1003 | 1006 => self.mouse_reporting = on,
                2004 => self.bracketed_paste = on,
                // The alternate screen, in its three spellings. 1049 also
                // saves the cursor and clears, which is what every
                // full-screen program relies on to put the shell's output
                // back exactly as it was.
                47 | 1047 | 1049 => self.switch_screen(on, mode == 1049),
                _ => {}
            }
        }
    }

    fn switch_screen(&mut self, to_alternate: bool, with_cursor: bool) {
        if to_alternate == self.grid.alternate {
            return;
        }
        if to_alternate {
            if with_cursor {
                self.grid.save_cursor();
            }
            let (rows, columns) = (self.grid.rows(), self.grid.columns());
            let mut fresh = Grid::new(rows, columns, 0);
            fresh.alternate = true;
            self.saved_grid = Some(std::mem::replace(&mut self.grid, fresh));
        } else if let Some(previous) = self.saved_grid.take() {
            self.grid = previous;
            if with_cursor {
                self.grid.restore_cursor();
            }
        }
        self.touch();
    }

    fn select_graphic_rendition(&mut self, params: &vte::Params) {
        let mut values: Vec<u16> = Vec::new();
        for group in params.iter() {
            values.extend_from_slice(group);
        }
        if values.is_empty() {
            values.push(0);
        }

        let mut index = 0;
        while index < values.len() {
            let value = values[index];
            match value {
                0 => {
                    self.grid.cursor.fg = Colour::Default;
                    self.grid.cursor.bg = Colour::Default;
                    self.grid.cursor.style = Default::default();
                }
                1 => self.grid.cursor.style.bold = true,
                2 => self.grid.cursor.style.dim = true,
                3 => self.grid.cursor.style.italic = true,
                4 => self.grid.cursor.style.underline = true,
                7 => self.grid.cursor.style.inverse = true,
                8 => self.grid.cursor.style.hidden = true,
                9 => self.grid.cursor.style.strike = true,
                21 | 22 => {
                    self.grid.cursor.style.bold = false;
                    self.grid.cursor.style.dim = false;
                }
                23 => self.grid.cursor.style.italic = false,
                24 => self.grid.cursor.style.underline = false,
                27 => self.grid.cursor.style.inverse = false,
                28 => self.grid.cursor.style.hidden = false,
                29 => self.grid.cursor.style.strike = false,
                30..=37 => self.grid.cursor.fg = Colour::Indexed(value as u8 - 30),
                39 => self.grid.cursor.fg = Colour::Default,
                40..=47 => self.grid.cursor.bg = Colour::Indexed(value as u8 - 40),
                49 => self.grid.cursor.bg = Colour::Default,
                90..=97 => self.grid.cursor.fg = Colour::Indexed(value as u8 - 90 + 8),
                100..=107 => self.grid.cursor.bg = Colour::Indexed(value as u8 - 100 + 8),
                // 38 and 48 take their colour from the parameters after
                // them: either one of 256, or three channels.
                38 | 48 => {
                    let foreground = value == 38;
                    let (colour, used) = extended_colour(&values[index + 1..]);
                    if let Some(colour) = colour {
                        if foreground {
                            self.grid.cursor.fg = colour;
                        } else {
                            self.grid.cursor.bg = colour;
                        }
                    }
                    index += used;
                }
                _ => {}
            }
            index += 1;
        }
        self.touch();
    }
}

/// Read a 256-colour or truecolour argument. Returns how many parameters
/// it consumed beyond the 38 or 48 itself.
fn extended_colour(rest: &[u16]) -> (Option<Colour>, usize) {
    match rest.first() {
        Some(5) => match rest.get(1) {
            Some(index) => (Some(Colour::Palette(*index as u8)), 2),
            None => (None, 1),
        },
        Some(2) => match (rest.get(1), rest.get(2), rest.get(3)) {
            (Some(r), Some(g), Some(b)) => (
                Some(Colour::Rgb(*r as u8, *g as u8, *b as u8)),
                4,
            ),
            _ => (None, rest.len()),
        },
        _ => (None, 0),
    }
}

/// The first parameter with 0 as its default, for the selectors where an
/// omitted parameter means "the first option" rather than "one".
fn selector(params: &vte::Params) -> usize {
    params
        .iter()
        .next()
        .and_then(|group| group.first().copied())
        .unwrap_or(0) as usize
}

fn erase_mode(value: usize) -> Erase {
    match value {
        2 | 3 => Erase::All,
        1 => Erase::ToStart,
        _ => Erase::ToEnd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal() -> Terminal {
        Terminal::new(5, 20, 100)
    }

    fn feed(term: &mut Terminal, text: &str) {
        term.feed(text.as_bytes());
    }

    #[test]
    fn plain_text_reaches_the_screen() {
        let mut term = terminal();
        feed(&mut term, "hello");
        assert_eq!(term.screen.grid.line(0), "hello");
    }

    #[test]
    fn a_newline_and_return_behave_as_a_shell_expects() {
        let mut term = terminal();
        feed(&mut term, "one\r\ntwo");
        assert_eq!(term.screen.grid.line(0), "one");
        assert_eq!(term.screen.grid.line(1), "two");
    }

    /// Positions in escape sequences count from one; the grid counts from
    /// zero. An off-by-one here puts every full-screen program one row
    /// and one column out.
    #[test]
    fn cursor_positioning_counts_from_one() {
        let mut term = terminal();
        feed(&mut term, "\x1b[3;5Hx");
        assert_eq!(term.screen.grid.cell(2, 4).unwrap().ch, 'x');
    }

    /// An omitted parameter means the top left, not row zero column zero
    /// of some other origin.
    #[test]
    fn a_bare_home_goes_to_the_top_left() {
        let mut term = terminal();
        feed(&mut term, "\x1b[5;5Hx\x1b[Hy");
        assert_eq!(term.screen.grid.cell(0, 0).unwrap().ch, 'y');
    }

    #[test]
    fn the_cursor_moves_by_the_counts_given() {
        let mut term = terminal();
        feed(&mut term, "\x1b[3;3H");
        feed(&mut term, "\x1b[A"); // up one, by default
        assert_eq!(term.screen.grid.cursor.row, 1);
        feed(&mut term, "\x1b[2B");
        assert_eq!(term.screen.grid.cursor.row, 3);
        feed(&mut term, "\x1b[4C");
        assert_eq!(term.screen.grid.cursor.column, 6);
        feed(&mut term, "\x1b[2D");
        assert_eq!(term.screen.grid.cursor.column, 4);
    }

    /// `ED` and `EL` default to 0 — erase forwards — where almost every
    /// other sequence defaults to 1. Reading them the usual way turns
    /// "clear to end of line" into "clear to start".
    #[test]
    fn the_erase_selectors_default_to_erasing_forwards() {
        let mut term = terminal();
        feed(&mut term, "abcdef\x1b[1;4H\x1b[K");
        assert_eq!(term.screen.grid.line(0), "abc", "a bare EL did not erase forwards");

        let mut term = terminal();
        feed(&mut term, "abcdef\x1b[1;4H\x1b[1K");
        assert_eq!(term.screen.grid.line(0), "    ef");
    }

    #[test]
    fn clearing_the_screen_clears_all_of_it() {
        let mut term = terminal();
        feed(&mut term, "one\r\ntwo\r\nthree\x1b[2J");
        for row in 0..5 {
            assert_eq!(term.screen.grid.line(row), "", "row {row} survived");
        }
    }

    #[test]
    fn colours_and_attributes_are_set_and_reset() {
        let mut term = terminal();
        feed(&mut term, "\x1b[1;31mred\x1b[0mplain");
        let red = term.screen.grid.cell(0, 0).unwrap();
        assert_eq!(red.fg, Colour::Indexed(1));
        assert!(red.style.bold);
        let plain = term.screen.grid.cell(0, 3).unwrap();
        assert_eq!(plain.fg, Colour::Default);
        assert!(!plain.style.bold);
    }

    #[test]
    fn bright_colours_land_in_the_upper_eight() {
        let mut term = terminal();
        feed(&mut term, "\x1b[92mx");
        assert_eq!(term.screen.grid.cell(0, 0).unwrap().fg, Colour::Indexed(10));
        feed(&mut term, "\x1b[104my");
        assert_eq!(term.screen.grid.cell(0, 1).unwrap().bg, Colour::Indexed(12));
    }

    #[test]
    fn a_256_colour_and_a_truecolour_are_both_understood() {
        let mut term = terminal();
        feed(&mut term, "\x1b[38;5;208mx");
        assert_eq!(term.screen.grid.cell(0, 0).unwrap().fg, Colour::Palette(208));
        feed(&mut term, "\x1b[48;2;10;20;30my");
        assert_eq!(term.screen.grid.cell(0, 1).unwrap().bg, Colour::Rgb(10, 20, 30));
    }

    /// Several attributes in one sequence, which is how anything with
    /// syntax highlighting writes them.
    #[test]
    fn a_run_of_attributes_in_one_sequence_all_apply() {
        let mut term = terminal();
        feed(&mut term, "\x1b[1;4;38;5;99;48;2;1;2;3mx");
        let cell = term.screen.grid.cell(0, 0).unwrap();
        assert!(cell.style.bold && cell.style.underline);
        assert_eq!(cell.fg, Colour::Palette(99));
        assert_eq!(cell.bg, Colour::Rgb(1, 2, 3));
    }

    /// Every full-screen program does this on the way in and the way out.
    /// Getting it wrong means the shell's scrollback is destroyed every
    /// time an editor is opened.
    #[test]
    fn the_alternate_screen_is_put_back_exactly_as_it_was() {
        let mut term = terminal();
        feed(&mut term, "shell output\r\nsecond line");
        feed(&mut term, "\x1b[?1049h");
        assert_eq!(term.screen.grid.line(0), "", "the alternate screen was not blank");
        feed(&mut term, "a full screen program");
        feed(&mut term, "\x1b[?1049l");
        assert_eq!(term.screen.grid.line(0), "shell output");
        assert_eq!(term.screen.grid.line(1), "second line");
    }

    #[test]
    fn the_alternate_screen_restores_the_cursor_too() {
        let mut term = terminal();
        feed(&mut term, "\x1b[4;7H");
        feed(&mut term, "\x1b[?1049h\x1b[1;1Hx\x1b[?1049l");
        assert_eq!((term.screen.grid.cursor.row, term.screen.grid.cursor.column), (3, 6));
    }

    #[test]
    fn a_scrolling_region_is_set_from_one_based_rows() {
        let mut term = terminal();
        feed(&mut term, "\x1b[2;4r");
        assert_eq!(term.screen.grid.region(), (1, 3));
        // And a bare one puts it back to the whole screen.
        feed(&mut term, "\x1b[r");
        assert_eq!(term.screen.grid.region(), (0, 4));
    }

    /// A program that asks where the cursor is and gets no answer hangs.
    #[test]
    fn a_cursor_position_request_is_answered() {
        let mut term = terminal();
        feed(&mut term, "\x1b[3;5H\x1b[6n");
        let reply = String::from_utf8(term.take_replies()).unwrap();
        assert_eq!(reply, "\x1b[3;5R");
        // And taking them empties the queue.
        assert!(term.take_replies().is_empty());
    }

    #[test]
    fn the_title_is_read_out_of_an_osc() {
        let mut term = terminal();
        feed(&mut term, "\x1b]0;my shell\x07");
        assert_eq!(term.screen.title.as_deref(), Some("my shell"));
        feed(&mut term, "\x1b]2;another\x1b\\");
        assert_eq!(term.screen.title.as_deref(), Some("another"));
    }

    #[test]
    fn the_modes_programs_actually_set_are_followed() {
        let mut term = terminal();
        feed(&mut term, "\x1b[?25l");
        assert!(!term.screen.grid.cursor_visible);
        feed(&mut term, "\x1b[?25h");
        assert!(term.screen.grid.cursor_visible);

        feed(&mut term, "\x1b[?2004h");
        assert!(term.screen.bracketed_paste);
        feed(&mut term, "\x1b[?1h");
        assert!(term.screen.application_cursor_keys);
        feed(&mut term, "\x1b[?1000h");
        assert!(term.screen.mouse_reporting);
    }

    /// A sequence this terminal does not implement must vanish, not be
    /// printed. A program probing for a feature should see nothing.
    /// ...and swallowed *whole*. `CSI > 4 ; 2 m` is not SGR, and a
    /// terminal that reads it as one turns on underline and dim for
    /// everything that follows — which is exactly what this did.
    #[test]
    fn an_unknown_sequence_is_swallowed_rather_than_printed() {
        let mut term = terminal();
        feed(&mut term, "\x1b[>4;2mok");
        assert_eq!(term.screen.grid.line(0), "ok");
        let cell = term.screen.grid.cell(0, 0).unwrap();
        assert!(
            !cell.style.underline && !cell.style.dim,
            "a private sequence was applied as if it were SGR: {:?}",
            cell.style
        );

        let mut term = terminal();
        feed(&mut term, "\x1b[?2026hok");
        assert_eq!(term.screen.grid.line(0), "ok");
    }

    /// Escape sequences arrive split across reads, because a pty hands
    /// over whatever happens to be in the buffer.
    #[test]
    fn a_sequence_split_across_two_reads_still_works() {
        let mut term = terminal();
        term.feed(b"\x1b[1;3");
        term.feed(b"1mred");
        assert_eq!(term.screen.grid.cell(0, 0).unwrap().fg, Colour::Indexed(1));
        assert!(term.screen.grid.cell(0, 0).unwrap().style.bold);
        assert_eq!(term.screen.grid.line(0), "red");
    }

    #[test]
    fn utf8_split_across_two_reads_is_not_mangled() {
        let mut term = terminal();
        let text = "héllo→".as_bytes();
        term.feed(&text[..3]);
        term.feed(&text[3..]);
        assert_eq!(term.screen.grid.line(0), "héllo→");
    }

    #[test]
    fn erase_characters_does_not_shift_the_line() {
        let mut term = terminal();
        feed(&mut term, "abcdef\x1b[1;2H\x1b[2X");
        assert_eq!(term.screen.grid.line(0), "a  def");
    }

    #[test]
    fn insert_and_delete_characters_do_shift_it() {
        let mut term = terminal();
        feed(&mut term, "abcdef\x1b[1;2H\x1b[2P");
        assert_eq!(term.screen.grid.line(0), "adef");
        let mut term = terminal();
        feed(&mut term, "abcdef\x1b[1;2H\x1b[2@");
        assert_eq!(term.screen.grid.line(0), "a  bcdef");
    }

    #[test]
    fn the_generation_only_moves_when_something_changes() {
        let mut term = terminal();
        let before = term.screen.generation;
        feed(&mut term, "x");
        assert!(term.screen.generation > before);
        let after = term.screen.generation;
        // A sequence that does nothing must not force a redraw.
        feed(&mut term, "\x1b[>99;99m");
        assert_eq!(term.screen.generation, after);
    }

    #[test]
    fn east_asian_text_is_measured_as_two_columns() {
        assert_eq!(width_of('a'), 1);
        assert_eq!(width_of('世'), 2);
        assert_eq!(width_of('界'), 2);
        assert_eq!(width_of('→'), 1);
        // A combining acute belongs to the letter before it.
        assert_eq!(width_of('\u{0301}'), 0);
    }

    #[test]
    fn a_resize_carries_both_screens_with_it() {
        let mut term = terminal();
        feed(&mut term, "\x1b[?1049h");
        term.resize(10, 40);
        assert_eq!(term.screen.grid.rows(), 10);
        feed(&mut term, "\x1b[?1049l");
        assert_eq!(term.screen.grid.rows(), 10, "the main screen was not resized");
        assert_eq!(term.screen.grid.columns(), 40);
    }

    /// A long burst of output must not be quadratic, or a build log
    /// locks the compositor up.
    #[test]
    fn a_large_burst_of_output_is_handled_promptly() {
        let mut term = Terminal::new(40, 120, 1000);
        let line = "the quick brown fox jumps over the lazy dog\r\n";
        let start = std::time::Instant::now();
        for _ in 0..5_000 {
            term.feed(line.as_bytes());
        }
        let taken = start.elapsed();
        assert!(
            taken < std::time::Duration::from_secs(3),
            "5000 lines took {taken:?}, which is far too slow"
        );
        assert_eq!(term.screen.grid.scrollback_len(), 1000);
    }
}
