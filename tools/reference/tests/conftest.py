import os
import sys
from pathlib import Path

os.environ["OPENBLAS_NUM_THREADS"] = "1"
os.environ["OMP_NUM_THREADS"] = "1"

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import projections as P  # noqa: E402

FIXTURES = HERE.parents[1] / "fixtures"

# The committed mesh, so that the tests do not wait for the optimiser. That the
# optimiser still gives it is what `make_fixtures.py --check` covers.
P._FACE_CACHE[(16, 0.5)] = P.SubdividedFace(16, np.load(FIXTURES / "mesh/face_weights.npy"))
