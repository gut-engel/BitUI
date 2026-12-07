//! The menu bar and the Dock, drawn.
//!
//! Both are painted by the compositor on the CPU and uploaded once, exactly
//! like the window controls and the confirmation dialog: see
//! [`Painted`](crate::shell::painted::Painted). Neither is a client, neither
//! can be covered by one, and neither can fail to start.

use smithay::utils::{Logical, Point, Rectangle, Size};

use super::backdrop::{glass, Backdrop, Glassware};
use super::layout::{Item, Metrics, Module, Placed};
use super::status::Battery;
use crate::shell::controls::paint::Palette;
use crate::shell::draw::canvas::{Canvas, Corners, Rgba};
use crate::shell::draw::text::Font;

/// System green: a battery taking power in, and nothing else in the panels.
pub const CHARGING: Rgba = Rgba::new(0.188, 0.820, 0.345, 1.0);

/// The two faces the panels draw with.
pub struct Fonts<'a> {
    pub body: Option<&'a mut Font>,
    pub strong: Option<&'a mut Font>,
}

/// One thing in the bar, with everything about it that reaches the pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub item: Item,
    /// Bar-local, so that moving the bar does not repaint it.
    pub rect: Rectangle<i32, Logical>,
    /// What to write in it, empty for an item that is only an icon.
    pub text: String,
    /// Heavier face: the focused application's name, and nothing else.
    pub strong: bool,
}

/// Everything the menu bar's appearance depends on, and nothing else: two
/// of these that compare equal must produce identical pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarAppearance {
    pub width: i32,
    pub height: i32,
    /// Where a docked notch ends: nothing is drawn left of this, because the
    /// window controls are drawn there instead.
    pub left_inset: i32,
    pub cells: Vec<Cell>,
    pub hovered: Option<Item>,
    pub pressed: Option<Item>,
    pub battery: Option<Battery>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// Whether the glass came out dark, and so what colour its text is.
    pub on_dark: bool,
    /// Changes whenever the glass behind the bar is read again.
    pub backdrop: u32,
}

/// What a Dock tile stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockItem {
    /// The grid of everything installed, at the left-hand end — the one
    /// tile in the Dock that is not a window.
    Launchpad,
    Window(u32),
}

/// One Dock tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub item: DockItem,
    /// The icon the application installed, looked up from its `.desktop`
    /// entry. `None` falls back to the lettered tile below.
    pub icon: Option<String>,
    /// The letter drawn when there is no icon to draw.
    pub letter: String,
    /// Picked from the application's id, so an application keeps its colour
    /// from one launch to the next.
    pub hue: u16,
    pub focused: bool,
    pub minimized: bool,
    /// How much this tile is swollen by the pointer being near it, 0 to 1
    /// (see `shell::panel::layout::magnify`).
    pub lift: u8,
}

/// Everything the Dock's appearance depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockAppearance {
    pub width: i32,
    /// The whole surface, headroom included.
    pub height: i32,
    /// Transparent room above the pill for magnified icons to grow into
    /// (see `layout::Metrics::magnify_headroom`).
    pub headroom: i32,
    pub tiles: Vec<Tile>,
    pub hovered: Option<DockItem>,
    pub pressed: Option<DockItem>,
    pub on_dark: bool,
    pub backdrop: u32,
}

/// Paint the menu bar.
pub fn paint_bar(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    palette: &Palette,
    appearance: &BarAppearance,
    behind: Option<&Backdrop>,
    fonts: &mut Fonts<'_>,
) {
    canvas.clear();

    // The bar itself, but never under a docked notch: that strip belongs to
    // the window whose controls are in it, and the notch is painted in the
    // window's own colour. Drawing the bar there first and the notch over it
    // would put a hairline of bar along the notch's antialiased edge.
    let dress = Glassware::for_appearance(appearance.on_dark);
    let left = appearance.left_inset.max(0).min(appearance.width);
    let width = appearance.width - left;
    let surface = Rectangle::new(
        Point::from((left, 0)),
        Size::from((width, appearance.height)),
    );
    paint_glass(canvas, surface, 0, Corners::ALL, &dress, behind);

    // A light line along the top of the bar and a dark one along the bottom:
    // the two edges of a sheet of glass lying on the desktop. Without them
    // the bar has no thickness and reads as a region of the wallpaper.
    canvas.fill_rect(
        Rectangle::new(Point::from((left, 0)), Size::from((width, 1))),
        dress.sheen,
    );
    canvas.fill_rect(
        Rectangle::new(
            Point::from((left, appearance.height - 1)),
            Size::from((width, 1)),
        ),
        dress.edge,
    );

    for cell in &appearance.cells {
        paint_cell(canvas, metrics, palette, &dress, appearance, cell, fonts);
    }
}

fn paint_cell(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    palette: &Palette,
    dress: &Glassware,
    appearance: &BarAppearance,
    cell: &Cell,
    fonts: &mut Fonts<'_>,
) {
    // The highlight behind a hovered or pressed item: inset top and bottom,
    // so it reads as a chip in the bar rather than as a block of it.
    let highlight = if appearance.pressed == Some(cell.item) {
        Some(dress.press)
    } else if appearance.hovered == Some(cell.item) {
        Some(dress.hover)
    } else {
        None
    };
    if let Some(colour) = highlight {
        let inset = 2;
        canvas.rounded_rect_gradient(
            Rectangle::new(
                Point::from((cell.rect.loc.x, cell.rect.loc.y + inset)),
                Size::from((cell.rect.size.w, (cell.rect.size.h - inset * 2).max(1))),
            ),
            metrics.radius,
            Corners::ALL,
            colour,
            colour,
        );
    }

    let content = Rectangle::new(
        Point::from((cell.rect.loc.x + metrics.padding, cell.rect.loc.y)),
        Size::from((
            (cell.rect.size.w - metrics.padding * 2).max(0),
            cell.rect.size.h,
        )),
    );
    let middle = content.loc.y + content.size.h / 2;
    let glyph_box = Rectangle::new(
        Point::from((content.loc.x, middle - metrics.glyph / 2)),
        Size::from((metrics.glyph, metrics.glyph)),
    );

    match cell.item {
        Item::Mark => super::glyph::ghost(
            canvas,
            square(glyph_box, metrics.glyph),
            dress.label,
            // The eyes are the glass itself, so they stay holes in the ghost
            // whatever the bar happens to be lying on.
            dress.tint.with_alpha(1.0),
        ),
        Item::App | Item::Windows => {
            draw_text(canvas, fonts, &cell.text, content, metrics, dress.label, cell.strong)
        }
        Item::Status(Module::Clock) => {
            draw_text(canvas, fonts, &cell.text, content, metrics, dress.label, false)
        }
        Item::Status(Module::Wifi) => super::glyph::wifi(
            canvas,
            glyph_box,
            dress.label,
            appearance.wifi.unwrap_or(false),
        ),
        Item::Status(Module::Bluetooth) => super::glyph::bluetooth(
            canvas,
            glyph_box,
            dress.label,
            appearance.bluetooth.unwrap_or(false),
        ),
        Item::Status(Module::Controls) => {
            super::glyph::switches(canvas, square(glyph_box, metrics.glyph), dress.label)
        }
        Item::Status(Module::Battery) => {
            let battery = appearance.battery.unwrap_or(Battery {
                percent: 0,
                charging: false,
                full: false,
            });
            // The percentage, then the battery itself: the number is what is
            // read, and the icon is what is glanced at.
            let text_width = measure(fonts, &cell.text, metrics.text);
            draw_text(canvas, fonts, &cell.text, content, metrics, dress.secondary, false);
            let height = (metrics.glyph as f32 * 0.62).round() as i32;
            super::glyph::battery(
                canvas,
                Point::from((
                    content.loc.x + text_width + metrics.padding / 2,
                    middle - height / 2,
                )),
                height,
                battery.percent,
                battery.charging,
                dress.label,
                palette.close,
                CHARGING,
                // The bolt is cut out of the fill in the bar's own colour.
                dress.tint.with_alpha(1.0),
            );
        }
    }
}

/// Fill a panel's surface with glass: the blurred scene behind it, pushed
/// towards the panel's tint, with a vertical sheen over the top of it.
///
/// With no backdrop yet — the first frames of a session, or glass turned off
/// — it falls back to the tint alone, which is an ordinary translucent
/// panel. That is the only difference, and it lasts a twentieth of a second.
fn paint_glass(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    corners: Corners,
    dress: &Glassware,
    behind: Option<&Backdrop>,
) {
    let tint = dress.tint.with_alpha(dress.opacity);
    let Some(behind) = behind else {
        canvas.rounded_rect_gradient(rect, radius, corners, tint, tint);
        return;
    };
    let width = (rect.size.w - 1).max(1) as f32;
    let height = (rect.size.h - 1).max(1) as f32;
    canvas.rounded_rect_with(rect, radius, corners, |x, y| {
        let u = (x - rect.loc.x) as f32 / width;
        let v = (y - rect.loc.y) as f32 / height;
        let colour = glass(behind.sample(u, v), dress.tint, dress.saturation);
        // The sheen: brighter along the top edge, as light catches the lip
        // of a sheet of glass. Subtle — it is the gradient the eye reads,
        // not the brightness.
        let sheen = (1.0 - v).powf(2.5) * dress.sheen_strength;
        Rgba::new(
            (colour.r + sheen).min(1.0),
            (colour.g + sheen).min(1.0),
            (colour.b + sheen).min(1.0),
            dress.opacity,
        )
    });
}

/// A square of `side`, aligned to the middle of `box_`.
fn square(box_: Rectangle<i32, Logical>, side: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(
        Point::from((box_.loc.x, box_.loc.y + (box_.size.h - side) / 2)),
        Size::from((side, side)),
    )
}

fn measure(fonts: &mut Fonts<'_>, text: &str, size: i32) -> i32 {
    fonts
        .body
        .as_mut()
        .map_or(0, |font| font.measure(text, size as f32))
}

fn draw_text(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts<'_>,
    text: &str,
    content: Rectangle<i32, Logical>,
    metrics: &Metrics,
    colour: Rgba,
    strong: bool,
) {
    if text.is_empty() {
        return;
    }
    let size = metrics.text as f32;
    // Centred on the band rather than sat on a baseline from the top: the
    // bar is short, and a one-pixel error is visible across its whole width.
    let font = if strong {
        fonts.strong.as_deref_mut().or(fonts.body.as_deref_mut())
    } else {
        fonts.body.as_deref_mut()
    };
    let Some(font) = font else {
        return;
    };
    let ascent = font.ascent(size);
    let baseline = content.loc.y + (content.size.h + ascent.round() as i32) / 2 - 1;
    font.draw(canvas, content.loc.x, baseline, text, size, colour);
}

/// How wide a bar item's content is, which is the one thing the layout
/// cannot work out for itself.
pub fn content_width(
    item: Item,
    text: &str,
    metrics: &Metrics,
    fonts: &mut Fonts<'_>,
) -> i32 {
    match item {
        Item::Mark | Item::Status(Module::Wifi) | Item::Status(Module::Bluetooth) => metrics.glyph,
        Item::Status(Module::Controls) => metrics.glyph,
        Item::Status(Module::Battery) => {
            let height = (metrics.glyph as f32 * 0.62).round() as i32;
            let icon = (height as f32 * 1.95).round() as i32 + 2;
            measure(fonts, text, metrics.text) + metrics.padding / 2 + icon
        }
        Item::App | Item::Windows | Item::Status(Module::Clock) => {
            let font = if matches!(item, Item::App) {
                fonts.strong.as_deref_mut().or(fonts.body.as_deref_mut())
            } else {
                fonts.body.as_deref_mut()
            };
            font.map_or(0, |font| font.measure(text, metrics.text as f32))
        }
    }
}

/// Paint the Dock: a pill with one tile per window.
pub fn paint_dock(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    appearance: &DockAppearance,
    behind: Option<&Backdrop>,
    icons: &mut super::apps::IconCache,
    fonts: &mut Fonts<'_>,
) {
    canvas.clear();
    let dress = Glassware::for_appearance(appearance.on_dark);

    // The pill sits at the bottom of the surface; everything above it is
    // headroom for the icons that are swelling under the pointer.
    let pill = Rectangle::new(
        Point::from((0, appearance.headroom)),
        Size::from((
            appearance.width,
            (appearance.height - appearance.headroom).max(1),
        )),
    );
    let radius = (pill.size.h as f32 * 0.34).round() as i32;

    // The Dock floats, so it carries its own shadow: a few rounded rects,
    // each fainter and larger than the last, which at this size is
    // indistinguishable from a blurred one and costs a few thousand pixels
    // rather than a second buffer.
    for step in (1..=3).rev() {
        let spread = step * 2;
        let shadow = Rectangle::new(
            Point::from((pill.loc.x - spread / 2, pill.loc.y - spread / 2 + 2)),
            Size::from((pill.size.w + spread, pill.size.h + spread)),
        );
        let alpha = 0.05 / step as f32;
        canvas.rounded_rect_gradient(
            shadow,
            radius + spread / 2,
            Corners::ALL,
            Rgba::hexa(0x000000, alpha),
            Rgba::hexa(0x000000, alpha),
        );
    }

    paint_glass(canvas, pill, radius, Corners::ALL, &dress, behind);
    // The rim: a bright hairline inside the top of the pill and a dark one
    // around all of it, which is what makes a piece of glass look thick.
    canvas.rounded_rect_stroke(pill, radius, Corners::ALL, 1.0, dress.edge);
    canvas.rounded_rect_stroke(
        Rectangle::new(
            Point::from((pill.loc.x + 1, pill.loc.y + 1)),
            Size::from((pill.size.w - 2, pill.size.h - 2)),
        ),
        radius - 1,
        Corners::ALL,
        1.0,
        dress.sheen,
    );

    let placed = super::layout::lay_out_dock(
        metrics,
        pill,
        &appearance.tiles.iter().map(|tile| tile.item).collect::<Vec<_>>(),
    );
    for (tile, placed) in appearance.tiles.iter().zip(placed) {
        paint_tile(canvas, metrics, &dress, appearance, tile, placed, icons, fonts);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_tile(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    dress: &Glassware,
    appearance: &DockAppearance,
    tile: &Tile,
    placed: Placed<DockItem>,
    icons: &mut super::apps::IconCache,
    fonts: &mut Fonts<'_>,
) {
    // The icon, and a strip under it for the running dot — which is what
    // says a window is there at all, and has to be clear of the icon rather
    // than overlapping its corner.
    let strip = (metrics.tile as f32 * 0.17).round().max(3.0) as i32;
    let dot = (strip as f32 * 0.34).max(1.5);
    let base = (placed.rect.size.h - strip).max(1);

    // Magnification: the tile under the pointer and its neighbours swell,
    // and they grow *upwards* out of the Dock rather than pushing their
    // neighbours sideways — the Dock's own pill is a fixed size, and a row
    // that reflowed under the pointer would be impossible to aim at.
    let lift = super::layout::lift_fraction(tile.lift);
    let side = base + (base as f32 * 0.34 * lift).round() as i32;
    let rect = Rectangle::new(
        Point::from((
            placed.rect.loc.x + (placed.rect.size.w - side) / 2,
            placed.rect.loc.y + base - side,
        )),
        Size::from((side, side)),
    );

    let pressed = appearance.pressed == Some(tile.item);
    let radius = (side as f32 * 0.24).round() as i32;

    if tile.item == DockItem::Launchpad {
        paint_launchpad(canvas, rect, radius, dress, pressed);
        return;
    }

    // The application's own icon if it installed one.
    let drawn = tile
        .icon
        .as_ref()
        .and_then(|name| icons.get(name, side).map(|icon| icon.pixels.clone()));
    match drawn {
        Some(pixels) => {
            canvas.blend_rgba(
                rect.loc.x,
                rect.loc.y,
                side,
                side,
                &pixels,
                if tile.minimized { 0.55 } else { 1.0 },
            );
            if pressed {
                // Pressed icons darken: there is nothing else to show that
                // the click landed on an icon BitUI did not draw.
                canvas.rounded_rect_gradient(
                    rect,
                    radius,
                    Corners::ALL,
                    Rgba::hexa(0x000000, 0.22),
                    Rgba::hexa(0x000000, 0.22),
                );
            }
        }
        // Nothing installed an icon: a lettered tile, as before.
        None => {
            let face = hue_colour(tile.hue, appearance.on_dark);
            let face = if tile.minimized {
                face.mix(dress.tint.with_alpha(1.0), 0.55)
            } else {
                face
            };
            let face = if pressed {
                face.darken(0.18)
            } else if appearance.hovered == Some(tile.item) {
                face.lighten(0.12)
            } else {
                face
            };
            canvas.rounded_rect_gradient(rect, radius, Corners::ALL, face.lighten(0.08), face);
            canvas.rounded_rect_stroke(rect, radius, Corners::ALL, 1.0, dress.edge.with_alpha(0.25));
            if let Some(font) = fonts.strong.as_deref_mut().or(fonts.body.as_deref_mut()) {
                let size = side as f32 * 0.46;
                let width = font.measure(&tile.letter, size);
                let ascent = font.ascent(size);
                font.draw(
                    canvas,
                    rect.loc.x + (side - width) / 2,
                    rect.loc.y + (side + ascent.round() as i32) / 2 - 1,
                    &tile.letter,
                    size,
                    Rgba::hexa(0xFFFFFF, 0.92),
                );
            }
        }
    }

    // Launchpad is not a window, so it has no running dot: the dot means
    // "this application is open", and the grid never is.
    if tile.item == DockItem::Launchpad {
        return;
    }

    // The focused window's dot is solid; every other window gets a faint
    // one. A Dock that only marked "running" would say nothing about which
    // window the keyboard is talking to.
    let colour = if tile.focused {
        dress.label
    } else {
        dress.label.with_alpha(dress.label.a * 0.35)
    };
    canvas.fill_circle(
        placed.rect.loc.x as f32 + placed.rect.size.w as f32 / 2.0,
        (placed.rect.loc.y + base) as f32 + strip as f32 / 2.0,
        dot,
        colour,
    );
}

/// The Launchpad tile: a pale slab with a grid of coloured keys on it.
///
/// Drawn rather than loaded, because it stands for BitUI's own grid and no
/// icon theme has one — and because it is the tile that must look the same
/// on every machine the desktop is installed on.
fn paint_launchpad(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    dress: &Glassware,
    pressed: bool,
) {
    let slab = if dress.label.r > 0.5 {
        // On a dark Dock the slab is a dark slate, so the keys show.
        Rgba::hexa(0x3A3A3C, 0.92)
    } else {
        Rgba::hexa(0xF2F2F7, 0.96)
    };
    let slab = if pressed { slab.darken(0.14) } else { slab };
    canvas.rounded_rect_gradient(rect, radius, Corners::ALL, slab.lighten(0.05), slab);
    canvas.rounded_rect_stroke(rect, radius, Corners::ALL, 1.0, dress.edge.with_alpha(0.22));

    // Nine keys in three rows, in the colours of the window controls and
    // the accents BitUI uses elsewhere: it should read as *this* desktop's
    // grid rather than as a generic nine-square icon.
    const KEYS: [u32; 9] = [
        0xFF5F57, 0xFEBC2E, 0x28C840, 0x0A84FF, 0xBF5AF2, 0xFF9F0A, 0x30D158, 0x64D2FF, 0xFF375F,
    ];
    let inset = (rect.size.w as f32 * 0.17).round() as i32;
    let span = rect.size.w - inset * 2;
    let gap = (span as f32 * 0.14).round() as i32;
    let key = ((span - gap * 2) / 3).max(1);
    let key_radius = (key as f32 * 0.28).round().max(1.0) as i32;
    for (index, colour) in KEYS.iter().enumerate() {
        let column = index as i32 % 3;
        let row = index as i32 / 3;
        let at = Rectangle::new(
            Point::from((
                rect.loc.x + inset + column * (key + gap),
                rect.loc.y + inset + row * (key + gap),
            )),
            Size::from((key, key)),
        );
        let colour = Rgba::hexa(*colour, 0.95);
        canvas.rounded_rect_gradient(at, key_radius, Corners::ALL, colour.lighten(0.10), colour);
    }
}

/// A tile's colour, from a number that came from the application's id.
///
/// Hue only: every tile gets the same saturation and lightness, so a Dock of
/// eight applications reads as one row rather than as eight stickers.
pub fn hue_colour(hue: u16, dark: bool) -> Rgba {
    let h = (hue % 360) as f32 / 60.0;
    // Deep enough that white text sits on any of them: a pale yellow tile
    // with a white initial on it is unreadable, and yellow is the hue that
    // goes pale first.
    let (saturation, value) = if dark { (0.55, 0.70) } else { (0.62, 0.76) };
    let c = value * saturation;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = value - c;
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Rgba::new(r + m, g + m, b + m, 1.0)
}

/// The number a tile's colour comes from: stable for an application, and
/// spread out enough that two applications side by side rarely match.
pub fn hue_for(app_id: &str) -> u16 {
    // FNV-1a, for a short stable hash with no dependency.
    let mut hash: u32 = 0x811c9dc5;
    for byte in app_id.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    (hash % 360) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_application_keeps_its_colour() {
        assert_eq!(hue_for("org.bitui.Probe"), hue_for("org.bitui.Probe"));
        assert_ne!(hue_for("ghostty"), hue_for("firefox"));
    }

    #[test]
    fn every_hue_produces_a_colour_in_range() {
        for hue in (0..360).step_by(7) {
            for dark in [false, true] {
                let colour = hue_colour(hue, dark);
                for channel in [colour.r, colour.g, colour.b] {
                    assert!(
                        (0.0..=1.0).contains(&channel),
                        "hue {hue} produced {colour:?}"
                    );
                }
                assert_eq!(colour.a, 1.0);
            }
        }
    }

    #[test]
    fn tiles_are_bright_enough_to_carry_white_text() {
        // The initial is drawn in white, so no tile may come out pale.
        for hue in (0..360).step_by(11) {
            let colour = hue_colour(hue, false);
            let luminance = 0.2126 * colour.r + 0.7152 * colour.g + 0.0722 * colour.b;
            assert!(luminance < 0.75, "hue {hue} is too pale for white text");
        }
    }
}
