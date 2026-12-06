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
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::AsRenderElements;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::desktop::layer_map_for_output;
use smithay::output::Output;
use smithay::utils::Scale;
use smithay::wayland::shell::wlr_layer::Layer;

use super::rounded;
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
) -> Vec<BitUiRenderElement> {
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

    // 3. Windows, front to back. The controls go in *front* of their own
    //    window — BitUI reserves no space for them, so they are composited
    //    over the application's own top-left corner — and so are pushed
    //    before it: earlier in this list is nearer the viewer.
    for window in state.space.elements().rev() {
        let Some(location) = state.space.element_location(window) else {
            continue;
        };

        if let Some(rect) = state.controls_rect(window) {
            let data = window_data(window);
            let data = data.borrow();
            if let Some(controls) = data.controls.as_ref() {
                if let Some(element) = controls
                    .surface
                    .element(renderer, rect.loc.to_f64().to_physical(scale))
                {
                    elements.push(BitUiRenderElement::Painted(element));
                }
            }
        }

        let render_location = location - window.geometry().loc;
        let surfaces: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
            AsRenderElements::<GlesRenderer>::render_elements(
                window,
                renderer,
                render_location.to_physical_precise_round(scale),
                Scale::from(scale),
                1.0,
            );

        // Cut the window's own corners, unless it is fullscreen — a
        // fullscreen window owns the whole output, and a rounded corner there
        // is just a hole in the picture.
        let radius = state.corner_radius(window) * scale as f32;
        match (state.corner_shader.as_ref(), radius > 0.0) {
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
                        radius,
                    ))
                }));
            }
            _ => elements.extend(surfaces.into_iter().map(BitUiRenderElement::Surface)),
        }
    }

    // 4. The bottom and background layers: the Dock and the wallpaper.
    elements.extend(layer_elements(renderer, &[Layer::Bottom, Layer::Background]));

    elements
}
