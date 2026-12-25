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

/// Draw an application's icon the way an application icon is drawn.
///
/// Straight sides, continuous corners, a shadow under it and no rim around
/// it. The Dock used to lay the artwork on a translucent rounded box and
/// outline the box, which is why every icon read as a sticker stuck to a
/// tile rather than as an icon.
///
/// Two kinds of artwork arrive here and they cannot be treated the same.
/// A finished application icon already fills its square, so it is simply
/// cut to shape. Most icons on a Linux desktop are not that: they are a
/// glyph floating on transparency, and cutting *those* to shape does
/// nothing at all, leaving a symbol hanging in the Dock beside solid
/// icons. Those get a plate in their own colour to sit on.
#[allow(clippy::too_many_arguments)]
pub fn paint_app_icon(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    pixels: &[u8],
    coverage: f32,
    tint: (u8, u8, u8),
    alpha: f32,
) {
    let side = rect.size.w.min(rect.size.h);
    icon_shadow(canvas, rect, radius, alpha);

    if coverage >= super::apps::FILLS_THE_SQUARE {
        canvas.blend_rgba_squircle(rect, radius, pixels, alpha);
    } else {
        let base = Rgba::new(
            tint.0 as f32 / 255.0,
            tint.1 as f32 / 255.0,
            tint.2 as f32 / 255.0,
            alpha,
        );
        // Lifted off black and pulled back from white: a plate has to read
        // as a surface at both ends of the range.
        let base = base.mix(Rgba::new(0.5, 0.52, 0.56, alpha), 0.28);
        canvas.squircle_with(rect, radius, Corners::ALL, |_, y| {
            let down = (y - rect.loc.y) as f32 / side.max(1) as f32;
            base.lighten(0.10 * (1.0 - down)).darken(0.10 * down)
        });
        let inset = (side as f32 * 0.17).round() as i32;
        let inner = side - inset * 2;
        if inner > 0 {
            let scaled = super::apps::resample(pixels, side, inner);
            canvas.blend_rgba(
                rect.loc.x + inset,
                rect.loc.y + inset,
                inner,
                inner,
                &scaled,
                alpha,
            );
        }
    }

    // A gloss along the top, the way a physical object catches the light.
    // Very slight: enough to give the shape a direction.
    canvas.squircle_with(rect, radius, Corners::ALL, |_, y| {
        let down = (y - rect.loc.y) as f32 / side.max(1) as f32;
        let strength = (1.0 - down * 3.0).max(0.0) * 0.07 * alpha;
        Rgba::hexa(0xFFFFFF, strength)
    });
}

/// A soft drop shadow under an application icon.
///
/// What separates an icon from the Dock's glass behind it. Drawn as a few
/// squircles of the same shape, each a little larger and fainter, offset
/// downwards — cheap, and at this size indistinguishable from a blur.
fn icon_shadow(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    alpha: f32,
) {
    const RINGS: i32 = 3;
    for ring in (1..=RINGS).rev() {
        let grow = ring;
        let shadow = Rectangle::new(
            Point::from((rect.loc.x - grow, rect.loc.y - grow + ring + 1)),
            Size::from((rect.size.w + grow * 2, rect.size.h + grow * 2)),
        );
        let strength = 0.07 * alpha / ring as f32;
        canvas.squircle_with(shadow, radius + grow, Corners::ALL, |_, _| {
            Rgba::hexa(0x000000, strength)
        });
    }
}

/// The tile for an application that installed no icon.
///
/// It has to sit in a Dock beside real application icons without
/// looking like a placeholder, which a flat square with a letter on it
/// very much does. Real icons are lit: brighter across the top, deeper
/// at the bottom, with a bright lip just inside the top edge where the
/// surface turns. This does the same three things, at a strength that
/// reads at Dock size without becoming a glass button from 2008.
pub fn paint_lettered_tile(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    face: Rgba,
    letter: &str,
) {
    let side = rect.size.w.max(1);
    icon_shadow(canvas, rect, radius, 1.0);

    // The body. A touch of colour shift as well as brightness, because
    // a face lit from above goes slightly warmer at the top rather
    // than simply paler.
    canvas.squircle_with(rect, radius, Corners::ALL, |_, y| {
        let down = (y - rect.loc.y) as f32 / side as f32;
        // Eased, so the gradient has no visible middle.
        let eased = down * down * (3.0 - 2.0 * down);
        face.lighten(0.14 * (1.0 - eased)).darken(0.10 * eased)
    });

    // The lip: a bright band just inside the top edge, fading out over
    // the first fifth of the tile. Cut to the same squircle, so it
    // follows the corners instead of ending in two bright points.
    let lip = (side / 5).max(1);
    let band = Rectangle::new(rect.loc, Size::from((side, lip)));
    canvas.squircle_with(band, radius, Corners::TOP, |_, y| {
        let down = (y - rect.loc.y) as f32 / lip as f32;
        Rgba::hexa(0xFFFFFF, 0.16 * (1.0 - down) * (1.0 - down))
    });

    // A hairline inside the edge, so the tile has a boundary of its
    // own against a bright wallpaper rather than melting into it.
    canvas.squircle_stroke(rect, radius, Corners::ALL, 1.0, Rgba::hexa(0x000000, 0.18));

    let Some(font) = fonts.strong.as_deref_mut().or(fonts.body.as_deref_mut()) else {
        return;
    };
    let size = side as f32 * 0.44;
    let width = font.measure(letter, size);
    let ascent = font.ascent(size);
    let x = rect.loc.x + (side - width) / 2;
    let y = rect.loc.y + (side + ascent.round() as i32) / 2 - 1;
    // Set into the face rather than laid on it: one dark pixel below
    // carries the letter over the lighter top of the gradient.
    font.draw(canvas, x, y + 1, letter, size, Rgba::hexa(0x000000, 0.22));
    font.draw(canvas, x, y, letter, size, Rgba::hexa(0xFFFFFF, 0.96));
}

/// The Settings icon: a gear on a graphite face.
///
/// Drawn rather than installed, like the terminal's, so BitUI's own
/// programs look the same on a machine with no icon theme at all —
/// which is most of them until something else is installed. A gear
/// says "settings" in every desktop there has ever been, so there is
/// nothing to invent here beyond drawing it properly.
fn paint_settings_icon(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    pressed: bool,
) {
    use std::f32::consts::TAU;

    let dim = if pressed { 0.82 } else { 1.0 };
    let side = rect.size.w.min(rect.size.h) as f32;

    icon_shadow(canvas, rect, radius, 1.0);
    // Graphite, lighter at the top: the same lighting every other
    // icon on this desktop is drawn with.
    canvas.squircle_with(rect, radius, Corners::ALL, |_, y| {
        let down = (y - rect.loc.y) as f32 / rect.size.h.max(1) as f32;
        let eased = down * down * (3.0 - 2.0 * down);
        let value = (0.42 - eased * 0.16) * dim;
        Rgba::new(value, value, value + 0.02 * dim, 1.0)
    });
    canvas.squircle_with(
        Rectangle::new(rect.loc, Size::from((rect.size.w, (side / 5.0) as i32))),
        radius,
        Corners::TOP,
        |_, y| {
            let down = (y - rect.loc.y) as f32 / (side / 5.0).max(1.0);
            Rgba::hexa(0xFFFFFF, 0.14 * (1.0 - down) * (1.0 - down))
        },
    );

    let cx = rect.loc.x as f32 + rect.size.w as f32 / 2.0;
    let cy = rect.loc.y as f32 + rect.size.h as f32 / 2.0;
    let face = Rgba::new(0.96 * dim, 0.96 * dim, 0.98 * dim, 1.0);

    // The teeth, as spokes around the rim. Eight is what reads as a
    // gear at Dock size; more becomes a sunburst and fewer a star.
    const TEETH: usize = 8;
    let outer = side * 0.34;
    let inner = side * 0.235;
    let tooth = (side * 0.085).max(2.0);
    for index in 0..TEETH {
        let angle = TAU * index as f32 / TEETH as f32;
        let (sin, cos) = angle.sin_cos();
        canvas.stroke_line(
            cx + cos * inner,
            cy + sin * inner,
            cx + cos * outer,
            cy + sin * outer,
            tooth,
            face,
        );
    }
    // The body, and the hole through it.
    canvas.fill_circle(cx, cy, side * 0.235, face);
    canvas.fill_circle(cx, cy, side * 0.095, Rgba::new(0.30 * dim, 0.30 * dim, 0.32 * dim, 1.0));
}

/// The corner radius of an application icon, as a share of its side.
///
/// Apple's own icon grid puts the radius at about 0.225 of the icon
/// body, but that describes a continuous corner whose curvature eases
/// in over a longer run of the edge than this construction uses:
/// BitUI keeps the edges straight and turns the corner inside a box
/// of exactly this radius. Matching the number therefore undershoots
/// the look, and the corner reads as a rounded rectangle. A larger
/// radius starts the curve earlier and lands where the eye expects.
const ICON_RADIUS: f32 = 0.30;

/// That radius in pixels, for an icon of this side.
pub fn icon_radius(side: i32) -> i32 {
    (side as f32 * ICON_RADIUS).round() as i32
}

/// `text` shortened until it fits in `room`, with an ellipsis if
/// anything was dropped.
///
/// Every panel surface that draws a label it did not choose the width
/// of needs this. A label that does not fit does not simply look
/// wrong: it is drawn straight over whatever is beside it, which is
/// how "Do Not Disturb" ended up across its neighbour in the Control
/// Centre. Shortening is the lesser loss.
pub fn fit(font: &mut Font, text: &str, size: f32, room: i32) -> String {
    if room <= 0 {
        return String::new();
    }
    if font.measure(text, size) <= room {
        return text.to_string();
    }
    let mut short = text.to_string();
    while !short.is_empty() {
        short.pop();
        let mut candidate = short.clone();
        candidate.push('…');
        if font.measure(&candidate, size) <= room {
            return candidate;
        }
    }
    String::new()
}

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

/// BitUI's terminal icon: a dark squircle with a prompt on it.
///
/// Drawn rather than loaded. The terminal is part of the compositor, so
/// it installs no `.desktop` file and there is no icon on disk to find.
fn paint_terminal_icon(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    pressed: bool,
) {
    let dim = if pressed { 0.82 } else { 1.0 };
    let side = rect.size.w.min(rect.size.h);

    icon_shadow(canvas, rect, radius, 1.0);
    // Near-black, a shade lighter at the top, the way a real icon is lit.
    canvas.squircle_with(rect, radius, Corners::ALL, |_, y| {
        let down = y as f32 / rect.size.h.max(1) as f32;
        let value = (0.16 - down * 0.07) * dim;
        Rgba::new(value, value, value + 0.012 * dim, 1.0)
    });

    // The prompt: a chevron and a cursor bar, in the green a terminal
    // prompt is.
    let green = Rgba::new(0.32 * dim, 0.84 * dim, 0.45 * dim, 1.0);
    let unit = (side as f32 / 14.0).max(1.0);
    let thickness = unit.max(1.5);
    let left = rect.loc.x as f32 + side as f32 * 0.26;
    let middle = rect.loc.y as f32 + rect.size.h as f32 * 0.5;
    let reach = side as f32 * 0.16;

    canvas.stroke_line(left, middle - reach, left + reach, middle, thickness, green);
    canvas.stroke_line(left + reach, middle, left, middle + reach, thickness, green);
    let bar = Rectangle::new(
        Point::from((
            (left + reach * 1.9).round() as i32,
            (middle + reach * 0.55).round() as i32,
        )),
        Size::from(((reach * 1.5).round() as i32, thickness.round().max(1.0) as i32)),
    );
    canvas.rounded_rect_with(bar, 0, Corners::ALL, |_, _| green);
}

/// A BitUI program that ships no icon file, because it ships no
/// `.desktop` file either: it is part of the desktop, not installed into
/// it. Its icon is drawn instead of loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Terminal,
    Settings,
}

/// One Dock tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub item: DockItem,
    /// Set when this is one of BitUI's own programs.
    pub builtin: Option<Builtin>,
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
    let radius = icon_radius(side);

    if tile.item == DockItem::Launchpad {
        paint_launchpad(canvas, rect, radius, pressed);
        return;
    }
    if tile.builtin == Some(Builtin::Terminal) {
        paint_terminal_icon(canvas, rect, radius, pressed);
        return;
    }
    if tile.builtin == Some(Builtin::Settings) {
        paint_settings_icon(canvas, rect, radius, pressed);
        return;
    }

    // The application's own icon if it installed one.
    let drawn = tile.icon.as_ref().and_then(|name| {
        icons
            .get(name, side)
            .map(|icon| (icon.pixels.clone(), icon.coverage, icon.tint))
    });
    match drawn {
        Some((pixels, coverage, tint)) => {
            let alpha = if tile.minimized { 0.50 } else { 1.0 };
            paint_app_icon(canvas, rect, radius, &pixels, coverage, tint, alpha);
            if pressed {
                canvas.squircle_with(rect, radius, Corners::ALL, |_, _| {
                    Rgba::hexa(0x000000, 0.30)
                });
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
            paint_lettered_tile(canvas, fonts, rect, radius, face, &tile.letter);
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

/// The Launchpad tile: a dark rounded slab with a grid of rounded square
/// app icons on it, in the style of the macOS Launchpad.
///
/// Drawn rather than loaded, because it stands for BitUI's own grid and no
/// icon theme has one — and because it is the tile that must look the same
/// on every machine the desktop is installed on.
fn paint_launchpad(
    canvas: &mut Canvas<'_>,
    rect: Rectangle<i32, Logical>,
    radius: i32,
    pressed: bool,
) {
    let slab = Rgba::hex(0x000000).with_alpha(0.45);
    let slab = if pressed { slab.darken(0.14) } else { slab };
    canvas.rounded_rect_gradient(rect, radius, Corners::ALL, slab.lighten(0.08), slab);
    canvas.rounded_rect_stroke(rect, radius, Corners::ALL, 1.0, Rgba::hexa(0xFFFFFF, 0.10));

    // A grid of rounded squares in macOS system colours, representing the
    // apps that Live in Launchpad. Nine keys in three rows.
    const KEYS: [u32; 9] = [
        0xFF3B30, 0xFFCC00, 0x34C759, 0x007AFF, 0xAF52DE, 0xFF9500, 0x30D158, 0x00A2FF, 0xFF2D55,
    ];
    let inset = (rect.size.w as f32 * 0.14).round() as i32;
    let span = rect.size.w - inset * 2;
    let gap = (span as f32 * 0.12).round() as i32;
    let key = ((span - gap * 2) / 3).max(1);
    let key_radius = (key as f32 * 0.26).round().max(1.0) as i32;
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
        let colour = Rgba::hex(*colour);
        let face = colour.with_alpha(0.92);
        canvas.rounded_rect_gradient(at, key_radius, Corners::ALL, face.lighten(0.12), face);
        canvas.rounded_rect_stroke(at, key_radius, Corners::ALL, 1.0, Rgba::hexa(0xFFFFFF, 0.18));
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

    /// A solid block of colour: artwork that already fills its square.
    fn solid(side: i32, rgb: (u8, u8, u8)) -> Vec<u8> {
        let mut pixels = vec![0u8; (side * side * 4) as usize];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[rgb.0, rgb.1, rgb.2, 255]);
        }
        pixels
    }

    /// A small shape floating on transparency: what most Linux icons are.
    fn glyph(side: i32, rgb: (u8, u8, u8)) -> Vec<u8> {
        let mut pixels = vec![0u8; (side * side * 4) as usize];
        let (lo, hi) = (side / 3, side * 2 / 3);
        for y in lo..hi {
            for x in lo..hi {
                let i = ((y * side + x) * 4) as usize;
                pixels[i..i + 4].copy_from_slice(&[rgb.0, rgb.1, rgb.2, 255]);
            }
        }
        pixels
    }

    /// The two kinds of artwork have to be told apart, because the right
    /// treatment for one is the wrong treatment for the other.
    #[test]
    fn a_full_icon_and_a_bare_glyph_are_told_apart() {
        let side = 64;
        let (full, _) = super::super::apps::survey(&solid(side, (200, 40, 40)));
        let (sparse, tint) = super::super::apps::survey(&glyph(side, (0, 120, 255)));
        assert!(full >= FILLS_THE_SQUARE_REF, "solid artwork measured {full}");
        assert!(sparse < FILLS_THE_SQUARE_REF, "a bare glyph measured {sparse}");
        // The tint is the glyph's colour, not an average with the
        // transparent background — a plate tinted by the emptiness around
        // the symbol would come out grey for every icon.
        assert!(tint.2 > 200 && tint.0 < 40, "the tint came out {tint:?}");
    }

    const FILLS_THE_SQUARE_REF: f32 = super::super::apps::FILLS_THE_SQUARE;

    /// A sparse glyph must end up on a plate that reaches the edges of the
    /// tile. Without it the symbol floats, which is the thing that makes a
    /// Linux dock look unlike a macOS one.
    #[test]
    fn a_bare_glyph_is_given_a_plate_to_sit_on() {
        let side = 64;
        let mut data = vec![0u8; (side * side * 4) as usize];
        let rect = Rectangle::new(Point::from((0, 0)), Size::from((side, side)));
        let pixels = glyph(side, (0, 120, 255));
        let (coverage, tint) = super::super::apps::survey(&pixels);
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            paint_app_icon(&mut canvas, rect, 15, &pixels, coverage, tint, 1.0);
        }
        let canvas = Canvas::new(&mut data, side, side).unwrap();
        // The middle of each edge is well outside the glyph, so anything
        // opaque there is the plate.
        for (x, y) in [(side / 2, 1), (side / 2, side - 2), (1, side / 2)] {
            let pixel = canvas.pixel(x, y).unwrap();
            assert!(pixel.a > 0.9, "no plate at ({x},{y}): alpha {}", pixel.a);
        }
        // And the corner is still cut away.
        assert!(canvas.pixel(0, 0).unwrap().a < 0.35, "the plate has a square corner");
    }

    /// Finished artwork is cut to shape and otherwise left alone: no plate
    /// is invented behind it and no rim is drawn around it.
    #[test]
    fn finished_artwork_is_only_cut_to_shape() {
        let side = 64;
        let mut data = vec![0u8; (side * side * 4) as usize];
        let rect = Rectangle::new(Point::from((0, 0)), Size::from((side, side)));
        let pixels = solid(side, (220, 50, 40));
        let (coverage, tint) = super::super::apps::survey(&pixels);
        {
            let mut canvas = Canvas::new(&mut data, side, side).unwrap();
            paint_app_icon(&mut canvas, rect, 15, &pixels, coverage, tint, 1.0);
        }
        let canvas = Canvas::new(&mut data, side, side).unwrap();
        assert!(canvas.pixel(0, 0).unwrap().a < 0.35, "the icon kept a square corner");
        let middle = canvas.pixel(side / 2, side / 2).unwrap();
        assert!(middle.r > 0.80 && middle.b < 0.30, "the artwork was recoloured: {middle:?}");
    }

    /// Pixels, how much of the square they cover, and their average
    /// colour: everything `paint_app_icon` needs about one icon.
    type Artwork = (Vec<u8>, f32, (u8, u8, u8));

    /// Renders real system icons through the Dock's own painter, for a
    /// person to look at. Skipped where the machine has no icon theme.
    #[test]
    fn the_dock_icons_render_for_review() {
        let side = 96;
        let gap = 16;
        let names = [
            "firefox", "ark", "assistant", "calf", "org.kde.dolphin", "code",
        ];
        let mut found: Vec<Artwork> = Vec::new();
        let mut cache = super::super::apps::IconCache::default();
        for name in names {
            if let Some(icon) = cache.get(name, side) {
                found.push((icon.pixels.clone(), icon.coverage, icon.tint));
            }
        }
        if found.is_empty() {
            eprintln!("no system icons found; skipping the review render");
            return;
        }
        let width = (side + gap) * found.len() as i32 + gap;
        let height = side + gap * 2;
        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            // A mid grey behind, so the shadow and the edges are visible.
            canvas.rounded_rect_gradient(
                Rectangle::new(Point::from((0, 0)), Size::from((width, height))),
                0,
                Corners::ALL,
                Rgba::new(0.17, 0.18, 0.20, 1.0),
                Rgba::new(0.17, 0.18, 0.20, 1.0),
            );
            for (index, (pixels, coverage, tint)) in found.iter().enumerate() {
                let x = gap + index as i32 * (side + gap);
                let rect = Rectangle::new(Point::from((x, gap)), Size::from((side, side)));
                let radius = icon_radius(side);
                paint_app_icon(&mut canvas, rect, radius, pixels, *coverage, *tint, 1.0);
            }
        }
        bitui_draw::canvas::dump_reference_image("dock-icons", &data, width, height);
    }

    /// The tiles for applications that installed no icon, at every
    /// hue, for a person to look at beside the real ones above.
    #[test]
    fn the_lettered_tiles_render_for_review() {
        let Some(mut font) = bitui_draw::text::Font::discover_strong(None)
            .or_else(|| bitui_draw::text::Font::discover(None))
        else {
            eprintln!("no font; skipping the review render");
            return;
        };
        let side = 96;
        let gap = 16;
        let letters = ["A", "B", "F", "M", "W", "8"];
        let width = (side + gap) * letters.len() as i32 + gap;
        let height = side + gap * 2;
        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            canvas.rounded_rect_gradient(
                Rectangle::new(Point::from((0, 0)), Size::from((width, height))),
                0,
                Corners::ALL,
                Rgba::new(0.17, 0.18, 0.20, 1.0),
                Rgba::new(0.17, 0.18, 0.20, 1.0),
            );
            let mut fonts = Fonts {
                body: None,
                strong: Some(&mut font),
            };
            for (index, letter) in letters.iter().enumerate() {
                let x = gap + index as i32 * (side + gap);
                let rect = Rectangle::new(Point::from((x, gap)), Size::from((side, side)));
                let radius = icon_radius(side);
                let face = hue_colour((index as u16 * 59) % 360, true);
                paint_lettered_tile(&mut canvas, &mut fonts, rect, radius, face, letter);
            }
        }
        bitui_draw::canvas::dump_reference_image("lettered-tiles", &data, width, height);
    }

    /// BitUI's own icons, for a person to look at.
    #[test]
    fn the_builtin_icons_render_for_review() {
        let side = 96;
        let gap = 16;
        let width = (side + gap) * 2 + gap;
        let height = side + gap * 2;
        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).unwrap();
            canvas.rounded_rect_gradient(
                Rectangle::new(Point::from((0, 0)), Size::from((width, height))),
                0,
                Corners::ALL,
                Rgba::new(0.17, 0.18, 0.20, 1.0),
                Rgba::new(0.17, 0.18, 0.20, 1.0),
            );
            let radius = icon_radius(side);
            paint_terminal_icon(
                &mut canvas,
                Rectangle::new(Point::from((gap, gap)), Size::from((side, side))),
                radius,
                false,
            );
            paint_settings_icon(
                &mut canvas,
                Rectangle::new(Point::from((gap * 2 + side, gap)), Size::from((side, side))),
                radius,
                false,
            );
        }
        bitui_draw::canvas::dump_reference_image("builtin-icons", &data, width, height);
    }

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
