"""Closed-form checks: nothing here takes its expected value from the code
under test."""

import json

import numpy as np
import pytest
from conftest import FIXTURES

import make_fixtures as M
import projections as P

SQ3 = np.sqrt(3.0)
POINTS = FIXTURES / "points"


def hamilton_rotate(v, q):
    """q v q*, written apart from `projections.rotate`."""
    w, u = q[0], np.asarray(q[1:])
    t = 2.0 * np.cross(np.broadcast_to(u, v.shape), v)
    return v + w * t + np.cross(np.broadcast_to(u, v.shape), t)


@pytest.fixture(scope="module")
def tetra():
    return P.SmoothTetrahedralRectangle()


def load(name):
    return np.load(POINTS / f"{name}.npy")


def test_npy_headers():
    files = sorted(FIXTURES.rglob("*.npy"))
    assert len(files) > 50
    for path in files:
        with open(path, "rb") as f:
            assert np.lib.format.read_magic(f) == (1, 0), path
            _, fortran, dtype = np.lib.format.read_array_header_1_0(f)
        assert not fortran, path
        assert dtype.str in ("<f8", "<i4", "|u1"), (path, dtype.str)


def test_every_vector_is_unit_or_the_placeholder():
    files = sorted(FIXTURES.rglob("*vectors.npy"))
    assert len(files) == 18
    for path in files:
        v = np.load(path)
        norm = np.linalg.norm(v, axis=-1)
        valid_file = path.with_name(path.name.replace("vectors", "valid"))
        if valid_file.exists():
            valid = np.load(valid_file).astype(bool)
            assert np.all(v[~valid] == 0), path
            norm = norm[valid]
        np.testing.assert_allclose(norm, 1.0, atol=1e-14, err_msg=str(path))


def test_tetra_point_classes():
    classes = load("tetra-rect_class")
    assert len(classes) == 10_000
    assert np.bincount(classes, minlength=len(M.TETRA_CLASSES)).min() >= 4
    points = load("tetra-rect_points")
    assert points.min() == 0 and points[:, 0].max() == SQ3 and points[:, 1].max() == 1


def test_committed_tetra_vectors_are_reproduced(tetra):
    p = load("tetra-rect_points")
    v, valid = tetra.vectors(p[:, 0], p[:, 1])
    assert valid.all()
    np.testing.assert_allclose(v, load("tetra-rect_vectors"), atol=1e-15)


def test_side_midpoints_are_the_four_vertices(tetra):
    v, _ = tetra.vectors(M.PINCHES[:, 0], M.PINCHES[:, 1])
    vertices = np.array([[1, 1, 1], [1, -1, -1], [-1, 1, -1], [-1, -1, 1]]) / SQ3
    hits = np.argmax(v @ vertices.T, axis=1)
    assert sorted(hits) == [0, 1, 2, 3]
    np.testing.assert_allclose(v, vertices[hits], atol=1e-14)


def test_orientation_is_a_rotation_applied_last(tetra):
    p = load("tetra-rect_points")[::7]
    rest, _ = tetra.vectors(p[:, 0], p[:, 1])
    for q in M.oriented_quaternions():
        turned = P.SmoothTetrahedralRectangle(verts=P.rotate(P.tetrahedron()[0], q))
        v, _ = turned.vectors(p[:, 0], p[:, 1])
        np.testing.assert_allclose(v, hamilton_rotate(rest, q), atol=1e-13)


def test_committed_oriented_vectors_are_rotated_rest_vectors():
    index = load("tetra-rect_oriented_index")
    assert len(index) == len(set(index)) == 1000
    rest = load("tetra-rect_vectors")[index]
    for q, v in zip(load("tetra-rect_oriented_quaternions"), load("tetra-rect_oriented_vectors")):
        np.testing.assert_allclose(v, hamilton_rotate(rest, q), atol=1e-13)


def test_quarter_turn_about_north():
    """(w, x, y, z), y north: a positive turn about y adds to the longitude."""
    q = M.oriented_quaternions()[1]
    np.testing.assert_allclose(
        P.rotate(P.unit(0.0, 0.0), q), P.unit(0.0, 90.0), atol=1e-15)


@pytest.mark.parametrize("kind", ["cell_edge", "subtriangle_edge", "vertex"])
def test_no_jump_across_edges(tetra, kind):
    p = load("tetra-rect_points")[load("tetra-rect_class") == M.TETRA_CLASSES.index(kind)]
    e = 1e-9
    p = p[np.all((p > e) & (p < [SQ3 - e, 1 - e]), axis=1)]  # the border is the cut
    at, _ = tetra.vectors(p[:, 0], p[:, 1])
    for dx, dy in [(e, 0), (-e, 0), (0, e), (0, -e), (e, e), (-e, -e)]:
        near, _ = tetra.vectors(p[:, 0] + dx, p[:, 1] + dy)
        assert np.linalg.norm(near - at, axis=1).max() < 2e-8


def test_chunking_changes_no_bit(tetra):
    rng = np.random.default_rng(1)
    x, y = rng.uniform(0, SQ3, (37, 53)), rng.uniform(0, 1, (37, 53))
    whole = P.SmoothTetrahedralRectangle()
    whole.chunk = x.size
    want = whole.vectors(x, y)[0]
    for chunk in (1, 7, 1000):
        small = P.SmoothTetrahedralRectangle()
        small.chunk = chunk
        assert np.array_equal(small.vectors(x, y)[0], want), chunk
    lon, lat, _ = tetra.inverse(x, y)
    assert np.array_equal(lon, P.to_lonlat(want)[0])
    assert np.array_equal(lat, P.to_lonlat(want)[1])


def test_the_spline_keeps_planes(tetra):
    """A box spline gives back constants and planes: the weights of the twelve
    nodes add to 1 and put their mean where the point is."""
    rng = np.random.default_rng(7)
    g, h = rng.uniform(0, 1, 500), rng.uniform(0, 1, 500)
    n = 8
    i, j = np.mgrid[0:2 * n, 0:2 * n]
    plane = np.stack([np.ones_like(i), i, j], axis=-1).astype(float)
    # Clear of where the grid's numbering wraps.
    a, b = (3 + g) / n, (5 + h) / n
    got = tetra._spline(plane, n, a, b)
    np.testing.assert_allclose(got, np.stack([g * 0 + 1, 3 + g, 5 + h], axis=-1), atol=1e-14)


def test_the_smooth_map_has_no_corners(tetra):
    """Across the sides of the table's cells, away from the vertices, the slope
    is the same on both sides: upstream's map fails this by far."""
    rng = np.random.default_rng(8)
    line = rng.integers(-128, 128, 20000) / 128
    a, b = line, rng.uniform(-1, 1, line.size)
    x, y = tetra._plane(a, b)
    h = 1e-6
    keep = (x > h) & (x < SQ3 - h) & (y > h) & (y < 1 - h) & (tetra._to_vertex(a, b) > 0.02)
    x, y = x[keep], y[keep]
    assert len(x) > 1000

    def change_of_slope(projection):
        at = [projection.vectors(x + s * h, y)[0] for s in (-1, 0, 1)]
        return np.linalg.norm(at[0] - 2 * at[1] + at[2], axis=1).max() / h

    assert change_of_slope(tetra) < 2e-4
    assert change_of_slope(P.TetrahedralRectangle()) > 0.05


def test_equal_earth_known_points():
    a1, a2, a3, a4, m = 1.340264, -0.081106, 0.000893, 0.003796, SQ3 / 2

    def fwd(lat, lon):
        t = np.arcsin(m * np.sin(np.deg2rad(lat)))
        x = np.deg2rad(lon) * np.cos(t) / (m * (a1 + 3 * a2 * t**2 + 7 * a3 * t**6 + 9 * a4 * t**8))
        return x, t * (a1 + a2 * t**2 + a3 * t**6 + a4 * t**8)

    proj = P.EqualEarth()
    # The published size of the map: 2 * 2.7066 by 2 * 1.3173.
    np.testing.assert_allclose(proj.extent, [-2.7066, 2.7066, -1.3173, 1.3173], atol=1e-4)
    places = [(0, 0), (0, 180), (45, 90), (-30, -120), (89, 10), (90, 0)]
    x, y = np.array([fwd(*p) for p in places]).T
    lon, lat, valid = proj.inverse(x, y)
    assert valid.all()
    for (want_lat, want_lon), la, lo in zip(places, lat, lon):
        np.testing.assert_allclose(P.unit(la, lo), P.unit(want_lat, want_lon), atol=1e-7)


def test_lambert_known_points():
    r, cx = np.sqrt(2), np.sqrt(2) * 1.06  # disc radius, half gap 0.06 r
    proj = P.LambertAzimuthalHemispheres.equatorial(lon0=10.0)
    x = np.array([-cx, -cx + 2 * np.sin(np.pi / 4), -cx, cx, 0.0])
    y = np.array([0.0, 0.0, 2 * np.sin(np.pi / 6), 0.0, 0.0])
    lon, lat, valid = proj.inverse(x, y)
    assert list(valid) == [True, True, True, True, False]
    np.testing.assert_allclose(lon[:4], [10, 100, 10, -170], atol=1e-9)
    np.testing.assert_allclose(lat[:4], [0, 0, 60, 0], atol=1e-9)
    # The plate is half a gap wider than the discs at each end.
    assert proj.extent[1] == pytest.approx(2 * r + 0.12 * r)

    polar = P.LambertAzimuthalHemispheres.polar()
    rho = 2 * np.sin(np.deg2rad(30) / 2)  # 30 degrees from the pole
    lon, lat, _ = polar.inverse(np.array([-cx, cx]), np.array([-rho, rho]))
    np.testing.assert_allclose(lat, [60, -60], atol=1e-9)
    np.testing.assert_allclose(np.abs(lon), [0, 180], atol=1e-9)


def test_winkel_known_points():
    proj = P.WinkelTripel()
    x = np.array([0.0, 1 + np.pi / 2, -(1 + np.pi / 2), 0.5 + np.pi / 4, 0.0, 2.5])
    y = np.array([0.0, 0.0, 0.0, 0.0, np.pi / 2, 1.5])
    lon, lat, valid = proj.inverse(x, y)
    assert list(valid) == [True] * 5 + [False]
    want = [(0, 0), (0, 180), (0, -180), (0, 90), (90, 0)]
    for (want_lat, want_lon), la, lo in zip(want, lat, lon):
        np.testing.assert_allclose(P.unit(la, lo), P.unit(want_lat, want_lon), atol=1e-12)


def nets():
    record = json.loads((POINTS / "manifest.json").read_text())
    for name in ("butterfly", "dymaxion"):
        for config, entry in record[name]["configurations"].items():
            yield name, config, entry


def test_faces_are_gnomonic():
    for name, config, entry in nets():
        proj = P.PolyhedralNet(entry["faces2d"], entry["faces3d"], name, name)
        flat = np.array(entry["faces2d"]).mean(axis=1)
        solid = np.array(entry["faces3d"]).mean(axis=1)
        v, valid = proj.vectors(flat[:, 0], flat[:, 1])
        assert valid.all(), (name, config)
        np.testing.assert_allclose(
            v, solid / np.linalg.norm(solid, axis=1, keepdims=True), atol=1e-14)


def test_dymaxion_net_is_rebuilt_from_tree_and_angle():
    verts, faces = P.icosahedron()
    entries = {config: e for name, config, e in nets() if name == "dymaxion"}
    for config, entry in entries.items():
        v = hamilton_rotate(verts, np.array(entry["quaternion"]))
        faces2d, faces3d = P.unfold(v, faces, entry["tree_parent"], 0)
        c, s = np.cos(entry["angle"]), np.sin(entry["angle"])
        turned = np.array([f @ np.array([[c, s], [-s, c]]) for f in faces2d])
        np.testing.assert_allclose(turned, entry["faces2d"], atol=1e-12)
        np.testing.assert_allclose(faces3d, entry["faces3d"], atol=1e-13)


def test_mesh_symmetry():
    w = np.load(FIXTURES / "mesh/face_weights.npy")
    ijk = np.load(FIXTURES / "mesh/face_vertices_ijk.npy")
    assert w.shape == ijk.shape == (153, 3)
    np.testing.assert_allclose(w.sum(axis=1), 1.0, atol=1e-15)
    assert np.all(w[ijk == 0] == 0)  # edges stay edges
    np.testing.assert_array_equal(w[ijk == 16], 1.0)  # corners are pinned
    at = {tuple(v): row for v, row in zip(ijk.tolist(), w)}
    for v, row in at.items():
        for p in [(1, 0, 2), (0, 2, 1), (2, 1, 0), (1, 2, 0)]:
            np.testing.assert_allclose(at[tuple(v[m] for m in p)], row[list(p)], atol=1e-15)
    assert len({tuple(sorted(v)) for v in ijk.tolist()}) == 30
