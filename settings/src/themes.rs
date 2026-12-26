//! Finding, installing and choosing themes.
//!
//! Four kinds of thing, which the desktop keeps in four different
//! shapes: icon themes, mouse cursors, application styles and
//! fonts. What they have in common is that each is a directory
//! somewhere under the data path, and that people get them as a
//! `.tar.xz` from a website.
//!
//! The decisions are here and are pure: what counts as a theme of
//! each kind, where one goes when it is installed, and — the part
//! that is actually hard — which directory inside a downloaded
//! archive is the theme. Archives are packed every way imaginable:
//! the theme at the top, the theme one level down, six themes side
//! by side, or a source tree with an `install.sh` and the theme
//! buried in it. Getting that wrong installs a folder full of
//! nothing, so it is worked out against a listing and tested
//! against the shapes that actually turn up.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A kind of thing that can be themed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Icons,
    Cursors,
    Style,
    Fonts,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Icons, Kind::Cursors, Kind::Style, Kind::Fonts];

    /// What one of them is called, for a row that names the one in
    /// use. Not the plural with an `s` cut off it: that turns
    /// "Styles" into "Style" by luck and would turn anything
    /// irregular into nonsense.
    pub fn one(self) -> &'static str {
        match self {
            Kind::Icons => "Icon theme",
            Kind::Cursors => "Cursor theme",
            Kind::Style => "Application style",
            Kind::Fonts => "Interface font",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Icons => "Icons",
            Kind::Cursors => "Cursors",
            Kind::Style => "Styles",
            Kind::Fonts => "Fonts",
        }
    }

    /// The directory under the data path that holds this kind.
    ///
    /// Cursors live among the icon themes: that is where the X11
    /// cursor specification puts them, and it is where every
    /// toolkit looks.
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Icons | Kind::Cursors => "icons",
            Kind::Style => "themes",
            Kind::Fonts => "fonts",
        }
    }
}

/// Where a theme of this kind is installed for one person.
///
/// Always under the data path, never into `/usr/share`: Settings
/// must never need to be root, and a theme installed for everybody
/// is a package manager's job.
pub fn install_into(kind: Kind, data_home: &Path) -> PathBuf {
    data_home.join(kind.folder())
}

/// The data path, `$XDG_DATA_HOME` or `~/.local/share`.
pub fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
}

/// Everywhere a theme of this kind might already be.
pub fn search_paths(kind: Kind) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let folder = kind.folder();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        // The old per-user locations, still used by hand-installed
        // themes and by most install scripts.
        paths.push(home.join(format!(".{folder}")));
        paths.push(home.join(".local/share").join(folder));
    }
    if let Some(data) = data_home() {
        let at = data.join(folder);
        if !paths.contains(&at) {
            paths.push(at);
        }
    }
    for base in std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned())
        .split(':')
        .filter(|base| !base.is_empty())
    {
        let at = PathBuf::from(base).join(folder);
        if !paths.contains(&at) {
            paths.push(at);
        }
    }
    paths
}

/// What a directory's contents say it is.
///
/// Given the names directly inside a candidate directory, and the
/// names one level further in. Written against listings rather than
/// against the disk so the rules can be tested.
pub fn looks_like(kind: Kind, inside: &[String]) -> bool {
    let has = |name: &str| inside.iter().any(|entry| entry == name);
    match kind {
        // An icon theme has an index.theme and at least one
        // directory of pictures. The index alone is not enough:
        // a cursor theme has one too.
        Kind::Icons => {
            has("index.theme")
                && inside.iter().any(|entry| {
                    entry == "scalable"
                        || entry == "symbolic"
                        || is_size_folder(entry)
                        || is_context_folder(entry)
                })
        }
        // A cursor theme is a directory with `cursors` in it. That
        // is the whole of the specification.
        Kind::Cursors => has("cursors"),
        // A style is whatever a toolkit will read.
        Kind::Style => {
            has("gtk-3.0")
                || has("gtk-4.0")
                || has("gtk-2.0")
                || has("index.theme") && has("gnome-shell")
                || has("metacity-1")
                || has("xfwm4")
        }
        // Fonts are files, not directories, so this is asked of
        // the directory that holds them.
        Kind::Fonts => inside.iter().any(|entry| is_font_file(entry)),
    }
}

/// Whether a directory name is an icon size, such as `16x16` or
/// `48x48@2x`.
///
/// Checked properly rather than by looking for an `x`, which was
/// the first attempt: `index.theme` has an `x` in it, so every
/// cursor theme looked like an icon theme.
pub fn is_size_folder(name: &str) -> bool {
    let base = name.split('@').next().unwrap_or(name);
    let Some((width, height)) = base.split_once('x') else {
        return false;
    };
    !width.is_empty()
        && !height.is_empty()
        && width.chars().all(|c| c.is_ascii_digit())
        && height.chars().all(|c| c.is_ascii_digit())
}

/// The context directories the icon specification names.
///
/// A theme may be laid out by size (`48x48/apps`) or by context
/// (`apps/48`), and plenty of the best ones — WhiteSur among them —
/// use the second. Looking only for a size folder rejected those
/// outright: the theme worked, its icons drew, and the page said it
/// was not installed.
const CONTEXTS: &[&str] = &[
    "actions",
    "animations",
    "apps",
    "categories",
    "devices",
    "emblems",
    "emotes",
    "filesystems",
    "intl",
    "mimetypes",
    "mimes",
    "places",
    "status",
    "stock",
    "panel",
    "ui",
    "legacy",
];

/// Whether a directory name is one of those, with or without the
/// `@2x` a high-resolution variant carries.
pub fn is_context_folder(name: &str) -> bool {
    let base = name.split('@').next().unwrap_or(name);
    CONTEXTS.contains(&base)
}

/// Whether a filename is a font this desktop can use.
pub fn is_font_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc", ".otc", ".pfb", ".woff2"]
        .iter()
        .any(|extension| lower.ends_with(extension))
}

/// The names of the themes of this kind that are installed.
///
/// Sorted and without repeats, because the same theme is often in
/// both `~/.icons` and `~/.local/share/icons` and showing it twice
/// would be confusing.
pub fn installed(kind: Kind, search: &[PathBuf]) -> Vec<String> {
    if kind == Kind::Fonts {
        return installed_fonts();
    }
    let mut found: BTreeSet<String> = BTreeSet::new();
    for base in search {
        let Ok(entries) = std::fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // `default` is a link to whichever cursor theme is in
            // use, not a theme of its own.
            if name == "default" {
                continue;
            }
            let inside = names_in(&path);
            if looks_like(kind, &inside) {
                found.insert(name.to_owned());
            }
        }
    }
    found.into_iter().collect()
}

fn names_in(directory: &Path) -> Vec<String> {
    std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Font families, as fontconfig knows them.
///
/// Through `fc-list`, which is how every other application on the
/// desktop enumerates fonts, so Settings offers the same list the
/// rest of the system would. Without fontconfig the list is empty
/// and the font rows simply are not offered, which is better than
/// offering a list of filenames nobody recognises.
pub fn installed_fonts() -> Vec<String> {
    let Ok(output) = std::process::Command::new("fc-list")
        .args([":", "family"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_families(&String::from_utf8_lossy(&output.stdout))
}

/// Read `fc-list : family` output.
///
/// One font per line, and a line may name the family several ways —
/// `Noto Sans,Noto Sans Regular` — separated by commas. The first
/// is the one to show.
pub fn parse_families(text: &str) -> Vec<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    for line in text.lines() {
        let Some(first) = line.split(',').next() else {
            continue;
        };
        let name = first.trim();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        found.insert(name.to_owned());
    }
    found.into_iter().collect()
}

/// What sort of file something is, for unpacking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    /// Something `tar` can open, whatever it is compressed with.
    Tar,
    Zip,
    /// A bare font file, which is installed by copying it.
    Font,
}

/// What `name` is, by its extension.
pub fn package_of(name: &str) -> Option<Package> {
    let lower = name.to_ascii_lowercase();
    for extension in [
        ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".tar", ".tgz", ".txz", ".tbz",
    ] {
        if lower.ends_with(extension) {
            return Some(Package::Tar);
        }
    }
    if lower.ends_with(".zip") {
        return Some(Package::Zip);
    }
    if is_font_file(&lower) {
        return Some(Package::Font);
    }
    None
}

/// The command that unpacks `archive` into `into`.
///
/// Nothing goes through a shell: the arguments are a list, so a
/// filename cannot become an option or a second command.
pub fn unpack_command(archive: &Path, into: &Path, package: Package) -> Option<(String, Vec<String>)> {
    let archive = archive.to_string_lossy().into_owned();
    let into = into.to_string_lossy().into_owned();
    match package {
        // `-xf` with no compression flag: tar reads it from the
        // file, so one command covers gzip, xz, bzip2 and zstd.
        Package::Tar => Some(("tar".to_owned(), vec!["-xf".to_owned(), archive, "-C".to_owned(), into])),
        Package::Zip => Some((
            "unzip".to_owned(),
            vec!["-q".to_owned(), "-o".to_owned(), archive, "-d".to_owned(), into],
        )),
        Package::Font => None,
    }
}

/// A theme found inside an unpacked archive: where it is, and what
/// it will be called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub at: PathBuf,
    pub name: String,
}

/// How deep to look inside an archive for a theme.
///
/// Three is enough for every shape seen in the wild — theme at the
/// top, theme under one wrapper directory, theme under a wrapper
/// and a `src` or `themes` directory — and shallow enough that a
/// source tree with ten thousand files is not walked in full.
pub const DEPTH: usize = 3;

/// Find the themes inside an unpacked archive.
///
/// `listing` answers what is directly inside a directory, so this
/// can be tested without a disk. Several may come back: a pack
/// often ships six colours side by side, and installing all of them
/// is what the person downloading it wanted.
pub fn find_themes(
    root: &Path,
    kind: Kind,
    listing: &dyn Fn(&Path) -> Vec<String>,
) -> Vec<Found> {
    let mut found = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut queue: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];

    while let Some((at, depth)) = queue.pop() {
        if !seen.insert(at.clone()) {
            continue;
        }
        let inside = listing(&at);
        if inside.is_empty() {
            continue;
        }
        if looks_like(kind, &inside) {
            let name = at
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !name.is_empty() {
                found.push(Found {
                    at: at.clone(),
                    name,
                });
            }
            // Not descending into a theme: an icon theme has
            // directories inside it that would otherwise look like
            // candidates of their own.
            continue;
        }
        if depth >= DEPTH {
            continue;
        }
        for entry in inside {
            // The directories a source tree keeps its machinery in
            // are never the theme, and walking them is the slow
            // part.
            if matches!(
                entry.as_str(),
                ".git" | ".github" | "node_modules" | "target" | "build" | "__pycache__"
            ) {
                continue;
            }
            queue.push((at.join(entry), depth + 1));
        }
    }
    // A stable order, so installing the same archive twice reports
    // the same thing.
    found.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.at.cmp(&b.at)));
    found.dedup_by(|a, b| a.at == b.at);
    found
}

/// Whether a name can be the name of an installed theme.
///
/// A theme from the internet names its own directory, and a name
/// with a slash in it would write outside the themes folder.
pub fn check_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\0')
        && !name.starts_with('.')
}

/// A name for a theme that is not already taken.
pub fn free_name(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|existing| existing == name) {
        return name.to_owned();
    }
    for index in 2..1000 {
        let candidate = format!("{name} {index}");
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    format!("{name} {}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn an_icon_theme_is_told_from_a_cursor_theme() {
        // Both have an index.theme; only one has pictures.
        let icons = names(&["index.theme", "16x16", "48x48", "scalable"]);
        let cursors = names(&["index.theme", "cursors"]);
        assert!(looks_like(Kind::Icons, &icons));
        assert!(!looks_like(Kind::Cursors, &icons));
        assert!(looks_like(Kind::Cursors, &cursors));
        assert!(!looks_like(Kind::Icons, &cursors));
    }

    #[test]
    fn a_size_folder_is_told_from_a_name_that_merely_has_an_x_in_it() {
        for name in ["16x16", "48x48", "512x512", "32x32@2x"] {
            assert!(is_size_folder(name), "{name} is a size");
        }
        // The one that caught this out: every cursor theme has an
        // index.theme, and looking for a bare `x` matched it.
        for name in ["index.theme", "scalable", "cursors", "x", "ax16", "16x"] {
            assert!(!is_size_folder(name), "{name} is not a size");
        }
    }

    #[test]
    fn a_theme_laid_out_by_context_is_installed_just_as_much_as_one_by_size() {
        // WhiteSur's real shape, which the first version of this
        // rejected: no top-level size folder, no `scalable`, just
        // the contexts with sizes nested inside them.
        let whitesur = names(&[
            "index.theme",
            "actions",
            "actions@2x",
            "apps",
            "categories",
            "devices",
            "mimes",
            "places",
            "icon-theme.cache",
        ]);
        assert!(looks_like(Kind::Icons, &whitesur));
        // And one laid out by size still counts.
        assert!(looks_like(
            Kind::Icons,
            &names(&["index.theme", "48x48", "scalable"])
        ));
        // A cursor theme still does not: `cursors` is not a context.
        assert!(!looks_like(Kind::Icons, &names(&["index.theme", "cursors"])));
        // Nor does a directory that merely has an index.theme.
        assert!(!looks_like(
            Kind::Icons,
            &names(&["index.theme", "README.md"])
        ));
    }

    #[test]
    fn a_theme_that_is_both_counts_as_both() {
        // WhiteSur ships cursors inside the icon theme.
        let both = names(&["index.theme", "scalable", "cursors", "16x16"]);
        assert!(looks_like(Kind::Icons, &both));
        assert!(looks_like(Kind::Cursors, &both));
    }

    #[test]
    fn a_style_is_whatever_a_toolkit_will_read() {
        assert!(looks_like(Kind::Style, &names(&["gtk-3.0", "gtk-2.0"])));
        assert!(looks_like(Kind::Style, &names(&["gtk-4.0"])));
        assert!(looks_like(Kind::Style, &names(&["xfwm4", "metacity-1"])));
        assert!(looks_like(
            Kind::Style,
            &names(&["index.theme", "gnome-shell"])
        ));
        // An icon theme is not a style.
        assert!(!looks_like(
            Kind::Style,
            &names(&["index.theme", "scalable"])
        ));
        assert!(!looks_like(Kind::Style, &names(&["readme.md"])));
    }

    #[test]
    fn a_directory_of_fonts_is_recognised_by_what_is_in_it() {
        assert!(looks_like(Kind::Fonts, &names(&["Thing-Regular.ttf"])));
        assert!(looks_like(Kind::Fonts, &names(&["a.OTF"])));
        assert!(!looks_like(Kind::Fonts, &names(&["readme.txt", "a.png"])));
    }

    #[test]
    fn the_archive_kinds_people_actually_download_are_recognised() {
        for name in [
            "WhiteSur.tar.xz",
            "theme.tar.gz",
            "theme.TGZ",
            "a.tar.zst",
            "a.tar.bz2",
            "a.tar",
        ] {
            assert_eq!(package_of(name), Some(Package::Tar), "{name}");
        }
        assert_eq!(package_of("icons.zip"), Some(Package::Zip));
        assert_eq!(package_of("Inter.ttf"), Some(Package::Font));
        assert_eq!(package_of("readme.md"), None);
        assert_eq!(package_of("theme"), None);
    }

    #[test]
    fn unpacking_never_goes_through_a_shell() {
        let nasty = Path::new("/tmp/; rm -rf ~/.tar.gz");
        let (program, args) =
            unpack_command(nasty, Path::new("/tmp/out"), Package::Tar).expect("a command");
        assert_eq!(program, "tar");
        // The whole path is one argument, not a command line.
        assert!(args.contains(&nasty.to_string_lossy().into_owned()));
        assert_eq!(args.len(), 4);
        // And tar is not told which compression, so one command
        // covers them all.
        assert_eq!(args[0], "-xf");
    }

    #[test]
    fn a_bare_font_file_needs_no_unpacking() {
        // It is installed by copying it, so there is no command.
        assert!(unpack_command(Path::new("/a"), Path::new("/b"), Package::Font).is_none());
    }

    /// A pretend unpacked archive: a map of directory to contents.
    fn tree(entries: &[(&str, &[&str])]) -> impl Fn(&Path) -> Vec<String> + use<> {
        let owned: Vec<(String, Vec<String>)> = entries
            .iter()
            .map(|(at, inside)| {
                (
                    (*at).to_owned(),
                    inside.iter().map(|n| (*n).to_owned()).collect(),
                )
            })
            .collect();
        move |path: &Path| {
            let key = path.to_string_lossy().into_owned();
            owned
                .iter()
                .find(|(at, _)| *at == key)
                .map(|(_, inside)| inside.clone())
                .unwrap_or_default()
        }
    }

    #[test]
    fn a_theme_at_the_top_of_the_archive_is_found() {
        let listing = tree(&[("/un", &["index.theme", "scalable", "16x16"])]);
        let found = find_themes(Path::new("/un"), Kind::Icons, &listing);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].at, Path::new("/un"));
    }

    #[test]
    fn a_theme_under_a_wrapper_directory_is_found() {
        // The usual shape: the archive holds one folder, named
        // after the project, and the theme is in it.
        let listing = tree(&[
            ("/un", &["WhiteSur-icon-theme-master"]),
            (
                "/un/WhiteSur-icon-theme-master",
                &["index.theme", "scalable", "16x16"],
            ),
        ]);
        let found = find_themes(Path::new("/un"), Kind::Icons, &listing);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "WhiteSur-icon-theme-master");
    }

    #[test]
    fn several_themes_side_by_side_are_all_found() {
        // A pack of colours, which is how most of them ship.
        let listing = tree(&[
            ("/un", &["pack"]),
            ("/un/pack", &["Thing-blue", "Thing-red", "README.md"]),
            ("/un/pack/Thing-blue", &["index.theme", "scalable"]),
            ("/un/pack/Thing-red", &["index.theme", "scalable"]),
            ("/un/pack/README.md", &[]),
        ]);
        let found = find_themes(Path::new("/un"), Kind::Icons, &listing);
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Thing-blue", "Thing-red"]);
    }

    #[test]
    fn the_folders_inside_a_theme_are_not_mistaken_for_themes() {
        // `16x16` is a directory inside an icon theme, not a theme.
        let listing = tree(&[
            ("/un", &["Thing"]),
            ("/un/Thing", &["index.theme", "scalable", "16x16"]),
            ("/un/Thing/16x16", &["index.theme", "scalable"]),
        ]);
        let found = find_themes(Path::new("/un"), Kind::Icons, &listing);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].name, "Thing");
    }

    #[test]
    fn a_source_tree_does_not_send_it_walking_through_git() {
        let listing = tree(&[
            ("/un", &["project"]),
            ("/un/project", &[".git", "src", "README.md"]),
            // If .git were walked this would be found, and it is
            // not a theme anybody wants installed.
            ("/un/project/.git", &["index.theme", "scalable"]),
            ("/un/project/src", &["Thing"]),
            ("/un/project/src/Thing", &["index.theme", "scalable"]),
        ]);
        let found = find_themes(Path::new("/un"), Kind::Icons, &listing);
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Thing"]);
    }

    #[test]
    fn an_archive_with_no_theme_in_it_finds_nothing() {
        let listing = tree(&[
            ("/un", &["project"]),
            ("/un/project", &["README.md", "LICENSE"]),
        ]);
        assert!(find_themes(Path::new("/un"), Kind::Icons, &listing).is_empty());
    }

    #[test]
    fn looking_does_not_go_on_forever() {
        // A tree deeper than anything real: it must stop rather
        // than walk it all.
        let deep: Vec<(String, Vec<String>)> = (0..50)
            .map(|level| {
                (
                    format!("/un{}", "/d".repeat(level)),
                    vec!["d".to_owned()],
                )
            })
            .collect();
        let listing = move |path: &Path| {
            let key = path.to_string_lossy().into_owned();
            deep.iter()
                .find(|(at, _)| *at == key)
                .map(|(_, inside)| inside.clone())
                .unwrap_or_default()
        };
        let found = find_themes(Path::new("/un"), Kind::Icons, &listing);
        assert!(found.is_empty());
    }

    #[test]
    fn a_cursor_pack_is_found_the_same_way() {
        let listing = tree(&[
            ("/un", &["cursors-master"]),
            ("/un/cursors-master", &["Thing-cursors"]),
            ("/un/cursors-master/Thing-cursors", &["cursors", "index.theme"]),
        ]);
        let found = find_themes(Path::new("/un"), Kind::Cursors, &listing);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Thing-cursors");
    }

    #[test]
    fn a_name_that_would_write_outside_the_themes_folder_is_refused() {
        assert!(check_name("WhiteSur-dark"));
        assert!(check_name("Thing 2"));
        assert!(!check_name(""));
        assert!(!check_name(".."));
        assert!(!check_name("../../.bashrc"));
        assert!(!check_name("a/b"));
        assert!(!check_name(".hidden"));
        assert!(!check_name("a\0b"));
    }

    #[test]
    fn installing_twice_does_not_write_over_the_first() {
        let taken = names(&["Thing"]);
        assert_eq!(free_name("Thing", &taken), "Thing 2");
        assert_eq!(free_name("Other", &taken), "Other");
        let taken = names(&["Thing", "Thing 2", "Thing 3"]);
        assert_eq!(free_name("Thing", &taken), "Thing 4");
    }

    #[test]
    fn fontconfigs_output_becomes_a_list_of_families() {
        let text = "\
Noto Sans,Noto Sans Regular
Noto Sans
DejaVu Sans,DejaVu Sans Book
Inter

.Hidden Font
Noto Sans,Noto Sans Bold
";
        let families = parse_families(text);
        // Sorted, without repeats, first name only, nothing hidden.
        assert_eq!(families, ["DejaVu Sans", "Inter", "Noto Sans"]);
    }

    #[test]
    fn each_kind_goes_where_the_desktop_looks_for_it() {
        let data = PathBuf::from("/home/someone/.local/share");
        assert_eq!(
            install_into(Kind::Icons, &data),
            PathBuf::from("/home/someone/.local/share/icons")
        );
        // Cursors live among the icons, which is where the
        // specification puts them.
        assert_eq!(
            install_into(Kind::Cursors, &data),
            install_into(Kind::Icons, &data)
        );
        assert_eq!(
            install_into(Kind::Style, &data),
            PathBuf::from("/home/someone/.local/share/themes")
        );
        assert_eq!(
            install_into(Kind::Fonts, &data),
            PathBuf::from("/home/someone/.local/share/fonts")
        );
    }

    #[test]
    fn every_kind_has_a_name_and_a_folder() {
        for kind in Kind::ALL {
            assert!(!kind.label().is_empty());
            assert!(!kind.one().is_empty());
            assert!(!kind.folder().is_empty());
        }
    }

    #[test]
    fn what_is_installed_is_read_from_the_disk_without_repeats() {
        let root = std::env::temp_dir().join(format!("bitui-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // The same theme in two places, as happens constantly.
        for base in ["one", "two"] {
            let at = root.join(base).join("Shared");
            std::fs::create_dir_all(at.join("scalable")).unwrap();
            std::fs::write(at.join("index.theme"), "[Icon Theme]\n").unwrap();
        }
        let only = root.join("one").join("Only");
        std::fs::create_dir_all(only.join("16x16")).unwrap();
        std::fs::write(only.join("index.theme"), "[Icon Theme]\n").unwrap();
        // Not a theme at all.
        std::fs::create_dir_all(root.join("one").join("Nothing")).unwrap();
        // The cursor link, which is not a theme of its own.
        std::fs::create_dir_all(root.join("one").join("default").join("cursors")).unwrap();

        let search = vec![root.join("one"), root.join("two")];
        let found = installed(Kind::Icons, &search);
        assert_eq!(found, ["Only", "Shared"]);
        assert!(installed(Kind::Cursors, &search).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod against_what_is_installed {
    use super::*;

    /// Whatever this machine actually has.
    ///
    /// Not a fixture: the rule being tested is "does this look like
    /// a theme", and the only honest check is to point it at real
    /// themes. Skips on a machine with none rather than failing,
    /// because a build server has no icon themes and that is not a
    /// bug in BitUI.
    #[test]
    fn every_theme_the_system_has_is_recognised_as_one() {
        let search = search_paths(Kind::Icons);
        let found = installed(Kind::Icons, &search);
        // Count the directories that hold an index.theme, which is
        // the weakest possible definition of a theme.
        let mut candidates = 0;
        let mut missed = Vec::new();
        for base in &search {
            let Ok(entries) = std::fs::read_dir(base) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() || !path.join("index.theme").is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                // A cursor-only theme is not an icon theme, and
                // `default` is a link to whichever one is in use.
                if name == "default" || !path.join("cursors").is_dir() {
                    candidates += 1;
                    if !found.iter().any(|held| held == name) && name != "default" {
                        missed.push(name.to_owned());
                    }
                }
            }
        }
        if candidates == 0 {
            eprintln!("no icon themes installed; skipping");
            return;
        }
        assert!(
            missed.is_empty(),
            "these are installed icon themes and were not recognised: {missed:?}"
        );
        assert!(!found.is_empty());
    }
}
