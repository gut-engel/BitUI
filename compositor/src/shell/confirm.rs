//! The force-kill confirmation dialog.
//!
//! RED is the one window control that can destroy work, so BitUI asks first by
//! default. The dialog is drawn by the compositor itself rather than by the
//! BitUI shell, for two reasons:
//!
//! 1. It has to work before the shell exists, and when the shell has crashed.
//!    A confirmation that cannot be shown would mean either force-killing
//!    without asking or not force-killing at all, and neither is acceptable.
//! 2. It must be trustworthy. A dialog drawn by the compositor cannot be
//!    covered, imitated or driven by a client.
//!
//! It is deliberately honest about what it will do: when BitUI could not
//! resolve the application's full process scope, the dialog says so, because
//! the user is agreeing to something narrower than "quit this application".

use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::shell::kill::KillPlan;
use crate::shell::painted::Painted;
use crate::shell::draw::canvas::{Canvas, Corners};
use crate::shell::controls::paint::Palette;
use crate::shell::draw::text::Font;
use crate::state::BitUiState;

/// The two answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmButton {
    /// Do nothing. The default, and what Escape and a stray Return both do.
    Cancel,
    /// Go ahead and force-kill.
    ForceKill,
}

impl ConfirmButton {
    pub fn label(self) -> &'static str {
        match self {
            ConfirmButton::Cancel => "Cancel",
            ConfirmButton::ForceKill => "Force Quit",
        }
    }

    fn other(self) -> Self {
        match self {
            ConfirmButton::Cancel => ConfirmButton::ForceKill,
            ConfirmButton::ForceKill => ConfirmButton::Cancel,
        }
    }
}

/// Dialog proportions. Pure geometry, so the hit-testing is testable without
/// a display — the same reason the titlebar's geometry lives on its own.
///
/// The shape is a modern alert: narrow, centred, with the two answers as
/// full-width buttons stacked at the bottom and the safe one on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub width: i32,
    pub height: i32,
    pub padding: i32,
    pub corner_radius: i32,
    pub button_height: i32,
    pub button_radius: i32,
    pub button_gap: i32,
    pub heading_size: i32,
    pub body_size: i32,
    pub line_height: i32,
}

/// Width of the dialog. Narrow, as a modern alert is: a wide one invites a
/// paragraph, and nobody reads a paragraph before clicking.
const DIALOG_WIDTH: i32 = 320;

impl Layout {
    /// Lay out a dialog with `body_lines` lines of body text.
    pub fn new(body_lines: usize) -> Self {
        let padding = 22;
        let heading_size = 13;
        let body_size = 11;
        let line_height = 15;
        let button_height = 26;
        let button_gap = 8;

        let heading_block = heading_size + 10;
        let body_block = body_lines as i32 * line_height;
        let buttons_block = 2 * button_height + button_gap;
        let height = padding + heading_block + body_block + 18 + buttons_block + padding;

        Self {
            width: DIALOG_WIDTH,
            height,
            padding,
            corner_radius: 12,
            button_height,
            button_radius: 6,
            button_gap,
            heading_size,
            body_size,
            line_height,
        }
    }

    /// Width available for text inside the padding.
    pub fn text_width(&self) -> i32 {
        self.width - 2 * self.padding
    }

    /// Where a button goes, dialog-local.
    ///
    /// Full width and stacked, with **Cancel on top**. The safe answer is
    /// where the pointer and the eye land first, and the destructive one is
    /// the furthest thing from an accidental click.
    pub fn button_rect(&self, button: ConfirmButton) -> Rectangle<i32, Logical> {
        let width = self.text_width();
        let bottom_row_y = self.height - self.padding - self.button_height;
        let y = match button {
            ConfirmButton::Cancel => bottom_row_y - self.button_height - self.button_gap,
            ConfirmButton::ForceKill => bottom_row_y,
        };
        Rectangle::new(
            Point::from((self.padding, y)),
            Size::from((width, self.button_height)),
        )
    }

    /// Which button is under a dialog-local point.
    pub fn button_at(&self, point: Point<f64, Logical>) -> Option<ConfirmButton> {
        [ConfirmButton::Cancel, ConfirmButton::ForceKill]
            .into_iter()
            .find(|button| self.button_rect(*button).to_f64().contains(point))
    }
}

/// What the dialog's appearance depends on. See [`Painted`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogAppearance {
    pub heading: String,
    pub body: Vec<String>,
    pub selected: ConfirmButton,
    pub hovered: Option<ConfirmButton>,
    pub pressed: Option<ConfirmButton>,
}

/// An open confirmation dialog.
pub struct ConfirmDialog {
    /// The window whose RED control was pressed.
    pub window: Window,
    /// What was resolved at the moment RED was pressed. Deliberately captured
    /// then rather than re-resolved on confirm: the user is agreeing to what
    /// the dialog described, and the description must still be true when they
    /// say yes.
    pub plan: KillPlan,
    pub appearance: DialogAppearance,
    /// Where the dialog is, in global logical coordinates.
    pub rect: Rectangle<i32, Logical>,
    pub layout: Layout,
    pub surface: Painted<DialogAppearance>,
}

impl std::fmt::Debug for ConfirmDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfirmDialog")
            .field("plan", &self.plan)
            .field("rect", &self.rect)
            .field("selected", &self.appearance.selected)
            .finish()
    }
}

impl ConfirmDialog {
    /// Which button is under a point given in global coordinates.
    pub fn button_at(&self, point: Point<f64, Logical>) -> Option<ConfirmButton> {
        let local = point - self.rect.loc.to_f64();
        self.layout.button_at(local)
    }
}

/// Build the dialog's wording.
///
/// Separate from the drawing so the text can be checked on its own: the
/// caveat in particular must reach the user, and a test can assert that it is
/// in the body rather than only that the dialog opened.
pub fn wording(plan: &KillPlan, application: &str) -> (String, String) {
    let heading = format!("Force {application} to quit?");

    let mut body = format!(
        "Force-quitting ends {} immediately. The application gets no chance to \
         save, so any unsaved work is lost.",
        plan.summary
    );
    if let Some(caveat) = plan.caveat {
        body.push_str(&format!(
            " BitUI could not map this application's full set of processes, \
             because {caveat}, so background helpers may survive."
        ));
    }
    (heading, body)
}

impl BitUiState {
    /// Open the confirmation dialog for a force-kill.
    pub fn open_force_kill_confirmation(&mut self, window: Window, plan: KillPlan) {
        let application = self.application_name(&window);
        let (heading, body) = wording(&plan, &application);

        let text_width = Layout::new(1).text_width();
        let body_lines = match self.font.as_mut() {
            Some(font) => font.wrap(&body, Layout::new(1).body_size as f32, text_width),
            // Without a font the dialog still appears, with its buttons but no
            // words. It is distinguishable by shape and operable by keyboard;
            // a silent force-kill would be far worse.
            None => vec![String::new(); 3],
        };

        let layout = Layout::new(body_lines.len());
        let rect = self.centre_on_active_output(Size::from((layout.width, layout.height)));

        tracing::info!(
            pid = plan.pid,
            target = ?plan.target,
            "force-kill: asking for confirmation"
        );

        self.confirm = Some(ConfirmDialog {
            window,
            plan,
            appearance: DialogAppearance {
                heading,
                body: body_lines,
                selected: ConfirmButton::Cancel,
                hovered: None,
                pressed: None,
            },
            rect,
            layout,
            surface: Painted::new(),
        });
    }

    /// A name for the application behind a window: its title if it has one,
    /// otherwise its app id, otherwise something honest.
    pub fn application_name(&self, window: &Window) -> String {
        let Some(toplevel) = window.toplevel() else {
            return "this application".to_owned();
        };
        smithay::wayland::compositor::with_states(toplevel.wl_surface(), |states| {
            let data = states
                .data_map
                .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                .map(|d| d.lock().unwrap());
            let Some(data) = data else {
                return "this application".to_owned();
            };
            data.app_id
                .clone()
                .filter(|id| !id.is_empty())
                .or_else(|| data.title.clone().filter(|t| !t.is_empty()))
                .unwrap_or_else(|| "this application".to_owned())
        })
    }

    /// Centre a rectangle of `size` on the output the pointer is on.
    fn centre_on_active_output(&self, size: Size<i32, Logical>) -> Rectangle<i32, Logical> {
        let zone = self
            .active_output()
            .map(|output| self.window_zone(&output))
            .unwrap_or_else(|| {
                Rectangle::new(Point::from((0, 0)), Size::from((1920, 1080)))
            });
        let loc = crate::shell::placement::centre(zone, size);
        Rectangle::new(loc, size)
    }

    /// Dismiss the dialog without killing anything.
    pub fn cancel_confirmation(&mut self) {
        if let Some(dialog) = self.confirm.take() {
            tracing::info!(pid = dialog.plan.pid, "force-kill: cancelled");
        }
    }

    /// Act on the dialog's current selection.
    pub fn activate_confirmation(&mut self, button: ConfirmButton) {
        let Some(dialog) = self.confirm.take() else {
            return;
        };
        match button {
            ConfirmButton::Cancel => {
                tracing::info!(pid = dialog.plan.pid, "force-kill: cancelled");
            }
            ConfirmButton::ForceKill => {
                self.execute_force_kill(&dialog.window, dialog.plan);
            }
        }
    }

    /// Move the keyboard selection to the other button.
    pub fn cycle_confirmation(&mut self) {
        if let Some(dialog) = self.confirm.as_mut() {
            dialog.appearance.selected = dialog.appearance.selected.other();
        }
    }

    /// Point the keyboard selection at a specific button.
    pub fn select_confirmation(&mut self, button: ConfirmButton) {
        if let Some(dialog) = self.confirm.as_mut() {
            dialog.appearance.selected = button;
        }
    }

    /// Repaint the dialog if anything about it changed, ready for rendering.
    pub fn refresh_confirmation(&mut self) {
        let Some(dialog) = self.confirm.as_mut() else {
            return;
        };
        // `self.font` and the dialog are both fields of `self`, so the font is
        // taken out for the duration of the paint and put back afterwards.
        let mut font = self.font.take();
        let mut strong = self.font_strong.take();
        let layout = dialog.layout;
        let palette = self.palette;
        let appearance = dialog.appearance.clone();
        let mut fonts = Fonts {
            body: font.as_mut(),
            strong: strong.as_mut(),
        };
        dialog.surface.ensure(
            layout.width,
            layout.height,
            &appearance,
            |canvas| paint_dialog(canvas, &layout, &palette, &appearance, &mut fonts),
        );
        self.font = font;
        self.font_strong = strong;
    }
}

/// The faces the dialog is set in.
///
/// One struct rather than two parameters so both borrows share a lifetime,
/// which is what lets the heading fall back from the heavier face to the
/// regular one in a single match.
#[derive(Debug, Default)]
pub struct Fonts<'a> {
    /// Body text and button labels.
    pub body: Option<&'a mut Font>,
    /// The heading. Falls back to [`Self::body`] when there is no heavier face.
    pub strong: Option<&'a mut Font>,
}

/// Paint the dialog: a modern alert sheet with two stacked buttons.
pub fn paint_dialog(
    canvas: &mut Canvas<'_>,
    layout: &Layout,
    palette: &Palette,
    appearance: &DialogAppearance,
    fonts: &mut Fonts<'_>,
) {
    let Fonts {
        body: font,
        strong,
    } = fonts;
    canvas.clear();
    let full: Rectangle<i32, Logical> = Rectangle::new(
        Point::from((0, 0)),
        Size::from((canvas.width(), canvas.height())),
    );

    // The sheet: a near-flat panel with generously rounded corners and one
    // hairline around it. Flat, as the rest of the frame is.
    canvas.rounded_rect_gradient(
        full,
        layout.corner_radius,
        Corners::ALL,
        palette.sheet_top,
        palette.sheet_bottom,
    );
    canvas.rounded_rect_stroke(
        full,
        layout.corner_radius,
        Corners::ALL,
        1.0,
        palette.sheet_edge,
    );

    // Centred text, as a modern alert has.
    let centred = |font: &mut Font, canvas: &mut Canvas<'_>, text: &str, size: f32, y: i32, colour| {
        if text.is_empty() {
            return;
        }
        let width = font.measure(text, size);
        let x = (canvas.width() - width) / 2;
        font.draw(canvas, x, y, text, size, colour);
    };

    let heading_size = layout.heading_size as f32;
    let body_size = layout.body_size as f32;

    // The heading goes in the heavier face; if there is none, the regular one
    // stands in rather than the heading going missing.
    let heading_ascent = match (&strong, &font) {
        (Some(face), _) | (None, Some(face)) => face.ascent(heading_size).round() as i32,
        (None, None) => 0,
    };
    let heading_baseline = layout.padding + heading_ascent;
    match (&mut *strong, &mut *font) {
        (Some(face), _) | (None, Some(face)) => centred(
            face,
            canvas,
            &appearance.heading,
            heading_size,
            heading_baseline,
            palette.sheet_title,
        ),
        (None, None) => {}
    }

    if let Some(font) = font.as_mut() {
        let mut y = heading_baseline + 10 + font.ascent(body_size).round() as i32;
        for line in &appearance.body {
            centred(font, canvas, line, body_size, y, palette.sheet_body);
            y += layout.line_height;
        }
    }

    for button in [ConfirmButton::Cancel, ConfirmButton::ForceKill] {
        // Reborrowed by hand: the loop needs the font twice, and both
        // `as_deref_mut` and `as_mut().map(…)` are no-ops on an
        // `Option<&mut _>` that clippy rightly objects to.
        paint_button(canvas, layout, palette, appearance, button, font);
    }
}

fn paint_button(
    canvas: &mut Canvas<'_>,
    layout: &Layout,
    palette: &Palette,
    appearance: &DialogAppearance,
    button: ConfirmButton,
    // Taken by reference so the loop over the two buttons can use it twice;
    // reborrowing an `Option<&mut _>` by hand is noise.
    font: &mut Option<&mut Font>,
) {
    let rect = layout.button_rect(button);
    let selected = appearance.selected == button;

    // The *safe* answer is the filled default. A dialog whose destructive
    // button is the one that lights up invites the accident it exists to
    // prevent — so RED's own colour appears here only once the user has
    // deliberately selected Force Quit.
    let (mut face, label) = if selected {
        match button {
            ConfirmButton::Cancel => (palette.accent, palette.accent_label),
            ConfirmButton::ForceKill => (palette.force_kill, palette.accent_label),
        }
    } else {
        (palette.button_face, palette.button_label)
    };

    if appearance.hovered == Some(button) {
        face = face.darken(0.06);
    }
    if appearance.pressed == Some(button) {
        face = face.darken(0.14);
    }

    canvas.rounded_rect_gradient(
        rect,
        layout.button_radius,
        Corners::ALL,
        face,
        face.darken(0.04),
    );
    // Only the plain button needs an outline; the filled one is defined by its
    // own colour.
    if !selected {
        canvas.rounded_rect_stroke(
            rect,
            layout.button_radius,
            Corners::ALL,
            1.0,
            palette.sheet_edge,
        );
    }

    if let Some(font) = font {
        let size = layout.body_size as f32 + 1.0;
        let text = button.label();
        let width = font.measure(text, size);
        let x = rect.loc.x + (rect.size.w - width) / 2;
        let baseline =
            rect.loc.y + ((rect.size.h as f32 + font.ascent(size)) / 2.0).round() as i32;
        font.draw(canvas, x, baseline, text, size, label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::draw::canvas::Rgba;
    use crate::process::KillTarget;
    use std::path::PathBuf;

    fn plan(caveat: Option<&'static str>) -> KillPlan {
        KillPlan {
            target: KillTarget::Cgroup(PathBuf::from(
                "/user.slice/app.slice/app-bitui-browser-3.scope",
            )),
            description: "14 process(es) in app-bitui-browser-3.scope".to_owned(),
            summary: "all 14 of this application's processes".to_owned(),
            caveat,
            pid: 4242,
        }
    }

    #[test]
    fn the_wording_names_the_application_and_what_will_be_terminated() {
        let (heading, body) = wording(&plan(None), "org.bitui.browser");
        assert!(heading.contains("org.bitui.browser"), "{heading}");
        // How much dies, in the user's words. The precise scope — unit names,
        // process-group ids — belongs in the log, not in front of someone
        // deciding whether to lose their work.
        assert!(
            body.contains("all 14 of this application's processes"),
            "the dialog must say how much it will kill: {body}"
        );
        assert!(
            !body.contains("app-bitui-browser-3.scope") && !body.contains("cgroup"),
            "the dialog should not be naming systemd units at the user: {body}"
        );
        assert!(body.contains("unsaved"), "{body}");
    }

    #[test]
    fn a_caveat_reaches_the_user_rather_than_only_the_log() {
        // The property that matters: when BitUI could not resolve the full
        // scope, the person pressing Force Quit is told so.
        let caveat = "this application is not in a cgroup BitUI can identify";
        let (_, body) = wording(&plan(Some(caveat)), "someapp");
        assert!(body.contains(caveat), "the caveat was dropped: {body}");
        assert!(
            body.contains("may survive"),
            "the consequence of the caveat is not stated: {body}"
        );
    }

    #[test]
    fn no_caveat_means_no_hedging_in_the_text() {
        let (_, body) = wording(&plan(None), "someapp");
        assert!(!body.contains("may survive"), "{body}");
    }

    #[test]
    fn cancel_is_above_force_quit() {
        let layout = Layout::new(2);
        let cancel = layout.button_rect(ConfirmButton::Cancel);
        let kill = layout.button_rect(ConfirmButton::ForceKill);
        assert!(
            cancel.loc.y + cancel.size.h <= kill.loc.y,
            "the buttons overlap or are in the wrong order: {cancel:?} {kill:?}"
        );
        assert_eq!(cancel.size, kill.size, "stacked buttons must match in size");
    }

    #[test]
    fn the_buttons_are_inside_the_dialog() {
        for lines in 1..6 {
            let layout = Layout::new(lines);
            for button in [ConfirmButton::Cancel, ConfirmButton::ForceKill] {
                let rect = layout.button_rect(button);
                assert!(rect.loc.x >= 0, "{button:?} {rect:?}");
                assert!(rect.loc.y >= 0, "{button:?} {rect:?}");
                assert!(
                    rect.loc.x + rect.size.w <= layout.width,
                    "{button:?} runs off the right edge: {rect:?}"
                );
                assert!(
                    rect.loc.y + rect.size.h <= layout.height,
                    "{button:?} runs off the bottom: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn the_dialog_grows_with_the_body_text() {
        assert!(Layout::new(5).height > Layout::new(2).height);
        assert_eq!(Layout::new(5).width, Layout::new(2).width);
    }

    #[test]
    fn a_click_on_each_button_finds_that_button() {
        let layout = Layout::new(3);
        for button in [ConfirmButton::Cancel, ConfirmButton::ForceKill] {
            let rect = layout.button_rect(button);
            let centre = Point::from((
                rect.loc.x as f64 + rect.size.w as f64 / 2.0,
                rect.loc.y as f64 + rect.size.h as f64 / 2.0,
            ));
            assert_eq!(layout.button_at(centre), Some(button));
        }
    }

    #[test]
    fn a_click_elsewhere_in_the_dialog_is_not_a_button() {
        let layout = Layout::new(3);
        assert_eq!(
            layout.button_at(Point::from((20.0, 30.0))),
            None,
            "a click on the heading pressed a button"
        );
    }

    #[test]
    fn the_other_button_alternates() {
        assert_eq!(ConfirmButton::Cancel.other(), ConfirmButton::ForceKill);
        assert_eq!(ConfirmButton::ForceKill.other(), ConfirmButton::Cancel);
    }

    fn appearance(selected: ConfirmButton) -> DialogAppearance {
        DialogAppearance {
            heading: "Force someapp to quit?".to_owned(),
            body: vec!["line one".to_owned(), "line two".to_owned()],
            selected,
            hovered: None,
            pressed: None,
        }
    }

    fn render(layout: &Layout, appearance: &DialogAppearance, palette: &Palette) -> Vec<u8> {
        use crate::shell::draw::canvas::BYTES_PER_PIXEL;
        let mut data = vec![
            0u8;
            layout.width as usize * layout.height as usize * BYTES_PER_PIXEL
        ];
        {
            let mut canvas = Canvas::new(&mut data, layout.width, layout.height).unwrap();
            paint_dialog(&mut canvas, layout, palette, appearance, &mut Fonts::default());
        }
        data
    }

    fn pixel_at(layout: &Layout, data: &mut [u8], x: i32, y: i32) -> Rgba {
        Canvas::new(data, layout.width, layout.height)
            .unwrap()
            .pixel(x, y)
            .unwrap()
    }

    /// The pixel assertions above all run without fonts, so that text cannot
    /// drift across a sampled point. This one paints the dialog the way the
    /// user actually sees it — real fonts, real wording — and checks the text
    /// reached the surface. With `BITUI_REFERENCE_IMAGES` set it also leaves
    /// the image on disk to be looked at.
    #[test]
    fn the_dialog_draws_its_text() {
        // The real wording, not the fixture's, so the image on disk is what a
        // user would actually be shown.
        let (heading, body) =
            wording(&plan(Some("BitUI cannot tell which other processes belong to it")), "Text Editor");
        let mut regular = Font::discover(None);
        let mut strong = Font::discover_strong(None);
        if regular.is_none() {
            eprintln!("no font on this system; skipped");
            return;
        }
        let body_lines = regular
            .as_mut()
            .map(|font| {
                let probe = Layout::new(1);
                font.wrap(&body, probe.body_size as f32, probe.text_width())
            })
            .unwrap_or_else(|| vec![body.clone()]);
        let layout = Layout::new(body_lines.len());
        let appearance = DialogAppearance {
            heading: heading.clone(),
            body: body_lines,
            selected: ConfirmButton::Cancel,
            hovered: None,
            pressed: None,
        };
        let palette = Palette::light();

        let without_text = render(&layout, &appearance, &palette);

        use crate::shell::draw::canvas::BYTES_PER_PIXEL;
        let mut data =
            vec![0u8; layout.width as usize * layout.height as usize * BYTES_PER_PIXEL];
        {
            let mut canvas = Canvas::new(&mut data, layout.width, layout.height).unwrap();
            let mut fonts = Fonts {
                body: regular.as_mut(),
                strong: strong.as_mut(),
            };
            paint_dialog(&mut canvas, &layout, &palette, &appearance, &mut fonts);
        }

        crate::shell::draw::canvas::dump_reference_image(
            "force-kill-dialog",
            &data,
            layout.width,
            layout.height,
        );

        let changed = data
            .iter()
            .zip(without_text.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 500,
            "the dialog painted almost the same with fonts as without ({changed} bytes \
             differ), so the heading {heading:?} and body never made it to the surface"
        );
    }

    #[test]
    fn the_sheet_is_opaque_with_rounded_corners() {
        let layout = Layout::new(2);
        let mut data = render(&layout, &appearance(ConfirmButton::Cancel), &Palette::light());
        assert_eq!(
            pixel_at(&layout, &mut data, layout.width / 2, layout.height / 2).a,
            1.0
        );
        assert!(
            pixel_at(&layout, &mut data, 0, 0).a < 0.5,
            "the corner should be rounded away"
        );
    }

    #[test]
    fn the_safe_button_is_the_filled_default_and_force_quit_is_plain() {
        let layout = Layout::new(2);
        let appearance = appearance(ConfirmButton::Cancel);
        let palette = Palette::light();
        let mut data = render(&layout, &appearance, &palette);

        let sample = |data: &mut [u8], button: ConfirmButton| {
            let rect = layout.button_rect(button);
            pixel_at(
                &layout,
                data,
                rect.loc.x + rect.size.w / 2,
                rect.loc.y + rect.size.h / 2,
            )
        };
        let cancel = sample(&mut data, ConfirmButton::Cancel);
        let kill = sample(&mut data, ConfirmButton::ForceKill);
        assert!(
            cancel.b > cancel.r + 0.2,
            "the default button should be filled in the accent colour: {cancel:?}"
        );
        assert!(
            kill.r > 0.85 && kill.g > 0.85 && kill.b > 0.85,
            "Force Quit should be a plain button until it is selected: {kill:?}"
        );
    }

    #[test]
    fn selecting_force_quit_turns_it_red_and_cancel_plain() {
        let layout = Layout::new(1);
        let appearance = appearance(ConfirmButton::ForceKill);
        let mut data = render(&layout, &appearance, &Palette::light());

        let kill = layout.button_rect(ConfirmButton::ForceKill);
        let pixel = pixel_at(
            &layout,
            &mut data,
            kill.loc.x + kill.size.w / 2,
            kill.loc.y + kill.size.h / 2,
        );
        assert!(
            pixel.r > pixel.g + 0.2 && pixel.r > pixel.b + 0.2,
            "a selected Force Quit should be red: {pixel:?}"
        );

        let cancel = layout.button_rect(ConfirmButton::Cancel);
        let plain = pixel_at(
            &layout,
            &mut data,
            cancel.loc.x + cancel.size.w / 2,
            cancel.loc.y + cancel.size.h / 2,
        );
        assert!(
            plain.r > 0.85 && plain.b > 0.85,
            "Cancel should go plain when Force Quit is selected: {plain:?}"
        );
    }

    #[test]
    fn the_dark_sheet_is_dark() {
        let layout = Layout::new(2);
        let mut data = render(&layout, &appearance(ConfirmButton::Cancel), &Palette::dark());
        let face = pixel_at(&layout, &mut data, layout.width / 2, layout.padding / 2);
        assert!(face.r < 0.4, "a dark sheet should be dark, not {face:?}");
    }
}
