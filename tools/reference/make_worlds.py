"""Build the test worlds under fixtures/testworlds/, or check them.

    uv run --project tools/reference python -I tools/reference/make_worlds.py
    ... make_worlds.py --check
    ... make_worlds.py --only vesper

Each world is a picture and its true 1-bit land mask. Earth needs the files
fetch_sources.py downloads and Vesper needs refs/; the synthetic ones need
nothing. --check exits 1 on a difference and 2 if it could not check something.

This file reads downloaded data, so it is run with -I and imports no sibling.
"""

from __future__ import annotations

import os

os.environ["OPENBLAS_NUM_THREADS"] = "1"
os.environ["OMP_NUM_THREADS"] = "1"

import argparse
import filecmp
import hashlib
import io
import json
import struct
import sys
import tempfile
import zipfile
from functools import cache
from pathlib import Path

import numpy as np
import PIL
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = ROOT / "fixtures" / "testworlds"
DOWNLOADS = HERE / "downloads"
BASEMAP = ROOT / "refs" / "exoplasim-T42" / "basemap"
SOURCES = json.loads((HERE / "sources.json").read_text())

WIDTH, HEIGHT = 2048, 1024
JPEG = dict(quality=92, subsampling=0, optimize=True)

VESPER = {
    BASEMAP / "basemap_equirectangular.png":
        "70c1ca2ccc0b489b5488a945c93eac19e88e90db462b50abc457f8054ca351d9",
    BASEMAP / "land_equirectangular.png":
        "a1f218abb43d58539de3d5141977679c658b035a7e2d47181165fd2cf7036340",
}


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def inputs_of(name):
    """path -> pinned sha256 of everything a world is built from."""
    def downloaded(*keys):
        return {DOWNLOADS / SOURCES[k]["file"]: SOURCES[k]["sha256"] for k in keys}

    if name == "vesper":
        return VESPER
    if name == "earth-blue-marble":
        return downloaded("blue-marble", "natural-earth-land")
    if name == "earth-natural-earth":
        return downloaded("natural-earth-raster", "natural-earth-land")
    return {}


# --------------------------------------------------------------------------
# Area averaging, in integers so that it is exact and repeatable


def overlaps(src, dst):
    """For each of `dst` pixels, (first source pixel, integer weights). Weights
    are lengths in units of 1/dst of a source pixel and sum to `src`."""
    for i in range(dst):
        lo, hi = i * src, (i + 1) * src
        first, last = lo // dst, (hi - 1) // dst
        yield first, np.array([min(hi, (j + 1) * dst) - max(lo, j * dst)
                               for j in range(first, last + 1)], np.int64)


def area_sum(a, width, height):
    """(sums, denominator): the area mean of each target pixel is their ratio."""
    a = a.reshape(a.shape[0], a.shape[1], -1)
    rows = np.empty((height, a.shape[1], a.shape[2]), np.int64)
    for i, (first, w) in enumerate(overlaps(a.shape[0], height)):
        rows[i] = np.tensordot(w, a[first:first + len(w)].astype(np.int64), 1)
    out = np.empty((height, width, a.shape[2]), np.int64)
    for i, (first, w) in enumerate(overlaps(a.shape[1], width)):
        out[:, i] = np.tensordot(rows[:, first:first + len(w)], w, ([1], [0]))
    return out, a.shape[0] * a.shape[1]


def shrink_picture(rgb, width=WIDTH, height=HEIGHT):
    s, d = area_sum(rgb, width, height)
    return ((2 * s + d) // (2 * d)).astype(np.uint8)


def shrink_mask(land, width=WIDTH, height=HEIGHT):
    """Majority by area; an exact tie is land."""
    s, d = area_sum(land, width, height)
    return 2 * s[..., 0] >= d


# --------------------------------------------------------------------------
# Sphere


def pixel_lonlat(width, height, rows=slice(None)):
    lon = (np.arange(width) + 0.5) / width * 360.0 - 180.0
    lat = 90.0 - (np.arange(height) + 0.5)[rows] / height * 180.0
    return np.meshgrid(lon, lat)


def unit(lat, lon):
    lat, lon = np.deg2rad(lat), np.deg2rad(lon)
    return np.stack([np.cos(lat) * np.sin(lon), np.sin(lat), np.cos(lat) * np.cos(lon)], -1)


def area_fraction(land):
    _, lat = pixel_lonlat(land.shape[1], land.shape[0])
    w = np.cos(np.deg2rad(lat))
    return float(np.sum(w * land) / np.sum(w))


# --------------------------------------------------------------------------
# Earth's mask, from Natural Earth's land polygons


def shapefile_edges(data):
    """(x0, y0, x1, y1) of every ring edge in a polygon shapefile."""
    assert struct.unpack(">i", data[:4])[0] == 9994, "not a shapefile"
    out, at = [], 100
    while at < len(data):
        length = struct.unpack(">i", data[at + 4:at + 8])[0] * 2
        rec = data[at + 8:at + 8 + length]
        at += 8 + length
        kind = struct.unpack("<i", rec[:4])[0]
        if kind == 0:
            continue
        assert kind == 5, f"unexpected shape type {kind}"
        parts, points = struct.unpack("<ii", rec[36:44])
        start = np.frombuffer(rec, "<i4", parts, 44)
        xy = np.frombuffer(rec, "<f8", 2 * points, 44 + 4 * parts).reshape(-1, 2)
        for a, b in zip(start, [*start[1:], points]):
            out.append(np.concatenate([xy[a:b - 1], xy[a + 1:b]], axis=1))
    return np.concatenate(out)


def rasterise(edges, width, height):
    """Even-odd fill in equirectangular pixels, sampled at pixel centres."""
    x0, y0, x1, y1 = edges.T
    # Rows run southwards, so work with distance from the north pole in rows.
    r0, r1 = (90.0 - y0) / 180.0 * height - 0.5, (90.0 - y1) / 180.0 * height - 0.5
    first = np.clip(np.ceil(np.minimum(r0, r1)), 0, height).astype(np.int64)
    end = np.clip(np.ceil(np.maximum(r0, r1)), 0, height).astype(np.int64)
    count = end - first
    edge = np.repeat(np.arange(len(edges)), count)
    row = first[edge] + np.arange(edge.size) - np.repeat(np.cumsum(count) - count, count)
    t = (row - r0[edge]) / (r1[edge] - r0[edge])
    x = x0[edge] + t * (x1[edge] - x0[edge])
    col = np.clip(np.ceil((x + 180.0) / 360.0 * width - 0.5), 0, width).astype(np.int64)
    toggles = np.zeros((height, width + 1), np.uint8)
    np.bitwise_xor.at(toggles.reshape(-1), row * (width + 1) + col, 1)
    np.bitwise_xor.accumulate(toggles, axis=1, out=toggles)
    return toggles[:, :width]


@cache
def earth_land():
    path = DOWNLOADS / SOURCES["natural-earth-land"]["file"]
    with zipfile.ZipFile(path) as z:
        edges = shapefile_edges(z.read("ne_10m_land.shp"))
    s = 8
    fine = rasterise(edges, WIDTH * s, HEIGHT * s)
    blocks = fine.reshape(HEIGHT, s, WIDTH, s)
    return blocks.sum(axis=(1, 3), dtype=np.int32) * 2 >= s * s


# --------------------------------------------------------------------------
# Does the picture line up with the mask?


def alignment(rgb, land, sea_like, reach=3):
    """Area-weighted agreement between `sea_like(rgb)` and the mask's sea, with
    the mask shifted by up to `reach` pixels. The best shift must be (0, 0)."""
    sea = sea_like(rgb.astype(np.int32))[reach:-reach]
    _, lat = pixel_lonlat(land.shape[1], land.shape[0])
    w = np.cos(np.deg2rad(lat))[reach:-reach]
    score = {}
    for dy in range(-reach, reach + 1):
        for dx in range(-reach, reach + 1):
            shifted = np.roll(land, (dy, dx), (0, 1))[reach:-reach]
            score[dx, dy] = float(np.sum(w * (sea != shifted)) / np.sum(w))
    best = max(score, key=score.get)
    subpixel = []
    for axis in ((1, 0), (0, 1)):  # parabola through the peak and its neighbours
        a, b, c = (score[k * axis[0], k * axis[1]] for k in (-1, 0, 1))
        subpixel.append(round(0.5 * (a - c) / (a - 2 * b + c), 3))
    return {
        "best_shift_xy": list(best),
        "subpixel_peak_xy": subpixel,
        "agreement": {f"{dx},{dy}": round(score[dx, dy], 5)
                      for dx, dy in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)]},
    }


def bluish(margin):
    return lambda c: c[..., 2] - c[..., 0] > margin


# --------------------------------------------------------------------------
# Real worlds


def vesper():
    image, mask = VESPER
    with Image.open(image) as im:
        rgb = shrink_picture(np.asarray(im.convert("RGB")))
    with Image.open(mask) as im:
        land = shrink_mask(np.asarray(im.convert("1")))
    return rgb, land, {
        "source": "Vesper: refs/exoplasim-T42/basemap, 5760x2880",
        "licence": "The project owner's own world, from the Vesper project",
        "credit": "Vesper",
        "processing": "picture area-averaged to 2048x1024; mask by majority of area",
        "alignment": alignment(rgb, land, bluish(10)),
    }


NASA_LICENCE = ("NASA imagery, generally not subject to copyright in the United States "
                "(nasa.gov/nasa-brand-center/images-and-media); NASA to be acknowledged")
NE_LICENCE = "Public domain (naturalearthdata.com/about/terms-of-use)"
EARTH_MASK = ("mask: Natural Earth ne_10m_land polygons, even-odd fill at 8x supersampling, "
              "majority of each pixel; lakes are land, the Caspian Sea is sea, Antarctic "
              "ice shelves are not in the polygons and so are sea")


def earth_blue_marble():
    with Image.open(DOWNLOADS / SOURCES["blue-marble"]["file"]) as im:
        assert im.size == (5400, 2700)
        rgb = shrink_picture(np.asarray(im.convert("RGB")))
    land = earth_land()
    return rgb, land, {
        "source": "NASA Blue Marble Next Generation, July 2004, topography and bathymetry",
        "url": SOURCES["blue-marble"]["url"],
        "mask_url": SOURCES["natural-earth-land"]["url"],
        "licence": NASA_LICENCE + "; mask " + NE_LICENCE,
        "credit": "NASA Earth Observatory (Reto Stoeckli)",
        "processing": "picture area-averaged from 5400x2700; " + EARTH_MASK,
        "alignment": alignment(rgb, land, bluish(15)),
    }


def earth_natural_earth():
    with zipfile.ZipFile(DOWNLOADS / SOURCES["natural-earth-raster"]["file"]) as z:
        tfw = [float(v) for v in z.read("NE2_50M_SR_W/NE2_50M_SR_W.tfw").split()]
        # A global plate carree grid: pixel size, then the first pixel's centre.
        assert np.allclose(tfw, [1 / 30, 0, 0, -1 / 30, -180 + 1 / 60, 90 - 1 / 60], atol=1e-9)
        data = z.read("NE2_50M_SR_W/NE2_50M_SR_W.tif")
    with Image.open(io.BytesIO(data)) as im:
        assert im.size == (10800, 5400)
        rgb = shrink_picture(np.asarray(im.convert("RGB")))
    land = earth_land()
    return rgb, land, {
        "source": "Natural Earth II with shaded relief and water, 1:50m",
        "url": SOURCES["natural-earth-raster"]["url"],
        "mask_url": SOURCES["natural-earth-land"]["url"],
        "licence": NE_LICENCE,
        "credit": "Made with Natural Earth",
        "processing": "picture area-averaged from 10800x5400; " + EARTH_MASK,
        "alignment": alignment(rgb, land, bluish(20)),
    }


# --------------------------------------------------------------------------
# Synthetic geography: named features, so the true mask is known exactly


def waves(rng, freqs=(3, 6, 12, 24, 48), each=6):
    """A smooth, seamless noise on the sphere, of unit variance."""
    terms, total = [], 0.0
    for f in freqs:
        for _ in range(each):
            k = rng.normal(size=3)
            terms.append((k * f / np.linalg.norm(k), rng.uniform(0, 2 * np.pi), f))
            total += 1.0 / f**2
    scale = np.sqrt(total / 2.0)
    return lambda v: sum(np.sin(v @ k + p) / f for k, p, f in terms) / scale


def random_places(rng, n, max_lat=75.0):
    top = np.sin(np.deg2rad(max_lat))
    lat = np.rad2deg(np.arcsin(rng.uniform(-top, top, n)))
    return list(zip(lat, rng.uniform(-180, 180, n)))


class Geography:
    """Continents, islands, inland seas and lakes, each a noisy spherical cap."""

    def __init__(self, seed):
        rng = np.random.default_rng(seed)
        self.noise = waves(rng)
        self.relief = waves(rng, (8, 16, 32, 64))
        # A gentle displacement of the sphere makes the coasts ragged without
        # tearing new holes in them.
        self.warp = [waves(rng, (12, 24, 48, 96)) for _ in range(3)]
        # One continent across the antimeridian and one on the south pole.
        continents = [(rng.uniform(-25, 40), rng.uniform(172, 188), rng.uniform(24, 30)),
                      (-90.0, 0.0, rng.uniform(18, 25)),
                      (rng.uniform(78, 86), rng.uniform(-180, 180), rng.uniform(8, 12))]
        while len(continents) < 8:
            (lat, lon), r = random_places(rng, 1, 60)[0], rng.uniform(17, 33)
            at = unit(lat, lon)
            if all(np.rad2deg(np.arccos(np.clip(at @ unit(a, b), -1, 1))) > 0.95 * (r + s)
                   for a, b, s in continents):
                continents.append((lat, lon, r))
        self.continents = continents
        self.islands = [(a, b, rng.uniform(0.7, 3.0)) for a, b in random_places(rng, 70, 80)]

        def inside(c, spread):
            lat, lon, r = c
            return (lat + rng.uniform(-spread, spread) * r,
                    lon + rng.uniform(-spread, spread) * r / np.cos(np.deg2rad(lat)))

        big = sorted(continents[3:], key=lambda c: -c[2])
        self.inland_seas = [(*inside(c, 0.15), rng.uniform(6.0, 8.0)) for c in big[:2]]
        self.lakes = [(*inside(continents[[0, 3, 4, 5, 6, 7][i % 6]], 0.45),
                       rng.uniform(0.8, 2.2)) for i in range(16)]

    @staticmethod
    def _depth(v, caps, wobble):
        """Degrees inside the nearest cap's noisy edge; negative outside."""
        out = np.full(v.shape[:-1], -180.0)
        for lat, lon, r in caps:
            ang = np.rad2deg(np.arccos(np.clip(v @ unit(lat, lon), -1, 1)))
            np.maximum(out, r * (1.0 + wobble) - ang, out=out)
        return out

    def fields(self, lat, lon):
        v = unit(lat, lon)
        bent = v + 0.012 * np.stack([w(v) for w in self.warp], -1)
        bent /= np.linalg.norm(bent, axis=-1, keepdims=True)
        n = self.noise(v)
        shore = np.maximum(self._depth(bent, self.continents, 0.33 * n),
                           self._depth(bent, self.islands, 0.35 * n))
        inland = self._depth(bent, self.inland_seas, 0.22 * n)
        lakes = self._depth(bent, self.lakes, 0.25 * self.relief(v))
        ground = shore > 0
        sea_hole = ground & (inland > 0)
        lake = ground & (lakes > 0) & ~sea_hole
        return {
            # Lakes are water in the picture but land in the mask.
            "land": ground & ~sea_hole,
            "lake": lake,
            "water": ~ground | sea_hole | lake,
            "shore": np.where(sea_hole, -inland, np.where(ground, np.minimum(shore, -inland),
                                                          shore)),
            "v": v,
        }


SYNTH_PROCESSING = ("generated from caps with noisy edges (make_worlds.py); lakes are water "
                    "in the picture and land in the mask, inland seas are sea; ")


def synth_meta(extra):
    return {"source": "generated", "licence": "Generated by this repository's code",
            "credit": "none", "processing": SYNTH_PROCESSING + extra}


def supersampled(geo, paint, factor=2):
    """Paint at `factor` times the size, then average the picture and take the
    majority of the mask, so that both are antialiased alike."""
    W, H = WIDTH * factor, HEIGHT * factor
    rgb = np.empty((HEIGHT, WIDTH, 3), np.uint8)
    land = np.empty((HEIGHT, WIDTH), bool)
    band = 64
    for r0 in range(0, HEIGHT, band):
        # One extra row each side, for borders found by comparing neighbours.
        a, b = max(r0 * factor - 2, 0), min((r0 + band) * factor + 2, H)
        lon, lat = pixel_lonlat(W, H, slice(a, b))
        f = geo.fields(lat, lon)
        picture = paint(f, lat, lon)[r0 * factor - a:][:band * factor]
        mask = f["land"][r0 * factor - a:][:band * factor]
        picture = picture.reshape(band, factor, WIDTH, factor, 3)
        rgb[r0:r0 + band] = np.round(picture.mean(axis=(1, 3))).astype(np.uint8)
        count = mask.reshape(band, factor, WIDTH, factor).sum(axis=(1, 3))
        land[r0:r0 + band] = 2 * count >= factor * factor
    return rgb, land


def differs_from_neighbour(ids, reach):
    out = np.zeros(ids.shape, bool)
    for d in range(1, reach + 1):
        out |= ids != np.roll(ids, d, axis=1)
        out[d:] |= ids[d:] != ids[:-d]
    return out


def synth_political():
    geo = Geography(1101)
    rng = np.random.default_rng(1102)
    seeds = unit(*np.array(random_places(rng, 90, 88)).T)
    colours = np.array([
        (232, 196, 104), (236, 148, 132), (156, 196, 112), (204, 160, 204), (240, 224, 140),
        (168, 212, 232),  # a country as blue as many seas
        (224, 176, 140), (128, 192, 164), (244, 184, 196), (188, 188, 120)], float)
    sea = np.array((214, 207, 222), float)  # lavender grey, not a sea blue

    def paint(f, lat, lon):
        country = np.argmax(f["v"] @ seeds.T, axis=-1)
        rgb = colours[country % len(colours)]
        rgb[differs_from_neighbour(country, 2) & f["land"]] = (96, 82, 90)
        rgb[f["water"]] = sea
        rgb[differs_from_neighbour(f["water"], 2) & ~f["water"]] = (90, 84, 100)
        return rgb

    rgb, land = supersampled(geo, paint)
    return rgb, land, synth_meta("flat political colours, one country pale blue, "
                                 "lavender-grey sea")


def value_noise(rng, cell):
    """Smooth image-space noise in -1..1, wrapping in x."""
    gw, gh = WIDTH // cell, HEIGHT // cell + 2
    grid = rng.uniform(-1, 1, (gh, gw))
    x = np.arange(WIDTH) / cell
    y = np.arange(HEIGHT) / cell
    xi, yi = x.astype(int), y.astype(int)
    fx, fy = x - xi, (y - yi)[:, None]
    fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    top = grid[yi][:, xi % gw] * (1 - fx) + grid[yi][:, (xi + 1) % gw] * fx
    low = grid[yi + 1][:, xi % gw] * (1 - fx) + grid[yi + 1][:, (xi + 1) % gw] * fx
    return top * (1 - fy) + low * fy


def synth_parchment():
    geo = Geography(2202)
    ink = np.array((96, 66, 38), float)

    def paint(f, lat, lon):
        shore = f["shore"]
        rgb = np.where(f["water"][..., None], (210.0, 186, 138), (207.0, 179, 128))
        # Ripple lines following the coast out to sea.
        for distance, strength in ((1.1, 0.55), (2.4, 0.35), (4.0, 0.2)):
            line = f["water"] & ~f["lake"] & (np.abs(shore + distance) < 0.13)
            rgb[line] += strength * (ink - rgb[line])
        coast = differs_from_neighbour(f["water"], 3)
        rgb[coast] = ink
        return rgb

    rgb, land = supersampled(geo, paint)
    rng = np.random.default_rng(2203)
    tone = sum(a * value_noise(rng, cell)
               for cell, a in ((256, 17.0), (64, 9.0), (16, 5.0), (4, 4.0), (2, 3.0)))
    stain = np.clip(value_noise(rng, 128) - 0.35, 0, 1)
    out = rgb + tone[..., None] * (1.0, 0.95, 0.8) - stain[..., None] * (30.0, 40, 44)
    out += rng.normal(0, 3.5, land.shape)[..., None]
    # Little hill marks, on land only, then a burnt edge.
    im = Image.fromarray(np.clip(out, 0, 255).astype(np.uint8))
    draw = ImageDraw.Draw(im)
    placed = 0
    while placed < 450:
        x, y = int(rng.integers(8, WIDTH - 8)), int(rng.integers(8, HEIGHT - 8))
        if land[y - 6:y + 7, x - 7:x + 8].all():
            draw.line([(x - 6, y + 3), (x, y - 5), (x + 6, y + 3)], fill=(110, 78, 46), width=2)
            placed += 1
    out = np.asarray(im).astype(float)
    edge = np.minimum(np.arange(HEIGHT), np.arange(HEIGHT)[::-1])
    out -= (np.clip(1 - edge / 90.0, 0, 1) ** 2 * 45.0)[:, None, None]
    return np.clip(np.round(out), 0, 255).astype(np.uint8), land, synth_meta(
        "sepia parchment: sea and land nearly the same colour, paper texture, stains, "
        "coast ink and ripple lines, hill marks")


SEA_LEVEL = 96


def synth_height():
    geo = Geography(3303)
    lon, lat = pixel_lonlat(WIDTH, HEIGHT)
    rgb = np.empty((HEIGHT, WIDTH), np.uint8)
    land = np.empty((HEIGHT, WIDTH), bool)
    for r0 in range(0, HEIGHT, 128):
        part = slice(r0, r0 + 128)
        f = geo.fields(lat[part], lon[part])
        shore, rough = f["shore"], geo.relief(f["v"])
        # Sampled at pixel centres, so that `grey > SEA_LEVEL` is exactly the mask.
        rise = np.clip(shore / 14.0, 0, 1)
        high = SEA_LEVEL + 1 + rise * (90 + 50 * np.clip(rough, -1, 2)) + 3 * np.abs(rough)
        deep = SEA_LEVEL - 1 - np.clip(-shore / 6.0, 0, 1) * 70 + 5 * np.clip(rough, -2, 2)
        grey = np.where(f["land"], np.clip(np.round(high), SEA_LEVEL + 1, 255),
                        np.clip(np.round(deep), 0, SEA_LEVEL))
        grey[f["lake"]] = SEA_LEVEL + 12  # a flat lake surface, above the sea
        rgb[part], land[part] = grey, f["land"]
    meta = synth_meta(f"greyscale height map sampled at pixel centres; land is exactly "
                      f"grey > {SEA_LEVEL}")
    meta["sea_level"] = SEA_LEVEL
    return rgb, land, meta


SEA_NAMES = ["THE NORTHERN OCEAN", "SEA OF GLASS", "THE LONG DEEP", "GULF OF AMBER",
             "THE SOUTHERN OCEAN", "WIDOW'S SEA", "THE QUIET MAIN", "STRAIT OF KETTLES"]
LAND_NAMES = ["Ardmore", "Vell", "Osterholt", "Carrow", "Highmark", "Sunder Vale", "Ketch",
              "Morrowind Flats", "Pale March", "Thessary", "Quill", "Dun Amaro", "Ibex Reach",
              "Fallow", "Greywater", "Lanternfield"]


def synth_labelled():
    geo = Geography(4404)

    def paint(f, lat, lon):
        v, high = f["v"], np.clip(f["shore"] / 12.0, 0, 1)[..., None]
        ground = (146.0, 184, 112) + high * (70.0, 14, 20)
        arid = np.clip(1 - np.abs(np.abs(lat) - 24) / 12, 0, 1)[..., None]
        ground = ground + arid * ((222.0, 200, 140) - ground)
        cold = np.clip((np.abs(lat) - 62) / 12 + 0.3 * geo.relief(v), 0, 1)[..., None]
        ground = ground + cold * ((240.0, 242, 242) - ground)
        rgb = np.where(f["water"][..., None], (164.0, 200, 226), ground)
        rgb[differs_from_neighbour(f["water"], 2) & ~f["water"]] = (70, 100, 130)
        return rgb

    rgb, land = supersampled(geo, paint)
    im = Image.fromarray(rgb)
    draw = ImageDraw.Draw(im)
    for lon in range(-180, 180, 15):
        x = (lon + 180) / 360 * WIDTH
        draw.line([(x, 0), (x, HEIGHT)], fill=(70, 70, 80), width=2 if lon % 90 == 0 else 1)
    for lat in range(-75, 90, 15):
        y = (90 - lat) / 180 * HEIGHT
        draw.line([(0, y), (WIDTH, y)], fill=(70, 70, 80), width=3 if lat == 0 else 1)
        draw.text((6, y - 14), f"{abs(lat)}{'N' if lat > 0 else 'S' if lat < 0 else ''}",
                  font=ImageFont.load_default(12), fill=(40, 40, 50))

    rng = np.random.default_rng(4405)

    key = (40, 850, 420, 975)
    taken = [key]

    def scatter(names, water, size, fill, halo, dot):
        font = ImageFont.load_default(size)
        for name in names:
            for _ in range(1000):
                x = int(rng.integers(20, WIDTH - 420))
                y = int(rng.integers(90, HEIGHT - 90))
                right = x + 8 + draw.textlength(name, font=font)
                box = (x - 8, y - size, right + 8, y + size)
                clear = all(box[2] < t[0] or box[0] > t[2] or box[3] < t[1] or box[1] > t[3]
                            for t in taken)
                if land[y, x] != water and clear:
                    break
            else:
                raise RuntimeError(f"no room for {name}")
            taken.append(box)
            if dot:
                draw.ellipse([x - 5, y - 5, x + 5, y + 5], fill=(180, 30, 30), outline=(0, 0, 0))
            draw.text((x + 8, y - size // 2), name, font=font, fill=fill,
                      stroke_width=2, stroke_fill=halo)

    scatter(SEA_NAMES, True, 34, (30, 60, 110), (210, 228, 240), False)
    scatter(LAND_NAMES, False, 22, (20, 20, 20), (255, 255, 250), True)
    # A boxed title and key over open map.
    draw.rectangle(key, fill=(250, 244, 226), outline=(40, 30, 20), width=4)
    draw.text((60, 862), "THE KNOWN WORLD", font=ImageFont.load_default(30), fill=(30, 20, 10))
    for i, (colour, text) in enumerate([((164, 200, 226), "water"), ((146, 184, 112), "land")]):
        draw.rectangle([60, 910 + 28 * i, 100, 930 + 28 * i], fill=colour, outline=(0, 0, 0))
        draw.text((112, 908 + 28 * i), text, font=ImageFont.load_default(20), fill=(0, 0, 0))
    return np.asarray(im), land, synth_meta(
        "blue sea and hypsometric land with 15 degree grid lines, names with halos, city "
        "dots and a title box drawn over both; none of them change the mask")


# name -> (builder, role, kind, picture format). Detection thresholds are tuned
# on `tune` and judged on `holdout`.
WORLDS = {
    "vesper": (vesper, "tune", "real", "jpg"),
    "earth-blue-marble": (earth_blue_marble, "tune", "real", "jpg"),
    "earth-natural-earth": (earth_natural_earth, "holdout", "real", "jpg"),
    "synth-political": (synth_political, "tune", "synthetic", "png"),
    "synth-parchment": (synth_parchment, "tune", "synthetic", "jpg"),
    "synth-height": (synth_height, "holdout", "synthetic", "png"),
    "synth-labelled": (synth_labelled, "holdout", "synthetic", "png"),
}


# --------------------------------------------------------------------------


def build(name, out):
    make, role, kind, fmt = WORLDS[name]
    rgb, land, meta = make()
    assert rgb.shape[:2] == land.shape == (HEIGHT, WIDTH)
    image, mask = f"{name}.{fmt}", f"{name}_land.png"
    Image.fromarray(rgb).save(out / image, **(JPEG if fmt == "jpg" else {"optimize": True}))
    Image.fromarray(land).save(out / mask, optimize=True)
    return dict(
        role=role, kind=kind, image=image, mask=mask, size=[WIDTH, HEIGHT],
        land_area_fraction=area_fraction(land), land_pixel_fraction=float(land.mean()),
        inputs={p.relative_to(ROOT).as_posix(): h for p, h in inputs_of(name).items()},
        **meta,
    )


def unavailable(name):
    """Why a world cannot be built here, or None."""
    for path, want in inputs_of(name).items():
        if not path.exists():
            return f"missing {path.relative_to(ROOT)}"
        if sha256(path) != want:
            return f"wrong hash for {path.relative_to(ROOT)}"
    return None


def read_manifest():
    path = OUT / "manifest.json"
    return json.loads(path.read_text()) if path.exists() else {"worlds": {}}


def write_manifest(out, worlds):
    record = {"versions": {"numpy": np.__version__, "pillow": PIL.__version__},
              "worlds": {n: worlds[n] for n in WORLDS if n in worlds}}
    (out / "manifest.json").write_text(json.dumps(record, indent=1) + "\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--only", action="append", choices=WORLDS, metavar="WORLD")
    ap.add_argument("--check", action="store_true",
                    help="rebuild elsewhere and compare byte for byte")
    args = ap.parse_args()
    names = args.only or list(WORLDS)
    why = {n: unavailable(n) for n in names}
    unchecked = [n for n in names if why[n]]
    for n in unchecked:
        print(f"{'NOT CHECKED' if args.check else 'NOT BUILT'}: {n} "
              f"({WORLDS[n][3]} and mask): {why[n]}")

    committed = read_manifest()["worlds"]
    if not args.check:
        OUT.mkdir(parents=True, exist_ok=True)
        for n in names:
            if not why[n]:
                committed[n] = build(n, OUT)
                print(f"wrote {n}", flush=True)
        write_manifest(OUT, committed)
        sys.exit(2 if unchecked else 0)

    bad = []
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for n in names:
            if why[n]:
                continue
            entry = json.loads(json.dumps(build(n, tmp)))
            for f in (entry["image"], entry["mask"]):
                if not (OUT / f).exists() or not filecmp.cmp(OUT / f, tmp / f, shallow=False):
                    bad.append(f"differs: {f}")
            if committed.get(n) != entry:
                bad.append(f"differs: manifest entry for {n}")
            print(f"checked {n}", flush=True)
    expected = {"manifest.json"} | {f for n in committed
                                    for f in (committed[n]["image"], committed[n]["mask"])}
    bad += [f"not in the manifest: {p.name}" for p in OUT.iterdir() if p.name not in expected]
    if bad:
        print("\n".join(bad))
        sys.exit(1)
    if unchecked:
        print(f"the rest are identical; {len(unchecked)} world(s) NOT CHECKED")
        sys.exit(2)
    print("test worlds are identical")


if __name__ == "__main__":
    main()
