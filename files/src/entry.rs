//! What is in a directory, and how it is ordered and described.
//!
//! All of it pure apart from [`read`], which is the one function that
//! touches the disk. Sorting, filtering, the size and date a person
//! reads, and the kind an icon is chosen from are decided here so
//! they can be checked against made-up entries rather than against
//! whatever happens to be in a directory on the machine running the
//! tests.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// What sort of thing an entry is, as far as the view is concerned.
///
/// Coarser than a MIME type on purpose: this picks an icon and a
/// sort group, and a file manager that told apart twelve kinds of
/// archive would have twelve nearly identical icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Folder,
    /// A folder somewhere else, or a file that is: shown as what it
    /// points at, but marked.
    Link,
    Image,
    Audio,
    Video,
    Document,
    Archive,
    Code,
    /// Something that can be run.
    Program,
    Other,
}

impl Kind {
    /// The word shown in the Kind column and in Properties.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::Link => "Alias",
            Kind::Image => "Image",
            Kind::Audio => "Audio",
            Kind::Video => "Video",
            Kind::Document => "Document",
            Kind::Archive => "Archive",
            Kind::Code => "Code",
            Kind::Program => "Program",
            Kind::Other => "File",
        }
    }
}

/// Extensions that say what a file is.
///
/// A list, not a guess from the bytes: reading the start of every
/// file in a directory to show a list of it would turn opening a
/// folder of ten thousand files into ten thousand reads. The
/// extension is what the rest of the desktop goes by too.
const IMAGE: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "svg", "ico", "avif", "heic",
];
const AUDIO: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "oga", "opus", "m4a", "aac", "wma", "mid", "midi",
];
const VIDEO: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "wmv", "m4v", "mpg", "mpeg", "flv",
];
const DOCUMENT: &[&str] = &[
    "pdf", "txt", "md", "rtf", "odt", "ods", "odp", "doc", "docx", "xls", "xlsx", "ppt", "pptx",
    "epub", "csv", "log",
];
const ARCHIVE: &[&str] = &[
    "zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar", "iso", "deb", "rpm", "pkg",
];
const CODE: &[&str] = &[
    "rs", "c", "h", "cpp", "hpp", "py", "js", "ts", "jsx", "tsx", "go", "java", "kt", "rb", "sh",
    "bash", "zsh", "fish", "toml", "json", "yaml", "yml", "xml", "html", "css", "scss", "sql",
    "lua", "vim", "nix", "zig", "swift", "php", "pl", "ini", "conf",
];

/// One thing in a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    /// Size in bytes. A folder's is not counted: that would mean
    /// walking it, and a directory listing must not do that.
    pub size: u64,
    /// Seconds since the epoch, or zero where the filesystem will
    /// not say.
    pub modified: u64,
    /// A name beginning with a dot.
    pub hidden: bool,
    /// Whether this is a directory, following a link to find out —
    /// so a link to a folder opens like a folder.
    pub is_dir: bool,
    /// Whether the entry is itself a symbolic link.
    pub is_link: bool,
    /// Whether the file has an executable bit set. Not meaningful
    /// for directories, where it means "may be entered".
    pub executable: bool,
}

impl Entry {
    /// The extension, lowercased, or an empty string.
    pub fn extension(&self) -> String {
        Path::new(&self.name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
    }
}

/// What the view is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Size,
    Modified,
    Kind,
}

impl SortBy {
    pub const ALL: [SortBy; 4] = [SortBy::Name, SortBy::Size, SortBy::Modified, SortBy::Kind];

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Size => "Size",
            SortBy::Modified => "Modified",
            SortBy::Kind => "Kind",
        }
    }
}

/// How a directory should be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub by: SortBy,
    pub descending: bool,
    /// Folders before files, whatever the sort. On by default
    /// because a folder is a place and a file is a thing, and mixing
    /// them by size puts an empty folder between two photographs.
    pub folders_first: bool,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            by: SortBy::Name,
            descending: false,
            folders_first: true,
        }
    }
}

/// The kind of a file with this name, given whether it is a directory.
pub fn kind_of(name: &str, is_dir: bool, is_link: bool, executable: bool) -> Kind {
    if is_dir {
        return Kind::Folder;
    }
    let extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let extension = extension.as_str();

    // Checked before the extension lists, so a link to a file is
    // still shown as what it points at where that is known.
    if IMAGE.contains(&extension) {
        Kind::Image
    } else if AUDIO.contains(&extension) {
        Kind::Audio
    } else if VIDEO.contains(&extension) {
        Kind::Video
    } else if DOCUMENT.contains(&extension) {
        Kind::Document
    } else if ARCHIVE.contains(&extension) {
        Kind::Archive
    } else if CODE.contains(&extension) {
        Kind::Code
    } else if executable {
        Kind::Program
    } else if is_link {
        Kind::Link
    } else {
        Kind::Other
    }
}

/// Read a directory.
///
/// Errors on the directory itself are returned; errors on a single
/// entry are skipped, because one unreadable file must not stop the
/// other nine hundred being shown.
pub fn read(directory: &Path) -> std::io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(directory)? {
        let Ok(item) = item else { continue };
        let path = item.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        // `symlink_metadata` says whether this is a link;
        // `metadata` follows it to say what it points at. A broken
        // link has the first and not the second, and is still shown.
        let own = item.metadata().ok();
        let is_link = fs::symlink_metadata(&path)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false);
        let target = fs::metadata(&path).ok();
        let meta = target.as_ref().or(own.as_ref());

        let is_dir = meta.map(|m| m.is_dir()).unwrap_or(false);
        let size = meta.filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0);
        let modified = meta
            .and_then(|m| m.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_secs())
            .unwrap_or(0);
        let executable = meta.map(is_executable).unwrap_or(false);

        entries.push(Entry {
            hidden: name.starts_with('.'),
            kind: kind_of(&name, is_dir, is_link, executable && !is_dir),
            name,
            path,
            size,
            modified,
            is_dir,
            is_link,
            executable,
        });
    }
    Ok(entries)
}

#[cfg(unix)]
fn is_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_meta: &fs::Metadata) -> bool {
    false
}

/// Put entries in order, and drop the ones that are not wanted.
///
/// `filter` is matched case-insensitively against the name, so
/// typing into the search box narrows the list without the person
/// having to match the capitals.
pub fn arrange(entries: &[Entry], order: Order, show_hidden: bool, filter: &str) -> Vec<Entry> {
    let needle = filter.trim().to_lowercase();
    let mut kept: Vec<Entry> = entries
        .iter()
        .filter(|entry| show_hidden || !entry.hidden)
        .filter(|entry| needle.is_empty() || entry.name.to_lowercase().contains(&needle))
        .cloned()
        .collect();

    kept.sort_by(|a, b| compare(a, b, order));
    kept
}

/// The order of two entries.
fn compare(a: &Entry, b: &Entry, order: Order) -> Ordering {
    if order.folders_first {
        match (a.is_dir, b.is_dir) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
    }
    let primary = match order.by {
        SortBy::Name => natural(&a.name, &b.name),
        SortBy::Size => a.size.cmp(&b.size),
        SortBy::Modified => a.modified.cmp(&b.modified),
        SortBy::Kind => a.kind.cmp(&b.kind).then_with(|| natural(&a.name, &b.name)),
    };
    let primary = if order.descending {
        primary.reverse()
    } else {
        primary
    };
    // Name breaks every tie, so the order is total and a redraw
    // never shuffles two files of the same size past each other.
    primary.then_with(|| natural(&a.name, &b.name))
}

/// Compare names the way a person reads them: "file10" after "file9".
///
/// Plain byte order puts "file10" before "file2", which is wrong
/// everywhere it appears and especially wrong for photographs and
/// episode numbers. Case is ignored first, then used to break ties,
/// so "A" and "a" have a stable order without being far apart.
pub fn natural(a: &str, b: &str) -> Ordering {
    let mut left = a.chars().peekable();
    let mut right = b.chars().peekable();
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => break,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                if x.is_ascii_digit() && y.is_ascii_digit() {
                    let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                        let mut digits = String::new();
                        while let Some(c) = it.peek().copied() {
                            if !c.is_ascii_digit() {
                                break;
                            }
                            digits.push(c);
                            it.next();
                        }
                        digits
                    };
                    let xs = run(&mut left);
                    let ys = run(&mut right);
                    // Compared as numbers, with leading zeros
                    // ignored; a run too long for u128 falls back to
                    // its length and then its text, which keeps the
                    // comparison total.
                    let xt = xs.trim_start_matches('0');
                    let yt = ys.trim_start_matches('0');
                    let by_length = xt.len().cmp(&yt.len());
                    let ordering = if by_length != Ordering::Equal {
                        by_length
                    } else {
                        xt.cmp(yt)
                    };
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                } else {
                    let xl = x.to_lowercase().next().unwrap_or(x);
                    let yl = y.to_lowercase().next().unwrap_or(y);
                    if xl != yl {
                        return xl.cmp(&yl);
                    }
                    left.next();
                    right.next();
                }
            }
        }
    }
    // Equal ignoring case: fall back to the exact text so the order
    // is total.
    a.cmp(b)
}

/// A size as a person reads it.
///
/// Powers of 1024 with the short names everyone uses for them. One
/// decimal below ten, none above, because "9.4 MB" is useful and
/// "943.7 MB" is three digits of noise.
pub fn size_label(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{:.1} {}", value, UNITS[unit])
    } else {
        format!("{:.0} {}", value.round(), UNITS[unit])
    }
}

/// A modification time as a person reads it, given what "now" is.
///
/// Today's files show the time, this year's the day and month, and
/// older ones the year. A full timestamp on every row is unreadable
/// and the parts that differ are the ones worth showing.
pub fn time_label(modified: u64, now: SystemTime) -> String {
    if modified == 0 {
        return "—".to_owned();
    }
    let now_secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, month, day, hour, minute) = civil_from_epoch(modified);
    let (this_year, this_month, this_day, _, _) = civil_from_epoch(now_secs);

    if (year, month, day) == (this_year, this_month, this_day) {
        format!("{hour:02}:{minute:02}")
    } else if year == this_year {
        format!("{} {}", day, month_name(month))
    } else {
        format!("{} {} {}", day, month_name(month), year)
    }
}

fn month_name(month: u32) -> &'static str {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    NAMES[(month.clamp(1, 12) - 1) as usize]
}

/// Break a Unix timestamp into civil date and time, in UTC.
///
/// Howard Hinnant's `civil_from_days`, which is exact for every date
/// this will ever see and needs no table. UTC rather than local
/// time: a file manager that linked against a timezone database to
/// put one column on a row would not be a light one, and the day a
/// file changed is the same in either for all but a few hours.
fn civil_from_epoch(seconds: u64) -> (i64, u32, u32, u32, u32) {
    let days = (seconds / 86_400) as i64;
    let rem = seconds % 86_400;
    let hour = (rem / 3600) as u32;
    let minute = ((rem % 3600) / 60) as u32;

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
    (y, m, d, hour, minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64, modified: u64) -> Entry {
        Entry {
            name: name.to_owned(),
            path: PathBuf::from("/tmp").join(name),
            kind: kind_of(name, false, false, false),
            size,
            modified,
            hidden: name.starts_with('.'),
            is_dir: false,
            is_link: false,
            executable: false,
        }
    }

    fn folder(name: &str) -> Entry {
        Entry {
            name: name.to_owned(),
            path: PathBuf::from("/tmp").join(name),
            kind: Kind::Folder,
            size: 0,
            modified: 0,
            hidden: name.starts_with('.'),
            is_dir: true,
            is_link: false,
            executable: true,
        }
    }

    #[test]
    fn an_extension_says_what_a_file_is() {
        assert_eq!(kind_of("holiday.JPG", false, false, false), Kind::Image);
        assert_eq!(kind_of("notes.md", false, false, false), Kind::Document);
        assert_eq!(kind_of("backup.tar.gz", false, false, false), Kind::Archive);
        assert_eq!(kind_of("main.rs", false, false, false), Kind::Code);
        assert_eq!(kind_of("anything", true, false, false), Kind::Folder);
        // No extension and the executable bit: a program.
        assert_eq!(kind_of("run", false, false, true), Kind::Program);
        assert_eq!(kind_of("mystery", false, false, false), Kind::Other);
        // A directory is a folder even when it is a link, because
        // that is what it behaves like when it is opened.
        assert_eq!(kind_of("elsewhere", true, true, false), Kind::Folder);
    }

    #[test]
    fn names_with_numbers_in_them_sort_the_way_people_read_them() {
        let mut names = ["file10", "file9", "file1", "file100", "file2"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["file1", "file2", "file9", "file10", "file100"]);
    }

    #[test]
    fn leading_zeros_do_not_change_a_number() {
        assert_eq!(natural("track07", "track7"), Ordering::Less);
        assert_eq!(natural("track007", "track8"), Ordering::Less);
        // Same number, different padding: a stable order, not equal,
        // so the sort cannot shuffle them between redraws.
        assert_ne!(natural("a07", "a7"), Ordering::Equal);
    }

    #[test]
    fn case_is_ignored_but_still_breaks_a_tie() {
        assert_eq!(natural("apple", "Banana"), Ordering::Less);
        assert_eq!(natural("Apple", "banana"), Ordering::Less);
        assert_ne!(natural("README", "readme"), Ordering::Equal);
    }

    #[test]
    fn folders_come_first_whatever_the_sort() {
        let entries = vec![
            file("huge.bin", 9_000_000, 10),
            folder("zebra"),
            file("tiny.txt", 1, 20),
        ];
        for by in SortBy::ALL {
            for descending in [false, true] {
                let order = Order {
                    by,
                    descending,
                    folders_first: true,
                };
                let shown = arrange(&entries, order, false, "");
                assert!(
                    shown[0].is_dir,
                    "sorted by {by:?} descending={descending}, a file came first"
                );
            }
        }
    }

    #[test]
    fn folders_first_can_be_turned_off() {
        let entries = vec![folder("zebra"), file("apple.txt", 1, 0)];
        let order = Order {
            folders_first: false,
            ..Order::default()
        };
        let shown = arrange(&entries, order, false, "");
        assert_eq!(shown[0].name, "apple.txt");
    }

    #[test]
    fn hidden_files_are_hidden_until_they_are_asked_for() {
        let entries = vec![file(".bashrc", 1, 0), file("notes.txt", 1, 0)];
        assert_eq!(arrange(&entries, Order::default(), false, "").len(), 1);
        assert_eq!(arrange(&entries, Order::default(), true, "").len(), 2);
    }

    #[test]
    fn the_filter_ignores_capitals() {
        let entries = vec![file("Holiday.JPG", 1, 0), file("notes.txt", 1, 0)];
        let found = arrange(&entries, Order::default(), false, "holiday");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Holiday.JPG");
        // And a filter matching nothing leaves nothing, rather than
        // quietly showing everything.
        assert!(arrange(&entries, Order::default(), false, "zzz").is_empty());
    }

    #[test]
    fn sorting_is_total_so_a_redraw_cannot_reshuffle() {
        // Three files of exactly the same size and time: the order
        // still has to be decided, and decided the same way twice.
        let entries = vec![file("b.txt", 5, 7), file("a.txt", 5, 7), file("c.txt", 5, 7)];
        let order = Order {
            by: SortBy::Size,
            ..Order::default()
        };
        let once = arrange(&entries, order, false, "");
        let twice = arrange(&entries, order, false, "");
        assert_eq!(once, twice);
        let names: Vec<&str> = once.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "b.txt", "c.txt"]);
    }

    #[test]
    fn descending_really_reverses_the_sort() {
        let entries = vec![file("a", 1, 0), file("b", 2, 0), file("c", 3, 0)];
        let up = arrange(
            &entries,
            Order {
                by: SortBy::Size,
                descending: false,
                folders_first: true,
            },
            false,
            "",
        );
        let down = arrange(
            &entries,
            Order {
                by: SortBy::Size,
                descending: true,
                folders_first: true,
            },
            false,
            "",
        );
        assert_eq!(up[0].name, "a");
        assert_eq!(down[0].name, "c");
    }

    #[test]
    fn sizes_read_the_way_a_person_would_say_them() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(999), "999 B");
        assert_eq!(size_label(1024), "1.0 KB");
        assert_eq!(size_label(1536), "1.5 KB");
        assert_eq!(size_label(10 * 1024), "10 KB");
        assert_eq!(size_label(1024 * 1024), "1.0 MB");
        assert_eq!(size_label(5 * 1024 * 1024 * 1024), "5.0 GB");
        // Nothing overflows off the end of the units.
        assert!(size_label(u64::MAX).ends_with("PB"));
    }

    #[test]
    fn a_date_shows_the_part_that_is_not_obvious() {
        // 2024-03-09 13:05:07 UTC
        let at = 1_709_989_507u64;
        let same_day = UNIX_EPOCH + std::time::Duration::from_secs(at + 3600);
        assert_eq!(time_label(at, same_day), "13:05");

        // Later the same year: the day and month.
        let same_year = UNIX_EPOCH + std::time::Duration::from_secs(at + 60 * 86_400);
        assert_eq!(time_label(at, same_year), "9 Mar");

        // A different year: the year as well.
        let next_year = UNIX_EPOCH + std::time::Duration::from_secs(at + 400 * 86_400);
        assert_eq!(time_label(at, next_year), "9 Mar 2024");

        // A filesystem that would not say.
        assert_eq!(time_label(0, same_day), "—");
    }

    #[test]
    fn the_epoch_split_agrees_with_known_dates() {
        assert_eq!(civil_from_epoch(0), (1970, 1, 1, 0, 0));
        // A leap day, which is where this kind of arithmetic fails.
        assert_eq!(civil_from_epoch(1_709_164_800), (2024, 2, 29, 0, 0));
        assert_eq!(civil_from_epoch(1_709_251_200), (2024, 3, 1, 0, 0));
        // A century that is not a leap year.
        assert_eq!(civil_from_epoch(4_107_542_400), (2100, 3, 1, 0, 0));
    }

    #[test]
    fn reading_a_real_directory_finds_what_was_put_in_it() {
        let dir = std::env::temp_dir().join(format!("bitui-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("inner")).expect("a directory");
        fs::write(dir.join("one.txt"), b"hello").expect("a file");
        fs::write(dir.join(".secret"), b"x").expect("a file");

        let entries = read(&dir).expect("a listing");
        let shown = arrange(&entries, Order::default(), true, "");
        let names: Vec<&str> = shown.iter().map(|e| e.name.as_str()).collect();
        // The folder first, then the files by name — a hidden file
        // is still a file.
        assert_eq!(names, vec!["inner", ".secret", "one.txt"]);

        let one = shown.iter().find(|e| e.name == "one.txt").unwrap();
        assert_eq!(one.size, 5);
        assert!(!one.is_dir);
        assert!(shown.iter().find(|e| e.name == "inner").unwrap().is_dir);
        assert!(shown.iter().find(|e| e.name == ".secret").unwrap().hidden);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_that_is_not_there_is_an_error_not_an_empty_list() {
        assert!(read(Path::new("/definitely/not/here/at/all")).is_err());
    }
}
