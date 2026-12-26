"""A concrete room with one slot in the wall, and the sun outside it.

The only one of the set with no landscape in it, and the only one built
entirely from straight lines. A slot a hand's width across turns the
sun into a blade: it lands on the floor, runs up the side wall, and
leaves everything it does not touch in almost complete darkness. The
air inside is dusty enough to catch it on the way, so the beam is
visible in the room as well as where it lands.

What makes this read as concrete rather than as grey plastic is that
the surfaces are not flat. Board-marked concrete carries the grain and
the seams of the shuttering it was poured into, and at this angle of
light every one of those shows.

The darkest of the set after the tideline, and the emptiest on purpose.
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w

import bpy

NAME = 'still-aperture'

w.start(samples=112)

CAMERA = (-3.6, -7.0, 2.45)
TARGET = (-0.2, 12.0, 3.4)
w.camera(CAMERA, TARGET, lens=35.0, roll=-0.12)

SUN_ELEVATION = 24.0
SUN_ROTATION = -11.0

# A plain bright sky outside. Almost none of it gets in, which is the
# point — the room is lit by what comes through one gap.
w.banded_sky(
    [
        (-1.0, (0.034, 0.032, 0.030)),
        (0.0, (0.400, 0.400, 0.405)),
        (1.0, (0.560, 0.600, 0.690)),
    ],
    strength=1.0,
)
w.sun(elevation=SUN_ELEVATION, rotation=SUN_ROTATION, energy=28.0,
      color=(1.0, 0.80, 0.56), angle=0.6)

concrete = w.matte(
    'concrete',
    color=(0.118, 0.112, 0.102),
    variation=(0.078, 0.073, 0.066),
    variation_scale=0.45,
    roughness=0.88,
    bump=0.011,
    bump_scale=5.5,
    bump_strength=0.42,
)


def slab(name, centre, size):
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=centre)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = size
    obj.data.materials.append(concrete)
    return obj


# Floor, ceiling and three walls. The back wall is built as two pieces
# with a gap between them, which is the aperture — simpler and truer
# than cutting a hole, since a real opening is where two pours stop.
slab('floor', (0.0, 6.0, -0.5), (34.0, 44.0, 1.0))
slab('ceiling', (0.0, 6.0, 11.4), (34.0, 44.0, 1.0))
slab('wall-left', (-10.5, 6.0, 5.5), (1.0, 44.0, 12.0))
slab('wall-right', (11.5, 6.0, 5.5), (1.0, 44.0, 12.0))

def wall_span(name, x0, x1, y, z0, z1, thickness=1.0):
    """A wall piece given the extents it occupies, not a centre and a
    size. The first version of this computed centres by hand and got
    one of them wrong by five metres, which turned a slot into a
    doorway — and a doorway lights the whole room evenly, which is the
    opposite of what the picture is for."""
    return slab(
        name,
        ((x0 + x1) / 2.0, y, (z0 + z1) / 2.0),
        (x1 - x0, thickness, z1 - z0),
    )


APERTURE_X = 2.15
APERTURE_W = 0.5
BACK_Y = 14.0
wall_span('wall-back-a', -12.0, APERTURE_X - APERTURE_W / 2.0,
          BACK_Y, 0.0, 11.5)
wall_span('wall-back-b', APERTURE_X + APERTURE_W / 2.0, 12.0,
          BACK_Y, 0.0, 11.5)
# A lintel, so the slot stops short of the ceiling and the blade has a
# top edge to it.
wall_span('wall-back-lintel', APERTURE_X - APERTURE_W / 2.0,
          APERTURE_X + APERTURE_W / 2.0, BACK_Y, 8.6, 11.5)

# A low bench in the path of the blade, so the light has something to
# break over and the floor is not an empty plane.
slab('bench', (-1.2, 5.4, 0.42), (5.6, 1.5, 0.84))

# Dust. This wants to be thin: enough that the beam is visible
# crossing the room, not so much that the air itself lights up and the
# shadowed walls go milky grey. The difference between the two is about
# a factor of two in density, and it is the whole mood of the picture.
w.haze(density=0.0085, color=(0.78, 0.76, 0.72), anisotropy=0.62,
       radius=24.0, bottom=0.0, top=11.4)

w.look(exposure=-0.38, warmth=6400, tint=0.5)
w.render(NAME)
