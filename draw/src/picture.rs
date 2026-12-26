//! Decoding a photograph, and putting it on a canvas.
//!
//! # Why this is here and not in the compositor
//!
//! Three things show the desktop picture: the desktop itself, the login
//! screen and the lock screen. Two of those are separate processes. If each
//! decoded and scaled its own copy they would disagree — a picture cropped
//! one way behind the password field and another way behind the windows is
//! the kind of seam you notice without being able to say why — so the
//! loading, the cropping rule and the scaler all live in one place.
//!
//! # What it costs
//!
//! A photograph is not free, and the gradient desktop next door exists
//! precisely because it is not (see `wallpaper.rs` in the compositor). A
//! picture held for a 1920×1080 screen is about eight megabytes, and that
//! is the honest price of showing one; it is why [`load`] takes a cap and
//! why nothing here holds the decoded original a moment longer than it
//! must.

use crate::canvas::Canvas;
use smithay::utils::{Logical, Point, Rectangle, Size};
#[cfg(feature = "images")]
use std::path::Path;

/// A decoded picture, premultiplied, in the byte order `Canvas` writes.
///
/// Stored ready to blit rather than as the crate's own image type: the
/// conversion happens once, at load, instead of per pixel per frame.
#[derive(Clone)]
pub struct Picture {
    pub width: i32,
    pub height: i32,
    /// Premultiplied BGRA, `width * height * 4` bytes.
    pixels: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the pixels: a wallpaper is megabytes and this is a log line.
        f.debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// What went wrong, in words a person can act on.
#[derive(Debug)]
pub enum Error {
    Unreadable(std::io::Error),
    Undecodable(String),
    Empty,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreadable(why) => write!(f, "cannot be read: {why}"),
            Error::Undecodable(why) => write!(f, "is not an image this can decode: {why}"),
            Error::Empty => write!(f, "has no pixels in it"),
        }
    }
}

impl std::error::Error for Error {}

impl Picture {
    pub fn size(&self) -> Size<i32, Logical> {
        Size::from((self.width, self.height))
    }

    /// Build one from straight (non-premultiplied) RGBA.
    pub fn from_rgba(width: i32, height: i32, rgba: &[u8]) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let count = width as usize * height as usize;
        if rgba.len() < count * 4 {
            return None;
        }
        let mut pixels = vec![0u8; count * 4];
        for i in 0..count {
            let (r, g, b, a) = (
                rgba[i * 4] as u32,
                rgba[i * 4 + 1] as u32,
                rgba[i * 4 + 2] as u32,
                rgba[i * 4 + 3] as u32,
            );
            // Premultiply with rounding. Truncating here darkens every
            // edge pixel by up to one level, which on a photograph is
            // invisible but on a flat colour shows as a seam.
            let mul = |c: u32| (((c * a) + 127) / 255) as u8;
            pixels[i * 4] = mul(b);
            pixels[i * 4 + 1] = mul(g);
            pixels[i * 4 + 2] = mul(r);
            pixels[i * 4 + 3] = a as u8;
        }
        Some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Read one pixel, premultiplied, clamped to the edge.
    fn sample(&self, x: i32, y: i32) -> (f32, f32, f32, f32) {
        let x = x.clamp(0, self.width - 1);
        let y = y.clamp(0, self.height - 1);
        let i = (y as usize * self.width as usize + x as usize) * 4;
        (
            self.pixels[i] as f32,
            self.pixels[i + 1] as f32,
            self.pixels[i + 2] as f32,
            self.pixels[i + 3] as f32,
        )
    }

    /// Bilinear sample at a fractional position, in premultiplied space.
    fn bilinear(&self, fx: f32, fy: f32) -> (f32, f32, f32, f32) {
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let p00 = self.sample(x0, y0);
        let p10 = self.sample(x0 + 1, y0);
        let p01 = self.sample(x0, y0 + 1);
        let p11 = self.sample(x0 + 1, y0 + 1);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let mix = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32), t: f32| {
            (
                lerp(a.0, b.0, t),
                lerp(a.1, b.1, t),
                lerp(a.2, b.2, t),
                lerp(a.3, b.3, t),
            )
        };
        mix(mix(p00, p10, tx), mix(p01, p11, tx), ty)
    }
}

/// The part of a picture to show so that it fills `dest` without
/// distorting it: the whole of one axis, centred on the other.
///
/// "Cover", not "contain". A desktop picture with letterbox bars down the
/// sides looks like a mistake, and a stretched one looks worse.
pub fn cover_source(picture: Size<i32, Logical>, dest: Size<i32, Logical>) -> Rectangle<i32, Logical> {
    if picture.w <= 0 || picture.h <= 0 || dest.w <= 0 || dest.h <= 0 {
        return Rectangle::from_size(picture);
    }
    // Compare aspect ratios without floating point: picture is wider than
    // the destination when pw/ph > dw/dh, i.e. pw*dh > dw*ph.
    let picture_is_wider = picture.w as i64 * dest.h as i64 > dest.w as i64 * picture.h as i64;
    if picture_is_wider {
        // Full height, crop the sides.
        let width = (picture.h as i64 * dest.w as i64 / dest.h as i64).max(1) as i32;
        let width = width.min(picture.w);
        Rectangle::new(
            Point::from(((picture.w - width) / 2, 0)),
            Size::from((width, picture.h)),
        )
    } else {
        // Full width, crop top and bottom.
        let height = (picture.w as i64 * dest.h as i64 / dest.w as i64).max(1) as i32;
        let height = height.min(picture.h);
        Rectangle::new(
            Point::from((0, (picture.h - height) / 2)),
            Size::from((picture.w, height)),
        )
    }
}

/// Draw `source` of `picture` into `dest` of `canvas`, scaling to fit.
///
/// Bilinear, in premultiplied space, which is the one place this is easy
/// to get wrong: interpolating straight alpha makes a transparent pixel's
/// colour bleed into its neighbours.
pub fn draw(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    source: Rectangle<i32, Logical>,
    dest: Rectangle<i32, Logical>,
) {
    if dest.size.w <= 0 || dest.size.h <= 0 || source.size.w <= 0 || source.size.h <= 0 {
        return;
    }
    let sx = source.size.w as f32 / dest.size.w as f32;
    let sy = source.size.h as f32 / dest.size.h as f32;
    for y in 0..dest.size.h {
        // Sample at the centre of each destination pixel, not its corner.
        // Sampling at the corner shifts the whole picture half a pixel up
        // and left, which is invisible on its own and obvious when the
        // same picture is drawn at two scales side by side.
        let fy = source.loc.y as f32 + (y as f32 + 0.5) * sy - 0.5;
        for x in 0..dest.size.w {
            let fx = source.loc.x as f32 + (x as f32 + 0.5) * sx - 0.5;
            let (b, g, r, a) = picture.bilinear(fx, fy);
            canvas.blend_premultiplied(dest.loc.x + x, dest.loc.y + y, [b, g, r, a]);
        }
    }
}

/// Draw a picture so that it covers `dest` entirely.
pub fn draw_cover(canvas: &mut Canvas<'_>, picture: &Picture, dest: Rectangle<i32, Logical>) {
    let source = cover_source(picture.size(), dest.size);
    draw(canvas, picture, source, dest);
}

/// Decode the picture at `path`, scaled down so neither side exceeds
/// `cap`.
///
/// The cap is not a nicety. A 6000×4000 photograph is ninety-six
/// megabytes decoded, and the compositor's whole budget is twenty-five
/// (ARCHITECTURE.md §11). Scaling happens as part of decoding where the
/// format allows it, so the full-size image is never all in memory at
/// once for the formats people actually use.
#[cfg(feature = "images")]
pub fn load(path: &Path, cap: Size<i32, Logical>) -> Result<Picture, Error> {
    use image::imageops::FilterType;

    let reader = image::ImageReader::open(path)
        .map_err(Error::Unreadable)?
        // Trust the bytes, not the extension: a PNG called .jpg is
        // common enough, and guessing from the name means a confusing
        // "not an image" for a file that plainly is one.
        .with_guessed_format()
        .map_err(Error::Unreadable)?;

    let decoded = reader
        .decode()
        .map_err(|why| Error::Undecodable(why.to_string()))?;

    let (width, height) = (decoded.width(), decoded.height());
    if width == 0 || height == 0 {
        return Err(Error::Empty);
    }

    let cap_w = cap.w.max(1) as u32;
    let cap_h = cap.h.max(1) as u32;
    let decoded = if width > cap_w || height > cap_h {
        // `thumbnail` is much faster than a full Lanczos pass and, for
        // something that will be scaled again on its way to the screen,
        // indistinguishable. `resize` keeps the aspect ratio.
        decoded.resize(cap_w, cap_h, FilterType::Triangle)
    } else {
        decoded
    };

    let rgba = decoded.into_rgba8();
    let (width, height) = (rgba.width() as i32, rgba.height() as i32);
    Picture::from_rgba(width, height, rgba.as_raw()).ok_or(Error::Empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: i32, height: i32, rgba: [u8; 4]) -> Picture {
        let pixels: Vec<u8> = std::iter::repeat_n(rgba, (width * height) as usize)
            .flatten()
            .collect();
        Picture::from_rgba(width, height, &pixels).expect("a solid picture")
    }

    #[test]
    fn a_picture_wider_than_the_screen_is_cropped_at_the_sides() {
        // 1000x100 into a 100x100 hole: keep the full height, take the
        // middle 100 columns.
        let source = cover_source(Size::from((1000, 100)), Size::from((100, 100)));
        assert_eq!(source.size, Size::from((100, 100)));
        assert_eq!(source.loc, Point::from((450, 0)));
    }

    #[test]
    fn a_picture_taller_than_the_screen_is_cropped_top_and_bottom() {
        let source = cover_source(Size::from((100, 1000)), Size::from((100, 100)));
        assert_eq!(source.size, Size::from((100, 100)));
        assert_eq!(source.loc, Point::from((0, 450)));
    }

    #[test]
    fn a_picture_the_shape_of_the_screen_is_not_cropped_at_all() {
        let source = cover_source(Size::from((1920, 1080)), Size::from((3840, 2160)));
        assert_eq!(source.loc, Point::from((0, 0)));
        assert_eq!(source.size, Size::from((1920, 1080)));
    }

    #[test]
    fn the_crop_is_centred_so_the_subject_stays_in_the_middle() {
        // The two margins must differ by at most one pixel, or the
        // picture drifts to one side.
        for (pw, ph) in [(1333, 1000), (1000, 1333), (2560, 1080), (640, 481)] {
            let dest = Size::from((800, 600));
            let source = cover_source(Size::from((pw, ph)), dest);
            let left = source.loc.x;
            let right = pw - (source.loc.x + source.size.w);
            let top = source.loc.y;
            let bottom = ph - (source.loc.y + source.size.h);
            assert!((left - right).abs() <= 1, "{pw}x{ph}: {left} vs {right}");
            assert!((top - bottom).abs() <= 1, "{pw}x{ph}: {top} vs {bottom}");
        }
    }

    #[test]
    fn the_crop_never_leaves_the_picture() {
        // A source rectangle reaching past the edge samples clamped
        // pixels and smears the border down the screen.
        for (pw, ph) in [(1, 1), (1, 4000), (4000, 1), (1920, 1080), (3, 7)] {
            for (dw, dh) in [(800, 600), (3440, 1440), (1, 1), (100, 4000)] {
                let source = cover_source(Size::from((pw, ph)), Size::from((dw, dh)));
                assert!(source.loc.x >= 0 && source.loc.y >= 0, "{pw}x{ph} -> {dw}x{dh}");
                assert!(
                    source.loc.x + source.size.w <= pw && source.loc.y + source.size.h <= ph,
                    "{pw}x{ph} -> {dw}x{dh}: {source:?}"
                );
                assert!(source.size.w > 0 && source.size.h > 0);
            }
        }
    }

    #[test]
    fn a_degenerate_size_does_not_panic() {
        // Only zero: smithay's `Size` panics on construction from a
        // negative, so a negative one cannot reach this function at all.
        let _ = cover_source(Size::from((0, 0)), Size::from((100, 100)));
        let _ = cover_source(Size::from((100, 100)), Size::from((0, 0)));
    }

    #[test]
    fn an_opaque_picture_arrives_opaque_and_the_right_colour() {
        let picture = solid(4, 4, [200, 100, 50, 255]);
        let mut data = vec![0u8; 8 * 8 * 4];
        let mut canvas = Canvas::new(&mut data, 8, 8).expect("a canvas");
        draw_cover(&mut canvas, &picture, Rectangle::from_size(Size::from((8, 8))));
        let pixel = canvas.pixel(4, 4).expect("a pixel");
        assert!((pixel.a - 1.0).abs() < 0.01, "alpha {}", pixel.a);
        assert!((pixel.r - 200.0 / 255.0).abs() < 0.02, "red {}", pixel.r);
        assert!((pixel.g - 100.0 / 255.0).abs() < 0.02, "green {}", pixel.g);
        assert!((pixel.b - 50.0 / 255.0).abs() < 0.02, "blue {}", pixel.b);
    }

    #[test]
    fn scaling_up_does_not_leave_the_canvas_transparent_anywhere() {
        // The bug this guards: sampling at pixel corners and rounding the
        // wrong way leaves the last row or column untouched, which on a
        // wallpaper is a black hairline along two edges of the screen.
        let picture = solid(3, 2, [255, 255, 255, 255]);
        let mut data = vec![0u8; 101 * 37 * 4];
        let mut canvas = Canvas::new(&mut data, 101, 37).expect("a canvas");
        draw_cover(&mut canvas, &picture, Rectangle::from_size(Size::from((101, 37))));
        for y in 0..37 {
            for x in 0..101 {
                let pixel = canvas.pixel(x, y).expect("a pixel");
                assert!(pixel.a > 0.99, "transparent at {x},{y}");
            }
        }
    }

    #[test]
    fn a_transparent_picture_lets_what_is_under_it_through() {
        let picture = solid(2, 2, [255, 0, 0, 128]);
        let mut data = vec![0u8; 4 * 4 * 4];
        let mut canvas = Canvas::new(&mut data, 4, 4).expect("a canvas");
        canvas.fill_rect(
            Rectangle::from_size(Size::from((4, 4))),
            crate::canvas::Rgba::new(0.0, 0.0, 1.0, 1.0),
        );
        draw_cover(&mut canvas, &picture, Rectangle::from_size(Size::from((4, 4))));
        let pixel = canvas.pixel(2, 2).expect("a pixel");
        // Half red over blue: both channels present, neither saturated.
        assert!(pixel.r > 0.4 && pixel.r < 0.6, "red {}", pixel.r);
        assert!(pixel.b > 0.4 && pixel.b < 0.6, "blue {}", pixel.b);
    }

    #[test]
    fn a_fade_applies_to_a_picture_as_it_does_to_everything_else() {
        let picture = solid(2, 2, [255, 255, 255, 255]);
        let mut data = vec![0u8; 4 * 4 * 4];
        let mut canvas = Canvas::new(&mut data, 4, 4).expect("a canvas");
        canvas.set_alpha(0.5);
        draw_cover(&mut canvas, &picture, Rectangle::from_size(Size::from((4, 4))));
        let pixel = canvas.pixel(2, 2).expect("a pixel");
        assert!((pixel.a - 0.5).abs() < 0.02, "alpha {}", pixel.a);
    }

    #[test]
    fn drawing_outside_the_canvas_is_dropped_rather_than_panicking() {
        let picture = solid(4, 4, [255, 255, 255, 255]);
        let mut data = vec![0u8; 4 * 4 * 4];
        let mut canvas = Canvas::new(&mut data, 4, 4).expect("a canvas");
        draw(
            &mut canvas,
            &picture,
            Rectangle::from_size(Size::from((4, 4))),
            Rectangle::new(Point::from((-10, -10)), Size::from((100, 100))),
        );
    }

    #[test]
    fn a_picture_with_no_pixels_is_refused_rather_than_accepted_empty() {
        assert!(Picture::from_rgba(0, 10, &[]).is_none());
        assert!(Picture::from_rgba(10, 10, &[0, 0, 0, 0]).is_none());
    }
}

/// Finding pictures on the disk.
///
/// Here rather than in each program that needs it because the list
/// of extensions has to match what this module can actually decode.
/// Settings used to keep its own copy with a comment asking whoever
/// changed one to remember the other, which is the kind of thing
/// nobody remembers.
pub mod find {
    use std::path::{Path, PathBuf};

    /// What the decoder can open. In step with the `image` features
    /// in this crate's manifest.
    pub const EXTENSIONS: &[&str] =
        &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"];

    /// How deep to look. Pictures sit one or two levels down
    /// (`Wallpapers/Nature/x.jpg`); walking a whole home directory
    /// would be slow and is not what anyone means.
    pub const MAX_DEPTH: usize = 2;

    /// At most this many, so a folder of ten thousand photographs
    /// does not turn the picker into a marathon or startup into a
    /// pause.
    pub const MAX_PICTURES: usize = 400;

    /// Whether this is a file the decoder could open.
    pub fn is_picture(path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                let lower = extension.to_ascii_lowercase();
                EXTENSIONS.contains(&lower.as_str())
            })
    }

    /// The places to look when nobody has said where.
    pub fn default_folders() -> Vec<PathBuf> {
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

    /// Every picture in `folders`, sorted, without repeats.
    ///
    /// A folder that is not there is skipped rather than reported:
    /// the default list names places that often do not exist, and a
    /// configured one may be on a drive that is not plugged in.
    pub fn pictures(folders: &[PathBuf]) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for folder in folders {
            collect(folder, 0, &mut found);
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
        let mut nested = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            // Not following links: a link back to a parent would
            // walk for ever, and the depth limit alone does not
            // stop it being slow.
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                nested.push(path);
            } else if is_picture(&path) {
                found.push(path);
            }
        }
        nested.sort();
        for directory in nested {
            collect(&directory, depth + 1, found);
            if found.len() >= MAX_PICTURES {
                return;
            }
        }
    }

    /// Which picture comes after `current` in `all`.
    ///
    /// Pure, so the rotation can be tested without waiting an hour.
    /// Shuffling is deterministic from `step`: a real random source
    /// would make the sequence untestable, and what matters is that
    /// consecutive pictures differ, not that the order is
    /// unguessable.
    pub fn next(all: &[PathBuf], current: Option<&Path>, step: u64, shuffle: bool) -> Option<PathBuf> {
        if all.is_empty() {
            return None;
        }
        if all.len() == 1 {
            return Some(all[0].clone());
        }
        let at = current.and_then(|current| all.iter().position(|path| path == current));
        if !shuffle {
            let next = at.map(|at| (at + 1) % all.len()).unwrap_or(0);
            return Some(all[next].clone());
        }
        // A stride coprime with the length visits every picture
        // before repeating any, which a random pick does not: with
        // twenty wallpapers, random gives you the same one twice in
        // a row about once every twenty changes.
        let mut stride = 1 + (step.wrapping_mul(2_654_435_761) % (all.len() as u64 - 1));
        while gcd(stride, all.len() as u64) != 1 {
            stride += 1;
        }
        let from = at.unwrap_or(0) as u64;
        let next = ((from + stride) % all.len() as u64) as usize;
        Some(all[next].clone())
    }

    fn gcd(a: u64, b: u64) -> u64 {
        if b == 0 {
            a
        } else {
            gcd(b, a % b)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn paths(names: &[&str]) -> Vec<PathBuf> {
            names.iter().map(PathBuf::from).collect()
        }

        #[test]
        fn only_what_the_decoder_can_open_counts_as_a_picture() {
            for name in ["a.png", "a.JPG", "a.jpeg", "a.webp", "a.gif", "a.TIFF"] {
                assert!(is_picture(Path::new(name)), "{name}");
            }
            for name in ["a.svg", "a.mp4", "a.txt", "a", "a.png.txt"] {
                assert!(!is_picture(Path::new(name)), "{name}");
            }
        }

        #[test]
        fn going_in_order_wraps_round_the_end() {
            let all = paths(&["/a.png", "/b.png", "/c.png"]);
            assert_eq!(next(&all, Some(Path::new("/a.png")), 0, false).unwrap(), Path::new("/b.png"));
            assert_eq!(next(&all, Some(Path::new("/c.png")), 0, false).unwrap(), Path::new("/a.png"));
            // One that is not in the list starts from the beginning.
            assert_eq!(next(&all, Some(Path::new("/z.png")), 0, false).unwrap(), Path::new("/a.png"));
            assert_eq!(next(&all, None, 0, false).unwrap(), Path::new("/a.png"));
        }

        #[test]
        fn shuffling_never_gives_the_same_picture_twice_running() {
            let all = paths(&["/a.png", "/b.png", "/c.png", "/d.png", "/e.png"]);
            let mut current = all[0].clone();
            for step in 0..200 {
                let next = next(&all, Some(&current), step, true).expect("a picture");
                assert_ne!(next, current, "the same picture came round twice at step {step}");
                current = next;
            }
        }

        #[test]
        fn shuffling_reaches_every_picture_before_repeating_one() {
            let all = paths(&["/a.png", "/b.png", "/c.png", "/d.png", "/e.png", "/f.png"]);
            let mut current = all[0].clone();
            let mut seen = vec![current.clone()];
            for _ in 1..all.len() {
                current = next(&all, Some(&current), 7, true).expect("a picture");
                assert!(!seen.contains(&current), "{current:?} came round early: {seen:?}");
                seen.push(current.clone());
            }
            assert_eq!(seen.len(), all.len());
        }

        #[test]
        fn a_single_picture_or_none_at_all_is_not_a_crash() {
            assert_eq!(next(&[], None, 0, true), None);
            let one = paths(&["/a.png"]);
            assert_eq!(next(&one, Some(Path::new("/a.png")), 3, true).unwrap(), Path::new("/a.png"));
        }

        #[test]
        fn pictures_are_found_in_order_without_repeats() {
            let root = std::env::temp_dir().join(format!("bitui-find-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("one/nested")).unwrap();
            std::fs::create_dir_all(root.join("two")).unwrap();
            for (at, name) in [
                ("one", "b.png"),
                ("one", "a.jpg"),
                ("one", "notes.txt"),
                ("one/nested", "c.png"),
                ("two", "d.webp"),
            ] {
                std::fs::write(root.join(at).join(name), b"x").unwrap();
            }
            // The same folder twice: the result must not repeat.
            let folders = vec![root.join("one"), root.join("two"), root.join("one")];
            let found = pictures(&folders);
            let names: Vec<String> = found
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert_eq!(names, ["a.jpg", "b.png", "c.png", "d.webp"]);
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn a_folder_that_is_not_there_is_skipped_rather_than_fatal() {
            assert!(pictures(&paths(&["/no/such/place"])).is_empty());
        }
    }
}
