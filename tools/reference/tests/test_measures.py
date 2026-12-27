"""measures.py against closed formulas, on projections written out here."""

import numpy as np
import pytest

import measures as M


def equirectangular(p):
    lon, lat = p[..., 0], p[..., 1]
    return np.stack(
        [np.cos(lat) * np.sin(lon), np.sin(lat), np.cos(lat) * np.cos(lon)], axis=-1)


def orthographic(p):
    """North up, seen from over longitude 0 on the equator."""
    x, y = p[..., 0], p[..., 1]
    return np.stack([x, y, np.sqrt(1 - x**2 - y**2)], axis=-1)


def test_a_place_of_the_equirectangular_map():
    # A great circle at azimuth a turns by k |sin a| (1 + cos^2 a) /
    # (1 - k^2 cos^2 a), k being sin of the latitude. These are the means over a.
    points = np.array([[0.3, 0.2], [-2.0, -0.7], [3.0, 1.2]])
    got = M.local(equirectangular, points, 2000)
    lat = np.abs(points[:, 1])
    k = np.sin(lat)
    flexion = 2 / np.pi * ((1 + 1 / k**2) * np.arctanh(k) - 1 / k)
    skewness = 2 / np.pi * (1 + k**2) / (k * np.cos(lat)) * (1 - lat * np.cos(lat) / k)
    np.testing.assert_allclose(got["flexion"], flexion, rtol=1e-4)
    np.testing.assert_allclose(got["skewness"], skewness, rtol=1e-4)
    np.testing.assert_allclose(got["isotropy"], -np.log(np.cos(lat)), rtol=1e-7)
    np.testing.assert_allclose(got["size"], -np.log(np.cos(lat)), rtol=1e-7)
    np.testing.assert_allclose(got["area"], np.cos(lat), rtol=1e-7)


def test_a_place_of_the_orthographic_map():
    # t radians from the middle of the view a great circle traces an ellipse,
    # and the means are 2/pi atanh(sin t) and 2/pi t.
    points = np.array([[0.3, 0.0], [0.0, -0.5], [0.36, 0.48]])
    got = M.local(orthographic, points, 2000)
    t = np.arcsin(np.hypot(*points.T))
    np.testing.assert_allclose(got["flexion"], 2 / np.pi * np.arctanh(np.sin(t)), rtol=1e-4)
    np.testing.assert_allclose(got["skewness"], 2 / np.pi * t, rtol=1e-4)
    np.testing.assert_allclose(got["isotropy"], -np.log(np.cos(t)), rtol=1e-7)
    np.testing.assert_allclose(got["size"], np.log(np.cos(t)), rtol=1e-7)


def test_the_whole_equirectangular_map():
    survey = M.Survey(equirectangular, (-np.pi, np.pi, -np.pi / 2, np.pi / 2),
                      120, 48, 400_000, 1)
    got = survey.measures()
    mean_square = 2 - 2 * np.log(2) + np.log(2) ** 2 - np.pi**2 / 12
    assert got["isotropy"] == pytest.approx(np.sqrt(mean_square), abs=2e-3)
    assert got["area"] == pytest.approx(
        np.sqrt(mean_square - (1 - np.log(2)) ** 2), abs=2e-3)
    assert got["flexion"] == pytest.approx(2 / np.pi, abs=3e-3)
    assert got["skewness"] == pytest.approx(2 / np.pi, abs=3e-3)
    # Goldberg and Gott's published value.
    assert got["distance"] == pytest.approx(0.449, abs=3e-3)
    # Its border is the antimeridian, twice, and two points: one cut pi long.
    assert got["cuts"] == pytest.approx(0.25, abs=1e-6)


def test_cuts_count_what_they_are_told_to():
    survey = M.Survey(equirectangular, (-np.pi, np.pi, -np.pi / 2, np.pi / 2), 4, 2, 100, 1)
    north = lambda v: v[..., 1] > 0
    assert survey.measures(north, 0.5)["cuts"] == pytest.approx(0.25, abs=1e-3)
