//! Painting the four window controls.
//!
//! Four matte circles and nothing else: no face behind them, no border, no
//! separator, no title. The window's own surface is the background, and the
//! controls float on it. Everything BitUI could have drawn around them would
//! have been a seam.
//!
//! That one decision drives the whole of this file. Because the background is
//! whatever the application happens to draw — a white document, a black
//! terminal, a photograph — the controls cannot rely on contrast with a known
//! surface the way a control on a grey titlebar can. So each one carries a
//! soft contact shadow underneath it and a faint inner ring: enough to read
//! as a solid object on any background, far short of a backing plate.
//!
//! The look is BitUI's own drawing in the language of a **modern** macOS
//! window — flat, matte, with symbols that appear only under the pointer. No
//! gloss, no bevels, no specular highlights. No Apple artwork is used, copied
//! or traced; what is reproduced is a set of proportions and a drawing style,
//! from the primitives in [`crate::shell::draw::canvas`].
//!
//! The palette lives in [`Palette`], with a light and a dark variant, so the
//! appearance work in M8 has one place to change and dark mode is not bolted
//! on later.

use smithay::utils::{Logical, Point, Rectangle, Size};

use super::geometry::{button_circle, Control, Metrics};
use crate::config::Theme;
use crate::shell::draw::canvas::{round_corners, Canvas, Rgba};

/// Every colour the frame and the dialog use.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// The four controls, in BitUI order.
    pub force_kill: Rgba,
    pub close: Rgba,
    pub minimize: Rgba,
    pub zoom: Rgba,
    /// What all four become when the window is not focused.
    pub inactive_control: Rgba,
    /// The notch the controls sit on: its face, the hairline round its free
    /// edges, and the shadow it casts on the application below.
    pub notch: Rgba,
    pub notch_edge: Rgba,
    pub notch_shadow: Rgba,
    /// The faint ring just inside a control's edge, which stops a pale one
    /// dissolving into a pale background.
    pub control_ring: Rgba,
    /// The contact shadow under a control. It is what lets the controls sit
    /// on an application's own pixels — of any colour — and still read as
    /// objects rather than as stains.
    pub control_shadow: Rgba,
    /// The symbol inside a control, revealed when the pointer is near them.
    pub glyph: Rgba,

    /// The force-kill dialog's sheet. Unlike a window, a dialog floats free
    /// over the desktop, so it keeps a faint edge to define it against the
    /// wallpaper — an outline of a floating object, not a seam between two
    /// pieces of chrome. A soft drop shadow replaces it in M8.
    pub sheet_edge: Rgba,
    pub sheet_top: Rgba,
    pub sheet_bottom: Rgba,
    /// Dialog heading and body text.
    pub sheet_title: Rgba,
    pub sheet_body: Rgba,
    /// A dialog button that is not the default.
    pub button_face: Rgba,
    pub button_label: Rgba,
    /// The accent colour, used to fill the default button.
    pub accent: Rgba,
    pub accent_label: Rgba,
}

impl Default for Palette {
    fn default() -> Self {
        Self::light()
    }
}

impl Palette {
    pub fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self::light(),
            Theme::Dark => Self::dark(),
        }
    }

    /// The default appearance.
    ///
    /// The values are written as hex because that is how they are specified,
    /// and they are the measured sRGB values of the system they follow rather
    /// than something approximated by eye. Getting these exactly right is
    /// most of the difference between a desktop that looks considered and one
    /// that looks like a theme.
    pub fn light() -> Self {
        Self {
            // The traffic lights, at their published values.
            // BitUI's RED is force-quit rather than close, so it takes the
            // red; GREY is the fourth control and is BitUI's own, chosen to
            // sit in the same family without reading as a disabled button.
            force_kill: Rgba::hex(0xFF5F57),
            close: Rgba::hex(0xC6CAD1),
            minimize: Rgba::hex(0xFEBC2E),
            zoom: Rgba::hex(0x28C840),
            inactive_control: Rgba::hex(0xD5D5D5),
            // Barely there. A visible ring is what makes a control look
            // drawn-on rather than part of the window.
            control_ring: Rgba::hexa(0x000000, 0.07),
            control_shadow: Rgba::hexa(0x000000, 0.20),
            // Unused: each control tints its own symbol, see `glyph_for`.
            glyph: Rgba::hexa(0x000000, 0.55),

            // The notch: the system's window-chrome grey, a shade off the
            // window background so it reads as a surface in front of the
            // application rather than as part of it.
            notch: Rgba::hex(0xF2F2F4),
            notch_edge: Rgba::hexa(0x000000, 0.10),
            notch_shadow: Rgba::hexa(0x000000, 0.30),

            sheet_edge: Rgba::hexa(0x000000, 0.14),
            // The alert sheet: the system's window background, and its label
            // colours at the opacities the system uses for primary and
            // secondary text.
            sheet_top: Rgba::hex(0xECECEC),
            sheet_bottom: Rgba::hex(0xE6E6E6),
            sheet_title: Rgba::hexa(0x000000, 0.85),
            sheet_body: Rgba::hexa(0x3C3C43, 0.60),
            button_face: Rgba::hex(0xFFFFFF),
            button_label: Rgba::hexa(0x000000, 0.85),
            // System blue.
            accent: Rgba::hex(0x007AFF),
            accent_label: Rgba::hex(0xFFFFFF),
        }
    }

    pub fn dark() -> Self {
        Self {
            // The traffic lights do not change between appearances; the
            // window behind them does.
            force_kill: Rgba::hex(0xFF5F57),
            close: Rgba::hex(0x7E838B),
            minimize: Rgba::hex(0xFEBC2E),
            zoom: Rgba::hex(0x28C840),
            inactive_control: Rgba::hex(0x565658),
            control_ring: Rgba::hexa(0x000000, 0.14),
            control_shadow: Rgba::hexa(0x000000, 0.34),
            glyph: Rgba::hexa(0x000000, 0.60),

            notch: Rgba::hex(0x1F1F21),
            notch_edge: Rgba::hexa(0xFFFFFF, 0.08),
            notch_shadow: Rgba::hexa(0x000000, 0.55),

            sheet_edge: Rgba::hexa(0x000000, 0.50),
            sheet_top: Rgba::hex(0x3A3A3C),
            sheet_bottom: Rgba::hex(0x2C2C2E),
            sheet_title: Rgba::hexa(0xFFFFFF, 0.85),
            sheet_body: Rgba::hexa(0xEBEBF5, 0.60),
            button_face: Rgba::hex(0x545458),
            button_label: Rgba::hexa(0xFFFFFF, 0.85),
            accent: Rgba::hex(0x0A84FF),
            accent_label: Rgba::hex(0xFFFFFF),
        }
    }

    /// The colour of the symbol inside a control.
    ///
    /// Not black on every button: each symbol is a dark, saturated version of
    /// the button's own hue, so the × on GREY and the square on RED read as
    /// belonging to the thing they are drawn on. Flat black symbols are the
    /// single clearest tell of a cheap imitation of this control set.
    pub fn glyph_for(&self, control: Control) -> Rgba {
        match control {
            Control::ForceKill => Rgba::hexa(0x4D0000, 0.72),
            Control::Close => Rgba::hexa(0x1F2429, 0.60),
            Control::Minimize => Rgba::hexa(0x5A3A00, 0.72),
            Control::Zoom => Rgba::hexa(0x0A4D0A, 0.72),
        }
    }

    pub fn control(&self, control: Control) -> Rgba {
        match control {
            Control::ForceKill => self.force_kill,
            Control::Close => self.close,
            Control::Minimize => self.minimize,
            Control::Zoom => self.zoom,
        }
    }
}

/// Everything the painter needs to know about one window's controls, and the
/// only thing it is allowed to depend on. Two states that compare equal must
/// produce identical pixels — that is what makes it safe to skip a repaint,
/// and an idle desktop repaints nothing at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlsState {
    pub focused: bool,
    /// Whether the pointer is near this window's controls. Their symbols
    /// appear as a group when it is, the way the originals do.
    pub pointer_over: bool,
    pub hovered: Option<Control>,
    pub pressed: Option<Control>,
    /// Whether to draw the notch behind the controls.
    pub notch: bool,
    /// The window's own corner radius, so the notch can follow the corner it
    /// hangs from. Part of the state because changing it must repaint.
    pub corner_radius: i32,
}

/// Paint the controls into `canvas`, which must be [`Metrics::overlay_size`].
///
/// Everything the canvas is not covered by a control stays fully transparent,
/// so the application's own pixels show through: this surface is composited
/// over the window, not in place of any part of it.
pub fn paint_controls(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    palette: &Palette,
    state: &ControlsState,
) {
    canvas.clear();
    if state.notch {
        paint_notch(canvas, metrics, palette, state);
    }
    for control in Control::ORDER {
        paint_control(canvas, metrics, palette, state, control);
    }
}

/// The notch: the surface the four controls sit on.
///
/// # Why there is one
///
/// BitUI has no titlebar, so the controls float on the window's own content.
/// For an application that leaves its top-left corner clear that is exactly
/// right, and it is the whole point of a seamless window. For one that does
/// not — a browser, whose tab strip and sidebar button start at the very top
/// of the window — the four controls land on top of working controls of the
/// application's own, and both become hard to read and hard to hit.
///
/// Reserving a strip across the window would fix it and would be a titlebar,
/// which is the thing BitUI does not have. The notch is the narrow version:
/// it covers only the corner the controls actually occupy, it hangs from the
/// window's top-left corner and follows that corner's radius, and the rest of
/// the window's top edge is untouched.
///
/// It is opaque on purpose. A translucent scrim would leave the application's
/// pixels showing faintly through the controls, which is the problem rather
/// than a softer version of it.
fn paint_notch(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    palette: &Palette,
    state: &ControlsState,
) {
    let rect = metrics.notch_rect();
    let (w, h) = (rect.size.w as f32, rect.size.h as f32);
    // The top-left follows the window's own corner. The top-right is square:
    // that edge is the window's top edge, and the notch is cut off by it
    // rather than curving away from it — which is what makes the shape read
    // as a notch rather than as a floating tab.
    let top_left = metrics.corner_radius_for(state.corner_radius) as f32;
    let bottom = metrics.notch_corner as f32;
    let outline = round_corners(
        &[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)],
        &[top_left, 0.0, bottom, bottom],
    );

    // A soft shadow below it, so the notch sits over the application rather
    // than looking like a hole cut in it.
    for (drop, alpha) in [(2.4, 0.30), (1.4, 0.35), (0.6, 0.35)] {
        let shadow = palette.notch_shadow;
        let offset: Vec<(f32, f32)> = outline
            .iter()
            .map(|(x, y)| (*x, *y + drop))
            .collect();
        canvas.fill_polygon(&offset, shadow.with_alpha(shadow.a * alpha));
    }

    canvas.fill_polygon(&outline, palette.notch);

    // A hairline along the free edges. Without it the notch and a window of a
    // similar colour merge into one shape and the controls look like they are
    // floating in nothing.
    for pair in 0..outline.len() {
        let (x0, y0) = outline[pair];
        let (x1, y1) = outline[(pair + 1) % outline.len()];
        // Not along the top edge: there the notch meets the window's own
        // edge, and a line there would read as a seam.
        if y0 <= 0.5 && y1 <= 0.5 {
            continue;
        }
        canvas.stroke_line(x0, y0, x1, y1, 1.0, palette.notch_edge);
    }
}

/// One control: a contact shadow, a matte circle, a faint inner ring, and its
/// symbol when the pointer is near.
fn paint_control(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    palette: &Palette,
    state: &ControlsState,
    control: Control,
) {
    let circle = button_circle(metrics, control);
    let radius = circle.size.w as f32 / 2.0;
    let cx = circle.loc.x as f32 + radius;
    let cy = circle.loc.y as f32 + radius;

    let mut base = if state.focused {
        palette.control(control)
    } else {
        // Unfocused windows lose their control colours entirely, so only the
        // active window's RED is ever vivid enough to draw the eye.
        palette.inactive_control
    };

    // On the desktop this follows, hovering reveals the symbols and leaves the
    // circles alone. BitUI adds a slight shift under the pointer as well: with
    // four controls rather than three, and one of them destructive, knowing
    // exactly which one is under the cursor is worth more than the purity of
    // the original.
    if state.hovered == Some(control) {
        base = base.lighten(0.10);
    }
    if state.pressed == Some(control) {
        base = base.darken(0.18);
    }

    // The contact shadow, first: two soft rings a little below the circle,
    // the outer one fainter. With no titlebar behind them the controls would
    // otherwise float on an application's own white page with nothing to
    // separate them from it.
    let shadow = palette.control_shadow;
    let drop = (radius * 0.14).max(0.5);
    canvas.fill_circle(cx, cy + drop * 2.0, radius + 1.0, shadow.with_alpha(shadow.a * 0.45));
    canvas.fill_circle(cx, cy + drop, radius + 0.4, shadow);

    canvas.fill_circle(cx, cy, radius, base);
    // A faint ring just inside the edge, so a pale control does not dissolve
    // into a pale background.
    canvas.stroke_circle(cx, cy, radius, 1.0, palette.control_ring);

    if state.pointer_over {
        let glyph = if state.focused {
            palette.glyph_for(control)
        } else {
            // An unfocused window's controls are all one grey, so a hue-tinted
            // symbol on them would be the only colour left and would draw the
            // eye to the wrong window.
            palette.glyph
        };
        paint_glyph(canvas, control, cx, cy, radius, glyph);
    }
}

/// The symbol inside a control.
///
/// Deliberately not four variations on a cross: RED and GREY sit next to each
/// other and do very different things, so they get plainly different symbols.
/// A filled square is the universal "stop this process"; the cross is "close
/// this window". GREEN carries the two outward arrowheads a modern zoom
/// control has, and YELLOW the minimize bar.
fn paint_glyph(
    canvas: &mut Canvas<'_>,
    control: Control,
    cx: f32,
    cy: f32,
    radius: f32,
    colour: Rgba,
) {
    // Thin and small, as on a modern control: about one pixel of ink at the
    // 12px size, scaling up with the band rather than staying hairline on a
    // large one. The symbols are a hint, not a label.
    let thickness = (radius * 0.19).clamp(1.0, 2.5);
    let reach = radius * 0.40;

    match control {
        // RED: a filled square. Stop.
        Control::ForceKill => {
            let half = radius * 0.26;
            let rect: Rectangle<i32, Logical> = Rectangle::new(
                Point::from(((cx - half).round() as i32, (cy - half).round() as i32)),
                Size::from((
                    (half * 2.0).round().max(1.0) as i32,
                    (half * 2.0).round().max(1.0) as i32,
                )),
            );
            canvas.fill_rect(rect, colour);
        }
        // GREY: a cross. Close.
        Control::Close => {
            canvas.stroke_line(
                cx - reach,
                cy - reach,
                cx + reach,
                cy + reach,
                thickness,
                colour,
            );
            canvas.stroke_line(
                cx - reach,
                cy + reach,
                cx + reach,
                cy - reach,
                thickness,
                colour,
            );
        }
        // YELLOW: a bar. Minimize.
        Control::Minimize => {
            canvas.stroke_line(cx - reach, cy, cx + reach, cy, thickness, colour);
        }
        // GREEN: two arrowheads pointing out of opposite corners. Zoom.
        Control::Zoom => {
            let tip = radius * 0.46;
            let size = radius * 0.52;
            // Top-left arrowhead: a right triangle with its square corner at
            // the top left and its hypotenuse facing the centre.
            canvas.fill_triangle(
                (cx - tip, cy - tip),
                (cx - tip + size, cy - tip),
                (cx - tip, cy - tip + size),
                colour,
            );
            // Bottom-right arrowhead, mirrored.
            canvas.fill_triangle(
                (cx + tip, cy + tip),
                (cx + tip - size, cy + tip),
                (cx + tip, cy + tip - size),
                colour,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::controls::geometry::button_hit;
    use crate::shell::draw::canvas::BYTES_PER_PIXEL;

    struct Surface {
        data: Vec<u8>,
        width: i32,
        height: i32,
    }

    impl Surface {
        fn new(width: i32, height: i32) -> Self {
            Self {
                data: vec![0u8; width as usize * height as usize * BYTES_PER_PIXEL],
                width,
                height,
            }
        }

        fn canvas(&mut self) -> Canvas<'_> {
            Canvas::new(&mut self.data, self.width, self.height).unwrap()
        }

        fn pixel(&mut self, x: i32, y: i32) -> Rgba {
            self.canvas().pixel(x, y).unwrap()
        }
    }

    /// The default for the drawing tests: no notch, so each test sees the
    /// controls against transparency and can assert on what the control
    /// itself paints. The notch has its own tests below.
    fn state() -> ControlsState {
        ControlsState {
            focused: true,
            pointer_over: false,
            hovered: None,
            pressed: None,
            notch: false,
            corner_radius: 10,
        }
    }

    /// A surface exactly the size the compositor allocates for the overlay.
    fn surface(metrics: &Metrics) -> Surface {
        let size = metrics.overlay_size();
        Surface::new(size.w, size.h)
    }

    fn paint(surface: &mut Surface, metrics: &Metrics, state: &ControlsState) {
        paint_with(surface, metrics, state, Palette::default());
    }

    fn paint_with(
        surface: &mut Surface,
        metrics: &Metrics,
        state: &ControlsState,
        palette: Palette,
    ) {
        let mut canvas = surface.canvas();
        paint_controls(&mut canvas, metrics, &palette, state);
    }

    /// The centre of a control, in overlay-local pixels.
    fn centre_of(metrics: &Metrics, control: Control) -> (i32, i32) {
        let circle = button_circle(metrics, control);
        (
            circle.loc.x + circle.size.w / 2,
            circle.loc.y + circle.size.h / 2,
        )
    }

    fn luminance(c: Rgba) -> f32 {
        0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
    }

    /// The defining property of the seamless frame, and the one the user
    /// asked for: away from the controls BitUI paints *nothing*. Any opaque
    /// pixel here would be a titlebar, however thin.
    #[test]
    fn there_is_no_bar_behind_the_controls() {
        let metrics = Metrics::new(28);
        let mut surface = surface(&metrics);
        let mut hovered = state();
        hovered.pointer_over = true;
        paint(&mut surface, &metrics, &hovered);

        let size = metrics.overlay_size();
        // Clear of the control row, and clear of each control's shadow.
        for (x, y) in [
            (size.w - 2, 1),
            (size.w - 2, size.h - 2),
            (1, size.h - 2),
            (metrics.controls_width() + 2, size.h / 2),
        ] {
            let pixel = surface.pixel(x, y);
            assert_eq!(
                pixel.a, 0.0,
                "({x}, {y}) is painted {pixel:?}, so there is a bar behind the controls"
            );
        }
    }

    #[test]
    fn the_controls_are_matte_rather_than_glossy() {
        // A sphere has a light top, a dark bottom and a specular highlight.
        // A modern control has none of that: it is one flat colour.
        let metrics = Metrics::new(28);
        let mut surface = surface(&metrics);
        paint(&mut surface, &metrics, &state());

        for control in Control::ORDER {
            let circle = button_circle(&metrics, control);
            let cx = circle.loc.x + circle.size.w / 2;
            let top = surface.pixel(cx, circle.loc.y + 3);
            let bottom = surface.pixel(cx, circle.loc.y + circle.size.h - 4);
            assert!(
                (luminance(top) - luminance(bottom)).abs() < 0.04,
                "{control:?} is shaded like a sphere: {top:?} at the top, \
                 {bottom:?} at the bottom"
            );
        }
    }

    /// With no titlebar behind them, the controls have to hold their own
    /// against whatever the application draws. This is what the contact
    /// shadow is for, and it is easy to lose in a palette edit.
    #[test]
    fn each_control_casts_a_shadow_so_it_reads_on_any_background() {
        for (name, palette) in [("light", Palette::light()), ("dark", Palette::dark())] {
            assert!(
                palette.control_shadow.a > 0.1,
                "the {name} palette's controls have no contact shadow, so they \
                 will dissolve into a white page"
            );
        }

        let metrics = Metrics::new(28);
        let mut surface = surface(&metrics);
        paint(&mut surface, &metrics, &state());

        // Just below a control's circle: shadow, not nothing.
        let circle = button_circle(&metrics, Control::Close);
        let cx = circle.loc.x + circle.size.w / 2;
        let below = surface.pixel(cx, circle.loc.y + circle.size.h);
        assert!(
            below.a > 0.05,
            "nothing is painted under a control, so it has no shadow: {below:?}"
        );
    }

    #[test]
    fn both_palettes_keep_the_four_controls_apart() {
        // Telling RED from GREY matters more here than anywhere else on the
        // desktop: they are adjacent and one of them destroys work.
        for (name, palette) in [("light", Palette::light()), ("dark", Palette::dark())] {
            let red = palette.force_kill;
            let grey = palette.close;
            let distance = (red.r - grey.r).abs() + (red.g - grey.g).abs() + (red.b - grey.b).abs();
            assert!(
                distance > 0.5,
                "the {name} palette's RED and GREY are too close: {distance}"
            );
        }
    }

    #[test]
    fn the_dark_palette_shadows_harder_than_the_light_one() {
        // A control on a dark application surface needs more separation, not
        // less: a faint shadow vanishes against black.
        assert!(Palette::dark().control_shadow.a > Palette::light().control_shadow.a);
    }

    #[test]
    fn each_control_is_painted_in_its_own_colour() {
        let metrics = Metrics::new(28);
        let mut surface = surface(&metrics);
        paint(&mut surface, &metrics, &state());
        let palette = Palette::default();

        for control in Control::ORDER {
            let (x, y) = centre_of(&metrics, control);
            let pixel = surface.pixel(x, y);
            let expected = palette.control(control);
            assert_eq!(pixel.a, 1.0, "{control:?} is not opaque");
            let distance = (pixel.r - expected.r).abs()
                + (pixel.g - expected.g).abs()
                + (pixel.b - expected.b).abs();
            assert!(
                distance < 0.75,
                "{control:?} was painted {pixel:?}, which is not recognisably {expected:?}"
            );
        }
    }

    #[test]
    fn red_is_the_leftmost_control_and_green_the_rightmost() {
        // The defining arrangement. Checked against the painted pixels rather
        // than against the geometry, so this fails if the painter ever draws
        // them in a different order from the one the hit-testing uses.
        let metrics = Metrics::new(28);
        let mut surface = surface(&metrics);
        paint(&mut surface, &metrics, &state());

        let (red_x, red_y) = centre_of(&metrics, Control::ForceKill);
        let red = surface.pixel(red_x, red_y);
        assert!(
            red.r > red.g + 0.2 && red.r > red.b + 0.2,
            "the leftmost control is not red: {red:?}"
        );

        let (green_x, green_y) = centre_of(&metrics, Control::Zoom);
        let green = surface.pixel(green_x, green_y);
        assert!(
            green.g > green.r + 0.1 && green.g > green.b + 0.1,
            "the rightmost control is not green: {green:?}"
        );

        let (grey_x, grey_y) = centre_of(&metrics, Control::Close);
        let grey = surface.pixel(grey_x, grey_y);
        let spread = grey.r.max(grey.g).max(grey.b) - grey.r.min(grey.g).min(grey.b);
        assert!(spread < 0.08, "the second control is not grey: {grey:?}");

        let (yellow_x, yellow_y) = centre_of(&metrics, Control::Minimize);
        let yellow = surface.pixel(yellow_x, yellow_y);
        assert!(
            yellow.r > 0.6 && yellow.g > 0.45 && yellow.b < 0.5,
            "the third control is not yellow: {yellow:?}"
        );
    }

    #[test]
    fn an_unfocused_window_drains_the_control_colours() {
        let metrics = Metrics::new(28);
        let mut focused_surface = surface(&metrics);
        paint(&mut focused_surface, &metrics, &state());

        let mut unfocused = state();
        unfocused.focused = false;
        let mut unfocused_surface = surface(&metrics);
        paint(&mut unfocused_surface, &metrics, &unfocused);

        let (x, y) = centre_of(&metrics, Control::ForceKill);
        let active = focused_surface.pixel(x, y);
        let inactive = unfocused_surface.pixel(x, y);
        let spread = |c: Rgba| c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b);
        assert!(
            spread(inactive) < spread(active) / 2.0,
            "an unfocused RED is still colourful: {inactive:?} against {active:?}"
        );
    }

    #[test]
    fn hovering_a_control_changes_only_that_control() {
        let metrics = Metrics::new(28);
        let base = state();
        let mut plain = surface(&metrics);
        paint(&mut plain, &metrics, &base);

        let mut hovered = base;
        hovered.hovered = Some(Control::Zoom);
        let mut hovered_surface = surface(&metrics);
        paint(&mut hovered_surface, &metrics, &hovered);

        let (zoom_x, zoom_y) = centre_of(&metrics, Control::Zoom);
        assert_ne!(
            plain.pixel(zoom_x, zoom_y),
            hovered_surface.pixel(zoom_x, zoom_y),
            "hovering GREEN did not change it"
        );

        let (red_x, red_y) = centre_of(&metrics, Control::ForceKill);
        assert_eq!(
            plain.pixel(red_x, red_y),
            hovered_surface.pixel(red_x, red_y),
            "hovering GREEN changed RED"
        );
    }

    #[test]
    fn pressing_a_control_darkens_it() {
        let metrics = Metrics::new(28);
        let mut plain = surface(&metrics);
        paint(&mut plain, &metrics, &state());

        let mut pressed = state();
        pressed.pressed = Some(Control::ForceKill);
        let mut pressed_surface = surface(&metrics);
        paint(&mut pressed_surface, &metrics, &pressed);

        let (x, y) = centre_of(&metrics, Control::ForceKill);
        let before = plain.pixel(x, y);
        let after = pressed_surface.pixel(x, y);
        assert!(
            luminance(after) < luminance(before),
            "a pressed control should look pushed in: {after:?} against {before:?}"
        );
    }

    #[test]
    fn the_glyphs_appear_only_when_the_pointer_is_near() {
        let metrics = Metrics::new(28);
        let mut plain = surface(&metrics);
        paint(&mut plain, &metrics, &state());

        let mut near = state();
        near.pointer_over = true;
        let mut hovered = surface(&metrics);
        paint(&mut hovered, &metrics, &near);

        // Count pixels in the control row that differ. A glyph on each of the
        // four controls is plenty.
        let mut changed = 0;
        for x in 0..metrics.controls_width() {
            for y in 0..metrics.height {
                if plain.pixel(x, y) != hovered.pixel(x, y) {
                    changed += 1;
                }
            }
        }
        assert!(changed > 16, "only {changed} pixels changed; no glyphs drawn");
    }

    /// A control that paints wider than it responds to would be a lie about
    /// where to click — and with no titlebar to absorb it, stray ink lands on
    /// the application's own pixels.
    #[test]
    fn nothing_is_painted_outside_the_hit_area_of_the_controls() {
        let metrics = Metrics::new(28);
        let size = metrics.overlay_size();
        let mut blank_state = state();
        blank_state.pointer_over = true;

        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &blank_state);

        for y in 0..size.h {
            for x in 0..size.w {
                let inside_a_control = Control::ORDER
                    .into_iter()
                    .any(|c| button_hit(&metrics, c).contains(Point::from((x, y))));
                if inside_a_control {
                    continue;
                }
                let pixel = painted.pixel(x, y);
                assert_eq!(
                    pixel.a, 0.0,
                    "({x}, {y}) is outside every control's hit area but was \
                     painted {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn painting_is_deterministic_for_equal_states() {
        // The repaint cache depends on this: equal states must give identical
        // pixels, or a skipped repaint would show stale content.
        let metrics = Metrics::new(28);
        let state = state();
        let mut first = surface(&metrics);
        let mut second = surface(&metrics);
        paint(&mut first, &metrics, &state);
        paint(&mut second, &metrics, &state);
        assert_eq!(first.data, second.data);
    }

    #[test]
    fn a_repaint_leaves_nothing_of_the_previous_one_behind() {
        // Almost all of this surface is transparent, so without a clear the
        // old pixels would show straight through onto the application.
        let metrics = Metrics::new(28);
        let size = metrics.overlay_size();
        let mut painted = surface(&metrics);
        {
            let mut canvas = painted.canvas();
            canvas.fill_rect(
                Rectangle::new(Point::from((0, 0)), size),
                Rgba::new(1.0, 0.0, 1.0, 1.0),
            );
        }
        paint(&mut painted, &metrics, &state());
        let corner = painted.pixel(size.w - 1, 0);
        assert_eq!(
            corner.a, 0.0,
            "the old fill is still showing through: {corner:?}"
        );
    }

    #[test]
    fn a_canvas_smaller_than_the_control_row_does_not_panic() {
        // Nothing should ever hand the painter a short buffer, but a panic in
        // the compositor takes the whole session with it.
        let metrics = Metrics::new(28);
        for width in [1, 2, 10, 40, metrics.controls_width()] {
            let mut narrow = Surface::new(width, metrics.height);
            let mut s = state();
            s.pointer_over = true;
            paint(&mut narrow, &metrics, &s);
        }
    }

    #[test]
    fn every_configurable_height_paints_without_panicking() {
        for height in [18, 22, 28, 36, 64, 120] {
            let metrics = Metrics::new(height);
            let mut painted = surface(&metrics);
            let mut s = state();
            s.pointer_over = true;
            s.hovered = Some(Control::Close);
            s.pressed = Some(Control::Close);
            paint(&mut painted, &metrics, &s);
        }
    }

    /// With `BITUI_REFERENCE_IMAGES` set this leaves the controls on disk to
    /// be looked at; see `docs/BUILDING.md`.
    #[test]
    fn the_controls_render_for_review() {
        let metrics = Metrics::new(28);
        let size = metrics.overlay_size();
        for (name, state) in [
            ("controls", state()),
            ("controls-notch", ControlsState { notch: true, ..state() }),
            (
                "controls-notch-dark",
                ControlsState { notch: true, ..state() },
            ),
            (
                "controls-notch-unfocused",
                ControlsState {
                    notch: true,
                    focused: false,
                    ..state()
                },
            ),
            (
                "controls-hovered",
                ControlsState {
                    pointer_over: true,
                    hovered: Some(Control::ForceKill),
                    ..state()
                },
            ),
        ] {
            let palette = if name.ends_with("-dark") {
                Palette::dark()
            } else {
                Palette::default()
            };
            let mut painted = surface(&metrics);
            paint_with(&mut painted, &metrics, &state, palette);
            crate::shell::draw::canvas::dump_reference_image(
                name,
                &painted.data,
                size.w,
                size.h,
            );
        }
    }

    // --- the notch -------------------------------------------------------

    fn notched() -> ControlsState {
        ControlsState {
            notch: true,
            ..state()
        }
    }

    /// The whole reason the notch exists. If any pixel behind the controls
    /// is see-through, the application's own toolbar shows through them and
    /// the overlap this was built to fix is back.
    #[test]
    fn the_notch_is_opaque_everywhere_the_controls_sit() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &notched());

        let rect = metrics.notch_rect();
        for control in Control::ORDER {
            let circle = button_circle(&metrics, control);
            // The control's own box, and the gap to the right of it.
            for x in circle.loc.x..(circle.loc.x + circle.size.w + metrics.gap) {
                for y in circle.loc.y..(circle.loc.y + circle.size.h) {
                    if x >= rect.size.w {
                        continue;
                    }
                    let pixel = painted.pixel(x, y);
                    assert!(
                        pixel.a > 0.99,
                        "({x}, {y}) is see-through behind the controls: {pixel:?}"
                    );
                }
            }
        }
    }

    /// The notch hangs from the window's corner, so its own top-left has to
    /// be cut away to the same radius. A square corner here sticks out past
    /// the window's rounded one as a small hard tab.
    #[test]
    fn the_notch_follows_the_window_corner_it_hangs_from() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &notched());
        let corner = painted.pixel(0, 0);
        assert_eq!(
            corner.a, 0.0,
            "the notch's top-left corner is not cut away: {corner:?}"
        );

        // ...and with no rounding asked for, it is not cut away.
        let mut square = surface(&metrics);
        paint(
            &mut square,
            &metrics,
            &ControlsState {
                corner_radius: 0,
                ..notched()
            },
        );
        assert!(
            square.pixel(0, 0).a > 0.99,
            "a square-cornered window should get a square-cornered notch"
        );
    }

    /// Nothing may be painted outside the notch's own width: the overlay
    /// buffer is only as wide as the notch, and anything at its right edge
    /// would be a hard vertical line down the middle of the window.
    #[test]
    fn nothing_is_painted_below_the_notch_but_its_shadow() {
        let metrics = Metrics::new(28);
        let size = metrics.overlay_size();
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &notched());

        let bottom = metrics.notch_rect().size.h;
        for y in bottom..size.h {
            for x in 0..size.w {
                let pixel = painted.pixel(x, y);
                assert!(
                    pixel.a < 0.75,
                    "({x}, {y}) is below the notch but solid: {pixel:?}"
                );
            }
        }
    }

    /// Turning the notch off has to leave the controls exactly as they were,
    /// or the seamless look is no longer available.
    #[test]
    fn without_a_notch_the_corner_stays_transparent() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &state());
        // Between the first control and the window's left edge.
        let pixel = painted.pixel(1, metrics.height / 2);
        assert_eq!(pixel.a, 0.0, "something is painted with no notch: {pixel:?}");
    }

    /// The notch is opaque, so every point on it belongs to BitUI — and
    /// every point off it belongs to the application, including the corner
    /// the curve cuts away.
    #[test]
    fn the_notch_owns_its_own_shape_and_nothing_more() {
        let metrics = Metrics::new(28);
        let rect = metrics.notch_rect();
        let radius = 10;
        let at = |x: f64, y: f64| metrics.notch_contains(radius, Point::from((x, y)));

        assert!(at(rect.size.w as f64 / 2.0, rect.size.h as f64 / 2.0), "the middle");
        assert!(!at(-1.0, 5.0), "left of the window");
        assert!(!at(rect.size.w as f64 + 1.0, 5.0), "right of the notch");
        assert!(!at(5.0, rect.size.h as f64 + 1.0), "below the notch");
        // The cut corners, just outside the curve.
        assert!(!at(0.5, 0.5), "the top-left corner is cut away");
        assert!(
            !at(0.5, rect.size.h as f64 - 0.5),
            "the bottom-left corner is cut away"
        );
        assert!(
            !at(rect.size.w as f64 - 0.5, rect.size.h as f64 - 0.5),
            "the bottom-right corner is cut away"
        );
        // The top-right is square: that edge is the window's own top edge.
        assert!(at(rect.size.w as f64 - 0.5, 0.5), "the top-right is square");
    }

    /// A corner radius larger than the notch would curve its whole left side
    /// away and leave the first control hanging off the edge of it.
    #[test]
    fn an_extreme_corner_radius_cannot_eat_the_notch() {
        let metrics = Metrics::new(28);
        assert_eq!(metrics.corner_radius_for(1000), metrics.height / 2);
        let mut painted = surface(&metrics);
        paint(
            &mut painted,
            &metrics,
            &ControlsState {
                corner_radius: 1000,
                ..notched()
            },
        );
        let circle = button_circle(&metrics, Control::ForceKill);
        let pixel = painted.pixel(circle.loc.x + circle.size.w / 2, metrics.height / 2);
        assert!(
            pixel.a > 0.99,
            "the first control is off the edge of the notch: {pixel:?}"
        );
    }
}
