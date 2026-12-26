"""Landforms, built from noise that behaves the way ground does.

Blender's own noise textures make pleasant blobs. Ground is not blobby: it
has sharp crests, long smooth valleys, and drainage that runs downhill and
joins up. Three things here do most of the work of looking real:

  * a *ridged multifractal*, where each octave is weighted by the one above
    it, so detail gathers on the ridges and the valleys stay smooth — this
    is the difference between a mountain and a crumpled duvet;
  * *domain warping*, where the coordinates are themselves pushed about by
    noise before the terrain is sampled, which bends the ridgelines into
    the sinuous, non-parallel shapes that erosion actually leaves;
  * everything seeded, so a wallpaper that looks right can be rendered
    again at another size and be the same picture.

It is all vectorised through numpy. A million vertices is a second or so,
where a Python loop over `mathutils.noise` would be minutes.
"""

import numpy as np

# Eight gradient directions is plenty for terrain; the axis-aligned four
# alone would leave a visible square grain at low frequencies.
_GRAD = np.array(
    [[1, 1], [-1, 1], [1, -1], [-1, -1], [1, 0], [-1, 0], [0, 1], [0, -1]],
    dtype=np.float64,
)


def _permutation(seed):
    """A repeatable hash table, long enough to index past the +1 lookups."""
    table = np.random.default_rng(seed).permutation(256).astype(np.int64)
    return np.concatenate([table, table, table[:2]])


def _fade(t):
    """Perlin's quintic ease, which has a zero second derivative at the
    cell edges — a cubic leaves faint creases along the lattice."""
    return t * t * t * (t * (t * 6 - 15) + 10)


def perlin(x, y, perm):
    """Gradient noise over arrays of coordinates, roughly -1..1."""
    xi = np.floor(x).astype(np.int64)
    yi = np.floor(y).astype(np.int64)
    xf, yf = x - xi, y - yi
    xi &= 255
    yi &= 255
    u, v = _fade(xf), _fade(yf)

    aa = perm[perm[xi] + yi]
    ab = perm[perm[xi] + yi + 1]
    ba = perm[perm[xi + 1] + yi]
    bb = perm[perm[xi + 1] + yi + 1]

    def dot(h, dx, dy):
        g = _GRAD[h & 7]
        return g[..., 0] * dx + g[..., 1] * dy

    lower = dot(aa, xf, yf) * (1 - u) + dot(ba, xf - 1, yf) * u
    upper = dot(ab, xf, yf - 1) * (1 - u) + dot(bb, xf - 1, yf - 1) * u
    return (lower * (1 - v) + upper * v) * 1.4


def fbm(x, y, *, seed, octaves=6, lacunarity=2.0, gain=0.5):
    """Plain fractal noise. For dunes, swells, and warping other noise."""
    perm = _permutation(seed)
    total = np.zeros_like(x)
    amplitude, frequency, norm = 1.0, 1.0, 0.0
    for _ in range(octaves):
        total += perlin(x * frequency, y * frequency, perm) * amplitude
        norm += amplitude
        amplitude *= gain
        frequency *= lacunarity
    return total / norm


def ridged(x, y, *, seed, octaves=7, lacunarity=2.07, gain=0.62, sharpness=1.0):
    """Musgrave's ridged multifractal: crests where water would not run.

    `sharpness` above one narrows the crests into blades, below one rounds
    them off into hills. The lacunarity is deliberately not exactly 2 —
    at 2 the octaves line up on the same lattice and leave a grid in the
    result, which is one of the things that makes procedural land look
    procedural.
    """
    perm = _permutation(seed)

    def crest(nx, ny):
        # Clamped at zero before the power: the gradient noise overshoots
        # +/-1 a little, and a negative base under a fractional exponent is
        # a quiet NaN that spreads through every octave after it.
        signal = np.clip(1.0 - np.abs(perlin(nx, ny, perm)), 0.0, 1.0)
        return np.power(signal, 1.0 + sharpness)

    signal = crest(x, y)
    result = signal.copy()
    frequency, weight_scale = 1.0, 1.0

    for octave in range(1, octaves):
        frequency *= lacunarity
        # The previous octave gates this one, so detail piles onto the
        # ridges and leaves the valley floors alone.
        weight = np.clip(signal * 2.0, 0.0, 1.0)
        signal = crest(x * frequency, y * frequency)
        weight_scale *= gain
        result += signal * weight * weight_scale

    return result / (1.0 + sum(gain ** n for n in range(1, octaves)))


def warped_ridges(x, y, *, seed, strength=0.35, **kw):
    """Ridges whose coordinates have been bent by their own noise.

    Without this the ridgelines run suspiciously parallel. With it they
    curve, braid and occasionally double back, which is what a range of
    hills looks like from a distance.
    """
    wx = fbm(x * 0.5, y * 0.5, seed=seed + 101, octaves=4)
    wy = fbm(x * 0.5 + 5.2, y * 0.5 + 1.3, seed=seed + 202, octaves=4)
    return ridged(x + wx * strength, y + wy * strength, seed=seed, **kw)


def terraces(height, *, steps, softness=0.35):
    """Bench the slopes, the way bedding planes do on sedimentary hills.

    Used sparingly. Too much and it reads as a contour model; a little and
    it gives raking light something to catch.
    """
    scaled = height * steps
    whole = np.floor(scaled)
    frac = scaled - whole
    eased = np.where(
        frac < softness,
        frac * frac / max(softness, 1e-6) * 0.5,
        np.minimum(1.0, 0.5 + (frac - softness) / max(1.0 - softness, 1e-6) * 0.5),
    )
    return (whole + eased) / steps
