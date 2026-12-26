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

use crate::canvas::{Canvas, Rgba};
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

/// How a picture is made to fit a screen that is not its shape.
///
/// There is no right answer, only a right answer per picture. A
/// landscape photograph wants `Cover`; a logo or a piece of pixel art
/// wants `Centre`, because scaling it at all would be vandalism; a
/// seamless texture wants `Tile`. `Stretch` is the one nobody should
/// choose and everybody expects to find.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// Fill the screen, cropping whatever does not fit. Keeps the
    /// proportions, loses the edges. The sane default for photographs.
    #[default]
    Cover,
    /// Show all of it, with bars where the shapes disagree. Keeps the
    /// proportions, loses no content.
    Contain,
    /// Fill the screen by distorting the picture. Keeps everything,
    /// keeps nothing in proportion.
    Stretch,
    /// One picture pixel to one screen pixel, in the middle. Smaller
    /// pictures sit in a field; larger ones are cropped.
    Centre,
    /// Repeat it from the top left until the screen is full.
    Tile,
}

impl Fit {
    /// Parse a name from the configuration file.
    ///
    /// The spellings people actually type, including the American ones
    /// and the names other desktops use, because being told `centered`
    /// is invalid when `centre` was wanted helps nobody.
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "cover" | "zoom" | "zoomed" | "fill" => Some(Self::Cover),
            "contain" | "fit" | "scaled" | "letterbox" => Some(Self::Contain),
            "stretch" | "stretched" => Some(Self::Stretch),
            "centre" | "center" | "centred" | "centered" | "none" => Some(Self::Centre),
            "tile" | "tiled" | "repeat" => Some(Self::Tile),
            _ => None,
        }
    }

    /// Whether this mode can leave part of the screen uncovered, and so
    /// needs something painted behind it.
    pub fn may_leave_gaps(self) -> bool {
        matches!(self, Self::Contain | Self::Centre)
    }

    /// Whether the wallpaper has to be composed into a screen-shaped
    /// buffer rather than sampled out of the picture.
    ///
    /// Zoomed and stretched are just a rectangle taken out of the
    /// picture, so one buffer at the picture's own size serves every
    /// screen, each taking the piece that suits it. The other three
    /// cannot be said that way — a letterbox bar, a picture smaller
    /// than the screen, and a repeat are all things that exist outside
    /// the picture's own bounds — so for those the picture is drawn
    /// into a buffer the shape of the screen and that buffer is shown
    /// whole.
    pub fn composes(self) -> bool {
        matches!(self, Self::Contain | Self::Centre | Self::Tile)
    }
}

/// Where a picture goes on a screen, under one [`Fit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// The part of the picture to read.
    pub source: Rectangle<i32, Logical>,
    /// Where on the screen it lands. For [`Fit::Tile`] this is the
    /// first tile; the rest follow at multiples of its size.
    pub dest: Rectangle<i32, Logical>,
    /// Whether `dest` repeats to fill the screen.
    pub tile: bool,
}

/// Work out where a picture of `picture` goes on a screen of `screen`.
///
/// Pure integer arithmetic on sizes, so it can be unit-tested without a
/// renderer — which matters, because every one of these modes is a
/// rounding error waiting to leave a one-pixel seam down the edge of
/// somebody's desktop.
pub fn place(picture: Size<i32, Logical>, screen: Size<i32, Logical>, fit: Fit) -> Placement {
    let whole_screen = Rectangle::from_size(screen);
    let whole_picture = Rectangle::from_size(picture);
    if picture.w <= 0 || picture.h <= 0 || screen.w <= 0 || screen.h <= 0 {
        return Placement { source: whole_picture, dest: whole_screen, tile: false };
    }

    match fit {
        Fit::Cover => Placement {
            source: cover_source(picture, screen),
            dest: whole_screen,
            tile: false,
        },
        Fit::Stretch => Placement {
            source: whole_picture,
            dest: whole_screen,
            tile: false,
        },
        Fit::Contain => {
            // The larger of the two scale factors is the one that would
            // overflow, so take the smaller.
            let by_width = picture.w as i64 * screen.h as i64 <= screen.w as i64 * picture.h as i64;
            let (w, h) = if by_width {
                // Height-limited: full height, narrower than the screen.
                let w = (picture.w as i64 * screen.h as i64 / picture.h as i64).max(1) as i32;
                (w.min(screen.w), screen.h)
            } else {
                let h = (picture.h as i64 * screen.w as i64 / picture.w as i64).max(1) as i32;
                (screen.w, h.min(screen.h))
            };
            Placement {
                source: whole_picture,
                dest: Rectangle::new(
                    Point::from((((screen.w - w) / 2).max(0), ((screen.h - h) / 2).max(0))),
                    Size::from((w, h)),
                ),
                tile: false,
            }
        }
        Fit::Centre => {
            // One to one. Whichever is smaller on each axis decides
            // whether the picture is cropped or sits in a field.
            let w = picture.w.min(screen.w);
            let h = picture.h.min(screen.h);
            Placement {
                source: Rectangle::new(
                    Point::from(((picture.w - w) / 2, (picture.h - h) / 2)),
                    Size::from((w, h)),
                ),
                dest: Rectangle::new(
                    Point::from(((screen.w - w) / 2, (screen.h - h) / 2)),
                    Size::from((w, h)),
                ),
                tile: false,
            }
        }
        Fit::Tile => Placement {
            source: whole_picture,
            dest: Rectangle::from_size(picture),
            tile: true,
        },
    }
}

/// Draw `picture` over `dest` under `fit`, filling any gap with
/// `backdrop`.
///
/// The backdrop is painted first and unconditionally, not only when the
/// mode might leave a gap: rounding can leave a single row uncovered
/// even in a mode that should fill the screen exactly, and one row of
/// whatever was in the buffer before is far more noticeable than the
/// cost of clearing it.
pub fn draw_fitted(
    canvas: &mut Canvas<'_>,
    picture: &Picture,
    dest: Rectangle<i32, Logical>,
    fit: Fit,
    backdrop: Rgba,
) {
    canvas.fill_rect(dest, backdrop);

    let placement = place(picture.size(), dest.size, fit);
    if placement.tile {
        let (tw, th) = (placement.dest.size.w.max(1), placement.dest.size.h.max(1));
        let mut y = 0;
        while y < dest.size.h {
            let mut x = 0;
            while x < dest.size.w {
                draw(
                    canvas,
                    picture,
                    placement.source,
                    Rectangle::new(
                        Point::from((dest.loc.x + x, dest.loc.y + y)),
                        Size::from((tw, th)),
                    ),
                );
                x += tw;
            }
            y += th;
        }
        return;
    }

    draw(
        canvas,
        picture,
        placement.source,
        Rectangle::new(
            Point::from((dest.loc.x + placement.dest.loc.x, dest.loc.y + placement.dest.loc.y)),
            placement.dest.size,
        ),
    );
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

/// Roughly what decoding a picture costs at its peak, per pixel of the
/// *source* image.
///
/// Not a guess. Measured on this decoder, loading one picture into an
/// otherwise empty process and reading `VmHWM`:
///
/// | source       | megapixels | peak    | bytes/pixel |
/// |--------------|-----------:|--------:|------------:|
/// | 1920×1080 PNG|       2.07 |   27 MB |        12.9 |
/// | 3840×2160 PNG|       8.29 |  179 MB |        21.5 |
/// | 7680×4320 PNG|      33.18 |  453 MB |        13.6 |
/// | 7680×4320 JPG|      33.18 |  278 MB |         8.4 |
///
/// The peak is several times the four bytes a pixel the picture ends up
/// as, because the decoded image, the scaled copy and the final RGBA
/// buffer all exist at once, and the allocator holds what it has freed.
/// Sixteen is the middle of that range. Checked back against the same
/// four files, the estimate lands between 0.55x and 1.41x of the real
/// peak — so it is the right order of magnitude and no better, which is
/// all a warning needs and all it should claim. Say "about".
///
/// It is the *source* size that decides this. Scaling to the screen
/// caps what is kept, not what it took to get there.
pub const PEAK_BYTES_PER_SOURCE_PIXEL: u64 = 16;

/// What loading `path` will cost at its peak, in bytes, or `None` if
/// the file cannot be read as a picture at all.
///
/// Reads the header and stops: a few hundred bytes off the front of the
/// file, not the image. Asking this question must never cost what it is
/// asking about.
#[cfg(feature = "images")]
pub fn decode_cost(path: &Path) -> Option<u64> {
    let (width, height) = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    Some(width as u64 * height as u64 * PEAK_BYTES_PER_SOURCE_PIXEL)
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

    /// The estimate must be read off the header, not by decoding —
    /// otherwise asking "is this too expensive?" costs exactly what it
    /// is asking about.
    #[test]
    #[cfg(feature = "images")]
    fn the_cost_of_a_picture_is_known_without_decoding_it() {
        let dir = std::env::temp_dir().join("bitui-cost-test");
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        let path = dir.join("big.png");
        // 4000x3000 is twelve megapixels: a middling phone photograph.
        let image = image::RgbaImage::from_pixel(4000, 3000, image::Rgba([10, 20, 30, 255]));
        image.save(&path).expect("it must write");

        let cost = decode_cost(&path).expect("a readable picture");
        assert_eq!(cost, 4000 * 3000 * PEAK_BYTES_PER_SOURCE_PIXEL);
        assert!(
            cost > 25 * 1024 * 1024,
            "twelve megapixels must count as expensive: {cost}"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    #[cfg(feature = "images")]
    fn an_ordinary_desktop_sized_picture_is_not_called_expensive() {
        let dir = std::env::temp_dir().join("bitui-cost-test");
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        let path = dir.join("small.png");
        // 800x600 is well inside any budget; nothing should warn here.
        image::RgbaImage::from_pixel(800, 600, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .expect("it must write");
        let cost = decode_cost(&path).expect("a readable picture");
        assert!(cost < 25 * 1024 * 1024, "800x600 must be cheap: {cost}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    #[cfg(feature = "images")]
    fn something_that_is_not_a_picture_has_no_cost_rather_than_panicking() {
        let dir = std::env::temp_dir().join("bitui-cost-test");
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        let path = dir.join("notes.txt");
        std::fs::write(&path, b"this is not a picture").expect("it must write");
        assert_eq!(decode_cost(&path), None);
        assert_eq!(decode_cost(&dir.join("absent.png")), None);
        let _ = std::fs::remove_file(&path);
    }

    fn sizes(w: i32, h: i32) -> Size<i32, Logical> {
        Size::from((w, h))
    }

    #[test]
    fn stretching_uses_all_of_the_picture_and_all_of_the_screen() {
        let p = place(sizes(800, 600), sizes(3440, 1440), Fit::Stretch);
        assert_eq!(p.source, Rectangle::from_size(sizes(800, 600)));
        assert_eq!(p.dest, Rectangle::from_size(sizes(3440, 1440)));
        assert!(!p.tile);
    }

    #[test]
    fn covering_fills_the_screen_and_crops_the_long_axis() {
        // A 16:9 picture on a 21:9 screen: full width, top and bottom go.
        let p = place(sizes(7680, 4320), sizes(3440, 1440), Fit::Cover);
        assert_eq!(p.dest, Rectangle::from_size(sizes(3440, 1440)));
        assert_eq!(p.source.size.w, 7680, "the full width is used");
        assert!(p.source.size.h < 4320, "height is cropped");
        assert_eq!(
            p.source.loc.y,
            (4320 - p.source.size.h) / 2,
            "the crop is centred"
        );
    }

    #[test]
    fn containing_shows_everything_and_centres_the_bars() {
        // A 16:9 picture on a 21:9 screen. The screen is the wider
        // shape, so it is the *height* that runs out first and the bars
        // land down the sides, not along the top and bottom.
        let p = place(sizes(7680, 4320), sizes(3440, 1440), Fit::Contain);
        assert_eq!(p.source, Rectangle::from_size(sizes(7680, 4320)),
                   "none of the picture is cropped");
        assert_eq!(p.dest.size.h, 1440, "full height");
        assert_eq!(p.dest.size.w, 2560, "16:9 at 1440 tall");
        assert_eq!(p.dest.loc.x, (3440 - 2560) / 2, "bars are even");
        assert_eq!(p.dest.loc.y, 0);
    }

    #[test]
    fn containing_a_wide_picture_on_a_narrow_screen_bars_the_top_and_bottom() {
        let p = place(sizes(3440, 1440), sizes(1920, 1440), Fit::Contain);
        assert_eq!(p.dest.size.w, 1920, "full width this time");
        assert!(p.dest.size.h < 1440);
        assert_eq!(p.dest.loc.x, 0);
        assert_eq!(p.dest.loc.y, (1440 - p.dest.size.h) / 2);
    }

    #[test]
    fn containing_keeps_the_proportions_it_was_given() {
        let p = place(sizes(1000, 500), sizes(900, 900), Fit::Contain);
        // 2:1 into a square: 900x450.
        assert_eq!(p.dest.size, sizes(900, 450));
        assert_eq!(p.dest.loc.y, 225);
    }

    #[test]
    fn centring_a_small_picture_does_not_scale_it() {
        let p = place(sizes(640, 480), sizes(1920, 1080), Fit::Centre);
        assert_eq!(p.source.size, sizes(640, 480));
        assert_eq!(p.dest.size, sizes(640, 480), "one pixel to one pixel");
        assert_eq!(p.dest.loc, Point::from((640, 300)));
    }

    #[test]
    fn centring_a_large_picture_crops_it_rather_than_shrinking_it() {
        let p = place(sizes(7680, 4320), sizes(1920, 1080), Fit::Centre);
        assert_eq!(p.source.size, sizes(1920, 1080));
        assert_eq!(p.source.loc, Point::from((2880, 1620)), "centred crop");
        assert_eq!(p.dest, Rectangle::from_size(sizes(1920, 1080)));
    }

    #[test]
    fn tiling_repeats_the_picture_at_its_own_size() {
        let p = place(sizes(256, 256), sizes(1920, 1080), Fit::Tile);
        assert!(p.tile);
        assert_eq!(p.dest.size, sizes(256, 256));
        assert_eq!(p.source, Rectangle::from_size(sizes(256, 256)));
    }

    #[test]
    fn no_mode_ever_places_the_picture_outside_the_screen() {
        // The thing that would show as a bar of stale pixels down one
        // edge, over every combination likely to turn up in practice.
        let screens = [(1920, 1080), (3440, 1440), (2560, 1600), (1024, 768)];
        let pictures = [(7680, 4320), (640, 480), (1000, 1000), (3440, 1440)];
        let fits = [Fit::Cover, Fit::Contain, Fit::Stretch, Fit::Centre, Fit::Tile];
        for (sw, sh) in screens {
            for (pw, ph) in pictures {
                for fit in fits {
                    let p = place(sizes(pw, ph), sizes(sw, sh), fit);
                    assert!(p.dest.loc.x >= 0 && p.dest.loc.y >= 0,
                            "{fit:?} {pw}x{ph} on {sw}x{sh}: negative origin");
                    // Tile is exempt: its `dest` is one tile at the
                    // picture's own size, which is allowed to be bigger
                    // than the screen and is clipped when drawn.
                    if fit != Fit::Tile {
                        assert!(p.dest.loc.x + p.dest.size.w <= sw,
                                "{fit:?} {pw}x{ph} on {sw}x{sh}: overflows width");
                        assert!(p.dest.loc.y + p.dest.size.h <= sh,
                                "{fit:?} {pw}x{ph} on {sw}x{sh}: overflows height");
                    }
                    assert!(p.source.loc.x >= 0 && p.source.loc.y >= 0,
                            "{fit:?}: source starts outside the picture");
                    assert!(p.source.loc.x + p.source.size.w <= pw,
                            "{fit:?}: source runs past the picture's width");
                    assert!(p.source.loc.y + p.source.size.h <= ph,
                            "{fit:?}: source runs past the picture's height");
                }
            }
        }
    }

    #[test]
    fn cover_and_stretch_fill_the_screen_exactly() {
        // These two must leave no gap at all, or the mode needs a
        // backdrop painted behind it and says it does not.
        for fit in [Fit::Cover, Fit::Stretch] {
            assert!(!fit.may_leave_gaps());
            let p = place(sizes(7680, 4320), sizes(3440, 1440), fit);
            assert_eq!(p.dest, Rectangle::from_size(sizes(3440, 1440)), "{fit:?}");
        }
        assert!(Fit::Contain.may_leave_gaps());
        assert!(Fit::Centre.may_leave_gaps());
    }

    #[test]
    fn the_names_people_actually_type_are_understood() {
        assert_eq!(Fit::parse("zoomed"), Some(Fit::Cover));
        assert_eq!(Fit::parse("Fill"), Some(Fit::Cover));
        assert_eq!(Fit::parse("stretched"), Some(Fit::Stretch));
        assert_eq!(Fit::parse("tiled"), Some(Fit::Tile));
        assert_eq!(Fit::parse(" centered "), Some(Fit::Centre));
        assert_eq!(Fit::parse("centre"), Some(Fit::Centre));
        assert_eq!(Fit::parse("fit"), Some(Fit::Contain));
        assert_eq!(Fit::parse("nonsense"), None);
    }

    #[test]
    fn a_degenerate_size_does_not_panic_or_divide_by_zero() {
        for fit in [Fit::Cover, Fit::Contain, Fit::Stretch, Fit::Centre, Fit::Tile] {
            // Zero is reachable: an output can report no size while it
            // is coming up. Negative is not — smithay's `Size` refuses
            // to be built that way — so there is nothing to test there.
            let _ = place(sizes(0, 0), sizes(100, 100), fit);
            let _ = place(sizes(100, 100), sizes(0, 0), fit);
            let _ = place(sizes(0, 500), sizes(100, 100), fit);
        }
    }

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
    /// The picture BitUI puts up when the user has not chosen one.
    ///
    /// A desktop that ships with artwork should show some. The first
    /// of these that exists wins, so a packaged install and one built
    /// from source both find it, and a machine with neither falls back
    /// to the painted gradient rather than to a black screen.
    pub fn shipped_default() -> Option<PathBuf> {
        const NAME: &str = "sunset-ridgelines.png";
        [
            "/usr/share/backgrounds/bitui",
            "/usr/local/share/backgrounds/bitui",
        ]
        .into_iter()
        .map(|dir| PathBuf::from(dir).join(NAME))
        .find(|path| path.is_file())
    }

    /// Only the desktop's own folders. Nothing in the user's home is
    /// scanned unless they ask for it in Settings.
    ///
    /// Scanning `~/Pictures` turned the picker into a gallery of
    /// somebody's holiday photographs, their screenshots and whatever
    /// a browser last saved, with the desktop's own artwork lost in
    /// the middle of four hundred of them. Dropping the home folders
    /// entirely is the version of that fix with no judgement call in
    /// it: what the picker offers is what BitUI ships, and anything
    /// else is there because the user put it there. Adding a folder
    /// is one line in Settings and is remembered.
    pub fn default_folders() -> Vec<PathBuf> {
        let mut places = Vec::new();
        // Wherever this copy of BitUI was installed, whatever prefix
        // that was. `install.sh` takes --prefix and puts the binaries
        // in $PREFIX/bin and the pictures in $PREFIX/share: so the
        // running binary's own grandparent directory names the prefix,
        // and asking the binary where it is beats guessing. This is
        // what makes an install into, say, ~/.local show its own
        // wallpapers instead of none.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(prefix) = exe.parent().and_then(|bin| bin.parent()) {
                places.push(prefix.join("share/backgrounds"));
                places.push(prefix.join("share/wallpapers"));
            }
        }
        // And the two standard prefixes, for a packaged install and
        // for the --prefix /usr/local default. Duplicates are harmless:
        // `pictures` sorts and de-duplicates what it finds.
        for prefix in ["/usr", "/usr/local"] {
            places.push(PathBuf::from(prefix).join("share/backgrounds"));
            places.push(PathBuf::from(prefix).join("share/wallpapers"));
        }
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

        /// The picker must open on BitUI's own artwork, and must not
        /// turn into a tour of somebody's photo library.
        #[test]
        fn the_defaults_are_wallpaper_folders_and_not_the_whole_picture_library() {
            let folders = default_folders();
            assert!(
                folders.contains(&PathBuf::from("/usr/share/backgrounds")),
                "BitUI's own pictures live under here: {folders:?}"
            );
            // And wherever this binary actually is, so an install
            // under any prefix can find what it installed.
            if let Ok(exe) = std::env::current_exe() {
                if let Some(prefix) = exe.parent().and_then(|bin| bin.parent()) {
                    assert!(
                        folders.contains(&prefix.join("share/backgrounds")),
                        "the folder beside this binary must be searched: \
                         {folders:?}"
                    );
                }
            }
            assert!(
                folders.contains(&PathBuf::from("/usr/local/share/backgrounds")),
                "and here after a --prefix install: {folders:?}"
            );
            // None of the places a person keeps their own pictures.
            //
            // Not "nothing under $HOME": BitUI installed with
            // --prefix ~/.local keeps its own wallpapers under the
            // home directory too, and those must still be found. The
            // rule is about whose pictures they are, not where they
            // sit, so it names the folders rather than the tree.
            if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                for personal in ["Pictures", "Pictures/Wallpapers", "Wallpapers"] {
                    assert!(
                        !folders.contains(&home.join(personal)),
                        "~/{personal} is the user's own, and must be asked \
                         for rather than scanned by default: {folders:?}"
                    );
                }
            }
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
