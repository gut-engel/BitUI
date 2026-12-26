"""A grove of big redwoods with the early sun coming through sideways.

The photographic companion to `sunrise-forest`, and a much harder
picture, because everything in it depends on one thing: the sun is low
and off to the right, so it is travelling *across* the frame rather than
into it. That single fact produces all of it — the lit rib and shadowed
hollow running up every fluted trunk, the one patch of understory that
is blazing while the rest sits in shade, the mist lying in the middle
distance made visible because it is being lit from the side, and the
deep shadow everywhere the trunks have cut the light off.

The understory is the part that does the most work for the least
geometry. Backlit leaves are not green surfaces, they are lamps: light
comes through them, so a clump facing away from the sun is brighter than
one facing towards it. That is handled by making the leaves genuinely
translucent rather than by painting them bright.

Dark overall, with a few small very bright passages.
"""

import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import bitui_wall as w

import bpy

NAME = 'sunrise-grove'
SEED = 7704

w.start(samples=96)

rng = np.random.default_rng(SEED)

CAMERA = (0.0, 0.0, 4.2)
TARGET = (1.2, 30.0, 6.2)
w.camera(CAMERA, TARGET, lens=30.0, roll=0.15)

SUN_ELEVATION = 6.5
SUN_ROTATION = 79.0

w.sky(
    elevation=SUN_ELEVATION,
    rotation=SUN_ROTATION,
    air=1.0,
    aerosol=1.1,
    ozone=1.0,
    strength=0.42,
    disc=False,
    altitude=300.0,
)
# Strong, warm and fairly tight: the shadow edges on the bark need to
# stay crisp or the ribs turn to mush.
w.sun(elevation=SUN_ELEVATION, rotation=SUN_ROTATION, energy=34.0,
      color=(1.0, 0.66, 0.36), angle=1.1)

# Thin air through the whole grove, so the shafts between the trunks
# read, and the far trees sit back.
w.haze(density=0.00075, color=(0.74, 0.72, 0.64), anisotropy=0.72,
       radius=400.0, bottom=-5.0, top=70.0)
# The band of ground mist lying across the middle distance.
w.fog_bank(
    'ground-mist',
    centre=(2.0, 38.0, 3.0),
    size=(140.0, 64.0, 5.2),
    density=0.0085,
    color=(0.86, 0.87, 0.84),
    anisotropy=0.55,
    seed=4,
)


def bark(name, crevice, rib, scale=1.0):
    """Redwood bark: deep vertical furrows, and plates between them.

    The first attempt here was one stretched noise driving a bump, and
    it produced smooth vertical smears that read as painted plastic.
    Real bark needs three things at three sizes, and the colour has to
    follow the depth or none of it shows in flat light:

      * furrows, a few centimetres across and most of a metre long,
        pushed through a sharpening ramp so they become distinct
        channels rather than a gentle undulation;
      * plates, the broader slabs between the furrows, which break the
        verticals up at irregular intervals so the trunk is not combed;
      * fibre, very fine and very stretched, which is what keeps the
        surface from going smooth where the light grazes it.

    Dark in the crevices and lighter on the ribs does more for the look
    of depth than the bump does, because a crevice you cannot see into
    is just a line.
    """
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    principled = tree.nodes['Principled BSDF']
    principled.inputs['Specular IOR Level'].default_value = 0.14

    coordinate = tree.nodes.new('ShaderNodeTexCoord')

    def stretched(sx, sz, noise_scale, detail, roughness):
        mapping = tree.nodes.new('ShaderNodeMapping')
        mapping.inputs['Scale'].default_value = (sx * scale, sx * scale,
                                                 sz * scale)
        noise = tree.nodes.new('ShaderNodeTexNoise')
        noise.inputs['Scale'].default_value = noise_scale
        noise.inputs['Detail'].default_value = detail
        noise.inputs['Roughness'].default_value = roughness
        tree.links.new(coordinate.outputs['Object'], mapping.inputs['Vector'])
        tree.links.new(mapping.outputs['Vector'], noise.inputs['Vector'])
        return noise.outputs['Fac']

    furrow = stretched(9.0, 0.30, 4.0, 10.0, 0.62)
    plates = stretched(3.2, 1.10, 3.0, 8.0, 0.55)
    fibre = stretched(26.0, 0.55, 8.0, 12.0, 0.70)

    # Sharpen the furrows into channels with steep sides.
    cut = tree.nodes.new('ShaderNodeValToRGB')
    cut.color_ramp.elements[0].position = 0.38
    cut.color_ramp.elements[1].position = 0.60
    tree.links.new(furrow, cut.inputs['Fac'])

    def blend(a, factor, operation='ADD'):
        node = tree.nodes.new('ShaderNodeMath')
        node.operation = operation
        node.inputs[1].default_value = factor
        tree.links.new(a, node.inputs[0])
        return node

    scaled_plates = blend(plates, 0.42, 'MULTIPLY')
    scaled_fibre = blend(fibre, 0.17, 'MULTIPLY')
    scaled_cut = blend(cut.outputs['Color'], 0.70, 'MULTIPLY')

    sum_one = tree.nodes.new('ShaderNodeMath')
    sum_one.operation = 'ADD'
    tree.links.new(scaled_cut.outputs['Value'], sum_one.inputs[0])
    tree.links.new(scaled_plates.outputs['Value'], sum_one.inputs[1])
    height = tree.nodes.new('ShaderNodeMath')
    height.operation = 'ADD'
    tree.links.new(sum_one.outputs['Value'], height.inputs[0])
    tree.links.new(scaled_fibre.outputs['Value'], height.inputs[1])

    bump = tree.nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 1.0
    bump.inputs['Distance'].default_value = 0.055
    tree.links.new(height.outputs['Value'], bump.inputs['Height'])
    tree.links.new(bump.outputs['Normal'], principled.inputs['Normal'])

    # Colour follows the same height field: crevices dark, ribs warm.
    tone = tree.nodes.new('ShaderNodeMix')
    tone.data_type = 'RGBA'
    tone.inputs['A'].default_value = (*crevice, 1.0)
    tone.inputs['B'].default_value = (*rib, 1.0)
    shape = tree.nodes.new('ShaderNodeMapRange')
    shape.inputs['From Min'].default_value = 0.25
    shape.inputs['From Max'].default_value = 1.05
    shape.clamp = True
    tree.links.new(height.outputs['Value'], shape.inputs['Value'])
    tree.links.new(shape.outputs['Result'], tone.inputs['Factor'])
    tree.links.new(tone.outputs['Result'], principled.inputs['Base Color'])

    # Rougher in the crevices, where the fibre is loose and shaded.
    rough = tree.nodes.new('ShaderNodeMapRange')
    rough.inputs['From Min'].default_value = 0.0
    rough.inputs['From Max'].default_value = 1.2
    rough.inputs['To Min'].default_value = 0.99
    rough.inputs['To Max'].default_value = 0.82
    rough.clamp = True
    tree.links.new(height.outputs['Value'], rough.inputs['Value'])
    tree.links.new(rough.outputs['Result'], principled.inputs['Roughness'])
    return material


def foliage(name, color, translucency=0.55):
    """Leaves that light passes through, not just bounces off."""
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    output = tree.nodes.new('ShaderNodeOutputMaterial')
    diffuse = tree.nodes.new('ShaderNodeBsdfDiffuse')
    diffuse.inputs['Color'].default_value = (*color, 1.0)
    through = tree.nodes.new('ShaderNodeBsdfTranslucent')
    # Light coming through a leaf has been filtered by it, so it arrives
    # yellower and more saturated than light bouncing off the face.
    through.inputs['Color'].default_value = (
        min(color[0] * 1.9, 1.0), min(color[1] * 1.5, 1.0),
        color[2] * 0.7, 1.0,
    )
    mix = tree.nodes.new('ShaderNodeMixShader')
    mix.inputs['Fac'].default_value = translucency
    tree.links.new(diffuse.outputs['BSDF'], mix.inputs[1])
    tree.links.new(through.outputs['BSDF'], mix.inputs[2])
    tree.links.new(mix.outputs['Shader'], output.inputs['Surface'])
    return material


red_bark = bark('redwood-bark', (0.0180, 0.0062, 0.0036),
                (0.1550, 0.0640, 0.0370))
grey_bark = bark('fir-bark', (0.0060, 0.0054, 0.0050),
                 (0.0420, 0.0370, 0.0320), scale=2.6)
needles = w.matte('needles', color=(0.019, 0.030, 0.016),
                  variation=(0.030, 0.042, 0.020), variation_scale=0.08,
                  roughness=0.9)
undergrowth = foliage('undergrowth', (0.085, 0.190, 0.040))
litter = w.matte('litter', color=(0.0160, 0.0135, 0.0105),
                 variation=(0.0300, 0.0245, 0.0150), variation_scale=0.5,
                 roughness=0.97, bump=0.05, bump_scale=6.0,
                 bump_strength=0.6)

# Ground. Nearly flat: a redwood grove floor is duff and deadfall, and
# any real landform would fight the verticals.
ground_x, ground_y = w.ground_grid(CAMERA, TARGET, near=0.7, far=1600.0,
                                   rows=520, cols=700, fov=58.0, bias=2.6)
import terrain  # noqa: E402  (after the path insert above)
floor = (terrain.fbm(ground_x / 14.0, ground_y / 14.0, seed=SEED, octaves=5)
         * 0.75
         + terrain.fbm(ground_x / 1.6, ground_y / 1.6, seed=SEED + 5,
                       octaves=4) * 0.09)
w.heightfield('floor', floor, coords=(ground_x, ground_y), material=litter)


def ground_at(px, py):
    return float(
        terrain.fbm(np.array([px / 14.0]), np.array([py / 14.0]),
                    seed=SEED, octaves=5)[0] * 0.75
        + terrain.fbm(np.array([px / 1.6]), np.array([py / 1.6]),
                      seed=SEED + 5, octaves=4)[0] * 0.09
    )


# The big trees. Placed by hand — five trunks are the composition, and
# a random scatter would not reliably leave the gap on the right that
# the light comes through.
BIG = (
    (8.6, 10.0, 2.60, 62.0),
    (-8.1, 12.0, 2.40, 58.0),
    (5.4, 23.0, 2.20, 60.0),
    (-7.0, 30.0, 1.95, 55.0),
    (13.5, 36.0, 2.30, 57.0),
    (-15.0, 48.0, 2.05, 54.0),
)
for n, (tx, ty, radius, tall) in enumerate(BIG):
    mesh = w.trunk('redwood.%d' % n, height=tall, radius=radius,
                   seed=SEED + n * 13, material=red_bark)
    obj = bpy.data.objects.new('redwood.%d' % n, mesh)
    obj.location = (tx, ty, ground_at(tx, ty) - 0.45)
    obj.rotation_euler = (0.0, 0.0, float(rng.random() * math.tau))
    bpy.context.collection.objects.link(obj)

# The trees behind. These were a scatter of bare trunks and a separate
# scatter of crowns, which meant the foliage never landed on the same
# spot as the wood and the middle distance read as a stand of poles with
# some branches floating about among them. One object per tree fixes it.
#
# `bare` is high because this is mature forest: the lower branches of a
# tree in a closed stand die off from lack of light, so the first third
# or more of the trunk is clear, and seeing that clear length is most of
# what tells you the canopy is a long way up.
backdrop = [
    # Narrow. A forest conifer competing for light grows as a spire,
    # not as the broad open-grown christmas tree the default ratio
    # gives you — and a broad crown on a long bare trunk reads as a
    # palm, which is the one thing a redwood grove must not look like.
    w.conifer('backdrop.%d' % n, height=30.0 + n * 7.0, whorls=104,
              slenderness=0.072, bare=0.20 + n * 0.03,
              seed=SEED + 400 + n * 11, material=needles)
    for n in range(5)
]
backdrop_bark = [
    w.trunk('backdrop-bole.%d' % n, height=31.0 + n * 7.0,
            radius=0.28 + n * 0.08, seed=SEED + 600 + n * 5,
            material=grey_bark, flare=0.16, rows=30, sides=36)
    for n in range(5)
]
# Out to three hundred metres. Short of that the ground plane runs out
# from under the canopy and a strip of bare sky shows between the
# trunks at eye level, which no closed forest ever does.
for _ in range(420):
    depth = float(20.0 + 300.0 * rng.random() ** 0.58)
    across = float(rng.uniform(-1.0, 1.0) * (7.0 + depth * 0.72))
    if abs(across) < 2.2 and depth < 34.0:
        continue
    pick = int(rng.integers(0, len(backdrop)))
    spot = (across, depth, ground_at(across, depth) - 0.35)
    turn = float(rng.random() * math.tau)
    size = float(rng.uniform(0.82, 1.45))
    for mesh in (backdrop[pick], backdrop_bark[pick]):
        obj = bpy.data.objects.new('backdrop', mesh)
        obj.location = spot
        obj.rotation_euler = (0.0, 0.0, turn)
        obj.scale = (size,) * 3
        bpy.context.collection.objects.link(obj)

# Understory, thickest where the light lands.
bushes = [
    w.leafy('bush.%d' % n, leaves=190, spread=0.42 + n * 0.18,
            height=0.5 + n * 0.26, leaf=0.030 + n * 0.007,
            seed=SEED + 500 + n, material=undergrowth)
    for n in range(4)
]
for _ in range(1700):
    depth = float(2.2 + 52.0 * rng.random() ** 0.66)
    across = float(rng.uniform(-1.0, 1.0) * (4.0 + depth * 0.80))
    mesh = bushes[int(rng.integers(0, len(bushes)))]
    obj = bpy.data.objects.new('bush', mesh)
    obj.location = (across, depth, ground_at(across, depth) - 0.12)
    obj.rotation_euler = (0.0, 0.0, float(rng.random() * math.tau))
    obj.scale = (float(rng.uniform(0.55, 1.5)),) * 3
    bpy.context.collection.objects.link(obj)

w.look(exposure=-0.3, warmth=5500, tint=0.5)
w.render(NAME)
