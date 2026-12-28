"""Goldberg and Gott's measures of Winkel tripel, Equal Earth, the two Lambert
hemispheres, the butterfly and the Dymaxion in its standard net, over the whole
globe, from their **forward** formulae and random places on the globe.

A second way of working them out for the Rust to be held to: the Rust has only
the inverses and a grid on the map. `crates/mapalicious/tests/projections.rs`
and `tests/nets.rs` hold what this prints. Run it with

    uv run --project tools/reference python -I tools/reference/measures_forward.py
"""

from __future__ import annotations

import sys

import numpy as np

# Only for the nets' geometry: their faces, not their inverses.
sys.path.insert(0, __file__.rsplit("/", 1)[0])
sys.dont_write_bytecode = True
import projections as P  # noqa: E402

C1 = 2 / np.pi  # cosine of Winkel's standard parallel
EE = (1.340264, -0.081106, 0.000893, 0.003796)
M = np.sqrt(3) / 2
# The step along a great circle, in radians.
ARC = 1e-4
# A step longer than this on the map has jumped a cut.
JUMP = 0.3
BATCH = 200_000


def lonlat(v):
    return np.arctan2(v[:, 0], v[:, 2]), np.arcsin(np.clip(v[:, 1], -1, 1))


def winkel(v):
    lon, lat = lonlat(v)
    a = np.arccos(np.cos(lat) * np.cos(lon / 2))
    s = np.where(a < 1e-9, 1, np.sin(a) / np.where(a == 0, 1, a))
    return np.stack(
        [(lon * C1 + 2 * np.cos(lat) * np.sin(lon / 2) / s) / 2, (lat + np.sin(lat) / s) / 2], 1
    )


def equal_earth(v):
    lon, lat = lonlat(v)
    t = np.arcsin(M * np.sin(lat))
    a1, a2, a3, a4 = EE
    y = t * (a1 + a2 * t**2 + a3 * t**6 + a4 * t**8)
    dy = a1 + 3 * a2 * t**2 + 7 * a3 * t**6 + 9 * a4 * t**8
    return np.stack([lon * np.cos(t) / (M * dy), y], 1)


def lambert(v, side):
    """The disc on the right for places in `side` > 0, else the left, each
    point staying with its disc through the differences."""
    s = np.where(side > 0, 1.0, -1.0)
    k = np.sqrt(2 / (1 + np.clip(s * v[:, 2], -1 + 1e-12, 1)))
    middle = np.sqrt(2) * 1.06  # half a gap of 0.12 radii past the radius
    return np.stack([s * middle + k * s * v[:, 0], k * v[:, 1]], 1)


class Net:
    """The forward gnomonic projection onto a net's faces, and which pairs of
    faces the map runs on between: those whose shared vertices are drawn at the
    same places."""

    def __init__(self, faces2d, faces3d):
        self.flat, ball = np.array(faces2d), np.array(faces3d)
        self.solve = np.linalg.inv(np.transpose(ball, (0, 2, 1)))
        self.normal = ball.sum(axis=1)
        self.normal /= np.linalg.norm(self.normal, axis=1, keepdims=True)
        count = len(ball)
        self.joined = np.eye(count, dtype=bool)
        torn = {}
        for i in range(count):
            for a in range(3):
                for j in range(count):
                    for b in range(3):
                        if i == j:
                            continue

                        def same(x, y):
                            return np.allclose(ball[i][x], ball[j][y])

                        def here(x, y):
                            return np.allclose(self.flat[i][x], self.flat[j][y])

                        p, q = a, (a + 1) % 3
                        for r, t in ((b, (b + 1) % 3), ((b + 1) % 3, b)):
                            if same(p, r) and same(q, t):
                                if here(p, r) and here(q, t):
                                    self.joined[i, j] = True
                                else:
                                    arc = np.arccos(np.clip(ball[i][p] @ ball[i][q], -1, 1))
                                    key = tuple(sorted(np.round(ball[i][[p, q]], 9).tolist()))
                                    torn[str(key)] = arc
        self.cuts = sum(torn.values()) / (4 * np.pi)

    def face(self, v):
        return np.argmax(v @ self.normal.T, axis=1)

    def __call__(self, v, _keep=None):
        face = self.face(v)
        w = np.einsum("nij,nj->ni", self.solve[face], v)
        w /= w.sum(axis=1, keepdims=True)
        return np.einsum("ni,nij->nj", w, self.flat[face])


def butterfly():
    return Net(*P.butterfly_net(P.octahedron(0.0), join_index=1))


def dymaxion():
    """The band's ten faces in a level strip from longitude -180 eastward, and
    the caps on it."""
    tree = [-1, 6, 7, 8, 9, 0, 10, 11, 12, 13, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]
    faces2d, faces3d = P.unfold(*P.icosahedron(), tree, 0)
    angle = 4 * np.pi / 3
    turn = np.array([[np.cos(angle), -np.sin(angle)], [np.sin(angle), np.cos(angle)]])
    return Net([f @ turn.T for f in faces2d], faces3d)


def random_vectors(rng, n):
    v = rng.normal(size=(n, 3))
    return v / np.linalg.norm(v, axis=1, keepdims=True)


def short(a, b):
    return np.hypot(*(a - b).T) < JUMP


def measure(forward, seed=1, batches=20, pair_batches=10, net=None, arc=ARC):
    """`forward(v, keep)` maps vectors; `keep` are the places a disc is chosen
    by. With a `net`, a step is good if the map runs on across it, whatever its
    length, and shapes and sizes are taken where it stays on one face: a step
    over a fold then puts the turn there into flexion and skewness."""
    rng = np.random.default_rng(seed)
    flexion, skewness, isotropy, area, distance = [], [], [], [], []
    for _ in range(batches):
        v = random_vectors(rng, BATCH)
        t = np.cross(v, random_vectors(rng, BATCH))
        t /= np.linalg.norm(t, axis=1, keepdims=True)

        def moved(t, d):
            return np.cos(d) * v + np.sin(d) * t

        def walk(t, d):
            return forward(moved(t, d), v[:, 2])

        def runs_on(t):
            faces = [net.face(moved(t, d)) for d in (-arc, 0.0, arc)]
            on = net.joined[faces[0], faces[1]] & net.joined[faces[1], faces[2]]
            return on, (faces[0] == faces[1]) & (faces[1] == faces[2])

        back, here, ahead = (walk(t, d) for d in (-arc, 0.0, arc))
        velocity = (ahead - back) / (2 * arc)
        acceleration = (ahead - 2 * here + back) / arc**2
        speed = (velocity**2).sum(1)
        ok = short(ahead, here) & short(here, back)
        one_face = True
        if net:
            ok, one_face = runs_on(t)
        cross = velocity[:, 0] * acceleration[:, 1] - velocity[:, 1] * acceleration[:, 0]
        flexion.append((np.abs(cross) / speed)[ok])
        skewness.append((np.abs((velocity * acceleration).sum(1)) / speed)[ok])

        u = np.cross(v, t)
        behind, beside = walk(u, -arc), walk(u, arc)
        other = (beside - behind) / (2 * arc)
        two = ok & short(beside, behind)
        if net:
            two = one_face & runs_on(u)[1]
        axes = np.linalg.svd(np.stack([velocity, other], 2)[two], compute_uv=False)
        isotropy.append(np.log(axes[:, 0] / axes[:, 1]))
        area.append(np.log(axes[:, 0] * axes[:, 1]))
    for _ in range(pair_batches):
        a, b = random_vectors(rng, BATCH), random_vectors(rng, BATCH)
        on_map = np.linalg.norm(forward(a, a[:, 2]) - forward(b, b[:, 2]), axis=1)
        on_globe = np.arctan2(np.linalg.norm(np.cross(a, b), axis=1), (a * b).sum(1))
        distance.append(np.log(on_map / on_globe))
    f, s, i, a, d = map(np.concatenate, (flexion, skewness, isotropy, area, distance))
    return {
        "isotropy": np.sqrt((i**2).mean()),
        "area": a.std(),
        "flexion": f.mean(),
        "skewness": s.mean(),
        "distance": d.std(),
    }


if __name__ == "__main__":
    for name, forward in [
        ("winkel-tripel", lambda v, _: winkel(v)),
        ("equal-earth", lambda v, _: equal_earth(v)),
        ("lambert", lambert),
    ]:
        print(name, " ".join(f"{k} {x:.4f}" for k, x in measure(forward).items()))
    for name, net in [("butterfly", butterfly()), ("dymaxion", dymaxion())]:
        # Longer steps, so that enough of them cross a fold to tell its share.
        found = measure(net, batches=60, net=net, arc=1e-3)
        found["cuts"] = net.cuts
        print(name, " ".join(f"{k} {x:.4f}" for k, x in found.items()))
