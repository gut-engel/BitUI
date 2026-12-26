"""A valley early, with the mist still lying in it in layers.

Mist settles in sheets, and the sheets have tops. Before the sun has
warmed the ground enough to stir them they sit at whatever height the air
changes temperature, so a valley at dawn is stacked: clear, then white,
then clear again, with the ridges rising through. Backlighting is what
makes it work — the light comes from behind the far side, so each sheet
glows where you look through its edge and the ridges in front of it go
dark by comparison.

Light, and the gentlest of the eight.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

NAME = 'landscape-valleymist'
SEED = 3517


def valley(x, y):
    """Steep wooded sides falling to a flat floor."""
    sides = terrain.warped_ridges(
        x / 2400.0, y / 2400.0, seed=SEED, octaves=7, sharpness=0.75,
        strength=0.45,
    )
    detail = terrain.warped_ridges(
        x / 620.0, y / 620.0, seed=SEED + 23, octaves=5, sharpness=1.0,
        strength=0.3,
    )
    height = sides * 540.0 + detail * 85.0
    # Rivers cut flat floors. Without this the valley bottoms come to a
    # V and the mist has nothing level to lie on.
    return np.where(height < 180.0, 180.0 - (180.0 - height) * 0.22, height)


w.start(samples=96)

CAMERA = w.stand(valley, (0.0, 0.0), eye=28.0)
TARGET = (420.0, 7200.0, CAMERA[2] - 620.0)

w.camera(CAMERA, TARGET, lens=66.0, roll=-0.2)

SUN_ELEVATION = 2.4
SUN_ROTATION = 5.0

w.sky(
    elevation=SUN_ELEVATION,
    rotation=SUN_ROTATION,
    air=1.0,
    aerosol=1.3,
    ozone=1.1,
    strength=1.0,
    disc=False,
    altitude=CAMERA[2],
)
w.haze(density=0.00004, color=(0.74, 0.78, 0.84), anisotropy=0.6,
       bottom=-200.0, top=1400.0)
w.sun(elevation=SUN_ELEVATION, rotation=SUN_ROTATION, energy=14.0,
      color=(1.0, 0.80, 0.60), angle=4.0)

x, y = w.ground_grid(CAMERA, TARGET, near=30.0, far=9000.0,
                     rows=1300, cols=1700, fov=36.0, bias=1.7)

slopes = w.matte(
    'slopes',
    color=(0.0115, 0.0135, 0.0110),
    variation=(0.0190, 0.0200, 0.0150),
    variation_scale=0.0022,
    roughness=0.96,
)
w.heightfield(NAME, valley(x, y), coords=(x, y), material=slopes)

# Three sheets at three heights. Thin, wide, and each one offset from the
# others so their edges never line up.
# Pushed out into the middle distance. With the sheets starting at the
# camera's feet the near ridge was inside the mist too, so everything in
# the frame was the same pale grey and the picture had no black in it at
# all. Mist in a valley you are standing above begins below and beyond
# you, not around you.
for index, (altitude, thickness, density, depth, offset, out) in enumerate((
    (195.0, 120.0, 0.0115, 5200.0, -300.0, 3600.0),
    (325.0, 90.0, 0.0056, 7000.0, 650.0, 5000.0),
    (470.0, 70.0, 0.0026, 8400.0, -900.0, 6200.0),
)):
    w.fog_bank(
        'mist.%d' % index,
        centre=(offset, out, altitude),
        size=(16000.0, depth, thickness),
        density=density,
        color=(0.88, 0.90, 0.93),
        anisotropy=0.5,
        seed=index * 3 + 1,
    )

w.look(exposure=-0.45, warmth=6600, tint=-1.0)
w.render(NAME)
