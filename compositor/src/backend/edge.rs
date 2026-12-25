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

/// How far the notch's colour moves towards a new reading each round, as a
/// denominator: 2 is half way.
///
/// The notch is painted in the colour of the window underneath it so the two
/// read as one shape. An application whose top edge is not a flat colour — a
/// terminal with text scrolling through it, a toolbar, anything with a
/// gradient — gives a different reading every round, and jumping straight to
/// each one makes the join flicker between matching the window and not. The
/// colour is eased towards the reading instead, so a changing window moves
/// the notch smoothly and a flat one still settles within a round or two.
const EASE: i16 = 2;

/// A reading this close to the colour already shown is not acted on.
///
/// A window's top row is rarely one exact value — dithering, subpixel text
/// and video all jitter it by a level or two — and acting on that would
/// repaint and re-upload the controls overlay three times a second to change
/// nothing anyone can see. The cost is that the notch can come to rest up to
/// `DEADZONE - 1` levels off the reading: at 1 part in 255, invisible.
const DEADZONE: i16 = 2;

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
    span: i32,
    origin: FrameOrigin,
) -> Option<Rectangle<i32, BufferCoord>> {
    let span = span.clamp(PATCH, frame.w.max(PATCH));
    if frame.w < span || frame.h < PATCH {
        return None;
    }
    // Clamp rather than refuse: a window at the very edge of the output
    // still has an edge colour, and it is the one just inside the frame.
    let x = at.x.clamp(0, frame.w - span);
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
        Size::from((span, PATCH)),
    ))
}

/// Ease `from` towards `to`, and say whether the move is worth making.
///
/// `None` when the reading is close enough to the colour already shown that
/// nothing would be seen to change, which is most rounds on a still window.
///
/// The last step snaps rather than halving again. Halving in whole numbers
/// converges towards the reading but stops short of it once the step rounds
/// away, so without the snap the notch would come to rest a level or two off
/// the window it is supposed to be part of — a join that never quite matches
/// is the whole fault this is here to fix.
fn ease(from: Option<Rgba8>, to: Rgba8) -> Option<Rgba8> {
    let Some(from) = from else {
        // Nothing to ease from: the first reading is the colour.
        return Some(to);
    };
    let apart = |a: u8, b: u8| (a as i16 - b as i16).abs();
    let gap = apart(from.r, to.r)
        .max(apart(from.g, to.g))
        .max(apart(from.b, to.b));
    if gap < DEADZONE {
        return None;
    }
    let step = |a: u8, b: u8| -> u8 {
        let (a, b) = (a as i16, b as i16);
        let delta = b - a;
        // At least one level whenever there is a difference at all: halving
        // in whole numbers rounds to nothing once the gap is small, and the
        // notch would stop approaching the window several levels short.
        let moved = match delta / EASE {
            0 => delta.signum(),
            whole => whole,
        };
        (a + moved) as u8
    };
    Some(Rgba8::new(
        step(from.r, to.r),
        step(from.g, to.g),
        step(from.b, to.b),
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

            // The window's own first row, along the whole width the notch
            // meets it over — not a single point in the middle of that.
            //
            // One point is only the window's colour if the window happens to
            // be a flat colour there. Over a toolbar, a tab strip, scrolling
            // text or a gradient it is the colour of whatever is at that one
            // spot, which is both wrong at the ends of the join and
            // different every round. Averaging the strip the notch actually
            // sits on gives the colour of the join itself.
            //
            // Its first row rather than further in, because that is the row
            // the notch has to meet, and a window's chrome can change colour
            // a few pixels down.
            let span = metrics.notch_rect().size.w.clamp(1, geometry.size.w.max(1));
            let at = Point::<f64, smithay::utils::Logical>::from((
                geometry.loc.x as f64,
                geometry.loc.y as f64 + 1.0,
            ));
            let middle = Point::<f64, smithay::utils::Logical>::from((
                at.x + span as f64 / 2.0,
                at.y,
            ));

            // Only when this window is actually the one on screen there. A
            // window covered at that point would otherwise take the colour
            // of whatever is in front of it.
            match self.window_under(middle) {
                Some((front, _)) if front == window => {}
                _ => continue,
            }

            let span = ((span as f64) * scale).round() as i32;
            let at = at.to_physical(scale).to_i32_round();
            let Some(region) = patch_at(frame, at, span, origin) else {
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
            let data = crate::state::window_data(&window);
            let before = data.borrow().edge;
            if let Some(eased) = ease(before, colour) {
                data.borrow_mut().edge = Some(eased);
            }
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
        let top_down = patch_at(frame, at, PATCH, FrameOrigin::TopLeft).unwrap();
        let bottom_up = patch_at(frame, at, PATCH, FrameOrigin::BottomLeft).unwrap();
        assert_eq!(top_down.loc.y, 40);
        assert_eq!(bottom_up.loc.y, 1080 - 40 - PATCH);
        assert_eq!(top_down.loc.x, bottom_up.loc.x, "only y is mirrored");
    }

    #[test]
    fn a_patch_never_runs_off_either_end_of_the_frame() {
        let frame = Size::<i32, Physical>::from((800, 600));
        for y in [-100, 0, 1, 599, 100_000] {
            for origin in [FrameOrigin::TopLeft, FrameOrigin::BottomLeft] {
                let patch = patch_at(frame, Point::from((-5, y)), 120, origin).unwrap();
                assert!(patch.loc.x >= 0 && patch.loc.x + patch.size.w <= frame.w);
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
        assert!(patch_at(tiny, Point::from((0, 0)), PATCH, FrameOrigin::TopLeft).is_none());
        assert!(patch_at(tiny, Point::from((0, 0)), PATCH, FrameOrigin::BottomLeft).is_none());
    }

    /// The bug the user reported: the notch's join to the window flickering
    /// between matching it and not. The sample has to span the join, or it
    /// is only the colour of whichever pixel happens to be in the middle.
    #[test]
    fn the_sample_spans_the_whole_join_rather_than_one_point_in_it() {
        let frame = Size::<i32, Physical>::from((1920, 1080));
        let region = patch_at(frame, Point::from((300, 41)), 118, FrameOrigin::TopLeft).unwrap();
        assert_eq!(region.loc.x, 300, "starts at the window's left edge");
        assert_eq!(region.size.w, 118, "and runs the width of the notch");
    }

    /// A strip wider than the frame is narrowed, not turned into a region
    /// that reads off the end of the framebuffer.
    #[test]
    fn a_strip_wider_than_the_frame_is_brought_inside_it() {
        let frame = Size::<i32, Physical>::from((640, 480));
        let region = patch_at(frame, Point::from((600, 10)), 4000, FrameOrigin::TopLeft).unwrap();
        assert!(region.loc.x >= 0);
        assert!(region.loc.x + region.size.w <= frame.w, "{region:?} runs off the frame");
    }

    #[test]
    fn the_first_reading_is_taken_exactly_rather_than_eased_from_nothing() {
        let read = Rgba8::new(90, 90, 90);
        assert_eq!(ease(None, read), Some(read));
    }

    /// Easing is what stops a window whose top edge keeps changing — a
    /// terminal, a toolbar — from strobing the notch between two colours.
    #[test]
    fn a_new_reading_is_approached_rather_than_jumped_to() {
        let from = Rgba8::new(0, 0, 0);
        let eased = ease(Some(from), Rgba8::new(200, 100, 40)).expect("far enough to act on");
        assert_eq!((eased.r, eased.g, eased.b), (100, 50, 20), "half way, not all the way");
    }

    /// And a reading that has barely moved is not worth a repaint and a
    /// fresh upload of the overlay, three times a second, forever.
    #[test]
    fn a_reading_that_has_barely_moved_is_left_alone() {
        let from = Rgba8::new(96, 96, 96);
        assert_eq!(ease(Some(from), Rgba8::new(97, 95, 96)), None);
    }

    /// Repeated easing has to actually arrive, not creep towards the
    /// reading for ever and stop a pixel short of it.
    #[test]
    fn easing_settles_on_the_reading_it_is_heading_for() {
        let target = Rgba8::new(200, 30, 120);
        let mut colour = Some(Rgba8::new(0, 0, 0));
        for _ in 0..32 {
            match ease(colour, target) {
                Some(next) => colour = Some(next),
                None => break,
            }
        }
        let settled = colour.unwrap();
        let apart = |a: u8, b: u8| (a as i16 - b as i16).abs();
        let worst = apart(settled.r, target.r)
            .max(apart(settled.g, target.g))
            .max(apart(settled.b, target.b));
        // Not exact: it stops once the remainder is below the dead zone, by
        // design. One level out of 255 is not a join anyone can see.
        assert!(
            worst < DEADZONE,
            "settled on {settled:?}, {worst} levels off {target:?}"
        );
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
