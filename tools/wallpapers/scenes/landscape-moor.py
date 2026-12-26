"""Open moor under a low cloud deck, with the weather breaking along the
horizon.

A whole sky of cloud and one gap under it. All the light in the picture
comes through that gap, which means it arrives almost horizontally: the
tops of the ridges catch it and everything facing away from it gets
nothing at all. That is the particular quality of storm light, and it is
why the land here is legible as a series of edges rather than as a
surface.

Dark, with one bright band across the upper third.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

NAME = 'landscape-moor'
SEED = 6217


def moor(x, y):
    """Rolling peat country: broad backs, no peaks."""
    backs = terrain.warped_ridges(
        x / 1250.0, y / 1250.0, seed=SEED, octaves=7, sharpness=0.10,
        strength=0.55,
    )
    # Peat hags: the metre-scale lumpiness that makes moorland hard to
    # walk on, and the only thing at this distance that says heath
    # rather than mountain.
    hags = terrain.fbm(x / 42.0, y / 42.0, seed=SEED + 11, octaves=6)
    tussock = terrain.fbm(x / 7.0, y / 7.0, seed=SEED + 29, octaves=4)
    return backs * 62.0 + hags * 9.0 + tussock * 0.8


w.start(samples=64)

CAMERA = w.stand(moor, (0.0, 0.0), eye=16.0)
TARGET = (420.0, 3400.0, CAMERA[2] - 150.0)

w.camera(CAMERA, TARGET, lens=46.0, roll=0.18)

# A hand-written cloud deck was the first attempt at this and it was a
# mistake: a ramp of colours chosen by eye has no reason to be any
# particular brightness, and what came out was a flat white sky with the
# land stuck underneath it. The physical model costs nothing extra and
# gets the one thing that matters here right on its own — with the sun
# below the horizon the sky is genuinely dark, so the land can be darker
# still and the picture has a black in it.
SUN_ELEVATION = -1.6
SUN_ROTATION = 9.0

w.sky(
    elevation=SUN_ELEVATION,
    rotation=SUN_ROTATION,
    air=1.1,
    aerosol=2.8,
    ozone=2.4,
    strength=1.0,
    disc=False,
    altitude=320.0,
)

# Thin. The moor is only four kilometres deep and the whole point is to
# see the texture of it, so there is just enough haze to separate the
# far backs from the near ones.
w.haze(density=0.00016, color=(0.44, 0.48, 0.58), anisotropy=0.5,
       bottom=-300.0, top=700.0)

# A low, wide, dim lamp skimming the tops. Below the horizon there is no
# direct sun at all, so this stands for the last of the light coming off
# the underside of the sky — weak, and almost horizontal, which is what
# picks out every hag and tussock in the foreground.
w.sun(elevation=0.8, rotation=SUN_ROTATION, energy=3.4,
      color=(1.0, 0.62, 0.38), angle=7.0)

x, y = w.ground_grid(CAMERA, TARGET, near=22.0, far=4200.0,
                     rows=1500, cols=1700, fov=46.0, bias=1.7)

heather = w.matte(
    'heather',
    color=(0.0330, 0.0285, 0.0260),
    variation=(0.0560, 0.0455, 0.0330),
    variation_scale=0.0045,
    roughness=0.97,
    bump=0.8,
    bump_scale=0.03,
    bump_strength=0.3,
)
w.heightfield(NAME, moor(x, y), coords=(x, y), material=heather)

w.look(exposure=-0.35, warmth=5300, tint=2.0)
w.render(NAME)
