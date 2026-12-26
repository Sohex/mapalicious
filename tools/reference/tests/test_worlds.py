"""The committed test worlds: their form, and facts about them known from
outside the code that built them."""

import hashlib
import json

import numpy as np
import pytest
from conftest import FIXTURES
from PIL import Image
from scipy import ndimage

WORLDS = FIXTURES / "testworlds"
MANIFEST = json.loads((WORLDS / "manifest.json").read_text())["worlds"]
EARTH = ["earth-blue-marble", "earth-natural-earth"]
SYNTHETIC = [n for n, e in MANIFEST.items() if e["kind"] == "synthetic"]


def picture(name):
    return np.array(Image.open(WORLDS / MANIFEST[name]["image"]).convert("RGB"), int)


def mask(name):
    return np.array(Image.open(WORLDS / MANIFEST[name]["mask"]), bool)


def area_weights(height, width):
    lat = 90 - (np.arange(height) + 0.5) / height * 180
    return np.broadcast_to(np.cos(np.deg2rad(lat))[:, None], (height, width))


def land_fraction(land):
    return np.average(land, weights=area_weights(*land.shape))


def test_manifest_covers_every_file():
    listed = {e[k] for e in MANIFEST.values() for k in ("image", "mask")}
    assert {p.name for p in WORLDS.iterdir()} == listed | {"manifest.json"}


@pytest.mark.parametrize("name", MANIFEST)
def test_sizes_match_and_masks_are_one_bit(name):
    entry = MANIFEST[name]
    with Image.open(WORLDS / entry["image"]) as im, Image.open(WORLDS / entry["mask"]) as land:
        assert land.mode == "1"
        assert list(im.size) == list(land.size) == entry["size"] == [2048, 1024]
    assert land_fraction(mask(name)) == pytest.approx(entry["land_area_fraction"], abs=1e-12)


def test_tuning_and_judging_both_have_real_and_synthetic():
    split = {(e["role"], e["kind"]) for e in MANIFEST.values()}
    assert split == {(r, k) for r in ("tune", "holdout") for k in ("real", "synthetic")}


@pytest.mark.parametrize("name", EARTH)
def test_earth_is_about_29_percent_land(name):
    # 29.2% with Antarctica's ice shelves (about 0.3%), which the polygons omit.
    assert 0.285 < land_fraction(mask(name)) < 0.293


# (latitude, longitude, is land). Far enough from any coast to be certain.
PLACES = {
    "Kansas": (38.5, -98.0, True),
    "central Sahara": (23.0, 10.0, True),
    "Siberia": (65.0, 100.0, True),
    "central Australia": (-24.0, 134.0, True),
    "Greenland": (73.0, -40.0, True),
    "mid Pacific": (0.0, -140.0, False),
    "south Atlantic": (-30.0, -15.0, False),
    "Indian Ocean": (-20.0, 80.0, False),
    "Lake Superior": (47.7, -87.5, True),  # lakes are land
    "Lake Victoria": (-1.0, 33.0, True),
    "Caspian Sea": (42.0, 50.5, False),  # but not this one
    "Ross Ice Shelf": (-81.0, -175.0, False),  # not in the land polygons
}


@pytest.mark.parametrize("name", EARTH)
def test_known_places(name):
    land = mask(name)
    h, w = land.shape
    wrong = [place for place, (lat, lon, want) in PLACES.items()
             if land[int((90 - lat) / 180 * h), int((lon + 180) / 360 * w)] != want]
    assert not wrong
    assert not land[0].any()  # the North Pole is sea
    assert land[-1].all()  # Antarctica covers the South Pole


@pytest.mark.parametrize("name", EARTH)
def test_picture_lines_up_with_mask(name):
    rgb, land = picture(name), mask(name)
    sea = rgb[..., 2] - rgb[..., 0] > 15
    weights = area_weights(*land.shape)[2:-2]

    def agreement(dy, dx):
        shifted = np.roll(land, (dy, dx), (0, 1))[2:-2]
        return np.average(sea[2:-2] != shifted, weights=weights)

    shifts = [(dy, dx) for dy in (-2, -1, 0, 1, 2) for dx in (-2, -1, 0, 1, 2)]
    assert max(shifts, key=lambda s: agreement(*s)) == (0, 0)


@pytest.mark.parametrize("name", [n for n, e in MANIFEST.items() if e["kind"] == "real"])
def test_recorded_alignment_is_at_zero_shift(name):
    assert MANIFEST[name]["alignment"]["best_shift_xy"] == [0, 0]


def water_bodies(land):
    """Sizes in pixels of the connected bodies of water, joined across the
    antimeridian, largest first."""
    labels, n = ndimage.label(~land)
    parent = list(range(n + 1))

    def find(a):
        while parent[a] != a:
            a = parent[a]
        return a

    for a, b in zip(labels[:, 0], labels[:, -1]):
        if a and b:
            parent[find(a)] = find(b)
    root = np.array([find(a) for a in range(n + 1)])
    return sorted(np.bincount(root[labels][~land]), reverse=True)


@pytest.mark.parametrize("name", SYNTHETIC)
def test_synthetic_geography_has_the_hard_features(name):
    land = mask(name)
    assert (land[:, 0] & land[:, -1]).any()  # land across the antimeridian
    assert land[-1].all() and land[:40].any()  # polar land
    assert sum(size > 500 for size in water_bodies(land)) >= 3  # ocean and two inland seas
    islands = ndimage.label(land)[1]
    assert islands > 20


def test_height_map_mask_is_exactly_its_sea_level():
    level = MANIFEST["synth-height"]["sea_level"]
    grey = np.array(Image.open(WORLDS / MANIFEST["synth-height"]["image"]))
    assert grey.ndim == 2
    assert np.array_equal(grey > level, mask("synth-height"))


@pytest.mark.parametrize("name", MANIFEST)
def test_solver_fixtures_belong_to_the_committed_mask(name):
    digest = hashlib.sha256((WORLDS / MANIFEST[name]["mask"]).read_bytes()).hexdigest()
    solved = json.loads((FIXTURES / "solver-worlds" / name / "manifest.json").read_text())
    assert solved["mask_sha256"] == digest
    stats = json.loads((FIXTURES / "seed-stats" / f"{name}.json").read_text())
    assert stats["mask_sha256"] == digest
    assert len(stats["tetra-rect"]) == len(stats["dymaxion"]) == 10


def test_some_world_needs_a_fallback_limit():
    # Vesper's published map came from the fallback, so a port must have it.
    solved = json.loads((FIXTURES / "solver-worlds/vesper/manifest.json").read_text())
    assert solved["tetra-rect"]["limits_used"]["cut_max"] > 0.11
