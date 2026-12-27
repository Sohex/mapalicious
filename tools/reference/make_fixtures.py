"""Regenerate the reference fixtures under fixtures/, or check them.

    uv run --project tools/reference python tools/reference/make_fixtures.py
    ... make_fixtures.py --check
    ... make_fixtures.py --only points --only solver
    ... make_fixtures.py --only solver-worlds --world vesper
    ... make_fixtures.py --only seed-stats --jobs 8 # slow, never run by default

Each group writes one directory of its own under fixtures/. `solver-worlds` and
`seed-stats` work a world at a time and read fixtures/testworlds/, which
make_worlds.py builds. `seed-stats` keeps what it has already computed.
"""

from __future__ import annotations

import os

# Before numpy is imported: threaded BLAS does not promise the same last bits.
os.environ["OPENBLAS_NUM_THREADS"] = "1"
os.environ["OMP_NUM_THREADS"] = "1"

import argparse
import filecmp
import hashlib
import json
import shutil
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor, as_completed
from functools import cache, cached_property
from pathlib import Path

import numpy as np
import PIL
import scipy
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
import measures as M  # noqa: E402
import projections as P  # noqa: E402
import render_projections as R  # noqa: E402
import testworld  # noqa: E402

FIXTURES = Path(__file__).resolve().parents[2] / "fixtures"

# Vesper's published orientation (basemap/provenance.json), copied so that
# generating needs nothing from refs/.
PUBLISHED_QUAT = [
    -0.5397479851463213,
    0.7536733691902032,
    -0.23454088705039813,
    -0.29264165357239663,
]

SEED = 20261226
POINTS = 10_000
ORIENTED_POINTS = 1_000
RENDER_WIDTH = 1000

# Test worlds by name: each gives (rgb, land).
WORLDS = {"synthetic": testworld.synthetic_world}

# The test worlds of make_worlds.py, read from what it committed.
TESTWORLDS = FIXTURES / "testworlds"
TEST_WORLDS = ["vesper", "earth-blue-marble", "earth-natural-earth", "synth-political",
               "synth-parchment", "synth-height", "synth-labelled"]
WORLD_RENDERS = ["vesper", "earth-blue-marble"]

# The first of each is upstream's own seed.
TETRA_SEEDS = [11081972, 1, 2, 3, 4, 5, 6, 7, 8, 9]
DYMAXION_SEEDS = [20240815, 1, 2, 3, 4, 5, 6, 7, 8, 9]

# Point classes, stored in *_class.npy.
TETRA_CLASSES = ["interior", "cell_edge", "subtriangle_edge", "vertex", "border",
                 "near_pinch", "pinch"]
MAP_CLASSES = ["uniform", "on_boundary", "just_inside", "just_outside", "near_pole", "special"]


# --------------------------------------------------------------------------
# Output


def save(path, array, dtype="<f8"):
    """A version 1.0, little-endian, C-ordered .npy."""
    path.parent.mkdir(parents=True, exist_ok=True)
    a = np.asarray(array)
    a = np.ascontiguousarray(a, dtype=dtype).reshape(a.shape)
    with open(path, "wb") as f:
        np.lib.format.write_array(f, a, version=(1, 0), allow_pickle=False)


def save_json(path, value):
    def plain(o):
        if isinstance(o, (np.ndarray, np.generic)):
            return o.tolist()
        raise TypeError(type(o))

    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=1, default=plain) + "\n")


def save_png(path, array):
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(array).save(path, optimize=True)


def versions():
    return {"numpy": np.__version__, "scipy": scipy.__version__, "pillow": PIL.__version__}


def world_files(name):
    entry = json.loads((TESTWORLDS / "manifest.json").read_text())["worlds"][name]
    return TESTWORLDS / entry["image"], TESTWORLDS / entry["mask"]


def load_world(name):
    image, mask = world_files(name)
    with Image.open(image) as rgb, Image.open(mask) as land:
        return np.array(rgb.convert("RGB")), np.array(land.convert("1"), bool)


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


# --------------------------------------------------------------------------
# Shared products, each computed at most once


class Context:
    """What more than one group needs. Everything is derived from fixed seeds."""

    def __init__(self):
        self._worlds, self._solutions = {}, {}

    @cached_property
    def face(self):
        return P.optimised_face(16, 0.5)

    @cached_property
    def tetra(self):
        self.face  # the default constructor takes it from the cache
        return P.SmoothTetrahedralRectangle()

    def world(self, name):
        if name not in self._worlds:
            self._worlds[name] = WORLDS[name]() if name in WORLDS else load_world(name)
        return self._worlds[name]

    def solution(self, name):
        if name not in self._solutions:
            self.face
            self._solutions[name] = solve(R.BaseMap(*self.world(name)))
        return self._solutions[name]


def solve(base):
    """Every projection's orientation on one world, as upstream chooses it."""
    s = {}
    dump = {}
    quat, metrics = R.best_tetrahedron_attitude(
        base, dump=dump, projection=P.SmoothTetrahedralRectangle)
    s["tetra-rect"] = dict(quaternion=quat, metrics=metrics, dump=dump)

    lon0, cut = R.best_central_meridian(base)
    cand = np.arange(-180.0, 180.0, 1.0)
    cost = np.array([R.meridian_land_fraction(base, P.wrap180(c + 180.0)) for c in cand])
    assert cand[np.argmin(cost)] == lon0 and cost.min() == cut
    s["central_meridian"] = dict(lon0=lon0, cut=cut, cost=cost)

    lon0, cut = R.best_hemisphere_meridian(base)
    cost = np.array([R.meridian_land_fraction(base, P.wrap180(c + 90.0))
                     + R.meridian_land_fraction(base, P.wrap180(c - 90.0)) for c in cand])
    assert cand[np.argmin(cost)] == lon0 and cost.min() / 2 == cut
    s["hemisphere_meridian"] = dict(lon0=lon0, cut=cut, cost=cost)

    s["equator_land"] = R.parallel_land_fraction(base, 0.0)

    lon, join, cut = R.best_butterfly(base)
    steps = np.arange(0.0, 90.0, 0.5)
    cost = np.array([[sum(R.meridian_land_fraction(base, P.wrap180(m))
                          for m in (a + 90.0 * ((j + 2) % 4), a + 90.0 * j))
                      for j in range(4)] for a in steps])
    at = np.unravel_index(np.argmin(cost), cost.shape)
    assert (steps[at[0]], at[1]) == (lon, join) and cost.min() / 2 == cut
    s["butterfly"] = dict(lon0=lon, join=join, cut=cut, cost=cost)

    shortlist = []
    quat, faces2d, faces3d = R.best_dymaxion(base, trials=1500, dump=shortlist)
    verts, faces = P.icosahedron()
    edges = R.icosahedron_edges(faces)
    # keep=1500 returns every attitude, sorted; the search reads the first 8.
    ranked = R.best_icosahedron_attitudes(base, trials=1500, keep=1500)
    v = P.rotate(verts, quat)
    adj = R.face_adjacency(faces)
    s["dymaxion"] = dict(
        quaternion=quat, faces2d=faces2d, faces3d=faces3d, shortlist=shortlist,
        attitude_quats=np.array([q for _, q in ranked]),
        attitude_cost=np.array([c for c, _ in ranked]),
        net=next(d for d in shortlist if np.array_equal(d["quaternion"], quat)),
        edges=edges,
        face_pairs=np.array(list(adj.keys())),
        face_pair_land=np.array([R.arc_land_fraction(base, v[a], v[b], n=200)
                                 for a, b in adj.values()]),
    )
    return s


def rest_dymaxion(net):
    """The chosen net's faces for the icosahedron at rest: the net is a property
    of the world, the attitude a rotation applied to it."""
    verts, faces = P.icosahedron()
    faces2d, faces3d = P.unfold(verts, faces, net["tree_parent"], 0)
    c, s = np.cos(net["angle"]), np.sin(net["angle"])
    turn = np.array([[c, -s], [s, c]])
    return [f @ turn.T for f in faces2d], faces3d


def projection(name, solution):
    """The projection object in the orientation chosen for a world."""
    if name == "tetra-rect":
        q = solution["tetra-rect"]["quaternion"]
        return P.SmoothTetrahedralRectangle(verts=P.rotate(P.tetrahedron()[0], q))
    if name == "winkel-tripel":
        return P.WinkelTripel(lon0=solution["central_meridian"]["lon0"])
    if name == "equal-earth":
        return P.EqualEarth(lon0=solution["central_meridian"]["lon0"])
    if name == "lambert":
        return P.LambertAzimuthalHemispheres.equatorial(
            lon0=solution["hemisphere_meridian"]["lon0"])
    if name == "lambert-polar":
        return P.LambertAzimuthalHemispheres.polar(lon0=solution["central_meridian"]["lon0"])
    if name == "butterfly":
        b = solution["butterfly"]
        net = P.butterfly_net(P.octahedron(b["lon0"]), join_index=b["join"])
        return P.PolyhedralNet(*net, "waterman_butterfly", "Waterman Butterfly")
    d = solution["dymaxion"]
    return P.PolyhedralNet(d["faces2d"], d["faces3d"], "dymaxion", "Dymaxion")


NAMES = ["tetra-rect", "winkel-tripel", "equal-earth", "lambert", "lambert-polar",
         "butterfly", "dymaxion"]


# --------------------------------------------------------------------------
# mesh/


def mesh_group(ctx, out):
    save(out / "face_weights.npy", ctx.face.weights)
    save(out / "face_vertices_ijk.npy", ctx.face.verts, "<i4")
    t = ctx.tetra
    save(out / "lattice_face_id.npy", t.tri_id, "<i4")
    save(out / "lattice_swap.npy", t.swap, "|u1")
    save(out / "tetrahedron_vertices.npy", P.tetrahedron()[0])
    save_json(out / "manifest.json", {
        "versions": versions(), "subdivision": 16, "area_weight": 0.5,
        "lattice_i0": t.i0, "lattice_j0": t.j0,
        "face_vertex_triples": t.ordered_triples,
        "tetrahedron_faces": P.tetrahedron()[1],
    })


# --------------------------------------------------------------------------
# points/: tetrahedral rectangle

SQ3 = np.sqrt(3.0)
H = SQ3 / 2.0


def lattice_to_plane(a, b):
    """Inverse of the coordinate change at the top of `_cell`."""
    a, b = np.asarray(a, float), np.asarray(b, float)
    return SQ3 - b * H, a + b * 0.5 + 0.5


def inside_rectangle(x, y, tol=1e-9):
    keep = (x >= -tol) & (x <= SQ3 + tol) & (y >= -tol) & (y <= 1 + tol)
    return np.stack([np.clip(x[keep], 0, SQ3), np.clip(y[keep], 0, 1)], axis=-1)


def on_lattice_lines(rng, count, divisions, cell_edges):
    """Random points where a, b or a+b is a multiple of 1/divisions. With
    `cell_edges` False, those that are also whole numbers are left out."""
    out = np.empty((0, 2))
    while len(out) < count:
        n = 4 * count
        which = rng.integers(0, 3, n)
        line = rng.integers(-3 * divisions, 3 * divisions + 1, n)
        if not cell_edges:
            line = line + (line % divisions == 0)
        line = line / divisions
        along = rng.uniform(-3, 3, n)
        a = np.where(which == 0, line, np.where(which == 1, along, along))
        b = np.where(which == 0, along, np.where(which == 1, line, line - along))
        out = np.concatenate([out, inside_rectangle(*lattice_to_plane(a, b), tol=0.0)])
    return out[:count]


PINCHES = np.array([[SQ3 / 2, 0.0], [SQ3 / 2, 1.0], [0.0, 0.5], [SQ3, 0.5]])
PINCH_INWARD = [90.0, 270.0, 0.0, 180.0]  # degrees: the direction into the map


def tetra_points():
    rng = np.random.default_rng(SEED)
    groups = {}
    groups["cell_edge"] = on_lattice_lines(rng, 1500, 1, True)
    groups["subtriangle_edge"] = on_lattice_lines(rng, 2000, 16, False)

    k = np.arange(-48, 49)
    a, b = np.meshgrid(k / 16.0, k / 16.0)
    groups["vertex"] = inside_rectangle(*lattice_to_plane(a.ravel(), b.ravel()))

    t = rng.uniform(0, 1, 300)
    border = [np.stack([t * SQ3, np.zeros(300)], -1), np.stack([t * SQ3, np.ones(300)], -1),
              np.stack([np.zeros(300), t], -1), np.stack([np.full(300, SQ3), t], -1),
              np.array([[0, 0], [0, 1], [SQ3, 0], [SQ3, 1]], float)]
    groups["border"] = np.concatenate(border)

    near = []
    for pinch, inward in zip(PINCHES, PINCH_INWARD):
        for radius in 10.0 ** -np.arange(1, 10):
            # Along the border both ways, then into the map.
            angles = np.deg2rad(inward + np.concatenate([[-90, 90], np.arange(-75, 90, 7.5)]))
            near.append(pinch + radius * np.stack([np.cos(angles), np.sin(angles)], -1))
    near = np.concatenate(near)
    groups["near_pinch"] = np.stack(
        [np.clip(near[:, 0], 0, SQ3), np.clip(near[:, 1], 0, 1)], -1)
    groups["pinch"] = PINCHES

    n = POINTS - sum(len(g) for g in groups.values())
    groups["interior"] = rng.uniform((0, 0), (SQ3, 1), (n, 2))

    points = np.concatenate([groups[c] for c in TETRA_CLASSES])
    classes = np.concatenate([np.full(len(groups[c]), i) for i, c in enumerate(TETRA_CLASSES)])
    return points, classes


def oriented_quaternions():
    """The published attitude, a quarter turn about north that can be checked by
    hand, and three random ones."""
    quarter = [np.cos(np.pi / 4), 0.0, np.sin(np.pi / 4), 0.0]
    return np.array([PUBLISHED_QUAT, quarter, *R.random_quaternions(3, seed=SEED)])


def write_tetra_points(ctx, out):
    points, classes = tetra_points()
    vectors, valid = ctx.tetra.vectors(points[:, 0], points[:, 1])
    assert valid.all()
    save(out / "tetra-rect_points.npy", points)
    save(out / "tetra-rect_class.npy", classes, "|u1")
    save(out / "tetra-rect_vectors.npy", vectors)

    # A sample of every class, in proportion.
    rng = np.random.default_rng(SEED + 1)
    pick = np.sort(rng.choice(len(points), ORIENTED_POINTS - len(PINCHES), replace=False))
    pick = np.concatenate([pick[classes[pick] != TETRA_CLASSES.index("pinch")],
                           np.flatnonzero(classes == TETRA_CLASSES.index("pinch"))])
    spare = np.setdiff1d(np.arange(len(points)), pick)
    pick = np.sort(np.concatenate([pick, spare[: ORIENTED_POINTS - len(pick)]]))
    quats = oriented_quaternions()
    turned = []
    for q in quats:
        proj = P.SmoothTetrahedralRectangle(verts=P.rotate(P.tetrahedron()[0], q))
        turned.append(proj.vectors(points[pick, 0], points[pick, 1])[0])
    save(out / "tetra-rect_oriented_index.npy", pick, "<i4")
    save(out / "tetra-rect_oriented_quaternions.npy", quats)
    save(out / "tetra-rect_oriented_vectors.npy", turned)


# --------------------------------------------------------------------------
# points/: the other six


def vectors_of(proj, x, y):
    """(vectors, valid). Vectors of invalid points are (0, 0, 0)."""
    if isinstance(proj, (P.PolyhedralNet, P.TetrahedralRectangle)):
        return proj.vectors(x, y)
    lon, lat, valid = proj.inverse(x, y)
    v = np.moveaxis(P.unit(lat, lon), 0, -1)
    return np.where(valid[:, None], v, 0.0), valid


def forward(name, lat, lon_rel):
    """Plane coordinates of a latitude and a longitude from the central
    meridian, in degrees. Written from the published formulae, independently of
    the inverses, to place test points."""
    phi, lam = np.deg2rad(lat), np.deg2rad(lon_rel)
    if name == "winkel-tripel":
        return P.winkel_forward(lam, phi)
    a1, a2, a3, a4 = P.EE
    theta = np.arcsin(P.EE_M * np.sin(phi))
    y = theta * (a1 + a2 * theta**2 + a3 * theta**6 + a4 * theta**8)
    dy = a1 + 3 * a2 * theta**2 + 7 * a3 * theta**6 + 9 * a4 * theta**8
    return lam * np.cos(theta) / (P.EE_M * dy), y


def edge_offsets(points, normals):
    """Classes 1 to 3 from boundary points and their outward unit normals."""
    out = [(1, points)]
    for d in (1e-9, 1e-3):
        out.append((2, points - d * normals))
        out.append((3, points + d * normals))
    return out


def pseudocylinder_edges(name, rng):
    """The curved sides (the antimeridian) and the flat pole lines."""
    lat = np.concatenate([np.linspace(-89, 89, 101), rng.uniform(-89, 89, 40)])
    groups = []
    for side in (-180.0, 180.0):
        x, y = forward(name, lat, np.full(lat.size, side))
        ax, ay = forward(name, lat + 1e-5, np.full(lat.size, side))
        t = np.stack([ax - x, ay - y], -1)
        n = np.stack([t[:, 1], -t[:, 0]], -1) / np.linalg.norm(t, axis=1, keepdims=True)
        n *= np.sign(n[:, :1] * side)  # outward
        groups += edge_offsets(np.stack([x, y], -1), n)
    lon = np.linspace(-180, 180, 41)
    for pole in (-90.0, 90.0):
        x, y = forward(name, np.full(lon.size, pole), lon)
        n = np.tile([0.0, np.sign(pole)], (lon.size, 1))
        groups += edge_offsets(np.stack([x, y], -1), n)
    return groups


def near_pole_latlon(rng):
    colat = np.repeat(10.0 ** -np.arange(0, 10), 10)  # degrees from a pole
    lat = np.where(rng.integers(0, 2, colat.size) == 0, 90 - colat, colat - 90)
    return lat, rng.uniform(-179, 179, colat.size)


def disc_edges(proj, rng):
    groups = []
    cx = proj.r + proj.gap / 2.0
    for centre in (-cx, cx):
        a = np.concatenate([np.arange(0, 360, 5.0), rng.uniform(0, 360, 28)])
        n = np.stack([np.cos(np.deg2rad(a)), np.sin(np.deg2rad(a))], -1)
        groups += edge_offsets([centre, 0.0] + proj.r * n, n)
        # The centre, where rho is replaced by 1e-12, and points around it.
        special = [[centre, 0.0]]
        for r in (1e-13, 1e-9, 1e-6):
            special += [[centre + r, 0], [centre - r, 0], [centre, r], [centre, -r]]
        groups.append((5, np.array(special)))
    groups.append((5, np.array([[0.0, 0.0], [0.0, 0.5], [0.0, -1.0]])))  # the gap
    return groups


def net_edges(proj):
    """Face edges, vertices and centroids, and points just off each edge."""
    groups = []
    t = np.array([0.1, 0.25, 0.5, 0.75, 0.9])[:, None]
    for tri in proj.faces2d:
        centre = tri.mean(axis=0)
        groups.append((5, np.concatenate([tri, centre[None]])))
        for i in range(3):
            p, q = tri[i], tri[(i + 1) % 3]
            pts = p + t * (q - p)
            d = q - p
            n = np.array([d[1], -d[0]]) / np.hypot(*d)
            n *= np.sign(np.dot((p + q) / 2 - centre, n))
            # "Outside" is of this face; a neighbour may cover the point.
            groups += edge_offsets(pts, np.tile(n, (len(pts), 1)))
    return groups


def map_points(name, proj, seed):
    rng = np.random.default_rng(seed)
    if name in ("winkel-tripel", "equal-earth"):
        groups = pseudocylinder_edges(name, rng)
        lat, lon = near_pole_latlon(rng)
        groups.append((4, np.stack(forward(name, lat, lon), -1)))
        groups.append((5, np.array([[0.0, 0.0]])))
    elif name.startswith("lambert"):
        groups = disc_edges(proj, rng)
        cx = proj.r + proj.gap / 2.0
        if name == "lambert-polar":
            d = 10.0 ** -np.arange(1, 13)
            a = rng.uniform(0, 2 * np.pi, d.size)
            near = d[:, None] * np.stack([np.cos(a), np.sin(a)], -1)
            groups.append((4, np.concatenate([near - [cx, 0], near + [cx, 0]])))
        else:  # the poles are the top and bottom of each disc
            d = np.concatenate([[0.0], 10.0 ** -np.arange(1, 13)])
            groups.append((4, np.array([[c, s * (proj.r - e)]
                                        for c in (-cx, cx) for s in (-1, 1) for e in d])))
    else:
        groups = net_edges(proj)
        verts = np.concatenate(proj.faces2d)
        is_pole = np.abs(np.concatenate(proj.faces3d)[:, 1]) > 1 - 1e-12
        if is_pole.any():
            d = 10.0 ** -np.arange(1, 13)
            a = rng.uniform(0, 2 * np.pi, (int(is_pole.sum()), d.size))
            near = verts[is_pole][:, None] + d[None, :, None] * np.stack(
                [np.cos(a), np.sin(a)], -1)
            groups.append((4, near.reshape(-1, 2)))

    x0, x1, y0, y1 = proj.extent
    # The extent's own corners and edge midpoints, and a little beyond it.
    xs, ys = np.meshgrid([x0 - 0.1, x0, (x0 + x1) / 2, x1, x1 + 0.1],
                         [y0 - 0.1, y0, (y0 + y1) / 2, y1, y1 + 0.1])
    groups.append((5, np.stack([xs.ravel(), ys.ravel()], -1)))

    edge = np.concatenate([g for _, g in groups])
    classes = np.concatenate([np.full(len(g), c) for c, g in groups])
    assert len(edge) < POINTS // 2, len(edge)
    uniform = rng.uniform((x0, y0), (x1, y1), (POINTS - len(edge), 2))
    return (np.concatenate([uniform, edge]),
            np.concatenate([np.zeros(len(uniform)), classes]))


def configurations(solution):
    """name -> {configuration: (projection, parameters)}. `rest` is the default
    orientation; `turned` has non-zero parameters so that they are pinned."""
    lambert = P.LambertAzimuthalHemispheres

    def butterfly(lon0, join):
        net = P.butterfly_net(P.octahedron(lon0), join_index=join)
        return (P.PolyhedralNet(*net, "waterman_butterfly", "Waterman Butterfly"),
                {"lon0": lon0, "join_index": join})

    d = solution["dymaxion"]
    net = {k: d["net"][k] for k in ("tree_parent", "angle")}
    rest = rest_dymaxion(d["net"])
    return {
        "winkel-tripel": {n: (P.WinkelTripel(lon0=a), {"lon0": a})
                          for n, a in (("rest", 0.0), ("turned", 73.0))},
        "equal-earth": {n: (P.EqualEarth(lon0=a), {"lon0": a})
                        for n, a in (("rest", 0.0), ("turned", -112.0))},
        "lambert": {n: (lambert.equatorial(lon0=a), {"lon0": a})
                    for n, a in (("rest", 0.0), ("turned", 41.0))},
        "lambert-polar": {n: (lambert.polar(lon0=a), {"lon0": a})
                          for n, a in (("rest", 0.0), ("turned", -158.0))},
        "butterfly": {"rest": butterfly(0.0, 1), "turned": butterfly(22.5, 2),
                      "join0": butterfly(10.0, 0), "join3": butterfly(61.5, 3)},
        "dymaxion": {
            "rest": (P.PolyhedralNet(*rest, "dymaxion", "Dymaxion"),
                     dict(net, quaternion=[1.0, 0.0, 0.0, 0.0])),
            "turned": (P.PolyhedralNet(d["faces2d"], d["faces3d"], "dymaxion", "Dymaxion"),
                       dict(net, quaternion=d["quaternion"])),
        },
    }


def angle_between(a, b):
    return np.arctan2(np.linalg.norm(np.cross(a, b), axis=-1), np.sum(a * b, axis=-1))


def pole_precision():
    """How far the closed-form projections' vectors are from the truth near the
    poles: a known place is put through the forward formula and back again.
    Includes the loss that the plane coordinate itself causes."""
    out = {}
    colat = 10.0 ** -np.arange(0, 10)
    lon = np.linspace(-170, 170, 69)
    c, lo = np.meshgrid(colat, lon, indexing="ij")
    lat = 90 - c
    truth = np.moveaxis(P.unit(lat, lo), 0, -1)
    cases = {
        "winkel-tripel": (P.WinkelTripel(), forward("winkel-tripel", lat, lo)),
        "equal-earth": (P.EqualEarth(), forward("equal-earth", lat, lo)),
    }
    # Lambert: the north disc of the polar plate, and the equatorial plate's
    # hemisphere facing lon 0, both forward formulae for a unit sphere.
    for name, proj, keep in (("lambert-polar", P.LambertAzimuthalHemispheres.polar(), None),
                             ("lambert", P.LambertAzimuthalHemispheres.equatorial(), 89.0)):
        cx = proj.r + proj.gap / 2.0
        phi, lam = np.deg2rad(lat), np.deg2rad(lo if keep is None else np.clip(lo, -keep, keep))
        if keep is None:
            rho = 2 * np.sin(np.deg2rad(c) / 2)
            x, y = rho * np.sin(lam) - cx, -rho * np.cos(lam)
        else:
            k = np.sqrt(2 / (1 + np.cos(phi) * np.cos(lam)))
            x, y = k * np.cos(phi) * np.sin(lam) - cx, k * np.sin(phi)
        cases[name] = (proj, (x, y))
    for name, (proj, (x, y)) in cases.items():
        v, valid = vectors_of(proj, x.ravel(), y.ravel())
        want = truth
        if name == "lambert":
            want = np.moveaxis(P.unit(lat, np.clip(lo, -89, 89)), 0, -1)
        err = angle_between(v, want.reshape(-1, 3)).reshape(x.shape)
        ok = valid.reshape(x.shape)
        out[name] = [
            {"colatitude_deg": float(d), "max_error_rad": float(err[i][ok[i]].max()),
             "invalid": int((~ok[i]).sum())}
            for i, d in enumerate(colat)
        ]
    return out


def net_record(proj):
    pairs = [(i, j) for i in range(len(proj.faces2d)) for j in range(i + 1, len(proj.faces2d))]
    return {
        "faces2d": proj.faces2d,
        "faces3d": proj.faces3d,
        # Upstream's own test shrinks triangles by 0.94, so it lets slight
        # overlaps through; where faces overlap the first one wins.
        "overlapping_face_pairs": [
            [i, j] for i, j in pairs
            if P.triangles_overlap(proj.faces2d[i], proj.faces2d[j], shrink=1 - 1e-6)
        ],
    }


def points_group(ctx, out):
    write_tetra_points(ctx, out)
    record = {"tetra-rect": {"extent": ctx.tetra.extent, "classes": TETRA_CLASSES}}
    configs = configurations(ctx.solution("synthetic"))
    for i, name in enumerate(NAMES[1:]):
        record[name] = {"classes": MAP_CLASSES, "configurations": {}}
        for j, (config, (proj, params)) in enumerate(configs[name].items()):
            points, classes = map_points(name, proj, SEED + 100 * (i + 1) + j)
            if config != "rest":  # every 10th uniform point, and all the edge cases
                keep = (classes != 0) | (np.arange(len(classes)) % 10 == 0)
                points, classes = points[keep], classes[keep]
            vectors, valid = vectors_of(proj, points[:, 0], points[:, 1])
            stem = f"{name}_{config}"
            save(out / f"{stem}_points.npy", points)
            save(out / f"{stem}_class.npy", classes, "|u1")
            save(out / f"{stem}_valid.npy", valid, "|u1")
            save(out / f"{stem}_vectors.npy", vectors)
            entry = dict(params, extent=proj.extent, valid_count=int(valid.sum()))
            if name == "winkel-tripel":
                save(out / f"{stem}_residual.npy", proj.residual)
                # Points well inside the oval that Newton nevertheless lost.
                inside = classes == 2
                entry["just_inside_but_invalid"] = int((inside & ~valid).sum())
            if isinstance(proj, P.PolyhedralNet):
                entry.update(net_record(proj))
            record[name]["configurations"][config] = entry
    record["pole_precision"] = pole_precision()
    record["versions"] = versions()
    record["invalid_vector"] = [0.0, 0.0, 0.0]
    record["seed"] = SEED
    save_json(out / "manifest.json", record)


# --------------------------------------------------------------------------
# worlds/


def worlds_group(ctx, out):
    record = {}
    for name in WORLDS:
        rgb, land = ctx.world(name)
        save_png(out / f"{name}.png", rgb)
        save_png(out / f"{name}_land.png", land)
        record[name] = {
            "size": [land.shape[1], land.shape[0]],
            "land_area_fraction": testworld.area_fraction(land),
            "land_pixel_fraction": float(land.mean()),
        }
    record["versions"] = versions()
    save_json(out / "manifest.json", record)


# --------------------------------------------------------------------------
# lookup/

# name: (width, height). The fine one is as wide as the equator sweep's samples.
LOOKUP_MASKS = {"coarse": (16, 8), "fine": (1440, 3)}


def lookup_points(width, height, rng):
    """(lon, lat): every pixel centre and every place half way between two, past
    both ends of both, and places at random."""
    lon = -180.0 + np.arange(-3, 2 * width + 4) * (180.0 / width)
    lat = 90.0 - np.arange(-2, 2 * height + 3) * (90.0 / height)
    # Each longitude with a latitude, and each latitude with a longitude.
    n = max(len(lon), len(lat))
    grid = np.stack([np.resize(lon, n), np.resize(lat, n)], 1)
    across = np.stack([np.resize(lon[::7], len(lat) * 3), np.tile(lat, 3)], 1)
    at_random = rng.uniform([-540.0, -90.0], [540.0, 90.0], (500, 2))
    return np.concatenate([grid, across, at_random])


def lookup_group(ctx, out):
    rng = np.random.default_rng(SEED + 3)
    for name, (width, height) in LOOKUP_MASKS.items():
        land = rng.random((height, width)) < 0.5
        points = lookup_points(width, height, rng)
        base = R.BaseMap(np.zeros((height, width, 3), np.uint8), land)
        save(out / f"{name}_mask.npy", land, "|u1")
        save(out / f"{name}_points.npy", points)
        save(out / f"{name}_land.npy", base.land_at(points[:, 0], points[:, 1]), "|u1")


# --------------------------------------------------------------------------
# solver/


def sweep_record(s, key):
    costs = s[key]["cost"]
    entry = {k: v for k, v in s[key].items() if k != "cost"}
    entry["tied_at_minimum"] = int((costs == costs.min()).sum())
    return entry


def tetra_record(s, base):
    t = s["tetra-rect"]
    limits = t["dump"]["limits"]
    return {
        "quaternion": t["quaternion"],
        "cut": t["metrics"]["cut"],
        "shape_excess": t["metrics"]["land_shape_excess"],
        "misscaled": t["metrics"]["land_grossly_misscaled"],
        "limits_used": {"cut_max": limits[0], "gross_max": limits[1]},
        "trials": 40000, "refined": 32, "seed": 11081972,
        "metrics_land_pixel_total": int(base.land.sum()),
    }


def metric_quaternions(chosen):
    return np.array([[1.0, 0, 0, 0], PUBLISHED_QUAT, chosen,
                     *R.random_quaternions(97, seed=SEED + 2)])


def save_sweeps(s, world):
    save(world / "central_meridian_cost.npy", s["central_meridian"]["cost"])
    save(world / "hemisphere_meridian_cost.npy", s["hemisphere_meridian"]["cost"])
    save(world / "butterfly_cost.npy", s["butterfly"]["cost"])


def solver_group(ctx, out):
    record = {"versions": versions()}
    for name in WORLDS:
        s = ctx.solution(name)
        base = R.BaseMap(*ctx.world(name))
        d = s["tetra-rect"]["dump"]
        world = out / name

        # The samples come from the mesh and the seed alone, not from a world.
        samples = out / "samples"
        save(samples / "border_points.npy", d["border_points"])
        save(samples / "border_vectors.npy", d["border"])
        save(samples / "interior_pick.npy", d["pick"], "<i4")
        save(samples / "interior_points.npy", d["interior_points"])
        save(samples / "interior_vectors.npy", d["interior"])
        for key in ("anisotropy", "scale", "globe", "excess"):
            save(samples / f"interior_{key}.npy", d[key])
        save(samples / "interior_misscaled.npy", d["misscaled"], "|u1")

        chosen = s["tetra-rect"]["quaternion"]
        quats = metric_quaternions(chosen)
        save(world / "metric_quaternions.npy", quats)
        save(world / "metrics.npy", [d["metrics"](q) for q in quats])

        refined_q = np.array([q for q, _ in d["refined"]])
        refined_m = np.array([m for _, m in d["refined"]])
        initial_m = np.array([d["metrics"](q) for q in d["initial_quats"]])
        save(world / "tetra_initial_trials.npy", d["initial_trials"], "<i4")
        save(world / "tetra_initial_quaternions.npy", d["initial_quats"])
        save(world / "tetra_initial_metrics.npy", initial_m)
        save(world / "tetra_initial_penalised.npy",
             [d["penalised"](tuple(m)) for m in initial_m])
        save(world / "tetra_refined_quaternions.npy", refined_q)
        save(world / "tetra_refined_metrics.npy", refined_m)
        save_sweeps(s, world)
        dym = s["dymaxion"]
        save(world / "dymaxion_attitude_quaternions.npy", dym["attitude_quats"])
        save(world / "dymaxion_attitude_cost.npy", dym["attitude_cost"])
        save(world / "dymaxion_face_pairs.npy", dym["face_pairs"], "<i4")
        save(world / "dymaxion_face_pair_land.npy", dym["face_pair_land"])

        record[name] = {
            "tetra-rect": tetra_record(s, base),
            # winkel-tripel, equal-earth and lambert-polar share this one.
            "central_meridian": sweep_record(s, "central_meridian"),
            "hemisphere_meridian": sweep_record(s, "hemisphere_meridian"),
            "equator_land_fraction": s["equator_land"],
            "butterfly": sweep_record(s, "butterfly"),
            "dymaxion": {
                "trials": 1500, "seed": 20240815,
                "chosen": dym["net"],
                "shortlist": dym["shortlist"],
                "edges": dym["edges"],
            },
        }
    save_json(out / "manifest.json", record)


def solver_worlds_group(ctx, out, names):
    """The chosen orientations on each test world. The samples are those of
    solver/samples/, and only what differs between worlds is kept."""
    for name in names:
        s = ctx.solution(name)
        base = R.BaseMap(*ctx.world(name))
        world = out / name
        quats = metric_quaternions(s["tetra-rect"]["quaternion"])
        metrics = s["tetra-rect"]["dump"]["metrics"]
        save(world / "metric_quaternions.npy", quats)
        save(world / "metrics.npy", [metrics(q) for q in quats])
        save_sweeps(s, world)
        save_json(world / "manifest.json", {
            "versions": versions(),
            "mask_sha256": sha256(world_files(name)[1]),
            "tetra-rect": tetra_record(s, base),
            "central_meridian": sweep_record(s, "central_meridian"),
            "hemisphere_meridian": sweep_record(s, "hemisphere_meridian"),
            "equator_land_fraction": s["equator_land"],
            "butterfly": sweep_record(s, "butterfly"),
            "dymaxion": {"trials": 1500, "seed": 20240815, "chosen": s["dymaxion"]["net"]},
        })
        del ctx._solutions[name], ctx._worlds[name]
        print(f"solved {name}", flush=True)


# --------------------------------------------------------------------------
# seed-stats/


def limit_tier(limits):
    return 1 + [0.11, 0.11 * 1.3, 1.0].index(limits[0])


def tetra_run(base, seed, standard):
    dump = {}
    quat, m = R.best_tetrahedron_attitude(
        base, seed=seed, dump=dump, projection=P.SmoothTetrahedralRectangle)
    cut, shape, gross = standard(quat)
    return {
        "quaternion": quat, "cut": m["cut"], "shape_excess": m["land_shape_excess"],
        "misscaled": m["land_grossly_misscaled"], "tier": limit_tier(dump["limits"]),
        # The same answer scored on solver/samples/, a yardstick common to all.
        "on_standard_samples": {"cut": cut, "shape_excess": shape, "misscaled": gross},
    }


def dymaxion_run(base, seed):
    shortlist = []
    quat, _, _ = R.best_dymaxion(base, trials=1500, dump=shortlist, seed=seed)
    d = next(d for d in shortlist if np.array_equal(d["quaternion"], quat))
    return {k: d[k] for k in ("quaternion", "torn", "fill", "choice_score", "edge_land",
                              "tree_parent", "angle")}


def seed_medians(record):
    out = {}
    tetra = [r for r in record["tetra-rect"].values()]
    if tetra:
        out["tetra-rect"] = {k: float(np.median([r[k] for r in tetra]))
                             for k in ("cut", "shape_excess", "misscaled", "tier")}
        out["tetra-rect"]["on_standard_samples"] = {
            k: float(np.median([r["on_standard_samples"][k] for r in tetra]))
            for k in ("cut", "shape_excess", "misscaled")}
    if record["dymaxion"]:
        out["dymaxion"] = {k: float(np.median([r[k] for r in record["dymaxion"].values()]))
                           for k in ("torn", "fill", "choice_score")}
    return out


@cache
def seed_world(name):
    """(BaseMap, metrics on the samples of solver/samples/), once per process."""
    base = R.BaseMap(*load_world(name))
    dump = {}
    R.best_tetrahedron_attitude(  # only for the samples
        base, trials=1, dump=dump, projection=P.SmoothTetrahedralRectangle)
    return base, dump["metrics"]


def seed_job(name, kind, seed):
    """One search, as plain JSON values. Depends on nothing but its arguments."""
    base, standard = seed_world(name)
    result = tetra_run(base, seed, standard) if kind == "tetra-rect" else dymaxion_run(base, seed)
    return json.loads(json.dumps(result, default=lambda o: o.tolist()))


def run_jobs(jobs, workers):
    """(job, result) as each finishes."""
    if workers == 1:
        for job in jobs:
            yield job, seed_job(*job)
        return
    with ProcessPoolExecutor(workers) as pool:
        futures = {pool.submit(seed_job, *job): job for job in jobs}
        for future in as_completed(futures):
            yield futures[future], future.result()


def seed_stats_group(ctx, out, names, workers=1):
    """The randomised searches over ten seeds, for the port to compare medians
    against. Saved as each run finishes, and runs on file are not repeated."""
    kinds = {"tetra-rect": TETRA_SEEDS, "dymaxion": DYMAXION_SEEDS}
    masks = {name: sha256(world_files(name)[1]) for name in names}
    done = {}  # (mask, kind, seed) -> result; the two Earths share a mask
    for name in names:
        path = out / f"{name}.json"
        record = json.loads(path.read_text()) if path.exists() else {}
        if record.get("mask_sha256") == masks[name] and record.get("versions") == versions():
            for kind in kinds:
                for seed, result in record[kind].items():
                    done[masks[name], kind, int(seed)] = result

    def write(name):
        # Always assembled in seed order, however the runs finished.
        record = {"versions": versions(), "mask_sha256": masks[name]}
        for kind, seeds in kinds.items():
            record[kind] = {str(s): done[masks[name], kind, s]
                            for s in seeds if (masks[name], kind, s) in done}
        record["median"] = seed_medians(record)
        save_json(out / f"{name}.json", record)

    jobs = {}
    for name in names:
        for kind, seeds in kinds.items():
            for seed in seeds:
                key = (masks[name], kind, seed)
                if key not in done:
                    jobs.setdefault(key, (name, kind, seed))
    for name in names:
        if any((masks[name], k, s) in done for k, seeds in kinds.items() for s in seeds):
            write(name)
    keys = {job: key for key, job in jobs.items()}
    for job, result in run_jobs(list(jobs.values()), workers):
        done[keys[job]] = result
        for name in names:
            if masks[name] == keys[job][0]:
                write(name)
        print(f"{job[0]}: {job[1]} seed {job[2]}", flush=True)


# --------------------------------------------------------------------------
# renders/


def renders_group(ctx, out):
    record = {"versions": versions(), "width": RENDER_WIDTH, "supersample": 2}
    for world in WORLDS:
        base = R.BaseMap(*ctx.world(world))
        solution = ctx.solution(world)
        for name in NAMES:
            proj = projection(name, solution)
            for suffix, graticule in (("", 30.0), ("_plain", None)):
                img = R.render_fixed(proj, base, RENDER_WIDTH, supersample=2, graticule=graticule)
                save_png(out / world / f"{name}{suffix}.png", img)
            record.setdefault(world, {})[name] = {
                "extent": proj.extent, "size": [img.shape[1], img.shape[0]]}
    save_json(out / "manifest.json", record)


def land_of(name, quat):
    """What of a test world's land a map turned by `quat` shows, and the share
    of the globe that is land."""
    _, mask = load_world(name)
    base = R.BaseMap(np.zeros((*mask.shape, 3), np.uint8), mask)

    def counts(v):
        lon, lat = P.to_lonlat(P.rotate(v.reshape(-1, 3), np.array(quat)))
        return base.land_at(lon, lat).reshape(v.shape[:-1])

    # Each row of the mask weighs as the cosine of its latitude.
    row = np.cos(np.radians(90.0 - (np.arange(mask.shape[0]) + 0.5) / mask.shape[0] * 180.0))
    return counts, float((row @ mask.sum(axis=1)) / (row.sum() * mask.shape[1]))


def measures_group(ctx, out):
    """Goldberg and Gott's six, by measures.py: at single places of the
    tetrahedral rectangle, over all of it, and over the land of test worlds."""
    proj = P.SmoothTetrahedralRectangle()

    def vectors(p):
        return proj.vectors(p[:, 0], p[:, 1])[0]

    width = float(np.sqrt(3.0))
    rng = np.random.default_rng(SEED + 7)
    points = rng.uniform([0.0, 0.0], [width, 1.0], (200, 2))
    # And some close to a vertex inside the map, where it is a cone.
    turn = rng.uniform(0, 2 * np.pi, 40)
    reach = np.repeat([0.03, 0.06], 20)
    vertex = np.array([width / 4, 0.25])
    near = vertex + reach[:, None] * np.stack([np.cos(turn), np.sin(turn)], axis=1)
    points = np.concatenate([points, near])
    here = M.local(vectors, points, 256)
    save(out / "points.npy", points)
    columns = ["area", "isotropy", "size", "flexion", "skewness"]
    save(out / "local.npy", np.stack([here[c] for c in columns], axis=1))

    survey = M.Survey(vectors, (0.0, width, 0.0, 1.0), 180, 24, 1_000_000, SEED + 8)
    record = {"versions": versions(), "local_columns": columns, "globe": survey.measures(),
              "land": []}
    for name in ["vesper", "earth-natural-earth"]:
        for quat in [[1.0, 0.0, 0.0, 0.0], PUBLISHED_QUAT]:
            counts, share = land_of(name, quat)
            record["land"].append({"world": name, "quaternion": quat, "share": share,
                                   **survey.measures(counts, share)})
    save_json(out / "manifest.json", record)


def renders_worlds_group(ctx, out):
    record = {"versions": versions(), "width": RENDER_WIDTH, "supersample": 2}
    for name in WORLD_RENDERS:
        solved = FIXTURES / "solver-worlds" / name / "manifest.json"
        quat = json.loads(solved.read_text())["tetra-rect"]["quaternion"]
        proj = P.SmoothTetrahedralRectangle(verts=P.rotate(P.tetrahedron()[0], np.array(quat)))
        img = R.render_fixed(proj, R.BaseMap(*ctx.world(name)), RENDER_WIDTH, supersample=2)
        save_png(out / f"{name}_tetra-rect.png", img)
        record[name] = {"quaternion": quat, "size": [img.shape[1], img.shape[0]]}
    save_json(out / "manifest.json", record)


GROUPS = {
    "mesh": mesh_group,
    "points": points_group,
    "worlds": worlds_group,
    "lookup": lookup_group,
    "solver": solver_group,
    "renders": renders_group,
    "measures": measures_group,
    "solver-worlds": solver_worlds_group,
    "renders-worlds": renders_worlds_group,
    "seed-stats": seed_stats_group,
}
PER_WORLD = {"solver-worlds", "seed-stats"}
SLOW = {"seed-stats"}  # only when asked for


# --------------------------------------------------------------------------


def generate(root, names, worlds=TEST_WORLDS, ctx=None, jobs=1):
    ctx = ctx or Context()
    for name in names:
        out = root / name
        if name == "seed-stats":  # resumes, so nothing is removed
            seed_stats_group(ctx, out, worlds, jobs)
        elif name in PER_WORLD:
            for world in worlds:
                shutil.rmtree(out / world, ignore_errors=True)  # no stale files
            GROUPS[name](ctx, out, worlds)
        else:
            shutil.rmtree(out, ignore_errors=True)
            GROUPS[name](ctx, out)
        print(f"wrote {name}/", flush=True)


def differences(expected, actual, names, worlds=TEST_WORLDS):
    """Files that differ between two fixture trees, within the named groups."""
    out = []
    for name in names:
        def files(root):
            found = {p.relative_to(root).as_posix()
                     for p in (root / name).rglob("*") if p.is_file()}
            if name in PER_WORLD:  # only the worlds that were asked for
                found = {f for f in found
                         if Path(f).parts[1].removesuffix(".json") in worlds}
            return found

        a, b = files(expected), files(actual)
        out += [f"not committed: {f}" for f in sorted(b - a)]
        out += [f"no longer generated: {f}" for f in sorted(a - b)]
        out += [f"differs: {f}" for f in sorted(a & b)
                if not filecmp.cmp(expected / f, actual / f, shallow=False)]
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--only", action="append", choices=GROUPS, metavar="GROUP",
                    help=f"one of {', '.join(GROUPS)}; may be repeated")
    ap.add_argument("--world", action="append", choices=TEST_WORLDS, metavar="WORLD",
                    help="limit solver-worlds and seed-stats to these")
    ap.add_argument("--jobs", type=int, default=1, metavar="N",
                    help="processes for seed-stats; the output does not depend on it")
    ap.add_argument("--check", action="store_true",
                    help="regenerate elsewhere and compare byte for byte")
    args = ap.parse_args()
    names = args.only or [g for g in GROUPS if g not in SLOW]
    worlds = args.world or TEST_WORLDS
    if not args.check:
        generate(FIXTURES, names, worlds, jobs=args.jobs)
        return
    with tempfile.TemporaryDirectory() as tmp:
        generate(Path(tmp), names, worlds, jobs=args.jobs)
        bad = differences(FIXTURES, Path(tmp), names, worlds)
    if bad:
        print("\n".join(bad))
        sys.exit(1)
    print("fixtures are identical")
    skipped = [g for g in GROUPS if g not in names]
    if skipped:
        print(f"not checked: {', '.join(skipped)}")


if __name__ == "__main__":
    main()
