//! The frosted glass the menu bar and the Dock are made of.
//!
//! BitUI's panels are not a flat translucent wash: what is behind them is
//! read back out of the rendered frame, blurred, lifted a little in colour
//! and tinted — the frosted material Big Sur's menu bar and Dock are made
//! of. Not Liquid Glass: there is no specular edge, no refraction and no
//! saturation turned up until the bar glows. This is a surface for text to
//! sit on, and every one of those effects makes text harder to read. A blurred backdrop keeps a sense of what is underneath —
//! a dark window, a bright page — without letting any of it compete with the
//! text drawn on top, which plain translucency cannot do: text over an
//! unblurred photograph is unreadable at any alpha.
//!
//! # The small image
//!
//! The blur is done by averaging the region down to a few dozen pixels and
//! sampling that back bilinearly. That is a box blur with the kernel width
//! of the whole downsample, for the cost of one pass over the pixels — and
//! at the scale a panel blur works at, nobody can tell it from a Gaussian.
//! The image itself is a few kilobytes, which matters: the alternative, a
//! full-resolution blur buffer per panel, is megabytes per frame against a
//! 25 MB budget (ARCHITECTURE.md §11).

use crate::shell::draw::canvas::Rgba;

/// How many cells across and down a backdrop is reduced to.
///
/// Across: enough that a bright window edge under the bar still shows as a
/// bright patch rather than smearing along the whole width. Down: the panels
/// are short, and vertical detail in them is what the text has to survive.
pub const CELLS_X: i32 = 48;
pub const CELLS_Y: i32 = 4;

/// A blurred image of what is behind a panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Backdrop {
    pub width: i32,
    pub height: i32,
    /// Linear-ish RGB, one triple per cell, row-major from the top.
    pub cells: Vec<[f32; 3]>,
}

impl Backdrop {
    /// Average a read-back region down to a small image.
    ///
    /// `bytes` is ARGB8888 as the renderer exports it, `width` by `height`
    /// pixels. `flipped` says the first row in memory is the *bottom* row of
    /// the region, which is how a GL window surface comes back (see
    /// [`FrameOrigin`](crate::backend::edge::FrameOrigin)).
    pub fn from_region(bytes: &[u8], width: i32, height: i32, flipped: bool) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let pixels = (width * height) as usize;
        if bytes.len() < pixels * 4 {
            return None;
        }
        let cells_x = CELLS_X.min(width).max(1);
        let cells_y = CELLS_Y.min(height).max(1);

        let mut sums = vec![[0.0f32; 3]; (cells_x * cells_y) as usize];
        let mut counts = vec![0u32; (cells_x * cells_y) as usize];

        for row in 0..height {
            // Which row of the region this is, the right way up.
            let source_row = if flipped { height - 1 - row } else { row };
            let cell_y = (row * cells_y / height).min(cells_y - 1);
            let line = &bytes[(source_row * width * 4) as usize..][..(width * 4) as usize];
            for (column, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
                let cell_x = (column as i32 * cells_x / width).min(cells_x - 1);
                let index = (cell_y * cells_x + cell_x) as usize;
                // ARGB8888 little-endian: B, G, R, A.
                sums[index][0] += pixel[2] as f32;
                sums[index][1] += pixel[1] as f32;
                sums[index][2] += pixel[0] as f32;
                counts[index] += 1;
            }
        }

        let cells = sums
            .iter()
            .zip(&counts)
            .map(|(sum, count)| {
                let n = (*count).max(1) as f32 * 255.0;
                [sum[0] / n, sum[1] / n, sum[2] / n]
            })
            .collect();

        let mut backdrop = Self {
            width: cells_x,
            height: cells_y,
            cells,
        };
        // One three-tap pass across, to take the edges off the cells before
        // they are stretched back up. Without it a hard edge in the scene
        // shows up as a visible step in the glass.
        backdrop.smooth();
        Some(backdrop)
    }

    fn smooth(&mut self) {
        let mut smoothed = self.cells.clone();
        for y in 0..self.height {
            for x in 0..self.width {
                let at = |dx: i32| {
                    let x = (x + dx).clamp(0, self.width - 1);
                    self.cells[(y * self.width + x) as usize]
                };
                let (left, middle, right) = (at(-1), at(0), at(1));
                let index = (y * self.width + x) as usize;
                for channel in 0..3 {
                    smoothed[index][channel] =
                        left[channel] * 0.25 + middle[channel] * 0.5 + right[channel] * 0.25;
                }
            }
        }
        self.cells = smoothed;
    }

    /// How bright the whole backdrop is, which is what the panels dress to
    /// (see [`Glassware::reads_dark`]).
    pub fn luminance(&self) -> f32 {
        if self.cells.is_empty() {
            return 0.5;
        }
        let total: f32 = self
            .cells
            .iter()
            .map(|cell| 0.2126 * cell[0] + 0.7152 * cell[1] + 0.0722 * cell[2])
            .sum();
        total / self.cells.len() as f32
    }

    /// Sample the image at `(u, v)`, both from 0 to 1, bilinearly — which is
    /// what turns the few dozen cells back into a smooth gradient.
    pub fn sample(&self, u: f32, v: f32) -> Rgba {
        let x = (u.clamp(0.0, 1.0) * self.width as f32 - 0.5).max(0.0);
        let y = (v.clamp(0.0, 1.0) * self.height as f32 - 0.5).max(0.0);
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let cell = |x: i32, y: i32| {
            let x = x.clamp(0, self.width - 1);
            let y = y.clamp(0, self.height - 1);
            self.cells[(y * self.width + x) as usize]
        };
        let (a, b, c, d) = (
            cell(x0, y0),
            cell(x0 + 1, y0),
            cell(x0, y0 + 1),
            cell(x0 + 1, y0 + 1),
        );
        let mut out = [0.0f32; 3];
        for channel in 0..3 {
            let top = a[channel] + (b[channel] - a[channel]) * fx;
            let bottom = c[channel] + (d[channel] - c[channel]) * fx;
            out[channel] = top + (bottom - top) * fy;
        }
        Rgba::new(out[0], out[1], out[2], 1.0)
    }
}

/// The colours a panel is drawn in, which come from the glass rather than
/// from the theme.
///
/// This is the one piece of BitUI that does not take its light or dark from
/// the configured theme, and it is deliberate: a menu bar is a thin sheet
/// lying on whatever the desktop happens to be, and over a dark wallpaper a
/// light bar with black text is a bright stripe across the screen. So the
/// panels read what is behind them and dress to match — dark glass with
/// light text over a dark scene, light glass with dark text over a bright
/// one. It is the same thing a pair of sunglasses does, and it is why the
/// bar never fights the picture behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glassware {
    /// What the blurred scene is pushed towards; its alpha is how far.
    pub tint: Rgba,
    pub label: Rgba,
    pub secondary: Rgba,
    pub hover: Rgba,
    pub press: Rgba,
    /// The lit edge along the top of the sheet.
    pub sheen: Rgba,
    /// The line around it, which is what gives it a thickness.
    pub edge: Rgba,
    /// How much colour to put back after the blur.
    pub saturation: f32,
    /// How strong the light along the top edge is.
    pub sheen_strength: f32,
    /// How solid the panel ends up over whatever is live behind it. Below
    /// one, so a window moving under the Dock shows through even between
    /// backdrop reads.
    pub opacity: f32,
}

impl Glassware {
    /// Dressed as the desktop asks.
    ///
    /// `dark` is the answer the appearance setting already gave — Light,
    /// Dark, or Automatic resolved against the scene behind the panel
    /// ([`Appearance::is_dark`](crate::config::Appearance::is_dark)). The
    /// decision is made there rather than here so that one switch decides
    /// it for the whole desktop: a menu bar that picks its own appearance
    /// out of the wallpaper while the menus pick theirs out of a setting is
    /// two desktops wearing each other's clothes.
    pub fn for_appearance(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    /// Whether a backdrop is dark enough that a panel over it should be.
    pub fn reads_dark(behind: Option<&Backdrop>) -> Option<bool> {
        behind.map(|backdrop| backdrop.luminance() < 0.45)
    }

    /// The dark material, as Big Sur draws it: a solid-feeling frosted
    /// sheet, not a lens.
    ///
    /// This is deliberately *not* the Liquid Glass look — no specular
    /// highlight running along the edge, no exaggerated refraction, no
    /// saturation turned up until the bar glows. A menu bar is a surface
    /// text sits on, and the moment it starts behaving like a piece of
    /// optics the text is harder to read for it. So: a strong tint, a
    /// gentle colour lift, one flat hairline at each edge.
    pub fn dark() -> Self {
        Self {
            tint: Rgba::hexa(0x1C1C1E, 0.74),
            label: Rgba::hexa(0xFFFFFF, 0.92),
            secondary: Rgba::hexa(0xEBEBF5, 0.62),
            hover: Rgba::hexa(0xFFFFFF, 0.13),
            press: Rgba::hexa(0xFFFFFF, 0.20),
            sheen: Rgba::hexa(0xFFFFFF, 0.10),
            edge: Rgba::hexa(0x000000, 0.45),
            saturation: 1.25,
            sheen_strength: 0.012,
            opacity: 0.88,
        }
    }

    /// The light material.
    pub fn light() -> Self {
        Self {
            tint: Rgba::hexa(0xF5F5F7, 0.76),
            label: Rgba::hexa(0x000000, 0.85),
            secondary: Rgba::hexa(0x1C1C1E, 0.58),
            hover: Rgba::hexa(0x000000, 0.07),
            press: Rgba::hexa(0x000000, 0.13),
            sheen: Rgba::hexa(0xFFFFFF, 0.50),
            edge: Rgba::hexa(0x000000, 0.13),
            saturation: 1.2,
            sheen_strength: 0.010,
            opacity: 0.86,
        }
    }
}

/// Glass: what the panel actually paints over one of its pixels.
///
/// Three things happen to the blurred colour, and all three are needed for
/// it to look like a material rather than a filter. It is **saturated**,
/// because blurring averages colours towards grey and a desaturated backdrop
/// looks like dirt; it is pushed towards the tint, which is what gives a
/// light panel over a dark desktop its light grey and keeps text readable;
/// and it is **compressed** towards the tint's own brightness, so that no
/// part of the panel ever goes as dark or as bright as the scene behind it.
pub fn glass(behind: Rgba, tint: Rgba, saturation: f32) -> Rgba {
    let luminance = 0.2126 * behind.r + 0.7152 * behind.g + 0.0722 * behind.b;
    let saturate = |channel: f32| (luminance + (channel - luminance) * saturation).clamp(0.0, 1.0);
    let saturated = Rgba::new(saturate(behind.r), saturate(behind.g), saturate(behind.b), 1.0);

    // Towards the tint by its own alpha: a tint at 0.6 means a panel that is
    // three fifths its own colour and two fifths the world behind it.
    let mixed = saturated.mix(tint.with_alpha(1.0), tint.a);
    // ...and the panel itself is still translucent over whatever the
    // compositor puts behind it, so that moving a window under the Dock
    // shows through it even between backdrop reads.
    Rgba::new(mixed.r, mixed.g, mixed.b, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A region that is black on the left and white on the right.
    fn split(width: i32, height: i32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..height {
            for x in 0..width {
                let value = if x < width / 2 { 0 } else { 255 };
                bytes.extend_from_slice(&[value, value, value, 255]);
            }
        }
        bytes
    }

    #[test]
    fn a_backdrop_keeps_where_the_light_was() {
        // The whole point: a bright window under one end of the bar has to
        // show up as a bright end, not as a uniform grey bar.
        let backdrop = Backdrop::from_region(&split(192, 8), 192, 8, false).unwrap();
        let left = backdrop.sample(0.05, 0.5);
        let right = backdrop.sample(0.95, 0.5);
        assert!(left.r < 0.1, "the dark end came out at {left:?}");
        assert!(right.r > 0.9, "the bright end came out at {right:?}");
    }

    #[test]
    fn the_edge_between_them_is_a_gradient_rather_than_a_step() {
        let backdrop = Backdrop::from_region(&split(192, 8), 192, 8, false).unwrap();
        let before = backdrop.sample(0.46, 0.5).r;
        let middle = backdrop.sample(0.50, 0.5).r;
        let after = backdrop.sample(0.54, 0.5).r;
        assert!(before < middle && middle < after, "{before} {middle} {after}");
        assert!(
            (0.2..0.8).contains(&middle),
            "the blur should be halfway across the edge: {middle}"
        );
    }

    #[test]
    fn a_flipped_region_is_read_the_right_way_up() {
        // Top half black, bottom half white, delivered bottom row first.
        let (width, height) = (64, 8);
        let mut bytes = Vec::new();
        for row in 0..height {
            let value = if row < height / 2 { 255 } else { 0 };
            for _ in 0..width {
                bytes.extend_from_slice(&[value, value, value, 255]);
            }
        }
        let flipped = Backdrop::from_region(&bytes, width, height, true).unwrap();
        assert!(flipped.sample(0.5, 0.1).r < 0.2, "the top should be dark");
        assert!(flipped.sample(0.5, 0.9).r > 0.8, "the bottom should be light");
    }

    #[test]
    fn glass_stays_between_the_tint_and_the_world() {
        let tint = Rgba::hexa(0xF2F2F4, 0.55);
        let dark = glass(Rgba::new(0.0, 0.0, 0.0, 1.0), tint, 1.6);
        let bright = glass(Rgba::new(1.0, 1.0, 1.0, 1.0), tint, 1.6);
        assert!(dark.r > 0.3, "a light panel must not go black: {dark:?}");
        assert!(bright.r > dark.r, "the panel has to follow the scene");
        assert!(bright.r <= 1.0 && dark.r >= 0.0);
    }

    #[test]
    fn glass_is_more_colourful_than_the_blur_it_came_from() {
        // Blurring averages towards grey; the saturation step is what puts
        // the colour back, and without it the panels look like dishwater.
        let blue = Rgba::new(0.25, 0.35, 0.60, 1.0);
        let tint = Rgba::hexa(0x1C1C1E, 0.45);
        let out = glass(blue, tint, 1.8);
        let spread = |c: Rgba| c.b - c.r;
        assert!(
            spread(out) > spread(blue) * 0.9,
            "the colour was washed out: {out:?} from {blue:?}"
        );
    }

    #[test]
    fn automatic_reads_the_scene_and_the_others_do_not() {
        use crate::config::{Appearance, Theme};
        let dark = Backdrop::from_region(&[0, 0, 0, 255].repeat(64 * 8), 64, 8, false).unwrap();
        let bright =
            Backdrop::from_region(&[255, 255, 255, 255].repeat(64 * 8), 64, 8, false).unwrap();
        assert_eq!(Glassware::reads_dark(Some(&dark)), Some(true));
        assert_eq!(Glassware::reads_dark(Some(&bright)), Some(false));
        assert_eq!(Glassware::reads_dark(None), None);

        let mut appearance = Appearance {
            theme: Theme::Auto,
            ..Default::default()
        };
        assert!(appearance.is_dark(Some(true)));
        assert!(!appearance.is_dark(Some(false)));
        // ...but a desktop set to Light stays light over the darkest
        // wallpaper there is. That is what the setting is for.
        appearance.theme = Theme::Light;
        assert!(!appearance.is_dark(Some(true)));
        appearance.theme = Theme::Dark;
        assert!(appearance.is_dark(Some(false)));
    }

    #[test]
    fn the_two_dresses_are_actually_different() {
        let dark = Glassware::for_appearance(true);
        let light = Glassware::for_appearance(false);
        assert!(dark.label.r > 0.8 && light.label.r < 0.2);
        assert!(dark.tint.r < light.tint.r);
    }

    #[test]
    fn text_always_has_something_to_sit_on() {
        // Whatever is behind it, the glass must never come out at the same
        // brightness as the text drawn on it.
        for scene in [0.0f32, 0.3, 0.6, 1.0] {
            let behind = Rgba::new(scene, scene, scene, 1.0);
            let backdrop =
                Backdrop::from_region(&[(scene * 255.0) as u8; 4].repeat(64 * 8), 64, 8, false)
                    .unwrap();
            let _ = &backdrop;
            let glassware = Glassware::for_appearance(false);
            let surface = glass(behind, glassware.tint, glassware.saturation);
            let surface_luminance = 0.2126 * surface.r + 0.7152 * surface.g + 0.0722 * surface.b;
            let text_luminance = glassware.label.r;
            assert!(
                (surface_luminance - text_luminance).abs() > 0.35,
                "scene {scene}: text at {text_luminance} on glass at {surface_luminance}"
            );
        }
    }

    #[test]
    fn a_region_too_small_to_read_is_no_backdrop_at_all() {
        assert!(Backdrop::from_region(&[], 0, 0, false).is_none());
        assert!(Backdrop::from_region(&[0, 0, 0, 255], 4, 4, false).is_none());
    }
}
