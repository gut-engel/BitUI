//! The sidebar: the folders worth one click.
//!
//! The home directories first, then anything mounted, then servers
//! that have been connected to. Read from the user's own
//! configuration where there is one, because a person who has told
//! their desktop that Downloads lives somewhere else should not
//! have to tell this as well.

use std::path::{Path, PathBuf};

/// What a sidebar row stands for, which decides its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Trash,
    Computer,
    Disk,
    Server,
}

/// One row in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    pub sort: Sort,
    /// A mount that can be ejected or disconnected.
    pub removable: bool,
}

/// The standard directories, as `xdg-user-dirs` records them.
///
/// The file is a handful of `NAME="$HOME/Thing"` lines. Parsed here
/// rather than by running `xdg-user-dir`, which would be a process
/// for each of six answers.
pub fn user_directories(config: &str, home: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(key) = key.trim().strip_prefix("XDG_").and_then(|k| k.strip_suffix("_DIR")) else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            continue;
        }
        // `$HOME/Thing` is the usual form; an absolute path is
        // also allowed. Anything else is ignored rather than
        // guessed at.
        let path = if let Some(rest) = value.strip_prefix("$HOME/") {
            home.join(rest)
        } else if value == "$HOME" {
            home.to_path_buf()
        } else if value.starts_with('/') {
            PathBuf::from(value)
        } else {
            continue;
        };
        found.push((key.to_owned(), path));
    }
    found
}

/// The sidebar for a home directory, given the user-dirs config.
///
/// A place whose directory does not exist is left out: a row that
/// leads to nothing is worse than no row.
pub fn standard(home: &Path, config: Option<&str>, exists: &dyn Fn(&Path) -> bool) -> Vec<Place> {
    let configured = config
        .map(|text| user_directories(text, home))
        .unwrap_or_default();
    let at = |key: &str, fallback: &str| -> PathBuf {
        configured
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, path)| path.clone())
            .unwrap_or_else(|| home.join(fallback))
    };

    let wanted = [
        ("Home", home.to_path_buf(), Sort::Home),
        ("Desktop", at("DESKTOP", "Desktop"), Sort::Desktop),
        ("Documents", at("DOCUMENTS", "Documents"), Sort::Documents),
        ("Downloads", at("DOWNLOAD", "Downloads"), Sort::Downloads),
        ("Music", at("MUSIC", "Music"), Sort::Music),
        ("Pictures", at("PICTURES", "Pictures"), Sort::Pictures),
        ("Videos", at("VIDEOS", "Videos"), Sort::Videos),
    ];

    let mut places: Vec<Place> = Vec::new();
    for (name, path, sort) in wanted {
        // Home is always shown even if something strange has
        // happened to it: with no Home there is nowhere to start.
        if sort != Sort::Home && !exists(&path) {
            continue;
        }
        // A config that points two names at one directory would
        // otherwise give two rows that do the same thing.
        if places.iter().any(|place| place.path == path) {
            continue;
        }
        places.push(Place {
            name: name.to_owned(),
            path,
            sort,
            removable: false,
        });
    }
    places
}

/// Mounted filesystems worth showing, read from `/proc/self/mounts`.
///
/// Only the ones a person would think of as a disk: pseudo
/// filesystems, the hundred cgroup mounts and the root itself are
/// not places to browse. The root is offered separately as
/// "Computer".
pub fn mounts(table: &str) -> Vec<Place> {
    const INTERESTING: &[&str] = &[
        "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "jfs", "reiserfs", "zfs", "vfat", "exfat",
        "ntfs", "ntfs3", "fuseblk", "iso9660", "udf", "hfsplus", "apfs", "fuse.sshfs",
        "fuse.curlftpfs", "nfs", "nfs4", "cifs", "smb3",
    ];
    let mut places = Vec::new();
    for line in table.lines() {
        let mut fields = line.split_whitespace();
        let (Some(_device), Some(point), Some(kind)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if !INTERESTING.contains(&kind) {
            continue;
        }
        // `/proc/self/mounts` escapes spaces as octal.
        let point = unescape(point);
        let path = PathBuf::from(&point);
        if path == Path::new("/") {
            continue;
        }
        // Everything under /boot is machinery, not somewhere to
        // keep files.
        if path.starts_with("/boot") {
            continue;
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| point.clone());
        let network = kind.starts_with("fuse.") || matches!(kind, "nfs" | "nfs4" | "cifs" | "smb3");
        places.push(Place {
            name,
            path,
            sort: if network { Sort::Server } else { Sort::Disk },
            removable: true,
        });
    }
    places.sort_by(|a, b| crate::entry::natural(&a.name, &b.name));
    places.dedup_by(|a, b| a.path == b.path);
    places
}

/// Undo the octal escapes in `/proc/self/mounts`.
///
/// A mount point with a space in it is written `\040`, and a file
/// manager that showed the backslashes — or worse, tried to open
/// the escaped name — would be wrong about every USB stick called
/// "My Drive".
pub fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let digits = &text[index + 1..index + 4];
            if let Ok(value) = u8::from_str_radix(digits, 8) {
                out.push(value as char);
                index += 4;
                continue;
            }
        }
        // Pushed through the original string so multi-byte
        // characters survive.
        let ch = text[index..].chars().next().unwrap();
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/someone";

    fn home() -> PathBuf {
        PathBuf::from(HOME)
    }

    fn everything_exists(_path: &Path) -> bool {
        true
    }

    #[test]
    fn the_usual_folders_are_offered() {
        let places = standard(&home(), None, &everything_exists);
        let names: Vec<&str> = places.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Home",
                "Desktop",
                "Documents",
                "Downloads",
                "Music",
                "Pictures",
                "Videos"
            ]
        );
        assert_eq!(places[3].path, home().join("Downloads"));
    }

    #[test]
    fn a_folder_that_is_not_there_is_not_offered() {
        let only_home = |path: &Path| path == Path::new(HOME);
        let places = standard(&home(), None, &only_home);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].name, "Home");
    }

    #[test]
    fn home_is_offered_even_if_it_somehow_is_not_there() {
        let nothing = |_: &Path| false;
        let places = standard(&home(), None, &nothing);
        assert_eq!(places.len(), 1, "there must always be somewhere to start");
        assert_eq!(places[0].sort, Sort::Home);
    }

    #[test]
    fn the_users_own_choice_of_folder_is_followed() {
        let config = r#"
# This file is written by xdg-user-dirs-update
XDG_DESKTOP_DIR="$HOME/Schreibtisch"
XDG_DOWNLOAD_DIR="/mnt/big/Downloads"
XDG_MUSIC_DIR="$HOME/Musik"
"#;
        let places = standard(&home(), Some(config), &everything_exists);
        let at = |name: &str| {
            places
                .iter()
                .find(|p| p.name == name)
                .unwrap_or_else(|| panic!("no {name}"))
                .path
                .clone()
        };
        assert_eq!(at("Desktop"), home().join("Schreibtisch"));
        assert_eq!(at("Downloads"), PathBuf::from("/mnt/big/Downloads"));
        assert_eq!(at("Music"), home().join("Musik"));
        // The ones not mentioned keep their usual place.
        assert_eq!(at("Pictures"), home().join("Pictures"));
    }

    #[test]
    fn comments_and_nonsense_in_the_config_are_ignored() {
        let config = "# a comment\nnot a line at all\nXDG_MUSIC_DIR=\nXDG_VIDEOS_DIR=\"relative\"\n";
        let found = user_directories(config, &home());
        assert!(
            found.is_empty(),
            "nothing in that file names a directory: {found:?}"
        );
    }

    #[test]
    fn two_names_for_one_folder_give_one_row() {
        // Someone who has pointed Desktop at their home directory
        // should not get two rows that go to the same place.
        let config = "XDG_DESKTOP_DIR=\"$HOME\"\n";
        let places = standard(&home(), Some(config), &everything_exists);
        let paths: Vec<&Path> = places.iter().map(|p| p.path.as_path()).collect();
        let mut unique = paths.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(paths.len(), unique.len(), "a place is repeated: {paths:?}");
    }

    #[test]
    fn real_disks_are_shown_and_machinery_is_not() {
        let table = "\
proc /proc proc rw,nosuid 0 0
sysfs /sys sysfs rw,nosuid 0 0
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/sdb1 /run/media/someone/Photos exfat rw 0 0
cgroup2 /sys/fs/cgroup cgroup2 rw 0 0
someone@host:/srv /home/someone/server fuse.sshfs rw 0 0
";
        let places = mounts(table);
        let names: Vec<&str> = places.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Photos", "server"]);
        assert_eq!(places[0].sort, Sort::Disk);
        assert_eq!(places[1].sort, Sort::Server, "a mount over the network");
        assert!(places.iter().all(|p| p.removable));
    }

    #[test]
    fn the_root_is_not_listed_as_a_removable_disk() {
        let table = "/dev/nvme0n1p2 / ext4 rw 0 0\n";
        assert!(
            mounts(table).is_empty(),
            "the root is reached through Computer, not ejected"
        );
    }

    #[test]
    fn a_mount_point_with_a_space_in_it_reads_properly() {
        let table = "/dev/sdb1 /run/media/someone/My\\040Drive vfat rw 0 0\n";
        let places = mounts(table);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].name, "My Drive");
        assert_eq!(
            places[0].path,
            PathBuf::from("/run/media/someone/My Drive")
        );
    }

    #[test]
    fn escapes_that_are_not_escapes_are_left_alone() {
        assert_eq!(unescape("/plain/path"), "/plain/path");
        assert_eq!(unescape("/a\\040b"), "/a b");
        assert_eq!(unescape("/a\\011b"), "/a\tb");
        // A trailing backslash, and a non-octal run: kept as typed
        // rather than swallowed.
        assert_eq!(unescape("/a\\"), "/a\\");
        assert_eq!(unescape("/a\\xyz"), "/a\\xyz");
        // Multi-byte characters survive the walk.
        assert_eq!(unescape("/Musik/Grün"), "/Musik/Grün");
    }

    #[test]
    fn a_garbled_mount_table_does_not_panic() {
        for table in ["", "\n\n", "one", "one two", "   ", "a b c d e f g h"] {
            let _ = mounts(table);
        }
    }
}
