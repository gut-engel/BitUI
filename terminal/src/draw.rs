//! Painting the window: the tab strip, then the screen in front of it.

use bitui_draw::canvas::{Canvas, Corners};
use bitui_draw::text::Font;
use smithay::utils::{Point, Rectangle, Size};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::Buffer;
use wayland_client::protocol::wl_shm;
use wayland_client::QueueHandle;

use crate::engine::paint::Palette;
use crate::{tabs, App};

impl App {
    pub(crate) fn draw(&mut self, _qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let (width, height) = (self.width, self.height);
        let stride = width * 4;

        let buffer = match self.buffer.take() {
            Some(buffer) => buffer,
            None => match self
                .pool
                .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
            {
                Ok((buffer, _)) => buffer,
                Err(error) => {
                    tracing::error!(%error, "could not get a buffer to draw into");
                    return;
                }
            },
        };

        // Everything read off `self` is read before the pool is borrowed
        // for the pixels, because that borrow lasts the whole block.
        let palette = self.palette();
        let strip = tabs::strip_height(self.tabs.len());
        let titles: Vec<String> = self.tabs.iter().map(|tab| tab.title().to_owned()).collect();
        let active = self.active;
        let metrics = self.metrics;

        let mut buffer: Buffer = buffer;
        let App {
            pool, font, tabs: open_tabs, ..
        } = self;
        let data = match pool.canvas(&buffer) {
            Some(data) => data,
            None => {
                // The compositor still holds the last one. Take a second
                // rather than skip the frame, or a window being dragged
                // stops repainting.
                match pool.create_buffer(width, height, stride, wl_shm::Format::Argb8888) {
                    Ok((second, data)) => {
                        buffer = second;
                        data
                    }
                    Err(error) => {
                        tracing::error!(%error, "could not get a second buffer");
                        return;
                    }
                }
            }
        };

        {
            let Some(mut canvas) = Canvas::new(data, width, height) else {
                tracing::error!("the buffer was the wrong size to draw into");
                return;
            };
            canvas.clear();

            if strip > 0 {
                paint_strip(&mut canvas, &palette, font, width, &titles, active);
            }

            if let Some(tab) = open_tabs.get(active) {
                crate::engine::paint::paint(
                    &mut canvas,
                    &tab.terminal.screen.grid,
                    &palette,
                    &metrics,
                    font,
                    Point::from((0, strip)),
                    Size::from((width, (height - strip).max(1))),
                    0,
                    tab.scroll,
                    true,
                );

                // A scrollbar, only while the view is back in the history.
                // At the prompt a terminal shows nothing.
                let history = tab.terminal.screen.grid.scrollback_len();
                if tab.scroll > 0 && history > 0 {
                    let track = (height - strip).max(1);
                    let rows = tab.terminal.screen.grid.rows();
                    let total = (history + rows) as f32;
                    let visible = (rows as f32 / total).clamp(0.05, 1.0);
                    let thumb = ((track as f32 * visible) as i32).max(20);
                    let down = 1.0 - tab.scroll as f32 / history as f32;
                    let y = strip + ((track - thumb) as f32 * down) as i32;
                    let bar = Rectangle::new(
                        Point::from((width - 6, y)),
                        Size::from((3, thumb)),
                    );
                    canvas.rounded_rect_with(bar, 1, Corners::ALL, |_, _| {
                        palette.foreground.with_alpha(0.28)
                    });
                }
            }
        }

        self.window.wl_surface().damage_buffer(0, 0, width, height);
        // No frame callback is asked for. The event loop draws whenever
        // anything has changed, which a terminal needs: its shell speaks
        // when it likes, not when the compositor next offers a frame.
        if let Err(error) = buffer.attach_to(self.window.wl_surface()) {
            tracing::error!(%error, "could not attach the buffer");
            return;
        }
        self.window.commit();
        self.buffer = Some(buffer);
        self.dirty = false;
    }
}

/// The tab strip. Only drawn when there is more than one tab.
fn paint_strip(
    canvas: &mut Canvas<'_>,
    palette: &Palette,
    font: &mut Font,
    width: i32,
    titles: &[String],
    active: usize,
) {
    let height = tabs::STRIP_HEIGHT;
    let whole = Rectangle::new(Point::from((0, 0)), Size::from((width, height)));
    // A shade off the terminal's own background, so the strip reads as
    // part of the window rather than a bar bolted to the top of it.
    let behind = if palette.background.r > 0.5 {
        palette.background.darken(0.05)
    } else {
        palette.background.lighten(0.05)
    };
    canvas.rounded_rect_with(whole, 0, Corners::ALL, |_, _| behind);

    let size = 12.0;
    let ascent = font.ascent(size).round() as i32;
    let baseline = (height - ascent) / 2 + ascent;

    for (index, rect) in tabs::tab_rects(width, titles.len()).into_iter().enumerate() {
        let is_active = index == active;
        if is_active {
            // The active tab is the terminal's own colour, so it reads as
            // continuous with the screen below it.
            canvas.rounded_rect_with(rect, 0, Corners::ALL, |_, _| palette.background);
        }
        // A hairline between tabs, except to the left of the active one,
        // where the colour change already separates them.
        if index > 0 && !is_active && index != active + 1 {
            let seam = Rectangle::new(
                Point::from((rect.loc.x, 6)),
                Size::from((1, height - 12)),
            );
            canvas.rounded_rect_with(seam, 0, Corners::ALL, |_, _| {
                palette.foreground.with_alpha(0.12)
            });
        }

        // The title, elided to fit whatever room the tab has.
        let room = rect.size.w - 20 - if is_active { 18 } else { 0 };
        let label = elide(font, &titles[index], size, room.max(0));
        let alpha = if is_active { 0.92 } else { 0.55 };
        font.draw(
            canvas,
            rect.loc.x + 10,
            baseline,
            &label,
            size,
            palette.foreground.with_alpha(alpha),
        );

        // The cross, on the active tab only.
        if is_active {
            let close = tabs::close_rect(rect);
            let inset = 4.5;
            let x0 = close.loc.x as f32 + inset;
            let y0 = close.loc.y as f32 + inset;
            let x1 = (close.loc.x + close.size.w) as f32 - inset;
            let y1 = (close.loc.y + close.size.h) as f32 - inset;
            let ink = palette.foreground.with_alpha(0.55);
            canvas.stroke_line(x0, y0, x1, y1, 1.3, ink);
            canvas.stroke_line(x0, y1, x1, y0, 1.3, ink);
        }
    }

    // The plus.
    let plus = tabs::new_tab_rect(width);
    let cx = plus.loc.x as f32 + plus.size.w as f32 / 2.0;
    let cy = plus.size.h as f32 / 2.0;
    let reach = 5.0;
    let ink = palette.foreground.with_alpha(0.55);
    canvas.stroke_line(cx - reach, cy, cx + reach, cy, 1.3, ink);
    canvas.stroke_line(cx, cy - reach, cx, cy + reach, 1.3, ink);

    // A hairline under the whole strip, broken by the active tab, which
    // runs into the screen below.
    let rule = Rectangle::new(
        Point::from((0, height - 1)),
        Size::from((width, 1)),
    );
    canvas.rounded_rect_with(rule, 0, Corners::ALL, |_, _| {
        palette.foreground.with_alpha(0.10)
    });
    if let Some(rect) = tabs::tab_rects(width, titles.len()).get(active) {
        let under = Rectangle::new(
            Point::from((rect.loc.x, height - 1)),
            Size::from((rect.size.w, 1)),
        );
        canvas.rounded_rect_with(under, 0, Corners::ALL, |_, _| palette.background);
    }
}

/// Shorten a title until it fits, with an ellipsis.
fn elide(font: &mut Font, text: &str, size: f32, room: i32) -> String {
    if room <= 0 {
        return String::new();
    }
    if font.measure(text, size) <= room {
        return text.to_owned();
    }
    let mut cut: Vec<char> = text.chars().collect();
    while !cut.is_empty() {
        cut.pop();
        let candidate: String = cut.iter().collect::<String>() + "…";
        if font.measure(&candidate, size) <= room {
            return candidate;
        }
    }
    String::new()
}
