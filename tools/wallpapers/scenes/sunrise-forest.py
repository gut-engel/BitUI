"""Sunrise over forested ridges, drawn flat.

The odd one out, and deliberately so. The other eight are photographs:
physical sun, real scattering, a film curve on the end. This one is a
poster — layered silhouettes in flat colour against a graded sky, in the
manner of the stylised landscape wallpapers that ship with recent
versions of macOS. It is an original scene rendered in that idiom, not a
copy of one of theirs, and it is here because it was asked for; the rest
of BitUI's artwork is original by policy and this sits a little outside
that, so it is the one of the nine to think twice about shipping.

Nothing in it is lit. Every surface is a shadeless colour and the depth
is carried entirely by six bands that get darker as they come forward —
which is how the real thing works too. The view transform is Standard
rather than AgX for the same reason: the palette is chosen by hand and
should arrive on screen as chosen, not rolled off like a photograph.

Light at the top, dark along the bottom.
"""

import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w
import terrain

NAME = 'sunrise-forest'
SEED = 9091

w.start(samples=24)

rng = np.random.default_rng(SEED)

CAMERA = (0.0, 0.0, 240.0)
TARGET = (120.0, 6000.0, 150.0)
w.camera(CAMERA, TARGET, lens=40.0)

# The sky, as a hand-written gradient: a hot line on the horizon running
# up through amber and rose into the blue that has not finished leaving.
w.banded_sky(
    [
        (-1.000, w.srgb('#20182c')),
        (-0.004, w.srgb('#ffd79a')),
        (0.0180, w.srgb('#ffbe72')),
        (0.0420, w.srgb('#f99a55')),
        (0.0750, w.srgb('#e4744f')),
        (0.1150, w.srgb('#bd5a60')),
        (0.1650, w.srgb('#8c4668')),
        (0.2300, w.srgb('#5d3663')),
        (1.000, w.srgb('#2a2448')),
    ],
    strength=1.0,
)

# Six ranges, back to front. Each is one flat colour, and the whole
# illusion of distance is in the order of those six colours — no haze,
# no light, just a tone for each plane.
LAYERS = (
    # distance, height, relief, colour,     trees, tree height
    (5200.0, 215.0, 170.0, '#c0707f', 0, 0.0),
    (3300.0, 165.0, 135.0, '#9b5570', 0, 0.0),
    (2050.0, 120.0, 105.0, '#783f5e', 70, 42.0),
    (1180.0, 78.0, 74.0, '#58304c', 110, 32.0),
    (640.0, 46.0, 52.0, '#3a2139', 180, 30.0),
    (230.0, 58.0, 40.0, '#1f1327', 260, 26.0),
)

for index, (distance, base, relief, color, tree_count, tree_height) in \
        enumerate(LAYERS):
    material = w.flat('layer.%d' % index, w.srgb(color))

    # The ground only has to be right along its top edge, so these are
    # coarse meshes — with a shadeless material nothing below the
    # skyline is ever seen.
    span = distance * 2.6
    cols = 900
    xs = np.linspace(-span, span, cols)
    ys = np.array([distance - 60.0, distance, distance + 60.0])
    grid_x, grid_y = np.meshgrid(xs, ys)

    profile = terrain.warped_ridges(
        xs / (distance * 0.42), np.zeros_like(xs),
        seed=SEED + index * 37, octaves=6, sharpness=0.55, strength=0.45,
    )
    height = np.tile(base + profile * relief, (3, 1))
    # Skirt the near and far edges downwards so the band is a solid mass
    # rather than a ribbon floating in the sky.
    height[0] -= 900.0
    height[2] -= 900.0

    w.heightfield('ridge.%d' % index, height, coords=(grid_x, grid_y),
                  material=material, smooth=False)

    if not tree_count:
        continue

    # Trees along the crest, standing on it rather than scattered over
    # it: at this distance only the ones breaking the skyline read at
    # all, and a scatter across the whole slope is wasted geometry.
    shapes = [
        w.conifer('fir.%d.%d' % (index, n), height=tree_height * (0.8 + 0.3 * n),
                  whorls=46, seed=SEED + index * 101 + n, material=material)
        for n in range(3)
    ]
    places = [[] for _ in shapes]
    for _ in range(tree_count):
        tx = float(rng.uniform(-span * 0.92, span * 0.92))
        crest = float(np.interp(tx, xs, base + profile * relief))
        places[int(rng.integers(0, 3))].append((
            (tx, distance + float(rng.uniform(-45.0, 15.0)),
             crest - tree_height * 0.18),
            float(rng.random() * math.tau),
            float(rng.uniform(0.7, 1.35)),
        ))
    for shape, group in zip(shapes, places):
        w.scatter(shape, group, name=shape.name)

w.look(exposure=0.0, transform='Standard')
w.render(NAME)
