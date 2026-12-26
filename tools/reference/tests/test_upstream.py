"""Is the copy still Vesper's code? Local only: skipped without the originals."""

import ast
import importlib.util
import sys
from pathlib import Path

import numpy as np
import pytest

import projections as P

UPSTREAM = Path.home() / "git/vesper/maps"
HERE = Path(__file__).resolve().parents[1]

pytestmark = pytest.mark.skipif(not UPSTREAM.is_dir(), reason="Vesper is not checked out")

# Every definition that was deliberately changed or added. Anything else in the
# copy must match upstream statement for statement, comments and docstrings
# aside.
CHANGED = {
    "projections.py": {
        "WinkelTripel.inverse", "PolyhedralNet.inverse", "PolyhedralNet.vectors",
        "TetrahedralRectangle.chunk", "TetrahedralRectangle.inverse",
        "TetrahedralRectangle.vectors", "optimised_face",
        "_corner", "_across", "_outer",
        *(f"SmoothTetrahedralRectangle.{name}" for name in (
            "FINE", "RADIUS", "SLOPE", "DISC", "BLEND", "_TABLES", "_plane", "_lattice",
            "_to_vertex", "_linear", "_spline", "_table", "vectors")),
    },
    "render_projections.py": {
        "BaseMap.__init__", "best_tetrahedron_attitude", "_best_rotation", "choose_net",
        "best_dymaxion", "best_icosahedron_attitudes",
        "CUT_RATIO", "CUT_FLOOR", "fixed_gradient", "cuts", "draw_graticule_fixed",
        "render_fixed", "FULL_LINES", "line_scale", "box_coverage",
    },
}


def definitions(path):
    def strip(node):
        for n in ast.walk(node):
            body = getattr(n, "body", None)
            if isinstance(body, list) and body and isinstance(body[0], ast.Expr) \
                    and isinstance(body[0].value, ast.Constant) \
                    and isinstance(body[0].value.value, str):
                n.body = body[1:] or [ast.Pass()]
        return ast.dump(node)

    out = {}

    def visit(body, prefix):
        for n in body:
            if isinstance(n, ast.ClassDef):
                visit(n.body, f"{n.name}.")
            elif isinstance(n, ast.FunctionDef):
                key = prefix + n.name
                while key in out:  # property setters share a name
                    key += "+"
                out[key] = strip(n)
            elif isinstance(n, ast.Assign):
                out[prefix + ast.unparse(n.targets[0])] = ast.dump(n)

    visit(ast.parse(path.read_text()).body, "")
    return out


@pytest.mark.parametrize("name", CHANGED)
def test_only_the_listed_definitions_differ(name):
    ours, theirs = definitions(HERE / name), definitions(UPSTREAM / name)
    differing = {k for k, v in ours.items() if theirs.get(k) != v}
    assert differing == CHANGED[name]


def test_rewritten_inverses_give_upstreams_numbers(monkeypatch):
    monkeypatch.setattr(sys, "dont_write_bytecode", True)  # leave Vesper untouched
    spec = importlib.util.spec_from_file_location("upstream", UPSTREAM / "projections.py")
    U = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(U)

    rng = np.random.default_rng(3)
    q = [0.5, -0.5, 0.5, 0.5]
    weights = P.optimised_face(16, 0.5).weights
    mine = P.TetrahedralRectangle(verts=P.rotate(P.tetrahedron()[0], q))
    mine.chunk = 999
    # An explicit face map, so upstream neither optimises nor writes a cache.
    theirs = U.TetrahedralRectangle(verts=U.rotate(U.tetrahedron()[0], q),
                                    face_map=U.SubdividedFace(16, weights))
    net = P.butterfly_net(P.octahedron(20.0), 2)
    pairs = [(mine, theirs),
             (P.PolyhedralNet(*net, "n", "n"), U.PolyhedralNet(*net, "n", "n")),
             (P.WinkelTripel(30.0), U.WinkelTripel(30.0))]
    for a, b in pairs:
        x0, x1, y0, y1 = a.extent
        x, y = rng.uniform(x0, x1, (60, 70)), rng.uniform(y0, y1, (60, 70))
        for got, want in zip(a.inverse(x, y), b.inverse(x, y)):
            assert np.array_equal(got, want), type(a).__name__
