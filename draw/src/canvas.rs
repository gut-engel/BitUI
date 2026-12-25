//! A small software canvas, for the surfaces BitUI draws itself.
//!
//! The titlebar and the force-kill dialog are painted on the CPU into a
//! `MemoryRenderBuffer`, which Smithay uploads once and then leaves on the GPU
//! until the pixels actually change. That is the cheapest possible way to draw
//! something that is static most of the time: no shader, no per-frame upload,
//! and the whole thing is testable without a GPU — which is why it is here as
//! plain arithmetic rather than as GLES calls.
//!
//! # Pixel format
//!
//! `Fourcc::Argb8888` is a little-endian 32-bit word `0xAARRGGBB`, so the
//! bytes in memory are **B, G, R, A** — and, as everywhere in Wayland, the
//! colour channels are **premultiplied** by alpha. [`Canvas`] takes
//! straight-alpha [`Rgba`] values and premultiplies on the way in, because
//! getting that backwards produces dark fringes around every rounded corner.

use smithay::utils::{Logical, Point, Rectangle, Size};

/// A straight-alpha colour, each channel in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Opaque grey.
    pub const fn grey(v: f32) -> Self {
        Self::new(v, v, v, 1.0)
    }

    /// Mix towards white. `amount` of 1.0 is white.
    /// A colour from its 8-bit sRGB hex value, the way a design spec writes
    /// one: `Rgba::hex(0xFF5F57)`.
    ///
    /// The channels are used as-is rather than converted out of sRGB, because
    /// the surfaces these are blended onto are themselves sRGB and the GPU
    /// composites them in that space. Converting here would make every colour
    /// land somewhere other than the value it was specified as.
    pub const fn hex(value: u32) -> Self {
        Self {
            r: ((value >> 16) & 0xFF) as f32 / 255.0,
            g: ((value >> 8) & 0xFF) as f32 / 255.0,
            b: (value & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    /// The same, with an explicit alpha.
    pub const fn hexa(value: u32, a: f32) -> Self {
        Self {
            a,
            ..Self::hex(value)
        }
    }

    /// The same colour at a different opacity.
    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            a: a.clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn lighten(self, amount: f32) -> Self {
        self.mix(Rgba::new(1.0, 1.0, 1.0, self.a), amount)
    }

    /// Mix towards black.
    pub fn darken(self, amount: f32) -> Self {
        self.mix(Rgba::new(0.0, 0.0, 0.0, self.a), amount)
    }

    /// Linear interpolation towards `other`, alpha included.
    pub fn mix(self, other: Rgba, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

}

/// Bytes per pixel in `Argb8888`.
pub const BYTES_PER_PIXEL: usize = 4;

/// A mutable view over an `Argb8888` pixel buffer.
#[derive(Debug)]
pub struct Canvas<'a> {
    data: &'a mut [u8],
    width: i32,
    height: i32,
    /// Added to the y of everything drawn. An animation that slides a shape
    /// in and out of its own buffer is one number here rather than an offset
    /// threaded through every coordinate in a paint routine — and the buffer
    /// edge does the clipping for free.
    shift_y: i32,
    /// Multiplies the alpha of everything drawn, for fading a whole surface
    /// in without repainting it a second way.
    alpha: f32,
}

impl<'a> Canvas<'a> {
    /// Wrap a buffer. Returns `None` if the buffer is too small for the size
    /// claimed, rather than risking a panic deep inside a paint routine.
    pub fn new(data: &'a mut [u8], width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let needed = width as usize * height as usize * BYTES_PER_PIXEL;
        if data.len() < needed {
            return None;
        }
        Some(Self {
            data,
            width,
            height,
            shift_y: 0,
            alpha: 1.0,
        })
    }

    /// Draw everything after this `dy` pixels further down, clipped by the
    /// buffer as usual.
    pub fn shift_down(&mut self, dy: i32) {
        self.shift_y = dy;
    }

    /// Fade everything drawn after this. Compounds with the coverage each
    /// shape works out for its own edges.
    pub fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Every pixel fully transparent.
    pub fn clear(&mut self) {
        let used = self.width as usize * self.height as usize * BYTES_PER_PIXEL;
        self.data[..used].fill(0);
    }

    /// Read a pixel back as straight alpha.
    ///
    /// Only the tests need this — the paint routines write and never read —
    /// and the tests need it a great deal: asserting on the pixels is what
    /// makes "RED is the leftmost control" a check rather than a claim.
    #[cfg(any(test, feature = "testing"))]
    pub fn pixel(&self, x: i32, y: i32) -> Option<Rgba> {
        let offset = self.offset(x, y)?;
        let b = self.data[offset] as f32 / 255.0;
        let g = self.data[offset + 1] as f32 / 255.0;
        let r = self.data[offset + 2] as f32 / 255.0;
        let a = self.data[offset + 3] as f32 / 255.0;
        if a <= f32::EPSILON {
            return Some(Rgba::new(0.0, 0.0, 0.0, 0.0));
        }
        Some(Rgba::new(r / a, g / a, b / a, a))
    }

    fn offset(&self, x: i32, y: i32) -> Option<usize> {
        let y = y + self.shift_y;
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        Some((y as usize * self.width as usize + x as usize) * BYTES_PER_PIXEL)
    }

    /// Source-over blend of one pixel. Out-of-bounds coordinates are dropped,
    /// so paint routines can be written without clipping every shape by hand.
    pub fn blend(&mut self, x: i32, y: i32, colour: Rgba) {
        self.blend_with_coverage(x, y, colour, 1.0);
    }

    /// Source-over blend, with the source's alpha scaled by `coverage`. This
    /// is how every edge in BitUI's own drawing is antialiased: a shape works
    /// out how much of each pixel it covers and the canvas does the rest.
    pub fn blend_with_coverage(&mut self, x: i32, y: i32, colour: Rgba, coverage: f32) {
        let coverage = coverage.clamp(0.0, 1.0) * self.alpha;
        let src_a = (colour.a * coverage).clamp(0.0, 1.0);
        if src_a <= 0.0 {
            return;
        }
        let Some(offset) = self.offset(x, y) else {
            return;
        };

        // Premultiplied source over premultiplied destination.
        let src = [
            colour.b.clamp(0.0, 1.0) * src_a,
            colour.g.clamp(0.0, 1.0) * src_a,
            colour.r.clamp(0.0, 1.0) * src_a,
            src_a,
        ];
        let inv = 1.0 - src_a;
        for (channel, value) in src.iter().enumerate() {
            let dst = self.data[offset + channel] as f32 / 255.0;
            let out = value + dst * inv;
            self.data[offset + channel] = (out.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }

    /// Fill an axis-aligned rectangle.
    /// Source-over blend of one already-premultiplied pixel, each channel
    /// 0..=255.
    ///
    /// For blitting a decoded picture, where going back to straight alpha
    /// per pixel and letting [`Self::blend`] premultiply it again costs two
    /// divisions a pixel and loses a little precision each way. A wallpaper
    /// is two million pixels; the round trip is worth avoiding.
    pub fn blend_premultiplied(&mut self, x: i32, y: i32, pixel: [f32; 4]) {
        let fade = self.alpha;
        let src_a = (pixel[3] / 255.0).clamp(0.0, 1.0) * fade;
        if src_a <= 0.0 {
            return;
        }
        let Some(offset) = self.offset(x, y) else {
            return;
        };
        // Opaque and not fading is the common case by far — every pixel of
        // a photograph — and it is a straight copy.
        if src_a >= 1.0 {
            for (channel, value) in pixel.iter().enumerate() {
                self.data[offset + channel] = (value.clamp(0.0, 255.0) + 0.5) as u8;
            }
            return;
        }
        let inv = 1.0 - src_a;
        for (channel, value) in pixel.iter().enumerate() {
            // The source is premultiplied against its own alpha already, so
            // the fade is the only thing left to apply to it.
            let src = (value / 255.0).clamp(0.0, 1.0) * fade;
            let dst = self.data[offset + channel] as f32 / 255.0;
            let out = src + dst * inv;
            self.data[offset + channel] = (out.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }

    pub fn fill_rect(&mut self, rect: Rectangle<i32, Logical>, colour: Rgba) {
        for y in rect.loc.y..rect.loc.y + rect.size.h {
            for x in rect.loc.x..rect.loc.x + rect.size.w {
                self.blend(x, y, colour);
            }
        }
    }


    /// Fill a rounded rectangle with a vertical gradient.
    pub fn rounded_rect_gradient(
        &mut self,
        rect: Rectangle<i32, Logical>,
        radius: i32,
        corners: Corners,
        top: Rgba,
        bottom: Rgba,
    ) {
        let last = (rect.size.h - 1).max(1) as f32;
        let origin_y = rect.loc.y;
        self.rounded_rect_with(rect, radius, corners, |_, y| {
            top.mix(bottom, (y - origin_y) as f32 / last)
        });
    }

    /// Shared body of the rounded-rectangle fills: work out antialiased
    /// coverage per pixel, then ask `colour_at` what to put there.
    /// Fill a squircle: straight edges, continuous corners.
    ///
    /// The shape every application icon on this desktop is cut to. See
    /// [`SQUIRCLE_EXPONENT`] for why it is not simply a rounded rectangle.
    pub fn squircle_with<F>(
        &mut self,
        rect: Rectangle<i32, Logical>,
        radius: i32,
        corners: Corners,
        colour_at: F,
    ) where
        F: Fn(i32, i32) -> Rgba,
    {
        if rect.size.w <= 0 || rect.size.h <= 0 {
            return;
        }
        let radius = radius.clamp(0, rect.size.w.min(rect.size.h) / 2) as f32;
        for y in rect.loc.y..rect.loc.y + rect.size.h {
            for x in rect.loc.x..rect.loc.x + rect.size.w {
                let coverage = if radius <= 0.0 {
                    1.0
                } else {
                    squircle_coverage(rect, radius, corners, x, y)
                };
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour_at(x, y), coverage);
                }
            }
        }
    }

    /// Blend premultiplied BGRA pixels in, cut to a squircle.
    ///
    /// This is how an application's own icon is drawn: masked to the
    /// shape rather than laid on top of a plate drawn in that shape, so
    /// the artwork reaches the edge the way an app icon does.
    #[allow(clippy::too_many_arguments)]
    pub fn blend_rgba_squircle(
        &mut self,
        rect: Rectangle<i32, Logical>,
        radius: i32,
        pixels: &[u8],
        alpha: f32,
    ) {
        let (w, h) = (rect.size.w, rect.size.h);
        if w <= 0 || h <= 0 || pixels.len() < (w * h * 4) as usize {
            return;
        }
        let radius = radius.clamp(0, w.min(h) / 2) as f32;
        for row in 0..h {
            for column in 0..w {
                let (x, y) = (rect.loc.x + column, rect.loc.y + row);
                let coverage = if radius <= 0.0 {
                    1.0
                } else {
                    squircle_coverage(rect, radius, Corners::ALL, x, y)
                };
                if coverage <= 0.0 {
                    continue;
                }
                let pixel = &pixels[((row * w + column) * 4) as usize..][..4];
                // Straight-alpha RGBA, the same as `blend_rgba`: that is
                // what `shell::panel::apps` decodes icons into.
                let a = pixel[3] as f32 / 255.0 * alpha;
                if a <= 0.0 {
                    continue;
                }
                let colour = Rgba::new(
                    pixel[0] as f32 / 255.0,
                    pixel[1] as f32 / 255.0,
                    pixel[2] as f32 / 255.0,
                    a,
                );
                self.blend_with_coverage(x, y, colour, coverage);
            }
        }
    }

    pub fn rounded_rect_with<F>(
        &mut self,
        rect: Rectangle<i32, Logical>,
        radius: i32,
        corners: Corners,
        colour_at: F,
    ) where
        F: Fn(i32, i32) -> Rgba,
    {
        if rect.size.w <= 0 || rect.size.h <= 0 {
            return;
        }
        let radius = radius.clamp(0, rect.size.w.min(rect.size.h) / 2) as f32;

        for y in rect.loc.y..rect.loc.y + rect.size.h {
            for x in rect.loc.x..rect.loc.x + rect.size.w {
                let coverage = if radius <= 0.0 {
                    1.0
                } else {
                    corner_coverage(rect, radius, corners, x, y)
                };
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour_at(x, y), coverage);
                }
            }
        }
    }

    /// An antialiased outline just inside a rounded rectangle, `thickness`
    /// pixels wide. The border around the force-kill dialog's sheet.
    pub fn rounded_rect_stroke(
        &mut self,
        rect: Rectangle<i32, Logical>,
        radius: i32,
        corners: Corners,
        thickness: f32,
        colour: Rgba,
    ) {
        if rect.size.w <= 0 || rect.size.h <= 0 || thickness <= 0.0 {
            return;
        }
        let radius = radius.clamp(0, rect.size.w.min(rect.size.h) / 2) as f32;
        let inset = thickness.ceil() as i32;
        let inner = Rectangle::new(
            Point::from((rect.loc.x + inset, rect.loc.y + inset)),
            Size::from((
                (rect.size.w - 2 * inset).max(0),
                (rect.size.h - 2 * inset).max(0),
            )),
        );
        let inner_radius = (radius - thickness).max(0.0);

        for y in rect.loc.y..rect.loc.y + rect.size.h {
            for x in rect.loc.x..rect.loc.x + rect.size.w {
                let outside = if radius <= 0.0 {
                    1.0
                } else {
                    corner_coverage(rect, radius, corners, x, y)
                };
                let empty_inside = inner.size.w <= 0
                    || inner.size.h <= 0
                    || !inner.contains(Point::from((x, y)));
                let inside = if empty_inside {
                    0.0
                } else if inner_radius <= 0.0 {
                    1.0
                } else {
                    corner_coverage(inner, inner_radius, corners, x, y)
                };
                let coverage = (outside - inside).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour, coverage);
                }
            }
        }
    }

    /// An antialiased filled circle in one flat colour. The modern
    /// traffic-light controls are matte, so this is what draws them.
    /// Outline a squircle. The stroked twin of [`Self::squircle_with`],
    /// so an outline and a fill of the same shape agree at the corners.
    pub fn squircle_stroke(
        &mut self,
        rect: Rectangle<i32, Logical>,
        radius: i32,
        corners: Corners,
        thickness: f32,
        colour: Rgba,
    ) {
        if rect.size.w <= 0 || rect.size.h <= 0 || thickness <= 0.0 {
            return;
        }
        let radius = radius.clamp(0, rect.size.w.min(rect.size.h) / 2) as f32;
        let inset = thickness.ceil() as i32;
        let inner = Rectangle::new(
            Point::from((rect.loc.x + inset, rect.loc.y + inset)),
            Size::from((
                (rect.size.w - 2 * inset).max(0),
                (rect.size.h - 2 * inset).max(0),
            )),
        );
        let inner_radius = (radius - thickness).max(0.0);

        for y in rect.loc.y..rect.loc.y + rect.size.h {
            for x in rect.loc.x..rect.loc.x + rect.size.w {
                let outside = if radius <= 0.0 {
                    1.0
                } else {
                    squircle_coverage(rect, radius, corners, x, y)
                };
                let empty_inside = inner.size.w <= 0
                    || inner.size.h <= 0
                    || !inner.contains(Point::from((x, y)));
                let inside = if empty_inside {
                    0.0
                } else if inner_radius <= 0.0 {
                    1.0
                } else {
                    squircle_coverage(inner, inner_radius, corners, x, y)
                };
                let coverage = (outside - inside).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour, coverage);
                }
            }
        }
    }

    /// An antialiased filled circle in one flat colour. The modern
    /// traffic-light controls are matte, so this is what draws them.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, colour: Rgba) {
        self.circle_with(cx, cy, radius, |_| colour);
    }

    /// An antialiased filled triangle.
    ///
    /// The zoom control's two outward-pointing arrowheads are these. Coverage
    /// comes from the distance to the nearest edge, which gives a one-pixel
    /// antialiased band in the same style as every other shape here.
    /// Fill an arbitrary closed polygon, antialiased.
    ///
    /// Supersampled rather than analytic: for each pixel the polygon is
    /// sampled on a 4×4 grid and the hits become coverage. That is 16 crossing
    /// tests per pixel, which would be far too slow per frame — and is never
    /// done per frame. The one polygon BitUI fills is the pointer, painted
    /// once into a cached buffer.
    ///
    /// Uses the even-odd rule, so a shape that crosses itself has holes where
    /// it overlaps, which is what makes a self-intersecting polygon obvious
    /// rather than silently filled.
    pub fn fill_polygon(&mut self, points: &[(f32, f32)], colour: Rgba) {
        if points.len() < 3 {
            return;
        }

        let min_x = points.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let max_x = points.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
        let min_y = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let max_y = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);

        let x0 = (min_x.floor() as i32).max(0);
        let x1 = (max_x.ceil() as i32).min(self.width - 1);
        let y0 = (min_y.floor() as i32).max(0);
        let y1 = (max_y.ceil() as i32).min(self.height - 1);

        const SAMPLES: i32 = 4;
        let step = 1.0 / SAMPLES as f32;
        let total = (SAMPLES * SAMPLES) as f32;

        for y in y0..=y1 {
            for x in x0..=x1 {
                let mut inside = 0;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let px = x as f32 + (sx as f32 + 0.5) * step;
                        let py = y as f32 + (sy as f32 + 0.5) * step;
                        if point_in_polygon(points, px, py) {
                            inside += 1;
                        }
                    }
                }
                if inside > 0 {
                    self.blend_with_coverage(x, y, colour, inside as f32 / total);
                }
            }
        }
    }

    pub fn fill_triangle(
        &mut self,
        a: (f32, f32),
        b: (f32, f32),
        c: (f32, f32),
        colour: Rgba,
    ) {
        let min_x = (a.0.min(b.0).min(c.0) - 1.0).floor() as i32;
        let max_x = (a.0.max(b.0).max(c.0) + 1.0).ceil() as i32;
        let min_y = (a.1.min(b.1).min(c.1) - 1.0).floor() as i32;
        let max_y = (a.1.max(b.1).max(c.1) + 1.0).ceil() as i32;

        // Orient the edges consistently so "inside" is the positive side of
        // all three, whichever way round the points were given.
        let area = edge(a, b, c);
        if area.abs() < f32::EPSILON {
            return;
        }
        let sign = area.signum();

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let p = (x as f32 + 0.5, y as f32 + 0.5);
                // Signed distance to each edge, in pixels.
                let distances = [
                    signed_distance(p, a, b, sign),
                    signed_distance(p, b, c, sign),
                    signed_distance(p, c, a, sign),
                ];
                let nearest = distances.iter().copied().fold(f32::INFINITY, f32::min);
                let coverage = (nearest + 0.5).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour, coverage);
                }
            }
        }
    }

    fn circle_with<F>(&mut self, cx: f32, cy: f32, radius: f32, colour_at: F)
    where
        F: Fn(i32) -> Rgba,
    {
        if radius <= 0.0 {
            return;
        }
        let min_x = (cx - radius - 1.0).floor() as i32;
        let max_x = (cx + radius + 1.0).ceil() as i32;
        let min_y = (cy - radius - 1.0).floor() as i32;
        let max_y = (cy + radius + 1.0).ceil() as i32;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let coverage = disc_coverage(cx, cy, radius, x, y);
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour_at(y), coverage);
                }
            }
        }
    }

    /// A ring, drawn only for part of the way round: from `start` radians
    /// clockwise through `sweep` radians, with zero at twelve o'clock.
    ///
    /// Clockwise from the top because that is how a thing that is filling up
    /// reads — a progress ring, a timer — and because the one place BitUI
    /// uses it is RED filling as it is held down.
    // A geometric primitive: every argument is an independent scalar of the
    // shape, and bundling them into a struct would only move the argument
    // list to the call site. Same judgement as the two painters in
    // `shell/panel` that carry this allow.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_arc(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        start: f32,
        sweep: f32,
        thickness: f32,
        colour: Rgba,
    ) {
        if sweep <= 0.0 || radius <= 0.0 {
            return;
        }
        let sweep = sweep.min(std::f32::consts::TAU);
        let half = thickness / 2.0;
        let outer = radius + half + 1.0;
        let (x0, x1) = ((cx - outer).floor() as i32, (cx + outer).ceil() as i32);
        let (y0, y1) = ((cy - outer).floor() as i32, (cy + outer).ceil() as i32);

        for y in y0..=y1 {
            for x in x0..=x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let distance = (dx * dx + dy * dy).sqrt();
                // How much of this pixel the ring covers, across its width.
                let coverage = (half + 0.5 - (distance - radius).abs()).clamp(0.0, 1.0);
                if coverage <= 0.0 {
                    continue;
                }
                // Clockwise from twelve: x is the sine, and y is negated
                // because the canvas grows downwards.
                let angle = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
                let travelled = (angle - start).rem_euclid(std::f32::consts::TAU);
                if travelled > sweep {
                    // Feather the leading end over one pixel of arc, so a
                    // ring that is part way round does not have a hard step
                    // on it.
                    let overshoot = (travelled - sweep) * radius;
                    if overshoot > 1.0 {
                        continue;
                    }
                    self.blend_with_coverage(x, y, colour, coverage * (1.0 - overshoot));
                    continue;
                }
                self.blend_with_coverage(x, y, colour, coverage);
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, colour: Rgba) {
        if radius <= 0.0 || thickness <= 0.0 {
            return;
        }
        let inner = (radius - thickness).max(0.0);
        let min_x = (cx - radius - 1.0).floor() as i32;
        let max_x = (cx + radius + 1.0).ceil() as i32;
        let min_y = (cy - radius - 1.0).floor() as i32;
        let max_y = (cy + radius + 1.0).ceil() as i32;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let outside = disc_coverage(cx, cy, radius, x, y);
                let inside = disc_coverage(cx, cy, inner, x, y);
                let coverage = (outside - inside).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour, coverage);
                }
            }
        }
    }

    /// An antialiased line of `thickness` pixels between two points. The
    /// glyphs on the controls are built from these.
    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        colour: Rgba,
    ) {
        let half = (thickness / 2.0).max(0.25);
        let min_x = (x0.min(x1) - half - 1.0).floor() as i32;
        let max_x = (x0.max(x1) + half + 1.0).ceil() as i32;
        let min_y = (y0.min(y1) - half - 1.0).floor() as i32;
        let max_y = (y0.max(y1) + half + 1.0).ceil() as i32;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let distance =
                    distance_to_segment(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1);
                let coverage = (half + 0.5 - distance).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend_with_coverage(x, y, colour, coverage);
                }
            }
        }
    }

    /// Blend an 8-bit coverage mask — what a glyph rasteriser produces — at
    /// `(x, y)`, in `colour`.
    /// Composite a straight-alpha RGBA image at `(x, y)`.
    ///
    /// This is how an application's own icon gets onto a BitUI surface: it
    /// is decoded elsewhere (`shell::panel::apps`) and arrives as plain
    /// pixels, so the only thing to do here is blend them. `alpha` scales
    /// the whole image, which is what the launcher's fade uses.
    pub fn blend_rgba(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        pixels: &[u8],
        alpha: f32,
    ) {
        if width <= 0 || height <= 0 || alpha <= 0.0 {
            return;
        }
        if pixels.len() < (width * height * 4) as usize {
            return;
        }
        for row in 0..height {
            for column in 0..width {
                let pixel = &pixels[((row * width + column) * 4) as usize..][..4];
                let a = pixel[3] as f32 / 255.0 * alpha;
                if a <= 0.0 {
                    continue;
                }
                let colour = Rgba::new(
                    pixel[0] as f32 / 255.0,
                    pixel[1] as f32 / 255.0,
                    pixel[2] as f32 / 255.0,
                    a,
                );
                self.blend(x + column, y + row, colour);
            }
        }
    }

    pub fn blend_mask(
        &mut self,
        x: i32,
        y: i32,
        mask: &[u8],
        mask_width: usize,
        mask_height: usize,
        colour: Rgba,
    ) {
        for row in 0..mask_height {
            for column in 0..mask_width {
                let coverage = mask[row * mask_width + column] as f32 / 255.0;
                if coverage > 0.0 {
                    self.blend_with_coverage(
                        x + column as i32,
                        y + row as i32,
                        colour,
                        coverage,
                    );
                }
            }
        }
    }
}

/// Which corners of a rounded rectangle are actually rounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corners {
    pub top_left: bool,
    pub top_right: bool,
    pub bottom_left: bool,
    pub bottom_right: bool,
}

impl Corners {
    pub const ALL: Corners = Corners {
        top_left: true,
        top_right: true,
        bottom_left: true,
        bottom_right: true,
    };

    /// Only the top two, for a band drawn across the top of a shape
    /// that must follow its corners and end square where it meets the
    /// rest of it.
    pub const TOP: Corners = Corners {
        top_left: true,
        top_right: true,
        bottom_left: false,
        bottom_right: false,
    };
}

/// How much of pixel `(x, y)` is inside a disc. A signed-distance band one
/// pixel wide, which is enough antialiasing for shapes this small and costs
/// one square root.
fn disc_coverage(cx: f32, cy: f32, radius: f32, x: i32, y: i32) -> f32 {
    if radius <= 0.0 {
        return 0.0;
    }
    let dx = x as f32 + 0.5 - cx;
    let dy = y as f32 + 0.5 - cy;
    let distance = (dx * dx + dy * dy).sqrt();
    (radius - distance + 0.5).clamp(0.0, 1.0)
}

/// Coverage for a pixel of a rounded rectangle: 1.0 away from the rounded
/// corners, and the matching disc's coverage inside one.
/// How square a squircle's corner is.
///
/// A rounded rectangle turns its corner on a circular arc, which meets the
/// straight edge at a sudden change of curvature. The eye reads that join
/// as a flat spot, which is why a plain rounded square never quite looks
/// like an application icon however carefully the radius is chosen.
///
/// A superellipse — `|x|^n + |y|^n = 1` — has no such join: the curvature
/// eases in, so the corner flows out of the edge instead of starting at
/// it. Apple calls the result a continuous corner. The exponent sets how
/// square it is: 2 is exactly a circle, and the squircle used for icons
/// sits around 5.
pub const SQUIRCLE_EXPONENT: f32 = 5.0;

/// Coverage of one squircle corner, antialiased.
///
/// The straight edges are left straight — only the corners differ from a
/// rounded rectangle — so this is a drop-in replacement for
/// [`corner_coverage`] and nothing else about the shape changes.
fn squircle_coverage(
    rect: Rectangle<i32, Logical>,
    radius: f32,
    corners: Corners,
    x: i32,
    y: i32,
) -> f32 {
    let left = rect.loc.x as f32;
    let top = rect.loc.y as f32;
    let right = (rect.loc.x + rect.size.w) as f32;
    let bottom = (rect.loc.y + rect.size.h) as f32;
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;

    let in_left = px < left + radius;
    let in_right = px > right - radius;
    let in_top = py < top + radius;
    let in_bottom = py > bottom - radius;

    let centre = match (in_left, in_right, in_top, in_bottom) {
        (true, _, true, _) if corners.top_left => Some((left + radius, top + radius)),
        (_, true, true, _) if corners.top_right => Some((right - radius, top + radius)),
        (true, _, _, true) if corners.bottom_left => Some((left + radius, bottom - radius)),
        (_, true, _, true) if corners.bottom_right => Some((right - radius, bottom - radius)),
        _ => None,
    };

    let Some((cx, cy)) = centre else {
        return 1.0;
    };
    if radius <= 0.0 {
        return 1.0;
    }

    // Normalised distance from the corner's centre, measured in the
    // superellipse's own metric: 1.0 exactly on the curve.
    let dx = ((px - cx) / radius).abs();
    let dy = ((py - cy) / radius).abs();
    let n = SQUIRCLE_EXPONENT;
    let reach = (dx.powf(n) + dy.powf(n)).powf(1.0 / n);

    // Turn that back into pixels so the edge is softened by the same half
    // pixel as every other shape here. The gradient of the metric is
    // roughly one radius per unit, which is exact on the axes and close
    // enough everywhere else for a one-pixel feather.
    let distance = (reach - 1.0) * radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

fn corner_coverage(
    rect: Rectangle<i32, Logical>,
    radius: f32,
    corners: Corners,
    x: i32,
    y: i32,
) -> f32 {
    let left = rect.loc.x as f32;
    let top = rect.loc.y as f32;
    let right = (rect.loc.x + rect.size.w) as f32;
    let bottom = (rect.loc.y + rect.size.h) as f32;
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;

    let in_left = px < left + radius;
    let in_right = px > right - radius;
    let in_top = py < top + radius;
    let in_bottom = py > bottom - radius;

    let centre = match (in_left, in_right, in_top, in_bottom) {
        (true, _, true, _) if corners.top_left => Some((left + radius, top + radius)),
        (_, true, true, _) if corners.top_right => Some((right - radius, top + radius)),
        (true, _, _, true) if corners.bottom_left => Some((left + radius, bottom - radius)),
        (_, true, _, true) if corners.bottom_right => Some((right - radius, bottom - radius)),
        _ => None,
    };

    match centre {
        None => 1.0,
        Some((cx, cy)) => {
            let dx = px - cx;
            let dy = py - cy;
            let distance = (dx * dx + dy * dy).sqrt();
            (radius - distance + 0.5).clamp(0.0, 1.0)
        }
    }
}

/// Twice the signed area of the triangle `(a, b, c)`; positive for one
/// winding order and negative for the other.
fn edge(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Perpendicular distance from `p` to the line through `a` and `b`, positive
/// on the side `sign` selects.
fn signed_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32), sign: f32) -> f32 {
    let length = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    if length < f32::EPSILON {
        return f32::NEG_INFINITY;
    }
    edge(a, b, p) * sign / length
}

/// Distance from a point to a line segment.
fn distance_to_segment(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= f32::EPSILON {
        return ((px - x0).powi(2) + (py - y0).powi(2)).sqrt();
    }
    let t = (((px - x0) * dx + (py - y0) * dy) / length_squared).clamp(0.0, 1.0);
    let nearest_x = x0 + t * dx;
    let nearest_y = y0 + t * dy;
    ((px - nearest_x).powi(2) + (py - nearest_y).powi(2)).sqrt()
}

/// Write a painted buffer out as a PPM, for looking at with your own eyes.
///
/// Tests assert on pixels, which catches regressions but does not tell anyone
/// whether the result looks *right*. Setting `BITUI_REFERENCE_IMAGES=<dir>`
/// while running the tests drops the painted surfaces there as images, so the
/// design can be reviewed without driving the whole compositor.
#[cfg(any(test, feature = "testing"))]
pub fn dump_reference_image(name: &str, data: &[u8], width: i32, height: i32) {
    let Ok(dir) = std::env::var("BITUI_REFERENCE_IMAGES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }

    // Composited over a mid grey, so anything transparent reads as such.
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    for pixel in data.as_chunks::<4>().0 {
        let (b, g, r, a) = (pixel[0], pixel[1], pixel[2], pixel[3]);
        // The buffer is premultiplied, so the source adds straight on.
        let over = |channel: u8| (channel as u32 + 0x50 * (255 - a as u32) / 255).min(255) as u8;
        out.extend_from_slice(&[over(r), over(g), over(b)]);
    }
    let _ = std::fs::write(dir.join(format!("{name}.ppm")), out);
}

/// Even-odd crossing test: is this point inside the polygon?
fn point_in_polygon(points: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if (yi > y) != (yj > y) {
            let crossing = xi + (y - yi) / (yj - yi) * (xj - xi);
            if x < crossing {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Round a polygon's corners, replacing each vertex with a small arc.
///
/// `radii` gives one radius per vertex, so a shape can keep a sharp point
/// where it needs one and soften everywhere else. Each radius is capped at
/// what the two adjacent edges can give up, so no amount of rounding can turn
/// the shape inside out.
pub fn round_corners(points: &[(f32, f32)], radii: &[f32]) -> Vec<(f32, f32)> {
    /// Points per arc. Eight is already smooth at pointer sizes, and the
    /// result is rasterised once into a cached buffer.
    const ARC_STEPS: usize = 8;

    let count = points.len();
    if count < 3 {
        return points.to_vec();
    }

    let mut rounded = Vec::with_capacity(count * (ARC_STEPS + 1));
    for i in 0..count {
        let previous = points[(i + count - 1) % count];
        let corner = points[i];
        let next = points[(i + 1) % count];

        let to_previous = (previous.0 - corner.0, previous.1 - corner.1);
        let to_next = (next.0 - corner.0, next.1 - corner.1);
        let length = |v: (f32, f32)| (v.0 * v.0 + v.1 * v.1).sqrt();
        let (back, forward) = (length(to_previous), length(to_next));
        if back < f32::EPSILON || forward < f32::EPSILON {
            rounded.push(corner);
            continue;
        }

        // Never eat more than half of either edge, or two adjacent arcs would
        // overlap and the outline would cross itself.
        let radius = radii
            .get(i)
            .copied()
            .unwrap_or(0.0)
            .min(back / 2.0)
            .min(forward / 2.0);
        if radius <= 0.0 {
            rounded.push(corner);
            continue;
        }

        let unit = |v: (f32, f32), len: f32| (v.0 / len, v.1 / len);
        let (ux, uy) = unit(to_previous, back);
        let (vx, vy) = unit(to_next, forward);
        let start = (corner.0 + ux * radius, corner.1 + uy * radius);
        let end = (corner.0 + vx * radius, corner.1 + vy * radius);

        // A quadratic Bézier through the corner is indistinguishable from a
        // true arc at this size and needs no angle arithmetic.
        for step in 0..=ARC_STEPS {
            let t = step as f32 / ARC_STEPS as f32;
            let inverse = 1.0 - t;
            rounded.push((
                inverse * inverse * start.0 + 2.0 * inverse * t * corner.0 + t * t * end.0,
                inverse * inverse * start.1 + 2.0 * inverse * t * corner.1 + t * t * end.1,
            ));
        }
    }
    rounded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(side: i32, radius: i32, squircle: bool) -> Vec<f32> {
        let mut data = vec![0u8; (side * side * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            let rect = Rectangle::new(Point::from((0, 0)), Size::from((side, side)));
            let white = Rgba::new(1.0, 1.0, 1.0, 1.0);
            if squircle {
                canvas.squircle_with(rect, radius, Corners::ALL, |_, _| white);
            } else {
                canvas.rounded_rect_with(rect, radius, Corners::ALL, |_, _| white);
            }
        }
        let canvas = Canvas::new(&mut data, side, side).unwrap();
        (0..side)
            .flat_map(|y| (0..side).map(move |x| (x, y)))
            .map(|(x, y)| canvas.pixel(x, y).map_or(0.0, |p| p.a))
            .collect()
    }

    /// The whole point of the shape: a squircle keeps more of its corner
    /// than a circular arc does, because the curve eases out of the edge
    /// instead of starting abruptly.
    #[test]
    fn a_squircle_is_fuller_in_the_corners_than_a_rounded_rectangle() {
        let side = 64;
        let radius = 20;
        let round: f32 = filled(side, radius, false).iter().sum();
        let squircle: f32 = filled(side, radius, true).iter().sum();
        assert!(
            squircle > round,
            "the squircle ({squircle}) covered no more than the rounded rect ({round})"
        );
        // ...but it is still a rounded shape, not the whole square.
        assert!(
            squircle < (side * side) as f32,
            "the squircle filled the entire square, so it has no corners at all"
        );
    }

    /// Straight edges stay straight: only the corners differ. If the sides
    /// bulged, icons in a row would not line up.
    #[test]
    fn the_sides_of_a_squircle_are_straight() {
        let side = 64;
        let alpha = filled(side, 20, true);
        let at = |x: i32, y: i32| alpha[(y * side + x) as usize];
        // Down the middle of each edge, well clear of the corners.
        for offset in 26..38 {
            assert!(at(0, offset) > 0.99, "the left edge is dented at y={offset}");
            assert!(at(side - 1, offset) > 0.99, "the right edge is dented at y={offset}");
            assert!(at(offset, 0) > 0.99, "the top edge is dented at x={offset}");
            assert!(at(offset, side - 1) > 0.99, "the bottom edge is dented at x={offset}");
        }
    }

    /// The corner is actually cut away — a squircle is not a square with
    /// an outline, which is what the Dock used to draw.
    #[test]
    fn the_corner_of_a_squircle_is_cut_away() {
        let side = 64;
        let alpha = filled(side, 20, true);
        let at = |x: i32, y: i32| alpha[(y * side + x) as usize];
        assert!(at(0, 0) < 0.01, "the very corner pixel is still filled in");
        assert!(at(1, 1) < 0.2, "the corner is barely rounded at all");
    }

    /// Four-fold symmetry: the shape must not lean.
    #[test]
    fn a_squircle_is_the_same_in_all_four_corners() {
        let side = 64;
        let alpha = filled(side, 20, true);
        let at = |x: i32, y: i32| alpha[(y * side + x) as usize];
        for y in 0..20 {
            for x in 0..20 {
                let a = at(x, y);
                for (bx, by) in [
                    (side - 1 - x, y),
                    (x, side - 1 - y),
                    (side - 1 - x, side - 1 - y),
                ] {
                    assert!(
                        (a - at(bx, by)).abs() < 0.02,
                        "({x},{y}) and ({bx},{by}) differ: {a} against {}",
                        at(bx, by)
                    );
                }
            }
        }
    }

    /// Masking artwork to the shape has to cut the same corner as filling
    /// it, or an icon would show square shoulders over its own plate.
    #[test]
    fn masked_artwork_is_cut_to_the_same_shape() {
        let side = 48;
        let radius = 14;
        // Straight-alpha RGBA, and deliberately not grey: an all-white
        // image reads the same whichever channel order is assumed, so it
        // cannot catch the masking function disagreeing with `blend_rgba`
        // about the format. This one can.
        let mut art = vec![0u8; (side * side * 4) as usize];
        for pixel in art.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[255, 64, 0, 255]);
        }
        let mut data = vec![0u8; (side * side * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            let rect = Rectangle::new(Point::from((0, 0)), Size::from((side, side)));
            canvas.blend_rgba_squircle(rect, radius, &art, 1.0);
        }
        let canvas = Canvas::new(&mut data, side, side).unwrap();
        let at = |x: i32, y: i32| canvas.pixel(x, y).map_or(0.0, |p| p.a);
        assert!(at(0, 0) < 0.01, "the artwork kept its square corner");
        assert!(at(side / 2, 0) > 0.99, "the artwork lost its straight edge");
        assert!(at(side / 2, side / 2) > 0.99, "the middle of the artwork is missing");

        // And it is the colour it was given, in the right order.
        let middle = canvas.pixel(side / 2, side / 2).unwrap();
        assert!(middle.r > 0.9, "red came out at {}", middle.r);
        assert!((middle.g - 64.0 / 255.0).abs() < 0.02, "green came out at {}", middle.g);
        assert!(middle.b < 0.05, "blue came out at {}", middle.b);
    }

    fn buffer(w: i32, h: i32) -> Vec<u8> {
        vec![0u8; w as usize * h as usize * BYTES_PER_PIXEL]
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((x, y)), Size::from((w, h)))
    }

    #[test]
    fn a_canvas_refuses_a_buffer_that_is_too_small() {
        let mut data = buffer(4, 4);
        assert!(Canvas::new(&mut data, 4, 4).is_some());
        assert!(Canvas::new(&mut data, 5, 5).is_none());
        assert!(Canvas::new(&mut data, 0, 4).is_none());
        assert!(Canvas::new(&mut data, -1, 4).is_none());
    }

    #[test]
    fn an_opaque_fill_is_stored_premultiplied_in_bgra_order() {
        // The format trap: Argb8888 is little-endian, so the bytes are
        // B, G, R, A — and the colour channels are premultiplied.
        let mut data = buffer(1, 1);
        let mut canvas = Canvas::new(&mut data, 1, 1).unwrap();
        canvas.blend(0, 0, Rgba::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(data[0], 0, "blue");
        assert_eq!(data[1], 0, "green");
        assert_eq!(data[2], 255, "red");
        assert_eq!(data[3], 255, "alpha");
    }

    #[test]
    fn a_half_transparent_white_is_premultiplied() {
        let mut data = buffer(1, 1);
        let mut canvas = Canvas::new(&mut data, 1, 1).unwrap();
        canvas.blend(0, 0, Rgba::new(1.0, 1.0, 1.0, 0.5));
        for (channel, value) in data[..3].iter().enumerate() {
            assert!(
                (*value as i32 - 128).abs() <= 1,
                "channel {channel} is {value} and should be about 128"
            );
        }
        assert!((data[3] as i32 - 128).abs() <= 1);
    }

    #[test]
    fn a_pixel_round_trips_through_straight_alpha() {
        let mut data = buffer(1, 1);
        let mut canvas = Canvas::new(&mut data, 1, 1).unwrap();
        canvas.blend(0, 0, Rgba::new(0.2, 0.4, 0.6, 0.8));
        let read = canvas.pixel(0, 0).unwrap();
        for (got, want) in [(read.r, 0.2), (read.g, 0.4), (read.b, 0.6), (read.a, 0.8)] {
            assert!((got - want).abs() < 0.02, "{got} should be about {want}");
        }
    }

    #[test]
    fn blending_opaque_over_opaque_replaces_it() {
        let mut data = buffer(1, 1);
        let mut canvas = Canvas::new(&mut data, 1, 1).unwrap();
        canvas.blend(0, 0, Rgba::new(1.0, 0.0, 0.0, 1.0));
        canvas.blend(0, 0, Rgba::new(0.0, 0.0, 1.0, 1.0));
        let read = canvas.pixel(0, 0).unwrap();
        assert!(read.b > 0.99 && read.r < 0.01);
    }

    #[test]
    fn clear_makes_every_pixel_transparent() {
        let mut data = buffer(3, 3);
        let mut canvas = Canvas::new(&mut data, 3, 3).unwrap();
        canvas.fill_rect(rect(0, 0, 3, 3), Rgba::grey(1.0));
        canvas.clear();
        assert!(data.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn drawing_outside_the_canvas_is_dropped_rather_than_wrapping() {
        // Without clipping, a negative x would wrap onto the previous row and
        // paint a stripe down the other side of the titlebar.
        let mut data = buffer(4, 4);
        let mut canvas = Canvas::new(&mut data, 4, 4).unwrap();
        canvas.blend(-1, 2, Rgba::grey(1.0));
        canvas.blend(4, 2, Rgba::grey(1.0));
        canvas.blend(2, -1, Rgba::grey(1.0));
        canvas.blend(2, 4, Rgba::grey(1.0));
        assert!(data.iter().all(|byte| *byte == 0), "something was painted");
    }

    #[test]
    fn a_rect_is_clipped_to_the_canvas() {
        let mut data = buffer(4, 4);
        let mut canvas = Canvas::new(&mut data, 4, 4).unwrap();
        canvas.fill_rect(rect(-2, -2, 8, 8), Rgba::grey(1.0));
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(canvas.pixel(x, y).unwrap().a, 1.0);
            }
        }
    }

    #[test]
    fn a_gradient_runs_from_the_top_colour_to_the_bottom_one() {
        let mut data = buffer(1, 16);
        let mut canvas = Canvas::new(&mut data, 1, 16).unwrap();
        canvas.rounded_rect_gradient(
            rect(0, 0, 1, 16),
            0,
            Corners::ALL,
            Rgba::grey(1.0),
            Rgba::grey(0.0),
        );
        let top = canvas.pixel(0, 0).unwrap();
        let bottom = canvas.pixel(0, 15).unwrap();
        let middle = canvas.pixel(0, 8).unwrap();
        assert!(top.r > 0.99, "top is {}", top.r);
        assert!(bottom.r < 0.01, "bottom is {}", bottom.r);
        assert!(
            middle.r > 0.3 && middle.r < 0.7,
            "the middle should be halfway, not {}",
            middle.r
        );
    }

    #[test]
    fn a_circle_fills_its_centre_and_leaves_the_corners_alone() {
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.fill_circle(10.0, 10.0, 8.0, Rgba::grey(1.0));
        assert_eq!(canvas.pixel(10, 10).unwrap().a, 1.0, "centre");
        assert_eq!(canvas.pixel(0, 0).unwrap().a, 0.0, "corner");
        assert_eq!(canvas.pixel(19, 19).unwrap().a, 0.0, "corner");
    }

    #[test]
    fn a_circles_edge_is_antialiased_rather_than_stepped() {
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.fill_circle(10.0, 10.0, 6.0, Rgba::grey(1.0));
        // A hard-edged circle has only fully covered and empty pixels. An
        // antialiased one has a band of partial coverage all the way round it,
        // so count the partial pixels over the whole disc rather than along
        // one row, where the arc can happen to pass near a pixel centre.
        let partial = (0..20)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .filter(|(x, y)| {
                let a = canvas.pixel(*x, *y).unwrap().a;
                a > 0.05 && a < 0.95
            })
            .count();
        assert!(partial >= 8, "only {partial} partially covered pixels");
    }

    #[test]
    fn rounding_only_the_top_corners_leaves_the_bottom_ones_square() {
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.rounded_rect_gradient(
            rect(0, 0, 20, 20),
            6,
            Corners {
                bottom_left: false,
                bottom_right: false,
                ..Corners::ALL
            },
            Rgba::grey(1.0),
            Rgba::grey(1.0),
        );
        assert!(canvas.pixel(0, 0).unwrap().a < 0.5, "top-left should be cut");
        assert!(canvas.pixel(19, 0).unwrap().a < 0.5, "top-right should be cut");
        assert_eq!(canvas.pixel(0, 19).unwrap().a, 1.0, "bottom-left is square");
        assert_eq!(canvas.pixel(19, 19).unwrap().a, 1.0, "bottom-right is square");
    }

    #[test]
    fn a_radius_larger_than_the_rectangle_does_not_invert_it() {
        let mut data = buffer(8, 8);
        let mut canvas = Canvas::new(&mut data, 8, 8).unwrap();
        canvas.rounded_rect_gradient(
            rect(0, 0, 8, 8),
            1000,
            Corners::ALL,
            Rgba::grey(1.0),
            Rgba::grey(1.0),
        );
        assert_eq!(canvas.pixel(4, 4).unwrap().a, 1.0, "the middle must still fill");
    }

    #[test]
    fn a_flat_circle_is_one_colour_throughout() {
        // The modern controls are matte, not glossy: the middle and the
        // near-edge of a control must be the same colour.
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.fill_circle(10.0, 10.0, 7.0, Rgba::new(0.9, 0.3, 0.3, 1.0));
        let centre = canvas.pixel(10, 10).unwrap();
        let near_top = canvas.pixel(10, 5).unwrap();
        let near_bottom = canvas.pixel(10, 15).unwrap();
        assert_eq!(centre, near_top);
        assert_eq!(centre, near_bottom);
    }

    #[test]
    fn a_triangle_covers_its_inside_and_not_its_outside() {
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.fill_triangle((2.0, 2.0), (18.0, 2.0), (2.0, 18.0), Rgba::grey(1.0));
        assert!(canvas.pixel(4, 4).unwrap().a > 0.9, "inside the triangle");
        assert_eq!(canvas.pixel(17, 17).unwrap().a, 0.0, "past the hypotenuse");
        assert_eq!(canvas.pixel(0, 0).unwrap().a, 0.0, "outside altogether");
    }

    #[test]
    fn a_triangle_is_drawn_whichever_way_round_its_points_are_given() {
        let mut clockwise = buffer(20, 20);
        {
            let mut canvas = Canvas::new(&mut clockwise, 20, 20).unwrap();
            canvas.fill_triangle((2.0, 2.0), (18.0, 2.0), (2.0, 18.0), Rgba::grey(1.0));
        }
        let mut anticlockwise = buffer(20, 20);
        {
            let mut canvas = Canvas::new(&mut anticlockwise, 20, 20).unwrap();
            canvas.fill_triangle((2.0, 18.0), (18.0, 2.0), (2.0, 2.0), Rgba::grey(1.0));
        }
        assert_eq!(clockwise, anticlockwise);
    }

    #[test]
    fn a_degenerate_triangle_draws_nothing_rather_than_dividing_by_zero() {
        let mut data = buffer(10, 10);
        let mut canvas = Canvas::new(&mut data, 10, 10).unwrap();
        canvas.fill_triangle((1.0, 1.0), (5.0, 1.0), (9.0, 1.0), Rgba::grey(1.0));
        assert!(data.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_stroked_rounded_rectangle_is_hollow_and_follows_its_corners() {
        let mut data = buffer(30, 30);
        let mut canvas = Canvas::new(&mut data, 30, 30).unwrap();
        canvas.rounded_rect_stroke(rect(0, 0, 30, 30), 8, Corners::ALL, 1.0, Rgba::grey(1.0));
        assert_eq!(canvas.pixel(15, 15).unwrap().a, 0.0, "the middle must be empty");
        assert!(canvas.pixel(15, 0).unwrap().a > 0.5, "the top edge should be drawn");
        assert!(canvas.pixel(0, 15).unwrap().a > 0.5, "the left edge should be drawn");
        assert!(
            canvas.pixel(0, 0).unwrap().a < 0.5,
            "the corner should be cut away by the radius"
        );
    }

    #[test]
    fn a_stroked_circle_is_hollow() {
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.stroke_circle(10.0, 10.0, 8.0, 2.0, Rgba::grey(1.0));
        assert_eq!(canvas.pixel(10, 10).unwrap().a, 0.0, "centre must stay empty");
        assert!(canvas.pixel(10, 3).unwrap().a > 0.5, "the rim should be painted");
    }

    #[test]
    fn a_line_is_painted_along_its_length_and_not_beyond_its_ends() {
        let mut data = buffer(20, 20);
        let mut canvas = Canvas::new(&mut data, 20, 20).unwrap();
        canvas.stroke_line(5.0, 10.0, 15.0, 10.0, 2.0, Rgba::grey(1.0));
        assert!(canvas.pixel(10, 10).unwrap().a > 0.9, "middle of the line");
        assert_eq!(canvas.pixel(1, 10).unwrap().a, 0.0, "well before the start");
        assert_eq!(canvas.pixel(19, 10).unwrap().a, 0.0, "well after the end");
    }

    #[test]
    fn a_mask_is_blended_in_the_colour_given() {
        let mut data = buffer(4, 4);
        let mut canvas = Canvas::new(&mut data, 4, 4).unwrap();
        let mask = [0u8, 255, 255, 0];
        canvas.blend_mask(1, 1, &mask, 2, 2, Rgba::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(canvas.pixel(1, 1).unwrap().a, 0.0);
        assert_eq!(canvas.pixel(2, 1).unwrap().a, 1.0);
        assert!(canvas.pixel(2, 1).unwrap().r > 0.99);
        assert_eq!(canvas.pixel(1, 2).unwrap().a, 1.0);
        assert_eq!(canvas.pixel(2, 2).unwrap().a, 0.0);
    }

    #[test]
    fn a_mask_is_clipped_at_the_canvas_edge() {
        let mut data = buffer(2, 2);
        let mut canvas = Canvas::new(&mut data, 2, 2).unwrap();
        let mask = [255u8; 16];
        canvas.blend_mask(1, 1, &mask, 4, 4, Rgba::grey(1.0));
        assert_eq!(canvas.pixel(1, 1).unwrap().a, 1.0);
        assert_eq!(canvas.pixel(0, 0).unwrap().a, 0.0);
    }

    #[test]
    fn lighten_and_darken_move_towards_white_and_black_and_keep_alpha() {
        let base = Rgba::new(0.5, 0.5, 0.5, 0.75);
        let lighter = base.lighten(0.5);
        let darker = base.darken(0.5);
        assert!(lighter.r > base.r && darker.r < base.r);
        assert_eq!(lighter.a, 0.75);
        assert_eq!(darker.a, 0.75);
        assert_eq!(base.lighten(1.0).r, 1.0);
        assert_eq!(base.darken(1.0).r, 0.0);
    }

    #[test]
    fn a_shifted_canvas_draws_lower_and_the_buffer_does_the_clipping() {
        let mut data = vec![0u8; 4 * 10 * 10];
        let mut canvas = Canvas::new(&mut data, 10, 10).unwrap();
        canvas.shift_down(3);
        canvas.fill_rect(
            Rectangle::new(Point::from((0, 0)), Size::from((10, 10))),
            Rgba::new(1.0, 1.0, 1.0, 1.0),
        );
        canvas.shift_down(0);
        assert_eq!(
            canvas.pixel(0, 0).unwrap().a,
            0.0,
            "the top three rows should be left untouched"
        );
        assert_eq!(canvas.pixel(0, 3).unwrap().a, 1.0);
        // The bottom three rows of the rectangle fell off the end rather
        // than wrapping round, which is what makes this safe to animate.
        assert_eq!(canvas.pixel(9, 9).unwrap().a, 1.0);
    }

    #[test]
    fn a_canvas_alpha_fades_everything_drawn_after_it() {
        let mut data = vec![0u8; 4 * 4 * 4];
        let mut canvas = Canvas::new(&mut data, 4, 4).unwrap();
        canvas.set_alpha(0.5);
        canvas.blend(1, 1, Rgba::new(1.0, 1.0, 1.0, 1.0));
        let faded = canvas.pixel(1, 1).unwrap();
        assert!((faded.a - 0.5).abs() < 0.01, "{faded:?}");
    }

    #[test]
    fn an_arc_starts_at_the_top_and_fills_clockwise() {
        let mut data = vec![0u8; 4 * 40 * 40];
        let mut canvas = Canvas::new(&mut data, 40, 40).unwrap();
        // A quarter turn: twelve o'clock round to three o'clock.
        canvas.stroke_arc(
            20.0,
            20.0,
            12.0,
            0.0,
            std::f32::consts::FRAC_PI_2,
            3.0,
            Rgba::new(1.0, 1.0, 1.0, 1.0),
        );
        let top = canvas.pixel(20, 8).unwrap();
        let right = canvas.pixel(32, 20).unwrap();
        let bottom = canvas.pixel(20, 32).unwrap();
        let left = canvas.pixel(8, 20).unwrap();
        assert!(top.a > 0.5, "twelve o'clock should be drawn: {top:?}");
        assert!(right.a > 0.5, "three o'clock should be drawn: {right:?}");
        assert_eq!(bottom.a, 0.0, "six o'clock is past the sweep");
        assert_eq!(left.a, 0.0, "nine o'clock is past the sweep");
    }

    #[test]
    fn a_full_sweep_closes_the_ring() {
        let mut data = vec![0u8; 4 * 40 * 40];
        let mut canvas = Canvas::new(&mut data, 40, 40).unwrap();
        canvas.stroke_arc(
            20.0,
            20.0,
            12.0,
            0.0,
            std::f32::consts::TAU,
            3.0,
            Rgba::new(1.0, 1.0, 1.0, 1.0),
        );
        for (x, y) in [(20, 8), (32, 20), (20, 32), (8, 20)] {
            assert!(
                canvas.pixel(x, y).unwrap().a > 0.5,
                "({x}, {y}) should be on a closed ring"
            );
        }
        assert_eq!(
            canvas.pixel(20, 20).unwrap().a,
            0.0,
            "a ring is not a disc"
        );
    }

}
