//! Reading a frame back out of the GPU, for development and verification.
//!
//! BitUI's rule is that nothing is claimed to work on the strength of a
//! mockup. For the parts of the compositor that *draw* — the titlebar, the
//! three controls, the confirmation dialog — that rule needs a way to look at a
//! real frame, rendered by the real GL path, and check it. The unit tests
//! cover the painting arithmetic on the CPU; this covers the step after it.
//!
//! Enabled by `BITUI_CAPTURE=<path>[,<frame>]` in the environment: the frame
//! is read back once, written as a binary PPM, and nothing happens on any
//! subsequent frame. PPM because it needs no encoder and so no dependency —
//! `ffmpeg -i frame.ppm frame.png` converts it, and
//! `scripts/capture-frame.sh` does that as part of taking one.
//!
//! This is **not** the screenshot feature. That one belongs to the desktop,
//! needs a portal, a file chooser and a notification, and lands in M7. This is
//! a developer's read-back, deliberately limited to one file written on
//! request from the environment.

use std::io::Write;
use std::path::PathBuf;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{ExportMem, Renderer};
use smithay::utils::{Buffer as BufferCoord, Rectangle, Size};

/// Bytes per pixel in the format read back.
const BYTES_PER_PIXEL: usize = 4;

/// A pending one-shot frame capture.
#[derive(Debug)]
pub struct Capture {
    path: PathBuf,
    /// Which frame to capture, counted from the first rendered. The default is
    /// a few frames in, because the very first frame of the winit backend is
    /// rendered before any client has committed a buffer.
    target_frame: u64,
    frame: u64,
    done: bool,
}

impl Capture {
    /// Read `BITUI_CAPTURE`. `None` when it is not set, which is every case
    /// but a developer asking for a frame.
    pub fn from_env() -> Option<Self> {
        let value = std::env::var("BITUI_CAPTURE").ok()?;
        let (path, frame) = match value.split_once(',') {
            Some((path, frame)) => (path, frame.parse().unwrap_or(30)),
            None => (value.as_str(), 30),
        };
        if path.is_empty() {
            return None;
        }
        tracing::info!(path, frame, "frame capture armed");
        Some(Self {
            path: PathBuf::from(path),
            target_frame: frame,
            frame: 0,
            done: false,
        })
    }

    /// Count a rendered frame and, when the requested one comes round, write
    /// it out. Errors are logged and never propagated: a failed capture must
    /// not take the compositor down.
    ///
    /// Returns whether the frame was read back, because a read-back leaves
    /// the GL context without a drawing surface and the caller has to put it
    /// back (see `backend::nested`).
    pub fn after_frame<R>(
        &mut self,
        renderer: &mut R,
        framebuffer: &R::Framebuffer<'_>,
        size: Size<i32, BufferCoord>,
    ) -> bool
    where
        R: Renderer + ExportMem,
    {
        if self.done {
            return false;
        }
        self.frame += 1;
        if self.frame < self.target_frame {
            return false;
        }
        self.done = true;

        match self.write(renderer, framebuffer, size) {
            Ok(()) => tracing::info!(path = ?self.path, "captured frame {}", self.frame),
            Err(err) => tracing::error!("frame capture failed: {err}"),
        }
        true
    }

    fn write<R>(
        &self,
        renderer: &mut R,
        framebuffer: &R::Framebuffer<'_>,
        size: Size<i32, BufferCoord>,
    ) -> anyhow::Result<()>
    where
        R: Renderer + ExportMem,
    {
        let region = Rectangle::from_size(size);
        let mapping = renderer
            .copy_framebuffer(framebuffer, region, Fourcc::Argb8888)
            .map_err(|err| anyhow::anyhow!("copy_framebuffer failed: {err}"))?;
        let bytes = renderer
            .map_texture(&mapping)
            .map_err(|err| anyhow::anyhow!("map_texture failed: {err}"))?;

        let ppm = to_ppm(bytes, size.w, size.h)?;
        std::fs::write(&self.path, ppm)?;
        Ok(())
    }
}

/// Convert a premultiplied `Argb8888` framebuffer to a binary PPM.
///
/// The source bytes are B, G, R, A per pixel — `Argb8888` is a little-endian
/// 32-bit word. PPM has no alpha, so the premultiplied colour is composited
/// over a mid grey: that way a bug that leaves a region fully transparent
/// shows up as grey rather than as plausible-looking black.
pub fn to_ppm(bytes: &[u8], width: i32, height: i32) -> anyhow::Result<Vec<u8>> {
    if width <= 0 || height <= 0 {
        anyhow::bail!("refusing to write a {width}x{height} capture");
    }
    let expected = width as usize * height as usize * BYTES_PER_PIXEL;
    if bytes.len() < expected {
        anyhow::bail!(
            "framebuffer is {} bytes, expected at least {expected} for {width}x{height}",
            bytes.len()
        );
    }

    /// What transparency is composited over, so it is visible as itself.
    const BACKDROP: u16 = 128;

    let mut out = Vec::with_capacity(expected + 32);
    write!(out, "P6\n{width} {height}\n255\n")?;
    for pixel in bytes[..expected].as_chunks::<BYTES_PER_PIXEL>().0 {
        let (b, g, r, a) = (
            pixel[0] as u16,
            pixel[1] as u16,
            pixel[2] as u16,
            pixel[3] as u16,
        );
        let over = |channel: u16| {
            // channel is already premultiplied, so compositing over the
            // backdrop is channel + backdrop * (1 - alpha).
            let value = channel as u32 + (BACKDROP as u32 * (255 - a) as u32) / 255;
            value.min(255) as u8
        };
        out.push(over(r));
        out.push(over(g));
        out.push(over(b));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ppm_has_the_right_header_and_length() {
        let pixels = vec![0u8; 4 * 2 * 3];
        let ppm = to_ppm(&pixels, 2, 3).unwrap();
        let header = b"P6\n2 3\n255\n";
        assert!(ppm.starts_with(header));
        assert_eq!(ppm.len(), header.len() + 2 * 3 * 3);
    }

    #[test]
    fn an_opaque_red_pixel_comes_out_red_with_the_channels_in_ppm_order() {
        // The trap: the framebuffer is B, G, R, A and PPM is R, G, B.
        let pixel = [0u8, 0, 255, 255];
        let ppm = to_ppm(&pixel, 1, 1).unwrap();
        let body = &ppm[ppm.len() - 3..];
        assert_eq!(body, &[255, 0, 0]);
    }

    #[test]
    fn a_transparent_pixel_comes_out_as_the_backdrop_not_as_black() {
        let pixel = [0u8, 0, 0, 0];
        let ppm = to_ppm(&pixel, 1, 1).unwrap();
        let body = &ppm[ppm.len() - 3..];
        assert_eq!(body, &[128, 128, 128]);
    }

    #[test]
    fn a_half_transparent_white_lands_between_white_and_the_backdrop() {
        // Premultiplied: half-transparent white is 128,128,128,128.
        let pixel = [128u8, 128, 128, 128];
        let ppm = to_ppm(&pixel, 1, 1).unwrap();
        let body = &ppm[ppm.len() - 3..];
        for channel in body {
            assert!(
                (*channel as i32 - 192).abs() <= 2,
                "{channel} should be about 192"
            );
        }
    }

    #[test]
    fn a_short_buffer_is_refused_rather_than_read_past_its_end() {
        let pixels = vec![0u8; 8];
        assert!(to_ppm(&pixels, 100, 100).is_err());
    }

    #[test]
    fn an_empty_size_is_refused() {
        assert!(to_ppm(&[], 0, 10).is_err());
        assert!(to_ppm(&[], 10, -1).is_err());
    }
}
