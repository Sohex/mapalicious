"""The committed scores, recomputed from the committed samples and mask by code
written apart from the solver."""

import json

import numpy as np
from conftest import FIXTURES
from PIL import Image

from test_geometry import hamilton_rotate

SOLVER = FIXTURES / "solver"


def test_metrics_follow_from_samples_and_mask():
    land = np.array(Image.open(FIXTURES / "worlds/synthetic_land.png"))
    h, w = land.shape

    def look(v):
        lon = np.rad2deg(np.arctan2(v[:, 0], v[:, 2]))
        lat = np.rad2deg(np.arcsin(np.clip(v[:, 1], -1, 1)))
        col = np.mod(np.rint((lon + 180) / 360 * w - 0.5).astype(int), w)
        row = np.clip(np.rint((90 - lat) / 180 * h - 0.5).astype(int), 0, h - 1)
        return land[row, col]

    s = {name: np.load(SOLVER / "samples" / f"{name}.npy") for name in (
        "border_vectors", "interior_vectors", "interior_scale", "interior_globe",
        "interior_excess", "interior_misscaled", "interior_anisotropy")}
    assert len(s["border_vectors"]) == 1600 and len(s["interior_vectors"]) == 7000
    scale = s["interior_scale"]
    np.testing.assert_array_equal(s["interior_globe"], 1 / np.maximum(scale, 1e-3))
    np.testing.assert_array_equal(s["interior_excess"],
                                  np.maximum(s["interior_anisotropy"] - 1, 0))
    np.testing.assert_array_equal(s["interior_misscaled"], (scale < 0.6) | (scale > 1.67))

    quats = np.load(SOLVER / "synthetic/metric_quaternions.npy")
    want = np.load(SOLVER / "synthetic/metrics.npy")
    assert quats.shape == (100, 4) and want.shape == (100, 3)
    for q, m in zip(quats, want):
        weight = s["interior_globe"] * look(hamilton_rotate(s["interior_vectors"], q))
        got = (look(hamilton_rotate(s["border_vectors"], q)).mean(),
               weight @ s["interior_excess"] / weight.sum(),
               weight @ s["interior_misscaled"] / weight.sum())
        np.testing.assert_allclose(got, m, atol=1e-12)


def test_chosen_attitude_is_the_best_refined_one_within_limits():
    record = json.loads((SOLVER / "manifest.json").read_text())["synthetic"]["tetra-rect"]
    q = np.load(SOLVER / "synthetic/tetra_refined_quaternions.npy")
    m = np.load(SOLVER / "synthetic/tetra_refined_metrics.npy")
    assert len(q) == 32
    limits = record["limits_used"]
    ok = (m[:, 0] <= limits["cut_max"]) & (m[:, 2] <= limits["gross_max"])
    best = np.flatnonzero(ok)[np.argmin(m[ok, 1])]
    np.testing.assert_array_equal(q[best], record["quaternion"])
