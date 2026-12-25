//! Adding a shortcut: capturing keys, and naming what they start.

use std::path::PathBuf;

use crate::model::{Shortcut, ShortcutAction};

/// Which field of the draft is taking keystrokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Nothing,
    /// Waiting for the key combination to assign.
    Keys,
    /// Typing a shell command.
    Command,
}

/// A shortcut being put together.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    /// The combination, once something has been pressed.
    pub keys: Option<String>,
    /// Which application, as an index into the catalogue's list. One
    /// past the end means "a command I will type".
    pub target: usize,
    pub command: String,
    pub focus: Focus,
    /// Why the draft cannot be added yet, if it cannot.
    pub problem: Option<String>,
}

impl Default for Draft {
    fn default() -> Self {
        Draft {
            keys: None,
            target: 0,
            command: String::new(),
            // Opening the form starts listening straight away: the first
            // thing it asks for is a key combination, and making a
            // person click the field before pressing the keys is a step
            // that exists only because the program could not be
            // bothered to assume the obvious.
            focus: Focus::Keys,
            problem: None,
        }
    }
}

impl Draft {
    /// Whether `target` means a typed command rather than an entry.
    pub fn is_command(&self, apps: usize) -> bool {
        self.target >= apps
    }

    /// The shortcut this draft describes, if it describes one.
    pub fn build(&self, apps: &[(String, String)]) -> Option<Shortcut> {
        let keys = self.keys.clone()?;
        let action = if self.is_command(apps.len()) {
            let command = self.command.trim();
            if command.is_empty() {
                return None;
            }
            ShortcutAction::Spawn(command.to_owned())
        } else {
            ShortcutAction::Launch(apps.get(self.target)?.0.clone())
        };
        Some(Shortcut { keys, action })
    }
}

/// Keys that may not be taken over, because taking them over leaves no
/// way back.
///
/// Escape closes the form, and a shortcut of plain Escape would be
/// unremovable from a keyboard. The rest are not refused: BitUI lets a
/// person rebind Super+Q if they want to, because it is their desktop,
/// and Settings shows what is bound so the mistake is visible.
pub fn is_refused(keys: &str) -> bool {
    matches!(keys, "Escape" | "Return" | "Tab" | "space")
}

/// A combination that a bare key, with no modifier, would make. Such a
/// shortcut swallows that key everywhere, including inside a text
/// editor, so it is worth saying so rather than silently accepting it.
pub fn is_bare(keys: &str) -> bool {
    !keys.contains('+')
}

/// Whether `keys` is already bound, and to what.
pub fn clashes_with<'a>(existing: &'a [Shortcut], keys: &str) -> Option<&'a Shortcut> {
    existing.iter().find(|shortcut| shortcut.keys == keys)
}

/// Read installed applications: the entry id and the name to show.
///
/// Only the name, deliberately. The compositor has the full desktop
/// entry parser, because it is the one that has to start the thing;
/// Settings needs to put a word next to a key, and duplicating `Exec`
/// handling, field codes and `TryExec` here to do that would be two
/// implementations of the hard part instead of one.
pub fn installed() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for directory in application_dirs() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(name) = name_in(&text) {
                // The first directory wins, which is how XDG_DATA_DIRS
                // is meant to work: a user's own copy overrides the
                // system's.
                if !found.iter().any(|(have, _)| have == id) {
                    found.push((id.to_owned(), name));
                }
            }
        }
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        dirs.push(data.join("applications"));
    }
    let system = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
    for base in system.split(':').filter(|part| !part.is_empty()) {
        dirs.push(PathBuf::from(base).join("applications"));
    }
    dirs
}

/// The `Name=` of the `[Desktop Entry]` group, if this is an entry
/// worth offering.
///
/// Entries that say they should not be shown are skipped, and so are
/// ones with no name: a shortcut to a nameless entry is a key that does
/// something a person cannot be told about.
pub fn name_in(text: &str) -> Option<String> {
    let mut in_entry = false;
    let mut name: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            // Not `Name[de]` and friends: the localised ones come after
            // the plain one and would otherwise win by being last.
            "Name" if name.is_none() => name = Some(value.trim().to_owned()),
            "NoDisplay" | "Hidden" if value.trim() == "true" => return None,
            "Type" if value.trim() != "Application" => return None,
            _ => {}
        }
    }
    name.filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<(String, String)> {
        vec![
            ("firefox.desktop".to_owned(), "Firefox".to_owned()),
            ("gimp.desktop".to_owned(), "GIMP".to_owned()),
        ]
    }

    #[test]
    fn a_draft_with_an_application_becomes_a_launch() {
        let draft = Draft {
            keys: Some("Super+f".to_owned()),
            target: 0,
            ..Draft::default()
        };
        let shortcut = draft.build(&apps()).expect("a shortcut");
        assert_eq!(shortcut.keys, "Super+f");
        assert_eq!(shortcut.action_key(), "launch:firefox.desktop");
    }

    #[test]
    fn a_draft_with_a_command_becomes_a_spawn() {
        let draft = Draft {
            keys: Some("Super+Shift+s".to_owned()),
            target: 2, // one past the two applications
            command: "  grim -g \"$(slurp)\"  ".to_owned(),
            ..Draft::default()
        };
        let shortcut = draft.build(&apps()).expect("a shortcut");
        // Trimmed, because a trailing space in a command line is a
        // typo every time.
        assert_eq!(shortcut.action_key(), "spawn:grim -g \"$(slurp)\"");
    }

    #[test]
    fn a_draft_with_no_keys_is_not_a_shortcut() {
        let draft = Draft {
            keys: None,
            target: 0,
            ..Draft::default()
        };
        assert!(draft.build(&apps()).is_none());
    }

    #[test]
    fn a_command_that_was_never_typed_is_not_a_shortcut() {
        let draft = Draft {
            keys: Some("Super+x".to_owned()),
            target: 2,
            command: "   ".to_owned(),
            ..Draft::default()
        };
        assert!(draft.build(&apps()).is_none());
    }

    #[test]
    fn the_keys_that_would_lock_a_person_out_are_refused() {
        assert!(is_refused("Escape"));
        assert!(!is_refused("Super+Escape"));
        assert!(!is_refused("Super+f"));
    }

    #[test]
    fn a_key_with_no_modifier_is_recognised_as_such() {
        assert!(is_bare("F5"));
        assert!(!is_bare("Super+F5"));
    }

    #[test]
    fn a_clash_names_what_is_already_bound() {
        let existing = vec![Shortcut::parse("Super+l", "lock")];
        let found = clashes_with(&existing, "Super+l").expect("a clash");
        assert_eq!(found.action_key(), "lock");
        assert!(clashes_with(&existing, "Super+k").is_none());
    }

    #[test]
    fn a_desktop_entry_gives_up_its_name() {
        let text = "[Desktop Entry]\nType=Application\nName=Files\nExec=nautilus\n";
        assert_eq!(name_in(text).as_deref(), Some("Files"));
    }

    #[test]
    fn a_localised_name_does_not_win_over_the_plain_one() {
        let text = "[Desktop Entry]\nType=Application\nName=Files\nName[de]=Dateien\n";
        assert_eq!(name_in(text).as_deref(), Some("Files"));
    }

    #[test]
    fn entries_that_ask_not_to_be_shown_are_not_offered() {
        for line in ["NoDisplay=true", "Hidden=true"] {
            let text = format!("[Desktop Entry]\nType=Application\nName=X\n{line}\n");
            assert!(name_in(&text).is_none(), "{line} should hide the entry");
        }
    }

    #[test]
    fn a_link_or_a_directory_is_not_an_application() {
        let text = "[Desktop Entry]\nType=Link\nName=Somewhere\nURL=http://example.invalid\n";
        assert!(name_in(text).is_none());
    }

    #[test]
    fn a_name_from_another_group_is_not_the_entrys_name() {
        let text = "[Desktop Action new]\nName=New Window\n[Desktop Entry]\nType=Application\nName=Real\n";
        assert_eq!(name_in(text).as_deref(), Some("Real"));
    }

    #[test]
    fn an_entry_with_no_name_is_not_offered() {
        let text = "[Desktop Entry]\nType=Application\nExec=thing\n";
        assert!(name_in(text).is_none());
    }
}
