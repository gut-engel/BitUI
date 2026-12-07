//! Sampling a window's own edge colour, so the notch can continue it.
//!
//! The notch (`shell::controls::paint::paint_notch`) sits directly above a
//! window's top-left corner and has to be the same colour as the window
//! immediately below it, or there is a visible seam across what is supposed
//! to read as one surface. The compositor cannot know that colour in advance:
//! it belongs to the application, changes with its theme, and on a browser
//! changes with the page.
//!
//! # Why it is read back from the frame rather than from the client's buffer
//!
//! Reading the client's own buffer would mean handling every format a client
//! can attach — shared memory, which is easy, and dma-bufs, which are not
//! readable without importing and mapping them. Clients that render with the
//! GPU, which is every browser, are exactly the ones that need this. The
//! rendered frame is one surface in one known format, so one small read
//! covers all of them.
//!
//! # What it costs
//!
//! A read-back stalls the GPU pipeline, so this does the least it can: one
//! two-pixel-square region per window, and only every [`INTERVAL`], which is
//! far slower than anything an application does to its own chrome and far
//! faster than a person notices. A window whose colour has not been sampled
//! yet draws its notch in the theme colour for one interval.

use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{ExportMem, Renderer};
use smithay::utils::{Buffer as BufferCoord, Physical, Point, Rectangle, Size};

use crate::shell::controls::paint::Rgba8;

/// How often a window's edge is re-read.
///
/// Chosen against what it is for rather than against what the hardware could
/// manage: an application changing its own chrome colour is a rare, deliberate
/// act — a theme switch, a page load — and a third of a second late is
/// invisible for all of them.
pub const INTERVAL: Duration = Duration::from_millis(320);

/// How big a region to read. Four pixels averaged rather than one, so a
/// single stray pixel — the end of a separator, one pixel of a rounded
/// corner — cannot set the colour of the whole notch.
const PATCH: i32 = 2;

/// Which way up a rendered frame sits in memory.
///
/// This is not a detail that can be ignored: a read-back goes through
/// `glReadPixels`, which addresses a framebuffer in GL's own coordinates —
/// row zero at the *bottom*. For a framebuffer BitUI renders into itself,
/// row zero is the top row of the screen and the two agree. For the window
/// surface the nested backend draws into they do not, which is why that
/// backend renders with a flipped output transform in the first place.
///
/// Reading the wrong way up does not fail; it quietly returns the colour of
/// the mirrored point, which for a window near the top of the screen is the
/// desktop near the bottom of it. The notch then comes out in the wallpaper's
/// colour and changes every time anything moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOrigin {
    /// Row zero is the top of the screen: a framebuffer of BitUI's own, as on
    /// DRM.
    TopLeft,
    /// Row zero is the bottom of the screen: a GL window surface, as under
    /// the nested backend.
    BottomLeft,
}

/// Where to read, in the framebuffer's own coordinates.
///
/// `at` is the wanted point in physical screen pixels, measured from the top
/// left. The result is the `PATCH`-sized region to hand to the renderer, or
/// `None` when the frame is too small to hold one. Separate from [`sample`]
/// because this is the part that is easy to get wrong and needs no GPU to
/// test.
pub fn patch_at(
    frame: Size<i32, Physical>,
    at: Point<i32, Physical>,
    origin: FrameOrigin,
) -> Option<Rectangle<i32, BufferCoord>> {
    if frame.w < PATCH || frame.h < PATCH {
        return None;
    }
    // Clamp rather than refuse: a window at the very edge of the output
    // still has an edge colour, and it is the one just inside the frame.
    let x = at.x.clamp(0, frame.w - PATCH);
    let top = at.y.clamp(0, frame.h - PATCH);
    let y = match origin {
        FrameOrigin::TopLeft => top,
        // The patch is `PATCH` rows tall and is addressed by its lowest row,
        // so the far edge is what mirrors: subtracting only `top` would read
        // a patch that starts one patch too high.
        FrameOrigin::BottomLeft => frame.h - top - PATCH,
    };
    Some(Rectangle::new(
        Point::from((x, y)),
        Size::from((PATCH, PATCH)),
    ))
}

/// When the next sample is due.
#[derive(Debug)]
pub struct EdgeSampler {
    last: Option<Instant>,
}

impl Default for EdgeSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl EdgeSampler {
    pub fn new() -> Self {
        Self { last: None }
    }

    /// Is a round of sampling due?
    pub fn due(&self, now: Instant) -> bool {
        match self.last {
            None => true,
            Some(last) => now.duration_since(last) >= INTERVAL,
        }
    }

    pub fn sampled(&mut self, now: Instant) {
        self.last = Some(now);
    }
}

/// A read of the frame that has been asked for but not yet looked at.
///
/// The two halves are deliberately separate, and the reason is not
/// efficiency — it is that mapping the result makes the GL context current
/// *without a drawing surface*, which on the nested backend leaves the window
/// surface unbound. The `eglSwapBuffers` that follows then fails with
/// `BAD_SURFACE`, the frame is dropped, and the surface is recreated: a
/// visible hitch, three times a second, which is worst exactly when the
/// desktop is busiest. So the read is started while the frame is bound and
/// collected once it is on screen. It is faster this way too: the GPU gets
/// the length of a frame to finish the read before anyone waits on it.
pub struct PendingEdge<M> {
    window: smithay::desktop::Window,
    mapping: M,
}

/// Average an `Argb8888` patch.
///
/// The bytes are B, G, R, A per pixel — `Argb8888` is a little-endian 32-bit
/// word — and premultiplied. The frame BitUI reads from is fully opaque
/// wherever a window is, so the premultiplied value is already the colour.
fn average(bytes: &[u8]) -> Option<Rgba8> {
    let pixels = bytes.len() / 4;
    if pixels == 0 {
        return None;
    }
    let (mut b, mut g, mut r) = (0u32, 0u32, 0u32);
    for pixel in bytes.as_chunks::<4>().0.iter().take(pixels) {
        b += pixel[0] as u32;
        g += pixel[1] as u32;
        r += pixel[2] as u32;
    }
    let n = pixels as u32;
    Some(Rgba8::new(
        (r / n) as u8,
        (g / n) as u8,
        (b / n) as u8,
    ))
}

impl crate::state::BitUiState {
    /// Ask the GPU for every notched window's edge colour, if a round is due.
    ///
    /// Called once a frame with the frame still bound. Does nothing at all on
    /// most frames: the interval is a third of a second, and there is nothing
    /// to read when the notch is off. Hand what it returns to
    /// [`Self::store_window_edges`] once the frame has been submitted.
    #[must_use = "the read has to be collected, or the colour never arrives"]
    pub fn read_window_edges<R>(
        &mut self,
        renderer: &mut R,
        framebuffer: &R::Framebuffer<'_>,
        output: &smithay::output::Output,
        origin: FrameOrigin,
    ) -> Vec<PendingEdge<R::TextureMapping>>
    where
        R: Renderer + ExportMem,
    {
        let mut pending = Vec::new();
        if !self.config.appearance.controls_notch {
            return pending;
        }
        let now = Instant::now();
        if !self.edge_sampler.due(now) {
            return pending;
        }
        self.edge_sampler.sampled(now);

        let scale = output.current_scale().fractional_scale();
        let frame = output
            .current_mode()
            .map(|mode| mode.size)
            .unwrap_or_default();
        let frame = Size::<i32, Physical>::from((frame.w, frame.h));
        let metrics = self.controls_metrics;

        let windows: Vec<_> = self.space.elements().cloned().collect();
        for window in windows {
            if self.controls_rect(&window).is_none() {
                continue;
            }
            let Some(geometry) = self.space.element_geometry(&window) else {
                continue;
            };

            // The window's own first row, under the middle of the notch.
            // Its first row rather than further in, because that is the row
            // the notch has to meet, and a window's chrome can change colour
            // a few pixels down.
            let at = Point::<f64, smithay::utils::Logical>::from((
                geometry.loc.x as f64 + metrics.notch_rect().size.w as f64 / 2.0,
                geometry.loc.y as f64 + 1.0,
            ));

            // Only when this window is actually the one on screen there. A
            // window covered at that point would otherwise take the colour
            // of whatever is in front of it.
            match self.window_under(at) {
                Some((front, _)) if front == window => {}
                _ => continue,
            }

            let at = at.to_physical(scale).to_i32_round();
            let Some(region) = patch_at(frame, at, origin) else {
                continue;
            };
            if let Ok(mapping) = renderer.copy_framebuffer(framebuffer, region, Fourcc::Argb8888) {
                pending.push(PendingEdge { window, mapping });
            }
        }
        pending
    }

    /// Collect the reads started by [`Self::read_window_edges`].
    ///
    /// Call this *after* the frame has been put on screen; see
    /// [`PendingEdge`] for what goes wrong otherwise.
    pub fn store_window_edges<R>(
        &mut self,
        renderer: &mut R,
        pending: Vec<PendingEdge<R::TextureMapping>>,
    ) where
        R: Renderer + ExportMem,
    {
        for PendingEdge { window, mapping } in pending {
            // A read that failed is not an error: it leaves the notch on the
            // colour it already had until the next round.
            let Ok(bytes) = renderer.map_texture(&mapping) else {
                continue;
            };
            let Some(colour) = average(bytes) else {
                continue;
            };
            crate::state::window_data(&window).borrow_mut().edge = Some(colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_averages_to_its_own_colour() {
        // Four identical pixels, written the way Argb8888 stores them.
        let bytes: Vec<u8> = [[0x20u8, 0x40, 0x80, 0xFF]; 4].concat();
        assert_eq!(average(&bytes), Some(Rgba8::new(0x80, 0x40, 0x20)));
    }

    /// One stray pixel must not carry the whole notch with it, which is why
    /// the patch is more than one pixel in the first place.
    #[test]
    fn one_stray_pixel_moves_the_average_only_a_quarter_of_the_way() {
        let mut bytes: Vec<u8> = [[0x00u8, 0x00, 0x00, 0xFF]; 4].concat();
        bytes[8..12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        let average = average(&bytes).unwrap();
        assert_eq!(average.r, 0x3F, "a quarter of the way to white");
    }

    #[test]
    fn an_empty_patch_is_not_a_colour() {
        assert_eq!(average(&[]), None);
    }

    /// The bug this exists to stop: a frame that GL addresses from the
    /// bottom, read as if it were addressed from the top, returns the
    /// colour of the mirrored point — the desktop, for a window near the
    /// top of the screen.
    #[test]
    fn a_bottom_up_frame_is_read_from_the_other_end() {
        let frame = Size::<i32, Physical>::from((1920, 1080));
        let at = Point::<i32, Physical>::from((100, 40));
        let top_down = patch_at(frame, at, FrameOrigin::TopLeft).unwrap();
        let bottom_up = patch_at(frame, at, FrameOrigin::BottomLeft).unwrap();
        assert_eq!(top_down.loc.y, 40);
        assert_eq!(bottom_up.loc.y, 1080 - 40 - PATCH);
        assert_eq!(top_down.loc.x, bottom_up.loc.x, "only y is mirrored");
    }

    #[test]
    fn a_patch_never_runs_off_either_end_of_the_frame() {
        let frame = Size::<i32, Physical>::from((800, 600));
        for y in [-100, 0, 1, 599, 100_000] {
            for origin in [FrameOrigin::TopLeft, FrameOrigin::BottomLeft] {
                let patch = patch_at(frame, Point::from((-5, y)), origin).unwrap();
                assert!(patch.loc.x >= 0 && patch.loc.x + PATCH <= frame.w);
                assert!(
                    patch.loc.y >= 0 && patch.loc.y + PATCH <= frame.h,
                    "{origin:?} at y={y} gave {patch:?}"
                );
            }
        }
    }

    #[test]
    fn a_frame_too_small_to_hold_a_patch_is_refused_rather_than_clamped() {
        // `clamp` panics when its own bounds cross, which is what a frame
        // narrower than the patch would produce.
        let tiny = Size::<i32, Physical>::from((1, 1));
        assert!(patch_at(tiny, Point::from((0, 0)), FrameOrigin::TopLeft).is_none());
        assert!(patch_at(tiny, Point::from((0, 0)), FrameOrigin::BottomLeft).is_none());
    }

    #[test]
    fn the_first_sample_is_always_due_and_the_next_one_is_not() {
        let now = Instant::now();
        let mut sampler = EdgeSampler::new();
        assert!(sampler.due(now), "nothing has been sampled yet");
        sampler.sampled(now);
        assert!(!sampler.due(now), "twice in one frame is twice too often");
        assert!(
            sampler.due(now + INTERVAL),
            "a sample is due once the interval has passed"
        );
    }
}
