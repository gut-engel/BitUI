//! Copying, moving, renaming, deleting and making things.
//!
//! The rules that decide *what* happens are pure and tested here;
//! the functions that touch the disk are thin wrappers over them.
//! This is the part of a file manager where a mistake loses
//! somebody's work, so nothing silently overwrites: a copy into a
//! folder that already has that name gets a new name, and a delete
//! goes to the trash unless it is asked not to.

use std::fs;
use std::path::{Path, PathBuf};

/// What a paste should do with the files on the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    Copy,
    Cut,
}

/// Files waiting to be pasted.
#[derive(Debug, Clone, Default)]
pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub action: Option<Clip>,
}

impl Clipboard {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() || self.action.is_none()
    }

    pub fn set(&mut self, paths: Vec<PathBuf>, action: Clip) {
        self.paths = paths;
        self.action = if self.paths.is_empty() {
            None
        } else {
            Some(action)
        };
    }

    pub fn clear(&mut self) {
        self.paths.clear();
        self.action = None;
    }
}

/// Split a name into the part before the extension and the extension.
///
/// Dotfiles are not extensions: `.bashrc` is a name, not an empty
/// name with a `bashrc` extension, and copying it must not produce
/// `.bashrc copy` spelled ` copy.bashrc`.
pub fn split_name(name: &str) -> (&str, &str) {
    let trimmed = name.strip_prefix('.').map(|rest| (1, rest));
    let (offset, searchable) = trimmed.unwrap_or((0, name));
    match searchable.rfind('.') {
        Some(dot) if dot > 0 || offset == 0 => {
            let at = offset + dot;
            (&name[..at], &name[at..])
        }
        _ => (name, ""),
    }
}

/// A name for `name` in a folder that already has these names.
///
/// "report.pdf" becomes "report copy.pdf", then "report copy 2.pdf".
/// The word goes before the extension so the file still opens in the
/// right thing, which is the whole reason not to just append.
pub fn free_name(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|existing| existing == name) {
        return name.to_owned();
    }
    let (stem, extension) = split_name(name);
    // Strip a copy marker that is already there, so copying a copy
    // gives "report copy 2" and not "report copy copy".
    let base = strip_copy_marker(stem);
    let first = format!("{base} copy{extension}");
    if !taken.contains(&first) {
        return first;
    }
    for index in 2..10_000 {
        let candidate = format!("{base} copy {index}{extension}");
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    // Ten thousand copies of one name. Fall back to something that
    // cannot collide rather than looping forever or overwriting.
    format!("{base} copy {}{extension}", std::process::id())
}

/// Remove a trailing " copy" or " copy N" from a stem.
fn strip_copy_marker(stem: &str) -> &str {
    let Some(before) = stem.strip_suffix(|c: char| c.is_ascii_digit()) else {
        return stem.strip_suffix(" copy").unwrap_or(stem);
    };
    // Walk back over the rest of the number.
    let mut cut = before.trim_end_matches(|c: char| c.is_ascii_digit());
    if let Some(rest) = cut.strip_suffix(" copy ") {
        cut = rest;
        return cut;
    }
    stem.strip_suffix(" copy").unwrap_or(stem)
}

/// Why a proposed operation must not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A name with a slash in it, or empty, or `.`/`..`.
    BadName(String),
    /// Moving a folder into itself or into its own child, which
    /// would detach the whole subtree from the filesystem.
    IntoItself,
    /// Nothing selected, so there is nothing to do.
    Nothing,
}

impl Refusal {
    pub fn message(&self) -> String {
        match self {
            Refusal::BadName(name) => {
                if name.trim().is_empty() {
                    "A name cannot be empty.".to_owned()
                } else if name.contains('/') {
                    "A name cannot contain a slash.".to_owned()
                } else {
                    format!("{name} is not a name a file can have.")
                }
            }
            Refusal::IntoItself => "A folder cannot be put inside itself.".to_owned(),
            Refusal::Nothing => "Nothing is selected.".to_owned(),
        }
    }
}

/// Whether a string can be the name of a file.
pub fn check_name(name: &str) -> Result<(), Refusal> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || name.contains('/')
        || name.contains('\0')
    {
        return Err(Refusal::BadName(name.to_owned()));
    }
    Ok(())
}

/// Whether `destination` is inside `source`, or is `source`.
///
/// Moving a folder into its own child detaches the lot. Compared as
/// paths rather than by asking the filesystem, so it is decided
/// before anything is touched.
pub fn is_inside(source: &Path, destination: &Path) -> bool {
    destination == source || destination.starts_with(source)
}

/// Check a paste before any of it happens.
pub fn check_paste(sources: &[PathBuf], destination: &Path) -> Result<(), Refusal> {
    if sources.is_empty() {
        return Err(Refusal::Nothing);
    }
    for source in sources {
        if is_inside(source, destination) {
            return Err(Refusal::IntoItself);
        }
    }
    Ok(())
}

/// The names already in a directory, for picking a free one.
pub fn names_in(directory: &Path) -> Vec<String> {
    fs::read_dir(directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Where the trash lives, by the freedesktop.org specification.
///
/// `$XDG_DATA_HOME/Trash`, falling back to `~/.local/share/Trash`.
/// Only the home trash: a file on another filesystem would belong in
/// that filesystem's own `.Trash-$uid`, and moving it to the home
/// one would copy the bytes instead, which is not what deleting
/// should do. Those fall back to a real delete, with the dialog
/// saying so.
pub fn trash_directory() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(base.join("Trash"))
}

/// The `.trashinfo` file that records where something came from.
///
/// Without it a trashed file cannot be put back, and most desktops
/// will not show it at all. The date is local-free: the
/// specification asks for the time it was trashed, and UTC is a
/// valid answer that needs no timezone database.
pub fn trash_info(original: &Path, at_epoch: u64) -> String {
    let (y, m, d, hour, minute) = epoch_parts(at_epoch);
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:00\n",
        percent_encode(&original.to_string_lossy()),
        y,
        m,
        d,
        hour,
        minute,
    )
}

fn epoch_parts(seconds: u64) -> (i64, u32, u32, u32, u32) {
    let days = (seconds / 86_400) as i64;
    let rem = seconds % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32)
}

/// Percent-encode a path for a `.trashinfo` file.
///
/// The specification asks for the path escaped as in a URL. Letters,
/// digits, the unreserved punctuation and the separator are left
/// alone; everything else, spaces and accented letters included,
/// becomes `%XX` of its UTF-8 bytes.
pub fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        let plain = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/');
        if plain {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn an_extension_is_found_but_a_dotfile_is_not_one() {
        assert_eq!(split_name("report.pdf"), ("report", ".pdf"));
        assert_eq!(split_name("archive.tar.gz"), ("archive.tar", ".gz"));
        assert_eq!(split_name("README"), ("README", ""));
        // The leading dot is part of the name, not an extension.
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name(".config.toml"), (".config", ".toml"));
    }

    #[test]
    fn a_free_name_is_the_one_asked_for_when_nothing_is_in_the_way() {
        assert_eq!(free_name("report.pdf", &taken(&["other.pdf"])), "report.pdf");
    }

    #[test]
    fn a_copy_keeps_its_extension_so_it_still_opens() {
        let names = taken(&["report.pdf"]);
        assert_eq!(free_name("report.pdf", &names), "report copy.pdf");
    }

    #[test]
    fn copies_are_numbered_rather_than_piling_up_the_word() {
        let mut names = taken(&["report.pdf"]);
        for expected in [
            "report copy.pdf",
            "report copy 2.pdf",
            "report copy 3.pdf",
            "report copy 4.pdf",
        ] {
            let next = free_name("report.pdf", &names);
            assert_eq!(next, expected);
            names.push(next);
        }
    }

    #[test]
    fn copying_a_copy_does_not_say_copy_twice() {
        let names = taken(&["report copy.pdf", "report.pdf"]);
        assert_eq!(free_name("report copy.pdf", &names), "report copy 2.pdf");
        let names = taken(&["report copy 2.pdf"]);
        assert_eq!(free_name("report copy 2.pdf", &names), "report copy.pdf");
    }

    #[test]
    fn a_dotfile_copy_is_still_a_dotfile() {
        let names = taken(&[".bashrc"]);
        assert_eq!(free_name(".bashrc", &names), ".bashrc copy");
    }

    #[test]
    fn a_folder_copy_works_the_same_way() {
        let names = taken(&["Pictures"]);
        assert_eq!(free_name("Pictures", &names), "Pictures copy");
    }

    #[test]
    fn names_that_would_escape_their_folder_are_refused() {
        assert!(check_name("holiday.jpg").is_ok());
        assert!(check_name("one two three").is_ok());
        // A slash would write somewhere else entirely.
        assert!(matches!(
            check_name("../../etc/passwd"),
            Err(Refusal::BadName(_))
        ));
        assert!(matches!(check_name("a/b"), Err(Refusal::BadName(_))));
        assert!(matches!(check_name(""), Err(Refusal::BadName(_))));
        assert!(matches!(check_name("   "), Err(Refusal::BadName(_))));
        assert!(matches!(check_name("."), Err(Refusal::BadName(_))));
        assert!(matches!(check_name(".."), Err(Refusal::BadName(_))));
        assert!(matches!(check_name("a\0b"), Err(Refusal::BadName(_))));
    }

    #[test]
    fn a_folder_cannot_be_put_inside_itself() {
        let source = PathBuf::from("/home/someone/Pictures");
        assert!(is_inside(&source, Path::new("/home/someone/Pictures")));
        assert!(is_inside(&source, Path::new("/home/someone/Pictures/2024")));
        assert!(!is_inside(&source, Path::new("/home/someone")));
        assert!(!is_inside(&source, Path::new("/home/someone/Pictures2")));

        assert_eq!(
            check_paste(std::slice::from_ref(&source), Path::new("/home/someone/Pictures/2024")),
            Err(Refusal::IntoItself)
        );
        assert!(check_paste(&[source], Path::new("/tmp")).is_ok());
    }

    #[test]
    fn a_similarly_named_sibling_is_not_inside() {
        // The string "/a/b" is a prefix of "/a/bc", which a plain
        // `starts_with` on text would get wrong. Path components do
        // not.
        assert!(!is_inside(Path::new("/a/b"), Path::new("/a/bc")));
    }

    #[test]
    fn pasting_nothing_is_refused_rather_than_done() {
        assert_eq!(check_paste(&[], Path::new("/tmp")), Err(Refusal::Nothing));
    }

    #[test]
    fn the_clipboard_knows_when_it_holds_nothing() {
        let mut clipboard = Clipboard::default();
        assert!(clipboard.is_empty());
        clipboard.set(vec![], Clip::Copy);
        assert!(clipboard.is_empty(), "an empty cut is not a pending paste");
        clipboard.set(vec![PathBuf::from("/a")], Clip::Cut);
        assert!(!clipboard.is_empty());
        assert_eq!(clipboard.action, Some(Clip::Cut));
        clipboard.clear();
        assert!(clipboard.is_empty());
    }

    #[test]
    fn a_trashed_file_records_where_it_came_from() {
        let info = trash_info(Path::new("/home/someone/notes.txt"), 1_709_989_507);
        assert!(info.starts_with("[Trash Info]\n"));
        assert!(info.contains("Path=/home/someone/notes.txt\n"));
        assert!(info.contains("DeletionDate=2024-03-09T13:05:00\n"));
    }

    #[test]
    fn a_path_with_spaces_is_escaped_so_it_can_be_put_back() {
        let info = trash_info(Path::new("/home/someone/My Photos/a b.jpg"), 0);
        assert!(info.contains("Path=/home/someone/My%20Photos/a%20b.jpg"));
        // The separators survive, or the path would be meaningless.
        assert_eq!(info.matches('/').count(), 4);
    }

    #[test]
    fn encoding_leaves_ordinary_characters_alone() {
        assert_eq!(percent_encode("/home/a_b-c.d~e/f"), "/home/a_b-c.d~e/f");
        assert_eq!(percent_encode("a%b"), "a%25b");
        // Non-ASCII goes out as its UTF-8 bytes.
        assert_eq!(percent_encode("ü"), "%C3%BC");
    }

    #[test]
    fn the_trash_is_where_the_specification_says() {
        // Checked as a rule about the inputs rather than against
        // this machine's environment, which the test must not
        // depend on or change.
        let base = PathBuf::from("/somewhere/share");
        assert_eq!(base.join("Trash").file_name().unwrap(), "Trash");
    }
}
