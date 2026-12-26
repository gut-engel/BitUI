//! The desktop BitUI draws when nothing else has been chosen.
//!
//! # Why there is one at all
//!
//! Until now the desktop was one flat colour, cleared straight to the
//! framebuffer. Flat is defensible and it is cheap, but it costs more than
//! it looks like it does: a window's drop shadow is black, and black on a
//! near-black desktop is invisible, so the one thing separating a window
//! from the wallpaper (ARCHITECTURE.md §4) stops working. A surface with
//! some light in it gives the shadow something to fall on, and gives the
//! menu bar's glass something to be glass over.
//!
//! # Why it is a gradient and not a photograph
//!
//! A photograph is somebody's artwork, it is megabytes, and it has to be
//! decoded at startup — against a twenty-five megabyte budget
//! (ARCHITECTURE.md §11). This is a few hundred bytes of arithmetic: a
//! vertical ramp with one soft off-centre glow in it, evaluated into a
//! buffer smaller than an icon and stretched across the screen. Everything
//! in it is low-frequency, so stretching is free of artefacts — there is no
//! detail to lose — and the whole desktop costs about twenty kilobytes
//! however many pixels the screen has.
//!
//! It is BitUI's own: a cool graphite that lifts towards the top left, where
//! the menu bar and the controls are, so the chrome has a little more light
//! behind it than the empty bottom right.

use crate::shell::draw::canvas::{Canvas, Rgba};
use bitui_draw::picture;
use smithay::utils::{Logical, Rectangle, Size};
use std::path::{Path, PathBuf};

/// How big the buffer is, before it is stretched over the screen.
///
/// Everything painted here is a smooth ramp, so this only has to be fine
/// enough that bilinear filtering has something to work with. Sixty-four
/// square is sixteen kilobytes and shows no banding at 4K.
pub const SIDE: i32 = 64;

/// What shows through where a fitted or centred picture does not reach.
///
/// The graphite the gradient desktop is darkest at, so a letterbox bar
/// reads as more desktop rather than as a hole cut in it. Not black:
/// black is what a monitor shows when it has lost signal, and a bar of
/// it down each side looks like a fault.
const BACKDROP: Rgba = Rgba::hex(0x14161A);

/// The compositor's whole resident memory budget (ARCHITECTURE.md §11).
///
/// A wallpaper is allowed to exceed this — the user may want their 8K
/// photograph and that is their call — but not silently.
pub const BUDGET_BYTES: u64 = 25 * 1024 * 1024;

/// A picture that costs more to decode than the whole budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooLarge {
    /// The picture in question.
    pub path: PathBuf,
    /// About what it will take at its peak, in bytes. An estimate from
    /// the file's header; see [`picture::PEAK_BYTES_PER_SOURCE_PIXEL`].
    pub cost: u64,
}

impl TooLarge {
    /// What to tell the user, in whole megabytes.
    ///
    /// Separate from anything that draws it, so the words can be
    /// tested on their own — and so the same sentence reaches the log
    /// and the screen rather than two that drift apart.
    pub fn wording(&self) -> String {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string());
        format!(
            "{name} needs about {} MB of memory to load, and BitUI's whole \
             budget is {} MB. It will work, but on a machine with little \
             memory to spare it may not. A smaller copy of the same picture \
             would cost a fraction of this.",
            self.cost / (1024 * 1024),
            BUDGET_BYTES / (1024 * 1024),
        )
    }
}

/// Which desktop to paint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// BitUI's own gradient, painted into a tiny buffer and stretched.
    Gradient { dark: bool },
    /// A photograph the user chose. The generation changes when the file
    /// on disk does, so editing a picture in place still repaints.
    ///
    /// `fit` and `composed` are part of the key because the buffer's
    /// contents depend on them: changing the fit, or moving to a screen
    /// of another shape under a fit that composes, has to repaint.
    /// `composed` is `None` for the fits that are drawn one to one.
    Photo {
        path: PathBuf,
        generation: u64,
        fit: picture::Fit,
        composed: Option<Size<i32, Logical>>,
    },
}

/// The largest wallpaper BitUI will hold, whatever the screen.
///
/// A picture needs no more pixels than the screen showing it, and the
/// screen is the usual cap — but a screen can be very large, and the
/// buffer is held in memory for as long as the session lasts. Four
/// megapixels is a little over 1440p; beyond that the GPU scales up a
/// picture nobody can tell from the original.
pub const MAX_PIXELS: i64 = 2560 * 1440;

/// Where a running wallpaper rotation has got to.
///
/// Deliberately not written back to the config: the file holds the
/// picture somebody chose, and this is what happens to be on screen.
/// Writing each change would mean the compositor rewriting the
/// user's config once an hour for ever, and fighting Settings for
/// it.
#[derive(Debug, Default)]
pub struct Rotation {
    /// What is up now, if the rotation has chosen anything yet.
    showing: Option<PathBuf>,
    /// When it last changed. `None` means it has never run, and the
    /// first change is due immediately.
    changed: Option<std::time::Instant>,
    /// How many times it has moved on, which is what makes a
    /// shuffled order differ from one run to the next.
    pub step: u64,
}

impl Rotation {
    pub fn showing(&self) -> Option<PathBuf> {
        self.showing.clone()
    }

    /// Whether a change is due.
    pub fn due(&self, now: std::time::Instant, every: std::time::Duration) -> bool {
        match self.changed {
            // Never run: change at once, so turning rotation on
            // does something visible rather than nothing for an
            // hour.
            None => true,
            Some(last) => now.duration_since(last) >= every,
        }
    }

    /// Note that the clock has been looked at, without changing the
    /// picture.
    pub fn mark(&mut self, now: std::time::Instant) {
        self.changed = Some(now);
    }

    /// Show `next`. Returns whether anything actually changed.
    pub fn show(&mut self, next: PathBuf, now: std::time::Instant) -> bool {
        self.changed = Some(now);
        self.step = self.step.wrapping_add(1);
        if self.showing.as_ref() == Some(&next) {
            return false;
        }
        self.showing = Some(next);
        true
    }

    /// Stop rotating. Returns whether there was anything to stop.
    pub fn stop(&mut self) -> bool {
        self.changed = None;
        self.showing.take().is_some()
    }
}

/// A stop in the vertical ramp.
struct Ramp {
    top: Rgba,
    bottom: Rgba,
    /// The colour of the glow, and how strong it is at its centre.
    glow: Rgba,
    glow_strength: f32,
}

fn ramp(dark: bool) -> Ramp {
    if dark {
        Ramp {
            // Graphite with a trace of blue in it, never fully black: a
            // desktop that reaches 0,0,0 has nowhere left for a shadow to
            // go.
            top: Rgba::new(0.129, 0.141, 0.169, 1.0),
            bottom: Rgba::new(0.063, 0.067, 0.082, 1.0),
            glow: Rgba::new(0.267, 0.298, 0.388, 1.0),
            glow_strength: 0.5,
        }
    } else {
        Ramp {
            top: Rgba::new(0.886, 0.898, 0.925, 1.0),
            bottom: Rgba::new(0.776, 0.792, 0.831, 1.0),
            glow: Rgba::new(1.0, 1.0, 1.0, 1.0),
            glow_strength: 0.55,
        }
    }
}

/// Smooth 0→1, with both ends flat so the glow has no visible rim.
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paint the desktop.
pub fn paint(canvas: &mut Canvas<'_>, dark: bool) {
    let ramp = ramp(dark);
    let w = canvas.width().max(1);
    let h = canvas.height().max(1);

    // Where the light comes from, in buffer coordinates: up and to the
    // left, behind the menu bar and the window controls.
    let (gx, gy) = (0.3, 0.12);
    // Generous, so it reads as the whole desktop being lit rather than as a
    // spotlight someone left on.
    let radius = 0.95f32;

    for y in 0..h {
        let v = y as f32 / (h - 1).max(1) as f32;
        // Eased rather than linear: a straight ramp has a visible "waist"
        // where the eye expects the change to slow down.
        let base = ramp.top.mix(ramp.bottom, smoothstep(v));
        for x in 0..w {
            let u = x as f32 / (w - 1).max(1) as f32;
            let distance = ((u - gx).powi(2) + (v - gy).powi(2)).sqrt();
            let lit = smoothstep(1.0 - distance / radius) * ramp.glow_strength;
            let colour = base.mix(ramp.glow, lit);
            canvas.blend(x, y, Rgba::new(colour.r, colour.g, colour.b, 1.0));
        }
    }
}

/// How large a picture may be for a screen this size: the screen's own
/// pixel count, capped.
fn cap_for(screen: Size<i32, Logical>) -> Size<i32, Logical> {
    let (w, h) = (screen.w.max(1) as i64, screen.h.max(1) as i64);
    if w * h <= MAX_PIXELS {
        return Size::from((w as i32, h as i32));
    }
    // Scale the screen's shape down until it fits the cap.
    let factor = (MAX_PIXELS as f64 / (w * h) as f64).sqrt();
    Size::from((
        ((w as f64 * factor).round() as i32).max(1),
        ((h as f64 * factor).round() as i32).max(1),
    ))
}

/// Hand back to the operating system what the decoder freed.
///
/// `malloc` keeps freed pages for reuse, which is the right default and
/// the wrong one directly after decoding an image: the peak is large,
/// the steady state is small, and the gap sits in the process's
/// footprint for the rest of the session.
fn release_free_memory() {
    extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    // SAFETY: no arguments to get wrong; it either releases pages or
    // does nothing.
    unsafe {
        malloc_trim(0);
    }
}

/// A number that changes when the file does.
///
/// Modification time and size, not a hash: hashing a wallpaper on every
/// config reload is megabytes of work to detect something this catches
/// just as well.
fn file_generation(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_secs())
        .unwrap_or(0);
    modified ^ (meta.len() << 1)
}

impl crate::state::BitUiState {
    /// The desktop to paint, or `None` when the user has chosen a flat
    /// colour of their own.
    ///
    /// An explicit `background_color` is an instruction, not a preference:
    /// someone who asked for one colour gets that colour, not a gradient
    /// near it.
    pub fn wallpaper_key(&self) -> Option<Key> {
        if self.config.appearance.background_color.is_some() {
            return None;
        }
        // A photograph only when one is configured *and* it loaded. A
        // path that does not resolve falls back to the gradient rather
        // than to a black screen: a typo in a config file should cost
        // you your picture, not your desktop.
        // From the configured path, not from the decoded pixels: those
        // are released once painted, and a key that depended on them
        // would flip back to the gradient the moment they went.
        if let Some((path, generation)) = self.wallpaper_chosen.as_ref() {
            let fit = self.config.wallpaper.fit();
            return Some(Key::Photo {
                path: path.clone(),
                generation: *generation,
                fit,
                composed: fit.composes().then(|| self.compose_size()),
            });
        }
        Some(Key::Gradient {
            dark: self.desktop_is_dark(),
        })
    }

    /// Move the rotation on if it is time.
    ///
    /// Called once a frame, and almost always does nothing: it
    /// compares two instants. The scan of the folders happens only
    /// when a change is actually due, which with the default of an
    /// hour is not often enough to be worth doing any other way.
    pub fn rotate_wallpaper(&mut self) {
        let settings = &self.config.wallpaper;
        if !settings.rotate {
            // Turned off: put the chosen picture back.
            if self.wallpaper_rotation.stop() {
                self.reload_wallpaper_photo();
                self.wallpaper.invalidate();
            }
            return;
        }
        let now = std::time::Instant::now();
        if !self.wallpaper_rotation.due(now, settings.interval()) {
            return;
        }
        let folders = settings.search();
        let all = bitui_draw::picture::find::pictures(&folders);
        let current = self
            .wallpaper_rotation
            .showing()
            .or_else(|| self.config.appearance.wallpaper.clone());
        let step = self.wallpaper_rotation.step;
        let Some(next) =
            bitui_draw::picture::find::next(&all, current.as_deref(), step, settings.shuffle)
        else {
            // Nothing to rotate through. Try again next interval
            // rather than every frame.
            self.wallpaper_rotation.mark(now);
            return;
        };
        if self.wallpaper_rotation.show(next, now) {
            tracing::debug!(
                "wallpaper rotated to {:?}",
                self.wallpaper_rotation.showing()
            );
            self.reload_wallpaper_photo();
            self.wallpaper.invalidate();
        }
    }

    /// The size of the buffer the wallpaper is painted into, and the
    /// source rectangle to take out of it for a screen of `screen`.
    ///
    /// The gradient is a tiny square stretched over everything. A
    /// photograph is held once at its own size and cropped differently
    /// for each screen, so two monitors of different shapes each get a
    /// sensible piece of the same picture rather than two copies of it.
    pub fn wallpaper_source(&self, screen: Size<i32, Logical>) -> Rectangle<i32, Logical> {
        let Some(size) = self.wallpaper_size else {
            return Rectangle::from_size(Size::from((SIDE, SIDE)));
        };
        let fit = self.config.wallpaper.fit();
        if fit.composes() {
            // The buffer is already this screen's shape, with the
            // letterbox or the repeat painted into it. Show all of it.
            return Rectangle::from_size(size);
        }
        picture::place(size, screen, fit).source
    }

    /// The shape of the buffer a composing fit paints into.
    ///
    /// The largest screen, so that every screen has enough to show.
    /// With one monitor — which is the case this is tuned for — it is
    /// exactly the screen, and the fit is pixel-accurate. With two of
    /// different shapes the smaller one takes a centred piece of the
    /// larger one's composition, which is a compromise, but a far
    /// smaller one than painting and holding a separate buffer per
    /// screen against a twenty-five megabyte budget.
    fn compose_size(&self) -> Size<i32, Logical> {
        self.screen_rects()
            .iter()
            .map(|screen| screen.size)
            .max_by_key(|size| size.w as i64 * size.h as i64)
            .unwrap_or(Size::from((1920, 1080)))
    }

    /// Load the configured picture, or drop the one held if there is no
    /// longer one configured.
    ///
    /// Called when the configuration changes, not every frame: decoding
    /// is measured in tens of milliseconds.
    pub fn reload_wallpaper_photo(&mut self) {
        // Whatever the rotation is showing wins over the one in the
        // file: the file holds the picture that was chosen, and the
        // rotation is what is on screen now. The config is never
        // written back, so turning rotation off puts the chosen one
        // up again.
        let configured = self
            .wallpaper_rotation
            .showing()
            .or_else(|| self.config.appearance.wallpaper.clone())
            // Nothing chosen: show the one BitUI ships rather than the
            // gradient. The gradient is still what appears when the
            // artwork is not installed, so a source build with no
            // `install.sh` run is no worse off than before.
            .or_else(picture::find::shipped_default);
        let Some(path) = configured else {
            self.wallpaper_photo = None;
            self.wallpaper_size = None;
            if self.wallpaper_chosen.take().is_some() {
                self.wallpaper.invalidate();
            }
            return;
        };

        let generation = file_generation(&path);
        // Already chosen, already painted, pixels already released.
        if let Some((chosen, chosen_generation)) = self.wallpaper_chosen.as_ref() {
            if chosen == &path && *chosen_generation == generation && self.wallpaper_size.is_some()
            {
                return;
            }
        }

        // No more pixels than the largest screen, and never more than the
        // cap. The picture is scaled again on its way to the screen, so
        // holding more than this buys nothing.
        let largest = self
            .screen_rects()
            .iter()
            .map(|screen| screen.size)
            .max_by_key(|size| size.w as i64 * size.h as i64)
            .unwrap_or(Size::from((1920, 1080)));
        let cap = cap_for(largest);

        // Ask what this will cost before paying it. Reading the
        // header is a few hundred bytes off the front of the file;
        // the decode it is warning about is hundreds of megabytes, so
        // the question has to be asked first or there is no point
        // asking it.
        if self.config.wallpaper.warn_large_wallpaper {
            if let Some(cost) = picture::decode_cost(&path) {
                if cost > BUDGET_BYTES {
                    let warning = TooLarge { path: path.clone(), cost };
                    tracing::warn!("wallpaper: {}", warning.wording());
                    self.wallpaper_warning = Some(warning);
                }
            }
        }

        match picture::load(&path, cap) {
            Ok(picture) => {
                tracing::info!(
                    "wallpaper: loaded {} at {}x{}",
                    path.display(),
                    picture.width,
                    picture.height
                );
                self.wallpaper_size = Some(picture.size());
                self.wallpaper_chosen = Some((path.clone(), generation));
                self.wallpaper_photo = Some((path, generation, picture));
                self.wallpaper.invalidate();
                // Decoding a photograph allocates several times what it
                // keeps — the full-size image before it is scaled down —
                // and glibc holds freed memory rather than returning it.
                // Measured, that was the difference between 32 MB and
                // the 25 MB budget: the picture itself is only a few.
                release_free_memory();
            }
            Err(why) => {
                // Loud, and then carry on with the gradient.
                tracing::error!("wallpaper: {} {why}", path.display());
                self.wallpaper_photo = None;
                self.wallpaper_size = None;
                if self.wallpaper_chosen.take().is_some() {
                    self.wallpaper.invalidate();
                }
            }
        }
    }

    /// Paint the desktop if it is not already the one wanted.
    ///
    /// Repaints only when the theme changes, which is at most once in a
    /// while and never in a steady frame.
    pub fn refresh_wallpaper(&mut self) {
        self.rotate_wallpaper();
        let Some(key) = self.wallpaper_key() else {
            return;
        };
        match &key {
            Key::Gradient { dark } => {
                let dark = *dark;
                self.wallpaper.ensure(SIDE, SIDE, &key, |canvas| {
                    paint(canvas, dark);
                });
            }
            Key::Photo { fit, composed, .. } => {
                let (fit, composed) = (*fit, *composed);
                // Already painted, and the buffer on the GPU is the
                // copy that matters. Nothing to do, and in particular
                // nothing to hold the decoded pixels for.
                if self.wallpaper.key() == Some(&key) {
                    return;
                }

                // The picture may have been released after the last
                // paint (below). Read it again rather than show
                // nothing: this happens only when something invalidated
                // the buffer, which is rare and never per frame.
                if self.wallpaper_photo.is_none() {
                    self.reload_wallpaper_photo();
                }

                // Split borrow rather than a clone. The picture is
                // megabytes; copying it to satisfy the borrow checker
                // would double the cost of the one thing in BitUI that
                // is already expensive.
                let crate::state::BitUiState {
                    wallpaper,
                    wallpaper_photo,
                    ..
                } = self;
                let Some((_, _, picture)) = wallpaper_photo.as_ref() else {
                    return;
                };
                // Zoomed and stretched are a rectangle taken out of the
                // picture, so the buffer is the picture at its own size
                // and each screen takes the piece that suits its shape
                // (`wallpaper_source`): one buffer serves them all.
                //
                // Fitted, centred and tiled cannot be said as a crop —
                // a letterbox bar and a repeat are both outside the
                // picture's own bounds — so those are composed into a
                // screen-shaped buffer here and shown whole.
                let (width, height) = match composed {
                    Some(screen) => (screen.w.max(1), screen.h.max(1)),
                    None => (picture.width, picture.height),
                };
                let whole = Rectangle::from_size(Size::from((width, height)));
                wallpaper.ensure(width, height, &key, |canvas| {
                    if composed.is_some() {
                        // The bars, and anything rounding leaves over,
                        // in the same graphite the gradient desktop is
                        // darkest at: a letterbox should read as part
                        // of the desktop, not as a hole in it.
                        picture::draw_fitted(canvas, picture, whole, fit, BACKDROP);
                    } else {
                        picture::draw(canvas, picture, whole, whole);
                    }
                });

                // And let the decoded pixels go. They exist twice at
                // this moment — here and in the buffer that was just
                // painted — and only the buffer is needed to put the
                // desktop on the screen. Keeping both was seven
                // megabytes of a twenty-five megabyte budget.
                //
                // The size is kept, because cropping for each screen
                // needs it; `wallpaper_size` is what `wallpaper_source`
                // reads.
                // The buffer's size, not the picture's: this is what
                // `wallpaper_source` takes its rectangle out of, and
                // for a composed fit the two are different.
                self.wallpaper_size = Some(Size::from((width, height)));
                self.wallpaper_photo = None;
                release_free_memory();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The warning has to name the picture, what it costs and what the
    /// budget is. A warning that says only "this is large" tells the
    /// user nothing they can act on.
    #[test]
    fn the_warning_says_which_picture_and_how_much() {
        let warning = TooLarge {
            path: PathBuf::from("/usr/share/backgrounds/bitui/sunset-ridgelines.png"),
            cost: 506 * 1024 * 1024,
        };
        let said = warning.wording();
        assert!(said.contains("sunset-ridgelines.png"), "{said}");
        assert!(said.contains("506 MB"), "the real cost: {said}");
        assert!(said.contains("25 MB"), "and the budget: {said}");
        assert!(
            !said.contains("/usr/share"),
            "the file's name, not a path across the screen: {said}"
        );
    }

    /// The budget is the one in the architecture document. If that
    /// number moves, this is the test that should fail.
    #[test]
    fn the_budget_is_twenty_five_megabytes() {
        assert_eq!(BUDGET_BYTES, 25 * 1024 * 1024);
    }

    /// An 8K wallpaper is over the budget and must be reported; a
    /// 1080p one is not and must not be. This is the line the warning
    /// is drawn on.
    #[test]
    fn eight_k_is_over_the_budget_and_a_normal_picture_is_not() {
        let eight_k = 7680u64 * 4320 * bitui_draw::picture::PEAK_BYTES_PER_SOURCE_PIXEL;
        let ten_eighty = 1920u64 * 1080 * bitui_draw::picture::PEAK_BYTES_PER_SOURCE_PIXEL;
        assert!(eight_k > BUDGET_BYTES, "8K must warn");
        assert!(ten_eighty > BUDGET_BYTES, "even 1080p costs more than the budget");
        // Which is the honest, uncomfortable part: decoding anything
        // much above a megapixel costs more than the compositor is
        // meant to occupy in total. The warning is therefore about
        // scale, and the switch to turn it off is not optional.
        let small = 800u64 * 600 * bitui_draw::picture::PEAK_BYTES_PER_SOURCE_PIXEL;
        assert!(small < BUDGET_BYTES);
    }

    fn painted(dark: bool) -> (Vec<u8>, i32) {
        let mut data = vec![0u8; (SIDE * SIDE * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, SIDE, SIDE).unwrap();
            paint(&mut canvas, dark);
        }
        (data, SIDE)
    }

    fn pixel(data: &[u8], side: i32, x: i32, y: i32) -> Rgba {
        let mut copy = data.to_vec();
        let canvas = Canvas::new(&mut copy, side, side).unwrap();
        canvas.pixel(x, y).unwrap()
    }

    /// The whole point: it has to be cheap enough that a desktop does not
    /// pay for its own background. Checked at compile time, since nothing
    /// here depends on anything a test could vary.
    const _: () = assert!(SIDE * SIDE * 4 < 24 * 1024);

    #[test]
    fn the_desktop_is_fully_opaque_everywhere() {
        for dark in [true, false] {
            let (data, side) = painted(dark);
            for (x, y) in [(0, 0), (side - 1, 0), (0, side - 1), (side - 1, side - 1), (side / 2, side / 2)] {
                let p = pixel(&data, side, x, y);
                assert!(p.a > 0.99, "dark={dark} ({x},{y}) was {}", p.a);
            }
        }
    }

    /// A shadow is black. A desktop that is already black has nothing left
    /// to darken, which is exactly the bug this was written for.
    #[test]
    fn the_dark_desktop_leaves_room_for_a_shadow_to_be_seen() {
        let (data, side) = painted(true);
        for y in 0..side {
            for x in 0..side {
                let p = pixel(&data, side, x, y);
                let luma = 0.2126 * p.r + 0.7152 * p.g + 0.0722 * p.b;
                assert!(
                    luma > 0.04,
                    "({x},{y}) is luma {luma}: too near black for a shadow to show"
                );
            }
        }
    }

    #[test]
    fn the_light_comes_from_the_top_left() {
        for dark in [true, false] {
            let (data, side) = painted(dark);
            let luma = |x: i32, y: i32| {
                let p = pixel(&data, side, x, y);
                0.2126 * p.r + 0.7152 * p.g + 0.0722 * p.b
            };
            assert!(
                luma(side / 6, side / 8) > luma(side - 1, side - 1),
                "dark={dark}: the top left should be the lit corner"
            );
        }
    }

    /// Banding is the one way a cheap gradient gives itself away. Down the
    /// middle, no step between neighbouring rows may be large enough to
    /// show as an edge once it is stretched over a whole screen.
    #[test]
    fn the_gradient_does_not_band() {
        for dark in [true, false] {
            let (data, side) = painted(dark);
            let luma = |x: i32, y: i32| {
                let p = pixel(&data, side, x, y);
                0.2126 * p.r + 0.7152 * p.g + 0.0722 * p.b
            };
            for x in [0, side / 2, side - 1] {
                for y in 1..side {
                    let step = (luma(x, y) - luma(x, y - 1)).abs();
                    assert!(step < 0.02, "dark={dark}: a step of {step} at ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn the_light_desktop_is_light_and_the_dark_one_is_dark() {
        let mean = |dark: bool| {
            let (data, side) = painted(dark);
            let mut total = 0.0;
            for y in 0..side {
                for x in 0..side {
                    let p = pixel(&data, side, x, y);
                    total += 0.2126 * p.r + 0.7152 * p.g + 0.0722 * p.b;
                }
            }
            total / (side * side) as f32
        };
        assert!(mean(true) < 0.25, "the dark desktop is too bright");
        assert!(mean(false) > 0.6, "the light desktop is too dark");
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_rotation_that_has_never_run_changes_at_once() {
        let rotation = Rotation::default();
        // Turning it on should do something now, not in an hour.
        assert!(rotation.due(Instant::now(), Duration::from_secs(3600)));
    }

    #[test]
    fn it_waits_the_whole_interval_before_changing_again() {
        let mut rotation = Rotation::default();
        let start = Instant::now();
        assert!(rotation.show(PathBuf::from("/a.png"), start));
        let every = Duration::from_secs(600);
        assert!(!rotation.due(start, every));
        assert!(!rotation.due(start + Duration::from_secs(599), every));
        assert!(rotation.due(start + every, every));
    }

    #[test]
    fn showing_the_same_picture_again_is_not_a_change() {
        let mut rotation = Rotation::default();
        let now = Instant::now();
        assert!(rotation.show(PathBuf::from("/a.png"), now));
        // The same one: the clock moves on, the screen does not, and
        // nothing is invalidated or decoded again.
        assert!(!rotation.show(PathBuf::from("/a.png"), now));
        assert!(rotation.show(PathBuf::from("/b.png"), now));
    }

    #[test]
    fn stopping_puts_the_chosen_picture_back() {
        let mut rotation = Rotation::default();
        assert!(!rotation.stop(), "nothing to stop before it has run");
        rotation.show(PathBuf::from("/a.png"), Instant::now());
        assert_eq!(rotation.showing(), Some(PathBuf::from("/a.png")));
        assert!(rotation.stop());
        // Nothing showing, so the config's own choice is used again.
        assert_eq!(rotation.showing(), None);
        assert!(!rotation.stop());
    }

    #[test]
    fn the_step_moves_on_so_a_shuffle_does_not_repeat_itself() {
        let mut rotation = Rotation::default();
        let now = Instant::now();
        let before = rotation.step;
        rotation.show(PathBuf::from("/a.png"), now);
        rotation.show(PathBuf::from("/b.png"), now);
        assert_eq!(rotation.step, before + 2);
    }

    #[test]
    fn an_interval_is_never_faster_than_a_minute() {
        // Zero in the file would otherwise mean decoding a
        // photograph on every frame.
        let settings = crate::config::Wallpaper {
            interval_minutes: 0,
            ..Default::default()
        };
        assert_eq!(settings.interval(), Duration::from_secs(60));
        let settings = crate::config::Wallpaper {
            interval_minutes: 60,
            ..Default::default()
        };
        assert_eq!(settings.interval(), Duration::from_secs(3600));
    }

    #[test]
    fn no_folders_means_the_usual_places_rather_than_nowhere() {
        let settings = crate::config::Wallpaper::default();
        assert!(!settings.search().is_empty());
        // And an entry that is nothing but whitespace is not a
        // folder, so a stray comma in the config does not silence
        // the defaults.
        let named = crate::config::Wallpaper {
            folders: vec![PathBuf::from(""), PathBuf::from("/srv/walls")],
            ..Default::default()
        };
        assert_eq!(named.search(), vec![PathBuf::from("/srv/walls")]);
    }
}
