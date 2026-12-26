"""Boulders on a tidal flat, a quarter of an hour after sunset.

The first version of this was a beach and a sky and nothing else, and
it came out as a blue gradient with a faint pattern in it — technically
a picture of dusk, and no reason to look at it. What it needed was
something in the frame with an edge.

So: rocks, and the thin sheet of water the tide left round them. The
water is doing two jobs at once, because at this angle it is almost a
mirror — it doubles every rock and it lays the one warm part of the sky
flat across the bottom of the frame, where it has somewhere to be other
than a stripe on the horizon. The rocks are nearly black and the water
between them is bright. That contrast is the picture.

Dark, with detail in the lower half.
"""

import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

import bpy

NAME = 'sunset-tideline'
SEED = 881

w.start(samples=96)

rng = np.random.default_rng(SEED)

# Low, because the reflections need a grazing angle to be long. Raise
# the camera a metre and they shorten into stubs under each rock.
CAMERA = (0.0, 0.0, 0.78)
TARGET = (-150.0, 2200.0, 0.34)

w.camera(CAMERA, TARGET, lens=40.0, roll=0.2, fstop=11.0, focus=9.0)

SUN_ROTATION = -5.0

w.sky(
    elevation=-1.0,
    rotation=SUN_ROTATION,
    air=1.05,
    aerosol=2.7,
    ozone=2.5,
    strength=1.0,
    disc=False,
    altitude=2.0,
)
w.haze(density=0.00030, color=(0.44, 0.52, 0.68), anisotropy=0.55,
       bottom=-200.0, top=760.0)

# The flat itself: ebb ripples, far longer along the beach than across
# it, on a surface that is almost but not quite a mirror.
x, y = w.ground_grid(CAMERA, TARGET, near=0.6, far=2600.0,
                     rows=900, cols=1400, fov=46.0, bias=3.0)
ripple = terrain.fbm(x / 0.6, y / 8.5, seed=SEED, octaves=5, gain=0.45)
swale = terrain.fbm((x + y * 0.2) / 7.0, y / 48.0, seed=SEED + 9, octaves=4)
flat_height = ripple * 0.014 + swale * 0.055 - y * 0.00040

sand = w.water('wet-sand', color=(0.0135, 0.0150, 0.0180),
               roughness=0.075, ripple_scale=18.0, ripple=0.0022,
               detail=8.0)
w.heightfield(NAME, flat_height, coords=(x, y), material=sand)

stone = w.matte(
    'stone',
    color=(0.0115, 0.0112, 0.0125),
    variation=(0.0225, 0.0205, 0.0195),
    variation_scale=1.4,
    roughness=0.88,
    bump=0.02,
    bump_scale=14.0,
    bump_strength=0.55,
)

# Eight rock shapes, set down forty-odd times between them. Grouped the
# way boulders on a flat actually sit — a cluster, then a gap, then one
# on its own — rather than spaced out evenly.
shapes = [
    w.boulder('rock.%d' % n, radius=1.0, seed=SEED + n * 29,
              roughness=0.18 + 0.09 * (n % 3), squash=0.46 + 0.10 * (n % 4),
              material=stone)
    for n in range(8)
]
for shape in shapes:
    shape.hide_render = True

clusters = [(float(rng.uniform(-1.0, 1.0)),
             float(4.0 + 70.0 * rng.random() ** 0.8),
             float(rng.uniform(1.5, 7.0))) for _ in range(11)]

for _ in range(150):
    lean, centre, spread = clusters[int(rng.integers(0, len(clusters)))]
    depth = centre + float(rng.normal(0.0, spread))
    if depth < 3.0 or depth > 110.0:
        continue
    across = lean * (2.0 + depth * 0.62) + float(rng.normal(0.0, spread))
    size = float(rng.uniform(0.14, 0.62)) ** 1.6 * 2.1 * (1.0 + depth * 0.014)
    bed = float(
        terrain.fbm(np.array([across / 0.6]), np.array([depth / 8.5]),
                    seed=SEED, octaves=5, gain=0.45)[0] * 0.014
        + terrain.fbm(np.array([(across + depth * 0.2) / 7.0]),
                      np.array([depth / 48.0]), seed=SEED + 9,
                      octaves=4)[0] * 0.055
        - depth * 0.00040
    )
    source = shapes[int(rng.integers(0, len(shapes)))]
    obj = bpy.data.objects.new('rock', source.data)
    obj.location = (across, depth,
                    # Bedded into the sand rather than resting on it.
                    bed - size * float(rng.uniform(0.18, 0.46)))
    obj.rotation_euler = (float(rng.normal(0.0, 0.10)),
                          float(rng.normal(0.0, 0.10)),
                          float(rng.random() * math.tau))
    obj.scale = (size, size * float(rng.uniform(0.8, 1.2)),
                 size * float(rng.uniform(0.5, 0.8)))
    bpy.context.collection.objects.link(obj)

# A headland far off, so the horizon is described rather than ruled.
hx, hy = w.ground_grid(CAMERA, TARGET, near=3500.0, far=14000.0,
                       rows=200, cols=800, fov=46.0, bias=1.5)
headland = terrain.warped_ridges(hx / 2400.0, hy / 2400.0, seed=SEED + 3,
                                 octaves=6, sharpness=0.6, strength=0.5)
land = w.matte('land', color=(0.009, 0.009, 0.012), roughness=0.95)
w.heightfield('headland', np.maximum(headland * 100.0 - 44.0, -30.0),
              coords=(hx, hy), material=land)

w.fog_bank('sea-mist', centre=(0.0, 7000.0, 36.0),
           size=(40000.0, 12000.0, 170.0), density=0.0055,
           color=(0.46, 0.52, 0.64), anisotropy=0.4, seed=2)

w.look(exposure=-0.85, warmth=5200, tint=2.5)
w.render(NAME)
