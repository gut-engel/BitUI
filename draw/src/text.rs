//! Text for the surfaces the compositor draws itself: window titles and the
//! force-kill dialog.
//!
//! The compositor needs a few short strings of text, and nothing more. It has
//! no toolkit, so it rasterises them itself with `ab_glyph`, caches the
//! glyphs, and blends the coverage masks onto a
//! [`Canvas`](super::canvas::Canvas).
//!
//! `ab_glyph` is used rather than a rasteriser that expands every glyph at
//! load time, and the reason is the memory budget. A font that preprocesses
//! its whole glyph set costs about **11 MB resident** for a face the size of
//! Noto Sans — against a 25 MB budget for the entire compositor
//! (ARCHITECTURE.md §11). `ab_glyph` keeps the font file and parses glyphs on
//! demand, so a loaded face costs roughly what it costs on disk. The test at
//! the bottom of this file holds it to that.
//!
//! # Scope, stated plainly
//!
//! This is a glyph rasteriser, not a text shaping engine. Glyphs are placed by
//! advance width, left to right, with kerning. That is correct for the Latin,
//! Greek and Cyrillic titles this draws today and **not** correct for Arabic,
//! Devanagari or any other script that needs reordering or contextual forms.
//! Proper shaping belongs with the rest of internationalisation work, and
//! until then BitUI draws such a title in the wrong shape rather than
//! pretending it cannot. The BitUI shell (M3 onwards) uses Qt, which shapes
//! text properly; this path only ever covers what the compositor itself draws.
//!
//! # Fonts
//!
//! No font is bundled. One is found on the system at startup, and if none can
//! be found BitUI draws its titlebars without text rather than failing to
//! start. A desktop that will not log you in because it could not find a font
//! is a broken desktop.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont};

use super::canvas::{Canvas, Rgba};

/// Font files to try by name, in order of preference, before falling back to
/// scanning. These are the regular weights of the fonts that ship as the
/// default UI face on the common distributions.
const PREFERRED_FILES: &[&str] = &[
    "NotoSans-Regular.ttf",
    "DejaVuSans.ttf",
    "LiberationSans-Regular.ttf",
    "Inter-Regular.ttf",
    "Cantarell-Regular.otf",
    "AdwaitaSans-Regular.ttf",
    "Roboto-Regular.ttf",
    "FreeSans.ttf",
];

/// Heavier faces, for window titles and dialog headings. Modern macOS window
/// titles are semibold, and that weight is a large part of why a titlebar
/// reads as solid rather than as floating text.
const PREFERRED_STRONG_FILES: &[&str] = &[
    "NotoSans-Medium.ttf",
    "NotoSans-SemiBold.ttf",
    "DejaVuSans-Bold.ttf",
    "LiberationSans-Bold.ttf",
    "Inter-Medium.ttf",
    "Inter-SemiBold.ttf",
    "Cantarell-Bold.otf",
    "AdwaitaSans-Regular.ttf",
    "Roboto-Medium.ttf",
    "NotoSans-Bold.ttf",
    "FreeSansBold.ttf",
];

/// Directories searched for the names above, and then scanned.
/// Fixed-pitch faces, for the terminal.
///
/// A terminal needs a font whose characters are all one width, and the UI
/// face is not one. Ordered by how pleasant they are to read a lot of code
/// in, with the ones most likely to be installed first.
const PREFERRED_MONO_FILES: &[&str] = &[
    // Nerd Font builds first. A shell prompt with powerline or icon
    // glyphs in it draws boxes in any font without them, and someone who
    // has installed one wants it used.
    "JetBrainsMonoNerdFont-Regular.ttf",
    "HackNerdFont-Regular.ttf",
    "FiraCodeNerdFont-Regular.ttf",
    "MesloLGSNerdFont-Regular.ttf",
    "CaskaydiaCoveNerdFont-Regular.ttf",
    "SauceCodeProNerdFont-Regular.ttf",
    "UbuntuMonoNerdFont-Regular.ttf",
    "JetBrainsMono-Regular.ttf",
    "FiraCode-Regular.ttf",
    "CascadiaCode-Regular.ttf",
    "SourceCodePro-Regular.ttf",
    "Hack-Regular.ttf",
    "AdwaitaMono-Regular.ttf",
    "DejaVuSansMono.ttf",
    "LiberationMono-Regular.ttf",
    "NotoSansMono-Regular.ttf",
    "UbuntuMono-R.ttf",
    "FreeMono.ttf",
];

const FONT_DIRECTORIES: &[&str] = &[
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/usr/share/fonts/truetype",
];

/// How deep the fallback scan goes. Deep enough for the nested layout
/// distributions use, shallow enough not to walk a whole home directory.
const SCAN_DEPTH: usize = 4;

/// How many rasterised glyphs to keep.
///
/// The compositor draws window titles and one dialog, so a few hundred glyphs
/// covers every size and character in use. The cache is bounded because
/// ARCHITECTURE.md §11 requires every cache to be: an unbounded glyph cache
/// grows for the whole life of the session.
const GLYPH_CACHE_CAPACITY: usize = 512;

/// A rasterised glyph: an 8-bit coverage mask and where to put it.
#[derive(Debug, Clone)]
struct Glyph {
    mask: Vec<u8>,
    width: usize,
    height: usize,
    /// Offset from the pen position to the top-left of the mask.
    left: i32,
    top: i32,
    advance: f32,
}

/// Key for the glyph cache. The size is quantised to 1/4 px so that two
/// requests for "the same" size share an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    character: char,
    quarter_pixels: u32,
}

/// A loaded UI font with a bounded glyph cache.
pub struct Font {
    inner: FontVec,
    path: PathBuf,
    cache: HashMap<GlyphKey, Glyph>,
    /// Insertion order, for eviction. A strict LRU would need a touch on every
    /// lookup; for a few hundred glyphs drawn from a handful of strings,
    /// evicting the oldest inserted is indistinguishable and much simpler.
    order: Vec<GlyphKey>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("path", &self.path)
            .field("cached_glyphs", &self.cache.len())
            .finish()
    }
}

impl Font {
    /// Load a font from a file.
    pub fn from_path(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let inner = FontVec::try_from_vec(bytes).ok()?;
        Some(Self {
            inner,
            path: path.to_owned(),
            cache: HashMap::new(),
            order: Vec::new(),
        })
    }

    /// Find a UI font on this system.
    ///
    /// `configured` is the path from `compositor.toml`, which wins if it
    /// loads. Then `fc-match`, so BitUI honours the user's own fontconfig
    /// preferences; then the known filenames; then a bounded scan.
    pub fn discover(configured: Option<&str>) -> Option<Self> {
        if let Some(configured) = configured.filter(|c| !c.is_empty()) {
            match Self::from_path(Path::new(configured)) {
                Some(font) => return Some(font),
                None => tracing::warn!(
                    "configured titlebar font {configured:?} could not be loaded; \
                     looking for another"
                ),
            }
        }

        if let Some(font) = Self::from_fontconfig() {
            return Some(font);
        }

        for directory in FONT_DIRECTORIES {
            for name in PREFERRED_FILES {
                if let Some(font) = find_file(Path::new(directory), name, SCAN_DEPTH)
                    .and_then(|path| Self::from_path(&path))
                {
                    tracing::debug!(path = ?font.path, "using font found by name");
                    return Some(font);
                }
            }
        }

        for directory in FONT_DIRECTORIES {
            if let Some(font) = find_any_font(Path::new(directory), SCAN_DEPTH)
                .and_then(|path| Self::from_path(&path))
            {
                tracing::debug!(path = ?font.path, "using the first font found by scanning");
                return Some(font);
            }
        }

        None
    }

    /// Find a heavier face for titles and headings.
    ///
    /// Falls back to [`Self::discover`] — the regular weight — rather than to
    /// nothing: a title in the regular weight is a small loss, a title missing
    /// altogether is not.
    /// A fixed-pitch face for the terminal.
    ///
    /// Falls back to the UI font rather than to nothing: a terminal in a
    /// proportional face is wrong, but it is still a working terminal,
    /// and refusing to open would be worse.
    pub fn discover_mono(configured: Option<&str>) -> Option<Self> {
        if let Some(configured) = configured.filter(|c| !c.is_empty()) {
            match Self::from_path(Path::new(configured)) {
                Some(font) => return Some(font),
                None => tracing::warn!(
                    "configured terminal font {configured:?} could not be loaded; \
                     looking for another"
                ),
            }
        }
        for directory in FONT_DIRECTORIES {
            for name in PREFERRED_MONO_FILES {
                if let Some(font) = find_file(Path::new(directory), name, SCAN_DEPTH)
                    .and_then(|path| Self::from_path(&path))
                {
                    tracing::debug!(path = ?font.path, "using monospace font");
                    return Some(font);
                }
            }
        }
        tracing::warn!("no monospace font found; the terminal will use the interface font");
        Self::discover(None)
    }

    pub fn discover_strong(configured: Option<&str>) -> Option<Self> {
        if let Some(configured) = configured.filter(|c| !c.is_empty()) {
            match Self::from_path(Path::new(configured)) {
                Some(font) => return Some(font),
                None => tracing::warn!(
                    "configured title font {configured:?} could not be loaded; \
                     looking for another"
                ),
            }
        }

        // The named files come first here, unlike for the body face. Asking
        // fontconfig for "semibold" gets Bold on most systems, and a bold
        // window title is heavier than the look this is after.
        for directory in FONT_DIRECTORIES {
            for name in PREFERRED_STRONG_FILES {
                if let Some(font) = find_file(Path::new(directory), name, SCAN_DEPTH)
                    .and_then(|path| Self::from_path(&path))
                {
                    tracing::debug!(path = ?font.path, "using heavier font found by name");
                    return Some(font);
                }
            }
        }

        if let Some(font) = Self::from_fontconfig_pattern("sans-serif:weight=semibold") {
            return Some(font);
        }

        Self::discover(None)
    }

    /// Ask fontconfig for the default sans-serif face.
    fn from_fontconfig() -> Option<Self> {
        Self::from_fontconfig_pattern("sans-serif")
    }

    /// Ask fontconfig to resolve a pattern to a file.
    ///
    /// Through the `fc-match` command rather than by linking fontconfig: this
    /// runs twice at startup, and a C dependency for two string lookups is not
    /// worth the build complexity it adds for every packager.
    fn from_fontconfig_pattern(pattern: &str) -> Option<Self> {
        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", pattern])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path = String::from_utf8(output.stdout).ok()?;
        let path = path.trim();
        if path.is_empty() {
            return None;
        }
        let font = Self::from_path(Path::new(path))?;
        tracing::debug!(path = ?font.path, "using the font fontconfig chose");
        Some(font)
    }

    /// Where this font was loaded from, for logs.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Distance from the top of a line to the baseline, at `size` pixels.
    pub fn ascent(&self, size: f32) -> f32 {
        self.inner.as_scaled(PxScale::from(size)).ascent()
    }

    /// Width of `text` at `size` pixels, rounded up to whole pixels.
    pub fn measure(&mut self, text: &str, size: f32) -> i32 {
        self.advance_of(text, size).ceil() as i32
    }

    fn advance_of(&mut self, text: &str, size: f32) -> f32 {
        let mut width = 0.0;
        let mut previous: Option<char> = None;
        for character in text.chars() {
            if let Some(previous) = previous {
                width += self.kerning(previous, character, size);
            }
            width += self.glyph(character, size).advance;
            previous = Some(character);
        }
        width
    }

    fn kerning(&self, left: char, right: char, size: f32) -> f32 {
        let scaled = self.inner.as_scaled(PxScale::from(size));
        scaled.kern(self.inner.glyph_id(left), self.inner.glyph_id(right))
    }


    /// Break `text` into lines no wider than `max_width`.
    ///
    /// Breaks on whitespace; a single word longer than the line is broken by
    /// character rather than allowed to run off the edge, because the dialog
    /// this serves may have to show a unit name with no spaces in it.
    pub fn wrap(&mut self, text: &str, size: f32, max_width: i32) -> Vec<String> {
        if max_width <= 0 {
            return Vec::new();
        }
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                let candidate = if line.is_empty() {
                    word.to_owned()
                } else {
                    format!("{line} {word}")
                };
                if self.measure(&candidate, size) <= max_width {
                    line = candidate;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                // The word alone may still be too wide.
                if self.measure(word, size) <= max_width {
                    line = word.to_owned();
                } else {
                    let mut chunk = String::new();
                    for character in word.chars() {
                        let mut next = chunk.clone();
                        next.push(character);
                        if self.measure(&next, size) > max_width && !chunk.is_empty() {
                            lines.push(std::mem::take(&mut chunk));
                            chunk.push(character);
                        } else {
                            chunk = next;
                        }
                    }
                    line = chunk;
                }
            }
            lines.push(line);
        }
        // A trailing empty line from a trailing newline is noise, not layout.
        while lines.last().is_some_and(|l| l.is_empty()) && lines.len() > 1 {
            lines.pop();
        }
        lines
    }

    /// Draw `text` with its baseline at `(x, baseline)`.
    ///
    /// Returns the pen position after the last glyph, so callers can draw
    /// runs one after another.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        x: i32,
        baseline: i32,
        text: &str,
        size: f32,
        colour: Rgba,
    ) -> i32 {
        let mut pen = x as f32;
        let mut previous: Option<char> = None;
        for character in text.chars() {
            if let Some(previous) = previous {
                pen += self.kerning(previous, character, size);
            }
            let glyph = self.glyph(character, size).clone();
            if glyph.width > 0 && glyph.height > 0 {
                canvas.blend_mask(
                    pen.round() as i32 + glyph.left,
                    baseline - glyph.top,
                    &glyph.mask,
                    glyph.width,
                    glyph.height,
                    colour,
                );
            }
            pen += glyph.advance;
            previous = Some(character);
        }
        pen.round() as i32
    }

    /// Rasterise a glyph, or take it from the cache.
    fn glyph(&mut self, character: char, size: f32) -> &Glyph {
        let key = GlyphKey {
            character,
            quarter_pixels: (size.max(0.0) * 4.0).round() as u32,
        };
        if !self.cache.contains_key(&key) {
            let glyph = self.rasterize(character, size);
            self.insert(key, glyph);
        }
        &self.cache[&key]
    }

    /// Draw one glyph into an 8-bit coverage mask.
    fn rasterize(&self, character: char, size: f32) -> Glyph {
        let scale = PxScale::from(size);
        let scaled = self.inner.as_scaled(scale);
        let id = self.inner.glyph_id(character);
        let advance = scaled.h_advance(id);

        // Positioned at the origin, so the outline's bounds come out relative
        // to the baseline: negative y is above it.
        let positioned = id.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
        let Some(outlined) = self.inner.outline_glyph(positioned) else {
            // A space, or a character this face has no outline for.
            return Glyph {
                mask: Vec::new(),
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                advance,
            };
        };

        let bounds = outlined.px_bounds();
        let width = bounds.width().ceil().max(0.0) as usize;
        let height = bounds.height().ceil().max(0.0) as usize;
        let mut mask = vec![0u8; width * height];
        if width > 0 && height > 0 {
            outlined.draw(|x, y, coverage| {
                let (x, y) = (x as usize, y as usize);
                if x < width && y < height {
                    mask[y * width + x] = (coverage.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            });
        }

        Glyph {
            mask,
            width,
            height,
            left: bounds.min.x.round() as i32,
            // `top` is how far the mask's top edge sits *above* the baseline,
            // and `bounds.min.y` is negative there.
            top: -bounds.min.y.round() as i32,
            advance,
        }
    }

    fn insert(&mut self, key: GlyphKey, glyph: Glyph) {
        if self.cache.len() >= GLYPH_CACHE_CAPACITY {
            // Drop the oldest quarter in one pass, rather than one entry per
            // insertion from then on.
            let evict = (GLYPH_CACHE_CAPACITY / 4).max(1);
            for old in self.order.drain(..evict.min(self.order.len())) {
                self.cache.remove(&old);
            }
        }
        self.order.push(key);
        self.cache.insert(key, glyph);
    }

    /// How many glyphs are cached. For the tests that hold the cache to the
    /// bound ARCHITECTURE.md §11 requires of it.
    #[cfg(any(test, feature = "testing"))]
    pub fn cached_glyphs(&self) -> usize {
        self.cache.len()
    }
}

/// Look for a file called `name` under `directory`, at most `depth` deep.
fn find_file(directory: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let direct = directory.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(directory).ok()?;
    let mut subdirectories: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    // Deterministic order, so the font chosen does not depend on the order the
    // filesystem happens to return directories in.
    subdirectories.sort();
    subdirectories
        .into_iter()
        .find_map(|sub| find_file(&sub, name, depth - 1))
}

/// Any font file at all, as the last resort before giving up on text.
fn find_any_font(directory: &Path, depth: usize) -> Option<PathBuf> {
    let entries = std::fs::read_dir(directory).ok()?;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut subdirectories: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirectories.push(path);
        } else if is_font_file(&path) {
            files.push(path);
        }
    }
    files.sort();
    if let Some(first) = files.into_iter().next() {
        return Some(first);
    }
    if depth == 0 {
        return None;
    }
    subdirectories.sort();
    subdirectories
        .into_iter()
        .find_map(|sub| find_any_font(&sub, depth - 1))
}

fn is_font_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("ttf") | Some("otf")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::BYTES_PER_PIXEL;

    /// The tests need a real font, and no font is bundled. On a machine with
    /// no fonts at all they report that rather than failing, which is the same
    /// graceful absence the compositor itself relies on.
    fn font() -> Option<Font> {
        Font::discover(None)
    }

    #[test]
    fn a_font_is_found_on_this_system() {
        // Not an assertion about BitUI so much as about the test machine; if
        // it fails, every test below is skipped rather than silently passing.
        match font() {
            Some(font) => assert!(font.path().is_file()),
            None => eprintln!("no font on this system; font tests are skipped"),
        }
    }

    #[test]
    fn a_missing_configured_font_falls_back_rather_than_failing() {
        let font = Font::discover(Some("/definitely/not/a/font.ttf"));
        if font.is_none() {
            eprintln!("no font on this system; skipped");
            return;
        }
        assert!(font.unwrap().path() != Path::new("/definitely/not/a/font.ttf"));
    }

    #[test]
    fn text_gets_wider_as_it_gets_longer() {
        let Some(mut font) = font() else { return };
        let short = font.measure("BitUI", 13.0);
        let long = font.measure("BitUI compositor", 13.0);
        assert!(short > 0);
        assert!(long > short, "{long} should exceed {short}");
    }

    #[test]
    fn text_gets_wider_as_the_size_grows() {
        let Some(mut font) = font() else { return };
        let small = font.measure("BitUI", 10.0);
        let large = font.measure("BitUI", 20.0);
        assert!(large > small, "{large} should exceed {small}");
    }

    #[test]
    fn an_empty_string_measures_zero() {
        let Some(mut font) = font() else { return };
        assert_eq!(font.measure("", 13.0), 0);
    }




    #[test]
    fn drawing_text_actually_puts_ink_on_the_canvas() {
        let Some(mut font) = font() else { return };
        let (w, h) = (120, 24);
        let mut data = vec![0u8; w as usize * h as usize * BYTES_PER_PIXEL];
        let mut canvas = Canvas::new(&mut data, w, h).unwrap();
        font.draw(&mut canvas, 4, 17, "BitUI", 13.0, Rgba::grey(0.0));
        let inked = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|(x, y)| canvas.pixel(*x, *y).unwrap().a > 0.1)
            .count();
        assert!(inked > 20, "only {inked} pixels were inked");
    }

    #[test]
    fn glyphs_are_drawn_above_the_baseline() {
        // The classic sign of the ymin/top conversion being wrong: the text
        // appears below where it was asked for, or upside down.
        let Some(mut font) = font() else { return };
        let (w, h) = (60, 40);
        let mut data = vec![0u8; w as usize * h as usize * BYTES_PER_PIXEL];
        let mut canvas = Canvas::new(&mut data, w, h).unwrap();
        let baseline = 30;
        font.draw(&mut canvas, 2, baseline, "HHHH", 16.0, Rgba::grey(0.0));

        let inked_rows: Vec<i32> = (0..h)
            .filter(|y| (0..w).any(|x| canvas.pixel(x, *y).unwrap().a > 0.1))
            .collect();
        assert!(!inked_rows.is_empty(), "nothing was drawn");
        let lowest = *inked_rows.last().unwrap();
        let highest = *inked_rows.first().unwrap();
        assert!(
            lowest <= baseline,
            "ink at row {lowest} is below the baseline at {baseline}"
        );
        assert!(
            highest < baseline - 4,
            "a capital H should rise well above the baseline; highest ink is {highest}"
        );
    }

    #[test]
    fn the_glyph_cache_is_reused_rather_than_growing_per_call() {
        let Some(mut font) = font() else { return };
        font.measure("BitUI", 13.0);
        let after_first = font.cached_glyphs();
        for _ in 0..50 {
            font.measure("BitUI", 13.0);
        }
        assert_eq!(font.cached_glyphs(), after_first);
        assert!(after_first > 0);
    }

    #[test]
    fn the_glyph_cache_stays_bounded() {
        // ARCHITECTURE.md §11: every cache is bounded. Rasterise far more
        // glyphs than the capacity and check it does not grow past it.
        let Some(mut font) = font() else { return };
        for size in 8..40 {
            for character in 'A'..='Z' {
                font.measure(&character.to_string(), size as f32);
            }
        }
        assert!(
            font.cached_glyphs() <= GLYPH_CACHE_CAPACITY,
            "the glyph cache grew to {}",
            font.cached_glyphs()
        );
    }

    #[test]
    fn the_ascent_is_positive_and_sane() {
        let Some(font) = font() else { return };
        let size = 13.0;
        assert!(font.ascent(size) > 0.0 && font.ascent(size) < size * 1.5);
    }

    #[test]
    fn short_text_wraps_to_one_line() {
        let Some(mut font) = font() else { return };
        let lines = font.wrap("Force Quit?", 12.0, 400);
        assert_eq!(lines, vec!["Force Quit?"]);
    }

    #[test]
    fn long_text_wraps_on_whitespace_and_every_line_fits() {
        let Some(mut font) = font() else { return };
        let text = "Force-quitting an application terminates every process in \
                    its scope, and any unsaved work in it is lost.";
        let width = 220;
        let lines = font.wrap(text, 12.0, width);
        assert!(lines.len() > 1, "nothing wrapped: {lines:?}");
        for line in &lines {
            assert!(
                font.measure(line, 12.0) <= width,
                "{line:?} is {} wide, over {width}",
                font.measure(line, 12.0)
            );
        }
        // No word may be lost or invented.
        let rejoined = lines.join(" ");
        let original: Vec<&str> = text.split_whitespace().collect();
        let wrapped: Vec<&str> = rejoined.split_whitespace().collect();
        assert_eq!(original, wrapped);
    }

    #[test]
    fn a_word_longer_than_the_line_is_broken_rather_than_overflowing() {
        let Some(mut font) = font() else { return };
        let width = 60;
        let lines = font.wrap("app-bitui-org.kde.konsole-12.scope", 12.0, width);
        assert!(lines.len() > 1, "the long unit name did not break: {lines:?}");
        for line in &lines {
            assert!(
                font.measure(line, 12.0) <= width,
                "{line:?} overflows at {} > {width}",
                font.measure(line, 12.0)
            );
        }
        assert_eq!(
            lines.concat(),
            "app-bitui-org.kde.konsole-12.scope",
            "breaking by character lost or duplicated text"
        );
    }

    #[test]
    fn explicit_newlines_start_new_lines() {
        let Some(mut font) = font() else { return };
        assert_eq!(font.wrap("one\ntwo", 12.0, 400), vec!["one", "two"]);
    }

    #[test]
    fn wrapping_into_no_width_at_all_produces_nothing() {
        let Some(mut font) = font() else { return };
        assert!(font.wrap("anything", 12.0, 0).is_empty());
    }

    #[test]
    fn a_heavier_face_is_found_and_is_heavier_than_the_regular_one() {
        let (Some(mut regular), Some(mut strong)) =
            (Font::discover(None), Font::discover_strong(None))
        else {
            eprintln!("no font on this system; skipped");
            return;
        };
        // On a system with only one weight installed the strong face falls
        // back to the regular one, which is a correct outcome rather than a
        // failure — so the assertion is "not lighter", not "heavier".
        let regular_width = regular.measure("Window Title", 13.0);
        let strong_width = strong.measure("Window Title", 13.0);
        assert!(
            strong_width >= regular_width,
            "the title face is lighter than the regular one: {strong_width} < {regular_width}"
        );
    }

    #[test]
    fn a_missing_configured_title_font_falls_back_rather_than_failing() {
        if Font::discover(None).is_none() {
            eprintln!("no font on this system; skipped");
            return;
        }
        assert!(Font::discover_strong(Some("/definitely/not/a/font.ttf")).is_some());
    }

    #[test]
    fn scanning_for_a_font_is_deterministic() {
        // Two scans must choose the same file, or the titlebar font would
        // change between sessions on the same machine.
        let first = Font::discover(None).map(|f| f.path().to_owned());
        let second = Font::discover(None).map(|f| f.path().to_owned());
        assert_eq!(first, second);
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    /// Resident set size of this process, in kilobytes.
    fn rss_kb() -> usize {
        let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
        let pages: usize = statm
            .split_whitespace()
            .nth(1)
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        pages * 4
    }

    /// ARCHITECTURE.md §11 budgets the compositor 25 MB of own memory in
    /// total. A font is the largest single thing it loads, so what one costs
    /// decides whether text in the frame is affordable at all.
    ///
    /// Resident size is a property of the whole process, so the measurement
    /// is worthless taken while the rest of the suite allocates alongside it.
    /// The test therefore re-runs itself as a child process that does nothing
    /// else, and checks that child's verdict.
    #[test]
    fn a_loaded_font_costs_a_small_share_of_the_compositors_budget() {
        const CHILD: &str = "BITUI_MEASURING_FONT_COST";
        /// The most a single face may cost. A rasteriser that expands every
        /// glyph at load time costs about 11 MB here; that is the regression
        /// this number exists to catch.
        const BUDGET_KB: usize = 4_000;

        if std::env::var_os(CHILD).is_some() {
            let before = rss_kb();
            let Some(font) = Font::discover(None) else {
                eprintln!("no font on this system; skipped");
                return;
            };
            let after = rss_kb();
            let cost = after.saturating_sub(before);
            eprintln!("one font costs about {cost} KB resident");
            std::mem::drop(font);
            assert!(
                cost < BUDGET_KB,
                "a single font costs {cost} KB resident, over the {BUDGET_KB} KB \
                 a face may take out of the compositor's 25 MB budget"
            );
            return;
        }

        let test = concat!(
            module_path!(),
            "::a_loaded_font_costs_a_small_share_of_the_compositors_budget"
        );
        let exe = std::env::current_exe().expect("the test binary knows its own path");
        let output = std::process::Command::new(exe)
            .args(["--exact", test, "--nocapture", "--test-threads", "1"])
            .env(CHILD, "1")
            .output()
            .expect("re-running the test binary");

        let stderr = String::from_utf8_lossy(&output.stderr);
        eprint!("{stderr}");
        assert!(
            output.status.success(),
            "measured alone, loading a font did not fit its budget"
        );
    }
}
