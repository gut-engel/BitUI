//! Packing and unpacking archives.
//!
//! BitUI does not carry its own compressors. Every Linux system
//! already has `tar`, and `zip`/`unzip` or `bsdtar` are a package
//! away; linking a zip, a gzip, an xz and a zstd implementation into
//! a file manager to duplicate them would cost megabytes of binary
//! for no gain. What is here instead is the part that gets a file
//! manager into trouble: deciding which program to run and building
//! its arguments so that a filename cannot turn into an option.
//!
//! Nothing goes through a shell. The arguments are passed to
//! `exec` as a list, so a file called `; rm -rf ~` is a filename and
//! nothing else.

use std::path::{Path, PathBuf};

/// The archive formats offered when packing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarGz,
    TarXz,
    TarZst,
    Tar,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::Zip,
        Format::TarGz,
        Format::TarXz,
        Format::TarZst,
        Format::Tar,
    ];

    /// What the file is called at the end.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::TarGz => "tar.gz",
            Format::TarXz => "tar.xz",
            Format::TarZst => "tar.zst",
            Format::Tar => "tar",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "Zip",
            Format::TarGz => "Tar, gzip",
            Format::TarXz => "Tar, xz",
            Format::TarZst => "Tar, zstd",
            Format::Tar => "Tar",
        }
    }

    /// The program needed, so a missing one can be reported before
    /// anything is attempted.
    pub fn program(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            _ => "tar",
        }
    }
}

/// A program to run and the arguments to give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub program: String,
    pub args: Vec<String>,
    /// The directory to run it in. Both tar and zip take paths
    /// relative to it, which is what keeps the archive from holding
    /// `/home/someone/...` for every entry.
    pub working_directory: PathBuf,
}

/// The name of the archive for a selection.
///
/// One file gives its own name; several give the folder's, because
/// "Documents.zip" says more than "first-of-nine.zip".
pub fn archive_name(names: &[String], folder: &Path, format: Format) -> String {
    let stem = if names.len() == 1 {
        let single = &names[0];
        // Strip a known extension so "notes.txt" packs to
        // "notes.zip" rather than "notes.txt.zip".
        crate::ops::split_name(single).0.to_owned()
    } else {
        folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Archive".to_owned())
    };
    let stem = if stem.trim().is_empty() {
        "Archive".to_owned()
    } else {
        stem
    };
    format!("{stem}.{}", format.extension())
}

/// Build the command that packs `names` inside `folder` into `into`.
///
/// `names` are plain names, not paths: the command runs in the
/// folder, so an entry in the archive is `holiday.jpg` and not
/// `home/someone/Pictures/holiday.jpg`.
pub fn pack(folder: &Path, names: &[String], into: &str, format: Format) -> Command {
    let mut args: Vec<String> = match format {
        // `--` so a file named `-x` is a file.
        Format::Zip => vec![
            "-r".to_owned(),
            "-q".to_owned(),
            into.to_owned(),
            "--".to_owned(),
        ],
        Format::Tar => vec!["-cf".to_owned(), into.to_owned(), "--".to_owned()],
        Format::TarGz => vec!["-czf".to_owned(), into.to_owned(), "--".to_owned()],
        Format::TarXz => vec!["-cJf".to_owned(), into.to_owned(), "--".to_owned()],
        Format::TarZst => vec![
            "--zstd".to_owned(),
            "-cf".to_owned(),
            into.to_owned(),
            "--".to_owned(),
        ],
    };
    // Each name is prefixed so that it cannot be read as an option
    // even if `--` were dropped by some future edit.
    args.extend(names.iter().map(|name| format!("./{name}")));
    Command {
        program: format.program().to_owned(),
        args,
        working_directory: folder.to_path_buf(),
    }
}

/// Which extensions this can unpack, and with what.
///
/// Matched longest-first, so `.tar.gz` is a compressed tar and not a
/// gzip of something unknown.
const UNPACKERS: &[(&str, &str)] = &[
    (".tar.gz", "tar"),
    (".tar.xz", "tar"),
    (".tar.bz2", "tar"),
    (".tar.zst", "tar"),
    (".tgz", "tar"),
    (".txz", "tar"),
    (".tbz", "tar"),
    (".tar", "tar"),
    (".zip", "unzip"),
    (".jar", "unzip"),
    (".7z", "7z"),
    (".rar", "unar"),
];

/// Whether this name looks like something that can be unpacked.
pub fn is_unpackable(name: &str) -> bool {
    unpacker_for(name).is_some()
}

fn unpacker_for(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    UNPACKERS
        .iter()
        .find(|(extension, _)| lower.ends_with(extension))
        .map(|(_, program)| *program)
}

/// The folder an archive should be unpacked into.
///
/// Its own name without the extension, beside it — so unpacking
/// never scatters two hundred files across the folder the archive
/// was in, which is the single most annoying thing an archive tool
/// can do.
pub fn unpack_destination(archive: &Path, taken: &[String]) -> Option<PathBuf> {
    let name = archive.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    let stem = UNPACKERS
        .iter()
        .find(|(extension, _)| lower.ends_with(extension))
        .map(|(extension, _)| &name[..name.len() - extension.len()])
        .unwrap_or_else(|| crate::ops::split_name(name).0);
    let stem = if stem.trim().is_empty() {
        "Archive"
    } else {
        stem
    };
    let free = crate::ops::free_name(stem, taken);
    Some(archive.parent()?.join(free))
}

/// Build the command that unpacks `archive` into `into`.
///
/// `into` must already exist: every one of these programs will
/// either refuse or make a mess otherwise.
pub fn unpack(archive: &Path, into: &Path) -> Option<Command> {
    let name = archive.file_name()?.to_str()?;
    let program = unpacker_for(name)?;
    let archive = archive.to_string_lossy().into_owned();
    let target = into.to_string_lossy().into_owned();

    let args = match program {
        // `-x` with `-f` and no compression flag: tar reads the
        // compression from the file itself, so one command covers
        // gzip, xz, bzip2 and zstd.
        "tar" => vec![
            "-xf".to_owned(),
            archive,
            "-C".to_owned(),
            target,
        ],
        "unzip" => vec![
            "-q".to_owned(),
            "-o".to_owned(),
            archive,
            "-d".to_owned(),
            target,
        ],
        "7z" => vec!["x".to_owned(), "-y".to_owned(), format!("-o{target}"), archive],
        "unar" => vec![
            "-q".to_owned(),
            "-f".to_owned(),
            "-o".to_owned(),
            target,
            archive,
        ],
        _ => return None,
    };
    Some(Command {
        program: program.to_owned(),
        args,
        working_directory: into.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_packs_under_its_own_name_without_doubling_the_extension() {
        let names = vec!["notes.txt".to_owned()];
        let at = Path::new("/home/someone/Documents");
        assert_eq!(archive_name(&names, at, Format::Zip), "notes.zip");
        assert_eq!(archive_name(&names, at, Format::TarGz), "notes.tar.gz");
    }

    #[test]
    fn several_files_pack_under_the_folders_name() {
        let names = vec!["a.txt".to_owned(), "b.txt".to_owned()];
        let at = Path::new("/home/someone/Documents");
        assert_eq!(archive_name(&names, at, Format::Zip), "Documents.zip");
    }

    #[test]
    fn a_folder_without_a_name_still_gets_an_archive_name() {
        let names = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(archive_name(&names, Path::new("/"), Format::Zip), "Archive.zip");
    }

    #[test]
    fn packing_runs_in_the_folder_so_the_archive_holds_names_not_paths() {
        let command = pack(
            Path::new("/home/someone/Pictures"),
            &["holiday.jpg".to_owned()],
            "holiday.zip",
            Format::Zip,
        );
        assert_eq!(command.program, "zip");
        assert_eq!(
            command.working_directory,
            Path::new("/home/someone/Pictures")
        );
        assert!(
            command.args.iter().all(|arg| !arg.contains("/home/")),
            "no absolute path should reach the archive: {:?}",
            command.args
        );
        assert!(command.args.contains(&"./holiday.jpg".to_owned()));
    }

    #[test]
    fn a_filename_cannot_be_read_as_an_option() {
        // The names that make a naive tool do something else.
        for nasty in ["-rf", "--help", "-x", "; rm -rf ~", "$(whoami)", "a b"] {
            let command = pack(
                Path::new("/tmp"),
                &[nasty.to_owned()],
                "out.zip",
                Format::Zip,
            );
            let last = command.args.last().unwrap();
            assert!(
                last.starts_with("./"),
                "{nasty} should be prefixed so it cannot be an option: {last}"
            );
            assert!(
                command.args.contains(&"--".to_owned()),
                "the end of options should be marked"
            );
            // And it is one argument, not split: nothing is going
            // through a shell.
            assert_eq!(last, &format!("./{nasty}"));
        }
    }

    #[test]
    fn every_format_builds_a_command_naming_its_own_output() {
        for format in Format::ALL {
            let into = format!("out.{}", format.extension());
            let command = pack(Path::new("/tmp"), &["a".to_owned()], &into, format);
            assert_eq!(command.program, format.program());
            assert!(
                command.args.contains(&into),
                "{format:?} should write to {into}: {:?}",
                command.args
            );
        }
    }

    #[test]
    fn the_archives_a_person_meets_are_recognised() {
        for name in [
            "a.zip", "a.ZIP", "a.tar", "a.tar.gz", "a.tgz", "a.tar.xz", "a.tar.bz2", "a.tar.zst",
            "a.7z", "a.rar", "a.jar",
        ] {
            assert!(is_unpackable(name), "{name} should be unpackable");
        }
        for name in ["a.txt", "a.png", "gz", "a.tar.gz.sig", "archive"] {
            assert!(!is_unpackable(name), "{name} should not be unpackable");
        }
    }

    #[test]
    fn unpacking_goes_into_a_folder_of_its_own() {
        let into = unpack_destination(Path::new("/home/someone/backup.tar.gz"), &[]).unwrap();
        assert_eq!(into, Path::new("/home/someone/backup"));
        // Not "backup.tar": the whole double extension comes off.
        assert_eq!(into.file_name().unwrap(), "backup");
    }

    #[test]
    fn unpacking_twice_does_not_write_over_the_first_time() {
        let taken = vec!["backup".to_owned()];
        let into = unpack_destination(Path::new("/home/someone/backup.zip"), &taken).unwrap();
        assert_eq!(into.file_name().unwrap(), "backup copy");
    }

    #[test]
    fn each_kind_of_archive_gets_a_program_that_can_open_it() {
        let cases = [
            ("a.tar.gz", "tar"),
            ("a.tar.zst", "tar"),
            ("a.zip", "unzip"),
            ("a.7z", "7z"),
            ("a.rar", "unar"),
        ];
        for (name, program) in cases {
            let command =
                unpack(Path::new("/tmp").join(name).as_path(), Path::new("/tmp/out")).unwrap();
            assert_eq!(command.program, program, "for {name}");
            assert!(
                command.args.iter().any(|arg| arg.contains("/tmp/out")),
                "{name} should unpack into the folder it was given: {:?}",
                command.args
            );
        }
        assert!(unpack(Path::new("/tmp/a.txt"), Path::new("/tmp/out")).is_none());
    }

    #[test]
    fn tar_is_not_told_which_compression_so_one_command_covers_them_all() {
        for name in ["a.tar", "a.tar.gz", "a.tar.xz", "a.tar.bz2", "a.tar.zst"] {
            let command =
                unpack(Path::new("/tmp").join(name).as_path(), Path::new("/out")).unwrap();
            assert_eq!(command.args[0], "-xf", "for {name}");
        }
    }

    #[test]
    fn a_real_round_trip_through_tar_keeps_the_contents() {
        // Skipped rather than failed where tar is not installed:
        // the rest of this module is about building the command,
        // and a machine without tar should not fail the suite.
        if std::process::Command::new("tar")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("bitui-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("stuff")).unwrap();
        // A name that would be an option, to prove the quoting
        // survives a real exec.
        std::fs::write(root.join("stuff/-weird name.txt"), b"kept").unwrap();

        let command = pack(
            &root,
            &["stuff".to_owned()],
            "out.tar.gz",
            Format::TarGz,
        );
        let status = std::process::Command::new(&command.program)
            .args(&command.args)
            .current_dir(&command.working_directory)
            .status()
            .expect("tar should run");
        assert!(status.success(), "packing failed");

        std::fs::create_dir_all(root.join("back")).unwrap();
        let out = unpack(&root.join("out.tar.gz"), &root.join("back")).unwrap();
        let status = std::process::Command::new(&out.program)
            .args(&out.args)
            .status()
            .expect("tar should run");
        assert!(status.success(), "unpacking failed");

        assert_eq!(
            std::fs::read_to_string(root.join("back/stuff/-weird name.txt")).unwrap(),
            "kept"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
