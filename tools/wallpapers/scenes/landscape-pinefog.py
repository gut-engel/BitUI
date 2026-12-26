"""Spruce forest in fog thick enough to lose the fourth row of trees in.

There is no sun in this one and no sky worth the name — just a grey lid
overhead and a great deal of water in the air. That makes it a picture
about one thing only, which is how fast a tree disappears. The near
trunks are nearly black, the next ones are grey, and four deep they are
the same tone as the air they are standing in. Nothing else carries the
depth, so the fog has to be real: a density that light actually travels
through, not a grey wash laid over the back of the frame.

Dark, and quiet enough to put a window anywhere on it.
"""

import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

NAME = 'landscape-pinefog'
SEED = 1303

w.start(samples=80)

rng = np.random.default_rng(SEED)


def forest_floor(x, y):
    """Gentle ground — the trees are the subject, not the landform."""
    roll = terrain.fbm(x / 70.0, y / 70.0, seed=SEED, octaves=5)
    lumps = terrain.fbm(x / 9.0, y / 9.0, seed=SEED + 4, octaves=4)
    return roll * 7.0 + lumps * 0.55


CAMERA = w.stand(forest_floor, (0.0, -6.0), eye=1.75)
TARGET = (4.0, 80.0, CAMERA[2] + 8.5)

w.camera(CAMERA, TARGET, lens=52.0, roll=-0.25, fstop=5.6, focus=45.0)

# An overcast lid. Slightly brighter at the horizon than overhead, which
# is what a flat cloud deck does — you are looking through more lit cloud
# sideways than you are straight up.
w.banded_sky(
    [
        (-1.0, (0.030, 0.033, 0.036)),
        (0.00, (0.235, 0.250, 0.260)),
        (0.22, (0.165, 0.178, 0.195)),
        (1.00, (0.080, 0.090, 0.108)),
    ],
    strength=2.6,
)

# The fog is the light source as much as the sky is. Dense, neutral, and
# low — it thins out above the tops of the trees.
w.haze(density=0.0048, color=(0.62, 0.66, 0.70), anisotropy=0.25,
       radius=900.0, bottom=-20.0, top=52.0)

needles = w.matte(
    'needles',
    color=(0.0135, 0.0215, 0.0150),
    variation=(0.0235, 0.0290, 0.0185),
    variation_scale=0.06,
    roughness=0.92,
)
bark = w.matte('bark', color=(0.020, 0.0185, 0.0170), roughness=0.95)
ground = w.matte(
    'litter',
    color=(0.0180, 0.0170, 0.0145),
    variation=(0.0265, 0.0235, 0.0180),
    variation_scale=0.35,
    roughness=0.97,
    bump=0.035,
    bump_scale=9.0,
    bump_strength=0.5,
)

x, y = w.ground_grid(CAMERA, TARGET, near=1.0, far=380.0,
                     rows=600, cols=900, fov=46.0, bias=2.0)
w.heightfield(NAME, forest_floor(x, y), coords=(x, y), material=ground)

# Three trees, drawn once each, then stood up five hundred times.
shapes = [
    w.conifer('fir.%d' % n, height=13.0 + n * 3.6, whorls=62 + n * 7,
              seed=SEED + n * 17, material=needles)
    for n in range(5)
]
for shape in shapes:
    shape.materials.append(bark)

places = [[] for _ in shapes]

# Trees in clumps, not scattered evenly. An even scatter is the single
# most synthetic thing you can do to a forest: real stands are thick
# where the ground suited them and open where it did not, and the eye
# reads those gaps as distance.
clumps = []
for _ in range(40):
    clumps.append((
        float(rng.uniform(-1.0, 1.0)),
        float(26.0 + 290.0 * rng.random() ** 0.8),
        float(rng.uniform(5.0, 17.0)),
    ))

for _ in range(1500):
    lean, centre, spread_m = clumps[int(rng.integers(0, len(clumps)))]
    depth = centre + float(rng.normal(0.0, spread_m))
    if depth < 26.0 or depth > 340.0:
        continue
    across = lean * (10.0 + depth * 0.80) + float(rng.normal(0.0, spread_m))
    # Keep a lane open down the near ground so the eye has somewhere to
    # go before the fog closes it off.
    if depth < 70.0 and abs(across) < 12.0:
        continue
    tx, ty = float(across), float(depth)
    z = float(forest_floor(np.array([tx]), np.array([ty]))[0])
    which = int(rng.integers(0, len(shapes)))
    places[which].append((
        (tx, ty, z - 0.3),
        float(rng.random() * math.tau),
        float(rng.uniform(0.70, 1.22)),
    ))

for shape, group in zip(shapes, places):
    w.scatter(shape, group, name=shape.name)

w.look(exposure=-0.35, warmth=7400, tint=-2.5)
w.render(NAME)
