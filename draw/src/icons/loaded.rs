//! Turning an icon file into pixels, and remembering the result.
//!
//! SVG through `resvg` and everything else through the same decoder
//! the compositor uses for wallpapers. Both end up as premultiplied
//! BGRA at exactly the size asked for, which is what the canvas
//! wants, so drawing one is a copy and nothing more.
//!
//! The cache is the point. A folder of six hundred files is six
//! hundred icons, almost all of them the same half-dozen pictures;
//! rendering an SVG per row per frame would be hopeless, and
//! rendering each distinct one once is nothing at all.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::canvas::{Canvas, Rgba};
use smithay::utils::{Logical, Point};

/// One icon, rendered at one size.
#[derive(Clone)]
pub struct Icon {
    pub side: i32,
    /// Straight (not premultiplied) RGBA, row major.
    pixels: Vec<u8>,
}

impl Icon {
    /// Draw it with its top-left corner at `at`.
    pub fn draw(&self, canvas: &mut Canvas<'_>, at: Point<i32, Logical>) {
        for y in 0..self.side {
            for x in 0..self.side {
                let index = ((y * self.side + x) * 4) as usize;
                let alpha = self.pixels[index + 3];
                if alpha == 0 {
                    continue;
                }
                let colour = Rgba {
                    r: self.pixels[index] as f32 / 255.0,
                    g: self.pixels[index + 1] as f32 / 255.0,
                    b: self.pixels[index + 2] as f32 / 255.0,
                    a: alpha as f32 / 255.0,
                };
                canvas.blend(at.x + x, at.y + y, colour);
            }
        }
    }

    /// Build one from straight RGBA, for tests.
    pub fn from_rgba(side: i32, pixels: Vec<u8>) -> Option<Icon> {
        if side <= 0 || pixels.len() != (side * side * 4) as usize {
            return None;
        }
        Some(Icon { side, pixels })
    }

    /// Whether anything at all was drawn.
    ///
    /// A theme with a broken or empty file would otherwise leave a
    /// blank square where an icon should be, which looks like a bug
    /// in BitUI rather than in the theme. An icon that renders to
    /// nothing is treated as not found, so the drawn one is used.
    pub fn is_blank(&self) -> bool {
        self.pixels.chunks_exact(4).all(|pixel| pixel[3] == 0)
    }
}

/// Render the file at `path` into a square of `side` pixels.
pub fn render(path: &Path, side: i32) -> Option<Icon> {
    if side <= 0 || side > 1024 {
        return None;
    }
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"))
        .unwrap_or(false);
    let icon = if is_svg {
        render_svg(path, side)
    } else {
        render_raster(path, side)
    }?;
    if icon.is_blank() {
        return None;
    }
    Some(icon)
}

fn render_svg(path: &Path, side: i32) -> Option<Icon> {
    use resvg::tiny_skia;
    use resvg::usvg;

    let data = std::fs::read(path).ok()?;
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).ok()?;

    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return None;
    }
    // Fitted inside the square and centred, so a drawing that is
    // not square keeps its proportions instead of being stretched.
    let scale = (side as f32 / size.width()).min(side as f32 / size.height());
    let dx = (side as f32 - size.width() * scale) / 2.0;
    let dy = (side as f32 - size.height() * scale) / 2.0;

    let mut pixmap = tiny_skia::Pixmap::new(side as u32, side as u32)?;
    let transform = tiny_skia::Transform::from_translate(dx, dy).pre_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // tiny-skia gives premultiplied RGBA; `Icon` holds straight
    // RGBA, because that is what the canvas blends.
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for pixel in pixmap.pixels() {
        let alpha = pixel.alpha();
        if alpha == 0 {
            pixels.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let undo = |value: u8| ((value as u32 * 255) / alpha as u32).min(255) as u8;
        pixels.extend_from_slice(&[
            undo(pixel.red()),
            undo(pixel.green()),
            undo(pixel.blue()),
            alpha,
        ]);
    }
    Icon::from_rgba(side, pixels)
}

fn render_raster(path: &Path, side: i32) -> Option<Icon> {
    use smithay::utils::{Rectangle, Size};

    let picture = crate::picture::load(path, Size::from((side, side))).ok()?;
    let size = picture.size();
    if size.w <= 0 || size.h <= 0 {
        return None;
    }

    // Scaled through the canvas's own sampler rather than by hand:
    // it is the one the wallpaper goes through, so an icon and a
    // desktop picture are resized the same way.
    let scale = (side as f32 / size.w as f32).min(side as f32 / size.h as f32);
    let drawn_w = (size.w as f32 * scale).round().max(1.0) as i32;
    let drawn_h = (size.h as f32 * scale).round().max(1.0) as i32;
    let dest = Rectangle::new(
        Point::from(((side - drawn_w) / 2, (side - drawn_h) / 2)),
        Size::from((drawn_w, drawn_h)),
    );
    let source = Rectangle::new(Point::from((0, 0)), size);

    let mut data = vec![0u8; (side * side * 4) as usize];
    {
        let mut canvas = Canvas::new(&mut data, side, side)?;
        crate::picture::draw(&mut canvas, &picture, source, dest);
    }

    // The canvas holds premultiplied BGRA; `Icon` holds straight
    // RGBA, which is what its own `draw` blends.
    let mut pixels = Vec::with_capacity(data.len());
    for pixel in data.chunks_exact(4) {
        let alpha = pixel[3];
        if alpha == 0 {
            pixels.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let undo = |value: u8| ((value as u32 * 255) / alpha as u32).min(255) as u8;
        pixels.extend_from_slice(&[undo(pixel[2]), undo(pixel[1]), undo(pixel[0]), alpha]);
    }
    Icon::from_rgba(side, pixels)
}

/// Icons already rendered, by name and size.
pub struct Cache {
    themes: crate::icons::theme::Themes,
    /// `None` records that nothing was found, so a name that is not
    /// in the theme is looked for once and not once a frame.
    done: HashMap<(String, i32), Option<Icon>>,
    /// Off when no theme could be loaded, so nothing even tries.
    enabled: bool,
}

impl Cache {
    pub fn new(wanted: Option<&str>) -> Self {
        let themes = crate::icons::theme::Themes::new(wanted, crate::icons::theme::search_paths());
        Cache {
            themes,
            done: HashMap::new(),
            enabled: true,
        }
    }

    /// For tests: a cache over a theme in a given place.
    pub fn with_search(wanted: Option<&str>, search: Vec<PathBuf>) -> Self {
        Cache {
            themes: crate::icons::theme::Themes::new(wanted, search),
            done: HashMap::new(),
            enabled: true,
        }
    }

    pub fn theme_name(&self) -> &str {
        self.themes.name()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The first of `names` the theme has, rendered at `side`.
    ///
    /// `None` means the caller should draw its own, which is always
    /// possible, so this never has to succeed.
    pub fn get(&mut self, names: &[&str], side: i32) -> Option<&Icon> {
        if !self.enabled || side <= 0 {
            return None;
        }
        // Keyed on the whole list, because two kinds of file can
        // share a fallback and still want different pictures.
        let key = (names.join("\u{1}"), side);
        if !self.done.contains_key(&key) {
            let found = self
                .themes
                .find(names, side)
                .and_then(|path| render(&path, side));
            self.done.insert(key.clone(), found);
        }
        self.done.get(&key).and_then(|icon| icon.as_ref())
    }

    /// How many icons have been rendered, for the memory budget.
    pub fn held(&self) -> usize {
        self.done.values().filter(|icon| icon.is_some()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "bitui-loaded-{}-{label}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("a directory");
            Sandbox(path)
        }
        fn at(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            path
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A red circle on a transparent ground.
    const CIRCLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
        <circle cx="32" cy="32" r="30" fill="#d04040"/></svg>"##;

    #[test]
    fn an_svg_renders_at_the_size_asked_for() {
        let box_ = Sandbox::new("svg");
        let path = box_.at("thing.svg");
        fs::write(&path, CIRCLE).unwrap();

        for side in [16, 24, 48, 128] {
            let icon = render(&path, side).unwrap_or_else(|| panic!("nothing at {side}"));
            assert_eq!(icon.side, side);
            assert!(!icon.is_blank(), "{side} came out empty");
        }
    }

    #[test]
    fn a_rendered_icon_has_the_colour_it_was_drawn_in() {
        let box_ = Sandbox::new("colour");
        let path = box_.at("thing.svg");
        fs::write(&path, CIRCLE).unwrap();
        let icon = render(&path, 32).expect("an icon");

        // The middle of the circle.
        let middle = ((16 * 32 + 16) * 4) as usize;
        let (r, g, b, a) = (
            icon.pixels[middle],
            icon.pixels[middle + 1],
            icon.pixels[middle + 2],
            icon.pixels[middle + 3],
        );
        assert_eq!(a, 255, "the middle should be opaque");
        assert!(r > 180 && g < 100 && b < 100, "expected red, got {r},{g},{b}");
        // And the corner, which the circle does not reach.
        assert_eq!(icon.pixels[3], 0, "the corner should be clear");
    }

    #[test]
    fn a_drawing_that_is_not_square_keeps_its_proportions() {
        let box_ = Sandbox::new("wide");
        let path = box_.at("wide.svg");
        fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 16">
               <rect width="64" height="16" fill="#40a040"/></svg>"##,
        )
        .unwrap();
        let icon = render(&path, 32).expect("an icon");

        // A 4:1 drawing in a 32px square fills the middle 8 rows
        // and leaves the top and bottom clear. Stretching it would
        // fill the lot.
        let row_filled = |y: i32| {
            (0..32).any(|x| icon.pixels[(((y * 32 + x) * 4) + 3) as usize] > 0)
        };
        assert!(!row_filled(1), "the top should be clear");
        assert!(row_filled(16), "the middle should be drawn");
        assert!(!row_filled(30), "the bottom should be clear");
    }

    #[test]
    fn an_empty_or_broken_file_is_treated_as_not_found() {
        let box_ = Sandbox::new("broken");
        // Not SVG at all.
        let bad = box_.at("bad.svg");
        fs::write(&bad, b"this is not an svg").unwrap();
        assert!(render(&bad, 32).is_none());

        // Valid SVG that draws nothing: a blank square is worse
        // than falling back to a drawn icon, so it counts as a
        // miss.
        let empty = box_.at("empty.svg");
        fs::write(
            &empty,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"></svg>"#,
        )
        .unwrap();
        assert!(render(&empty, 32).is_none());

        // And a file that is not there.
        assert!(render(&box_.at("missing.svg"), 32).is_none());
    }

    #[test]
    fn an_absurd_size_is_refused_rather_than_allocated() {
        let box_ = Sandbox::new("huge");
        let path = box_.at("thing.svg");
        fs::write(&path, CIRCLE).unwrap();
        assert!(render(&path, 0).is_none());
        assert!(render(&path, -5).is_none());
        assert!(
            render(&path, 100_000).is_none(),
            "forty gigabytes is not an icon"
        );
    }

    #[test]
    fn a_png_renders_too() {
        let box_ = Sandbox::new("png");
        let path = box_.at("thing.png");
        // A 2x2 PNG, written by hand so the test needs no encoder.
        let pixels: Vec<u8> = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        write_png(&path, 2, 2, &pixels);
        let icon = render(&path, 16).expect("an icon");
        assert_eq!(icon.side, 16);
        assert!(!icon.is_blank());
    }

    /// The smallest valid PNG writer: one uncompressed deflate
    /// block, so the test needs no encoder of its own.
    fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
        fn crc(bytes: &[u8]) -> u32 {
            let mut table = [0u32; 256];
            for (index, slot) in table.iter_mut().enumerate() {
                let mut c = index as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
                *slot = c;
            }
            let mut c = 0xFFFF_FFFFu32;
            for byte in bytes {
                c = table[((c ^ *byte as u32) & 0xFF) as usize] ^ (c >> 8);
            }
            c ^ 0xFFFF_FFFF
        }
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            let mut whole = kind.to_vec();
            whole.extend_from_slice(body);
            out.extend_from_slice(&whole);
            out.extend_from_slice(&crc(&whole).to_be_bytes());
        }

        let mut raw = Vec::new();
        for y in 0..height {
            raw.push(0u8); // no per-row filter
            let start = (y * width * 4) as usize;
            raw.extend_from_slice(&rgba[start..start + (width * 4) as usize]);
        }
        // zlib with a single stored block.
        let mut z = vec![0x78, 0x01];
        z.push(0x01);
        z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
        z.extend_from_slice(&raw);
        let mut a = 1u32;
        let mut b = 0u32;
        for byte in &raw {
            a = (a + *byte as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend_from_slice(&((b << 16) | a).to_be_bytes());

        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut header = Vec::new();
        header.extend_from_slice(&width.to_be_bytes());
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &header);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        fs::write(path, out).expect("a png");
    }

    #[test]
    fn the_cache_renders_a_picture_once() {
        let box_ = Sandbox::new("cache");
        let theme = box_.0.join("Test");
        fs::create_dir_all(theme.join("48x48/m")).unwrap();
        fs::write(
            theme.join("index.theme"),
            "[Icon Theme]\nName=T\nDirectories=48x48/m\n\n[48x48/m]\nSize=48\nType=Fixed\n",
        )
        .unwrap();
        fs::write(theme.join("48x48/m/thing.svg"), CIRCLE).unwrap();

        let mut cache = Cache::with_search(Some("Test"), vec![box_.0.clone()]);
        assert!(cache.get(&["thing"], 48).is_some());
        assert_eq!(cache.held(), 1);
        for _ in 0..50 {
            assert!(cache.get(&["thing"], 48).is_some());
        }
        assert_eq!(cache.held(), 1, "it rendered more than once");

        // A different size is a different picture.
        assert!(cache.get(&["thing"], 16).is_some());
        assert_eq!(cache.held(), 2);
    }

    #[test]
    fn a_name_the_theme_does_not_have_is_looked_for_once() {
        let box_ = Sandbox::new("miss");
        fs::create_dir_all(box_.0.join("Test/48x48/m")).unwrap();
        fs::write(
            box_.0.join("Test/index.theme"),
            "[Icon Theme]\nName=T\nDirectories=48x48/m\n\n[48x48/m]\nSize=48\nType=Fixed\n",
        )
        .unwrap();
        let mut cache = Cache::with_search(Some("Test"), vec![box_.0.clone()]);
        assert!(cache.get(&["nothing-like-this"], 48).is_none());
        // Recorded as a miss, so the lookup is not repeated.
        assert_eq!(cache.done.len(), 1);
        assert_eq!(cache.held(), 0);
        assert!(cache.get(&["nothing-like-this"], 48).is_none());
        assert_eq!(cache.done.len(), 1);
    }

    #[test]
    fn a_cache_that_is_switched_off_answers_nothing() {
        let box_ = Sandbox::new("off");
        let mut cache = Cache::with_search(None, vec![box_.0.clone()]);
        cache.set_enabled(false);
        assert!(cache.get(&["folder"], 24).is_none());
        assert_eq!(cache.held(), 0);
    }

    #[test]
    fn drawing_an_icon_puts_it_where_it_was_asked_for() {
        let icon = Icon::from_rgba(2, vec![255; 16]).expect("an icon");
        let mut data = vec![0u8; 8 * 8 * 4];
        {
            let mut canvas = Canvas::new(&mut data, 8, 8).expect("a canvas");
            icon.draw(&mut canvas, Point::from((3, 4)));
        }
        let lit: Vec<(i32, i32)> = (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .filter(|(x, y)| data[(((y * 8 + x) * 4) + 3) as usize] > 0)
            .collect();
        assert_eq!(lit, vec![(3, 4), (4, 4), (3, 5), (4, 5)]);
    }

    #[test]
    fn an_icon_drawn_off_the_edge_does_not_write_out_of_bounds() {
        let icon = Icon::from_rgba(8, vec![255; 8 * 8 * 4]).expect("an icon");
        let mut data = vec![0u8; 8 * 8 * 4];
        let mut canvas = Canvas::new(&mut data, 8, 8).expect("a canvas");
        // Every corner, well past the edge each way.
        for at in [(-6, -6), (6, 6), (-20, 3), (3, -20), (100, 100)] {
            icon.draw(&mut canvas, Point::from(at));
        }
    }
}
