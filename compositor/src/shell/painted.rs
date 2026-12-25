//! Surfaces the compositor paints itself, and when it repaints them.
//!
//! BitUI draws two things that are not client surfaces: the titlebar on every
//! window, and the force-kill confirmation dialog. Both are painted on the CPU
//! into a Smithay [`MemoryRenderBuffer`], which uploads the pixels to the GPU
//! once and then keeps the texture until they change.
//!
//! "Until they change" is the whole point of this module, and it is a memory
//! and performance decision both (ARCHITECTURE.md §11). A titlebar changes
//! when the window is focused, resized, renamed, or a control is hovered or
//! pressed — a handful of times a second at worst, against sixty frames.
//! [`Painted`] therefore keys each buffer on a value that describes everything
//! the painter looks at: equal keys mean identical pixels, so the repaint and
//! the upload are both skipped, and an idle desktop uploads nothing at all.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::{ImportMem, Renderer};
use smithay::utils::{Physical, Point, Rectangle, Size, Transform};

use crate::shell::draw::canvas::Canvas;

/// A CPU-painted surface, repainted only when its key changes.
///
/// `K` describes the appearance: see the module documentation. It must capture
/// *everything* the paint routine reads, or a stale buffer will be shown.
#[derive(Debug)]
pub struct Painted<K> {
    buffer: MemoryRenderBuffer,
    size: Size<i32, smithay::utils::Buffer>,
    painted: Option<K>,
}

impl<K: PartialEq + Clone> Default for Painted<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: PartialEq + Clone> Painted<K> {
    pub fn new() -> Self {
        Self {
            // Argb8888 with premultiplied alpha, which is what `Canvas` writes
            // and what every Wayland renderer expects.
            buffer: MemoryRenderBuffer::new(
                Fourcc::Argb8888,
                (0, 0),
                1,
                Transform::Normal,
                None,
            ),
            size: Size::from((0, 0)),
            painted: None,
        }
    }

    /// What the buffer currently holds a painting of, or `None` when nothing
    /// has been painted into it yet.
    pub fn key(&self) -> Option<&K> {
        self.painted.as_ref()
    }

    /// Forget what was painted, so the next [`Self::ensure`] repaints even
    /// though its key has not changed.
    ///
    /// For a change the key cannot see: the palette is not part of it (every
    /// surface would carry a copy of the whole thing), so switching between
    /// light and dark has to say so here.
    pub fn invalidate(&mut self) {
        self.painted = None;
    }

    /// Repaint if `key` differs from what is already in the buffer, or if the
    /// size changed. Returns `true` when a repaint actually happened, which is
    /// what the tests assert on.
    pub fn ensure<F>(&mut self, width: i32, height: i32, key: &K, paint: F) -> bool
    where
        F: FnOnce(&mut Canvas<'_>),
    {
        if width <= 0 || height <= 0 {
            return false;
        }
        let size = Size::from((width, height));
        if self.size == size && self.painted.as_ref() == Some(key) {
            return false;
        }

        let resized = self.size != size;
        {
            let mut context = self.buffer.render();
            if resized {
                context.resize(size);
            }
            // The closure cannot fail: `Canvas::new` is the only fallible step
            // and the size was just set, so a `None` there would be a bug in
            // this module rather than a runtime condition.
            let _ = context.draw(|data| {
                if let Some(mut canvas) = Canvas::new(data, width, height) {
                    paint(&mut canvas);
                }
                // The whole surface is repainted, so the whole surface is
                // damaged. Partial damage would only pay off for something
                // that redraws often, and nothing BitUI paints does.
                Ok::<_, std::convert::Infallible>(vec![Rectangle::from_size(size)])
            });
        }

        self.size = size;
        self.painted = Some(key.clone());
        true
    }

    /// The size currently painted. Only the tests read it back.
    #[cfg(test)]
    pub fn size(&self) -> Size<i32, smithay::utils::Buffer> {
        self.size
    }

    /// Has anything been painted yet?
    pub fn is_painted(&self) -> bool {
        self.painted.is_some()
    }

    /// A render element for this surface at `location`, in physical pixels.
    ///
    /// Returns `None` before the first paint, and if the texture upload fails
    /// — a frame without a titlebar is far better than a crashed compositor.
    pub fn element<R>(
        &self,
        renderer: &mut R,
        location: Point<f64, Physical>,
    ) -> Option<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        if !self.is_painted() {
            return None;
        }
        // An upload that fails is not logged: it would fill the log at sixty
        // frames a second, and the symptom — a window without its titlebar —
        // is already visible. A frame missing a titlebar is far better than a
        // crashed compositor.
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location,
            &self.buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        )
        .ok()
    }

    /// A render element for one part of this surface, drawn at `size`.
    ///
    /// `src` is the region of the buffer to read, in the buffer's own
    /// pixels; `size` is how big to draw it. The two need not match: this is
    /// what lets a nine-slice stretch a single row of the shadow atlas
    /// across the whole top edge of a window. See [`crate::shell::shadow`].
    pub fn piece<R>(
        &self,
        renderer: &mut R,
        location: Point<f64, Physical>,
        src: Rectangle<i32, smithay::utils::Logical>,
        size: Size<i32, smithay::utils::Logical>,
        alpha: f32,
    ) -> Option<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        if !self.is_painted() || size.w <= 0 || size.h <= 0 || alpha <= 0.0 {
            return None;
        }
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location,
            &self.buffer,
            Some(alpha),
            Some(src.to_f64()),
            Some(size),
            Kind::Unspecified,
        )
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::draw::canvas::Rgba;

    #[test]
    fn the_first_paint_happens_and_an_identical_second_one_does_not() {
        let mut painted: Painted<u32> = Painted::new();
        assert!(painted.ensure(10, 10, &1, |canvas| canvas.clear()));
        assert!(
            !painted.ensure(10, 10, &1, |_| panic!("must not repaint")),
            "an unchanged key repainted"
        );
    }

    #[test]
    fn a_changed_key_repaints() {
        let mut painted: Painted<u32> = Painted::new();
        painted.ensure(10, 10, &1, |canvas| canvas.clear());
        assert!(painted.ensure(10, 10, &2, |canvas| canvas.clear()));
    }

    #[test]
    fn a_changed_size_repaints_even_with_the_same_key() {
        let mut painted: Painted<u32> = Painted::new();
        painted.ensure(10, 10, &1, |canvas| canvas.clear());
        assert!(painted.ensure(20, 10, &1, |canvas| canvas.clear()));
        assert_eq!(painted.size(), Size::from((20, 10)));
    }

    #[test]
    fn a_zero_size_is_refused_rather_than_painted() {
        let mut painted: Painted<u32> = Painted::new();
        assert!(!painted.ensure(0, 10, &1, |_| panic!("must not paint")));
        assert!(!painted.ensure(10, -1, &1, |_| panic!("must not paint")));
        assert!(!painted.is_painted());
    }

    #[test]
    fn the_painter_gets_a_canvas_of_the_size_requested() {
        let mut painted: Painted<u32> = Painted::new();
        let mut seen = None;
        painted.ensure(37, 11, &1, |canvas| {
            seen = Some((canvas.width(), canvas.height()));
            canvas.fill_rect(
                Rectangle::from_size(Size::from((37, 11))),
                Rgba::grey(1.0),
            );
        });
        assert_eq!(seen, Some((37, 11)));
    }

    #[test]
    fn nothing_is_rendered_before_the_first_paint() {
        let painted: Painted<u32> = Painted::new();
        assert!(!painted.is_painted());
        assert_eq!(painted.size(), Size::from((0, 0)));
    }
}
