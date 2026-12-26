"""The synthetic test world: an equirectangular picture and its true land mask.

Made to catch mistakes: a flip, mirror or transposition shows, a continent and
a striped block cross the antimeridian, both poles carry features, and there
are smooth gradients next to hard edges.
"""

from __future__ import annotations

import numpy as np

import projections as P

WIDTH, HEIGHT = 1440, 720
SEED = 7001

# (lat, lon, angular radius in degrees, colour)
CONTINENTS = [
    (20.0, 175.0, 28.0, (176, 140, 74)),  # across the antimeridian
    (45.0, -60.0, 30.0, (70, 132, 60)),
    (-10.0, -90.0, 18.0, (150, 82, 62)),
    (5.0, 40.0, 35.0, (196, 170, 96)),
    (-45.0, 100.0, 20.0, (112, 150, 74)),
    (-90.0, 0.0, 22.0, (222, 226, 224)),  # south polar
    (-66.0, 35.0, 11.0, (186, 190, 178)),  # its peninsula
]


def pixel_lonlat(width=WIDTH, height=HEIGHT):
    """Longitude and latitude of the pixel centres, as `BaseMap.sample` reads them."""
    lon = (np.arange(width) + 0.5) / width * 360.0 - 180.0
    lat = 90.0 - (np.arange(height) + 0.5) / height * 180.0
    return np.meshgrid(lon, lat)


def _coast_noise(v):
    """Smooth noise on the sphere, so coastlines are irregular and seamless."""
    rng = np.random.default_rng(SEED)
    out = np.zeros(v.shape[:-1])
    total = 0.0
    for freq in (3.0, 6.0, 12.0, 24.0):
        for _ in range(6):
            k = rng.normal(size=3)
            k *= freq / np.linalg.norm(k)
            out += np.sin(v @ k + rng.uniform(0, 2 * np.pi)) / freq
            total += 1.0 / freq**2
    return out / np.sqrt(total / 2.0)  # unit variance


def _in_box(lon, lat, west, east, south, north):
    """Longitude box, `east` < `west` meaning it crosses the antimeridian."""
    inside = (lon >= west) & (lon < east) if west < east else (lon >= west) | (lon < east)
    return inside & (lat >= south) & (lat < north)


def synthetic_world():
    """(rgb uint8 (H, W, 3), land bool (H, W))."""
    lon, lat = pixel_lonlat()
    v = np.moveaxis(P.unit(lat, lon), 0, -1)
    noise = _coast_noise(v)

    # Periodic in longitude, so the only seam is the features' own; the phase
    # offsets leave no mirror symmetry.
    lo, la = np.deg2rad(lon), np.deg2rad(lat)
    rgb = np.stack(
        [
            12 + 36 * (lat + 90) / 180 + 10 * np.sin(2 * lo + 0.4) * np.cos(la),
            50 + 45 * (1 + np.cos(lo - 1.0) * np.cos(la)),
            128 + 40 * (1 + np.sin(lo + 0.7) * np.cos(la)) + 20 * np.sin(la),
        ],
        axis=-1,
    )

    land = np.zeros(lon.shape, bool)
    for clat, clon, radius, colour in CONTINENTS:
        dist = np.rad2deg(np.arccos(np.clip(v @ P.unit(clat, clon), -1, 1)))
        here = dist < radius * (1.0 + 0.32 * noise)
        shade = 0.82 + 0.30 * (lat - clat + radius) / (2 * radius) + 0.06 * np.sin(3 * lo) * np.cos(la)
        rgb[here] = np.array(colour, float) * shade[here][:, None]
        land |= here

    # Hard edges on the antimeridian: stripes on land only.
    block = _in_box(lon, lat, 162.0, -158.0, 8.0, 32.0) & land
    stripe = np.floor((lon % 360.0 + lat) / 6.0).astype(int) % 2 == 0
    rgb[block & stripe] = (250, 220, 20)
    rgb[block & ~stripe] = (20, 16, 24)

    # A dark wedge on the south polar continent.
    rgb[_in_box(lon, lat, 20.0, 70.0, -90.0, -76.0) & land] = (60, 40, 90)

    # North pole: an ice cap, still sea, with two coloured sectors.
    rgb[lat > 76] = (232, 240, 246)
    rgb[_in_box(lon, lat, 0.0, 90.0, 80.0, 90.0)] = (214, 40, 36)
    rgb[_in_box(lon, lat, 90.0, 180.0, 80.0, 90.0)] = (30, 170, 80)

    # A letter F in open sea, which reads wrong if mirrored or turned.
    for box in [(-154, -149, -28, 4), (-149, -132, -2, 4), (-149, -138, -14, -9)]:
        rgb[_in_box(lon, lat, *box) & ~land] = (245, 245, 245)

    return np.clip(np.round(rgb), 0, 255).astype(np.uint8), land


def area_fraction(land):
    """Fraction of the globe's area that is land."""
    _, lat = pixel_lonlat(land.shape[1], land.shape[0])
    w = np.cos(np.deg2rad(lat))
    return float(np.sum(w * land) / np.sum(w))
