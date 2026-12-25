//! Rounded window corners.
//!
//! BitUI draws no frame around a window, so there is nothing to round *except*
//! the application's own surface. The corners are cut in the fragment shader
//! as the window is composited: there is no copy, no offscreen pass and no
//! extra texture, which is what keeps this affordable on an integrated GPU and
//! inside the memory budget.
//!
//! # How a corner gets cut
//!
//! Smithay draws a window with its default texture shader. [`RoundedWindow`]
//! wraps each of the window's render elements and, for the moment it draws,
//! swaps in a shader that multiplies the sampled alpha by the coverage of a
//! rounded rectangle. The rectangle is the **window's** geometry, not the
//! element's, so a window made of several subsurfaces is still cut as one
//! shape rather than once per piece.
//!
//! Coverage is computed from a signed distance, so the cut is antialiased
//! rather than stepped. A hard-edged corner is the thing that makes a rounded
//! window look cheap.
//!
//! # The limit of this approach
//!
//! The shader is handed the fragment's position derived from the texture
//! coordinate, which is exact when a surface is drawn whole — the ordinary
//! case — and approximate if a client ever presents a buffer with a
//! non-trivial transform *and* lands on a corner. Rotated outputs are M1's
//! multi-output work and will want checking then.

use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Transform};

/// Uniform names, which must match the shader below.
const WINDOW: &str = "bitui_window";
const DEST: &str = "bitui_dest";
const RADII: &str = "bitui_radii";
const WOBBLE_X: &str = "bitui_wobble_x";
const WOBBLE_Y: &str = "bitui_wobble_y";
const WOBBLE_INSET: &str = "bitui_wobble_inset";

/// The fragment shader: Smithay's own, with a rounded-rectangle cut added.
const SHADER: &str = r#"#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision mediump float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// The window being cut, and this element's destination, both in physical
// pixels: x, y, width, height.
uniform vec4 bitui_window;
uniform vec4 bitui_dest;
// One radius per corner, clockwise from the top-left. They differ because a
// window with a notch above its top-left corner must leave that corner
// square: the notch supplies the rounded one, and two rounded corners in the
// same place is exactly the join this design is trying not to have.
uniform vec4 bitui_radii;

// The four corner offsets of the wobble, in physical pixels, clockwise
// from the top-left: x components in one, y in the other. All zero when
// the window is not wobbling, which is the overwhelmingly common case
// and costs two multiply-adds to check.
uniform vec4 bitui_wobble_x;
uniform vec4 bitui_wobble_y;
// How far the window is drawn inside its own rectangle while it
// wobbles, in physical pixels, to leave room for the overshoot.
uniform float bitui_wobble_inset;

// Signed distance to a rounded rectangle: negative inside, positive outside.
float rounded_box(vec2 point, vec2 half_size, float radius) {
    vec2 q = abs(point) - half_size + radius;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
}

// The radius that applies to a point, from which quadrant of the box it is
// in. A fragment is only ever near one corner, so picking that corner's
// radius is all a per-corner rounded box needs.
float radius_for(vec2 point, vec4 radii) {
    float top = point.x < 0.0 ? radii.x : radii.y;
    float bottom = point.x < 0.0 ? radii.w : radii.z;
    return point.y < 0.0 ? top : bottom;
}

// How far the surface is displaced at a point, from the four corner
// offsets, bilinearly. This is what makes the window bend rather than
// shear: every point between the corners moves by a blend of them.
vec2 wobble_at(vec2 t) {
    float top_x = mix(bitui_wobble_x.x, bitui_wobble_x.y, t.x);
    float bottom_x = mix(bitui_wobble_x.w, bitui_wobble_x.z, t.x);
    float top_y = mix(bitui_wobble_y.x, bitui_wobble_y.y, t.x);
    float bottom_y = mix(bitui_wobble_y.w, bitui_wobble_y.z, t.x);
    return vec2(mix(top_x, bottom_x, t.y), mix(top_y, bottom_y, t.y));
}

void main() {
    vec2 coords = v_coords;

    // Where this fragment is on the output.
    vec2 here = bitui_dest.xy + v_coords * bitui_dest.zw;
    // The position the colour is taken from, which is also where the
    // rounded corners are measured. Without a wobble these are the
    // same thing.
    vec2 source = here;

    bool wobbling = any(notEqual(bitui_wobble_x, vec4(0.0)))
        || any(notEqual(bitui_wobble_y, vec4(0.0)));

    if (wobbling) {
        // The window is drawn very slightly smaller while it wobbles,
        // leaving a margin inside its own rectangle for the corners to
        // swing out into. Without this the overshoot — the part that
        // actually reads as springy — would be clipped off at the
        // window's edge, because an element is never drawn outside the
        // rectangle it was given.
        vec2 inset = vec2(bitui_wobble_inset);
        vec2 inner_origin = bitui_window.xy + inset;
        vec2 inner_size = max(bitui_window.zw - 2.0 * inset, vec2(1.0));

        // An inverse warp: for the pixel being drawn, find where in the
        // undistorted window its colour comes from. Solved by one step
        // of fixed point rather than algebraically — the field is
        // smooth and small, so a single correction lands well inside
        // half a pixel, and the exact inverse of a bilinear map is a
        // quadratic nobody needs here.
        vec2 t = clamp((here - inner_origin) / inner_size, 0.0, 1.0);
        vec2 guess = here - wobble_at(t);
        vec2 t2 = clamp((guess - inner_origin) / inner_size, 0.0, 1.0);
        vec2 flat_here = here - wobble_at(t2);

        // Undo the inset, so the whole window still appears, just
        // smaller: a point on the edge of the inner rectangle came
        // from the edge of the real one.
        vec2 within = (flat_here - inner_origin) / inner_size;
        source = bitui_window.xy + within * bitui_window.zw;

        coords = (source - bitui_dest.xy) / max(bitui_dest.zw, vec2(1.0));
        // Outside this element's own texture there is nothing to show.
        // Clamping instead would smear the edge pixel across the gap.
        if (coords.x < 0.0 || coords.x > 1.0 || coords.y < 0.0 || coords.y > 1.0) {
            gl_FragColor = vec4(0.0);
            return;
        }
    }

    vec4 color = texture2D(tex, coords);

#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0) * alpha;
#else
    color = color * alpha;
#endif

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    if (max(max(bitui_radii.x, bitui_radii.y), max(bitui_radii.z, bitui_radii.w)) > 0.0) {
        // The fragment's position in the *undistorted* window, so the
        // rounded corners bend with the rest of it rather than staying
        // put while the content moves underneath them.
        vec2 position = source;
        vec2 half_size = bitui_window.zw * 0.5;
        vec2 centre = bitui_window.xy + half_size;
        vec2 point = position - centre;
        float radius = min(
            radius_for(point, bitui_radii),
            min(half_size.x, half_size.y)
        );
        float distance = rounded_box(point, half_size, radius);
        // One pixel of feathering across the edge: enough to antialias, not
        // enough to look blurred.
        color *= 1.0 - smoothstep(-0.5, 0.5, distance);
    }

    gl_FragColor = color;
}
"#;

/// Compile the shader. Done once, when the renderer is first available.
pub fn compile(renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
    match renderer.compile_custom_texture_shader(
        SHADER,
        &[
            UniformName::new(WINDOW, UniformType::_4f),
            UniformName::new(DEST, UniformType::_4f),
            UniformName::new(RADII, UniformType::_4f),
            UniformName::new(WOBBLE_X, UniformType::_4f),
            UniformName::new(WOBBLE_Y, UniformType::_4f),
            UniformName::new(WOBBLE_INSET, UniformType::_1f),
        ],
    ) {
        Ok(program) => Some(program),
        Err(error) => {
            tracing::warn!(
                %error,
                "rounded corners unavailable: windows will have square corners"
            );
            None
        }
    }
}

/// One of a window's render elements, with the window's corners cut.
#[derive(Debug)]
pub struct RoundedWindow {
    inner: WaylandSurfaceRenderElement<GlesRenderer>,
    program: GlesTexProgram,
    /// The whole window, in physical pixels — the shape being cut.
    window: Rectangle<i32, Physical>,
    radii: [f32; 4],
    /// Corner offsets in physical pixels, clockwise from the top-left.
    /// All zero when the window is not wobbling.
    wobble_x: [f32; 4],
    wobble_y: [f32; 4],
    wobble_inset: f32,
}

impl RoundedWindow {
    pub fn new(
        inner: WaylandSurfaceRenderElement<GlesRenderer>,
        program: GlesTexProgram,
        window: Rectangle<i32, Physical>,
        radii: [f32; 4],
        wobble: ([f32; 4], [f32; 4], f32),
    ) -> Self {
        Self {
            inner,
            program,
            window,
            radii,
            wobble_x: wobble.0,
            wobble_y: wobble.1,
            wobble_inset: wobble.2,
        }
    }
}

impl RoundedWindow {
    /// Whether anything is actually bent right now.
    fn wobbling(&self) -> bool {
        self.wobble_x.iter().chain(&self.wobble_y).any(|v| *v != 0.0)
    }
}

impl Element for RoundedWindow {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    /// While it wobbles, the whole window is damaged every frame.
    ///
    /// The surface's own damage says which of *its* pixels changed.
    /// That is the wrong question here: a wobble moves pixels that did
    /// not change to places they were not, so a frame drawn only over
    /// the surface's damage would leave the rest of the bend from the
    /// previous frame on screen. The cost is repainting one window per
    /// frame for the half-second it is moving.
    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if self.wobbling() {
            return DamageSet::from_slice(&[Rectangle::from_size(self.geometry(scale).size)]);
        }
        self.inner.damage_since(scale, commit)
    }

    /// Nothing here is opaque any more.
    ///
    /// The corners now let the desktop through, and an opaque region is a
    /// promise to the damage tracker that it may skip drawing what is behind.
    /// Keeping the surface's own claim would leave four square corners of
    /// stale pixels where the cut should be.
    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }
}

impl RenderElement<GlesRenderer> for RoundedWindow {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        // The override lasts exactly as long as this one element's draw: the
        // next element is drawn with whatever shader it asks for.
        frame.override_default_tex_program(
            self.program.clone(),
            vec![
                Uniform::new(
                    WINDOW,
                    [
                        self.window.loc.x as f32,
                        self.window.loc.y as f32,
                        self.window.size.w as f32,
                        self.window.size.h as f32,
                    ],
                ),
                Uniform::new(
                    DEST,
                    [
                        dst.loc.x as f32,
                        dst.loc.y as f32,
                        dst.size.w as f32,
                        dst.size.h as f32,
                    ],
                ),
                Uniform::new(RADII, self.radii),
                Uniform::new(WOBBLE_X, self.wobble_x),
                Uniform::new(WOBBLE_Y, self.wobble_y),
                Uniform::new(WOBBLE_INSET, self.wobble_inset),
            ],
        );
        let result = self.inner.draw(frame, src, dst, damage, opaque_regions);
        frame.clear_tex_program_override();
        result
    }

    fn underlying_storage<'a>(
        &'a self,
        _renderer: &mut GlesRenderer,
    ) -> Option<smithay::backend::renderer::element::UnderlyingStorage<'a>> {
        // Never offered for direct scanout: a buffer handed straight to a
        // hardware plane would skip the shader and arrive with square corners.
        None
    }
}
