"""Goldberg and Gott's measures of Winkel tripel, Equal Earth and the two
Lambert hemispheres, over the whole globe, from their **forward** formulae and
random places on the globe.

A second way of working them out for the Rust to be held to: the Rust has only
the inverses and a grid on the map. `crates/mapalicious/tests/projections.rs`
holds what this prints. Run it with

    uv run --project tools/reference python -I tools/reference/measures_forward.py
"""

from __future__ import annotations

import numpy as np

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


def random_vectors(rng, n):
    v = rng.normal(size=(n, 3))
    return v / np.linalg.norm(v, axis=1, keepdims=True)


def short(a, b):
    return np.hypot(*(a - b).T) < JUMP


def measure(forward, seed=1, batches=20, pair_batches=10):
    """`forward(v, keep)` maps vectors; `keep` are the places a disc is chosen
    by."""
    rng = np.random.default_rng(seed)
    flexion, skewness, isotropy, area, distance = [], [], [], [], []
    for _ in range(batches):
        v = random_vectors(rng, BATCH)
        t = np.cross(v, random_vectors(rng, BATCH))
        t /= np.linalg.norm(t, axis=1, keepdims=True)

        def walk(t, d):
            return forward(np.cos(d) * v + np.sin(d) * t, v[:, 2])

        back, here, ahead = (walk(t, d) for d in (-ARC, 0.0, ARC))
        velocity = (ahead - back) / (2 * ARC)
        acceleration = (ahead - 2 * here + back) / ARC**2
        speed = (velocity**2).sum(1)
        ok = short(ahead, here) & short(here, back)
        cross = velocity[:, 0] * acceleration[:, 1] - velocity[:, 1] * acceleration[:, 0]
        flexion.append((np.abs(cross) / speed)[ok])
        skewness.append((np.abs((velocity * acceleration).sum(1)) / speed)[ok])

        u = np.cross(v, t)
        behind, beside = walk(u, -ARC), walk(u, ARC)
        other = (beside - behind) / (2 * ARC)
        two = ok & short(beside, behind)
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
