//! Drawing the Settings window.
//!
//! The same canvas and the same glyph rasteriser the compositor paints the
//! menu bar with (`bitui_draw`), so Settings and the desktop cannot drift
//! apart the way an application themed to match a desktop always eventually
//! does. [`ui`] decides what goes where; this only puts pixels down.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use bitui_draw::picture::{self, Picture};
use bitui_draw::text::Font;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::icons;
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
    /// A control the pointer is over.
    pub control_hover: Rgba,
    /// A button that takes something away.
    pub danger: Rgba,
    /// The gradient shown when there is no picture, matching the one
    /// the desktop actually draws.
    pub preview_top: Rgba,
    pub preview_bottom: Rgba,
    pub preview_text: Rgba,
    /// The sidebar icons.
    pub icon: Rgba,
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
                control_hover: Rgba::hexa(0xFFFFFF, 0.17),
                danger: Rgba::hexa(0xD2453E, 1.0),
                preview_top: Rgba::hexa(0x1B2A4A, 1.0),
                preview_bottom: Rgba::hexa(0x0B1020, 1.0),
                preview_text: Rgba::hexa(0xFFFFFF, 0.80),
                icon: Rgba::hexa(0xC8CCD4, 1.0),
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
                control_hover: Rgba::hexa(0x000000, 0.12),
                danger: Rgba::hexa(0xC9372F, 1.0),
                preview_top: Rgba::hexa(0x2E4C84, 1.0),
                preview_bottom: Rgba::hexa(0x16203A, 1.0),
                preview_text: Rgba::hexa(0xFFFFFF, 0.88),
                icon: Rgba::hexa(0x5A6069, 1.0),
            }
        }
    }
}

/// Type sizes, in logical pixels, at the default interface text size.
///
/// Everything here is read through [`scaled`], so the one setting on the
/// Themes page moves all of it together. Settings is an application like
/// any other and has no business being the one window on the desktop
/// that ignores the desktop's own text size.
const LABEL: f32 = 13.5;
const DETAIL: f32 = 11.5;
const SIDEBAR_TEXT: f32 = 13.0;
const HEADING_TEXT: f32 = 15.0;
const CONTROL_TEXT: f32 = 12.0;
const SEGMENT_TEXT: f32 = 12.0;

/// The interface text size, in thousandths, so it fits an atomic.
static TEXT_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);

/// The size everything is drawn relative to, in the same points GTK uses.
pub const BASE_FONT_SIZE: i32 = 11;

/// How much bigger or smaller than the default `font_size` is.
///
/// Exactly 1.0 at the default, so leaving the setting alone leaves the
/// window looking precisely as it did. Clamped, because the page offers
/// a range and a config file can say anything.
pub fn text_multiplier(font_size: i32) -> f32 {
    if font_size <= 0 {
        return 1.0;
    }
    (font_size as f32 / BASE_FONT_SIZE as f32).clamp(0.6, 2.2)
}

/// Adopt the interface text size. Called once, before anything is drawn.
pub fn set_text_size(font_size: i32) {
    let thousandths = (text_multiplier(font_size) * 1000.0).round() as u32;
    TEXT_SCALE.store(thousandths, std::sync::atomic::Ordering::Relaxed);
}

/// A base size at the interface text size.
fn scaled(base: f32) -> f32 {
    scaled_by(base, TEXT_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The arithmetic of [`scaled`], apart from the stored size so it can be
/// checked without a test having to disturb a value the whole process
/// shares.
fn scaled_by(base: f32, thousandths: u32) -> f32 {
    base * thousandths as f32 / 1000.0
}

fn label_size() -> f32 {
    scaled(LABEL)
}
fn detail_size() -> f32 {
    scaled(DETAIL)
}
fn sidebar_text_size() -> f32 {
    scaled(SIDEBAR_TEXT)
}
fn heading_text_size() -> f32 {
    scaled(HEADING_TEXT)
}
fn control_text_size() -> f32 {
    scaled(CONTROL_TEXT)
}
fn segment_text_size() -> f32 {
    scaled(SEGMENT_TEXT)
}

/// How many lines of the sentence under a label are shown.
const DETAIL_LINES: usize = 2;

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
// A painter: each argument is an independent part of the drawing,
// and bundling them would only move the argument list to the caller.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    pane: Pane,
    rows: &[Row],
    layout: &Layout,
    hovered: Option<&ui::Hit>,
    // The chosen picture, already decoded, for the Wallpaper page.
    preview: Option<&Picture>,
    // Thumbnails for the gallery, one slot per picture in the
    // catalogue. A slot is `None` while it is still being decoded
    // or if the file could not be read, and the tile shows a
    // placeholder rather than a hole.
    thumbs: &[Option<Picture>],
    // What to write under each tile, cell zero first.
    gallery_names: &[String],
    // Sample icons from the chosen icon theme, already rendered.
    samples: &[bitui_draw::icons::Icon],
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
    paint_rows(
        canvas, fonts, palette, rows, layout, hovered, preview, thumbs, gallery_names, samples,
    );

    canvas.fill_rect(
        rect(ui::SIDEBAR + 1, 0, width - ui::SIDEBAR - 1, ui::HEADING),
        palette.content,
    );
    canvas.fill_rect(
        rect(ui::SIDEBAR + 1, ui::HEADING - 1, width - ui::SIDEBAR - 1, 1),
        palette.divider,
    );
    let baseline = ui::HEADING / 2 + (heading_text_size() * 0.36) as i32;
    // The page's own mark beside its name, in the accent colour: the
    // heading then says which page this is twice over, once in a word
    // and once in the shape that was clicked to get here.
    icons::draw(
        canvas,
        pane,
        ui::SIDEBAR + ui::PAD,
        (ui::HEADING - icons::SIZE) / 2,
        palette.accent,
    );
    fonts.strong.draw(
        canvas,
        ui::SIDEBAR + ui::PAD + icons::SIZE + 9,
        baseline,
        pane.title(),
        heading_text_size(),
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
        let baseline = entry.loc.y + entry.size.h / 2 + (sidebar_text_size() * 0.35) as i32;

        // The icon first, then the name beside it. A chosen row's icon
        // takes the same colour as its text, so the pair reads as one
        // thing rather than a label with a decoration next to it.
        let icon_colour = if chosen { palette.accent_text } else { palette.icon };
        icons::draw(
            canvas,
            this,
            entry.loc.x + 9,
            entry.loc.y + (entry.size.h - icons::SIZE) / 2,
            icon_colour,
        );

        let font = if chosen { &mut fonts.strong } else { &mut fonts.regular };
        font.draw(
            canvas,
            entry.loc.x + 9 + icons::SIZE + 8,
            baseline,
            this.title(),
            sidebar_text_size(),
            colour,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_rows(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    rows: &[Row],
    layout: &Layout,
    hovered: Option<&ui::Hit>,
    preview: Option<&Picture>,
    thumbs: &[Option<Picture>],
    gallery_names: &[String],
    samples: &[bitui_draw::icons::Icon],
) {
    for (row, laid) in rows.iter().zip(&layout.rows) {
        let bounds = laid.row;
        // Scrolled out of sight: nothing to draw, and nothing to measure.
        if bounds.loc.y + bounds.size.h < ui::HEADING || bounds.loc.y > canvas.height() {
            continue;
        }

        let has_detail = !row.detail.is_empty();

        // A mark beside the row, and the text shifted over to make
        // room for it. Rows that are only a line of prose get no mark
        // and no indent, so a note reads as a note.
        let marked = icons::has_row_icon(&row.id) && !matches!(row.control, Control::Preview);
        let text_x = if marked {
            bounds.loc.x + icons::ROW_SIZE + 11
        } else {
            bounds.loc.x
        };
        // A stacked row has its control on a line of its own below,
        // so its text starts at the top rather than being centred
        // against a control that is not beside it.
        let stacked = laid.control.loc.y >= bounds.loc.y + 30
            && !matches!(row.control, Control::Preview);
        let label_y = if has_detail {
            bounds.loc.y + 26
        } else if stacked {
            bounds.loc.y + 22
        } else {
            bounds.loc.y + bounds.size.h / 2 + (label_size() * 0.35) as i32
        };
        if marked {
            icons::row(
                canvas,
                &row.id,
                bounds.loc.x,
                bounds.loc.y + (bounds.size.h - icons::ROW_SIZE) / 2,
                palette.icon,
            );
        }

        // The room to the left of the control. Everything written in
        // this row has to fit inside it: the control is drawn after
        // the text and would otherwise have a sentence running under
        // it.
        // Beside the control, or the whole row when the control is
        // on its own line below. The old floor of 80 pixels was the
        // bug the user saw: where there was less room than that, it
        // handed the label 80 pixels anyway and the control was
        // painted straight over the result.
        let room = if stacked {
            (bounds.size.w - (text_x - bounds.loc.x)).max(1)
        } else {
            (laid.control.loc.x - text_x - ui::LABEL_GAP).max(1)
        };

        // Shortened rather than allowed to overrun. A label has no
        // second line to continue onto, so the only alternatives are
        // an ellipsis and a word sliding under a switch.
        let label = fit(&mut fonts.regular, &row.label, label_size(), room);
        fonts.regular
            .draw(canvas, text_x, label_y, &label, label_size(), palette.text);

        if has_detail {
            // The description runs the full width of the row. The
            // control sits on the label's line above it, so there is
            // nothing to its right to run into — and confining it to
            // the column left of the control is what cut sentences
            // off after four words.
            let wide = (bounds.loc.x + bounds.size.w - text_x).max(1);
            let lines = fonts.regular.wrap(&row.detail, detail_size(), wide);
            // Two lines fit in a detailed row. Past that the last one
            // shown is shortened, so a long sentence ends in an
            // ellipsis instead of simply stopping mid-word with the
            // rest of it nowhere.
            for (index, line) in lines.iter().take(DETAIL_LINES).enumerate() {
                let last_shown = index + 1 == DETAIL_LINES && lines.len() > DETAIL_LINES;
                let line = if last_shown {
                    fit(&mut fonts.regular, &format!("{line}\u{2026}"), detail_size(), wide)
                } else {
                    line.clone()
                };
                fonts.regular.draw(
                    canvas,
                    text_x,
                    label_y + 18 + index as i32 * 15,
                    &line,
                    detail_size(),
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
            Control::Stepper {
                value,
                index,
                count,
            } => paint_stepper(
                canvas,
                fonts,
                palette,
                laid,
                value,
                *index,
                *count,
                matches!(hovered, Some(ui::Hit::Segment(id, _)) if *id == row.id),
            ),
            Control::Preview => paint_preview(canvas, fonts, palette, laid.control, preview),
            Control::Sample => paint_sample(canvas, fonts, palette, laid.control, samples),
            Control::Gallery { chosen, .. } => paint_gallery(
                canvas,
                fonts,
                palette,
                laid,
                *chosen,
                thumbs,
                gallery_names,
                hovered,
                &row.id,
            ),
            Control::Button { label, danger } => paint_button(
                canvas,
                fonts,
                palette,
                laid.control,
                label,
                *danger,
                matches!(hovered, Some(ui::Hit::Segment(id, _)) if *id == row.id),
            ),
            Control::Text {
                value,
                placeholder,
                focused,
            } => paint_text(canvas, fonts, palette, laid.control, value, placeholder, *focused),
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
        let text = fit(&mut fonts.regular, option, control_text_size(), bounds.size.w - 10);
        let width = fonts.regular.measure(&text, control_text_size());
        let baseline = bounds.loc.y + bounds.size.h / 2 + (control_text_size() * 0.35) as i32;
        fonts.regular.draw(
            canvas,
            bounds.loc.x + (bounds.size.w - width) / 2,
            baseline,
            &text,
            control_text_size(),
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
    let readout_width = fonts.regular.measure(&readout, control_text_size()).max(28) + 8;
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

    let baseline = middle + (control_text_size() * 0.35) as i32;
    fonts.regular.draw(
        canvas,
        bounds.loc.x + groove_w + 8,
        baseline,
        &readout,
        control_text_size(),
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


/// `[<]  name  [>]`, for a list too long to be a row of buttons.
#[allow(clippy::too_many_arguments)]
fn paint_stepper(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    laid: &ui::RowLayout,
    value: &str,
    index: usize,
    count: usize,
    hover: bool,
) {
    let bounds = laid.control;
    canvas.rounded_rect_with(bounds, 7, Corners::ALL, |_, _| {
        if hover {
            palette.control_hover
        } else {
            palette.control
        }
    });

    let baseline = bounds.loc.y + bounds.size.h / 2 + 4;
    for (slot, arrow) in laid.segments.iter().zip(["\u{2039}", "\u{203a}"]) {
        let width = fonts.strong.measure(arrow, segment_text_size() + 3.0);
        fonts.strong.draw(
            canvas,
            slot.loc.x + (slot.size.w - width) / 2,
            baseline,
            arrow,
            segment_text_size() + 3.0,
            palette.text,
        );
    }

    // The name, between the arrows, shortened rather than allowed to run
    // under them.
    let room = ui::STEP_LABEL_WIDTH - 10;
    let shown = fit(&mut fonts.regular, value, segment_text_size(), room);
    let width = fonts.regular.measure(&shown, segment_text_size());
    let centre = bounds.loc.x + ui::STEP_WIDTH + ui::STEP_LABEL_WIDTH / 2;
    fonts.regular.draw(
        canvas,
        centre - width / 2,
        baseline,
        &shown,
        segment_text_size(),
        palette.text,
    );
    let _ = (index, count);
}

/// The chosen picture, or a word saying there is none.
/// The grid of wallpapers.
///
/// Cell zero is always BitUI's own gradient: "no picture" is a
/// choice somebody makes on purpose, and it deserves a tile like
/// the rest rather than being the absence of one.
#[allow(clippy::too_many_arguments)]
fn paint_gallery(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    laid: &ui::RowLayout,
    chosen: Option<usize>,
    thumbs: &[Option<Picture>],
    names: &[String],
    hovered: Option<&ui::Hit>,
    id: &ui::Id,
) {
    let hovered_cell = match hovered {
        Some(ui::Hit::Segment(other, index)) if other == id => Some(*index),
        _ => None,
    };
    for (cell, tile) in laid.segments.iter().enumerate() {
        let picture = rect(tile.loc.x, tile.loc.y, tile.size.w, ui::TILE_H);
        let is_chosen = chosen == Some(cell);

        if cell == 0 {
            canvas.rounded_rect_with(picture, 7, Corners::ALL, |_, y| {
                let down = y as f32 / picture.size.h.max(1) as f32;
                palette.preview_top.mix(palette.preview_bottom, down)
            });
        } else {
            match thumbs.get(cell - 1).and_then(|slot| slot.as_ref()) {
                Some(thumb) => {
                    let source = picture::cover_source(
                        Size::from((thumb.width, thumb.height)),
                        picture.size,
                    );
                    picture::draw(canvas, thumb, source, picture);
                }
                // Not decoded yet, or not readable. A filled tile
                // keeps the grid's shape while the rest arrive.
                None => canvas.rounded_rect_with(picture, 7, Corners::ALL, |_, _| palette.groove),
            }
        }

        // The chosen one gets a ring, and whatever is under the
        // pointer gets a fainter one, so a click is aimed rather
        // than guessed.
        if is_chosen {
            canvas.rounded_rect_stroke(picture, 7, Corners::ALL, 2.5, palette.accent);
        } else if hovered_cell == Some(cell) {
            canvas.rounded_rect_stroke(picture, 7, Corners::ALL, 1.5, palette.dim);
        } else {
            canvas.rounded_rect_stroke(picture, 7, Corners::ALL, 1.0, palette.divider);
        }

        // Its name under it, cut to the tile rather than running
        // into the one beside it.
        let name = match names.get(cell) {
            Some(name) => fit(&mut fonts.regular, name, detail_size(), tile.size.w),
            None => continue,
        };
        let width = fonts.regular.measure(&name, detail_size());
        fonts.regular.draw(
            canvas,
            tile.loc.x + (tile.size.w - width) / 2,
            picture.loc.y + picture.size.h + ui::TILE_LABEL - 3,
            &name,
            detail_size(),
            if is_chosen { palette.text } else { palette.dim },
        );
    }
}

/// A row of real icons from the chosen theme.
///
/// Nothing to click: this is what the theme looks like, which is
/// the one thing its name cannot tell you.
fn paint_sample(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    bounds: Rectangle<i32, Logical>,
    samples: &[bitui_draw::icons::Icon],
) {
    if samples.is_empty() {
        let text = "No pictures came back from that theme.";
        fonts.regular.draw(
            canvas,
            bounds.loc.x,
            bounds.loc.y + ui::SAMPLE_SIDE / 2,
            text,
            detail_size(),
            palette.dim,
        );
        return;
    }
    let mut x = bounds.loc.x;
    for icon in samples {
        if x + ui::SAMPLE_SIDE > bounds.loc.x + bounds.size.w {
            break;
        }
        icon.draw(canvas, (x, bounds.loc.y).into());
        x += ui::SAMPLE_SIDE + ui::SAMPLE_GAP;
    }
}

fn paint_preview(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    bounds: Rectangle<i32, Logical>,
    preview: Option<&Picture>,
) {
    if bounds.size.w <= 2 || bounds.size.h <= 2 {
        return;
    }
    match preview {
        Some(picture) => {
            // Cropped the same way the compositor crops it, by the same
            // code, so the preview is a preview and not an
            // approximation of one.
            let source = picture::cover_source(
                Size::from((picture.width, picture.height)),
                bounds.size,
            );
            picture::draw(canvas, picture, source, bounds);
        }
        None => {
            // The gradient, drawn the way the desktop draws it, so
            // "no picture" shows what it will actually look like.
            canvas.rounded_rect_with(bounds, 10, Corners::ALL, |_, y| {
                let down = y as f32 / bounds.size.h.max(1) as f32;
                palette.preview_top.mix(palette.preview_bottom, down)
            });
            let text = "BitUI gradient";
            let width = fonts.regular.measure(text, detail_size());
            fonts.regular.draw(
                canvas,
                bounds.loc.x + (bounds.size.w - width) / 2,
                bounds.loc.y + bounds.size.h / 2,
                text,
                detail_size(),
                palette.preview_text,
            );
        }
    }
}

/// A button. `danger` turns it red under the pointer.
#[allow(clippy::too_many_arguments)]
fn paint_button(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    bounds: Rectangle<i32, Logical>,
    text: &str,
    danger: bool,
    hover: bool,
) {
    canvas.rounded_rect_with(bounds, 7, Corners::ALL, |_, _| match (hover, danger) {
        (true, true) => palette.danger,
        (true, false) => palette.accent,
        (false, _) => palette.control,
    });
    let colour = if hover { palette.accent_text } else { palette.text };
    let text = fit(&mut fonts.regular, text, segment_text_size(), bounds.size.w - 10);
    let text = text.as_str();
    let width = fonts.regular.measure(text, segment_text_size());
    fonts.regular.draw(
        canvas,
        bounds.loc.x + (bounds.size.w - width) / 2,
        bounds.loc.y + bounds.size.h / 2 + 4,
        text,
        segment_text_size(),
        colour,
    );
}

/// A line of text being typed, with a caret when it has the keyboard.
#[allow(clippy::too_many_arguments)]
fn paint_text(
    canvas: &mut Canvas<'_>,
    fonts: &mut Fonts,
    palette: &Palette,
    bounds: Rectangle<i32, Logical>,
    value: &str,
    placeholder: &str,
    focused: bool,
) {
    canvas.rounded_rect_with(bounds, 7, Corners::ALL, |_, _| palette.control);
    if focused {
        canvas.rounded_rect_stroke(bounds, 7, Corners::ALL, 1.4, palette.accent);
    }

    let empty = value.is_empty();
    let shown = if empty { placeholder } else { value };
    // The end of a long command matters more than its start while it is
    // being typed, so this keeps the tail in view rather than the head.
    let room = bounds.size.w - 14;
    let mut text = shown.to_owned();
    while fonts.regular.measure(&text, segment_text_size()) > room && text.chars().count() > 1 {
        let mut chars = text.chars();
        chars.next();
        text = chars.as_str().to_owned();
    }
    let colour = if empty { palette.dim } else { palette.text };
    let baseline = bounds.loc.y + bounds.size.h / 2 + 4;
    fonts
        .regular
        .draw(canvas, bounds.loc.x + 7, baseline, &text, segment_text_size(), colour);

    if focused {
        let width = if empty {
            0
        } else {
            fonts.regular.measure(&text, segment_text_size())
        };
        let caret = (bounds.loc.x + 8 + width).min(bounds.loc.x + bounds.size.w - 4);
        canvas.fill_rect(
            rect(caret, bounds.loc.y + 6, 1, bounds.size.h - 12),
            palette.text,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{text_multiplier, BASE_FONT_SIZE};

    /// The Settings window must obey the desktop's text size too.
    ///
    /// It used to write the size into the GTK settings and ignore it
    /// itself, so every other application changed and the page holding
    /// the slider did not. The default has to come out at exactly 1.0,
    /// or turning nothing on would still redraw the window.
    #[test]
    fn the_default_text_size_changes_nothing() {
        assert_eq!(text_multiplier(BASE_FONT_SIZE), 1.0);
        assert_eq!(text_multiplier(0), 1.0, "unset means the default");
    }

    #[test]
    fn asking_for_bigger_or_smaller_text_gives_it() {
        assert!(text_multiplier(16) > 1.0);
        assert!(text_multiplier(8) < 1.0);
    }

    #[test]
    fn an_absurd_size_in_the_config_is_refused() {
        // A config file can say anything, and a 400 point interface
        // would leave a window with no room for its own controls.
        assert!(text_multiplier(400) <= 2.2);
        assert!(text_multiplier(1) >= 0.6);
    }

    #[test]
    fn the_sizes_actually_move_when_the_setting_does() {
        let thousandths = |size| (text_multiplier(size) * 1000.0).round() as u32;
        let normal = super::scaled_by(super::LABEL, thousandths(BASE_FONT_SIZE));
        let big = super::scaled_by(super::LABEL, thousandths(20));
        assert_eq!(normal, super::LABEL, "the default must not move anything");
        assert!(big > normal, "the slider must reach the text: {big} vs {normal}");
    }

    /// No themes installed, for the tests that do not care.
    static EMPTY_THEMES: std::sync::LazyLock<ui::ThemeState> =
        std::sync::LazyLock::new(ui::ThemeState::default);

    /// The Themes page with everything on it, and with names longer
    /// than anything real.
    ///
    /// The default state of that page hides most of it: nothing is
    /// installed, nothing has been searched for, and no result is
    /// showing. Checking only that state would leave the rows that
    /// carry a theme's name — the long ones, the ones that clip —
    /// never drawn by a test at all.
    fn crowded_themes() -> ui::ThemeState {
        let long = "WhiteSur-dark-nord-solid-alternative-circle-icon-theme-2024";
        ui::ThemeState {
            kind: 0,
            installed: [
                vec![long.to_owned(), "Adwaita".to_owned()],
                vec![long.to_owned()],
                vec![long.to_owned()],
                vec!["A Font Family With A Very Long Name Indeed".to_owned()],
            ],
            path: "/home/someone/Downloads/a-very-long-archive-name-indeed.tar.xz".to_owned(),
            search: "a long search for something specific".to_owned(),
            results: vec![crate::store::Listing {
                id: "1".to_owned(),
                name: long.to_owned(),
                author: "somebody-with-a-long-name".to_owned(),
                downloads: 1_838_613,
                score: 92,
                files: vec![crate::store::Download {
                    name: "01-WhiteSur-a-long-file-name.tar.xz".to_owned(),
                    url: "https://example/x".to_owned(),
                    kilobytes: 5429,
                    md5: None,
                }],
            }],
            result: 0,
            busy: false,
            notice: "Installed WhiteSur-dark, and a long sentence about it besides."
                .to_owned(),
        }
    }

    /// A catalogue with nothing in it, for the tests that do not care
    /// what is installed.
    fn empty() -> ui::Catalogue<'static> {
        ui::Catalogue {
            screens: &[],
            pictures: &[],
            apps: &[],
            draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        }
    }

    fn with_screens(screens: &[String]) -> ui::Catalogue<'_> {
        ui::Catalogue {
            screens,
            pictures: &[],
            apps: &[],
            draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        }
    }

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

    /// Render every page for review, to a directory, when asked.
    #[test]
    fn every_page_renders_for_review() {
        let Some(mut fonts) = fonts() else { return };
        // The narrowest the window can be, which is where rows run
        // out of room. Reviewing at a comfortable width was why a
        // control painted over its own label went unnoticed.
        let (w, h) = (ui::MIN_WIDTH, 620);
        let pictures = vec![std::path::PathBuf::from("/usr/share/backgrounds/x.png")];
        let apps = vec![("firefox.desktop".to_owned(), "Firefox".to_owned())];
        for dark in [true, false] {
            let settings = Settings {
                wobbly: true,
                shortcuts: vec![
                    crate::model::Shortcut::parse("Super+f", "launch:firefox.desktop"),
                    crate::model::Shortcut::parse(
                        "Super+Shift+s",
                        "spawn:grim -g \"$(slurp)\"",
                    ),
                    crate::model::Shortcut::parse("Super+l", "lock"),
                ],
                ..Settings::default()
            };
            for pane in Pane::ALL {
                let catalogue = ui::Catalogue {
                    screens: &[],
                    pictures: &pictures,
                    apps: &apps,
                    draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        };
                let rows = rows(&settings, pane, &catalogue);
                let layout = layout(ui_size(w, h), &rows, 0);
                let mut data = canvas_of(w, h);
                let mut canvas = Canvas::new(&mut data, w, h).expect("a canvas");
                paint(
                    &mut canvas,
                    &mut fonts,
                    &Palette::for_dark(dark),
                    pane,
                    &rows,
                    &layout,
                    None,
                    None,
                    &[],
                    &[],
                    &[],
                );
                let shade = if dark { "dark" } else { "light" };
                bitui_draw::canvas::dump_reference_image(
                    &format!("settings-{}-{shade}", pane.key()),
                    &data,
                    w,
                    h,
                );
            }

            // The Themes page again with everything showing: the
            // default state of it hides most of the rows, so a
            // review of that picture reviews almost nothing.
            let crowded = crowded_themes();
            let browsing = Settings {
                browse_online: true,
                icon_theme: crowded.installed[0][0].clone(),
                ..settings.clone()
            };
            let catalogue = ui::Catalogue {
                screens: &[],
                pictures: &pictures,
                apps: &apps,
                draft: None,
                text_focus: None,
                themes: &crowded,
                gallery_width: 460,
                folder_draft: "",
            };
            let rows = rows(&browsing, Pane::Themes, &catalogue);
            let tall = 900;
            let layout = layout(ui_size(w, tall), &rows, 0);
            let mut data = canvas_of(w, tall);
            let mut canvas = Canvas::new(&mut data, w, tall).expect("a canvas");
            paint(
                &mut canvas,
                &mut fonts,
                &Palette::for_dark(dark),
                Pane::Themes,
                &rows,
                &layout,
                None,
                None,
            &[],
            &[],
                &[],
            );
            let shade = if dark { "dark" } else { "light" };
            bitui_draw::canvas::dump_reference_image(
                &format!("settings-themes-full-{shade}"),
                &data,
                w,
                tall,
            );
        }
    }

    /// Nothing a row writes may reach the control on its right.
    ///
    /// This is the bug that put a sentence under a switch: the label
    /// was drawn with no width limit at all, and the detail was
    /// wrapped but only ever drew its first line, so the rest simply
    /// vanished. Both are checked here by drawing text no window
    /// could fit and looking at the pixels beside the control.
    #[test]
    fn no_row_text_runs_into_its_control() {
        let Some(mut fonts) = fonts() else { return };
        let (w, h) = (ui::MIN_WIDTH, 400);
        let long = "Supercalifragilistic window management preferences for the \
                    discerning desktop operator who reads every word";
        // Two made-up rows with text no window could fit, *and*
        // every real row of every page. Checking only invented rows
        // with a narrow switch beside them was how a three-segment
        // control wide enough to cover its own label went unseen:
        // the fault was never in the rows the test painted.
        let mut cases: Vec<(Pane, Vec<Row>)> = vec![(
            Pane::Desktop,
            vec![
                Row {
                    id: ui::Id::Panels,
                    label: long.to_owned(),
                    detail: String::new(),
                    control: Control::Toggle { on: true },
                },
                Row {
                    id: ui::Id::LiquidGlass,
                    label: "Short".to_owned(),
                    detail: format!("{long} {long}"),
                    control: Control::Toggle { on: false },
                },
            ],
        )];
        let settings = Settings::default();
        let pictures = vec![std::path::PathBuf::from("/usr/share/backgrounds/x.png")];
        let apps = vec![("firefox.desktop".to_owned(), "Firefox".to_owned())];
        let screens = vec!["DP-1".to_owned(), "HDMI-A-1".to_owned()];
        let catalogue = ui::Catalogue {
            screens: &screens,
            pictures: &pictures,
            apps: &apps,
            draft: None,
            text_focus: None,
            themes: &EMPTY_THEMES,
            gallery_width: 460,
            folder_draft: "",
        };
        for pane in Pane::ALL {
            cases.push((pane, ui::rows(&settings, pane, &catalogue)));
        }

        // And the Themes page with every row it can show, including
        // the ones that only appear once something is installed or a
        // search has returned.
        let crowded = crowded_themes();
        let browsing = Settings {
            browse_online: true,
            icon_theme: crowded.installed[0][0].clone(),
            ..Settings::default()
        };
        for kind in 0..4 {
            let state = ui::ThemeState {
                kind,
                ..crowded.clone()
            };
            let catalogue = ui::Catalogue {
                screens: &screens,
                pictures: &pictures,
                apps: &apps,
                draft: None,
                text_focus: None,
                themes: &state,
                gallery_width: 460,
                folder_draft: "",
            };
            cases.push((
                Pane::Themes,
                ui::rows(&browsing, Pane::Themes, &catalogue),
            ));
        }

        for (pane, rows) in &cases {
        let layout = layout(ui_size(w, h), rows, 0);
        let mut data = canvas_of(w, h);
        let mut canvas = Canvas::new(&mut data, w, h).expect("a canvas");
        let palette = Palette::for_dark(true);
        paint(
            &mut canvas,
            &mut fonts,
            &palette,
            *pane,
            rows,
            &layout,
            None,
            None,
        &[],
        &[],
            &[],
        );

        for laid in &layout.rows {
            // The strip just left of the control, where an overrunning
            // word would land. A few pixels of margin either side, so
            // this is about text running under the control rather
            // than about exact kerning.
            let x0 = laid.control.loc.x - 6;
            let x1 = laid.control.loc.x - 1;
            // Only beside the control itself. A described row runs
            // its description the full width *below* the control, on
            // purpose, so sweeping the whole row height here would
            // report that deliberate text as an overrun.
            let y0 = laid.control.loc.y;
            let y1 = laid.control.loc.y + laid.control.size.h;
            for y in y0..y1 {
                for x in x0..x1 {
                    let Some(pixel) = canvas.pixel(x, y) else {
                        continue;
                    };
                    // The page is a flat colour; text is far lighter.
                    let lift = (pixel.r - palette.content.r).abs()
                        + (pixel.g - palette.content.g).abs()
                        + (pixel.b - palette.content.b).abs();
                    assert!(
                        lift < 0.12,
                        "on {pane:?}, text reached ({x},{y}), \
                         {lift:.3} away from the page colour"
                    );
                }
            }

            // And the description, which does run the full width,
            // still has to stop before the bottom of its own row:
            // the divider is drawn on that last line.
            let bottom = laid.row.loc.y + laid.row.size.h - 1;
            for x in laid.row.loc.x..laid.row.loc.x + laid.row.size.w {
                let Some(pixel) = canvas.pixel(x, bottom - 1) else {
                    continue;
                };
                let lift = (pixel.r - palette.content.r).abs()
                    + (pixel.g - palette.content.g).abs()
                    + (pixel.b - palette.content.b).abs();
                assert!(
                    lift < 0.12,
                    "on {pane:?}, text reached the divider at ({x},{}), \
                     {lift:.3} away from the page colour",
                    bottom - 1
                );
            }
        }
        }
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
        let rows = rows(&settings, Pane::Appearance, &empty());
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
            None,
        &[],
        &[],
            &[],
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
        let fitted = fit(&mut fonts.regular, long, control_text_size(), 60);
        assert!(fonts.regular.measure(&fitted, control_text_size()) <= 60);
        assert!(fitted.ends_with('…'), "{fitted:?}");
        assert!(fitted.chars().count() < long.chars().count());
    }

    #[test]
    fn a_label_that_fits_is_left_exactly_as_it_is() {
        let Some(mut fonts) = fonts() else { return };
        assert_eq!(fit(&mut fonts.regular, "Dark", control_text_size(), 200), "Dark");
    }

    /// Every page must paint without panicking, at a size where it scrolls
    /// and at one where it does not.
    #[test]
    fn every_page_paints_at_any_size() {
        let Some(mut fonts) = fonts() else { return };
        let settings = Settings::default();
        for pane in Pane::ALL {
            for (w, h) in [(ui::MIN_WIDTH, ui::MIN_HEIGHT), (1100, 300), (700, 1200)] {
                let rows = rows(&settings, pane, &with_screens(&["eDP-1".to_owned(), "DP-2".to_owned()]));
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
                                        None,
                    &[],
                    &[],
                    &[],
                );
            }
        }
    }
}

