"""Local only: does the trimmed code still draw Vesper's published map?

    uv run --project tools/reference python tools/reference/check_published.py

Needs refs/exoplasim-T42/basemap/, and exits 0 with a message without it.
"""

from __future__ import annotations

import os

os.environ["OPENBLAS_NUM_THREADS"] = "1"
os.environ["OMP_NUM_THREADS"] = "1"

import json
import resource
import sys
import time
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import projections as P  # noqa: E402
import render_projections as R  # noqa: E402

ROOT = HERE.parents[1]
REFS = ROOT / "refs/exoplasim-T42/basemap"


def main():
    if not REFS.is_dir():
        print(f"skipped: {REFS.relative_to(ROOT)} is not on this machine")
        return
    start = time.time()
    published = json.loads((REFS / "provenance.json").read_text())["tetrahedron"]
    weights = np.load(ROOT / "fixtures/mesh/face_weights.npy")
    P._FACE_CACHE[(16, 0.5)] = P.SubdividedFace(16, weights)

    land = np.array(Image.open(REFS / "land_equirectangular.png").convert("L")) > 127
    base = R.BaseMap(
        np.array(Image.open(REFS / "basemap_equirectangular.png").convert("RGB")), land)

    q = published["quaternion"]
    proj = P.TetrahedralRectangle(verts=P.rotate(P.tetrahedron()[0], q))
    ours = R.render(proj, base, 4000)
    theirs = np.array(Image.open(REFS / "vesper_authagraph.png").convert("RGB"))
    assert ours.shape == theirs.shape, (ours.shape, theirs.shape)
    diff = np.abs(ours.astype(np.int16) - theirs.astype(np.int16)).max(axis=-1)
    pixels = int((diff > 0).sum())
    print(f"render: {pixels} of {diff.size} pixels differ "
          f"({100 * pixels / diff.size:.4f}%), by at most {int(diff.max())} level(s); "
          f"mean difference {diff.mean():.6f}")

    # The samples and `metrics` belong to the search; one trial is the cheapest
    # way to them.
    dump = {}
    R.best_tetrahedron_attitude(base, trials=1, dump=dump)
    got = dump["metrics"](q)
    want = (published["border_land_fraction"], published["land_mean_anisotropy"] - 1,
            published["land_area_grossly_misscaled_fraction"])
    for name, g, w in zip(("border", "shape excess", "misscaled"), got, want):
        print(f"{name}: {g!r} recorded {w!r} difference {g - w:.2e}")

    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
    print(f"{time.time() - start:.0f} s, peak {peak:.0f} MB")
    ok = (diff.max() <= 1 and pixels < 1e-4 * diff.size
          and all(abs(g - w) < 1e-9 for g, w in zip(got, want)))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
