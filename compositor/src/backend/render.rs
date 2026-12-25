//! Building the list of things to draw, in order.
//!
//! BitUI cannot use Smithay's `desktop::space::render_output` helper, because
//! that renders a `Space` and nothing else, and BitUI has two kinds of surface
//! the `Space` does not know about: the server-side titlebar on every window,
//! and the force-kill confirmation dialog.
//!
//! The ordering matters more than it might appear. A titlebar must be drawn
//! *with* its own window — above the windows below it and below the windows
//! above it — so the naive approach of drawing every titlebar on top, or every
//! titlebar underneath, is visibly wrong the moment two windows overlap. So the
//! element list is assembled window by window, from the front backwards, which
//! is the order Smithay's damage tracker expects.

use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::surface::{
    render_elements_from_surface_tree, WaylandSurfaceRenderElement,
};
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};
use smithay::backend::renderer::element::AsRenderElements;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::desktop::{layer_map_for_output, PopupManager};
use smithay::output::Output;
use smithay::utils::{Physical, Point, Scale};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::wlr_layer::Layer;

use super::rounded;
use crate::shell::shadow;
use crate::state::{window_data, BitUiState};

smithay::backend::renderer::element::render_elements! {
    /// Everything BitUI draws: client surfaces, and the surfaces the
    /// compositor paints itself.
    pub BitUiRenderElement<=GlesRenderer>;
    /// A client's surface, or one of its subsurfaces or popups.
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    /// The same, with the window's corners cut in the shader.
    Rounded=rounded::RoundedWindow,
    /// The window controls, the pointer or the force-kill dialog: painted on
    /// the CPU, uploaded once.
    Painted=MemoryRenderBufferRenderElement<GlesRenderer>,
}

/// Everything to draw on `output`, front to back.
///
/// Call [`BitUiState::refresh_titlebars`] and
/// [`BitUiState::refresh_confirmation`] first: this function only reads the
/// painted buffers, so that a frame where nothing changed does no work beyond
/// collecting elements.
pub fn output_elements(
    state: &BitUiState,
    renderer: &mut GlesRenderer,
    output: &Output,
) -> Vec<RelocateRenderElement<BitUiRenderElement>> {
    let scale = output.current_scale().fractional_scale();
    let Some(output_geometry) = state.space.output_geometry(output) else {
        return Vec::new();
    };
    let mut elements: Vec<BitUiRenderElement> = Vec::new();

    // 0. The pointer, in front of absolutely everything — including the modal
    //    dialog, because a pointer that can go behind something is a pointer
    //    the user loses.
    //
    //    Either BitUI's own drawing, or the client's surface when it has set
    //    one of its own, or nothing when the client has hidden the pointer.
    //    A client's custom pointer is its own artwork — a paint program's
    //    brush, a game's reticle — and BitUI shows it rather than replacing
    //    it with an arrow.
    let pointer = state.pointer_location.to_physical(scale);
    if state.draws_own_cursor() {
        if let Some(element) = state.cursor.element(renderer, pointer) {
            elements.push(BitUiRenderElement::Painted(element));
        }
    } else if let CursorImageStatus::Surface(surface) = &state.cursor_status {
        // The client's own hotspot, which it set with `set_cursor` and may
        // move again on any commit.
        let hotspot = smithay::wayland::compositor::with_states(surface, |states| {
            states
                .data_map
                .get::<CursorImageSurfaceData>()
                .map(|data| data.lock().unwrap().hotspot)
                .unwrap_or_default()
        });
        let location = pointer - hotspot.to_f64().to_physical(scale);
        elements.extend(
            smithay::backend::renderer::element::surface::render_elements_from_surface_tree::<
                _,
                WaylandSurfaceRenderElement<GlesRenderer>,
            >(
                renderer,
                surface,
                location.to_i32_round(),
                Scale::from(scale),
                1.0,
                smithay::backend::renderer::element::Kind::Cursor,
            )
            .into_iter()
            .map(BitUiRenderElement::Surface),
        );
    }

    // 0.5. The lock screen, over everything a client could possibly
    //      draw — and over BitUI's own panels and dialog too. The only
    //      thing in front of it is the pointer.
    //
    //      Drawn per screen, because every screen must be covered: a
    //      lock that left the second monitor showing the desktop would
    //      not be a lock.
    //      Nothing of the session is composited while it is up. Not the
    //      windows, not the menu bar, not the Dock — the list is the
    //      pointer, the lock, and the desktop picture behind it, and
    //      then this function returns.
    //
    //      That is a stronger guarantee than drawing an opaque surface
    //      over the top. A client's pixels never reach the framebuffer
    //      at all, so there is no frame for a mistake in stacking, a
    //      damage-tracking bug or a partly-transparent pixel to leak.
    //      It is also what makes the lock cheap: it paints a scrim and
    //      a card, not a copy of the wallpaper.
    if state.lock.is_some() {
        if let Some(index) = state.output_index(output) {
            if let Some(surface) = state.lock_surfaces.get(index) {
                if let Some(element) = surface.element(
                    renderer,
                    output_geometry.loc.to_f64().to_physical(scale),
                ) {
                    elements.push(BitUiRenderElement::Painted(element));
                }
            }
        }

        // The desktop picture, which the lock is translucent over.
        if state.wallpaper_key().is_some() {
            let source = state.wallpaper_source(output_geometry.size);
            if let Some(element) = state.wallpaper.piece(
                renderer,
                output_geometry.loc.to_f64().to_physical(scale),
                source,
                output_geometry.size,
                1.0,
            ) {
                elements.push(BitUiRenderElement::Painted(element));
            }
        }

        return relocate_to_output(elements, output_geometry, scale);
    }

    // 1. The confirmation dialog, above everything else. It is modal, and it
    //    is the compositor's own: no client may cover it or imitate it.
    if let Some(dialog) = state.confirm.as_ref() {
        if let Some(element) = dialog
            .surface
            .element(renderer, dialog.rect.loc.to_f64().to_physical(scale))
        {
            elements.push(BitUiRenderElement::Painted(element));
        }
    }

    // 1.5. A zoomed window's notch, which sits *inside* the menu bar's strip
    //      rather than below it (`BitUiState::docks_notch`). It therefore has
    //      to be drawn in front of the bar: the bar leaves a gap for it, and
    //      a gap with the bar's own background still in it would not read as
    //      the window reaching up into the bar. Every other window's controls
    //      stay with their window, in step 3.
    let docked = state.docked_notch();
    if let Some((window, rect)) = docked.as_ref() {
        if let Some(element) = window_data(window)
            .borrow()
            .controls
            .as_ref()
            .and_then(|controls| {
                controls
                    .surface
                    .element(renderer, rect.loc.to_f64().to_physical(scale))
            })
        {
            elements.push(BitUiRenderElement::Painted(element));
        }
    }

    // 1.5a. The launcher, which covers the whole screen. Above the panels
    //       because it covers them too — the menu bar stays visible through
    //       its scrim rather than on top of it.
    if let Some(launcher) = state.panels.launcher.as_ref() {
        if let Some(element) = launcher
            .surface
            .element(renderer, launcher.rect.loc.to_f64().to_physical(scale))
        {
            elements.push(BitUiRenderElement::Painted(element));
        }
    }

    // 1.55. An open menu or the Control Centre, in front of the panels it
    //        came out of and of every window — but still behind the modal
    //        dialog above, because a menu is not a decision.
    if let Some(open) = state.panels.open.as_ref() {
        if let Some(element) = open
            .surface
            .element(renderer, open.rect.loc.to_f64().to_physical(scale))
        {
            elements.push(BitUiRenderElement::Painted(element));
        }
    }

    // 1.6. BitUI's own menu bar and Dock. Drawn by the compositor, so they
    //       are in front of every window and of every layer surface a client
    //       could put up — but behind the docked notch above, which reaches
    //       up into the bar's own strip, and behind the dialog, which is
    //       modal. They are not clients and cannot be covered by one
    //       (`shell::panel`).
    //
    //       Only this screen's own panels: each screen has its own strip,
    //       sized to its own width, and drawing another screen's would put
    //       a bar of the wrong length at the wrong place.
    if state.config.appearance.panels {
        let magnify_headroom = state.panels.metrics.magnify_headroom();
        let name = output.name();
        let index = state
            .panels
            .strips
            .iter()
            .position(|strip| strip.output == name);
        if let Some(index) = index {
            let (bar_rect, dock_rect) = {
                let strip = &state.panels.strips[index];
                (strip.bar_rect, strip.dock_rect)
            };
            if !bar_rect.is_empty() {
                let at = bar_rect.loc.to_f64().to_physical(scale);
                if let Some(element) =
                    state.panels.strips[index].bar_surface.element(renderer, at)
                {
                    elements.push(BitUiRenderElement::Painted(element));
                }
            }
            if let Some(dock) = dock_rect {
                // The Dock's surface is taller than its pill: magnified icons
                // grow up out of it, so it is drawn from above the pill's own
                // top edge (`layout::Metrics::magnify_headroom`).
                let at = Point::from((dock.loc.x, dock.loc.y - magnify_headroom));
                let at = at.to_f64().to_physical(scale);
                if let Some(element) =
                    state.panels.strips[index].dock_surface.element(renderer, at)
                {
                    elements.push(BitUiRenderElement::Painted(element));
                }
            }
        }
    }

    let layers = layer_map_for_output(output);
    let layer_elements = |renderer: &mut GlesRenderer, which: &[Layer]| {
        let mut collected: Vec<BitUiRenderElement> = Vec::new();
        for layer in which.iter().flat_map(|l| layers.layers_on(*l)).rev() {
            let Some(geometry) = layers.layer_geometry(layer) else {
                continue;
            };
            let location = (geometry.loc + output_geometry.loc)
                .to_physical_precise_round(scale);
            collected.extend(
                AsRenderElements::<GlesRenderer>::render_elements::<BitUiRenderElement>(
                    layer,
                    renderer,
                    location,
                    Scale::from(scale),
                    1.0,
                ),
            );
        }
        collected
    };

    // 2. The top and overlay layers: the global menu bar and the search
    //    overlay live here, above every window.
    elements.extend(layer_elements(renderer, &[Layer::Overlay, Layer::Top]));

    // The shadow atlas, painted by `refresh_shadow` before this ran. One
    // for the whole desktop; `None` when shadows are turned off.
    let shadow_metrics = state.shadow_metrics();

    // 3. Windows, front to back. The controls go in *front* of their own
    //    window — BitUI reserves no space for them, so they are composited
    //    over the application's own top-left corner — and so are pushed
    //    before it: earlier in this list is nearer the viewer.
    for window in state.space.elements().rev() {
        let Some(location) = state.space.element_location(window) else {
            continue;
        };

        // ...except the one already drawn in front of the menu bar.
        let is_docked = docked
            .as_ref()
            .is_some_and(|(docked, _)| docked == window);

        if let Some(rect) = state.controls_rect(window).filter(|_| !is_docked) {
            let data = window_data(window);
            let data = data.borrow();
            if let Some(controls) = data.controls.as_ref().filter(|c| c.reveal > 0.0) {
                // The notch is the window's own top-left corner, so it
                // goes wherever that corner has gone. Without this it
                // stays behind while a wobbling window leans away,
                // and the join it exists to remove opens up.
                let shift = state.wobble_corner_shift(window).unwrap_or_default();
                let at = rect.loc.to_f64() + shift;
                if let Some(element) = controls.surface.element(renderer, at.to_physical(scale)) {
                    elements.push(BitUiRenderElement::Painted(element));
                }
            }
        }

        let render_location = location - window.geometry().loc;

        // The window's own surfaces and its popups are collected
        // apart, because only the first kind may go through the
        // corner shader. That shader cuts everything to the
        // *toplevel's* rectangle, and a popup — a menu, a tooltip,
        // a combo box — is its own surface that nearly always hangs
        // outside it. Rounding the whole lot together did not round
        // the menus; it erased them, which is why an application's
        // menu could open and show nothing at all.
        let surfaces: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
            match window.wl_surface() {
                Some(surface) => render_elements_from_surface_tree(
                    renderer,
                    &surface,
                    render_location.to_physical_precise_round(scale),
                    Scale::from(scale),
                    1.0,
                    smithay::backend::renderer::element::Kind::Unspecified,
                ),
                None => AsRenderElements::<GlesRenderer>::render_elements(
                    window,
                    renderer,
                    render_location.to_physical_precise_round(scale),
                    Scale::from(scale),
                    1.0,
                ),
            };

        // Popups, drawn plain and in front. A client draws its own
        // menu corners; the compositor has no business reshaping
        // them, and every menu is above the window it belongs to.
        if let Some(surface) = window.wl_surface() {
            for (popup, popup_offset) in PopupManager::popups_for_surface(&surface) {
                let offset = window.geometry().loc + popup_offset - popup.geometry().loc;
                let at = (location + offset).to_physical_precise_round(scale);
                let popup_elements: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
                    render_elements_from_surface_tree(
                        renderer,
                        popup.wl_surface(),
                        at,
                        Scale::from(scale),
                        1.0,
                        smithay::backend::renderer::element::Kind::Unspecified,
                    );
                elements.extend(popup_elements.into_iter().map(BitUiRenderElement::Surface));
            }
        }

        // Cut the window's own corners, unless it is fullscreen — a
        // fullscreen window owns the whole output, and a rounded corner there
        // is just a hole in the picture.
        let radius = state.corner_radius(window) * scale as f32;
        // The notch sits above this window's top-left corner and carries the
        // rounding for it, so the window itself gives that corner up.
        // Rounding both would put two curves in the same place, which is
        // precisely the seam the notch exists to avoid.
        //
        // It hands the corner over by degrees, as the notch slides out: a
        // corner that squared off in one frame would pop at the start of
        // every reveal, and the whole point of the reveal is that it is the
        // one thing moving.
        let notched = state.config.appearance.controls_notch
            && state.controls_rect(window).is_some();
        let radii = if notched {
            // Quantised exactly as the notch itself was painted, or the
            // corner and the notch describe two different reveals and the
            // seam between them flickers open for the length of the slide.
            let reveal = crate::shell::controls::paint::quantised(
                state.controls_reveal(window),
            );
            [radius * (1.0 - reveal), radius, radius, radius]
        } else {
            [radius; 4]
        };
        // The wobble, in physical pixels, clockwise from the top-left.
        // Zero for a window that is not wobbling, which is all of them
        // most of the time.
        let wobble = state
            .wobble_of(window)
            .map(|wobble| {
                let offsets = wobble.offsets();
                let mut xs = [0.0_f32; 4];
                let mut ys = [0.0_f32; 4];
                for (index, offset) in offsets.iter().enumerate() {
                    xs[index] = (offset.x * scale) as f32;
                    ys[index] = (offset.y * scale) as f32;
                }
                // The room the overshoot needs, in physical pixels.
                let inset = (wobble.reach() * scale) as f32;
                (xs, ys, inset)
            })
            .unwrap_or(([0.0; 4], [0.0; 4], 0.0));
        let wobbling = wobble.0.iter().chain(&wobble.1).any(|value| *value != 0.0);

        // The shader is needed for either job: rounding the corners, or
        // bending the window. A square-cornered window that is
        // wobbling still has to go through it.
        match (state.corner_shader.as_ref(), radius > 0.0 || wobbling) {
            (Some(program), true) => {
                let geometry = state
                    .space
                    .element_geometry(window)
                    .map(|rect| rect.to_physical_precise_round(scale))
                    .unwrap_or_default();
                elements.extend(surfaces.into_iter().map(|surface| {
                    BitUiRenderElement::Rounded(rounded::RoundedWindow::new(
                        surface,
                        program.clone(),
                        geometry,
                        radii,
                        wobble,
                    ))
                }));
            }
            _ => elements.extend(surfaces.into_iter().map(BitUiRenderElement::Surface)),
        }

        // Behind this window, in front of whatever is behind it: its drop
        // shadow. Pushed after the window's own surfaces because earlier in
        // this list is nearer the viewer.
        //
        // Not for a fullscreen window, which owns the whole output — there
        // is nothing beside it for a shadow to fall on, and the edges of
        // the screen are not a place to darken.
        if radius > 0.0 {
            if let Some(metrics) = shadow_metrics.as_ref() {
                if let Some(geometry) = state.space.element_geometry(window) {
                    // A wobbling window is drawn a little inside its own
                    // rectangle and shifted by however its corners are
                    // leaning. The shadow has to follow, or it sits at
                    // the window's real position as a dark halo with
                    // the window visibly adrift inside it.
                    let geometry = match state.wobble_of(window) {
                        Some(wobble) if !wobble.settled() => {
                            let offsets = wobble.offsets();
                            let mean_x = offsets.iter().map(|o| o.x).sum::<f64>() / 4.0;
                            let mean_y = offsets.iter().map(|o| o.y).sum::<f64>() / 4.0;
                            let inset = wobble.reach().round() as i32;
                            let mut moved = geometry;
                            moved.loc.x += mean_x.round() as i32 + inset;
                            moved.loc.y += mean_y.round() as i32 + inset;
                            moved.size.w = (moved.size.w - inset * 2).max(1);
                            moved.size.h = (moved.size.h - inset * 2).max(1);
                            moved
                        }
                        _ => geometry,
                    };
                    let mut cast = |rect, alpha| {
                        for piece in shadow::pieces(rect, metrics) {
                            let location = piece.dst.loc.to_f64().to_physical(scale);
                            if let Some(element) = state.shadow.piece(
                                renderer,
                                location,
                                piece.src,
                                piece.dst.size,
                                alpha,
                            ) {
                                elements.push(BitUiRenderElement::Painted(element));
                            }
                        }
                    };

                    cast(geometry, 1.0);

                    // The notch is part of the window's silhouette, not an
                    // ornament on top of it: it is opaque, it sticks out
                    // above the window's top-left corner, and its left edge
                    // continues the window's own. Shadowing the window
                    // alone leaves the shadow running down the left side of
                    // the window and stopping dead where the notch starts,
                    // which reads as the notch being pasted on.
                    //
                    // Its own nine-slice, from the same atlas. Anything it
                    // casts onto the window or onto the notch is hidden —
                    // both are drawn in front of this — so only the part
                    // over bare desktop is ever seen, which is the part
                    // that was missing.
                    //
                    // It fades with the reveal, because the notch itself
                    // does: the painter draws it at `alpha = progress`, and
                    // a solid shadow under a notch that is barely there
                    // announces the notch before it has arrived.
                    if notched && !is_docked {
                        let reveal = crate::shell::controls::paint::quantised(
                            state.controls_reveal(window),
                        );
                        if let Some(notch) =
                            shadow::notch_rect(geometry, &state.controls_metrics, reveal)
                        {
                            cast(notch, reveal);
                        }
                    }
                }
            }
        }
    }

    // 4. The bottom and background layers: the Dock and the wallpaper.
    elements.extend(layer_elements(renderer, &[Layer::Bottom, Layer::Background]));

    // 5. The desktop, behind everything — including a wallpaper client, if
    //    one ever exists, which is why this goes after the background layer
    //    rather than instead of it. Skipped when the user has asked for a
    //    flat colour, which the framebuffer is already cleared to.
    if state.wallpaper_key().is_some() {
        let size = output_geometry.size;
        // The gradient is a small square stretched over the screen; a
        // photograph is held once at its own size and cropped to this
        // screen's shape. Two monitors of different proportions get two
        // different pieces of one picture rather than two copies, and
        // neither gets a stretched one.
        let source = state.wallpaper_source(size);
        if let Some(element) = state.wallpaper.piece(
            renderer,
            output_geometry.loc.to_f64().to_physical(scale),
            source,
            size,
            1.0,
        ) {
            elements.push(BitUiRenderElement::Painted(element));
        }
    }

    // Everything above is positioned in the *global* coordinate space —
    // the one the space lays screens out in, where the second monitor
    // starts where the first one ends. A framebuffer does not work that
    // way: its origin is its own top-left corner, whatever the screen's
    // position in the layout. So the whole list is shifted back by where
    // this screen begins.
    //
    // Without this, every screen but the one at the origin was wrong in
    // two directions at once, and it took a two-screen capture to see
    // it: windows were drawn at their global position in *every*
    // framebuffer, so the same window appeared on both monitors at the
    // same place, while the wallpaper and the panels — which are
    // positioned from the screen's own origin and so really were global
    // — were drawn off the right-hand edge and vanished entirely. A
    // second monitor showed duplicated windows on an empty background
    // with no menu bar and no Dock.
    //
    // One subtraction here rather than at each of the dozen places that
    // compute a position: the invariant is "this function thinks in
    // global coordinates", and it is easier to keep one promise than
    // twelve.
    relocate_to_output(elements, output_geometry, scale)
}

/// Shift a list built in global coordinates into one screen's own
/// framebuffer. See the note at the end of [`output_elements`].
fn relocate_to_output(
    elements: Vec<BitUiRenderElement>,
    output_geometry: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
    scale: f64,
) -> Vec<RelocateRenderElement<BitUiRenderElement>> {
    let origin = output_geometry.loc.to_physical_precise_round::<_, i32>(scale);
    let shift = Point::<i32, Physical>::from((-origin.x, -origin.y));
    elements
        .into_iter()
        .map(|element| RelocateRenderElement::from_element(element, shift, Relocate::Relative))
        .collect()
}
