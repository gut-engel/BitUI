//! Which icon names to ask the theme for.
//!
//! The naming part of the freedesktop icon specification, as it
//! applies to a file manager: a PDF is `application-pdf`, and when
//! the theme has no such icon the fallback is `text-x-generic`,
//! which every theme has. The machinery that searches a theme is
//! in `bitui_draw::icons::theme`; this is the file manager's own
//! vocabulary and stays here.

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
}
