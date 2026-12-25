//! Finding pictures to offer as a desktop background.
//!
//! Settings has no file dialog — BitUI has no toolkit, and a file
//! chooser is a large thing to write for one setting — so instead it
//! looks where pictures actually live and offers what it finds. A path
//! typed into the config file by hand still works and is still shown;
//! this only decides what the picker can reach without typing.

use std::path::{Path, PathBuf};

/// Extensions the compositor can decode. Kept in step with the
/// features enabled on `bitui-draw` in the compositor's Cargo.toml:
/// offering a picture that cannot be decoded is worse than not
/// offering it.
const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"];

/// How deep to look. Pictures are usually one or two levels down
/// (`Pictures/Wallpapers/x.jpg`); walking a whole home directory to
/// find them would be slow and is not what anyone wants.
const MAX_DEPTH: usize = 2;

/// At most this many, so a directory of ten thousand photographs does
/// not turn the picker into a scrolling marathon or the startup into a
/// pause.
const MAX_PICTURES: usize = 200;

/// Where to look, best first.
pub fn directories() -> Vec<PathBuf> {
    let mut places = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        places.push(home.join("Pictures/Wallpapers"));
        places.push(home.join("Pictures"));
        places.push(home.join("Wallpapers"));
    }
    places.push(PathBuf::from("/usr/share/backgrounds"));
    places.push(PathBuf::from("/usr/share/wallpapers"));
    places
}

/// Whether this is a file the compositor could show.
pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            let lower = extension.to_ascii_lowercase();
            EXTENSIONS.contains(&lower.as_str())
        })
}

/// Every picture in `directories`, sorted, without duplicates.
pub fn discover() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for directory in directories() {
        collect(&directory, 0, &mut found);
        if found.len() >= MAX_PICTURES {
            break;
        }
    }
    found.sort();
    found.dedup();
    found.truncate(MAX_PICTURES);
    found
}

fn collect(directory: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || found.len() >= MAX_PICTURES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    // Sorted, so the order does not depend on the order the filesystem
    // happens to hand them back and the picker does not reshuffle
    // itself between runs.
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if found.len() >= MAX_PICTURES {
            return;
        }
        // Not `symlink_metadata`: a symlinked wallpaper directory is a
        // normal way to keep them, and following it is what the person
        // meant. Depth still bounds the walk.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            collect(&path, depth + 1, found);
        } else if meta.is_file() && is_picture(&path) {
            found.push(path);
        }
    }
}

/// The name to show for a picture: its file name without the
/// extension, tidied up.
pub fn label(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.replace(['_', '-'], " "))
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formats_the_compositor_can_decode_are_offered() {
        for name in ["a.png", "b.JPG", "c.jpeg", "d.webp", "e.Bmp", "f.tiff", "g.gif"] {
            assert!(is_picture(Path::new(name)), "{name} should be offered");
        }
    }

    #[test]
    fn things_that_are_not_pictures_are_not_offered() {
        for name in ["notes.txt", "song.mp3", "clip.mp4", "archive.tar.gz", "noextension"] {
            assert!(!is_picture(Path::new(name)), "{name} should not be offered");
        }
    }

    #[test]
    fn a_name_is_made_readable_rather_than_shown_as_a_filename() {
        assert_eq!(label(Path::new("/a/b/misty_ridge-2.png")), "misty ridge 2");
        assert_eq!(label(Path::new("/a/b/Sunset.jpg")), "Sunset");
    }

    #[test]
    fn the_search_stops_rather_than_walking_a_whole_home_directory() {
        let root = std::env::temp_dir().join(format!("bitui-pics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // One picture at each depth, and one too deep to be found.
        let deep = root.join("one/two/three/four");
        std::fs::create_dir_all(&deep).expect("a tree");
        std::fs::write(root.join("top.png"), b"x").expect("a file");
        std::fs::write(root.join("one/second.png"), b"x").expect("a file");
        std::fs::write(root.join("one/two/third.png"), b"x").expect("a file");
        std::fs::write(deep.join("buried.png"), b"x").expect("a file");

        let mut found = Vec::new();
        collect(&root, 0, &mut found);
        let names: Vec<String> = found
            .iter()
            .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
            .collect();
        assert!(names.contains(&"top.png".to_owned()));
        assert!(names.contains(&"third.png".to_owned()));
        assert!(
            !names.contains(&"buried.png".to_owned()),
            "walked deeper than it should have: {names:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_that_is_not_there_is_not_an_error() {
        let mut found = Vec::new();
        collect(Path::new("/nonexistent/pictures"), 0, &mut found);
        assert!(found.is_empty());
    }

    #[test]
    fn the_number_offered_is_capped() {
        let root = std::env::temp_dir().join(format!("bitui-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a directory");
        for index in 0..(MAX_PICTURES + 25) {
            std::fs::write(root.join(format!("{index:04}.png")), b"x").expect("a file");
        }
        let mut found = Vec::new();
        collect(&root, 0, &mut found);
        assert!(
            found.len() <= MAX_PICTURES,
            "{} pictures offered, cap is {MAX_PICTURES}",
            found.len()
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
