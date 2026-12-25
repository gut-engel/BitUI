//! Reading back what is behind the menu bar and the Dock.
//!
//! The panels are drawn in front of everything, so by the time a frame is on
//! screen the pixels under them *are* them. There is no "behind" left in the
//! framebuffer to read — so BitUI reads the strip immediately beyond each
//! panel instead: the band just below the menu bar, and the band just above
//! the Dock. Blurred as hard as these are (`shell::panel::backdrop`), the
//! difference between the content under a panel and the content a few dozen
//! pixels past it is not something an eye can pick out; what it does pick
//! out, immediately, is a panel that stays the same colour when a bright
//! window slides under it.
//!
//! The honest alternative — rendering the scene, reading it back, then
//! compositing the panels in a second pass — costs a second full render of
//! every frame. This costs one small read every [`INTERVAL`].

use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{ExportMem, Renderer};
use smithay::output::Output;
use smithay::utils::{Buffer as BufferCoord, Logical, Physical, Rectangle, Size};

use super::edge::FrameOrigin;
use crate::shell::panel::backdrop::Backdrop;
use crate::state::BitUiState;

/// How often the glass is re-read.
///
/// Twenty times a second. Fast enough that dragging a window under the Dock
/// looks like the Dock is made of glass, slow enough that the read-back —
/// which stalls the GPU pipeline — costs a fraction of a frame's time.
pub const INTERVAL: Duration = Duration::from_millis(50);

/// Where to read for a panel, in the framebuffer's own coordinates.
///
/// `region` is the panel's own place on screen, in physical pixels from the
/// top left; the result is the band next to it, flipped if the framebuffer
/// is the wrong way up. `None` when the frame has no room for one.
pub fn source_for(
    frame: Size<i32, Physical>,
    region: Rectangle<i32, Physical>,
    from_above: bool,
    origin: FrameOrigin,
) -> Option<Rectangle<i32, BufferCoord>> {
    if region.size.w <= 0 || region.size.h <= 0 {
        return None;
    }
    // The band next to the panel: below a panel at the top of the screen,
    // above one at the bottom.
    let y = if from_above {
        region.loc.y - region.size.h
    } else {
        region.loc.y + region.size.h
    };
    let x = region.loc.x.clamp(0, (frame.w - 1).max(0));
    let width = region.size.w.min(frame.w - x);
    let height = region.size.h.min(frame.h);
    let y = y.clamp(0, (frame.h - height).max(0));
    if width <= 0 || height <= 0 {
        return None;
    }

    // `glReadPixels` counts rows from the bottom on a window surface.
    let y = match origin {
        FrameOrigin::TopLeft => y,
        FrameOrigin::BottomLeft => frame.h - y - height,
    };
    Some(Rectangle::new((x, y).into(), (width, height).into()))
}

impl BitUiState {
    /// Read the glass behind both panels, if a round is due.
    ///
    /// Called with the frame still bound, like the window-edge sampling
    /// beside it. Returns whether anything was read, because a read-back
    /// leaves the GL context without a drawing surface and the caller has to
    /// bind one again before the swap (see `backend::nested`).
    pub fn read_panel_backdrops<R>(
        &mut self,
        renderer: &mut R,
        framebuffer: &R::Framebuffer<'_>,
        output: &Output,
        origin: FrameOrigin,
    ) -> bool
    where
        R: Renderer + ExportMem,
    {
        if !self.config.appearance.panels || !self.config.appearance.panel_glass {
            return false;
        }
        // This screen's own strip, and this screen's own timer.
        let name = output.name();
        let Some(index) = self
            .panels
            .strips
            .iter()
            .position(|strip| strip.output == name)
        else {
            return false;
        };
        let now = Instant::now();
        if self.panels.strips[index]
            .last_backdrop
            .is_some_and(|last| now.saturating_duration_since(last) < INTERVAL)
        {
            return false;
        }
        self.panels.strips[index].last_backdrop = Some(now);

        let scale = output.current_scale().fractional_scale();
        let frame = output
            .current_mode()
            .map(|mode| mode.size)
            .unwrap_or_default();
        let frame = Size::<i32, Physical>::from((frame.w, frame.h));
        let Some(output_geometry) = self.space.output_geometry(output) else {
            return false;
        };

        let to_physical = |rect: Rectangle<i32, Logical>| {
            let local = Rectangle::new(rect.loc - output_geometry.loc, rect.size);
            local.to_physical_precise_round(scale)
        };

        let bar_rect = self.panels.strips[index].bar_rect;
        let bar = (!bar_rect.is_empty()).then(|| to_physical(bar_rect));
        let dock = self.panels.strips[index].dock_rect.map(to_physical);

        let mut read_any = false;
        for (region, from_above, bar_not_dock) in [
            (bar, false, true),
            (dock, true, false),
        ] {
            let Some(region) = region else { continue };
            let Some(source) = source_for(frame, region, from_above, origin) else {
                continue;
            };
            let Ok(mapping) = renderer.copy_framebuffer(framebuffer, source, Fourcc::Argb8888)
            else {
                continue;
            };
            read_any = true;
            let Ok(bytes) = renderer.map_texture(&mapping) else {
                continue;
            };
            let backdrop = Backdrop::from_region(
                bytes,
                source.size.w,
                source.size.h,
                origin == FrameOrigin::BottomLeft,
            );
            if backdrop.is_none() {
                continue;
            }
            if bar_not_dock {
                self.panels.strips[index].bar_backdrop = backdrop;
            } else {
                self.panels.strips[index].dock_backdrop = backdrop;
            }
        }

        if read_any {
            // The panels' appearance keys carry this, so the next refresh
            // repaints them with the new glass and no other frame does.
            self.panels.backdrop_generation = self.panels.backdrop_generation.wrapping_add(1);
        }
        read_any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Size<i32, Physical> {
        Size::from((1920, 1080))
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn the_bar_reads_the_band_below_itself() {
        let source = source_for(frame(), rect(0, 0, 1920, 28), false, FrameOrigin::TopLeft).unwrap();
        assert_eq!(source.loc.y, 28, "that is the bar's own pixels, not what is under it");
        assert_eq!(source.size, (1920, 28).into());
    }

    #[test]
    fn the_dock_reads_the_band_above_itself() {
        let dock = rect(800, 1000, 320, 60);
        let source = source_for(frame(), dock, true, FrameOrigin::TopLeft).unwrap();
        assert_eq!(source.loc.y, 940);
        assert_eq!(source.loc.x, 800);
    }

    #[test]
    fn a_window_surface_is_read_the_other_way_up() {
        let top = source_for(frame(), rect(0, 0, 1920, 28), false, FrameOrigin::BottomLeft).unwrap();
        // The band at y=28..56 from the top is y=1024..1052 from the bottom.
        assert_eq!(top.loc.y, 1080 - 28 - 28);
    }

    #[test]
    fn a_band_is_never_read_off_the_edge_of_the_frame() {
        // A Dock right at the bottom, and a bar on a frame barely taller
        // than itself: neither may ask for pixels that are not there.
        for origin in [FrameOrigin::TopLeft, FrameOrigin::BottomLeft] {
            let source = source_for(frame(), rect(0, 1020, 1920, 60), true, origin).unwrap();
            assert!(source.loc.y >= 0);
            assert!(source.loc.y + source.size.h <= frame().h);
            let source = source_for(Size::from((100, 20)), rect(0, 0, 100, 20), false, origin);
            assert!(source.is_none_or(|s| s.loc.y >= 0 && s.loc.y + s.size.h <= 20));
        }
    }

    #[test]
    fn an_empty_panel_has_nothing_to_read() {
        assert!(source_for(frame(), rect(0, 0, 0, 0), false, FrameOrigin::TopLeft).is_none());
    }
}
