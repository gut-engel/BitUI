//! Using the icon pack the person has installed.
//!
//! BitUI draws its own icons — see [`crate::icons`] — and always
//! will, because a desktop that shows blank squares on a machine
//! with no icon theme is broken. But a drawn icon can only ever be
//! a generic one, and somebody who has installed a macOS-like pack
//! wants to see it. So the pack comes first and the drawn icons are
//! the floor beneath it.
//!
//! This is the freedesktop.org Icon Theme Specification: a theme is
//! a directory with an `index.theme` listing subdirectories, each
//! with a size and a type, and a chain of themes it inherits from,
//! ending at `hicolor`. Looking an icon up means finding the
//! subdirectory whose size best fits what is wanted, in the theme
//! or in anything it inherits.
//!
//! None of the lookup touches a renderer, so all of it is tested
//! against theme directories built in a temporary folder rather
//! than against whatever happens to be installed on the machine
//! running the tests.

use std::collections::HashMap;
use std::path::PathBuf;

/// The themes tried before whatever the desktop is set to, in order.
///
/// A person who installs one of these has gone out of their way for
/// a particular look, and that is a clearer statement of what they
/// want than a setting they have probably never opened. They are
/// all free software and packaged for every distribution.
pub const PREFERRED: &[&str] = &[
    // macOS-like, in rough order of how close they are.
    "WhiteSur-dark",
    "WhiteSur",
    "McMojave-circle-dark",
    "McMojave-circle",
    "BigSur",
    "Cupertino",
    "La-Capitaine",
    "la-capitaine-icon-theme",
];

/// What a subdirectory of a theme holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sizing {
    /// Exactly this size and no other.
    Fixed,
    /// Any size between `min` and `max`.
    Scalable,
    /// Within `threshold` of the nominal size.
    Threshold,
}

#[derive(Debug, Clone)]
struct Folder {
    path: String,
    size: i32,
    scale: i32,
    sizing: Sizing,
    min: i32,
    max: i32,
    threshold: i32,
}

impl Folder {
    /// Whether this folder holds an icon of exactly `size`.
    fn fits(&self, size: i32) -> bool {
        if self.scale != 1 {
            return false;
        }
        match self.sizing {
            Sizing::Fixed => self.size == size,
            Sizing::Scalable => size >= self.min && size <= self.max,
            Sizing::Threshold => {
                size >= self.size - self.threshold && size <= self.size + self.threshold
            }
        }
    }

    /// How far this folder's size is from `size`, for when nothing
    /// fits exactly.
    fn distance(&self, size: i32) -> i32 {
        if self.scale != 1 {
            // A 2x folder is usable but worse than a 1x one of the
            // same nominal size, so it is pushed down the order
            // rather than ruled out.
            return (self.size * self.scale - size).abs() + 1000;
        }
        match self.sizing {
            Sizing::Fixed => (self.size - size).abs(),
            Sizing::Scalable => {
                if size < self.min {
                    self.min - size
                } else if size > self.max {
                    size - self.max
                } else {
                    0
                }
            }
            Sizing::Threshold => {
                if size < self.size - self.threshold {
                    self.size - self.threshold - size
                } else if size > self.size + self.threshold {
                    size - self.size - self.threshold
                } else {
                    0
                }
            }
        }
    }
}

/// One installed theme.
#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    /// Every directory this theme lives in. A theme can be split
    /// across `/usr/share/icons` and `~/.icons`, and both halves
    /// count.
    roots: Vec<PathBuf>,
    folders: Vec<Folder>,
    inherits: Vec<String>,
}

/// Parse an `index.theme`.
///
/// A small INI dialect: `[Section]` headings and `Key=Value` lines.
/// Written by hand rather than with a parser crate because this is
/// the whole of it, and because the files in the wild have quirks —
/// trailing comments, missing keys, sections for directories that
/// do not exist — that are easier to be forgiving about here.
fn parse_index(text: &str) -> (Vec<String>, HashMap<String, Folder>, Vec<String>) {
    let mut directories: Vec<String> = Vec::new();
    let mut inherits: Vec<String> = Vec::new();
    let mut folders: HashMap<String, Folder> = HashMap::new();
    let mut section: Option<String> = None;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = Some(name.to_owned());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match section.as_deref() {
            Some("Icon Theme") => match key {
                "Directories" | "ScaledDirectories" => {
                    for part in value.split(',') {
                        let part = part.trim();
                        if !part.is_empty() && !directories.iter().any(|d| d == part) {
                            directories.push(part.to_owned());
                        }
                    }
                }
                "Inherits" => {
                    inherits.extend(
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|p| !p.is_empty())
                            .map(str::to_owned),
                    );
                }
                _ => {}
            },
            Some(name) => {
                let number = |text: &str| text.split_whitespace().next().unwrap_or("").parse().ok();
                let folder = folders.entry(name.to_owned()).or_insert_with(|| Folder {
                    path: name.to_owned(),
                    size: 0,
                    scale: 1,
                    // The specification's default when Type is
                    // absent, which many themes rely on.
                    sizing: Sizing::Threshold,
                    min: 0,
                    max: 0,
                    threshold: 2,
                });
                match key {
                    "Size" => folder.size = number(value).unwrap_or(0),
                    "Scale" => folder.scale = number(value).unwrap_or(1).max(1),
                    "MinSize" => folder.min = number(value).unwrap_or(0),
                    "MaxSize" => folder.max = number(value).unwrap_or(0),
                    "Threshold" => folder.threshold = number(value).unwrap_or(2),
                    "Type" => {
                        folder.sizing = match value.to_ascii_lowercase().as_str() {
                            "fixed" => Sizing::Fixed,
                            "scalable" => Sizing::Scalable,
                            _ => Sizing::Threshold,
                        }
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }

    // MinSize and MaxSize default to Size where they are not given.
    for folder in folders.values_mut() {
        if folder.min == 0 {
            folder.min = folder.size;
        }
        if folder.max == 0 {
            folder.max = folder.size;
        }
    }
    (directories, folders, inherits)
}

/// Where themes are installed, most specific first.
pub fn search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        // The old location, still used by anything installed by
        // hand, and the one the usual install scripts write to.
        paths.push(home.join(".icons"));
        paths.push(home.join(".local/share/icons"));
    }
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        let at = data.join("icons");
        if !paths.contains(&at) {
            paths.push(at);
        }
    }
    for base in std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned())
        .split(':')
    {
        if base.is_empty() {
            continue;
        }
        let at = PathBuf::from(base).join("icons");
        if !paths.contains(&at) {
            paths.push(at);
        }
    }
    paths
}

/// Load a theme by name from these search paths.
pub fn load(name: &str, search: &[PathBuf]) -> Option<Theme> {
    let mut roots = Vec::new();
    let mut index = None;
    for base in search {
        let at = base.join(name);
        if !at.is_dir() {
            continue;
        }
        roots.push(at.clone());
        if index.is_none() {
            if let Ok(text) = std::fs::read_to_string(at.join("index.theme")) {
                index = Some(text);
            }
        }
    }
    if roots.is_empty() {
        return None;
    }
    let (directories, mut folders, inherits) = match &index {
        Some(text) => parse_index(text),
        // A directory with no index: still usable if its layout is
        // the ordinary `48x48/places` one, which is worked out by
        // looking rather than by reading.
        None => (Vec::new(), HashMap::new(), Vec::new()),
    };

    let mut ordered: Vec<Folder> = Vec::new();
    for directory in &directories {
        if let Some(folder) = folders.remove(directory) {
            ordered.push(folder);
        }
    }
    if ordered.is_empty() {
        ordered = guess_folders(&roots);
    }

    Some(Theme {
        name: name.to_owned(),
        roots,
        folders: ordered,
        inherits,
    })
}

/// Work out a theme's folders by looking at them.
///
/// For a theme shipped without an `index.theme`, which happens with
/// hand-made and hand-installed ones. Only the `<size>x<size>/...`
/// and `scalable/...` layouts, which is what such themes use.
fn guess_folders(roots: &[PathBuf]) -> Vec<Folder> {
    let mut found = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for outer in entries.flatten() {
            let Some(name) = outer.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !outer.path().is_dir() {
                continue;
            }
            let (size, sizing) = if name == "scalable" {
                (128, Sizing::Scalable)
            } else if let Some((w, h)) = name.split_once('x') {
                match (w.parse::<i32>(), h.parse::<i32>()) {
                    (Ok(w), Ok(h)) if w == h && w > 0 => (w, Sizing::Fixed),
                    _ => continue,
                }
            } else {
                continue;
            };
            let Ok(inner) = std::fs::read_dir(outer.path()) else {
                continue;
            };
            for category in inner.flatten() {
                let Some(category) = category.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                found.push(Folder {
                    path: format!("{name}/{category}"),
                    size,
                    scale: 1,
                    sizing,
                    min: if sizing == Sizing::Scalable { 8 } else { size },
                    max: if sizing == Sizing::Scalable { 512 } else { size },
                    threshold: 2,
                });
            }
        }
    }
    found
}

/// The file extensions tried, best first.
///
/// SVG before PNG: it is sharp at whatever size is asked for, and
/// almost every theme written in the last decade ships it.
const EXTENSIONS: [&str; 3] = ["svg", "png", "xpm"];

impl Theme {
    /// Find `name` at `size` in this theme alone, not its parents.
    fn find_here(&self, name: &str, size: i32) -> Option<PathBuf> {
        // An exact fit first, as the specification asks.
        for folder in self.folders.iter().filter(|f| f.fits(size)) {
            if let Some(path) = self.look_in(folder, name) {
                return Some(path);
            }
        }
        // Then the closest, which is what makes a theme with only
        // 24px and 48px folders work at 32.
        let mut candidates: Vec<&Folder> = self.folders.iter().collect();
        candidates.sort_by_key(|folder| folder.distance(size));
        for folder in candidates {
            if let Some(path) = self.look_in(folder, name) {
                return Some(path);
            }
        }
        None
    }

    fn look_in(&self, folder: &Folder, name: &str) -> Option<PathBuf> {
        for root in &self.roots {
            for extension in EXTENSIONS {
                let path = root.join(&folder.path).join(format!("{name}.{extension}"));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        None
    }
}

/// Every installed theme, by name, so inheritance can be followed.
pub struct Themes {
    loaded: HashMap<String, Option<Theme>>,
    search: Vec<PathBuf>,
    /// The theme asked for, and then its parents, in order.
    chain: Vec<String>,
}

impl Themes {
    /// Set up with `wanted` first, or the best installed one.
    pub fn new(wanted: Option<&str>, search: Vec<PathBuf>) -> Self {
        let mut themes = Themes {
            loaded: HashMap::new(),
            search,
            chain: Vec::new(),
        };
        let start = wanted
            .map(str::to_owned)
            .filter(|name| themes.get(name).is_some())
            .or_else(|| themes.best())
            .unwrap_or_else(|| "hicolor".to_owned());
        themes.chain = themes.chain_from(&start);
        themes
    }

    /// Which theme to use when nobody has said.
    ///
    /// A macOS-like one if it is installed, since someone who put it
    /// there wants to see it; otherwise whatever the desktop is set
    /// to; otherwise the one every system has.
    pub fn best(&mut self) -> Option<String> {
        for name in PREFERRED {
            if self.get(name).is_some() {
                return Some((*name).to_owned());
            }
        }
        for name in desktop_themes() {
            if self.get(&name).is_some() {
                return Some(name);
            }
        }
        for name in ["Adwaita", "breeze", "Papirus", "hicolor"] {
            if self.get(name).is_some() {
                return Some(name.to_owned());
            }
        }
        None
    }

    fn get(&mut self, name: &str) -> Option<&Theme> {
        if !self.loaded.contains_key(name) {
            let theme = load(name, &self.search);
            self.loaded.insert(name.to_owned(), theme);
        }
        self.loaded.get(name).and_then(|theme| theme.as_ref())
    }

    /// A theme and everything it inherits, breadth first, without
    /// repeats and without looping.
    fn chain_from(&mut self, start: &str) -> Vec<String> {
        let mut order = Vec::new();
        let mut queue = vec![start.to_owned()];
        while let Some(name) = queue.pop() {
            if order.contains(&name) {
                continue;
            }
            let Some(theme) = self.get(&name) else {
                continue;
            };
            // Cloned so the borrow of self ends before the
            // recursion continues.
            let parents = theme.inherits.clone();
            order.push(name);
            // Reversed, so the first-named parent is tried first
            // once the stack is unwound.
            for parent in parents.into_iter().rev() {
                queue.push(parent);
            }
        }
        // hicolor is the floor under every theme, whether or not it
        // is named.
        if !order.iter().any(|name| name == "hicolor") {
            order.push("hicolor".to_owned());
        }
        order
    }

    /// The name of the theme in use.
    pub fn name(&self) -> &str {
        self.chain.first().map(String::as_str).unwrap_or("hicolor")
    }

    /// Find the first of `names` that exists, at `size`.
    ///
    /// Several names because icon naming is not quite standard:
    /// `application-pdf` is what the specification says and
    /// `application-x-pdf` is what half the themes ship, and
    /// trying both is cheaper than being wrong.
    pub fn find(&mut self, names: &[&str], size: i32) -> Option<PathBuf> {
        // The whole chain is searched for one name before moving to
        // the next, so a theme's own generic icon beats a parent
        // theme's specific one — which is what keeps a themed
        // desktop looking like one theme.
        for name in names {
            let chain = self.chain.clone();
            for theme in chain {
                if let Some(found) = self.get(&theme).and_then(|t| t.find_here(name, size)) {
                    return Some(found);
                }
            }
        }
        None
    }
}

/// What the desktop says its icon theme is.
///
/// Read from the GTK and KDE settings files rather than through a
/// settings daemon: this is one read of a small file, against a
/// D-Bus round trip and a dependency.
fn desktop_themes() -> Vec<String> {
    let mut found = Vec::new();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return found;
    };
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));

    for (file, key) in [
        (config.join("gtk-4.0/settings.ini"), "gtk-icon-theme-name"),
        (config.join("gtk-3.0/settings.ini"), "gtk-icon-theme-name"),
        (home.join(".gtkrc-2.0"), "gtk-icon-theme-name"),
        (config.join("kdeglobals"), "Theme"),
    ] {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            let Some((found_key, value)) = line.split_once('=') else {
                continue;
            };
            if found_key.trim() != key {
                continue;
            }
            let value = value.trim().trim_matches('"');
            if !value.is_empty() && !found.iter().any(|seen| seen == value) {
                found.push(value.to_owned());
            }
        }
    }
    found
}

/// The icon names for a kind of entry, best first.
///
/// The standard names from the Icon Naming Specification, with the
/// common variations after them.
pub fn names_for(kind: crate::entry::Kind, extension: &str, is_dir: bool) -> Vec<&'static str> {
    use crate::entry::Kind;
    if is_dir {
        return vec!["folder", "inode-directory", "folder-blue"];
    }
    // A few extensions are worth a picture of their own, because
    // they are the ones people have a great many of.
    let specific: &[&str] = match extension {
        "pdf" => &["application-pdf", "application-x-pdf", "gnome-mime-application-pdf"],
        "txt" | "log" => &["text-x-generic", "text-plain"],
        "md" => &["text-markdown", "text-x-markdown", "text-x-generic"],
        "html" | "htm" => &["text-html", "text-x-generic"],
        "zip" | "gz" | "xz" | "bz2" | "zst" | "7z" | "rar" | "tar" | "tgz" => {
            &["package-x-generic", "application-x-archive", "application-zip"]
        }
        "iso" => &["application-x-cd-image", "media-optical", "package-x-generic"],
        "deb" | "rpm" | "pkg" => &["package-x-generic", "application-x-deb"],
        "doc" | "docx" | "odt" => &["x-office-document", "application-msword"],
        "xls" | "xlsx" | "ods" | "csv" => &["x-office-spreadsheet", "text-csv"],
        "ppt" | "pptx" | "odp" => &["x-office-presentation"],
        "svg" => &["image-svg+xml", "image-x-generic"],
        "ttf" | "otf" | "woff" | "woff2" => &["font-x-generic", "application-x-font-ttf"],
        _ => &[],
    };
    let generic: &[&str] = match kind {
        Kind::Folder => &["folder", "inode-directory"],
        Kind::Image => &["image-x-generic", "image"],
        Kind::Audio => &["audio-x-generic", "audio"],
        Kind::Video => &["video-x-generic", "video"],
        Kind::Document => &["text-x-generic", "text"],
        Kind::Archive => &["package-x-generic", "application-x-archive"],
        Kind::Code => &["text-x-script", "text-x-source", "text-x-generic"],
        Kind::Program => &["application-x-executable", "system-run"],
        Kind::Link => &["emblem-symbolic-link", "text-x-generic"],
        Kind::Other => &["text-x-generic", "application-x-generic", "unknown"],
    };
    let mut names: Vec<&'static str> = specific.to_vec();
    names.extend_from_slice(generic);
    // The last resort every theme is required to have.
    names.push("text-x-generic");
    names
}

/// The icon names for a sidebar place.
pub fn names_for_place(sort: crate::places::Sort) -> Vec<&'static str> {
    use crate::places::Sort;
    match sort {
        Sort::Home => vec!["user-home", "folder-home", "go-home"],
        Sort::Desktop => vec!["user-desktop", "folder-desktop"],
        Sort::Documents => vec!["folder-documents", "user-documents"],
        Sort::Downloads => vec!["folder-download", "folder-downloads", "user-download"],
        Sort::Music => vec!["folder-music", "user-music", "audio-x-generic"],
        Sort::Pictures => vec!["folder-pictures", "user-pictures", "image-x-generic"],
        Sort::Videos => vec!["folder-videos", "user-videos", "video-x-generic"],
        Sort::Trash => vec!["user-trash", "user-trash-full", "edit-delete"],
        Sort::Computer => vec!["computer", "drive-harddisk"],
        Sort::Disk => vec!["drive-removable-media", "drive-harddisk", "media-removable"],
        Sort::Server => vec!["network-server", "folder-remote", "network-workgroup"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A theme built in a temporary directory.
    struct Installed(PathBuf);

    impl Installed {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "bitui-theme-{}-{label}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("a directory");
            Installed(path)
        }

        /// Write a theme with an index and some icons.
        fn theme(&self, name: &str, index: &str, icons: &[&str]) -> &Self {
            let at = self.0.join(name);
            fs::create_dir_all(&at).expect("a theme");
            fs::write(at.join("index.theme"), index).expect("an index");
            for icon in icons {
                let path = at.join(icon);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).expect("a folder");
                }
                fs::write(&path, b"<svg/>").expect("an icon");
            }
            self
        }

        fn search(&self) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const INDEX: &str = "\
[Icon Theme]
Name=Test
Directories=16x16/places,24x24/mimetypes,48x48/mimetypes,scalable/mimetypes
Inherits=Parent,hicolor

[16x16/places]
Size=16
Type=Fixed
Context=Places

[24x24/mimetypes]
Size=24
Type=Fixed

[48x48/mimetypes]
Size=48
Type=Fixed

[scalable/mimetypes]
Size=128
MinSize=8
MaxSize=512
Type=Scalable
";

    #[test]
    fn an_index_is_read_the_way_the_specification_says() {
        let (directories, folders, inherits) = parse_index(INDEX);
        assert_eq!(
            directories,
            [
                "16x16/places",
                "24x24/mimetypes",
                "48x48/mimetypes",
                "scalable/mimetypes"
            ]
        );
        assert_eq!(inherits, ["Parent", "hicolor"]);
        assert_eq!(folders["24x24/mimetypes"].size, 24);
        assert_eq!(folders["24x24/mimetypes"].sizing, Sizing::Fixed);
        let scalable = &folders["scalable/mimetypes"];
        assert_eq!(scalable.sizing, Sizing::Scalable);
        assert_eq!((scalable.min, scalable.max), (8, 512));
    }

    #[test]
    fn a_folder_with_no_type_is_a_threshold_folder() {
        // The specification's default, which real themes rely on.
        let (_, folders, _) = parse_index("[Icon Theme]\nDirectories=a\n\n[a]\nSize=32\n");
        assert_eq!(folders["a"].sizing, Sizing::Threshold);
        assert_eq!(folders["a"].threshold, 2);
        // MinSize and MaxSize default to Size.
        assert_eq!((folders["a"].min, folders["a"].max), (32, 32));
    }

    #[test]
    fn a_broken_index_does_not_stop_the_rest_being_read() {
        let text = "\
# a comment
nonsense without an equals
[Icon Theme]
Directories=a,,  b  ,a
Inherits=

[a]
Size=not a number
Scale=0

[b]
Size=48 ; with a trailing comment
";
        let (directories, folders, inherits) = parse_index(text);
        // Blank entries dropped, repeats dropped, spaces trimmed.
        assert_eq!(directories, ["a", "b"]);
        assert!(inherits.is_empty());
        assert_eq!(folders["a"].size, 0);
        // A scale of zero would divide by nothing later.
        assert_eq!(folders["a"].scale, 1);
        assert_eq!(folders["b"].size, 48);
    }

    #[test]
    fn an_icon_is_found_at_the_size_asked_for() {
        let installed = Installed::new("exact");
        installed.theme(
            "Test",
            INDEX,
            &["24x24/mimetypes/text-x-generic.svg", "48x48/mimetypes/text-x-generic.svg"],
        );
        let mut themes = Themes::new(Some("Test"), installed.search());
        let at = themes.find(&["text-x-generic"], 24).expect("an icon");
        assert!(at.to_string_lossy().contains("24x24"), "{at:?}");
        let at = themes.find(&["text-x-generic"], 48).expect("an icon");
        assert!(at.to_string_lossy().contains("48x48"), "{at:?}");
    }

    #[test]
    fn a_size_with_no_folder_of_its_own_gets_the_closest_one() {
        let installed = Installed::new("closest");
        installed.theme(
            "Test",
            // Only 16 and 48, so 20 and 40 have to land somewhere.
            "[Icon Theme]\nName=T\nDirectories=16x16/m,48x48/m\n\n[16x16/m]\nSize=16\nType=Fixed\n\n[48x48/m]\nSize=48\nType=Fixed\n",
            &["16x16/m/thing.svg", "48x48/m/thing.svg"],
        );
        let mut themes = Themes::new(Some("Test"), installed.search());
        assert!(themes
            .find(&["thing"], 18)
            .unwrap()
            .to_string_lossy()
            .contains("16x16"));
        assert!(themes
            .find(&["thing"], 40)
            .unwrap()
            .to_string_lossy()
            .contains("48x48"));
    }

    #[test]
    fn a_scalable_folder_answers_for_any_size_in_its_range() {
        let installed = Installed::new("scalable");
        installed.theme("Test", INDEX, &["scalable/mimetypes/thing.svg"]);
        let mut themes = Themes::new(Some("Test"), installed.search());
        for size in [8, 16, 64, 300, 512] {
            assert!(
                themes.find(&["thing"], size).is_some(),
                "nothing found at {size}"
            );
        }
    }

    #[test]
    fn a_theme_falls_back_to_the_one_it_inherits() {
        let installed = Installed::new("inherit");
        installed.theme("Test", INDEX, &["24x24/mimetypes/only-child.svg"]);
        installed.theme(
            "Parent",
            "[Icon Theme]\nName=P\nDirectories=24x24/m\n\n[24x24/m]\nSize=24\nType=Fixed\n",
            &["24x24/m/only-parent.svg"],
        );
        let mut themes = Themes::new(Some("Test"), installed.search());
        assert!(themes.find(&["only-child"], 24).is_some());
        let parent = themes.find(&["only-parent"], 24).expect("the parent's");
        assert!(parent.to_string_lossy().contains("Parent"), "{parent:?}");
        assert!(themes.find(&["nowhere-at-all"], 24).is_none());
    }

    #[test]
    fn a_themes_own_icon_beats_an_inherited_one() {
        let installed = Installed::new("beats");
        installed.theme("Test", INDEX, &["24x24/mimetypes/shared.svg"]);
        installed.theme(
            "Parent",
            "[Icon Theme]\nName=P\nDirectories=24x24/m\n\n[24x24/m]\nSize=24\nType=Fixed\n",
            &["24x24/m/shared.svg"],
        );
        let mut themes = Themes::new(Some("Test"), installed.search());
        let found = themes.find(&["shared"], 24).expect("an icon");
        assert!(
            found.to_string_lossy().contains("Test"),
            "the theme's own should win: {found:?}"
        );
    }

    #[test]
    fn a_theme_that_inherits_itself_does_not_hang() {
        let installed = Installed::new("loop");
        installed.theme(
            "A",
            "[Icon Theme]\nName=A\nInherits=B\nDirectories=24x24/m\n\n[24x24/m]\nSize=24\n",
            &[],
        );
        installed.theme(
            "B",
            "[Icon Theme]\nName=B\nInherits=A\nDirectories=24x24/m\n\n[24x24/m]\nSize=24\n",
            &["24x24/m/thing.svg"],
        );
        // If the chain looped this would never return.
        let mut themes = Themes::new(Some("A"), installed.search());
        assert!(themes.find(&["thing"], 24).is_some());
    }

    #[test]
    fn the_names_tried_are_the_standard_ones() {
        use crate::entry::Kind;
        let folder = names_for(Kind::Folder, "", true);
        assert_eq!(folder[0], "folder");

        let pdf = names_for(Kind::Document, "pdf", false);
        assert_eq!(pdf[0], "application-pdf");
        // And it still ends somewhere every theme has.
        assert_eq!(*pdf.last().unwrap(), "text-x-generic");

        assert_eq!(names_for(Kind::Image, "png", false)[0], "image-x-generic");
        assert_eq!(names_for(Kind::Code, "rs", false)[0], "text-x-script");
        assert!(names_for(Kind::Archive, "zip", false).contains(&"package-x-generic"));
    }

    #[test]
    fn every_kind_and_every_place_asks_for_something() {
        use crate::entry::Kind;
        use crate::places::Sort;
        for kind in [
            Kind::Folder,
            Kind::Link,
            Kind::Image,
            Kind::Audio,
            Kind::Video,
            Kind::Document,
            Kind::Archive,
            Kind::Code,
            Kind::Program,
            Kind::Other,
        ] {
            let names = names_for(kind, "", false);
            assert!(!names.is_empty(), "{kind:?} asks for nothing");
            assert!(names.iter().all(|name| !name.is_empty()));
        }
        for sort in [
            Sort::Home,
            Sort::Desktop,
            Sort::Documents,
            Sort::Downloads,
            Sort::Music,
            Sort::Pictures,
            Sort::Videos,
            Sort::Trash,
            Sort::Computer,
            Sort::Disk,
            Sort::Server,
        ] {
            assert!(!names_for_place(sort).is_empty(), "{sort:?} asks for nothing");
        }
    }

    #[test]
    fn a_theme_with_no_index_is_worked_out_by_looking() {
        let installed = Installed::new("noindex");
        let at = installed.0.join("Handmade");
        for folder in ["16x16/mimetypes", "48x48/mimetypes", "scalable/places"] {
            fs::create_dir_all(at.join(folder)).unwrap();
        }
        fs::write(at.join("48x48/mimetypes/thing.png"), b"x").unwrap();
        fs::write(at.join("scalable/places/folder.svg"), b"<svg/>").unwrap();

        let mut themes = Themes::new(Some("Handmade"), installed.search());
        assert!(themes.find(&["thing"], 48).is_some());
        assert!(themes.find(&["folder"], 32).is_some());
    }

    /// Whatever is actually installed on this machine is usable.
    ///
    /// Not a test of any one theme — the machine running this may
    /// have none, or one nobody here has heard of. It checks the
    /// rule: if a theme is installed, the icons a file manager
    /// needs come out of it. A bare machine skips, rather than
    /// failing for having nothing installed.
    #[test]
    fn an_installed_theme_answers_for_the_icons_a_file_manager_needs() {
        let search = search_paths();
        let mut themes = Themes::new(None, search);
        if themes.find(&["folder"], 48).is_none() {
            // No usable theme here: BitUI draws its own, which the
            // icons module tests.
            return;
        }
        for names in [
            vec!["folder"],
            vec!["text-x-generic"],
            vec!["image-x-generic"],
            vec!["audio-x-generic"],
            vec!["video-x-generic"],
            vec!["package-x-generic"],
            vec!["application-x-executable"],
            vec!["user-home"],
        ] {
            assert!(
                themes.find(&names, 48).is_some(),
                "{} is missing from {}",
                names[0],
                themes.name()
            );
        }
    }

    #[test]
    fn nothing_installed_is_not_a_crash() {
        let installed = Installed::new("empty");
        let mut themes = Themes::new(None, installed.search());
        assert!(themes.find(&["folder"], 24).is_none());
        // And it still names something, so callers have no special
        // case.
        assert!(!themes.name().is_empty());
    }

    #[test]
    fn a_macos_like_theme_is_chosen_over_the_rest_when_it_is_installed() {
        let installed = Installed::new("preferred");
        let simple = "[Icon Theme]\nName=X\nDirectories=48x48/m\n\n[48x48/m]\nSize=48\nType=Fixed\n";
        installed.theme("Adwaita", simple, &["48x48/m/thing.svg"]);
        installed.theme("WhiteSur", simple, &["48x48/m/thing.svg"]);

        let themes = Themes::new(None, installed.search());
        assert_eq!(themes.name(), "WhiteSur");
        // And asking for one by name still overrides that.
        let named = Themes::new(Some("Adwaita"), installed.search());
        assert_eq!(named.name(), "Adwaita");
    }

    #[test]
    fn asking_for_a_theme_that_is_not_installed_falls_back() {
        let installed = Installed::new("missing");
        installed.theme(
            "Adwaita",
            "[Icon Theme]\nName=A\nDirectories=48x48/m\n\n[48x48/m]\nSize=48\nType=Fixed\n",
            &["48x48/m/thing.svg"],
        );
        let themes = Themes::new(Some("NotInstalled"), installed.search());
        assert_eq!(
            themes.name(),
            "Adwaita",
            "it should fall back rather than show nothing"
        );
    }
}
