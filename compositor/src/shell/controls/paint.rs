//! Painting the three window controls.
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


use super::geometry::{button_circle, Control, Metrics};
use crate::config::Theme;
use crate::shell::draw::canvas::{round_corners, Canvas, Rgba};

/// Every colour the frame and the dialog use.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// The three controls, in BitUI order.
    pub close: Rgba,
    pub minimize: Rgba,
    pub zoom: Rgba,
    /// The ring that fills around RED while it is held down, and the colour
    /// RED itself deepens to as the hold completes. Darker than RED and
    /// unmistakably the same hue: this is the same button doing something
    /// more serious, not a different button.
    pub force_kill: Rgba,
    /// What all three become when the window is not focused.
    pub inactive_control: Rgba,
    /// The notch the controls sit on, used only until the window's own edge
    /// colour has been read out of the frame. There is no outline and no
    /// shadow colour beside it: the notch is a continuation of the window,
    /// and either of those would draw the boundary it exists to erase.
    pub notch: Rgba,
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
    /// The palette for an appearance that has already been resolved —
    /// Automatic included, which is why this takes a `bool` and not a
    /// [`Theme`] (see `BitUiState::desktop_is_dark`).
    pub fn for_dark(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn for_theme(theme: Theme) -> Self {
        Self::for_dark(matches!(theme, Theme::Dark))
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
            close: Rgba::hex(0xFF5F57),
            minimize: Rgba::hex(0xFEBC2E),
            zoom: Rgba::hex(0x28C840),
            // RED, held: the same hue with the light taken out of it.
            force_kill: Rgba::hex(0x8C1008),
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
            close: Rgba::hex(0xFF5F57),
            minimize: Rgba::hex(0xFEBC2E),
            zoom: Rgba::hex(0x28C840),
            force_kill: Rgba::hex(0x8C1008),
            inactive_control: Rgba::hex(0x565658),
            control_ring: Rgba::hexa(0x000000, 0.14),
            control_shadow: Rgba::hexa(0x000000, 0.34),
            glyph: Rgba::hexa(0x000000, 0.60),

            notch: Rgba::hex(0x1F1F21),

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
    /// the button's own hue, so the × on RED reads as belonging to the thing
    /// it is drawn on. Flat black symbols are the single clearest tell of a
    /// cheap imitation of this control set.
    pub fn glyph_for(&self, control: Control) -> Rgba {
        match control {
            Control::Close => Rgba::hexa(0x4D0000, 0.72),
            Control::Minimize => Rgba::hexa(0x5A3A00, 0.72),
            Control::Zoom => Rgba::hexa(0x0A4D0A, 0.72),
        }
    }

    pub fn control(&self, control: Control) -> Rgba {
        match control {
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
    /// The window's own corner radius, so the notch can carry the corner the
    /// window no longer draws. Part of the state because changing it must
    /// repaint.
    pub corner_radius: i32,
    /// How far the notch has slid out from behind the window's top edge, in
    /// thirty-seconds. Quantised because this is a repaint key, and a float
    /// would repaint on every frame of an animation that has already
    /// finished — and because `f32` has no `Eq`.
    pub reveal: u8,
    /// How far through a force-quit hold RED is, in thirty-seconds. Zero
    /// unless RED is being held down.
    pub hold: u8,
    /// Whether the notch is docked into the menu bar
    /// ([`BitUiState::docks_notch`](crate::state::BitUiState::docks_notch)).
    /// A docked notch reaches the top of the screen, where a rounded corner
    /// would be a notch in the screen rather than in the bar, so it squares
    /// its top corners off and keeps only the fillet where it meets the
    /// window.
    pub docked: bool,
    /// The colour of the window's top edge, sampled from the rendered frame,
    /// so the notch continues the window rather than sitting on it.
    ///
    /// Quantised to eight bits a channel, which is the precision it was
    /// sampled at: as the repaint key it also means a window whose edge
    /// shifts imperceptibly does not repaint.
    pub face: Option<Rgba8>,
}

/// An opaque colour at the precision a framebuffer stores one, so it can be
/// compared exactly and used as part of a repaint key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgba8 {
    pub fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

impl From<Rgba8> for Rgba {
    fn from(c: Rgba8) -> Self {
        Rgba::new(
            c.r as f32 / 255.0,
            c.g as f32 / 255.0,
            c.b as f32 / 255.0,
            1.0,
        )
    }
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
    if state.reveal == 0 {
        // Hidden: the window is nothing but the application. Nothing is
        // drawn at all rather than drawn transparent, so a hidden overlay
        // costs the compositing pass nothing.
        return;
    }

    // Everything below is painted as though the notch were fully out, and
    // then slid back down into the window's top edge by however far it has
    // still to travel. The bottom of the buffer *is* the window's top edge,
    // so the part that has not come out yet is clipped away for free, and
    // the notch appears to grow out of the window rather than to fly in.
    let progress = reveal_fraction(state.reveal);
    canvas.shift_down(super::reveal_shift(metrics.height, progress));
    canvas.set_alpha(progress);

    if state.notch {
        paint_notch(canvas, metrics, palette, state);
    }
    for control in Control::ORDER {
        paint_control(canvas, metrics, palette, state, control);
    }

    canvas.shift_down(0);
    canvas.set_alpha(1.0);
}

/// The number of steps the two animated values are quantised to.
///
/// Thirty-two is fine enough that neither the slide nor the hold ring steps
/// visibly, and coarse enough that an animation cannot ask for a repaint
/// twice in the same frame.
pub const STEPS: u8 = 32;

/// Quantise an animation's progress for [`ControlsState`].
pub fn steps(progress: f32) -> u8 {
    (progress.clamp(0.0, 1.0) * STEPS as f32).round() as u8
}

/// ...and back, for the painter.
fn reveal_fraction(steps: u8) -> f32 {
    steps.min(STEPS) as f32 / STEPS as f32
}

/// A reveal as the painter will actually have drawn it.
///
/// The notch is painted at one of [`STEPS`] positions, but the window's own
/// top-left corner is squared off by the shader, which can use any value it
/// likes. Give the shader the raw progress and the two disagree for most of
/// the animation: the notch is at one of the thirty-two positions while the
/// corner is somewhere between two of them, so the join opens and closes as
/// the controls slide. Both sides have to round the same way.
pub fn quantised(progress: f32) -> f32 {
    reveal_fraction(steps(progress))
}

/// The notch: the surface the three controls sit on.
///
/// # Why there is one
///
/// BitUI has no titlebar, so the controls float on the window's own content.
/// For an application that leaves its top-left corner clear that is exactly
/// right, and it is the whole point of a seamless window. For one that does
/// not — a browser, whose tab strip and sidebar button start at the very top
/// of the window — the three controls land on top of working controls of the
/// application's own, and both become hard to read and hard to hit.
///
/// # It is an extension of the window, not a thing attached to it
///
/// Three decisions, all of them about continuity, and all of them load-bearing:
///
/// 1. **It sits above the window's top edge, not over its content.** The
///    application loses no pixels at all; it is moved down instead, and the
///    notch occupies space that was desktop. This is what stops it
///    interfering.
/// 2. **Nothing is rounded where it meets the window.** The left edge runs
///    straight down into the window's left edge. The window's own top-left
///    corner is left square and the notch supplies the rounded one, so there
///    is one corner there rather than two. Where the notch's right edge
///    rejoins the top of the window the curve is *concave* — it flares out
///    into the window instead of curling away from it, which is the whole
///    difference between a shape grown out of the window and one stuck onto
///    it.
/// 3. **Its colour is the window's own**, sampled from the top edge
///    underneath it, so there is no seam to see. The theme colour is only
///    the fallback for a window not yet sampled.
///
/// There is no shadow and no outline for the same reason: both would draw
/// the boundary this is trying to erase.
fn paint_notch(
    canvas: &mut Canvas<'_>,
    metrics: &Metrics,
    palette: &Palette,
    state: &ControlsState,
) {
    let rect = metrics.notch_rect();
    let (w, h) = (rect.size.w as f32, rect.size.h as f32);
    let fillet = metrics.notch_fillet as f32;
    let corner = if state.docked {
        0.0
    } else {
        metrics.corner_radius_for(state.corner_radius) as f32
    };

    // Clockwise from the top-left. The last two points run along the
    // window's top edge, where the notch and the window become one surface
    // and the boundary is never drawn.
    //
    // That bottom edge runs to `2 * fillet` rather than to `fillet`, and
    // the reason is `round_corners`: it will not take more than half of
    // either edge meeting at a corner, so a run of exactly `fillet` gets
    // the radius halved and the curve comes out a stub. Twice the radius
    // is the shortest run that lets the full one survive. Nothing is drawn
    // in the extra width — it lies along `y = h`, which is the window's own
    // top edge — so this costs no pixels, only room for the arc to exist.
    let outline = round_corners(
        &[
            (0.0, 0.0),
            (w, 0.0),
            (w, h),
            (w + fillet * 2.0, h),
            (0.0, h),
        ],
        // The two top corners are the window's own radius. The third is the
        // concave fillet: `round_corners` curves a reflex vertex inwards, so
        // the same call that rounds a corner off hollows this one out.
        &[corner, corner, fillet, 0.0, 0.0],
    );

    let face = state.face.map(Rgba::from).unwrap_or(palette.notch);
    canvas.fill_polygon(&outline, face);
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
    // circles alone. BitUI adds a slight shift under the pointer as well:
    // knowing exactly which control is under the cursor is worth more than
    // the purity of the original, and RED does something irreversible when
    // it is held.
    if state.hovered == Some(control) {
        base = base.lighten(0.10);
    }
    if state.pressed == Some(control) {
        base = base.darken(0.18);
    }
    // RED, held: it deepens as the hold goes on, so the button itself says
    // what is about to happen rather than only the ring around it.
    let hold = hold_fraction(state.hold).filter(|_| control == Control::Close);
    if let Some(progress) = hold {
        base = base.mix(palette.force_kill, progress * 0.85);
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

    // The hold, drawn as a ring filling clockwise around RED. It is outside
    // the control rather than over it so that the × stays readable the whole
    // way through: the gesture is still a close until the moment it is not.
    if let Some(progress) = hold {
        canvas.stroke_arc(
            cx,
            cy,
            radius + 2.5,
            0.0,
            std::f32::consts::TAU * progress,
            2.0,
            palette.force_kill,
        );
    }
}

/// How far through a hold RED is, or `None` when it is not being held.
fn hold_fraction(steps: u8) -> Option<f32> {
    (steps > 0).then(|| steps.min(STEPS) as f32 / STEPS as f32)
}

/// The symbol inside a control.
///
/// Deliberately not four variations on a cross: RED and GREY sit next to each
/// other and do very different things, so they get plainly different symbols.
/// RED carries the cross — "close this window" — and keeps it while it is
/// held down to force-quit: the ring that fills around it is what says the
/// hold is working, and swapping the symbol half way through a gesture would
/// say the button had become a different button. GREEN carries the two
/// outward arrowheads a modern zoom control has, and YELLOW the minimize
/// bar.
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
        // RED: a cross. Close.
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
    /// The seam the user reported: the window's corner flickering between
    /// joined to the notch and not. The painter rounds the reveal to one of
    /// [`STEPS`] positions; the shader that squares the corner off has to
    /// round it the same way, or for most of every slide the two describe
    /// different reveals and the join opens.
    #[test]
    fn the_window_corner_and_the_notch_agree_on_how_far_out_it_is() {
        for i in 0..=400 {
            let raw = i as f32 / 400.0;
            assert_eq!(
                super::quantised(raw),
                super::reveal_fraction(super::steps(raw)),
                "at reveal {raw}"
            );
        }
    }

    /// And the agreed value is always one the painter can actually draw.
    #[test]
    fn a_quantised_reveal_is_one_of_the_positions_the_notch_has() {
        for i in 0..=400 {
            let raw = i as f32 / 400.0;
            let q = super::quantised(raw);
            let step = q * super::STEPS as f32;
            assert!((step - step.round()).abs() < 1e-4, "{q} is between two steps");
            assert!((0.0..=1.0).contains(&q));
        }
    }

    use super::*;
    use smithay::utils::{Point, Rectangle};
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
            docked: false,
            // Fully out and not being held: the resting state of a window
            // whose controls the pointer has just reached.
            reveal: STEPS,
            hold: 0,
            face: None,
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
    fn both_palettes_keep_the_three_controls_apart() {
        // Three buttons a few pixels apart, one of which closes a window.
        for (name, palette) in [("light", Palette::light()), ("dark", Palette::dark())] {
            let colours = [
                ("RED", palette.close),
                ("YELLOW", palette.minimize),
                ("GREEN", palette.zoom),
            ];
            for (i, (first, a)) in colours.iter().enumerate() {
                for (second, b) in &colours[i + 1..] {
                    let distance = (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs();
                    assert!(
                        distance > 0.5,
                        "the {name} palette's {first} and {second} are too close: {distance}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_held_red_is_darker_than_red_but_still_red() {
        // The hold has to read as the same button getting serious. A colour
        // that was no longer red would read as a different control.
        for (name, palette) in [("light", Palette::light()), ("dark", Palette::dark())] {
            let red = palette.close;
            let held = palette.force_kill;
            assert!(
                held.r < red.r,
                "the {name} palette's held RED is not darker"
            );
            assert!(
                held.r > held.g * 2.0 && held.r > held.b * 2.0,
                "the {name} palette's held RED is no longer red: {held:?}"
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

        let (red_x, red_y) = centre_of(&metrics, Control::Close);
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

        let (yellow_x, yellow_y) = centre_of(&metrics, Control::Minimize);
        let yellow = surface.pixel(yellow_x, yellow_y);
        assert!(
            yellow.r > 0.6 && yellow.g > 0.45 && yellow.b < 0.5,
            "the middle control is not yellow: {yellow:?}"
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

        let (x, y) = centre_of(&metrics, Control::Close);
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

        let (red_x, red_y) = centre_of(&metrics, Control::Close);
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
        pressed.pressed = Some(Control::Close);
        let mut pressed_surface = surface(&metrics);
        paint(&mut pressed_surface, &metrics, &pressed);

        let (x, y) = centre_of(&metrics, Control::Close);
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
        // three controls is plenty.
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
                    hovered: Some(Control::Close),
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

    /// The resting state of a window: the controls are not there at all.
    #[test]
    fn a_window_at_rest_has_nothing_painted_over_it() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(
            &mut painted,
            &metrics,
            &ControlsState {
                reveal: 0,
                ..notched()
            },
        );
        let mut ink = 0;
        for y in 0..metrics.overlay_size().h {
            for x in 0..metrics.overlay_size().w {
                if painted.pixel(x, y).a > 0.0 {
                    ink += 1;
                }
            }
        }
        assert_eq!(ink, 0, "a hidden overlay painted {ink} pixels");
    }

    /// Half way out: the notch is below where it ends up and fading in, and
    /// the bottom of it is still flush with the window's own top edge.
    #[test]
    fn a_half_revealed_notch_is_lower_and_fainter_than_a_finished_one() {
        let metrics = Metrics::new(28);
        let half = ControlsState {
            reveal: STEPS / 2,
            ..notched()
        };
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &half);

        let x = metrics.notch_rect().size.w / 2;
        let top = painted.pixel(x, 0);
        assert_eq!(
            top.a, 0.0,
            "the top of the notch should not be out yet: {top:?}"
        );

        let shifted = super::super::reveal_shift(metrics.height, 0.5);
        assert!(shifted > 0);
        let out = painted.pixel(x, shifted);
        assert!(
            out.a > 0.0 && out.a < 1.0,
            "the part that is out should be fading in: {out:?}"
        );

        // The bottom row is where the notch meets the window, and it is
        // covered the whole way through: a gap there would show the desktop
        // between the notch and the window it belongs to.
        let bottom = painted.pixel(x, metrics.height - 1);
        assert!(bottom.a > 0.0, "the notch has parted from the window");
    }

    /// RED, held down: a ring fills clockwise around it and the button
    /// itself darkens, so the gesture says what it is about to do.
    #[test]
    fn holding_red_fills_a_ring_around_it() {
        let metrics = Metrics::new(28);
        let circle = button_circle(&metrics, Control::Close);
        let (cx, cy) = centre_of(&metrics, Control::Close);
        let radius = circle.size.w / 2;

        let mut resting = surface(&metrics);
        paint(&mut resting, &metrics, &notched());
        let mut held = surface(&metrics);
        paint(
            &mut held,
            &metrics,
            &ControlsState {
                hold: STEPS / 2,
                pressed: Some(Control::Close),
                ..notched()
            },
        );

        // Just outside the circle the notch is still there, so the ring
        // shows as its colour rather than as ink against nothing: deep red
        // where it has reached, and the notch's own grey where it has not.
        let reddish = |pixel: Rgba| pixel.r > pixel.g + 0.25 && pixel.r > pixel.b + 0.25;
        let twelve = (cx, cy - radius - 2);
        assert!(
            !reddish(resting.pixel(twelve.0, twelve.1)),
            "there should be no ring until RED is held"
        );
        assert!(
            reddish(held.pixel(twelve.0, twelve.1)),
            "the ring should start at twelve o'clock: {:?}",
            held.pixel(twelve.0, twelve.1)
        );
        let three = (cx + radius + 2, cy);
        assert!(
            reddish(held.pixel(three.0, three.1)),
            "half way through, the ring should be past three o'clock: {:?}",
            held.pixel(three.0, three.1)
        );
        // ...and nine o'clock has not been reached yet.
        let nine = (cx - radius - 2, cy);
        assert!(
            !reddish(held.pixel(nine.0, nine.1)),
            "the ring filled anticlockwise, or all at once: {:?}",
            held.pixel(nine.0, nine.1)
        );

        let red = held.pixel(cx, cy);
        let plain = resting.pixel(cx, cy);
        assert!(
            red.r < plain.r,
            "a held RED should be deepening: {red:?} against {plain:?}"
        );
    }

    /// Docked, the notch's top edge *is* the top of the screen, and the
    /// window corner it would otherwise carry is nowhere near it. Rounding
    /// there would read as a bite out of the screen, not out of the bar.
    #[test]
    fn a_docked_notch_squares_off_the_corners_that_meet_the_screen_edge() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(
            &mut painted,
            &metrics,
            &ControlsState {
                docked: true,
                ..notched()
            },
        );
        let rect = metrics.notch_rect();
        for (x, y) in [(0, 0), (rect.size.w - 1, 0)] {
            let corner = painted.pixel(x, y);
            assert!(
                corner.a > 0.99,
                "a docked notch should fill its top corners: ({x}, {y}) is {corner:?}"
            );
        }

        // The fillet where it meets the window is not a screen edge and
        // stays: it is what makes the window and the notch one surface.
        let beside = painted.pixel(rect.size.w + metrics.notch_fillet - 1, 0);
        assert_eq!(
            beside.a, 0.0,
            "a docked notch still ends where the bar continues: {beside:?}"
        );
    }

    /// The notch has to meet the window flush along its whole bottom edge.
    /// A gap, or a rounded corner, is the seam that makes it look like a
    /// separate thing stuck to the window.
    #[test]
    fn the_notch_meets_the_window_flush_along_its_bottom_edge() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &notched());

        let rect = metrics.notch_rect();
        let bottom = rect.size.h - 1;
        for x in 0..rect.size.w {
            let pixel = painted.pixel(x, bottom);
            assert!(
                pixel.a > 0.99,
                "({x}, {bottom}) leaves a gap above the window: {pixel:?}"
            );
        }
        // The left edge too, all the way down: it continues the window's own
        // left edge and must not curve away from it.
        for y in metrics.corner_radius_for(10)..rect.size.h {
            let pixel = painted.pixel(0, y);
            assert!(
                pixel.a > 0.99,
                "(0, {y}) breaks the window's left edge: {pixel:?}"
            );
        }
    }

    /// Where the notch rejoins the top of the window the curve runs the
    /// other way: it flares out into the window instead of curling away. A
    /// convex corner there reads as a tab stuck on; a concave one reads as
    /// one surface.
    #[test]
    fn the_notch_rejoins_the_window_with_a_concave_fillet() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &notched());

        let rect = metrics.notch_rect();
        let fillet = metrics.notch_fillet;
        let size = metrics.overlay_size();

        // How far right the painted shape reaches on a given row.
        let reach = |painted: &mut Surface, y: i32| {
            (0..size.w)
                .filter(|x| painted.pixel(*x, y).a > 0.5)
                .max()
                .unwrap_or(0)
        };

        // The decisive property: the shape gets *wider* as it approaches the
        // window. A convex corner — a tab stuck on the window — narrows
        // instead, and that one difference is what the whole notch rests on.
        let at_window = reach(&mut painted, rect.size.h - 1);
        let above = reach(&mut painted, rect.size.h - fillet);
        assert!(
            at_window > above,
            "the corner curls away from the window instead of flaring into \
             it: {above} wide a fillet up, {at_window} at the window's edge"
        );
        assert!(
            at_window >= rect.size.w,
            "the fillet never reaches past the notch: {at_window}"
        );

        // Right of the notch at the top of the strip: empty, because that is
        // desktop above the window, not chrome.
        let outside = painted.pixel(rect.size.w + fillet - 1, 0);
        assert_eq!(
            outside.a, 0.0,
            "the notch spills into the desktop beside it: {outside:?}"
        );
    }

    /// The painted fillet and the one `notch_contains` answers for have to
    /// be the same shape.
    ///
    /// They were not. `round_corners` will not eat more than half of either
    /// edge at a corner, and the outline gave the fillet a run of exactly
    /// its own radius — so it was drawn at half the radius while
    /// hit-testing went on claiming the full quarter-circle. The corner
    /// where the notch meets the window is the part of a window the eye is
    /// most often on, and it had a stub where a curve was specified.
    ///
    /// Compared against `notch_contains` rather than against measurements
    /// written down here, because agreeing with the hit test *is* the
    /// property: a number in this file could be wrong in the same way the
    /// paint was.
    #[test]
    fn the_painted_fillet_is_the_one_the_hit_test_describes() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        let state = notched();
        paint(&mut painted, &metrics, &state);

        let size = metrics.overlay_size();
        let mut disagreed = Vec::new();
        for y in 0..size.h {
            for x in 0..size.w {
                // The pixel's own middle, which is what coverage is
                // measured from.
                let inside = metrics
                    .notch_contains(state.corner_radius, Point::from((x as f64 + 0.5, y as f64 + 0.5)));
                let alpha = painted.pixel(x, y).a;
                // Antialiasing makes the boundary itself a partial pixel,
                // so only pixels that are definitely one thing or the
                // other are compared.
                let definitely = !(0.1..=0.9).contains(&alpha);
                if definitely && (alpha > 0.5) != inside {
                    disagreed.push((x, y, alpha, inside));
                }
            }
        }
        assert!(
            disagreed.len() <= 2,
            "paint and hit-testing describe different shapes at {} pixels: {:?}",
            disagreed.len(),
            &disagreed[..disagreed.len().min(8)]
        );
    }

    /// And the curve is the full radius, not a stub: it has to start a
    /// whole fillet above the window's edge.
    #[test]
    fn the_fillet_curves_for_its_whole_radius() {
        let metrics = Metrics::new(28);
        let mut painted = surface(&metrics);
        paint(&mut painted, &metrics, &notched());

        let rect = metrics.notch_rect();
        let fillet = metrics.notch_fillet;
        let reach = |painted: &mut Surface, y: i32| {
            (0..metrics.overlay_size().w)
                .filter(|x| painted.pixel(*x, y).a > 0.5)
                .max()
                .unwrap_or(0)
        };

        // One fillet above the window the shape is still just the notch...
        let top_of_curve = reach(&mut painted, rect.size.h - fillet - 1);
        assert!(
            top_of_curve <= rect.size.w,
            "the fillet starts too high: {top_of_curve}"
        );
        // ...and it widens on every row from there down to the window.
        let mut last = top_of_curve;
        for y in (rect.size.h - fillet)..rect.size.h {
            let here = reach(&mut painted, y);
            assert!(here >= last, "the fillet narrows at y={y}: {last} then {here}");
            last = here;
        }
        assert!(
            last > top_of_curve + fillet / 3,
            "the curve is a stub: {top_of_curve} to {last} over {fillet} rows"
        );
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
        let (w, h) = (rect.size.w as f64, rect.size.h as f64);
        let fillet = metrics.notch_fillet as f64;
        let at = |x: f64, y: f64| metrics.notch_contains(10, Point::from((x, y)));

        assert!(at(w / 2.0, h / 2.0), "the middle of the notch");
        assert!(!at(-1.0, 5.0), "left of the window");
        assert!(!at(5.0, h + 1.0), "below the notch is the window itself");
        assert!(!at(w + fillet + 1.0, h - 1.0), "past the fillet");

        // Both top corners are rounded: they are the window's visible
        // top-left and the notch's own outer corner.
        assert!(!at(0.5, 0.5), "the top-left corner is cut away");
        assert!(!at(w - 0.5, 0.5), "the top-right corner is cut away");

        // The bottom corners are not. The left one continues the window's
        // left edge; the right one is the concave fillet, which is solid in
        // the corner and empty inside the curve.
        assert!(at(0.5, h - 0.5), "the bottom-left runs into the window");
        // The fillet is solid in the corner where the notch meets the
        // window, and hollow away from it: that is what concave means, and
        // getting the two the wrong way round is the mistake that turns the
        // join back into a visible step.
        assert!(
            at(w + 0.5, h - 0.5),
            "the fillet is hollow in the corner it is meant to fill"
        );
        assert!(
            !at(w + fillet - 0.5, h - 0.5),
            "the fillet is solid out at its far corner, so it is convex"
        );
        assert!(
            !at(w + 0.5, h - fillet + 0.5),
            "and it should be hollow at the top of its curve"
        );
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
        let circle = button_circle(&metrics, Control::Close);
        let pixel = painted.pixel(circle.loc.x + circle.size.w / 2, metrics.height / 2);
        assert!(
            pixel.a > 0.99,
            "the first control is off the edge of the notch: {pixel:?}"
        );
    }
}
