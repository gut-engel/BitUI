//! Putting a theme on the disk.
//!
//! The decisions — what a theme looks like, where it goes, what it
//! will be called — are in [`crate::themes`] and are tested there.
//! What is left here is the doing: unpack into a scratch directory,
//! find the theme inside it, move it into place, and tidy up. Kept
//! small on purpose, because this is the part that writes to
//! somebody's home directory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::themes::{self, Kind, Package};

/// What went wrong, in words meant for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NotThere,
    /// Neither an archive nor a folder this knows what to do with.
    NotAPackage(String),
    /// The program that unpacks it is not installed.
    Missing(String),
    /// It unpacked, and there was no theme inside.
    NothingInIt(Kind),
    Failed(String),
}

impl Trouble {
    pub fn message(&self) -> String {
        match self {
            Trouble::NotThere => "There is nothing at that path.".to_owned(),
            Trouble::NotAPackage(name) => {
                format!("{name} is not a theme, an archive or a folder.")
            }
            Trouble::Missing(program) => {
                format!("{program} is not installed, so this cannot be unpacked.")
            }
            Trouble::NothingInIt(kind) => format!(
                "No {} were found inside it.",
                kind.label().to_lowercase()
            ),
            Trouble::Failed(why) => why.clone(),
        }
    }
}

fn failed(what: &str, error: io::Error) -> Trouble {
    let why = match error.kind() {
        io::ErrorKind::PermissionDenied => "you do not have permission".to_owned(),
        io::ErrorKind::StorageFull => "the disk is full".to_owned(),
        _ => error.to_string(),
    };
    Trouble::Failed(format!("{what}: {why}"))
}

/// Install whatever is at `path` as a theme of `kind`.
///
/// Returns the names it installed under, which may be several: a
/// pack of six colours is six themes and installing one of them
/// would be the wrong answer.
/// `data` is the data home to install into — passed in rather than
/// read from the environment, so a test can never write into a real
/// home directory and two tests can never fight over one variable.
pub fn from_path(path: &Path, kind: Kind, data: &Path) -> Result<Vec<String>, Trouble> {
    if !path.exists() {
        return Err(Trouble::NotThere);
    }
    let destination = themes::install_into(kind, data);
    fs::create_dir_all(&destination).map_err(|e| failed("Could not make the themes folder", e))?;

    // A bare font file is just copied: there is nothing to unpack
    // and nothing to look inside.
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if path.is_file() && kind == Kind::Fonts && themes::is_font_file(&name) {
        let into = destination.join(&name);
        fs::copy(path, &into).map_err(|e| failed("Could not copy the font", e))?;
        refresh_fonts();
        return Ok(vec![name]);
    }

    if path.is_dir() {
        return place(path, kind, &destination);
    }

    let Some(package) = themes::package_of(&name) else {
        return Err(Trouble::NotAPackage(name));
    };
    let scratch = Scratch::new()?;
    let (program, args) = themes::unpack_command(path, &scratch.0, package)
        .ok_or_else(|| Trouble::NotAPackage(name.clone()))?;
    match run(&program, &args) {
        Ok(true) => {}
        Ok(false) => {
            return Err(Trouble::Failed(format!(
                "{program} could not open {name}"
            )))
        }
        Err(_) => return Err(Trouble::Missing(program)),
    }
    place(&scratch.0, kind, &destination)
}

/// Find the themes under `root` and move them into `destination`.
fn place(root: &Path, kind: Kind, destination: &Path) -> Result<Vec<String>, Trouble> {
    let found = themes::find_themes(root, kind, &|at: &Path| {
        fs::read_dir(at)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default()
    });
    if found.is_empty() {
        return Err(Trouble::NothingInIt(kind));
    }

    let mut taken: Vec<String> = fs::read_dir(destination)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();

    let mut installed = Vec::new();
    for theme in found {
        if !themes::check_name(&theme.name) {
            continue;
        }
        let name = themes::free_name(&theme.name, &taken);
        let into = destination.join(&name);
        // A rename where it can — the scratch directory is usually
        // on the same filesystem — and a copy where it cannot.
        let moved = fs::rename(&theme.at, &into).is_ok();
        if !moved {
            copy_tree(&theme.at, &into).map_err(|e| failed("Could not install the theme", e))?;
        }
        taken.push(name.clone());
        installed.push(name);
    }
    if installed.is_empty() {
        return Err(Trouble::NothingInIt(kind));
    }
    if kind == Kind::Fonts {
        refresh_fonts();
    }
    Ok(installed)
}

/// Remove an installed theme.
///
/// Only from the person's own data directory: a theme installed by
/// the package manager is not Settings' to delete, and trying would
/// either fail or need root.
pub fn remove(name: &str, kind: Kind, data: &Path) -> Result<(), Trouble> {
    if !themes::check_name(name) {
        return Err(Trouble::Failed("that is not a theme name".to_owned()));
    }
    let at = themes::install_into(kind, data).join(name);
    if !at.is_dir() {
        return Err(Trouble::Failed(format!(
            "{name} was not installed here, so it cannot be removed"
        )));
    }
    fs::remove_dir_all(&at).map_err(|e| failed("Could not remove it", e))?;
    Ok(())
}

/// Copy a directory and everything under it.
///
/// Iterative, so a deep tree cannot overflow the stack, and links
/// are copied as links rather than followed.
fn copy_tree(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    let mut pending = vec![(source.to_path_buf(), target.to_path_buf())];
    while let Some((from, to)) = pending.pop() {
        for entry in fs::read_dir(&from)?.flatten() {
            let child = entry.path();
            let Some(name) = child.file_name() else {
                continue;
            };
            let into = to.join(name);
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                #[cfg(unix)]
                {
                    let points_at = fs::read_link(&child)?;
                    let _ = fs::remove_file(&into);
                    std::os::unix::fs::symlink(points_at, &into)?;
                }
                #[cfg(not(unix))]
                {
                    fs::copy(&child, &into)?;
                }
            } else if kind.is_dir() {
                fs::create_dir_all(&into)?;
                pending.push((child, into));
            } else {
                fs::copy(&child, &into)?;
            }
        }
    }
    Ok(())
}

/// Tell fontconfig a font appeared.
///
/// Best effort: without it the font is there but nothing will list
/// it until the next login, and with no fontconfig there is nothing
/// to tell.
fn refresh_fonts() {
    let _ = std::process::Command::new("fc-cache")
        .arg("-f")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

fn run(program: &str, args: &[String]) -> io::Result<bool> {
    Ok(std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?
        .success())
}

/// A directory to unpack into, removed when it goes out of scope.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, Trouble> {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache"))
            })
            .unwrap_or_else(std::env::temp_dir);
        let at = base.join(format!(
            "bitui-settings/unpack-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&at).map_err(|e| failed("Could not make a scratch folder", e))?;
        Ok(Scratch(at))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Fetch a theme from a source and install it.
pub fn from_listing(
    listing: &crate::store::Listing,
    kind: Kind,
    data: &Path,
) -> Result<Vec<String>, Trouble> {
    let Some(file) = listing.best_file() else {
        return Err(Trouble::NotAPackage(listing.name.clone()));
    };
    let scratch = Scratch::new()?;
    // The name from the site decides nothing but the extension:
    // a `downloadname` of `../../.bashrc` must not write there.
    let extension = themes::package_of(&file.name)
        .map(|package| match package {
            Package::Zip => "zip",
            Package::Font => "ttf",
            Package::Tar => "tar",
        })
        .unwrap_or("tar");
    let at = scratch.0.join(format!("download.{extension}"));

    crate::store::download(file, &at).map_err(|failed| Trouble::Failed(failed.message()))?;
    from_path(&at, kind, data)
}


/// Tell the rest of the session what the themes are.
///
/// A theme nothing reads is not a theme, and the toolkits do not
/// read BitUI's config file. GTK 3 and GTK 4 read
/// `settings.ini`, XCursor reads `~/.icons/default/index.theme`, and
/// GNOME-flavoured applications read the `gsettings` database. All
/// four are written, because which of them matters depends on what
/// the person has installed.
///
/// Only ever called with `manage` on. Takes the config directory so
/// a test can never write into a real one.
pub fn publish_into(settings: &crate::model::Settings, config: &Path) -> Vec<String> {
    let mut trouble = Vec::new();
    let keys = gtk_settings(settings);

    for version in ["gtk-3.0", "gtk-4.0"] {
        let directory = config.join(version);
        let file = directory.join("settings.ini");
        let existing = fs::read_to_string(&file).unwrap_or_default();
        let merged = merge_ini(&existing, "Settings", &keys);
        if let Err(error) = fs::create_dir_all(&directory).and_then(|()| fs::write(&file, merged)) {
            trouble.push(format!("{version}: {error}"));
        }
    }

    // XCursor finds the cursor theme through a theme named
    // `default` that inherits from the real one. This is the only
    // way an X11 or XWayland client learns about it.
    if !settings.cursor_theme.trim().is_empty() {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let directory = home.join(".icons/default");
            let body = format!(
                "[Icon Theme]\nName=default\nComment=Set by BitUI\nInherits={}\n",
                settings.cursor_theme.trim()
            );
            if let Err(error) =
                fs::create_dir_all(&directory).and_then(|()| fs::write(directory.join("index.theme"), body))
            {
                trouble.push(format!("cursor theme: {error}"));
            }
        }
    }

    // And gsettings, for whatever reads that. Best effort: a system
    // without it is not broken, it simply has nothing listening.
    for (key, value) in gsettings_keys(settings) {
        let _ = std::process::Command::new("gsettings")
            .args(["set", "org.gnome.desktop.interface", &key, &value])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    trouble
}

/// The config directory, `$XDG_CONFIG_HOME` or `~/.config`.
pub fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}

/// Publish into the real config directory.
pub fn publish(settings: &crate::model::Settings) {
    let Some(config) = config_home() else {
        return;
    };
    for trouble in publish_into(settings, &config) {
        tracing::warn!("could not publish a theme setting: {trouble}");
    }
}

/// What goes in a GTK `settings.ini`.
///
/// Only the keys that are actually set: writing
/// `gtk-icon-theme-name=` empty would override whatever the system
/// had chosen with nothing, which is worse than saying nothing.
pub fn gtk_settings(settings: &crate::model::Settings) -> Vec<(String, String)> {
    let mut keys = Vec::new();
    let mut set = |key: &str, value: &str| {
        if !value.trim().is_empty() {
            keys.push((key.to_owned(), value.trim().to_owned()));
        }
    };
    set("gtk-icon-theme-name", &settings.icon_theme);
    set("gtk-theme-name", &settings.style_theme);
    set("gtk-cursor-theme-name", &settings.cursor_theme);
    if !settings.cursor_theme.trim().is_empty() {
        keys.push((
            "gtk-cursor-theme-size".to_owned(),
            settings.cursor_size.to_string(),
        ));
    }
    if !settings.interface_font.trim().is_empty() {
        // GTK wants the family and the size as one string.
        keys.push((
            "gtk-font-name".to_owned(),
            format!("{} {}", settings.interface_font.trim(), settings.font_size),
        ));
    }
    // Dark follows the appearance setting, so an application's own
    // chrome matches the desktop.
    keys.push((
        "gtk-application-prefer-dark-theme".to_owned(),
        if settings.theme == crate::model::Theme::Light {
            "0".to_owned()
        } else {
            "1".to_owned()
        },
    ));
    keys
}

/// The same settings, under the names gsettings uses.
pub fn gsettings_keys(settings: &crate::model::Settings) -> Vec<(String, String)> {
    let mut keys = Vec::new();
    if !settings.icon_theme.trim().is_empty() {
        keys.push(("icon-theme".to_owned(), settings.icon_theme.trim().to_owned()));
    }
    if !settings.style_theme.trim().is_empty() {
        keys.push(("gtk-theme".to_owned(), settings.style_theme.trim().to_owned()));
    }
    if !settings.cursor_theme.trim().is_empty() {
        keys.push((
            "cursor-theme".to_owned(),
            settings.cursor_theme.trim().to_owned(),
        ));
        keys.push(("cursor-size".to_owned(), settings.cursor_size.to_string()));
    }
    if !settings.interface_font.trim().is_empty() {
        keys.push((
            "font-name".to_owned(),
            format!("{} {}", settings.interface_font.trim(), settings.font_size),
        ));
    }
    keys
}

/// Put `keys` into `section` of an ini file, keeping everything else.
///
/// Somebody's `settings.ini` has their own settings in it. Replacing
/// the file would throw away their font hinting, their scaling and
/// whatever else they have set, so each key is replaced in place and
/// the rest of the file is left exactly as it was — comments,
/// spacing, other sections and all.
pub fn merge_ini(existing: &str, section: &str, keys: &[(String, String)]) -> String {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();

    // Where the section is, and where it ends.
    let start = lines
        .iter()
        .position(|line| line.trim() == header);
    let (start, mut end) = match start {
        Some(start) => {
            let end = lines
                .iter()
                .enumerate()
                .skip(start + 1)
                .find(|(_, line)| line.trim().starts_with('['))
                .map(|(at, _)| at)
                .unwrap_or(lines.len());
            (start, end)
        }
        None => {
            // No such section: add it at the end.
            if !lines.is_empty() && !lines.last().is_some_and(|line| line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header.clone());
            (lines.len() - 1, lines.len())
        }
    };

    for (key, value) in keys {
        let line = format!("{key}={value}");
        let existing = lines
            .iter()
            .enumerate()
            .take(end)
            .skip(start + 1)
            .find(|(_, candidate)| {
                candidate
                    .split_once('=')
                    .is_some_and(|(name, _)| name.trim() == key)
            })
            .map(|(at, _)| at);
        match existing {
            Some(at) => lines[at] = line,
            None => {
                // Just inside the section, after the last key of it,
                // so added keys stay together.
                lines.insert(end, line);
                end += 1;
            }
        }
    }

    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(label: &str) -> Self {
            let at = std::env::temp_dir().join(format!(
                "bitui-install-{}-{label}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).expect("a sandbox");
            Sandbox(at)
        }
        /// An icon theme on disk.
        fn theme(&self, at: &str) -> PathBuf {
            let path = self.0.join(at);
            fs::create_dir_all(path.join("scalable")).expect("a theme");
            fs::write(path.join("index.theme"), "[Icon Theme]\nName=T\n").expect("an index");
            fs::write(path.join("scalable/thing.svg"), "<svg/>").expect("an icon");
            path
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }


    #[test]
    fn merging_keeps_everything_that_was_already_in_the_file() {
        let existing = "\
# My own settings, do not touch
[Settings]
gtk-font-name=Cantarell 11
gtk-xft-hinting=1
gtk-xft-hintstyle=hintslight

[Debug]
enable-inspector-keybinding=true
";
        let merged = merge_ini(
            existing,
            "Settings",
            &[
                ("gtk-font-name".to_owned(), "Inter 12".to_owned()),
                ("gtk-icon-theme-name".to_owned(), "WhiteSur".to_owned()),
            ],
        );
        // The key that was there is changed in place.
        assert!(merged.contains("gtk-font-name=Inter 12"));
        assert!(!merged.contains("Cantarell"));
        // The ones that were not ours are untouched.
        assert!(merged.contains("gtk-xft-hinting=1"));
        assert!(merged.contains("gtk-xft-hintstyle=hintslight"));
        assert!(merged.contains("# My own settings, do not touch"));
        // The other section survives, and the new key went into
        // ours rather than into theirs.
        assert!(merged.contains("[Debug]"));
        assert!(merged.contains("enable-inspector-keybinding=true"));
        let settings_at = merged.find("[Settings]").unwrap();
        let debug_at = merged.find("[Debug]").unwrap();
        let icon_at = merged.find("gtk-icon-theme-name=WhiteSur").unwrap();
        assert!(
            icon_at > settings_at && icon_at < debug_at,
            "the new key landed outside [Settings]:\n{merged}"
        );
    }

    #[test]
    fn merging_into_a_file_that_is_not_there_yet_writes_a_whole_one() {
        let merged = merge_ini("", "Settings", &[("a".to_owned(), "b".to_owned())]);
        assert_eq!(merged, "[Settings]\na=b\n");
    }

    #[test]
    fn merging_adds_the_section_when_the_file_has_other_ones() {
        let merged = merge_ini(
            "[Other]\nx=1\n",
            "Settings",
            &[("a".to_owned(), "b".to_owned())],
        );
        assert!(merged.contains("[Other]"));
        assert!(merged.contains("x=1"));
        assert!(merged.contains("[Settings]"));
        assert!(merged.ends_with("a=b\n"), "{merged:?}");
    }

    #[test]
    fn merging_twice_changes_nothing_the_second_time() {
        let keys = [("gtk-theme-name".to_owned(), "WhiteSur".to_owned())];
        let once = merge_ini("[Settings]\ngtk-xft-dpi=98304\n", "Settings", &keys);
        let twice = merge_ini(&once, "Settings", &keys);
        assert_eq!(once, twice);
        assert_eq!(once.matches("gtk-theme-name").count(), 1);
    }

    #[test]
    fn a_setting_that_is_not_set_is_not_written_as_empty() {
        // An empty icon theme must not override whatever the system
        // chose with nothing.
        let settings = crate::model::Settings {
            interface_font: "Inter".to_owned(),
            font_size: 12,
            ..Default::default()
        };
        let keys = gtk_settings(&settings);
        let named: Vec<&str> = keys.iter().map(|(key, _)| key.as_str()).collect();
        assert!(!named.contains(&"gtk-icon-theme-name"));
        assert!(!named.contains(&"gtk-theme-name"));
        assert!(!named.contains(&"gtk-cursor-theme-name"));
        assert!(!named.contains(&"gtk-cursor-theme-size"));
        // The font is set, so family and size go together as GTK
        // wants them.
        assert!(keys.contains(&("gtk-font-name".to_owned(), "Inter 12".to_owned())));
    }

    #[test]
    fn everything_that_is_set_reaches_both_gtk_and_gsettings() {
        let settings = crate::model::Settings {
            icon_theme: "WhiteSur-dark".to_owned(),
            style_theme: "WhiteSur-Dark".to_owned(),
            cursor_theme: "WhiteSur-cursors".to_owned(),
            cursor_size: 32,
            interface_font: "Inter".to_owned(),
            font_size: 11,
            ..Default::default()
        };

        let gtk = gtk_settings(&settings);
        for (key, value) in [
            ("gtk-icon-theme-name", "WhiteSur-dark"),
            ("gtk-theme-name", "WhiteSur-Dark"),
            ("gtk-cursor-theme-name", "WhiteSur-cursors"),
            ("gtk-cursor-theme-size", "32"),
            ("gtk-font-name", "Inter 11"),
        ] {
            assert!(
                gtk.contains(&(key.to_owned(), value.to_owned())),
                "{key} missing from {gtk:?}"
            );
        }

        let gs = gsettings_keys(&settings);
        for (key, value) in [
            ("icon-theme", "WhiteSur-dark"),
            ("gtk-theme", "WhiteSur-Dark"),
            ("cursor-theme", "WhiteSur-cursors"),
            ("cursor-size", "32"),
            ("font-name", "Inter 11"),
        ] {
            assert!(
                gs.contains(&(key.to_owned(), value.to_owned())),
                "{key} missing from {gs:?}"
            );
        }
    }

    #[test]
    fn publishing_writes_where_the_toolkits_look() {
        let box_ = Sandbox::new("publish");
        let config = box_.0.join("config");
        // Somebody's own settings, which must survive.
        fs::create_dir_all(config.join("gtk-3.0")).unwrap();
        fs::write(
            config.join("gtk-3.0/settings.ini"),
            "[Settings]\ngtk-xft-hinting=1\n",
        )
        .unwrap();

        let settings = crate::model::Settings {
            icon_theme: "WhiteSur-dark".to_owned(),
            ..Default::default()
        };
        let trouble = publish_into(&settings, &config);
        assert!(trouble.is_empty(), "{trouble:?}");

        for version in ["gtk-3.0", "gtk-4.0"] {
            let written =
                fs::read_to_string(config.join(version).join("settings.ini")).expect(version);
            assert!(
                written.contains("gtk-icon-theme-name=WhiteSur-dark"),
                "{version}: {written}"
            );
        }
        // And the key that was not ours is still there.
        let three = fs::read_to_string(config.join("gtk-3.0/settings.ini")).unwrap();
        assert!(three.contains("gtk-xft-hinting=1"), "{three}");
    }

    #[test]
    fn a_folder_holding_a_theme_is_installed_from_it() {
        let box_ = Sandbox::new("folder");
        let data = box_.0.join("data");
        box_.theme("downloaded/Thing");

        let installed =
            from_path(&box_.0.join("downloaded"), Kind::Icons, &data).expect("an installation");
        assert_eq!(installed, ["Thing"]);
        assert!(data.join("icons/Thing/index.theme").is_file());
        assert!(data.join("icons/Thing/scalable/thing.svg").is_file());
    }

    #[test]
    fn installing_the_same_theme_twice_does_not_write_over_the_first() {
        let box_ = Sandbox::new("twice");
        let data = box_.0.join("data");

        box_.theme("one/Thing");
        assert_eq!(from_path(&box_.0.join("one"), Kind::Icons, &data).unwrap(), ["Thing"]);
        // A second copy, with different contents, so it is obvious
        // if one has replaced the other.
        box_.theme("two/Thing");
        fs::write(box_.0.join("two/Thing/marker"), "second").unwrap();
        assert_eq!(
            from_path(&box_.0.join("two"), Kind::Icons, &data).unwrap(),
            ["Thing 2"]
        );
        assert!(data.join("icons/Thing/index.theme").is_file());
        assert!(data.join("icons/Thing 2/marker").is_file());
        assert!(
            !data.join("icons/Thing/marker").exists(),
            "the first should not have been touched"
        );
    }

    #[test]
    fn a_pack_of_several_themes_installs_all_of_them() {
        let box_ = Sandbox::new("pack");
        let data = box_.0.join("data");
        box_.theme("pack/Thing-blue");
        box_.theme("pack/Thing-red");
        fs::write(box_.0.join("pack/README.md"), "hello").unwrap();

        let installed = from_path(&box_.0.join("pack"), Kind::Icons, &data).expect("an installation");
        assert_eq!(installed, ["Thing-blue", "Thing-red"]);
        assert!(data.join("icons/Thing-blue").is_dir());
        assert!(data.join("icons/Thing-red").is_dir());
        // And the README is not installed as a theme.
        assert!(!data.join("icons/README.md").exists());
    }

    #[test]
    fn a_real_archive_is_unpacked_and_installed() {
        if std::process::Command::new("tar").arg("--version").output().is_err() {
            return;
        }
        let box_ = Sandbox::new("archive");
        let data = box_.0.join("data");
        // The usual shape: one wrapper directory with the theme in
        // it.
        box_.theme("src/Thing-icon-theme/Thing");
        let archive = box_.0.join("Thing.tar.gz");
        let made = std::process::Command::new("tar")
            .args(["-czf", archive.to_str().unwrap(), "-C"])
            .arg(box_.0.join("src"))
            .arg(".")
            .status()
            .expect("tar should run");
        assert!(made.success());

        let installed = from_path(&archive, Kind::Icons, &data).expect("an installation");
        assert_eq!(installed, ["Thing"]);
        assert!(data.join("icons/Thing/index.theme").is_file());
    }

    #[test]
    fn a_folder_with_nothing_in_it_says_so_rather_than_installing_rubbish() {
        let box_ = Sandbox::new("empty");
        let data = box_.0.join("data");
        fs::create_dir_all(box_.0.join("nothing")).unwrap();
        fs::write(box_.0.join("nothing/readme.txt"), "hello").unwrap();

        assert_eq!(
            from_path(&box_.0.join("nothing"), Kind::Icons, &data),
            Err(Trouble::NothingInIt(Kind::Icons))
        );
        // Nothing was created.
        assert!(!data.join("icons/nothing").exists());
    }

    #[test]
    fn a_path_that_is_not_there_is_reported() {
        let box_ = Sandbox::new("missing");
        let data = box_.0.join("data");
        assert_eq!(
            from_path(&box_.0.join("no-such-thing"), Kind::Icons, &data),
            Err(Trouble::NotThere)
        );
    }

    #[test]
    fn a_file_that_is_not_an_archive_is_refused() {
        let box_ = Sandbox::new("notarchive");
        let data = box_.0.join("data");
        let path = box_.0.join("notes.txt");
        fs::write(&path, "hello").unwrap();
        assert!(matches!(
            from_path(&path, Kind::Icons, &data),
            Err(Trouble::NotAPackage(_))
        ));
    }

    #[test]
    fn a_font_file_is_copied_into_the_font_folder() {
        let box_ = Sandbox::new("font");
        let data = box_.0.join("data");
        let path = box_.0.join("Thing-Regular.ttf");
        fs::write(&path, b"not really a font, but a .ttf").unwrap();

        let installed = from_path(&path, Kind::Fonts, &data).expect("an installation");
        assert_eq!(installed, ["Thing-Regular.ttf"]);
        assert!(data.join("fonts/Thing-Regular.ttf").is_file());
    }

    #[test]
    fn removing_only_touches_the_persons_own_themes() {
        let box_ = Sandbox::new("remove");
        let data = box_.0.join("data");
        box_.theme("src/Thing");
        from_path(&box_.0.join("src"), Kind::Icons, &data).expect("an installation");
        assert!(data.join("icons/Thing").is_dir());

        remove("Thing", Kind::Icons, &data).expect("a removal");
        assert!(!data.join("icons/Thing").exists());

        // One that is not there, and one whose name would escape.
        assert!(remove("NotInstalled", Kind::Icons, &data).is_err());
        assert!(remove("../../.bashrc", Kind::Icons, &data).is_err());
        assert!(remove("..", Kind::Icons, &data).is_err());
    }

    #[test]
    fn every_trouble_says_something_a_person_can_act_on() {
        for trouble in [
            Trouble::NotThere,
            Trouble::NotAPackage("a.txt".into()),
            Trouble::Missing("unzip".into()),
            Trouble::NothingInIt(Kind::Icons),
            Trouble::Failed("x".into()),
        ] {
            assert!(!trouble.message().is_empty());
        }
    }
}
