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

/// How big the buffer is, before it is stretched over the screen.
///
/// Everything painted here is a smooth ramp, so this only has to be fine
/// enough that bilinear filtering has something to work with. Sixty-four
/// square is sixteen kilobytes and shows no banding at 4K.
pub const SIDE: i32 = 64;

/// Which desktop to paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub dark: bool,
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
pub fn paint(canvas: &mut Canvas<'_>, key: Key) {
    let ramp = ramp(key.dark);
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
        Some(Key {
            dark: self.desktop_is_dark(),
        })
    }

    /// Paint the desktop if it is not already the one wanted.
    ///
    /// Repaints only when the theme changes, which is at most once in a
    /// while and never in a steady frame.
    pub fn refresh_wallpaper(&mut self) {
        let Some(key) = self.wallpaper_key() else {
            return;
        };
        self.wallpaper.ensure(SIDE, SIDE, &key, |canvas| {
            paint(canvas, key);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(dark: bool) -> (Vec<u8>, i32) {
        let mut data = vec![0u8; (SIDE * SIDE * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, SIDE, SIDE).unwrap();
            paint(&mut canvas, Key { dark });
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
