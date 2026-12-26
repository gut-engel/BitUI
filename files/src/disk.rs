//! The functions that actually touch the disk.
//!
//! Deliberately thin: every decision — what a copy is named, whether
//! a move is allowed, where the trash is — is made in [`crate::ops`],
//! which is pure and tested. What is left here is the doing, so the
//! part that can lose data is as small as it can be.

use crate::ops::{self, Clip, Refusal};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// What went wrong, in words meant for the person rather than a log.
#[derive(Debug)]
pub enum Trouble {
    Refused(Refusal),
    Failed { what: String, why: String },
}

impl Trouble {
    pub fn message(&self) -> String {
        match self {
            Trouble::Refused(refusal) => refusal.message(),
            Trouble::Failed { what, why } => format!("{what}: {why}"),
        }
    }

    fn failed(what: impl Into<String>, error: io::Error) -> Self {
        Trouble::Failed {
            what: what.into(),
            why: friendly(&error),
        }
    }
}

/// An io error in words.
///
/// The standard messages are nearly right but say "Os error 13",
/// which means nothing to the person who clicked Delete.
fn friendly(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "you do not have permission".to_owned(),
        io::ErrorKind::NotFound => "it is no longer there".to_owned(),
        io::ErrorKind::AlreadyExists => "something with that name is already there".to_owned(),
        io::ErrorKind::StorageFull => "the disk is full".to_owned(),
        _ => error.to_string(),
    }
}

pub type Done<T = ()> = Result<T, Trouble>;

/// Make a folder, with a name that is free.
pub fn create_folder(parent: &Path, name: &str) -> Done<PathBuf> {
    ops::check_name(name).map_err(Trouble::Refused)?;
    let name = ops::free_name(name.trim(), &ops::names_in(parent));
    let path = parent.join(&name);
    fs::create_dir(&path).map_err(|e| Trouble::failed(format!("Could not make {name}"), e))?;
    Ok(path)
}

/// Make an empty file.
pub fn create_file(parent: &Path, name: &str) -> Done<PathBuf> {
    ops::check_name(name).map_err(Trouble::Refused)?;
    let name = ops::free_name(name.trim(), &ops::names_in(parent));
    let path = parent.join(&name);
    fs::File::create(&path).map_err(|e| Trouble::failed(format!("Could not make {name}"), e))?;
    Ok(path)
}

/// Rename one thing in place.
///
/// Refuses rather than overwrites if the new name is taken, because
/// a rename that silently replaced another file would destroy it
/// with no way back.
pub fn rename(path: &Path, to: &str) -> Done<PathBuf> {
    ops::check_name(to).map_err(Trouble::Refused)?;
    let to = to.trim();
    let Some(parent) = path.parent() else {
        return Err(Trouble::Refused(Refusal::BadName(to.to_owned())));
    };
    let target = parent.join(to);
    if target == path {
        return Ok(target);
    }
    // `symlink_metadata`, so a broken link counts as something being
    // there — it does, and renaming over it would delete it.
    if fs::symlink_metadata(&target).is_ok() {
        return Err(Trouble::Failed {
            what: format!("Could not rename to {to}"),
            why: "something with that name is already there".to_owned(),
        });
    }
    fs::rename(path, &target).map_err(|e| Trouble::failed(format!("Could not rename to {to}"), e))?;
    Ok(target)
}

/// Copy or move a list of things into a folder.
///
/// Carries on past a failure so that one unreadable file does not
/// abandon the other forty-nine, and returns everything that went
/// wrong at the end.
pub fn paste(sources: &[PathBuf], destination: &Path, action: Clip) -> Vec<Trouble> {
    if let Err(refusal) = ops::check_paste(sources, destination) {
        return vec![Trouble::Refused(refusal)];
    }
    let mut taken = ops::names_in(destination);
    let mut troubles = Vec::new();

    for source in sources {
        let Some(name) = source.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // A move within the same folder would otherwise be a no-op
        // that renames the file to "x copy"; it is simply nothing.
        if action == Clip::Cut && source.parent() == Some(destination) {
            continue;
        }
        let name = ops::free_name(name, &taken);
        let target = destination.join(&name);

        let outcome = match action {
            Clip::Cut => move_one(source, &target),
            Clip::Copy => copy_one(source, &target),
        };
        match outcome {
            Ok(()) => taken.push(name),
            Err(trouble) => troubles.push(trouble),
        }
    }
    troubles
}

/// Move one thing, falling back to copy-then-delete across devices.
///
/// `rename` fails with `CrossesDevices` between filesystems — moving
/// to a USB stick is the usual case — and a file manager that said
/// "invalid cross-device link" there would be useless.
fn move_one(source: &Path, target: &Path) -> Done {
    match fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(error) if is_cross_device(&error) => {
            copy_one(source, target)?;
            remove(source).map(|_| ())
        }
        Err(error) => Err(Trouble::failed(
            format!("Could not move {}", show(source)),
            error,
        )),
    }
}

fn is_cross_device(error: &io::Error) -> bool {
    // `ErrorKind::CrossesDevices` is not stable, so the raw number
    // is used. EXDEV is 18 on Linux.
    error.raw_os_error() == Some(18)
}

/// Copy a file or a whole folder.
fn copy_one(source: &Path, target: &Path) -> Done {
    let meta = fs::symlink_metadata(source)
        .map_err(|e| Trouble::failed(format!("Could not read {}", show(source)), e))?;

    if meta.file_type().is_symlink() {
        // Copy the link, not what it points at: following it would
        // duplicate gigabytes and break the relationship the link
        // was there to express.
        return copy_link(source, target);
    }
    if meta.is_dir() {
        return copy_tree(source, target);
    }
    fs::copy(source, target)
        .map(|_| ())
        .map_err(|e| Trouble::failed(format!("Could not copy {}", show(source)), e))
}

#[cfg(unix)]
fn copy_link(source: &Path, target: &Path) -> Done {
    let points_at = fs::read_link(source)
        .map_err(|e| Trouble::failed(format!("Could not read {}", show(source)), e))?;
    std::os::unix::fs::symlink(points_at, target)
        .map_err(|e| Trouble::failed(format!("Could not copy {}", show(source)), e))
}

#[cfg(not(unix))]
fn copy_link(source: &Path, target: &Path) -> Done {
    fs::copy(source, target)
        .map(|_| ())
        .map_err(|e| Trouble::failed(format!("Could not copy {}", show(source)), e))
}

/// Copy a folder and everything under it.
///
/// Iterative rather than recursive: a deep tree — or a link loop
/// that slipped past the check — would otherwise overflow the stack
/// and take the window with it.
fn copy_tree(source: &Path, target: &Path) -> Done {
    fs::create_dir_all(target)
        .map_err(|e| Trouble::failed(format!("Could not make {}", show(target)), e))?;

    let mut pending = vec![(source.to_path_buf(), target.to_path_buf())];
    while let Some((from, to)) = pending.pop() {
        let entries = fs::read_dir(&from)
            .map_err(|e| Trouble::failed(format!("Could not read {}", show(&from)), e))?;
        for entry in entries.flatten() {
            let child = entry.path();
            let Some(name) = child.file_name() else {
                continue;
            };
            let into = to.join(name);
            let kind = entry.file_type().map_err(|e| {
                Trouble::failed(format!("Could not read {}", show(&child)), e)
            })?;
            if kind.is_symlink() {
                copy_link(&child, &into)?;
            } else if kind.is_dir() {
                fs::create_dir_all(&into)
                    .map_err(|e| Trouble::failed(format!("Could not make {}", show(&into)), e))?;
                pending.push((child, into));
            } else {
                fs::copy(&child, &into).map(|_| ()).map_err(|e| {
                    Trouble::failed(format!("Could not copy {}", show(&child)), e)
                })?;
            }
        }
    }
    Ok(())
}

/// Delete something outright. Used by the trash fallback and by
/// Shift-Delete.
pub fn remove(path: &Path) -> Done {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| Trouble::failed(format!("Could not read {}", show(path)), e))?;
    let outcome = if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    outcome.map_err(|e| Trouble::failed(format!("Could not delete {}", show(path)), e))
}

/// Move something to the trash, so it can be put back.
///
/// Falls back to a real delete only when there is no trash to move
/// it to — a file on another filesystem, or no home directory. The
/// caller is told which happened so it can say so.
pub fn trash(path: &Path) -> Done<bool> {
    let Some(trash) = ops::trash_directory() else {
        remove(path)?;
        return Ok(false);
    };
    let files = trash.join("files");
    let info = trash.join("info");
    if fs::create_dir_all(&files).is_err() || fs::create_dir_all(&info).is_err() {
        remove(path)?;
        return Ok(false);
    }

    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        remove(path)?;
        return Ok(false);
    };
    // The name in the trash and the name of its record have to
    // match, or the record is orphaned and the file cannot be put
    // back.
    let name = ops::free_name(name, &ops::names_in(&files));
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // The record is written first. If the move then fails nothing
    // has been lost, whereas a file in the trash with no record
    // cannot be restored.
    let record = info.join(format!("{name}.trashinfo"));
    let absolute = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if fs::write(&record, ops::trash_info(&absolute, at)).is_err() {
        remove(path)?;
        return Ok(false);
    }

    match fs::rename(path, files.join(&name)) {
        Ok(()) => Ok(true),
        Err(error) if is_cross_device(&error) => {
            // Another filesystem. Its own trash is the right place
            // and this one is not, so delete outright rather than
            // copying every byte to the home directory.
            let _ = fs::remove_file(&record);
            remove(path)?;
            Ok(false)
        }
        Err(error) => {
            let _ = fs::remove_file(&record);
            Err(Trouble::failed(
                format!("Could not move {} to the trash", show(path)),
                error,
            ))
        }
    }
}

/// A path as it should appear in a message: the name, not the lot.
fn show(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of its own for each test, cleaned up after.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "bitui-disk-{}-{label}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("a sandbox");
            Sandbox(path)
        }
        fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.at(name);
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::write(&path, text).expect("a file");
            path
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_folder_appears_and_a_second_gets_its_own_name() {
        let box_ = Sandbox::new("mkdir");
        let first = create_folder(&box_.0, "Projects").expect("a folder");
        assert_eq!(first.file_name().unwrap(), "Projects");
        assert!(first.is_dir());

        let second = create_folder(&box_.0, "Projects").expect("another folder");
        assert_eq!(second.file_name().unwrap(), "Projects copy");
        assert!(second.is_dir());
        assert!(first.is_dir(), "the first should not have been replaced");
    }

    #[test]
    fn a_name_that_would_escape_the_folder_makes_nothing() {
        let box_ = Sandbox::new("escape");
        let outcome = create_folder(&box_.0, "../escaped");
        assert!(matches!(outcome, Err(Trouble::Refused(Refusal::BadName(_)))));
        assert!(!box_.0.parent().unwrap().join("escaped").exists());
    }

    #[test]
    fn renaming_over_something_is_refused_rather_than_done() {
        let box_ = Sandbox::new("rename");
        let one = box_.write("one.txt", "first");
        box_.write("two.txt", "second");

        let outcome = rename(&one, "two.txt");
        assert!(outcome.is_err(), "it should not overwrite two.txt");
        assert_eq!(fs::read_to_string(box_.at("two.txt")).unwrap(), "second");
        assert!(one.exists(), "and the original should still be there");

        let moved = rename(&one, "three.txt").expect("a rename");
        assert_eq!(fs::read_to_string(&moved).unwrap(), "first");
        assert!(!one.exists());
    }

    #[test]
    fn copying_into_the_same_folder_makes_a_copy_rather_than_overwriting() {
        let box_ = Sandbox::new("samecopy");
        let one = box_.write("notes.txt", "mine");
        let troubles = paste(std::slice::from_ref(&one), &box_.0, Clip::Copy);
        assert!(troubles.is_empty(), "{:?}", troubles[0].message());
        assert_eq!(fs::read_to_string(&one).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(box_.at("notes copy.txt")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn moving_within_the_same_folder_does_nothing_at_all() {
        let box_ = Sandbox::new("samemove");
        let one = box_.write("notes.txt", "mine");
        let troubles = paste(std::slice::from_ref(&one), &box_.0, Clip::Cut);
        assert!(troubles.is_empty());
        assert!(one.exists(), "the file should not have been renamed");
        assert!(!box_.at("notes copy.txt").exists());
    }

    #[test]
    fn a_folder_is_copied_with_everything_in_it() {
        let box_ = Sandbox::new("tree");
        box_.write("tree/a.txt", "a");
        box_.write("tree/deep/b.txt", "b");
        box_.write("tree/deep/deeper/c.txt", "c");
        fs::create_dir_all(box_.at("into")).unwrap();

        let troubles = paste(&[box_.at("tree")], &box_.at("into"), Clip::Copy);
        assert!(troubles.is_empty(), "{}", troubles[0].message());
        assert_eq!(
            fs::read_to_string(box_.at("into/tree/deep/deeper/c.txt")).unwrap(),
            "c"
        );
        assert_eq!(fs::read_to_string(box_.at("into/tree/a.txt")).unwrap(), "a");
        // And the original is untouched.
        assert!(box_.at("tree/a.txt").exists());
    }

    #[test]
    fn a_folder_cannot_be_pasted_inside_itself() {
        let box_ = Sandbox::new("inside");
        box_.write("tree/deep/b.txt", "b");
        let troubles = paste(&[box_.at("tree")], &box_.at("tree/deep"), Clip::Cut);
        assert_eq!(troubles.len(), 1);
        assert!(matches!(
            troubles[0],
            Trouble::Refused(Refusal::IntoItself)
        ));
        // Nothing moved.
        assert!(box_.at("tree/deep/b.txt").exists());
    }

    #[test]
    fn one_failure_does_not_abandon_the_rest() {
        let box_ = Sandbox::new("partial");
        let good = box_.write("good.txt", "here");
        let missing = box_.at("not-there.txt");
        fs::create_dir_all(box_.at("into")).unwrap();

        let troubles = paste(&[missing, good], &box_.at("into"), Clip::Copy);
        assert_eq!(troubles.len(), 1, "exactly the missing one should fail");
        assert!(
            box_.at("into/good.txt").exists(),
            "the file that was there should have been copied anyway"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_copied_as_a_link_not_as_its_target() {
        let box_ = Sandbox::new("link");
        let real = box_.write("real.txt", "contents");
        let link = box_.at("link.txt");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        fs::create_dir_all(box_.at("into")).unwrap();

        let troubles = paste(&[link], &box_.at("into"), Clip::Copy);
        assert!(troubles.is_empty(), "{}", troubles[0].message());
        let copied = box_.at("into/link.txt");
        assert!(
            fs::symlink_metadata(&copied).unwrap().file_type().is_symlink(),
            "the copy should still be a link"
        );
        assert_eq!(fs::read_link(&copied).unwrap(), real);
    }

    #[test]
    fn deleting_a_folder_takes_what_is_in_it() {
        let box_ = Sandbox::new("rm");
        box_.write("tree/deep/b.txt", "b");
        remove(&box_.at("tree")).expect("a delete");
        assert!(!box_.at("tree").exists());
    }

    #[cfg(unix)]
    #[test]
    fn deleting_a_link_to_a_folder_does_not_empty_the_folder() {
        let box_ = Sandbox::new("rmlink");
        box_.write("real/keep.txt", "keep me");
        let link = box_.at("pointer");
        std::os::unix::fs::symlink(box_.at("real"), &link).unwrap();

        remove(&link).expect("a delete");
        assert!(!link.exists());
        assert!(
            box_.at("real/keep.txt").exists(),
            "deleting the link must not delete through it"
        );
    }

    #[test]
    fn trashing_moves_the_file_and_writes_a_record_that_can_restore_it() {
        let box_ = Sandbox::new("trash");
        // A trash of our own, so the person's real one is never
        // touched by the tests.
        let home = box_.at("data");
        fs::create_dir_all(&home).unwrap();
        let previous = std::env::var_os("XDG_DATA_HOME");
        // Safe here: these tests are single-threaded within the
        // process for this variable, and it is put back below.
        std::env::set_var("XDG_DATA_HOME", &home);

        let doomed = box_.write("notes.txt", "some text");
        let went_to_trash = trash(&doomed).expect("a trashing");

        assert!(went_to_trash, "it should have gone to the trash");
        assert!(!doomed.exists());
        let in_trash = home.join("Trash/files/notes.txt");
        assert_eq!(fs::read_to_string(&in_trash).unwrap(), "some text");

        let record = fs::read_to_string(home.join("Trash/info/notes.txt.trashinfo"))
            .expect("a record");
        assert!(record.contains("[Trash Info]"));
        assert!(
            record.contains("notes.txt"),
            "the record must say where it came from: {record}"
        );

        match previous {
            Some(value) => std::env::set_var("XDG_DATA_HOME", value),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
    }
}
