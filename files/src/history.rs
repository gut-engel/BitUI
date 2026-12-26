//! Where the window has been, so Back and Forward mean something.
//!
//! The browser model, because it is the one everybody already knows:
//! going somewhere new from the middle of the history throws away
//! what was ahead.

use std::path::{Path, PathBuf};

/// A back and forward stack over places visited.
#[derive(Debug, Clone)]
pub struct History {
    places: Vec<PathBuf>,
    /// Index into `places` of where we are now. Always valid:
    /// `places` is never empty.
    at: usize,
}

impl History {
    /// Start at a place. There is always somewhere to be.
    pub fn new(start: PathBuf) -> Self {
        Self {
            places: vec![start],
            at: 0,
        }
    }

    /// Where we are.
    pub fn here(&self) -> &Path {
        &self.places[self.at]
    }

    /// Go somewhere, throwing away anything that was ahead.
    ///
    /// Going to where we already are does nothing at all — not even
    /// a duplicate entry — so double-clicking the same folder twice
    /// does not need two Backs to undo.
    pub fn go(&mut self, place: PathBuf) {
        if self.places[self.at] == place {
            return;
        }
        self.places.truncate(self.at + 1);
        self.places.push(place);
        self.at = self.places.len() - 1;
        // A history that grew without limit would hold every
        // directory ever opened, and their paths, for the life of
        // the window. Two hundred is far past what anyone goes back
        // through.
        const LIMIT: usize = 200;
        if self.places.len() > LIMIT {
            let excess = self.places.len() - LIMIT;
            self.places.drain(0..excess);
            self.at -= excess;
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.at > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.at + 1 < self.places.len()
    }

    /// Step back, returning where we now are, or `None` at the start.
    pub fn back(&mut self) -> Option<&Path> {
        if !self.can_go_back() {
            return None;
        }
        self.at -= 1;
        Some(&self.places[self.at])
    }

    /// Step forward, returning where we now are, or `None` at the end.
    pub fn forward(&mut self) -> Option<&Path> {
        if !self.can_go_forward() {
            return None;
        }
        self.at += 1;
        Some(&self.places[self.at])
    }

    /// The parent of where we are, if there is one.
    ///
    /// The root has no parent, and neither does a relative path with
    /// nothing left to strip, so Up is simply unavailable there
    /// rather than going somewhere surprising.
    pub fn parent(&self) -> Option<PathBuf> {
        self.here().parent().map(Path::to_path_buf)
    }
}

/// The parts of a path, as a row of buttons leading back to the root.
///
/// Each is the name to show and the path to go to if it is clicked.
/// The root is shown as a disk rather than as an empty name.
pub fn crumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut crumbs = Vec::new();
    let mut built = PathBuf::new();
    for part in path.components() {
        use std::path::Component;
        match part {
            Component::RootDir => {
                built.push("/");
                crumbs.push(("Computer".to_owned(), built.clone()));
            }
            Component::Normal(name) => {
                built.push(name);
                crumbs.push((name.to_string_lossy().into_owned(), built.clone()));
            }
            // A path given on the command line can be relative or
            // have `..` in it. Kept as written rather than resolved,
            // because resolving would need the disk and this does
            // not.
            Component::CurDir => {}
            Component::ParentDir => {
                built.push("..");
                crumbs.push(("..".to_owned(), built.clone()));
            }
            Component::Prefix(prefix) => {
                built.push(prefix.as_os_str());
                crumbs.push((prefix.as_os_str().to_string_lossy().into_owned(), built.clone()));
            }
        }
    }
    if crumbs.is_empty() {
        crumbs.push(("Computer".to_owned(), PathBuf::from("/")));
    }
    crumbs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn there_is_always_somewhere_to_be() {
        let history = History::new(at("/home/someone"));
        assert_eq!(history.here(), Path::new("/home/someone"));
        assert!(!history.can_go_back());
        assert!(!history.can_go_forward());
    }

    #[test]
    fn back_and_forward_retrace_the_same_path() {
        let mut history = History::new(at("/a"));
        history.go(at("/a/b"));
        history.go(at("/a/b/c"));

        assert_eq!(history.back(), Some(Path::new("/a/b")));
        assert_eq!(history.back(), Some(Path::new("/a")));
        assert_eq!(history.back(), None, "there is nothing before the start");
        assert_eq!(history.here(), Path::new("/a"));

        assert_eq!(history.forward(), Some(Path::new("/a/b")));
        assert_eq!(history.forward(), Some(Path::new("/a/b/c")));
        assert_eq!(history.forward(), None);
    }

    #[test]
    fn going_somewhere_new_throws_away_what_was_ahead() {
        let mut history = History::new(at("/a"));
        history.go(at("/a/b"));
        history.go(at("/a/b/c"));
        history.back();
        assert!(history.can_go_forward());

        history.go(at("/a/b/elsewhere"));
        assert!(
            !history.can_go_forward(),
            "the branch that was abandoned should not still be ahead"
        );
        assert_eq!(history.here(), Path::new("/a/b/elsewhere"));
        assert_eq!(history.back(), Some(Path::new("/a/b")));
    }

    #[test]
    fn going_where_we_already_are_is_not_a_step() {
        let mut history = History::new(at("/a"));
        history.go(at("/a/b"));
        history.go(at("/a/b"));
        history.go(at("/a/b"));
        assert_eq!(history.back(), Some(Path::new("/a")));
        assert!(
            !history.can_go_back(),
            "three visits to one folder should not need three Backs"
        );
    }

    #[test]
    fn the_history_does_not_grow_without_limit() {
        let mut history = History::new(at("/start"));
        for index in 0..500 {
            history.go(at(&format!("/place/{index}")));
        }
        assert_eq!(history.here(), Path::new("/place/499"));
        assert!(history.places.len() <= 200);
        // And it is still coherent: walking all the way back lands
        // somewhere real rather than panicking or losing the index.
        while history.back().is_some() {}
        assert!(history.here().starts_with("/place"));
    }

    #[test]
    fn up_is_the_parent_and_the_root_has_none() {
        let history = History::new(at("/home/someone/Documents"));
        assert_eq!(history.parent(), Some(at("/home/someone")));
        assert_eq!(History::new(at("/")).parent(), None);
    }

    #[test]
    fn the_crumbs_lead_back_to_the_root() {
        let trail = crumbs(Path::new("/home/someone/Pictures"));
        let names: Vec<&str> = trail.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Computer", "home", "someone", "Pictures"]);
        let paths: Vec<&Path> = trail.iter().map(|(_, path)| path.as_path()).collect();
        assert_eq!(
            paths,
            [
                Path::new("/"),
                Path::new("/home"),
                Path::new("/home/someone"),
                Path::new("/home/someone/Pictures"),
            ]
        );
    }

    #[test]
    fn the_root_itself_is_one_crumb() {
        let trail = crumbs(Path::new("/"));
        assert_eq!(trail.len(), 1);
        assert_eq!(trail[0].1, at("/"));
    }
}
