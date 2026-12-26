"""A contour model of a landscape, cut from paper and stacked.

The same ridged noise that makes the mountains in the rest of the set,
quantised hard into fourteen levels and lit as an object on a table
rather than as country seen from a hill. Every plate is dead flat, with
a sheer riser between it and the next, and the shadows those risers
cast are the only drawing in the picture.

Two details keep it from looking like a chart. The first is that the
light is large and close, so the shadow under each step is soft and
gets softer the deeper the stack goes. The second is that the paper is
warm and very slightly translucent at the edges, the way real card is,
which stops the risers reading as painted grey.

The lightest of the set: nearly all of it sits in the top two stops.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

import bpy

NAME = 'paper-strata'
SEED = 5150
STEPS = 14

w.start(samples=64)

CAMERA = (0.08, -1.05, 0.95)
TARGET = (0.0, 0.05, 0.05)
w.camera(CAMERA, TARGET, lens=52.0, roll=0.2, fstop=6.3, focus=1.25)

# A big soft source up and to the left, as if through a window, plus a
# pale surround so the shadows do not go black.
w.banded_sky(
    [
        (-1.0, (0.300, 0.295, 0.285)),
        (0.0, (0.560, 0.560, 0.560)),
        (1.0, (0.760, 0.780, 0.820)),
    ],
    strength=1.0,
)

key = bpy.data.lights.new('key', 'AREA')
key.shape = 'RECTANGLE'
key.size = 1.9
key.size_y = 1.3
key.energy = 95.0
key.color = (1.0, 0.95, 0.88)
key_object = bpy.data.objects.new('key', key)
key_object.location = (-1.25, -0.55, 1.45)
key_object.rotation_euler = (0.80, 0.0, -0.62)
bpy.context.collection.objects.link(key_object)

# One square metre of model, sampled finely: the risers have to come out
# as single-cell steps, so the grid has to be much finer than the step
# height or they slope instead of standing up.
SIDE = 1.0
cells = 1500
xs = np.linspace(-SIDE / 2, SIDE / 2, cells)
grid_x, grid_y = np.meshgrid(xs, xs)

# Only four octaves, and gentle ones. This is the whole trick: the
# surface has to be *smooth* before it is stepped. Quantising a field
# that still has millimetre detail in it does not produce contours, it
# produces a forest of single-cell spikes — each tiny wiggle crossing a
# level boundary becomes its own plate. Contour lines on a real map are
# smooth for exactly the same reason.
land = terrain.warped_ridges(
    (grid_x + 2.0) * 2.6, (grid_y + 1.0) * 2.6, seed=SEED,
    octaves=4, lacunarity=1.9, gain=0.45, sharpness=0.30, strength=0.30,
)
# Pull the edges of the sheet down so the model sits on the table
# rather than ending in a cliff at the frame edge.
radius = np.sqrt((grid_x * 1.9) ** 2 + (grid_y * 1.7) ** 2)
land = land * np.clip(1.25 - radius, 0.0, 1.0) ** 0.8

def soften(field, radius):
    """A box blur of a real radius, done with running sums.

    The first attempt at this averaged each cell with its four
    neighbours a handful of times, which on a fifteen-hundred-cell grid
    moves nothing more than two cells and changed the picture not at
    all. The wobble that puts notches in the risers is tens of cells
    across, so the blur has to be too — and at that width the naive
    version is far too slow, hence the running sums, which cost the
    same whatever the radius.
    """
    window = 2 * radius + 1
    for axis in (0, 1):
        padding = [(0, 0), (0, 0)]
        padding[axis] = (radius, radius)
        padded = np.pad(field, padding, mode='edge')
        zero_shape = list(padded.shape)
        zero_shape[axis] = 1
        running = np.concatenate(
            [np.zeros(zero_shape), np.cumsum(padded, axis=axis)], axis=axis,
        )
        upper = np.take(running, np.arange(window, window + field.shape[axis]),
                        axis=axis)
        lower = np.take(running, np.arange(0, field.shape[axis]), axis=axis)
        field = (upper - lower) / window
    return field


# The quantisation. Hard floor, no smoothing of the *steps* themselves:
# that is what makes it paper and not a hill.
plates = np.floor(soften(land, radius=14) * STEPS) / STEPS
height = plates * 0.26

paper = w.matte(
    'paper',
    color=(0.600, 0.552, 0.472),
    variation=(0.665, 0.620, 0.540),
    variation_scale=9.0,
    roughness=0.94,
    bump=0.0012,
    bump_scale=240.0,
    bump_strength=0.30,
)

w.heightfield(NAME, height, width=SIDE, depth=SIDE, coords=(grid_x, grid_y),
              material=paper, smooth=False)

# The table: a single large plate the stack stands on.
table = w.matte('table', color=(0.400, 0.380, 0.355), roughness=0.96,
                bump=0.0009, bump_scale=120.0, bump_strength=0.35)
bpy.ops.mesh.primitive_plane_add(size=14.0, location=(0.0, 0.0, -0.0015))
bpy.context.active_object.data.materials.append(table)

w.look(exposure=0.05, warmth=7400, tint=1.0)
w.render(NAME)
