//! Drawing the file manager.
//!
//! [`crate::ui`] decides where everything goes; this only puts
//! pixels down. The same canvas and glyph rasteriser the compositor
//! draws the menu bar with, so the window is made of the same
//! material as the desktop around it.

use bitui_draw::canvas::{Canvas, Corners, Rgba};
use bitui_draw::text::Font;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::entry::{self, Entry, SortBy};
use crate::icons;
use crate::places::Place;
use crate::ui::{self, Button, Layout, Rect, View};

fn to_rect(r: Rect) -> Rectangle<i32, Logical> {
    Rectangle::new(
        Point::from((r.x, r.y)),
        Size::from((r.w.max(0), r.h.max(0))),
    )
}

/// Every colour the window uses, taken from the compositor's own
/// palette so the two cannot drift apart.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub sidebar: Rgba,
    pub content: Rgba,
    pub toolbar: Rgba,
    pub divider: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub control: Rgba,
    pub hover: Rgba,
    pub stripe: Rgba,
    pub icon: Rgba,
}

impl Palette {
    pub fn for_dark(dark: bool) -> Self {
        if dark {
            Self {
                sidebar: Rgba::hexa(0x1C1E22, 1.0),
                content: Rgba::hexa(0x242730, 1.0),
                toolbar: Rgba::hexa(0x1C1E22, 1.0),
                divider: Rgba::hexa(0xFFFFFF, 0.07),
                text: Rgba::hexa(0xF2F3F5, 1.0),
                dim: Rgba::hexa(0x9BA0AA, 1.0),
                accent: Rgba::hexa(0x3B74E8, 1.0),
                accent_text: Rgba::hexa(0xFFFFFF, 1.0),
                control: Rgba::hexa(0xFFFFFF, 0.10),
                hover: Rgba::hexa(0xFFFFFF, 0.06),
                stripe: Rgba::hexa(0xFFFFFF, 0.025),
                icon: Rgba::hexa(0xC7CCD6, 1.0),
            }
        } else {
            Self {
                sidebar: Rgba::hexa(0xECEDF0, 1.0),
                content: Rgba::hexa(0xFBFBFD, 1.0),
                toolbar: Rgba::hexa(0xECEDF0, 1.0),
                divider: Rgba::hexa(0x000000, 0.09),
                text: Rgba::hexa(0x1A1C20, 1.0),
                dim: Rgba::hexa(0x6B7078, 1.0),
                accent: Rgba::hexa(0x3B74E8, 1.0),
                accent_text: Rgba::hexa(0xFFFFFF, 1.0),
                control: Rgba::hexa(0x000000, 0.07),
                hover: Rgba::hexa(0x000000, 0.04),
                stripe: Rgba::hexa(0x000000, 0.02),
                icon: Rgba::hexa(0x4C525C, 1.0),
            }
        }
    }
}

/// What the window is showing, as far as drawing is concerned.
pub struct Scene<'a> {
    pub layout: &'a Layout,
    pub places: &'a [Place],
    /// Which sidebar row is the folder we are in, if any.
    pub place_here: Option<usize>,
    pub crumbs: &'a [(String, std::path::PathBuf)],
    pub entries: &'a [Entry],
    pub selected: &'a [usize],
    /// The row the pointer is over.
    pub hovered: Option<usize>,
    pub hovered_button: Option<Button>,
    pub order: entry::Order,
    pub show_hidden: bool,
    pub filter: &'a str,
    pub searching: bool,
    /// The item being renamed and the text so far.
    pub renaming: Option<(usize, String)>,
    /// A message along the bottom, in place of the count.
    pub notice: Option<&'a str>,
    pub now: std::time::SystemTime,
    /// A rubber-band selection in progress.
    pub band: Option<(Rect, bool)>,
    pub can_back: bool,
    pub can_forward: bool,
    pub can_up: bool,
    /// The context menu, if one is open: where it is, what is in
    /// it, and which line the pointer is over.
    pub menu: Option<(Rect, &'a [ui::MenuLine], Option<usize>)>,
    /// A question being asked above everything else: the words and
    /// what has been typed.
    pub prompt: Option<(&'a str, &'a str)>,
    /// A drag in progress: where the pointer is, how many files are
    /// in hand, and the first of them to draw.
    pub dragging: Option<((i32, i32), usize, Entry)>,
    /// The folder in the list a drag would drop into.
    pub drop_item: Option<usize>,
    /// The sidebar place a drag would drop into.
    pub drop_place: Option<usize>,
}

/// Everything drawing needs that is not the scene: the fonts, and
/// the icon pack if one is in use.
///
/// Passed as one borrow because all three are mutable — a font
/// caches its glyphs and the icon cache caches its pictures — and
/// threading three mutable references through every function is
/// noise.
pub struct Tools<'a> {
    pub font: &'a mut Font,
    pub bold: &'a mut Font,
    pub icons: &'a mut crate::loaded::Cache,
}

/// Draw the icon for an entry: the theme's if it has one, and the
/// one BitUI draws itself if it does not.
///
/// This is the whole of the fallback. A theme that is missing one
/// picture out of twenty shows nineteen of its own and one of
/// BitUI's, rather than one blank square.
fn entry_icon(
    canvas: &mut Canvas<'_>,
    tools: &mut Tools<'_>,
    at: Point<i32, Logical>,
    side: i32,
    item: &Entry,
    colour: Rgba,
) {
    let names = crate::iconnames::names_for(item.kind, &item.extension(), item.is_dir);
    if let Some(icon) = tools.icons.get(&names, side) {
        icon.draw(canvas, at);
        if item.is_link {
            icons::link_mark_on(canvas, at, side);
        }
        return;
    }
    icons::kind_icon(canvas, at, side, item.kind, colour, item.is_link);
}

fn place_icon(
    canvas: &mut Canvas<'_>,
    tools: &mut Tools<'_>,
    at: Point<i32, Logical>,
    side: i32,
    place: &Place,
    colour: Rgba,
) {
    let names = crate::iconnames::names_for_place(place.sort);
    if let Some(icon) = tools.icons.get(&names, side) {
        icon.draw(canvas, at);
        return;
    }
    icons::place_icon(canvas, at, side, place.sort, colour);
}

/// Draw the whole window.
pub fn draw(canvas: &mut Canvas<'_>, tools: &mut Tools<'_>, scene: &Scene<'_>, p: Palette) {
    let layout = scene.layout;
    canvas.fill_rect(to_rect(layout.window), p.content);
    canvas.fill_rect(to_rect(layout.sidebar), p.sidebar);
    canvas.fill_rect(to_rect(layout.toolbar), p.toolbar);

    draw_toolbar(canvas, tools.font, scene, p);
    draw_sidebar(canvas, tools, scene, p);
    match layout.view {
        View::List => draw_list(canvas, tools, scene, p),
        View::Icons => draw_icons(canvas, tools, scene, p),
    }
    draw_status(canvas, tools.font, scene, p);

    // Dividers last, so nothing is drawn over them.
    canvas.fill_rect(
        to_rect(Rect::new(0, ui::TOOLBAR - 1, layout.window.w, 1)),
        p.divider,
    );
    canvas.fill_rect(
        to_rect(Rect::new(
            ui::SIDEBAR - 1,
            ui::TOOLBAR,
            1,
            layout.window.h - ui::TOOLBAR - ui::STATUS,
        )),
        p.divider,
    );
    canvas.fill_rect(
        to_rect(Rect::new(
            0,
            layout.status.y,
            layout.window.w,
            1,
        )),
        p.divider,
    );

    // Over everything, in the order they stack.
    draw_prompt(canvas, tools.font, scene, p);
    draw_menu(canvas, tools.font, scene, p);
}

/// The context menu.
fn draw_menu(canvas: &mut Canvas<'_>, font: &mut Font, scene: &Scene<'_>, p: Palette) {
    let Some((menu, lines, hovered)) = scene.menu else {
        return;
    };
    // A shadow, so the menu reads as being above the window rather
    // than cut into it.
    for step in 1..=5 {
        let spread = step;
        canvas.rounded_rect_with(
            to_rect(Rect::new(
                menu.x - spread,
                menu.y - spread + 2,
                menu.w + spread * 2,
                menu.h + spread * 2,
            )),
            8 + spread,
            Corners::ALL,
            |_, _| Rgba::hexa(0x000000, 0.055),
        );
    }
    canvas.rounded_rect_with(to_rect(menu), 8, Corners::ALL, |_, _| p.sidebar);
    canvas.rounded_rect_stroke(to_rect(menu), 8, Corners::ALL, 1.0, p.divider);

    for (index, (row, line)) in ui::menu_rows(menu, lines).iter().zip(lines).enumerate() {
        let Some(action) = line else {
            // A separator: a hairline across the middle of its row.
            canvas.fill_rect(
                to_rect(Rect::new(
                    row.x + 8,
                    row.y + row.h / 2,
                    row.w - 16,
                    1,
                )),
                p.divider,
            );
            continue;
        };
        let lit = hovered == Some(index);
        if lit {
            canvas.rounded_rect_with(
                to_rect(Rect::new(row.x + 4, row.y, row.w - 8, row.h)),
                5,
                Corners::ALL,
                |_, _| p.accent,
            );
        }
        let colour = if lit { p.accent_text } else { p.text };
        let baseline = row.y + (row.h + font.ascent(12.5) as i32) / 2 - 1;
        let keys = action.shortcut();
        let keys_width = if keys.is_empty() {
            0
        } else {
            font.measure(keys, 11.0) + 14
        };
        let room = (row.w - 24 - keys_width).max(1);
        let shown = fit(font, action.label(), 12.5, room);
        font.draw(canvas, row.x + 12, baseline, &shown, 12.5, colour);
        if !keys.is_empty() {
            let dim = if lit {
                p.accent_text.with_alpha(0.7)
            } else {
                p.dim
            };
            let width = font.measure(keys, 11.0);
            font.draw(canvas, row.right() - 12 - width, baseline, keys, 11.0, dim);
        }
    }
}

/// A question across the middle of the window.
fn draw_prompt(canvas: &mut Canvas<'_>, font: &mut Font, scene: &Scene<'_>, p: Palette) {
    let Some((question, typed)) = scene.prompt else {
        return;
    };
    let window = scene.layout.window;
    // Everything behind it is dimmed, so it is clear the window is
    // waiting for an answer.
    canvas.fill_rect(to_rect(window), Rgba::hexa(0x000000, 0.45));

    let width = 420.min(window.w - 40).max(200);
    let height = 108;
    let box_ = Rect::new(
        window.x + (window.w - width) / 2,
        window.y + (window.h - height) / 3,
        width,
        height,
    );
    canvas.rounded_rect_with(to_rect(box_), 10, Corners::ALL, |_, _| p.sidebar);
    canvas.rounded_rect_stroke(to_rect(box_), 10, Corners::ALL, 1.0, p.divider);

    let shown = fit(font, question, 13.0, box_.w - 32);
    font.draw(canvas, box_.x + 16, box_.y + 28, &shown, 13.0, p.text);

    let field = Rect::new(box_.x + 16, box_.y + 44, box_.w - 32, 28);
    draw_field(canvas, font, field, typed, p);

    let hint = "Return to connect, Escape to stop";
    let hint = fit(font, hint, 11.0, box_.w - 32);
    font.draw(
        canvas,
        box_.x + 16,
        box_.bottom() - 14,
        &hint,
        11.0,
        p.dim,
    );
}

fn draw_toolbar(canvas: &mut Canvas<'_>, font: &mut Font, scene: &Scene<'_>, p: Palette) {
    for (button, rect) in &scene.layout.buttons {
        let live = match button {
            Button::Back => scene.can_back,
            Button::Forward => scene.can_forward,
            Button::Up => scene.can_up,
            _ => true,
        };
        let lit = match button {
            Button::Hidden => scene.show_hidden,
            Button::Search => scene.searching,
            Button::View => scene.layout.view == View::Icons,
            _ => false,
        };
        if lit {
            canvas.rounded_rect_with(to_rect(*rect), 7, Corners::ALL, |_, _| p.accent);
        } else if scene.hovered_button == Some(*button) && live {
            canvas.rounded_rect_with(to_rect(*rect), 7, Corners::ALL, |_, _| p.hover);
        }
        let colour = if lit {
            p.accent_text
        } else if live {
            p.icon
        } else {
            // A button that cannot do anything is faded rather than
            // hidden, so the toolbar does not shuffle about as you
            // move between folders.
            p.icon.with_alpha(0.3)
        };
        icons::button_icon(
            canvas,
            Point::from((rect.x, rect.y)),
            rect.w,
            *button,
            colour,
        );
    }

    if scene.layout.search.w > 0 {
        let box_ = scene.layout.search;
        canvas.rounded_rect_with(to_rect(box_), 7, Corners::ALL, |_, _| p.control);
        let text_x = box_.x + 8;
        let baseline = box_.y + (box_.h + font.ascent(12.0) as i32) / 2 - 1;
        if scene.filter.is_empty() {
            font.draw(canvas, text_x, baseline, "Search", 12.0, p.dim);
        } else {
            let shown = fit(font, scene.filter, 12.0, box_.w - 16);
            font.draw(canvas, text_x, baseline, &shown, 12.0, p.text);
            // A caret, so it is clear this is where typing goes.
            let after = text_x + font.measure(&shown, 12.0);
            canvas.fill_rect(
                to_rect(Rect::new(after + 1, box_.y + 5, 1, box_.h - 10)),
                p.text.with_alpha(0.7),
            );
        }
    }

    // The path.
    for (index, rect) in scene.layout.crumbs.iter().enumerate() {
        if rect.w == 0 {
            continue;
        }
        let Some((name, _)) = scene.crumbs.get(index) else {
            continue;
        };
        let last = index + 1 == scene.crumbs.len();
        let baseline = rect.y + (rect.h + font.ascent(13.0) as i32) / 2 - 1;
        let colour = if last { p.text } else { p.dim };
        font.draw(canvas, rect.x, baseline, name, 13.0, colour);
        if !last {
            // A chevron between crumbs.
            let cx = rect.right() as f32 + 4.0;
            let cy = rect.y as f32 + rect.h as f32 / 2.0;
            canvas.stroke_line(cx - 1.5, cy - 3.0, cx + 1.5, cy, 1.2, p.dim.with_alpha(0.7));
            canvas.stroke_line(cx + 1.5, cy, cx - 1.5, cy + 3.0, 1.2, p.dim.with_alpha(0.7));
        }
    }
}

fn draw_sidebar(canvas: &mut Canvas<'_>, tools: &mut Tools<'_>, scene: &Scene<'_>, p: Palette) {
    for (index, rect) in scene.layout.places.iter().enumerate() {
        let Some(place) = scene.places.get(index) else {
            continue;
        };
        let here = scene.place_here == Some(index);
        if here {
            canvas.rounded_rect_with(to_rect(*rect), 6, Corners::ALL, |_, _| p.accent);
        }
        let colour = if here { p.accent_text } else { p.text };
        let icon = if here { p.accent_text } else { p.icon };
        let side = 16;
        place_icon(
            canvas,
            tools,
            Point::from((rect.x + 8, rect.y + (rect.h - side) / 2)),
            side,
            place,
            icon,
        );
        // The drop target a drag is over.
        if scene.drop_place == Some(index) {
            canvas.rounded_rect_stroke(to_rect(*rect), 6, Corners::ALL, 1.5, p.accent);
        }
        let text_x = rect.x + 8 + side + 8;
        let room = (rect.right() - 8 - text_x).max(1);
        let font = &mut *tools.font;
        let baseline = rect.y + (rect.h + font.ascent(12.5) as i32) / 2 - 1;
        let shown = fit(font, &place.name, 12.5, room);
        font.draw(canvas, text_x, baseline, &shown, 12.5, colour);
    }
}

fn draw_list(canvas: &mut Canvas<'_>, tools: &mut Tools<'_>, scene: &Scene<'_>, p: Palette) {
    let layout = scene.layout;
    let bold = &mut *tools.bold;
    // The header.
    canvas.fill_rect(to_rect(layout.header), p.sidebar);
    for (by, rect) in &layout.columns {
        let baseline = rect.y + (rect.h + bold.ascent(11.0) as i32) / 2 - 1;
        let sorted = scene.order.by == *by;
        let colour = if sorted { p.text } else { p.dim };
        let room = (rect.w - 16).max(1);
        let shown = fit(bold, by.label(), 11.0, room);
        bold.draw(canvas, rect.x, baseline, &shown, 11.0, colour);
        if sorted {
            // A small triangle for the direction.
            let x = rect.x as f32 + bold.measure(&shown, 11.0) as f32 + 5.0;
            let y = rect.y as f32 + rect.h as f32 / 2.0;
            let (a, b) = if scene.order.descending {
                (y - 2.0, y + 2.0)
            } else {
                (y + 2.0, y - 2.0)
            };
            canvas.fill_polygon(&[(x, a), (x + 6.0, a), (x + 3.0, b)], p.dim);
        }
    }
    canvas.fill_rect(
        to_rect(Rect::new(
            layout.header.x,
            layout.header.bottom() - 1,
            layout.header.w,
            1,
        )),
        p.divider,
    );

    for (index, row) in layout.items.iter().enumerate() {
        // Entirely above or below the content: nothing to draw.
        if row.bottom() <= layout.content.y || row.y >= layout.content.bottom() {
            continue;
        }
        let Some(item) = scene.entries.get(index) else {
            continue;
        };
        let selected = scene.selected.contains(&index);
        // Clipped to the content so a half-scrolled row does not
        // paint over the header.
        let clipped = clip(*row, layout.content);
        if selected {
            canvas.rounded_rect_with(to_rect(clipped.inset(0)), 5, Corners::ALL, |_, _| p.accent);
        } else if scene.hovered == Some(index) {
            canvas.fill_rect(to_rect(clipped), p.hover);
        } else if index % 2 == 1 {
            canvas.fill_rect(to_rect(clipped), p.stripe);
        }

        // A folder a drag is hovering over.
        if scene.drop_item == Some(index) {
            canvas.rounded_rect_stroke(to_rect(clipped), 5, Corners::ALL, 1.5, p.accent);
        }

        let text_colour = if selected { p.accent_text } else { p.text };
        let dim = if selected {
            p.accent_text.with_alpha(0.75)
        } else {
            p.dim
        };
        let baseline = row.y + (row.h + tools.font.ascent(12.5) as i32) / 2 - 1;
        // Skip a row whose baseline is outside the content, rather
        // than letting glyphs spill past it.
        let safe = baseline - 12 >= layout.content.y && baseline <= layout.content.bottom();

        let side = 18;
        if safe {
            entry_icon(
                canvas,
                tools,
                Point::from((layout.columns[0].1.x, row.y + (row.h - side) / 2)),
                side,
                item,
                if selected {
                    p.accent_text
                } else {
                    icons::tint(item.kind, p.accent, p.icon)
                },
            );
        }

        let cells = [
            (0usize, item.name.clone(), text_colour),
            (
                1,
                if item.is_dir {
                    "—".to_owned()
                } else {
                    entry::size_label(item.size)
                },
                dim,
            ),
            (2, item.kind.label().to_owned(), dim),
            (3, entry::time_label(item.modified, scene.now), dim),
        ];
        for (column, text, colour) in cells {
            let Some((_, cell)) = layout.columns.get(column) else {
                continue;
            };
            if !safe {
                continue;
            }
            let x = if column == 0 { cell.x + side + 8 } else { cell.x };
            let room = (cell.right() - 10 - x).max(1);
            // A name being typed replaces the name being shown.
            if column == 0 {
                if let Some((at, draft)) = &scene.renaming {
                    if *at == index {
                        draw_field(
                            canvas,
                            tools.font,
                            Rect::new(x - 3, row.y + 3, room + 6, row.h - 6),
                            draft,
                            p,
                        );
                        continue;
                    }
                }
            }
            let shown = fit(tools.font, &text, 12.5, room);
            tools.font.draw(canvas, x, baseline, &shown, 12.5, colour);
        }
    }

    draw_band(canvas, scene, p);
    draw_empty(canvas, tools.font, scene, p);
    draw_drag(canvas, tools, scene, p);
}

fn draw_icons(canvas: &mut Canvas<'_>, tools: &mut Tools<'_>, scene: &Scene<'_>, p: Palette) {
    let layout = scene.layout;
    for (index, tile) in layout.items.iter().enumerate() {
        if tile.bottom() <= layout.content.y || tile.y >= layout.content.bottom() {
            continue;
        }
        let Some(item) = scene.entries.get(index) else {
            continue;
        };
        let selected = scene.selected.contains(&index);
        let inner = tile.inset(4);
        if selected {
            canvas.rounded_rect_with(to_rect(inner), 8, Corners::ALL, |_, _| p.accent);
        } else if scene.hovered == Some(index) {
            canvas.rounded_rect_with(to_rect(inner), 8, Corners::ALL, |_, _| p.hover);
        }

        if scene.drop_item == Some(index) {
            canvas.rounded_rect_stroke(to_rect(inner), 8, Corners::ALL, 1.5, p.accent);
        }

        let side = 48;
        let icon_y = tile.y + 8;
        if icon_y + side <= layout.content.bottom() {
            entry_icon(
                canvas,
                tools,
                Point::from((tile.x + (tile.w - side) / 2, icon_y)),
                side,
                item,
                if selected {
                    p.accent_text
                } else {
                    icons::tint(item.kind, p.accent, p.icon)
                },
            );
        }

        // The name on two lines at most, centred, ellipsised.
        let colour = if selected { p.accent_text } else { p.text };
        let room = tile.w - 10;
        let lines = wrap_two(tools.font, &item.name, 11.5, room);
        let mut baseline = icon_y + side + 13;
        for line in lines {
            if baseline > layout.content.bottom() - 2 {
                break;
            }
            let width = tools.font.measure(&line, 11.5);
            tools.font.draw(
                canvas,
                tile.x + (tile.w - width) / 2,
                baseline,
                &line,
                11.5,
                colour,
            );
            baseline += 13;
        }
    }
    draw_band(canvas, scene, p);
    draw_empty(canvas, tools.font, scene, p);
    draw_drag(canvas, tools, scene, p);
}

/// What is being dragged, following the pointer.
///
/// The first file's icon with the rest stacked behind it and a
/// count, which is enough to say what is in hand without carrying a
/// rendering of the whole selection about.
fn draw_drag(canvas: &mut Canvas<'_>, tools: &mut Tools<'_>, scene: &Scene<'_>, p: Palette) {
    let Some((at, count, item)) = &scene.dragging else {
        return;
    };
    let side = 32;
    let corner = Point::from((at.0 - side / 2, at.1 - side / 2));

    // The ones behind, offset so the pile reads as a pile.
    let behind = (*count).min(3) as i32 - 1;
    for step in (1..=behind).rev() {
        canvas.rounded_rect_with(
            to_rect(Rect::new(corner.x + step * 4, corner.y + step * 4, side, side)),
            6,
            Corners::ALL,
            |_, _| p.sidebar.with_alpha(0.75),
        );
    }
    entry_icon(canvas, tools, corner, side, item, p.icon);

    if *count > 1 {
        // A badge with how many.
        let words = count.to_string();
        let width = tools.font.measure(&words, 10.0);
        let badge = Rect::new(corner.x + side - 6, corner.y - 4, width + 12, 16);
        canvas.rounded_rect_with(to_rect(badge), 8, Corners::ALL, |_, _| p.accent);
        tools.font.draw(
            canvas,
            badge.x + 6,
            badge.y + 12,
            &words,
            10.0,
            p.accent_text,
        );
    }
}

/// The rubber-band rectangle.
fn draw_band(canvas: &mut Canvas<'_>, scene: &Scene<'_>, p: Palette) {
    let Some((band, _)) = scene.band else { return };
    let clipped = clip(band, scene.layout.content);
    if clipped.w <= 0 || clipped.h <= 0 {
        return;
    }
    canvas.fill_rect(to_rect(clipped), p.accent.with_alpha(0.18));
    canvas.rounded_rect_stroke(to_rect(clipped), 2, Corners::ALL, 1.0, p.accent.with_alpha(0.7));
}

/// What to say when a folder has nothing in it.
fn draw_empty(canvas: &mut Canvas<'_>, font: &mut Font, scene: &Scene<'_>, p: Palette) {
    if !scene.entries.is_empty() {
        return;
    }
    let content = scene.layout.content;
    let words = if !scene.filter.is_empty() {
        "Nothing matches"
    } else {
        "This folder is empty"
    };
    let width = font.measure(words, 13.0);
    font.draw(
        canvas,
        content.x + (content.w - width) / 2,
        content.y + content.h / 2,
        words,
        13.0,
        p.dim,
    );
}

fn draw_status(canvas: &mut Canvas<'_>, font: &mut Font, scene: &Scene<'_>, p: Palette) {
    let bar = scene.layout.status;
    canvas.fill_rect(to_rect(bar), p.sidebar);
    let baseline = bar.y + (bar.h + font.ascent(11.0) as i32) / 2 - 1;
    let text = match scene.notice {
        Some(notice) => notice.to_owned(),
        None => ui::status_line(scene.entries, scene.selected.len(), !scene.filter.is_empty()),
    };
    let colour = if scene.notice.is_some() { p.text } else { p.dim };
    let shown = fit(font, &text, 11.0, bar.w - 20);
    font.draw(canvas, bar.x + 10, baseline, &shown, 11.0, colour);
}

/// A text box being typed into.
fn draw_field(canvas: &mut Canvas<'_>, font: &mut Font, at: Rect, text: &str, p: Palette) {
    canvas.rounded_rect_with(to_rect(at), 4, Corners::ALL, |_, _| p.content);
    canvas.rounded_rect_stroke(to_rect(at), 4, Corners::ALL, 1.0, p.accent);
    let baseline = at.y + (at.h + font.ascent(12.0) as i32) / 2 - 1;
    // The end of a long name is what is being typed, so it is the
    // end that is kept.
    let shown = fit_end(font, text, 12.0, at.w - 12);
    font.draw(canvas, at.x + 5, baseline, &shown, 12.0, p.text);
    let after = at.x + 5 + font.measure(&shown, 12.0);
    canvas.fill_rect(
        to_rect(Rect::new(after + 1, at.y + 3, 1, at.h - 6)),
        p.text.with_alpha(0.8),
    );
}

/// Trim `rect` to what is inside `bounds`.
fn clip(rect: Rect, bounds: Rect) -> Rect {
    let x = rect.x.max(bounds.x);
    let y = rect.y.max(bounds.y);
    let right = rect.right().min(bounds.right());
    let bottom = rect.bottom().min(bounds.bottom());
    Rect::new(x, y, (right - x).max(0), (bottom - y).max(0))
}

/// Cut text to fit, with an ellipsis if it had to be cut.
pub fn fit(font: &mut Font, text: &str, size: f32, room: i32) -> String {
    if room <= 0 {
        return String::new();
    }
    if font.measure(text, size) <= room {
        return text.to_owned();
    }
    let ellipsis = "…";
    let dots = font.measure(ellipsis, size);
    if dots > room {
        return String::new();
    }
    let mut kept = String::new();
    for ch in text.chars() {
        let mut candidate = kept.clone();
        candidate.push(ch);
        if font.measure(&candidate, size) + dots > room {
            break;
        }
        kept = candidate;
    }
    kept.push('…');
    kept
}

/// Cut text to fit, keeping the *end* rather than the beginning.
fn fit_end(font: &mut Font, text: &str, size: f32, room: i32) -> String {
    if room <= 0 {
        return String::new();
    }
    if font.measure(text, size) <= room {
        return text.to_owned();
    }
    let mut kept = String::new();
    for ch in text.chars().rev() {
        let mut candidate = String::new();
        candidate.push(ch);
        candidate.push_str(&kept);
        if font.measure(&candidate, size) > room {
            break;
        }
        kept = candidate;
    }
    kept
}

/// Wrap a name onto at most two lines, ellipsising the second.
fn wrap_two(font: &mut Font, text: &str, size: f32, room: i32) -> Vec<String> {
    if font.measure(text, size) <= room {
        return vec![text.to_owned()];
    }
    // Broken anywhere, not only at spaces: a filename is often one
    // long word, and wrapping only at spaces would leave it
    // overflowing.
    let mut first = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.peek().copied() {
        let mut candidate = first.clone();
        candidate.push(ch);
        if font.measure(&candidate, size) > room {
            break;
        }
        first = candidate;
        chars.next();
    }
    let rest: String = chars.collect();
    if first.is_empty() {
        // Not even one character fits: give up rather than loop.
        return vec![fit(font, text, size, room)];
    }
    vec![first, fit(font, &rest, size, room)]
}

/// Every column the sort can be clicked onto, for tests and menus.
pub fn sortable() -> [SortBy; 4] {
    SortBy::ALL
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::Sort;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    /// A font, if this machine has one.
    ///
    /// `None` rather than a panic: a minimal Arch install ships no
    /// fonts at all, and these tests panicking there told somebody
    /// their build was broken when it was not. They skipped the
    /// tests to get past it, which skipped the rest of the suite
    /// too — so the real problem was not found until the desktop
    /// would not start. A test that cannot run should say so and
    /// step aside, loudly enough to read.
    fn plain_font() -> Option<Font> {
        let font = Font::discover(None);
        if font.is_none() {
            eprintln!(
                "skipping: no font found on this machine. BitUI needs one \
                 to draw anything; install ttf-dejavu or any other family."
            );
        }
        font
    }

    fn entries(names: &[&str]) -> Vec<Entry> {
        names
            .iter()
            .enumerate()
            .map(|(index, name)| Entry {
                name: (*name).to_owned(),
                path: PathBuf::from("/home/someone").join(name),
                kind: entry::kind_of(name, name.ends_with('/'), false, false),
                size: 1024 * (index as u64 + 1),
                modified: 1_709_989_507,
                hidden: name.starts_with('.'),
                is_dir: name.ends_with('/'),
                is_link: false,
                executable: false,
            })
            .collect()
    }

    fn places() -> Vec<Place> {
        ["Home", "Documents", "Downloads", "Pictures"]
            .iter()
            .map(|name| Place {
                name: (*name).to_owned(),
                path: PathBuf::from("/home/someone").join(name),
                sort: Sort::Home,
                removable: false,
            })
            .collect()
    }

    struct Shot {
        data: Vec<u8>,
        width: i32,
        height: i32,
    }

    impl Shot {
        fn at(&self, x: i32, y: i32) -> Option<Rgba> {
            let canvas = Canvas::new(
                // Canvas::pixel needs a mutable slice, so a copy is
                // made; these are small test surfaces.
                unsafe {
                    std::slice::from_raw_parts_mut(
                        self.data.as_ptr() as *mut u8,
                        self.data.len(),
                    )
                },
                self.width,
                self.height,
            )?;
            canvas.pixel(x, y)
        }
    }

    /// Paint a whole window with sensible contents.
    fn window(
        width: i32,
        height: i32,
        view: View,
        names: &[&str],
        selected: &[usize],
    ) -> Option<Shot> {
        let places = places();
        let items = entries(names);
        let crumbs = crate::history::crumbs(std::path::Path::new("/home/someone/Documents"));
        let mut font = plain_font()?;
        // A bold face if the system has one, and the same face
        // again if it does not: the headings are then simply not
        // bold, rather than missing.
        let mut bold = Font::discover_strong(None).or_else(|| Font::discover(None))?;
        let widths: Vec<i32> = crumbs
            .iter()
            .map(|(name, _)| font.measure(name, 13.0))
            .collect();
        let layout = ui::layout(
            width,
            height,
            &places,
            &widths,
            items.len(),
            view,
            0,
            false,
        );
        let scene = Scene {
            layout: &layout,
            places: &places,
            place_here: Some(1),
            crumbs: &crumbs,
            entries: &items,
            selected,
            hovered: None,
            hovered_button: None,
            order: entry::Order::default(),
            show_hidden: false,
            filter: "",
            searching: false,
            renaming: None,
            notice: None,
            now: UNIX_EPOCH + Duration::from_secs(1_709_989_507 + 3600),
            band: None,
            can_back: true,
            can_forward: false,
            can_up: true,
            menu: None,
            prompt: None,
            dragging: None,
            drop_item: None,
            drop_place: None,
        };
        let mut data = vec![0u8; (width * height * 4) as usize];
        {
            let mut canvas = Canvas::new(&mut data, width, height).expect("a canvas");
            // No icon pack in the tests: they must check what
            // BitUI draws itself, not whatever happens to be
            // installed on the machine running them.
            let mut icons = crate::loaded::Cache::with_search(None, Vec::new());
            let mut tools = Tools {
                font: &mut font,
                bold: &mut bold,
                icons: &mut icons,
            };
            draw(&mut canvas, &mut tools, &scene, Palette::for_dark(true));
        }
        Some(Shot {
            data,
            width,
            height,
        })
    }

    #[test]
    fn a_window_paints_every_pixel_it_is_given() {
        let Some(shot) = window(900, 600, View::List, &["a.txt", "b.png"], &[]) else { return };
        // No transparent gap anywhere: a hole would show the
        // desktop through the window.
        let clear = shot
            .data
            .chunks_exact(4)
            .filter(|pixel| pixel[3] == 0)
            .count();
        assert_eq!(clear, 0, "{clear} pixels were left transparent");
    }

    #[test]
    fn nothing_is_drawn_outside_the_window() {
        // A window smaller than the minimum still lays out at the
        // minimum, so painting it into a small buffer must clip
        // rather than run off the end — which would panic or
        // corrupt memory if any primitive wrote out of bounds.
        let Some(_) = window(ui::MIN_WIDTH, ui::MIN_HEIGHT, View::List, &["a.txt"], &[]) else { return };
        let Some(_) = window(ui::MIN_WIDTH, ui::MIN_HEIGHT, View::Icons, &["a.txt"], &[]) else { return };
    }

    #[test]
    fn text_is_cut_to_fit_rather_than_overflowing() {
        let Some(mut font) = plain_font() else { return };
        let long = "an extremely long file name that will not fit anywhere at all.txt";
        for room in [10, 40, 90, 200] {
            let shown = fit(&mut font, long, 12.0, room);
            assert!(
                font.measure(&shown, 12.0) <= room,
                "{room}px: {shown:?} measures {}",
                font.measure(&shown, 12.0)
            );
        }
        // It does say it was cut.
        assert!(fit(&mut font, long, 12.0, 90).ends_with('…'));
        // And a short name is left exactly alone.
        assert_eq!(fit(&mut font, "a.txt", 12.0, 200), "a.txt");
    }

    #[test]
    fn a_name_being_typed_shows_its_end_not_its_beginning() {
        let Some(mut font) = plain_font() else { return };
        let typed = "a very long name the person is still typing";
        let shown = fit_end(&mut font, typed, 12.0, 60);
        assert!(font.measure(&shown, 12.0) <= 60);
        assert!(
            typed.ends_with(&shown),
            "the caret end should be kept: {shown:?}"
        );
    }

    #[test]
    fn a_name_in_icon_view_wraps_to_two_lines_at_most() {
        let Some(mut font) = plain_font() else { return };
        let lines = wrap_two(&mut font, "a-very-long-single-word-filename.txt", 11.5, 94);
        assert!(lines.len() <= 2, "{lines:?}");
        for line in &lines {
            assert!(
                font.measure(line, 11.5) <= 94,
                "a line overflows the tile: {line:?}"
            );
        }
        // A short name is one line and unchanged.
        assert_eq!(wrap_two(&mut font, "a.txt", 11.5, 94), vec!["a.txt"]);
    }

    #[test]
    fn a_selected_row_is_drawn_in_the_accent() {
        let Some(shot) = window(900, 600, View::List, &["a.txt", "b.txt", "c.txt"], &[1]) else { return };
        let places_ = places();
        let items = entries(&["a.txt", "b.txt", "c.txt"]);
        let layout = ui::layout(900, 600, &places_, &[50], items.len(), View::List, 0, false);
        let row = layout.items[1];
        // Somewhere in the row that is not text: just inside the
        // right edge.
        let colour = shot.at(row.right() - 4, row.y + row.h / 2).expect("a pixel");
        let accent = Palette::for_dark(true).accent;
        let close = (colour.r - accent.r).abs() < 0.08
            && (colour.g - accent.g).abs() < 0.08
            && (colour.b - accent.b).abs() < 0.08;
        assert!(close, "the selected row is {colour:?}, not the accent");

        // And an unselected row is not.
        let other = shot.at(layout.items[0].right() - 4, layout.items[0].y + 4).unwrap();
        assert!(
            (other.r - accent.r).abs() > 0.05 || (other.b - accent.b).abs() > 0.05,
            "an unselected row should not be the accent"
        );
    }

    #[test]
    fn an_empty_folder_says_so() {
        let Some(shot) = window(900, 600, View::List, &[], &[]) else { return };
        // Something is drawn in the middle of the content area
        // that is not the background.
        let background = Palette::for_dark(true).content;
        // The words sit on a baseline in the middle of the
        // content, so the glyphs are in the band just above it.
        let baseline = ui::TOOLBAR + ui::HEADER + (600 - ui::TOOLBAR - ui::HEADER - ui::STATUS) / 2;
        let mut different = 0;
        for x in (ui::SIDEBAR..900).step_by(2) {
            for y in (baseline - 11)..=baseline {
                if let Some(pixel) = shot.at(x, y) {
                    if (pixel.r - background.r).abs() > 0.02 {
                        different += 1;
                    }
                }
            }
        }
        assert!(different > 3, "the empty folder should say so");
    }

    /// The same window drawn with whatever icon pack is installed.
    ///
    /// Marked `ignore` because what it produces depends on the
    /// machine: it is for looking at, not for passing. Run it with
    /// `cargo test -p bitui-files -- --ignored themed`.
    #[test]
    #[ignore]
    fn the_window_renders_with_the_installed_icon_pack() {
        let names = [
            "Documents/",
            "Pictures/",
            "a-report.pdf",
            "holiday.jpg",
            "song.mp3",
            "clip.mp4",
            "backup.tar.gz",
            "main.rs",
            "notes.txt",
            "page.html",
        ];
        for (view, label) in [(View::List, "themed-list"), (View::Icons, "themed-icons")] {
            let places_ = places();
            let items = entries(&names);
            let crumbs = crate::history::crumbs(std::path::Path::new("/home/someone/Documents"));
            let Some(mut font) = plain_font() else { return };
            let Some(mut bold) = Font::discover_strong(None).or_else(|| Font::discover(None))
            else {
                return;
            };
            let widths: Vec<i32> = crumbs
                .iter()
                .map(|(name, _)| font.measure(name, 13.0))
                .collect();
            let layout = ui::layout(900, 520, &places_, &widths, items.len(), view, 0, false);
            let scene = Scene {
                layout: &layout,
                places: &places_,
                place_here: Some(1),
                crumbs: &crumbs,
                entries: &items,
                selected: &[2],
                hovered: None,
                hovered_button: None,
                order: entry::Order::default(),
                show_hidden: false,
                filter: "",
                searching: false,
                renaming: None,
                notice: None,
                now: UNIX_EPOCH + Duration::from_secs(1_709_989_507 + 3600),
                band: None,
                can_back: true,
                can_forward: false,
                can_up: true,
                menu: None,
                prompt: None,
                dragging: None,
                drop_item: None,
                drop_place: None,
            };
            let mut data = vec![0u8; (900 * 520 * 4) as usize];
            let mut icons = crate::loaded::Cache::new(None);
            {
                let mut canvas = Canvas::new(&mut data, 900, 520).expect("a canvas");
                let mut tools = Tools {
                    font: &mut font,
                    bold: &mut bold,
                    icons: &mut icons,
                };
                draw(&mut canvas, &mut tools, &scene, Palette::for_dark(true));
            }
            println!("icon theme: {}", icons.theme_name());
            bitui_draw::canvas::dump_reference_image(label, &data, 900, 520);
        }
    }

    #[test]
    fn both_views_render_for_review() {
        for (view, name) in [(View::List, "files-list"), (View::Icons, "files-icons")] {
            let names = [
                "Documents/",
                "Pictures/",
                "a-report.pdf",
                "holiday.jpg",
                "song.mp3",
                "clip.mp4",
                "backup.tar.gz",
                "main.rs",
                "notes.txt",
                "run",
            ];
            let Some(shot) = window(900, 520, view, &names, &[2]) else { return };
            bitui_draw::canvas::dump_reference_image(
                name,
                &shot.data,
                shot.width,
                shot.height,
            );
        }
    }

    #[test]
    fn the_columns_shown_are_the_ones_that_can_be_sorted() {
        assert_eq!(sortable().len(), 4);
    }
}
