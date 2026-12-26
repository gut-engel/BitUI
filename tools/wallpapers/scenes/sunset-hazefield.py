"""Open downland late on a summer afternoon, with the sun off to the right
and most of a mile of haze between the camera and the far slopes.

The one bright picture among the sunsets, and the one with real shadows
in it. Shooting straight into a low sun flattens everything; turning
forty degrees away from it instead keeps the warmth but lets the light
rake across the hills, so the swells get a lit side and a shaded side and
the land has shape. The haze then does the rest, washing the far slopes
pale and separating them from the near ones.

Light. Dark text will sit on this; light text will not.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

NAME = 'sunset-hazefield'
SEED = 4409

w.start(samples=64)

# The land, defined once as a function, so the camera can be put on top of
# it rather than at a height that merely sounded about right.
def downland(x, y):
    # Long shallow swells. Low sharpness keeps the ridges rounded, which
    # is the whole character of chalk country — ridged noise left sharp
    # would give the Alps.
    swell = terrain.warped_ridges(
        x / 1500.0, y / 1500.0, seed=SEED, octaves=6, sharpness=0.25,
        strength=0.55,
    )
    texture = terrain.fbm(x / 170.0, y / 170.0, seed=SEED + 17, octaves=5)
    return swell * 78.0 + texture * 4.5


# High on the shoulder of a dune rather than down at eye level. That is
# a composition choice but it is also the fix for an ugly artefact: from
# a low viewpoint the ground is nearly edge-on, and a crest seen edge-on
# has its silhouette quantised by the spacing of the mesh rows behind it,
# which shows up as a row of hard little steps along the skyline of every
# near dune. Lifting the camera tilts the ground towards the lens and the
# steps vanish, because the same depth error now moves the silhouette by
# a fraction of the distance across the screen.
CAMERA = w.stand(downland, (0.0, 0.0), eye=40.0)
TARGET = (-520.0, 5200.0, CAMERA[2] - 160.0)

w.camera(CAMERA, TARGET, lens=58.0, roll=0.3)

SUN_ELEVATION = 3.0
SUN_ROTATION = 44.0

# Late, but not down. Modest aerosol: enough to warm the light and soften
# the distance, not so much that the sky goes the colour of weak tea.
w.sky(
    elevation=SUN_ELEVATION,
    rotation=SUN_ROTATION,
    air=0.9,
    aerosol=2.2,
    ozone=0.95,
    strength=1.0,
    disc=False,
    altitude=CAMERA[2],
)
# A shallow layer, well under the hilltops in thickness but long enough
# sideways to swallow the far distance.
w.haze(density=0.00007, color=(0.76, 0.73, 0.66), anisotropy=0.66,
       bottom=-120.0, top=620.0)
# A lamp pointing the same way as the sky's sun, for clean shadow edges at
# a fraction of the samples the sky alone would need.
# All the direct light comes from this lamp, and the sky's own sun disc
# is switched off above so there are not two of them. That matters for
# more than double-counting: the disc is a half-degree point source, and
# against a heightfield lit from near the horizon it carves the stepped
# edge of every mesh row into the shadows as a row of hard little teeth.
# A sun six degrees wide casts the same light with a penumbra wide enough
# to swallow them — which is also the truth of it, since a sun this low
# is being read through enough haze to be a soft patch of sky that size.
# The colour and strength are set to match what the disc was giving,
# measured rather than guessed; haze reddens a low sun far more than it
# looks like it should.
w.sun(elevation=SUN_ELEVATION, rotation=SUN_ROTATION, energy=30.0,
      color=(1.0, 0.44, 0.15), angle=6.0)

x, y = w.ground_grid(CAMERA, TARGET, near=12.0, far=7000.0,
                     rows=1600, cols=1700, fov=42.0, bias=1.5)

grass = w.matte(
    'grass',
    color=(0.105, 0.098, 0.058),
    variation=(0.165, 0.150, 0.088),
    variation_scale=0.0035,
    roughness=0.98,
    bump=0.22,
    bump_scale=0.8,
    bump_strength=0.18,
)
w.heightfield(NAME, downland(x, y), coords=(x, y), material=grass)

w.look(exposure=-0.25, warmth=6300, tint=-1.5)
w.render(NAME)
