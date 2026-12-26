"""Ridgelines, a few minutes after the sun has gone.

The light here is entirely borrowed. The sun is already below the horizon,
so nothing in the frame is lit directly — every scrap of warmth on the
hills has bounced off the air above them first. That is why the ridges go
from near-black in front to pale blue-grey at the back: it is not a fade
anybody drew, it is twenty miles of haze doing what haze does.

Dark. Almost all of the frame sits in the bottom two stops, which leaves
window edges and text legible over nearly all of it.
"""

import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

NAME = 'sunset-ridgelines'
SEED = 2741

w.start(samples=64)

# The camera stands on a shoulder of hill and looks a little north of the
# afterglow, so the brightest part of the sky falls right of centre. Dead
# centre would be the obvious place to put it and the picture would die.
CAMERA = (0.0, 0.0, 1180.0)
TARGET = (2400.0, 26000.0, 180.0)

w.camera(CAMERA, TARGET, lens=62.0, roll=-0.22)

# Sun a degree and a bit under the horizon: late civil twilight. Heavy
# aerosol for the long red path, strong ozone for the deep blue above it.
w.sky(
    elevation=-1.05,
    rotation=12.0,
    air=1.0,
    aerosol=3.1,
    ozone=2.2,
    strength=1.0,
    disc=False,
    altitude=1180.0,
)
w.haze(density=0.000145, color=(0.42, 0.52, 0.70), anisotropy=0.55,
       bottom=-400.0, top=2600.0)

# One fan of ground, from the rocks underfoot out to the far range.
x, y = w.ground_grid(CAMERA, TARGET, near=320.0, far=34000.0,
                     rows=900, cols=1500, fov=46.0, bias=2.4)

# Two ranges at different scales, added rather than blended: a broad one
# that sets where the big masses sit, and a tighter one that puts spurs
# and gullies on their flanks.
broad = terrain.warped_ridges(
    x / 9500.0, y / 9500.0, seed=SEED, octaves=7, sharpness=0.85,
    strength=0.42,
)
fine = terrain.warped_ridges(
    x / 2200.0, y / 2200.0, seed=SEED + 31, octaves=6, sharpness=1.25,
    strength=0.3,
)
height = broad * 1050.0 + fine * 190.0

# Valley floors flatten out — rivers and scree do that, and it stops the
# low ground looking like the tops upside down.
height = np.where(height < 240.0, 240.0 + (height - 240.0) * 0.35, height)

rock = w.matte(
    'rock',
    color=(0.055, 0.052, 0.058),
    variation=(0.035, 0.038, 0.047),
    variation_scale=0.00042,
    roughness=0.94,
    bump=0.9,
    bump_scale=0.012,
    bump_strength=0.35,
)
w.heightfield(NAME, height, coords=(x, y), material=rock)

# A thin layer of valley mist, low enough to catch the last of the glow and
# separate the middle distance from the near ground.
w.fog_bank(
    'valley-mist',
    centre=(1200.0, 9000.0, 430.0),
    size=(30000.0, 16000.0, 420.0),
    density=0.0032,
    color=(0.52, 0.56, 0.66),
    anisotropy=0.45,
    seed=5,
)

w.look(exposure=-1.15, warmth=5200, tint=2.0)
w.render(NAME)
