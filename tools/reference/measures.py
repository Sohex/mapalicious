"""Goldberg and Gott's six measures (arXiv astro-ph/0608501), worked out the
way the paper does: each great circle is walked in small steps, the points of
the map it passes are found, and their differences give the velocity and
acceleration on the map.

A second implementation for the Rust to be held to, sharing nothing with it but
the definitions. The Rust never finds a map point: it works from derivatives of
the inverse alone. A projection here is its inverse, `vectors(points)`, from
`(n, 2)` plane points to `(n, 3)` unit vectors, which must answer a little
beyond the map's border.
"""

from __future__ import annotations

import numpy as np

# The step along a great circle, in radians.
ARC = 1e-4
# The half step in the plane for the map's Jacobian, which only has to be good
# enough for Newton's method to converge.
PLANE = 1e-6


def jacobian(vectors, p):
    """`(n, 3, 2)`: the vector's derivatives along x and y."""
    columns = [(vectors(p + d) - vectors(p - d)) / (2 * PLANE)
               for d in (np.array([PLANE, 0.0]), np.array([0.0, PLANE]))]
    return np.stack(columns, axis=-1)


def tangents(v):
    """East and north at each vector, y being north."""
    east = np.cross([0.0, 1.0, 0.0], v)
    east /= np.linalg.norm(east, axis=-1, keepdims=True)
    return east, np.cross(v, east)


def local(vectors, p, directions):
    """For each plane point: the vector there, the area of the globe for each
    area of the plane, ln(a / b), ln(a b), and the flexion and skewness averaged
    over `directions` directions spread over half a turn from due east."""
    v = vectors(p)
    j = jacobian(vectors, p)
    # From a small step on the globe to the step in the plane that makes it.
    back = np.linalg.pinv(j)
    east, north = tangents(v)
    # Plane lengths per globe length along the axes of the ellipse, a and b.
    frame = back @ np.stack([east, north], axis=-1)
    a, b = np.linalg.svd(frame, compute_uv=False).T

    def walk(t, arc):
        """The plane points `arc` along the great circles that leave along t."""
        goal = np.cos(arc) * v + np.sin(arc) * t
        at = p + arc * np.einsum("nij,nj->ni", back, t)
        for _ in range(3):
            at = at - np.einsum("nij,nj->ni", back, vectors(at) - goal)
        return at

    flexion = np.zeros(len(p))
    skewness = np.zeros(len(p))
    for k in range(directions):
        turn = np.pi * k / directions
        t = np.cos(turn) * east + np.sin(turn) * north
        ahead, behind = walk(t, ARC), walk(t, -ARC)
        speed = (ahead - behind) / (2 * ARC)
        change = (ahead - 2 * p + behind) / ARC**2
        square = (speed**2).sum(axis=1)
        flexion += np.abs(speed[:, 0] * change[:, 1] - speed[:, 1] * change[:, 0]) / square
        skewness += np.abs((speed * change).sum(axis=1)) / square
    return {
        "vector": v,
        "area": 1.0 / (a * b),
        "isotropy": np.log(a / b),
        "size": np.log(a * b),
        "flexion": flexion / directions,
        "skewness": skewness / directions,
    }


def grid(extent, rows):
    """The middles of near-square cells over the box, and a cell's area."""
    x0, x1, y0, y1 = extent
    columns = round(rows * (x1 - x0) / (y1 - y0))
    x = x0 + (np.arange(columns) + 0.5) / columns * (x1 - x0)
    y = y0 + (np.arange(rows) + 0.5) / rows * (y1 - y0)
    points = np.stack(np.meshgrid(x, y), axis=-1).reshape(-1, 2)
    return points, (x1 - x0) / columns * (y1 - y0) / rows


def pairs(vectors, extent, count, seed):
    """Random pairs of places: their vectors, what each pair counts for, and ln
    of the distance on the map over that on the globe."""
    x0, x1, y0, y1 = extent
    rng = np.random.default_rng(seed)
    p = rng.uniform([x0, y0], [x1, y1], (2, count, 2))

    def area(at):
        j = jacobian(vectors, at)
        metric = np.swapaxes(j, 1, 2) @ j
        return np.sqrt(np.linalg.det(metric))

    v, w = vectors(p[0]), vectors(p[1])
    globe = 2 * np.arcsin(np.minimum(np.linalg.norm(v - w, axis=1) / 2, 1.0))
    ratio = np.log(np.linalg.norm(p[0] - p[1], axis=1) / globe)
    return np.stack([v, w]), area(p[0]) * area(p[1]), ratio


def perimeter(vectors, extent, count):
    """For a map whose whole border is its cuts, which shows each twice: the
    middles of small pieces of the border, and the length of cut each stands
    for."""
    x0, x1, y0, y1 = extent
    corners = np.array([[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]])
    middles, lengths = [], []
    for start, end in zip(corners[:-1], corners[1:]):
        edges = start + np.linspace(0.0, 1.0, count + 1)[:, None] * (end - start)
        v = vectors(edges)
        middles.append(vectors((edges[1:] + edges[:-1]) / 2))
        lengths.append(np.linalg.norm(np.diff(v, axis=0), axis=1) / 2)
    return np.concatenate(middles), np.concatenate(lengths)


class Survey:
    """A projection looked over, ready to be measured."""

    def __init__(self, vectors, extent, rows, directions, pair_count, seed):
        points, cell = grid(extent, rows)
        self.places = local(vectors, points, directions)
        self.places["area"] = self.places["area"] * cell
        self.pairs = pairs(vectors, extent, pair_count, seed)
        self.cuts = perimeter(vectors, extent, 4000)

    def measures(self, counts=None, share=1.0):
        """The six, over what `counts(vectors)` says to count, `share` of the
        globe."""
        counts = counts or (lambda v: np.ones(v.shape[:-1], bool))
        here = counts(self.places["vector"])
        area = self.places["area"][here]
        mean = lambda name, f=lambda x: x: np.average(f(self.places[name][here]), weights=area)
        ends, weight, ratio = self.pairs
        both = counts(ends[0]) & counts(ends[1])
        over_pairs = lambda x: np.average(x[both], weights=weight[both])
        middles, lengths = self.cuts
        return {
            "isotropy": np.sqrt(mean("isotropy", np.square)),
            "area": np.sqrt(mean("size", np.square) - mean("size") ** 2),
            "flexion": mean("flexion"),
            "skewness": mean("skewness"),
            "distance": np.sqrt(over_pairs(ratio**2) - over_pairs(ratio) ** 2),
            "cuts": lengths[counts(middles)].sum() / (4 * np.pi * share),
        }
