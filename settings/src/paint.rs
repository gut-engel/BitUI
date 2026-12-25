//! Drawing the Settings window.
//!
//! The same canvas and the same glyph rasteriser the compositor paints the
//! menu bar with (`bitui_draw`), so Settings and the desktop cannot drift
//! apart the way an application themed to match a desktop always eventually
//! does. [`ui`] decides what goes where; this only puts pixels down.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use bitui_draw::text::Font;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::ui::{self, Control, Layout, Pane, Row};

/// Every colour the window uses.
///
/// Taken from the compositor's own palette rather than guessed at: these are
/// the values `shell::panel::paint` and `shell::controls::paint` use, so a
/// Settings window beside the menu bar is the same material.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub sidebar: Rgba,
    pub content: Rgba,
    pub divider: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    pub heading: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub control: Rgba,
    pub control_edge: Rgba,
    pub knob: Rgba,
    pub groove: Rgba,
}

impl Palette {
    pub fn for_dark(dark: bool) -> Self {
        if dark {
            Self {
                sidebar: Rgba::hexa(0x1C1E22, 1.0),
                content: Rgba::hexa(0x242730, 1.0),
                divider: Rgba::hexa(0xFFFFFF, 0.07),
                text: Rgba::hexa(0xF2F3F5, 1.0),
                dim: Rgba::hexa(0x9BA0AA, 1.0),
                heading: Rgba::hexa(0xFFFFFF, 1.0),
                accent: Rgba::hexa(0x3B74E8, 1.0),
                accent_text: Rgba::hexa(0xFFFFFF, 1.0),
                control: Rgba::hexa(0xFFFFFF, 0.10),
                control_edge: Rgba::hexa(0xFFFFFF, 0.12),
                knob: Rgba::hexa(0xFFFFFF, 1.0),
                groove: Rgba::hexa(0xFFFFFF, 0.14),
            }
        } else {
            Self {
                sidebar: Rgba::hexa(0xE8E9ED, 1.0),
                content: Rgba::hexa(0xF6F6F8, 1.0),
                divider: Rgba::hexa(0x000000, 0.08),
                text: Rgba::hexa(0x16181C, 1.0),
                dim: Rgba::hexa(0x6B7078, 1.0),
                heading: Rgba::hexa(0x000000, 1.0),
                accent: Rgba::hexa(0x2F6BE0, 1.0),
                accent_text: Rgba::hexa(0xFFFFFF, 1.0),
                control: Rgba::hexa(0x000000, 0.06),
                control_edge: Rgba::hexa(0x000000, 0.10),
                knob: Rgba::hexa(0xFFFFFF, 1.0),
                groove: Rgba::hexa(0x000000, 0.14),
            }
        }
    }
}

/// Type sizes, in logical pixels.
const LABEL: f32 = 13.5;
const DETAIL: f32 = 11.5;
const SIDEBAR_TEXT: f32 = 13.0;
const HEADING_TEXT: f32 = 15.0;
const CONTROL_TEXT: f32 = 12.0;

/// The fonts Settings draws with.
pub struct Fonts {
    pub regular: Font,
    pub strong: Font,
}

impl Fonts {
    /// `None` when there is no usable font on the system, which is the one
    /// condition Settings cannot draw its way out of.
    pub fn discover() -> Option<Self> {
        Some(Self {
            regular: Font::discover(None)?,
            strong: Font::discover_strong(None).or_else(|| Font::discover(None))?,
        })
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(Point::from((x, y)), Size::from((w.max(0), h.max(0))))
}

/// Draw the whole window.
pub fn paint(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    pane: Pane,
    rows: &[Row],
    layout: &Layout,
    hovered: Option<&ui::Hit>,
) {
    let width = canvas.width();
    let height = canvas.height();

    canvas.fill_rect(rect(0, 0, width, height), palette.content);
    canvas.fill_rect(rect(0, 0, ui::SIDEBAR, height), palette.sidebar);
    // A hairline rather than a shaded edge: the sidebar is already a
    // different tone, and two separations where one will do reads as a
    // mistake.
    canvas.fill_rect(rect(ui::SIDEBAR, 0, 1, height), palette.divider);

    paint_sidebar(canvas, fonts, palette, pane, layout, hovered);

    // The heading sits over the content and the content scrolls under it,
    // so it is drawn after the rows would be clipped — which is why the
    // rows are drawn first and the heading's band is repainted over them.
    paint_rows(canvas, fonts, palette, rows, layout, hovered);

    canvas.fill_rect(
        rect(ui::SIDEBAR + 1, 0, width - ui::SIDEBAR - 1, ui::HEADING),
        palette.content,
    );
    canvas.fill_rect(
        rect(ui::SIDEBAR + 1, ui::HEADING - 1, width - ui::SIDEBAR - 1, 1),
        palette.divider,
    );
    let baseline = ui::HEADING / 2 + (HEADING_TEXT * 0.36) as i32;
    fonts.strong.draw(
        canvas,
        ui::SIDEBAR + ui::PAD,
        baseline,
        pane.title(),
        HEADING_TEXT,
        palette.heading,
    );
}

fn paint_sidebar(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    pane: Pane,
    layout: &Layout,
    hovered: Option<&ui::Hit>,
) {
    for (index, entry) in layout.sidebar.iter().enumerate() {
        let this = Pane::ALL[index];
        let chosen = this == pane;
        let hover = matches!(hovered, Some(ui::Hit::Pane(p)) if *p == this);
        if chosen {
            canvas.rounded_rect_with(*entry, 7, Corners::ALL, |_, _| palette.accent);
        } else if hover {
            canvas.rounded_rect_with(*entry, 7, Corners::ALL, |_, _| palette.control);
        }
        let colour = if chosen { palette.accent_text } else { palette.text };
        let baseline = entry.loc.y + entry.size.h / 2 + (SIDEBAR_TEXT * 0.35) as i32;
        let font = if chosen { &mut fonts.strong } else { &mut fonts.regular };
        font.draw(
            canvas,
            entry.loc.x + 11,
            baseline,
            this.title(),
            SIDEBAR_TEXT,
            colour,
        );
    }
}

fn paint_rows(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    rows: &[Row],
    layout: &Layout,
    hovered: Option<&ui::Hit>,
) {
    for (row, laid) in rows.iter().zip(&layout.rows) {
        let bounds = laid.row;
        // Scrolled out of sight: nothing to draw, and nothing to measure.
        if bounds.loc.y + bounds.size.h < ui::HEADING || bounds.loc.y > canvas.height() {
            continue;
        }

        let has_detail = !row.detail.is_empty();
        let label_y = if has_detail {
            bounds.loc.y + 23
        } else {
            bounds.loc.y + bounds.size.h / 2 + (LABEL * 0.35) as i32
        };
        fonts.regular.draw(
            canvas,
            bounds.loc.x,
            label_y,
            &row.label,
            LABEL,
            palette.text,
        );
        if has_detail {
            // Wrapped to the space left of the control, so a long sentence
            // never runs under a switch.
            let room = (laid.control.loc.x - bounds.loc.x - 24).max(80);
            let lines = fonts.regular.wrap(&row.detail, DETAIL, room);
            if let Some(first) = lines.first() {
                fonts.regular.draw(
                    canvas,
                    bounds.loc.x,
                    label_y + 17,
                    first,
                    DETAIL,
                    palette.dim,
                );
            }
        }

        match &row.control {
            Control::Toggle { on } => paint_toggle(canvas, palette, laid.control, *on),
            Control::Choice { options, selected } => paint_choice(
                canvas,
                fonts,
                palette,
                laid,
                options,
                *selected,
                matches!(hovered, Some(ui::Hit::Segment(id, _)) if *id == row.id),
            ),
            Control::Slider {
                value,
                min,
                max,
                unit,
            } => paint_slider(canvas, fonts, palette, laid.control, *value, *min, *max, unit),
            Control::None => {}
        }

        // A hairline under every row but the last, so the page reads as a
        // list rather than as floating text.
        let last = std::ptr::eq(row, rows.last().unwrap());
        if !last {
            canvas.fill_rect(
                rect(
                    bounds.loc.x,
                    bounds.loc.y + bounds.size.h - 1,
                    bounds.size.w,
                    1,
                ),
                palette.divider,
            );
        }
    }
}

fn paint_toggle(canvas: &mut Canvas<'_>, palette: &Palette, bounds: Rectangle<i32, Logical>, on: bool) {
    let radius = bounds.size.h / 2;
    let track = if on { palette.accent } else { palette.groove };
    canvas.rounded_rect_with(bounds, radius, Corners::ALL, |_, _| track);

    let inset = 3;
    let diameter = bounds.size.h - inset * 2;
    let x = if on {
        bounds.loc.x + bounds.size.w - inset - diameter
    } else {
        bounds.loc.x + inset
    };
    canvas.fill_circle(
        x as f32 + diameter as f32 / 2.0,
        bounds.loc.y as f32 + bounds.size.h as f32 / 2.0,
        diameter as f32 / 2.0,
        palette.knob,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_choice(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    laid: &ui::RowLayout,
    options: &[String],
    selected: usize,
    _hovered: bool,
) {
    canvas.rounded_rect_with(laid.control, 7, Corners::ALL, |_, _| palette.control);
    canvas.rounded_rect_stroke(laid.control, 7, Corners::ALL, 1.0, palette.control_edge);

    for (index, (option, bounds)) in options.iter().zip(&laid.segments).enumerate() {
        if index == selected {
            // Inset by one so the chosen pill sits inside the track rather
            // than on top of its edge.
            let pill = rect(
                bounds.loc.x + 1,
                bounds.loc.y + 1,
                bounds.size.w - 2,
                bounds.size.h - 2,
            );
            canvas.rounded_rect_with(pill, 6, Corners::ALL, |_, _| palette.accent);
        }
        let colour = if index == selected {
            palette.accent_text
        } else {
            palette.text
        };
        let text = fit(&mut fonts.regular, option, CONTROL_TEXT, bounds.size.w - 10);
        let width = fonts.regular.measure(&text, CONTROL_TEXT);
        let baseline = bounds.loc.y + bounds.size.h / 2 + (CONTROL_TEXT * 0.35) as i32;
        fonts.regular.draw(
            canvas,
            bounds.loc.x + (bounds.size.w - width) / 2,
            baseline,
            &text,
            CONTROL_TEXT,
            colour,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_slider(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    bounds: Rectangle<i32, Logical>,
    value: i32,
    min: i32,
    max: i32,
    unit: &str,
) {
    // The readout first, so the groove can be shortened to make room for it
    // rather than drawn under it.
    let readout = format!("{value}{unit}");
    let readout_width = fonts.regular.measure(&readout, CONTROL_TEXT).max(28) + 8;
    let groove_w = (bounds.size.w - readout_width).max(40);
    let middle = bounds.loc.y + bounds.size.h / 2;

    let groove = rect(bounds.loc.x, middle - 2, groove_w, 4);
    canvas.rounded_rect_with(groove, 2, Corners::ALL, |_, _| palette.groove);

    let span = (max - min).max(1) as f32;
    let fraction = ((value - min) as f32 / span).clamp(0.0, 1.0);
    let filled = (groove_w as f32 * fraction).round() as i32;
    if filled > 0 {
        canvas.rounded_rect_with(
            rect(bounds.loc.x, middle - 2, filled, 4),
            2,
            Corners::ALL,
            |_, _| palette.accent,
        );
    }

    let knob_x = bounds.loc.x as f32 + groove_w as f32 * fraction;
    canvas.fill_circle(knob_x, middle as f32, 7.0, palette.knob);

    let baseline = middle + (CONTROL_TEXT * 0.35) as i32;
    fonts.regular.draw(
        canvas,
        bounds.loc.x + groove_w + 8,
        baseline,
        &readout,
        CONTROL_TEXT,
        palette.dim,
    );
}

/// Shorten `text` until it fits, ending it with an ellipsis.
///
/// The layout estimates widths without a font ([`ui::segment_width`]), so
/// something occasionally does not fit. An ellipsis is a far better outcome
/// than a label running out of its own box and into the next one.
fn fit(font: &mut Font, text: &str, size: f32, room: i32) -> String {
    if font.measure(text, size) <= room {
        return text.to_owned();
    }
    let mut shortened: Vec<char> = text.chars().collect();
    while !shortened.is_empty() {
        shortened.pop();
        let candidate: String = shortened.iter().collect::<String>() + "…";
        if font.measure(&candidate, size) <= room {
            return candidate;
        }
    }
    "…".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Settings;
    use crate::ui::{layout, rows, size as ui_size};

    /// Everything here needs a font, and a build machine may have none.
    fn fonts() -> Option<Fonts> {
        Fonts::discover()
    }

    fn canvas_of(w: i32, h: i32) -> Vec<u8> {
        vec![0u8; (w * h * 4) as usize]
    }

    #[test]
    fn both_palettes_are_legible() {
        for dark in [true, false] {
            let p = Palette::for_dark(dark);
            let luma = |c: Rgba| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
            let contrast = (luma(p.text) - luma(p.content)).abs();
            assert!(
                contrast > 0.5,
                "dark={dark}: text on content is only {contrast} apart"
            );
            let dim = (luma(p.dim) - luma(p.content)).abs();
            assert!(dim > 0.15, "dark={dark}: the detail text is too faint");
        }
    }

    /// The whole window has to be painted: a pixel left untouched is a hole
    /// showing whatever the buffer held last.
    #[test]
    fn every_pixel_of_the_window_is_painted() {
        let Some(mut fonts) = fonts() else {
            eprintln!("no font on this machine; skipping");
            return;
        };
        let (w, h) = (ui::MIN_WIDTH, ui::MIN_HEIGHT);
        let settings = Settings::default();
        let rows = rows(&settings, Pane::Appearance, &[]);
        let layout = layout(ui_size(w, h), &rows, 0);
        let mut data = canvas_of(w, h);
        let mut canvas = Canvas::new(&mut data, w, h).unwrap();
        paint(
            &mut canvas,
            &mut fonts,
            &Palette::for_dark(true),
            Pane::Appearance,
            &rows,
            &layout,
                        None,
        );
        for y in (0..h).step_by(13) {
            for x in (0..w).step_by(17) {
                let pixel = canvas.pixel(x, y).unwrap();
                assert!(pixel.a > 0.99, "({x},{y}) was left transparent");
            }
        }
    }

    /// A switch has to look different on from off, or it says nothing.
    #[test]
    fn a_switch_reads_differently_on_and_off() {
        let palette = Palette::for_dark(true);
        let bounds = rect(0, 0, ui::TOGGLE_W, ui::TOGGLE_H);
        let mut different = 0;
        let mut on_data = canvas_of(ui::TOGGLE_W, ui::TOGGLE_H);
        let mut off_data = canvas_of(ui::TOGGLE_W, ui::TOGGLE_H);
        {
            let mut on = Canvas::new(&mut on_data, ui::TOGGLE_W, ui::TOGGLE_H).unwrap();
            paint_toggle(&mut on, &palette, bounds, true);
            let mut off = Canvas::new(&mut off_data, ui::TOGGLE_W, ui::TOGGLE_H).unwrap();
            paint_toggle(&mut off, &palette, bounds, false);
        }
        let on = Canvas::new(&mut on_data, ui::TOGGLE_W, ui::TOGGLE_H).unwrap();
        let off = Canvas::new(&mut off_data, ui::TOGGLE_W, ui::TOGGLE_H).unwrap();
        for y in 0..ui::TOGGLE_H {
            for x in 0..ui::TOGGLE_W {
                if on.pixel(x, y) != off.pixel(x, y) {
                    different += 1;
                }
            }
        }
        assert!(
            different > ui::TOGGLE_W * 4,
            "only {different} pixels differ between on and off"
        );
    }

    #[test]
    fn a_label_too_long_for_its_box_is_shortened_rather_than_overrun() {
        let Some(mut fonts) = fonts() else { return };
        let long = "An extremely long option name that cannot possibly fit";
        let fitted = fit(&mut fonts.regular, long, CONTROL_TEXT, 60);
        assert!(fonts.regular.measure(&fitted, CONTROL_TEXT) <= 60);
        assert!(fitted.ends_with('…'), "{fitted:?}");
        assert!(fitted.chars().count() < long.chars().count());
    }

    #[test]
    fn a_label_that_fits_is_left_exactly_as_it_is() {
        let Some(mut fonts) = fonts() else { return };
        assert_eq!(fit(&mut fonts.regular, "Dark", CONTROL_TEXT, 200), "Dark");
    }

    /// Every page must paint without panicking, at a size where it scrolls
    /// and at one where it does not.
    #[test]
    fn every_page_paints_at_any_size() {
        let Some(mut fonts) = fonts() else { return };
        let settings = Settings::default();
        for pane in Pane::ALL {
            for (w, h) in [(ui::MIN_WIDTH, ui::MIN_HEIGHT), (1100, 300), (700, 1200)] {
                let rows = rows(&settings, pane, &["eDP-1".into(), "DP-2".into()]);
                let layout = layout(ui_size(w, h), &rows, 40);
                let (w, h) = (layout.size.w, layout.size.h);
                let mut data = canvas_of(w, h);
                let mut canvas = Canvas::new(&mut data, w, h).unwrap();
                paint(
                    &mut canvas,
                    &mut fonts,
                    &Palette::for_dark(false),
                    pane,
                    &rows,
                    &layout,
                                        None,
                );
            }
        }
    }
}
