"""Scaffolding every BitUI wallpaper scene is built on.

The scenes themselves should read like a description of a photograph: where
the camera is, where the sun is, what the air is doing. Everything that is
merely Blender bookkeeping lives here.

Two conventions hold throughout:

  * **One unit is one metre.** Distances are real, so haze density and
    depth of field can be real numbers rather than things fiddled until
    they look right.
  * **Size comes from the environment, not the scene.** `WALL_W`, `WALL_H`
    and `WALL_SAMPLES` let the same script produce a fast proof and a
    finished render, so what you approve is what you get.

The light is physical and the tone curve is AgX. Between them they are
most of the reason these do not look synthetic: a real sky model puts the
right colours in the right places without anybody choosing them, and AgX
rolls the bright end off the way film does instead of clipping sunsets to
flat magenta.
"""

import math
import os
import sys

import bpy
import numpy as np
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

TAU = math.tau


# ---------------------------------------------------------------- setup ---

def start(samples=None):
    """Empty the file and set Cycles up on the GPU."""
    bpy.ops.wm.read_factory_settings(use_empty=True)

    scene = bpy.context.scene
    scene.render.engine = 'CYCLES'

    prefs = bpy.context.preferences.addons['cycles'].preferences
    for kind in ('OPTIX', 'CUDA', 'HIP', 'ONEAPI', 'METAL'):
        try:
            prefs.compute_device_type = kind
        except TypeError:
            continue
        prefs.get_devices()
        if any(d.type == kind for d in prefs.devices):
            for device in prefs.devices:
                device.use = device.type == kind
            scene.cycles.device = 'GPU'
            break
    else:
        # No accelerator we recognise. Rendering on the processor is slow
        # but correct, and a wrong-looking picture is worse than a slow one.
        scene.cycles.device = 'CPU'

    cycles = scene.cycles
    cycles.samples = int(os.environ.get('WALL_SAMPLES', samples or 128))
    cycles.use_adaptive_sampling = True
    # Stop early wherever the picture has already converged. Together
    # with the denoiser this is why the scenes ask for tens of samples
    # and not hundreds: past a certain point the extra samples are being
    # spent on noise the denoiser was going to remove anyway, and at
    # 8K there are sixteen times as many neighbouring pixels for it to
    # work from as there were in the preview.
    cycles.adaptive_threshold = 0.015
    cycles.use_denoising = True
    cycles.denoiser = 'OPENIMAGEDENOISE'
    cycles.max_bounces = 8
    cycles.diffuse_bounces = 4
    cycles.glossy_bounces = 4
    cycles.transmission_bounces = 4
    cycles.volume_bounces = 2
    # Volumes are where the time goes. Stepping coarsely through haze is
    # invisible at these densities and roughly halves the render.
    cycles.volume_step_rate = 4.0
    cycles.volume_max_steps = 256
    cycles.use_fast_gi = True

    render = scene.render
    render.resolution_x = int(os.environ.get('WALL_W', 1920))
    render.resolution_y = int(os.environ.get('WALL_H', 1080))
    render.resolution_percentage = 100
    render.image_settings.file_format = 'PNG'
    render.image_settings.color_depth = '16'
    render.image_settings.compression = 15
    # A soft reconstruction filter. The 1.5px default crawls with sampling
    # noise on gradients; a slightly wider one settles faster and reads as
    # a lens rather than a renderer.
    render.filter_size = 1.8

    return scene


def look(exposure=0.0, warmth=None, tint=0.0, contrast=None,
         transform='AgX'):
    """Grade the whole frame the way a photographer would, not a shader.

    `warmth` is a white-balance temperature in kelvin. Setting it rather
    than tinting the lights keeps the physical sky honest and puts the
    colour decision in one place.

    `transform` is AgX for anything meant to look photographed. Pass
    'Standard' for flat graphic work, where the point is that a colour
    chosen by hand comes out of the render as the colour chosen by hand;
    AgX would desaturate it on the way past, which is exactly what you
    want from a photograph and exactly what you do not want from a
    poster.
    """
    view = bpy.context.scene.view_settings
    try:
        view.view_transform = transform
    except TypeError:
        pass
    view.exposure = exposure
    if warmth is not None:
        try:
            view.use_white_balance = True
            view.white_balance_temperature = warmth
            view.white_balance_tint = tint
        except (AttributeError, TypeError):
            pass
    if contrast is not None:
        try:
            view.look = contrast
        except TypeError:
            pass


# --------------------------------------------------------------- camera ---

def camera(at, toward, lens=50.0, shift_y=0.0, fstop=None, focus=None,
           roll=0.0):
    """Place a camera and point it at something.

    A small `roll` is worth having. A horizon at dead level across 8000
    pixels looks surveyed; a fifth of a degree off looks hand-held.
    """
    data = bpy.data.cameras.new('camera')
    data.lens = lens
    data.shift_y = shift_y
    data.clip_start = 0.1
    data.clip_end = 100000.0
    if fstop is not None:
        data.dof.use_dof = True
        data.dof.aperture_fstop = fstop
        data.dof.focus_distance = (
            focus if focus is not None
            else (Vector(toward) - Vector(at)).length
        )

    obj = bpy.data.objects.new('camera', data)
    obj.location = at
    direction = Vector(toward) - Vector(at)
    rotation = direction.to_track_quat('-Z', 'Y').to_euler()
    rotation.rotate_axis('Z', 0.0)
    obj.rotation_euler = rotation
    obj.rotation_euler.rotate_axis('Y', math.radians(roll))

    bpy.context.collection.objects.link(obj)
    bpy.context.scene.camera = obj
    return obj


# ------------------------------------------------------------------ sky ---

def sky(elevation, rotation=0.0, air=1.0, aerosol=1.0, ozone=1.0,
        strength=1.0, disc=True, sun_size=0.545, altitude=200.0):
    """A physically scattered sky. Elevation and rotation are in degrees.

    Negative elevations are the useful ones here: the sun below the horizon
    is where twilight comes from, and no gradient anyone paints by hand
    gets the band of ozone blue above the ember as nearly right.

    `aerosol` is haze and dust — it widens and reddens the glow near the
    sun. `ozone` deepens the blue high up, and is what stops a dusk sky
    from going muddy grey-brown.
    """
    world = bpy.data.worlds.new('sky')
    bpy.context.scene.world = world
    world.use_nodes = True
    tree = world.node_tree
    tree.nodes.clear()

    texture = tree.nodes.new('ShaderNodeTexSky')
    try:
        texture.sky_type = 'MULTIPLE_SCATTERING'
    except TypeError:
        texture.sky_type = 'SINGLE_SCATTERING'
    texture.sun_elevation = math.radians(elevation)
    texture.sun_rotation = math.radians(rotation)
    texture.altitude = altitude
    texture.air_density = air
    texture.aerosol_density = aerosol
    texture.ozone_density = ozone
    texture.sun_disc = disc
    texture.sun_size = math.radians(sun_size)

    background = tree.nodes.new('ShaderNodeBackground')
    background.inputs['Strength'].default_value = strength
    output = tree.nodes.new('ShaderNodeOutputWorld')
    tree.links.new(texture.outputs['Color'], background.inputs['Color'])
    tree.links.new(background.outputs['Background'], output.inputs['Surface'])
    return world, tree, output


def _sky_height(tree):
    """A 0-at-the-horizon, +1-at-the-zenith value for world shaders.

    Worth its own function because the obvious way is wrong. The
    Geometry node's `Incoming` points from the shading point back
    towards the camera, so for a ray heading up into the sky its Z
    component is *negative* — wire it straight into a ramp and every
    gradient comes out upside down, with the ground colour overhead.
    Nothing about the render says that is what happened; it just looks
    like a badly chosen palette.
    """
    geometry = tree.nodes.new('ShaderNodeNewGeometry')
    separate = tree.nodes.new('ShaderNodeSeparateXYZ')
    flip = tree.nodes.new('ShaderNodeMath')
    flip.operation = 'MULTIPLY'
    flip.inputs[1].default_value = -1.0
    tree.links.new(geometry.outputs['Incoming'], separate.inputs['Vector'])
    tree.links.new(separate.outputs['Z'], flip.inputs[0])
    return flip.outputs['Value']


def flat_sky(top, bottom, strength=1.0, horizon=0.5, softness=0.35):
    """An overcast dome, for the days the sun model has nothing to say.

    Fog and rain flatten a sky to a vertical ramp. This is that ramp, with
    the transition placed and softened by hand.
    """
    world = bpy.data.worlds.new('overcast')
    bpy.context.scene.world = world
    world.use_nodes = True
    tree = world.node_tree
    tree.nodes.clear()

    height = _sky_height(tree)
    remap = tree.nodes.new('ShaderNodeMapRange')
    remap.inputs['From Min'].default_value = horizon - softness
    remap.inputs['From Max'].default_value = horizon + softness
    ramp = tree.nodes.new('ShaderNodeValToRGB')
    ramp.color_ramp.elements[0].color = (*bottom, 1.0)
    ramp.color_ramp.elements[1].color = (*top, 1.0)
    background = tree.nodes.new('ShaderNodeBackground')
    background.inputs['Strength'].default_value = strength
    output = tree.nodes.new('ShaderNodeOutputWorld')

    tree.links.new(height, remap.inputs['Value'])
    tree.links.new(remap.outputs['Result'], ramp.inputs['Fac'])
    tree.links.new(ramp.outputs['Color'], background.inputs['Color'])
    tree.links.new(background.outputs['Background'], output.inputs['Surface'])
    return world, tree, output


def banded_sky(stops, strength=1.0):
    """A sky built from a vertical ramp of colours given by hand.

    `stops` is a list of (height, colour), where height runs from -1 at
    straight down through 0 at the horizon to 1 at the zenith.

    The physical sky model is better at every sky it can do, but it can
    only do clear ones. Under a solid overcast there is no sun position
    that produces the thing you actually see — a dark lid, and a narrow
    bright gap underneath it where the cloud base ends and the clear air
    at the horizon shows through. That gap is the whole subject of a
    storm-light picture, and here it is simply placed.
    """
    world = bpy.data.worlds.new('banded')
    bpy.context.scene.world = world
    world.use_nodes = True
    tree = world.node_tree
    tree.nodes.clear()

    sky_up = _sky_height(tree)
    remap = tree.nodes.new('ShaderNodeMapRange')
    remap.inputs['From Min'].default_value = -1.0
    remap.inputs['From Max'].default_value = 1.0

    ramp = tree.nodes.new('ShaderNodeValToRGB')
    elements = ramp.color_ramp.elements
    while len(elements) > 1:
        elements.remove(elements[-1])
    for index, (height, color) in enumerate(sorted(stops)):
        position = (height + 1.0) / 2.0
        element = elements[0] if index == 0 else elements.new(position)
        element.position = position
        element.color = (*color, 1.0)

    background = tree.nodes.new('ShaderNodeBackground')
    background.inputs['Strength'].default_value = strength
    output = tree.nodes.new('ShaderNodeOutputWorld')

    tree.links.new(sky_up, remap.inputs['Value'])
    tree.links.new(remap.outputs['Result'], ramp.inputs['Fac'])
    tree.links.new(ramp.outputs['Color'], background.inputs['Color'])
    tree.links.new(background.outputs['Background'], output.inputs['Surface'])
    return world, tree, output


def conifer(name, height=18.0, radius=None, whorls=72, seed=0,
            material=None, bare=0.12, slenderness=0.13):
    """One spruce, built out of branches rather than out of cones.

    A stack of cones is the obvious way to do this and it is the reason
    procedural forests look like cardboard: a cone has a straight
    silhouette, and no amount of stacking or jittering hides that the
    edge of the tree is a series of straight lines. A real spruce has no
    continuous edge at all. It has a trunk, a leader spike at the top,
    and thirty-odd whorls of separate branches, each one drooping under
    its own weight and each one ending in a point — so the outline is
    made of hundreds of small spikes with gaps between them, and light
    comes through it.

    This builds that: every branch is its own tapered frond, angled down
    more the longer it is, with the whorls spaced unevenly up a trunk
    that is bare for the bottom sixth. It is still cheap — a couple of
    thousand triangles — and in fog, where only the silhouette survives,
    it is the difference between a tree and a bollard.
    """
    rng = np.random.default_rng(seed)
    # A spruce is roughly eight times as tall as its crown is wide at the
    # skirt. Getting this ratio wrong is what makes procedural conifers
    # read as weeds when it is too small and as cypresses when it is too
    # large, and it is far narrower than it feels like it should be.
    radius = radius if radius is not None else height * slenderness
    verts, faces = [], []

    def add_frond(base, direction, length, droop, width):
        """One branch: a long thin triangle that sags towards its tip."""
        bx, by, bz = base
        dx, dy = direction
        tip = (bx + dx * length,
               by + dy * length,
               bz - droop * length)
        # The two shoulders sit either side of the branch axis and a
        # little above the tip, which is what gives each one a point.
        side_x, side_y = -dy * width, dx * width
        mid = (bx + dx * length * 0.30, by + dy * length * 0.30,
               bz + length * 0.010)
        index = len(verts)
        verts.extend([
            (mid[0] + side_x, mid[1] + side_y, mid[2]),
            (mid[0] - side_x, mid[1] - side_y, mid[2]),
            tip,
            (bx, by, bz),
        ])
        faces.append((index, index + 1, index + 2))
        faces.append((index + 3, index, index + 2))
        faces.append((index + 3, index + 2, index + 1))

    # Trunk: a slim tapered column. Visible between the lower branches.
    trunk_sides = 7
    trunk_r = radius * 0.055
    base = len(verts)
    for z_fraction, taper in ((0.0, 1.0), (0.55, 0.52), (1.0, 0.10)):
        for side in range(trunk_sides):
            angle = TAU * side / trunk_sides
            verts.append((math.cos(angle) * trunk_r * taper,
                          math.sin(angle) * trunk_r * taper,
                          height * z_fraction))
    for ring in range(2):
        lower = base + ring * trunk_sides
        upper = lower + trunk_sides
        for side in range(trunk_sides):
            nxt = (side + 1) % trunk_sides
            faces.append((lower + side, lower + nxt, upper + nxt, upper + side))

    # A slight lean, carried all the way up. Nothing grows plumb.
    lean_x, lean_y = rng.normal(0.0, 0.012, 2)

    for whorl in range(whorls):
        # Uneven spacing: a tree puts on a different amount each year.
        t = (whorl + rng.uniform(-0.35, 0.35)) / whorls
        t = min(max(t, 0.0), 1.0)
        z = height * (bare + (0.995 - bare) * t)

        # Branches are longest near the bottom and shrink to nothing at
        # the leader, but not linearly — the widest point of a spruce is
        # a little way up from the ground.
        taper = (1.0 - t) ** 0.78 * min(1.0, (t + 0.08) * 6.0)
        length = radius * taper * rng.uniform(0.72, 1.18)
        if length < radius * 0.04:
            continue

        count = max(4, int(round(rng.uniform(10.0, 17.0) * (0.35 + taper))))
        twist = rng.random() * TAU
        for branch in range(count):
            angle = twist + TAU * branch / count + rng.normal(0.0, 0.28)
            this = length * rng.uniform(0.62, 1.0)
            add_frond(
                (lean_x * z, lean_y * z, z),
                (math.cos(angle), math.sin(angle)),
                this,
                # Long low branches sag hard; short high ones stay up.
                droop=rng.uniform(0.16, 0.46) * (0.35 + taper),
                width=max(this * 0.19, radius * 0.015),
            )

    # The leader: the bare spike at the very top, which is most of what
    # tells a spruce apart from a fir at a distance.
    spike = height * rng.uniform(0.035, 0.065)
    index = len(verts)
    verts.extend([
        (lean_x * height - radius * 0.055, lean_y * height, height),
        (lean_x * height + radius * 0.055, lean_y * height, height),
        (lean_x * (height + spike), lean_y * (height + spike), height + spike),
    ])
    faces.append((index, index + 1, index + 2))

    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    mesh.validate(verbose=False)
    if material is not None:
        mesh.materials.append(material)
    return mesh


def flat(name, color):
    """A shadeless colour. For graphic work, where a silhouette is meant
    to be one flat tone no matter what the light in the scene is doing."""
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    emission = tree.nodes.new('ShaderNodeEmission')
    emission.inputs['Color'].default_value = (*color, 1.0)
    emission.inputs['Strength'].default_value = 1.0
    output = tree.nodes.new('ShaderNodeOutputMaterial')
    tree.links.new(emission.outputs['Emission'], output.inputs['Surface'])
    return material


def srgb(hex_color):
    """'#f0944a' to the linear triple Blender wants.

    Palettes get written down in hex because that is how anyone talks
    about colour; Blender works in linear light. Converting here means
    the numbers in a scene file are the numbers you would type into a
    colour picker, and are legible as a palette six months later.
    """
    text = hex_color.lstrip('#')
    channels = [int(text[i:i + 2], 16) / 255.0 for i in (0, 2, 4)]
    return tuple(
        c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
        for c in channels
    )


def trunk(name, height=58.0, radius=2.6, seed=0, material=None,
          flare=0.34, rows=70, sides=96):
    """A big conifer bole — a sequoia or a fir, depending on the radius.

    Three things have to be right or it reads as a drainpipe. It has to
    *flute*: the bark of a big redwood runs in deep vertical ribs and
    hollows, so the silhouette of the trunk is a soft scallop rather
    than a circle, and the raking light catches each rib separately.
    It has to *flare*: these trees spread out into a buttress at the
    base instead of meeting the ground at a right angle. And it has to
    *wander*, because no trunk is a straight extrusion — the centre
    drifts a little all the way up.

    The flutes are built from a few cosines in the angle, which wrap
    around the trunk exactly and so leave no seam, with their phases
    drifting slowly with height so the ribs are not perfectly parallel.
    """
    rng = np.random.default_rng(seed)

    z = np.linspace(0.0, height, rows)
    angle = np.linspace(0.0, TAU, sides, endpoint=False)
    grid_z, grid_a = np.meshgrid(z, angle, indexing='ij')

    t = grid_z / height
    # Taper up the trunk, plus a buttress that only bites near the ground.
    taper = (1.0 - 0.42 * t) + flare * np.exp(-t * 26.0)

    ribs = np.zeros_like(grid_a)
    for harmonic, amplitude in ((7, 0.055), (13, 0.034), (23, 0.019),
                                (41, 0.010)):
        phase = rng.random() * TAU
        # The phase creeps with height, so the ribs lean and braid
        # instead of running dead straight up the trunk.
        drift = np.sin(t * rng.uniform(1.5, 4.0) + rng.random() * TAU) * 0.7
        ribs += amplitude * np.cos(harmonic * grid_a + phase + drift)

    lean_x, lean_y = rng.normal(0.0, 0.004, 2)
    wander_x = np.sin(t * rng.uniform(2.0, 4.5) + rng.random() * TAU)
    wander_y = np.cos(t * rng.uniform(2.0, 4.5) + rng.random() * TAU)

    r = radius * taper * (1.0 + ribs)
    x = r * np.cos(grid_a) + lean_x * grid_z + wander_x * radius * 0.08
    y = r * np.sin(grid_a) + lean_y * grid_z + wander_y * radius * 0.08

    verts = np.empty((rows * sides, 3), dtype=np.float32)
    verts[:, 0] = x.ravel()
    verts[:, 1] = y.ravel()
    verts[:, 2] = grid_z.ravel()

    index = np.arange(rows * sides, dtype=np.int32).reshape(rows, sides)
    right = np.roll(index, -1, axis=1)
    quads = np.stack([index[:-1], right[:-1], right[1:], index[1:]],
                     axis=-1).reshape(-1, 4)

    mesh = bpy.data.meshes.new(name)
    mesh.vertices.add(rows * sides)
    mesh.vertices.foreach_set('co', verts.ravel())
    mesh.loops.add(quads.size)
    mesh.loops.foreach_set('vertex_index', quads.ravel())
    mesh.polygons.add(len(quads))
    mesh.polygons.foreach_set(
        'loop_start', np.arange(len(quads), dtype=np.int32) * 4)
    mesh.polygons.foreach_set(
        'loop_total', np.full(len(quads), 4, dtype=np.int32))
    mesh.update()
    mesh.validate(verbose=False)
    mesh.shade_smooth()
    if material is not None:
        mesh.materials.append(material)
    return mesh


def leafy(name, leaves=70, spread=0.55, height=0.75, leaf=0.075, seed=0,
          material=None):
    """A clump of understory, as a loose ball of little flat leaves.

    Backlit undergrowth is most of what gives a forest floor its colour,
    and it only works if the leaves are separate surfaces at all angles:
    some face the sun and go bright, some are edge-on and vanish, and
    the ones in between glow where the light comes through them. A
    single green blob gets none of that.
    """
    rng = np.random.default_rng(seed)
    verts, faces = [], []

    for _ in range(leaves):
        # Sprayed through the volume of the clump, thicker at the top
        # where the light is.
        direction = rng.normal(0.0, 1.0, 3)
        direction[2] = abs(direction[2]) * 0.8
        norm = np.linalg.norm(direction) or 1.0
        direction = direction / norm
        reach = rng.random() ** 0.55
        centre = np.array([
            direction[0] * spread * reach,
            direction[1] * spread * reach,
            height * (0.18 + 0.82 * reach * abs(direction[2]) ** 0.4),
        ])

        # A leaf is a quad with an arbitrary orientation; two random
        # perpendicular axes are enough to get one.
        axis_a = rng.normal(0.0, 1.0, 3)
        axis_a /= np.linalg.norm(axis_a) or 1.0
        axis_b = np.cross(axis_a, rng.normal(0.0, 1.0, 3))
        axis_b /= np.linalg.norm(axis_b) or 1.0
        size = leaf * rng.uniform(0.55, 1.5)

        base = len(verts)
        for ux, uy in ((-0.5, -0.35), (0.5, -0.35), (0.6, 0.45), (-0.4, 0.5)):
            point = centre + axis_a * ux * size + axis_b * uy * size
            verts.append(tuple(float(v) for v in point))
        faces.append((base, base + 1, base + 2, base + 3))

    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    mesh.validate(verbose=False)
    if material is not None:
        mesh.materials.append(material)
    return mesh


def boulder(name, radius=1.0, seed=0, roughness=0.42, squash=0.62,
            subdivisions=4, material=None):
    """A rock, as a sphere pushed about by noise in three dimensions.

    The noise has to be sampled on the vertex's own direction rather
    than on anything flat, or the displacement seams where the texture
    wraps. Two scales do the job: a coarse one that decides the overall
    lumpy shape, and a finer one for the facets that catch a low sun.
    `squash` flattens it, because a rock that has been sitting
    somewhere is wider than it is tall.
    """
    from mathutils import noise as mnoise

    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=subdivisions,
                                          radius=radius)
    obj = bpy.context.active_object
    obj.name = name
    mesh = obj.data

    offset = np.random.default_rng(seed).uniform(-100.0, 100.0, 3)
    for vertex in mesh.vertices:
        point = vertex.co.normalized()
        sample = (point.x * 1.5 + offset[0],
                  point.y * 1.5 + offset[1],
                  point.z * 1.5 + offset[2])
        lumps = mnoise.fractal(sample, 0.55, 2.1, 4)
        facets = mnoise.fractal(
            (sample[0] * 4.2, sample[1] * 4.2, sample[2] * 4.2),
            0.5, 2.0, 3,
        )
        scale = 1.0 + roughness * lumps + roughness * 0.22 * facets
        vertex.co = point * radius * scale

    obj.scale = (1.0, 1.0, squash)
    mesh.shade_smooth()
    if material is not None:
        mesh.materials.append(material)
    return obj


def scatter(mesh, places, *, collection=None, name='tree'):
    """Put one mesh down in many places, sharing a single datablock.

    Six hundred trees that each own their geometry is six hundred copies
    of it in memory; six hundred objects pointing at three meshes is
    three. Cycles instances the rest.
    """
    objects = []
    target = collection or bpy.context.collection
    for index, (location, rotation, scale) in enumerate(places):
        obj = bpy.data.objects.new('%s.%03d' % (name, index), mesh)
        obj.location = location
        obj.rotation_euler = (0.0, 0.0, rotation)
        obj.scale = (scale, scale, scale)
        target.objects.link(obj)
        objects.append(obj)
    return objects


def stars(tree, output, density=0.0006, brightness=12.0, scale=900.0):
    """A sparse, dim scatter of stars added to an existing sky.

    Stars are the easiest thing in a night scene to overdo. A long
    exposure shows a great many, but a wallpaper that shows a great many
    looks like a poster of space. These are few and faint, and most of
    them sit below the point where you would call them stars — which is
    what makes the handful you do see look like a photograph.
    """
    voronoi = tree.nodes.new('ShaderNodeTexVoronoi')
    voronoi.feature = 'F1'
    voronoi.inputs['Scale'].default_value = scale
    threshold = tree.nodes.new('ShaderNodeMapRange')
    threshold.inputs['From Min'].default_value = 0.0
    threshold.inputs['From Max'].default_value = density
    threshold.inputs['To Min'].default_value = brightness
    threshold.inputs['To Max'].default_value = 0.0
    threshold.clamp = True

    # Only above the horizon, and fading out near it the way real
    # atmosphere extinguishes low stars.
    height = _sky_height(tree)
    horizon_fade = tree.nodes.new('ShaderNodeMapRange')
    horizon_fade.inputs['From Min'].default_value = 0.02
    horizon_fade.inputs['From Max'].default_value = 0.35
    horizon_fade.clamp = True

    gate = tree.nodes.new('ShaderNodeMath')
    gate.operation = 'MULTIPLY'
    add = tree.nodes.new('ShaderNodeAddShader')
    emission = tree.nodes.new('ShaderNodeEmission')
    emission.inputs['Color'].default_value = (0.82, 0.86, 1.0, 1.0)

    tree.links.new(voronoi.outputs['Distance'], threshold.inputs['Value'])
    tree.links.new(height, horizon_fade.inputs['Value'])
    tree.links.new(threshold.outputs['Result'], gate.inputs[0])
    tree.links.new(horizon_fade.outputs['Result'], gate.inputs[1])
    tree.links.new(gate.outputs['Value'], emission.inputs['Strength'])

    existing = output.inputs['Surface'].links[0].from_socket
    tree.links.new(existing, add.inputs[0])
    tree.links.new(emission.outputs['Emission'], add.inputs[1])
    tree.links.new(add.outputs['Shader'], output.inputs['Surface'])


def sun(elevation, rotation=0.0, energy=3.0, color=(1.0, 0.95, 0.9),
        angle=0.53):
    """A sun lamp, placed by the same angles as the sky.

    The sky model lights the scene on its own, but a lamp gives clean
    shadows for far less noise. Keep the two pointing the same way or the
    picture quietly stops making sense.
    """
    data = bpy.data.lights.new('sun', 'SUN')
    data.energy = energy
    data.color = color
    data.angle = math.radians(angle)
    obj = bpy.data.objects.new('sun', data)
    # The lamp has to agree with the sky's sun to within a degree, and the
    # two use different conventions. Tilting by (90 - elevation) about X
    # aims the lamp's -Z axis along +Y, so the light arrives from -Y; the
    # sky instead puts its sun at +Y when its rotation is zero. Turning by
    # (180 - rotation) rather than the rotation itself reconciles them.
    # The two happen to coincide at 45 degrees, which is a good way to
    # convince yourself a wrong formula is right.
    obj.rotation_euler = (
        math.radians(90.0 - elevation), 0.0, math.radians(180.0 - rotation),
    )
    bpy.context.collection.objects.link(obj)
    return obj


# ------------------------------------------------------------------ air ---

def haze(density=0.0002, color=(0.55, 0.62, 0.75), anisotropy=0.4,
         centre=(0.0, 0.0, 0.0), radius=80000.0, bottom=-3000.0,
         top=2200.0):
    """Fill the scene with air that scatters light.

    This is the single most valuable thing in the file. Aerial perspective
    is how an eye reads distance, and it is what turns a row of modelled
    hills into a range that recedes for miles. Forward scattering
    (`anisotropy` above zero) is what real haze does, and it is why the
    air near the sun glows and the air away from it does not.

    It has to be a *box*, not Cycles' world volume. A world volume has no
    far side, so every ray that sets off for the sky keeps accumulating
    extinction and never arrives: the sky renders black and the mistake
    looks like a lighting problem rather than a geometric one. A closed
    box with the camera inside has a top for the light to come through.

    `top` matters more than it looks, and wants to be low — a kilometre or
    two, not the height of the sky. Haze is a boundary-layer thing: it
    sits in the bottom of the atmosphere and the clear air is above it.
    Keeping the box shallow reproduces that, and the shape of the box then
    does the right thing on its own — a horizontal line of sight runs for
    miles inside it and distant hills disappear, while a line of sight
    upwards leaves it almost at once and the sky comes through unharmed.
    Build it tall instead and every ray to the sky is extinguished too:
    the sky turns the colour of the haze, and no amount of adjusting the
    sun will fix it, because the sky is no longer being seen at all.
    """
    bpy.ops.mesh.primitive_cube_add(size=1.0)
    obj = bpy.context.active_object
    obj.name = 'atmosphere'
    obj.scale = (radius * 2.0, radius * 2.0, top - bottom)
    obj.location = (centre[0], centre[1], (top + bottom) / 2.0)
    obj.display_type = 'WIRE'
    # The box is scenery for the light, not scenery for the eye: it must
    # not cast, catch or block anything in its own right.
    obj.visible_shadow = False

    material = bpy.data.materials.new('atmosphere')
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    output = tree.nodes.new('ShaderNodeOutputMaterial')
    scatter = tree.nodes.new('ShaderNodeVolumeScatter')
    scatter.inputs['Color'].default_value = (*color, 1.0)
    scatter.inputs['Density'].default_value = density
    scatter.inputs['Anisotropy'].default_value = anisotropy
    tree.links.new(scatter.outputs['Volume'], output.inputs['Volume'])
    obj.data.materials.append(material)
    return obj


def fog_bank(name, centre, size, density=0.02, color=(0.8, 0.84, 0.9),
             anisotropy=0.3, falloff=True, seed=0):
    """A slab of thicker air sitting in the scene — valley mist, ground fog.

    Real mist lies in layers with ragged edges and holes. A box of even
    density gives itself away immediately, so the density is modulated by
    noise and faded towards the top and bottom of the slab.
    """
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=centre)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = size
    obj.display_type = 'WIRE'

    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    output = tree.nodes.new('ShaderNodeOutputMaterial')
    scatter = tree.nodes.new('ShaderNodeVolumeScatter')
    scatter.inputs['Color'].default_value = (*color, 1.0)
    scatter.inputs['Anisotropy'].default_value = anisotropy

    noise = tree.nodes.new('ShaderNodeTexNoise')
    noise.inputs['Scale'].default_value = 1.6
    noise.inputs['Detail'].default_value = 6.0
    noise.inputs['Roughness'].default_value = 0.55
    mapping = tree.nodes.new('ShaderNodeMapping')
    mapping.inputs['Location'].default_value = (seed * 7.3, seed * 3.1, 0.0)
    # Stretched flat, because mist spreads sideways and not upwards.
    mapping.inputs['Scale'].default_value = (0.08, 0.08, 0.9)
    coordinate = tree.nodes.new('ShaderNodeTexCoord')

    strength = tree.nodes.new('ShaderNodeMapRange')
    strength.inputs['From Min'].default_value = 0.35
    strength.inputs['From Max'].default_value = 0.72
    strength.inputs['To Min'].default_value = 0.0
    strength.inputs['To Max'].default_value = density
    strength.clamp = True

    tree.links.new(coordinate.outputs['Object'], mapping.inputs['Vector'])
    tree.links.new(mapping.outputs['Vector'], noise.inputs['Vector'])
    tree.links.new(noise.outputs['Fac'], strength.inputs['Value'])

    if falloff:
        # Thin the slab towards its faces so it has no visible lid.
        generated = tree.nodes.new('ShaderNodeSeparateXYZ')
        tree.links.new(coordinate.outputs['Generated'], generated.inputs['Vector'])
        edge = tree.nodes.new('ShaderNodeMath')
        edge.operation = 'SUBTRACT'
        edge.inputs[0].default_value = 0.5
        absolute = tree.nodes.new('ShaderNodeMath')
        absolute.operation = 'ABSOLUTE'
        shaped = tree.nodes.new('ShaderNodeMapRange')
        shaped.inputs['From Min'].default_value = 0.0
        shaped.inputs['From Max'].default_value = 0.42
        shaped.clamp = True
        combine = tree.nodes.new('ShaderNodeMath')
        combine.operation = 'MULTIPLY'

        tree.links.new(generated.outputs['Z'], absolute.inputs[0])
        absolute.inputs[0].default_value = 0.0
        tree.links.new(generated.outputs['Z'], edge.inputs[1])
        tree.links.new(edge.outputs['Value'], absolute.inputs[0])
        tree.links.new(absolute.outputs['Value'], shaped.inputs['Value'])
        tree.links.new(strength.outputs['Result'], combine.inputs[0])
        tree.links.new(shaped.outputs['Result'], combine.inputs[1])
        tree.links.new(combine.outputs['Value'], scatter.inputs['Density'])
    else:
        tree.links.new(strength.outputs['Result'], scatter.inputs['Density'])

    tree.links.new(scatter.outputs['Volume'], output.inputs['Volume'])
    obj.data.materials.append(material)
    return obj


# ------------------------------------------------------------------ land ---

def ground_grid(camera_at, toward, *, near, far, rows, cols, fov=50.0,
                margin=1.15, bias=2.2):
    """Coordinates for a ground mesh laid out to suit one fixed camera.

    A square grid over a landscape spends nearly all its vertices where
    they cannot be seen, and still comes out coarse in the foreground. For
    a still picture there is a better shape: a fan that follows the view
    frustum, with rows packed close to the camera and spread out in the
    distance.

    The result is roughly even detail *on screen* — a metre of foreground
    rock and a mile of far ridge each get about the same number of
    vertices, which is the only measure that matters in the finished file.

    `bias` controls the packing. At 1 the rows are evenly spaced in
    distance; higher values crowd them towards the camera, which is where
    the silhouette detail has to hold up.
    """
    forward = Vector((toward[0] - camera_at[0], toward[1] - camera_at[1], 0.0))
    forward.normalize()
    right = Vector((-forward.y, forward.x, 0.0))

    t = np.linspace(0.0, 1.0, rows)
    distance = near + (far - near) * np.power(t, bias)
    spread = np.linspace(-1.0, 1.0, cols)

    half_width = distance * math.tan(math.radians(fov) / 2.0) * margin
    across = spread[None, :] * half_width[:, None]
    along = distance[:, None]

    x = camera_at[0] + forward.x * along + right.x * across
    y = camera_at[1] + forward.y * along + right.y * across
    return x, y


def stand(height_of, at, eye=1.65):
    """Where the camera goes if someone is standing on the ground there.

    Worth having as a function rather than a number. A landscape built
    from noise has no fixed ground level, so a camera placed at a height
    that looked right while the terrain was being tuned can end up buried
    inside a hill the moment the seed or the relief changes — and a
    buried camera does not look like a mistake, it looks like a strange
    washed-out sky, which is a long way to go round to find a typo.
    """
    probe = np.array([float(at[0])]), np.array([float(at[1])])
    return (float(at[0]), float(at[1]),
            float(np.atleast_1d(height_of(*probe))[0]) + eye)


def heightfield(name, height, *, width=None, depth=None,
                centre=(0.0, 0.0, 0.0), coords=None,
                relief=1.0, material=None, smooth=True):
    """Turn a numpy height array into a mesh.

    Built through `foreach_set` rather than `from_pydata`, which matters:
    a million-vertex landscape is a fifth of a second this way and the
    better part of a minute the obvious way.
    """
    rows, cols = height.shape
    if coords is not None:
        grid_x, grid_y = coords
    else:
        grid_x, grid_y = np.meshgrid(
            np.linspace(-width / 2.0, width / 2.0, cols),
            np.linspace(-depth / 2.0, depth / 2.0, rows),
        )

    verts = np.empty((rows * cols, 3), dtype=np.float32)
    verts[:, 0] = grid_x.ravel() + centre[0]
    verts[:, 1] = grid_y.ravel() + centre[1]
    verts[:, 2] = height.ravel() * relief + centre[2]

    index = np.arange(rows * cols, dtype=np.int32).reshape(rows, cols)
    quads = np.stack(
        [index[:-1, :-1], index[:-1, 1:], index[1:, 1:], index[1:, :-1]],
        axis=-1,
    ).reshape(-1, 4)

    mesh = bpy.data.meshes.new(name)
    mesh.vertices.add(rows * cols)
    mesh.vertices.foreach_set('co', verts.ravel())
    mesh.loops.add(quads.size)
    mesh.loops.foreach_set('vertex_index', quads.ravel())
    mesh.polygons.add(len(quads))
    mesh.polygons.foreach_set(
        'loop_start', (np.arange(len(quads), dtype=np.int32) * 4),
    )
    mesh.polygons.foreach_set(
        'loop_total', np.full(len(quads), 4, dtype=np.int32),
    )
    mesh.update()
    mesh.validate(verbose=False)
    if smooth:
        mesh.shade_smooth()

    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)

    # Smooth shading over a coarse mesh makes the shading normal disagree
    # with the real surface, and where a low sun grazes the slope that
    # disagreement shows up as a row of hard little steps along the edge
    # of every shadow. Cycles can push the shadow ray off the surface to
    # hide it; on landscapes lit from near the horizon it is the
    # difference between a dune and a flight of stairs.
    obj.cycles.shadow_terminator_offset = 1.0
    obj.cycles.shadow_terminator_geometry_offset = 0.5

    if material is not None:
        obj.data.materials.append(material)
    return obj


# ------------------------------------------------------------ materials ---

def matte(name, color, roughness=0.9, bump=None, bump_scale=40.0,
          bump_strength=0.08, variation=None, variation_scale=3.0):
    """A plain rough surface, optionally roughened and mottled by noise.

    `variation` is a second colour the surface drifts towards in patches.
    Ground is never one colour, and a single flat albedo across a hillside
    is a reliable tell that nothing was ever there.
    """
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    principled = tree.nodes['Principled BSDF']
    principled.inputs['Roughness'].default_value = roughness
    principled.inputs['Specular IOR Level'].default_value = 0.25

    if variation is not None:
        patches = tree.nodes.new('ShaderNodeTexNoise')
        patches.inputs['Scale'].default_value = variation_scale
        patches.inputs['Detail'].default_value = 8.0
        patches.inputs['Roughness'].default_value = 0.6
        mix = tree.nodes.new('ShaderNodeMix')
        mix.data_type = 'RGBA'
        mix.inputs['A'].default_value = (*color, 1.0)
        mix.inputs['B'].default_value = (*variation, 1.0)
        shape = tree.nodes.new('ShaderNodeMapRange')
        shape.inputs['From Min'].default_value = 0.35
        shape.inputs['From Max'].default_value = 0.68
        shape.clamp = True
        tree.links.new(patches.outputs['Fac'], shape.inputs['Value'])
        tree.links.new(shape.outputs['Result'], mix.inputs['Factor'])
        tree.links.new(mix.outputs['Result'], principled.inputs['Base Color'])
    else:
        principled.inputs['Base Color'].default_value = (*color, 1.0)

    if bump is not None:
        grain = tree.nodes.new('ShaderNodeTexNoise')
        grain.inputs['Scale'].default_value = bump_scale
        grain.inputs['Detail'].default_value = 10.0
        node = tree.nodes.new('ShaderNodeBump')
        node.inputs['Strength'].default_value = bump_strength
        node.inputs['Distance'].default_value = bump
        tree.links.new(grain.outputs['Fac'], node.inputs['Height'])
        tree.links.new(node.outputs['Normal'], principled.inputs['Normal'])

    return material


def water(name, color=(0.012, 0.018, 0.025), roughness=0.055,
          ripple_scale=2.5, ripple=0.012, detail=9.0):
    """A dark, nearly specular surface with small wind ripple.

    Wet sand and still water are the same shader with the roughness turned
    up or down. The ripple has to be fine and shallow: anything bigger
    reads as a swimming pool.
    """
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    principled = tree.nodes['Principled BSDF']
    principled.inputs['Base Color'].default_value = (*color, 1.0)
    principled.inputs['Roughness'].default_value = roughness
    principled.inputs['IOR'].default_value = 1.333

    noise = tree.nodes.new('ShaderNodeTexNoise')
    noise.inputs['Scale'].default_value = ripple_scale
    noise.inputs['Detail'].default_value = detail
    noise.inputs['Roughness'].default_value = 0.52
    mapping = tree.nodes.new('ShaderNodeMapping')
    # Squashed along the view axis, the way wind-driven ripple always is.
    mapping.inputs['Scale'].default_value = (1.0, 0.18, 1.0)
    coordinate = tree.nodes.new('ShaderNodeTexCoord')
    bump = tree.nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 1.0
    bump.inputs['Distance'].default_value = ripple

    tree.links.new(coordinate.outputs['Object'], mapping.inputs['Vector'])
    tree.links.new(mapping.outputs['Vector'], noise.inputs['Vector'])
    tree.links.new(noise.outputs['Fac'], bump.inputs['Height'])
    tree.links.new(bump.outputs['Normal'], principled.inputs['Normal'])
    return material


# ---------------------------------------------------------------- render ---

def render(name):
    """Render to `assets/wallpapers`, or wherever `WALL_OUT` points."""
    folder = os.environ.get(
        'WALL_OUT',
        os.path.join(os.path.dirname(os.path.abspath(__file__)),
                     '..', '..', 'assets', 'wallpapers'),
    )
    folder = os.path.abspath(folder)
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, name + '.png')

    scene = bpy.context.scene
    scene.render.filepath = path
    print('[wallpaper] %s at %dx%d, %d samples'
          % (name, scene.render.resolution_x, scene.render.resolution_y,
             scene.cycles.samples))
    bpy.ops.render.render(write_still=True)
    print('[wallpaper] wrote %s' % path)
    return path
