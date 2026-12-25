//! Turning a key press into the bytes a terminal sends.
//!
//! Pure, and worth being pure: this is a lookup table with a dozen rules
//! in it, every one of which is invisible until the day a key does
//! nothing. Testing it needs no pty and no window.

use xkbcommon::xkb::keysyms;

/// The modifier keys, as this layer cares about them.
///
/// Its own type rather than the toolkit's, so the whole of this file can
/// be tested without a Wayland connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

/// What the shell should receive for a key press, if anything.
pub fn bytes_for(
    keysym: u32,
    text: Option<char>,
    modifiers: &Mods,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let ctrl = modifiers.ctrl;
    let alt = modifiers.alt;

    // The cursor keys have two spellings. A program that has asked for
    // application mode and is sent the normal ones gets arrow keys that
    // do nothing — which is most of what "the arrows don't work in my
    // editor" turns out to be.
    let cursor = |letter: char| -> Option<Vec<u8>> {
        let lead = if application_cursor { 'O' } else { '[' };
        Some(format!("\x1b{lead}{letter}").into_bytes())
    };
    // With a modifier held they take a parameter instead, always in the
    // bracket form.
    let modified_cursor = |letter: char| -> Option<Vec<u8>> {
        let code = modifier_code(modifiers);
        if code == 1 {
            return cursor(letter);
        }
        Some(format!("\x1b[1;{code}{letter}").into_bytes())
    };

    let plain = match keysym {
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(vec![b'\r']),
        keysyms::KEY_BackSpace => {
            // DEL, not backspace. Every Unix terminal has sent 0x7f here
            // for decades, and sending 0x08 instead breaks line editing
            // in every shell.
            Some(vec![0x7f])
        }
        keysyms::KEY_Tab => Some(vec![b'\t']),
        keysyms::KEY_ISO_Left_Tab => Some(b"\x1b[Z".to_vec()),
        keysyms::KEY_Escape => Some(vec![0x1b]),
        keysyms::KEY_Up => return modified_cursor('A'),
        keysyms::KEY_Down => return modified_cursor('B'),
        keysyms::KEY_Right => return modified_cursor('C'),
        keysyms::KEY_Left => return modified_cursor('D'),
        keysyms::KEY_Home => Some(b"\x1b[H".to_vec()),
        keysyms::KEY_End => Some(b"\x1b[F".to_vec()),
        keysyms::KEY_Insert => Some(b"\x1b[2~".to_vec()),
        keysyms::KEY_Delete => Some(b"\x1b[3~".to_vec()),
        keysyms::KEY_Page_Up => Some(b"\x1b[5~".to_vec()),
        keysyms::KEY_Page_Down => Some(b"\x1b[6~".to_vec()),
        keysyms::KEY_F1 => Some(b"\x1bOP".to_vec()),
        keysyms::KEY_F2 => Some(b"\x1bOQ".to_vec()),
        keysyms::KEY_F3 => Some(b"\x1bOR".to_vec()),
        keysyms::KEY_F4 => Some(b"\x1bOS".to_vec()),
        keysyms::KEY_F5 => Some(b"\x1b[15~".to_vec()),
        keysyms::KEY_F6 => Some(b"\x1b[17~".to_vec()),
        keysyms::KEY_F7 => Some(b"\x1b[18~".to_vec()),
        keysyms::KEY_F8 => Some(b"\x1b[19~".to_vec()),
        keysyms::KEY_F9 => Some(b"\x1b[20~".to_vec()),
        keysyms::KEY_F10 => Some(b"\x1b[21~".to_vec()),
        keysyms::KEY_F11 => Some(b"\x1b[23~".to_vec()),
        keysyms::KEY_F12 => Some(b"\x1b[24~".to_vec()),
        _ => None,
    };
    if let Some(bytes) = plain {
        // Alt sends the sequence with an escape in front of it.
        return Some(if alt { with_escape(bytes) } else { bytes });
    }

    let character = text?;

    // Control characters. Ctrl-A is 1, and the run continues to Ctrl-Z;
    // the handful after it are the ones a shell actually uses.
    if ctrl {
        let byte = match character {
            'a'..='z' => Some(character as u8 - b'a' + 1),
            'A'..='Z' => Some(character as u8 - b'A' + 1),
            '@' | ' ' => Some(0),
            '[' => Some(0x1b),
            '\\' => Some(0x1c),
            ']' => Some(0x1d),
            '^' => Some(0x1e),
            '_' | '?' => Some(0x1f),
            _ => None,
        };
        if let Some(byte) = byte {
            let bytes = vec![byte];
            return Some(if alt { with_escape(bytes) } else { bytes });
        }
    }

    if character.is_control() {
        return None;
    }
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4];
    bytes.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
    Some(if alt { with_escape(bytes) } else { bytes })
}

fn with_escape(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.insert(0, 0x1b);
    bytes
}

/// The parameter a modified cursor key carries: 1 plus a bitfield.
fn modifier_code(modifiers: &Mods) -> u8 {
    let mut code = 1;
    if modifiers.shift {
        code += 1;
    }
    if modifiers.alt {
        code += 2;
    }
    if modifiers.ctrl {
        code += 4;
    }
    if modifiers.logo {
        code += 8;
    }
    code
}


#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Mods {
        Mods::default()
    }

    fn ctrl() -> Mods {
        Mods {
            ctrl: true,
            ..Default::default()
        }
    }

    fn alt() -> Mods {
        Mods {
            alt: true,
            ..Default::default()
        }
    }

    #[test]
    fn ordinary_letters_go_through_as_themselves() {
        assert_eq!(bytes_for(0, Some('a'), &none(), false), Some(b"a".to_vec()));
        assert_eq!(bytes_for(0, Some('Z'), &none(), false), Some(b"Z".to_vec()));
        assert_eq!(bytes_for(0, Some('é'), &none(), false), Some("é".as_bytes().to_vec()));
    }

    /// Backspace sends DEL, not 0x08. Every Unix shell's line editing
    /// depends on it, and sending the other one breaks all of them.
    #[test]
    fn backspace_sends_delete() {
        assert_eq!(
            bytes_for(keysyms::KEY_BackSpace, None, &none(), false),
            Some(vec![0x7f])
        );
    }

    #[test]
    fn return_sends_a_carriage_return() {
        assert_eq!(
            bytes_for(keysyms::KEY_Return, None, &none(), false),
            Some(vec![b'\r'])
        );
    }

    /// Ctrl-C is what stops a runaway program. If nothing else in this
    /// file works, this must.
    #[test]
    fn control_c_sends_an_interrupt() {
        assert_eq!(bytes_for(0, Some('c'), &ctrl(), false), Some(vec![3]));
        assert_eq!(bytes_for(0, Some('C'), &ctrl(), false), Some(vec![3]));
    }

    #[test]
    fn the_other_control_keys_a_shell_uses_all_work() {
        assert_eq!(bytes_for(0, Some('a'), &ctrl(), false), Some(vec![1]));
        assert_eq!(bytes_for(0, Some('d'), &ctrl(), false), Some(vec![4]));
        assert_eq!(bytes_for(0, Some('l'), &ctrl(), false), Some(vec![12]));
        assert_eq!(bytes_for(0, Some('u'), &ctrl(), false), Some(vec![21]));
        assert_eq!(bytes_for(0, Some('z'), &ctrl(), false), Some(vec![26]));
        assert_eq!(bytes_for(0, Some(' '), &ctrl(), false), Some(vec![0]));
        assert_eq!(bytes_for(0, Some('['), &ctrl(), false), Some(vec![0x1b]));
    }

    /// The two spellings of the arrow keys. A program in application mode
    /// that is sent the normal ones sees arrows that do nothing.
    #[test]
    fn the_arrows_have_two_spellings_and_both_are_sent_correctly() {
        assert_eq!(
            bytes_for(keysyms::KEY_Up, None, &none(), false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            bytes_for(keysyms::KEY_Up, None, &none(), true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            bytes_for(keysyms::KEY_Left, None, &none(), false),
            Some(b"\x1b[D".to_vec())
        );
    }

    /// Ctrl-Left and friends: how a shell is told to move a word at a
    /// time. They take a parameter instead of the application form.
    #[test]
    fn a_modified_arrow_carries_its_modifier() {
        assert_eq!(
            bytes_for(keysyms::KEY_Left, None, &ctrl(), false),
            Some(b"\x1b[1;5D".to_vec())
        );
        let shift = Mods { shift: true, ..Default::default() };
        assert_eq!(
            bytes_for(keysyms::KEY_Right, None, &shift, false),
            Some(b"\x1b[1;2C".to_vec())
        );
        // Even in application mode, a modified arrow uses the bracket
        // form: that is what the parameter belongs to.
        assert_eq!(
            bytes_for(keysyms::KEY_Up, None, &ctrl(), true),
            Some(b"\x1b[1;5A".to_vec())
        );
    }

    #[test]
    fn alt_puts_an_escape_in_front() {
        assert_eq!(bytes_for(0, Some('f'), &alt(), false), Some(b"\x1bf".to_vec()));
        assert_eq!(
            bytes_for(keysyms::KEY_BackSpace, None, &alt(), false),
            Some(vec![0x1b, 0x7f])
        );
    }

    #[test]
    fn the_navigation_and_function_keys_send_what_terminfo_expects() {
        let cases: [(u32, &[u8]); 7] = [
            (keysyms::KEY_Home, b"\x1b[H"),
            (keysyms::KEY_End, b"\x1b[F"),
            (keysyms::KEY_Delete, b"\x1b[3~"),
            (keysyms::KEY_Page_Up, b"\x1b[5~"),
            (keysyms::KEY_Page_Down, b"\x1b[6~"),
            (keysyms::KEY_F1, b"\x1bOP"),
            (keysyms::KEY_F5, b"\x1b[15~"),
        ];
        for (keysym, expected) in cases {
            assert_eq!(
                bytes_for(keysym, None, &none(), false).as_deref(),
                Some(expected),
                "keysym {keysym:#x} sent the wrong thing"
            );
        }
    }

    #[test]
    fn shift_tab_is_its_own_sequence() {
        assert_eq!(
            bytes_for(keysyms::KEY_ISO_Left_Tab, None, &none(), false),
            Some(b"\x1b[Z".to_vec())
        );
    }

    /// A modifier on its own produces no text and must send nothing: a
    /// terminal that emits a byte when Shift is pressed is unusable.
    #[test]
    fn a_key_with_nothing_to_send_sends_nothing() {
        assert_eq!(bytes_for(keysyms::KEY_Shift_L, None, &none(), false), None);
        assert_eq!(bytes_for(keysyms::KEY_Control_L, None, &ctrl(), false), None);
        assert_eq!(bytes_for(0, None, &none(), false), None);
    }


}
