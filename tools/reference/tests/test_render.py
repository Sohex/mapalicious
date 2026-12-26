"""Closed-form checks of the corrected renderer."""

import numpy as np

import projections as P
import render_projections as R


def equator(longitudes):
    """A one-row picture of unit vectors, repeated to make three rows."""
    lon = np.array(longitudes, float)
    row = np.moveaxis(P.unit(np.zeros_like(lon), lon), 0, -1)
    return np.repeat(row[None], 3, axis=0)


def test_longitude_is_wrapped_before_it_is_halved():
    field = np.tile([179.0, 180.0, -179.0], (3, 1))
    assert np.allclose(R.fixed_gradient(field, period=360.0), 1.0)


def test_only_the_samples_beside_a_long_step_are_cut():
    torn = R.cuts(equator([0, 1, 2, 3, 33, 34, 35]))
    assert torn.tolist() == [[False, False, False, True, True, False, False]] * 3
    assert not R.cuts(equator([0, 25, 50, 75])).any()
    assert R.cuts(equator([0, 30, 31, 32]))[0].tolist() == [True, True, False, False]


class Degrees:
    """Plate carree, in degrees, from 134.5 to 225.5 east."""

    extent = (134.5, 225.5, -45.5, 45.5)

    def inverse(self, x, y):
        return P.wrap180(x), y, np.ones(np.shape(x), bool)


def test_the_antimeridian_is_drawn():
    base = R.BaseMap(np.full((1, 1, 3), 100, np.uint8), np.zeros((1, 1), bool))
    # Row 25 is latitude 20, clear of every parallel; column 45 is longitude 180.
    fixed = R.render_fixed(Degrees(), base, 91)[25, :, 0]
    assert fixed[45] > 200
    assert np.array_equal(fixed[41:45], fixed[46:50][::-1])
    # Upstream takes the jump for a cut and leaves the line out.
    assert R.render(Degrees(), base, 91)[25, 45, 0] < 110
