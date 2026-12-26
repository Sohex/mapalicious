"""Writes holes.rgb: the Python's corrected render of a projection with areas that have no
map, which the committed fixtures, all of full rectangles, cannot check.

    uv run --project tools/reference python -I crates/mapalicious/tests/data/make_holes.py

The projection, source image and orientation are repeated in
`src/render/tests.rs`; change them together.
"""

import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[3] / "tools/reference"))
import projections as P  # noqa: E402
import render_projections as R  # noqa: E402

QUATERNION = np.array([0.9, 0.3, -0.2, 0.25])


class Holes:
    """Two orthographic hemispheres, the second smaller and with a hole."""

    extent = (0.0, 4.0, 0.0, 2.0)

    def inverse(self, x, y):
        u, v = x - 1.0, y - 1.0
        left = u * u + v * v <= 1.0
        front = np.stack([u, v, np.sqrt(np.maximum(1.0 - (u * u + v * v), 0.0))], axis=-1)
        s, t = (x - 3.0) / 0.8, (y - 1.0) / 0.8
        r2 = s * s + t * t
        right = (r2 <= 1.0) & (r2 >= 0.09)
        back = np.stack([-s, t, -np.sqrt(np.maximum(1.0 - r2, 0.0))], axis=-1)
        vectors = np.where(left[..., None], front, back)
        valid = left | right
        vectors[~valid] = (0.0, 0.0, 1.0)
        lon, lat = P.to_lonlat(P.rotate(vectors, QUATERNION / np.linalg.norm(QUATERNION)))
        return lon, lat, valid


def source():
    r, c = np.mgrid[0:32, 0:64]
    return np.stack([c * 37 + r * 11, c * 5 + r * 53, c * c + r * 7], axis=-1).astype(np.uint8)


base = R.BaseMap(source(), np.zeros((32, 64), bool))
pictures = [R.render_fixed(Holes(), base, 60, supersample=s) for s in (1, 2, 3)]
(HERE / "holes.rgb").write_bytes(b"".join(p.tobytes() for p in pictures))
