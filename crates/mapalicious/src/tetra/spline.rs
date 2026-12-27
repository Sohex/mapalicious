//! The quartic box spline of the triangular lattice: a surface with continuous
//! curvature that follows a table of control points, with all the lattice's
//! symmetries. It is Loop's subdivision surface away from odd vertices.

/// The twelve nodes a triangle's patch depends on, as lattice offsets from the
/// first of its corners `(0, 0)`, `(1, 0)` and `(0, 1)`: the corners, the node
/// across each side, and two beyond each corner.
pub(crate) const STENCIL: [(i32, i32); 12] = [
    (0, 0),
    (1, 0),
    (0, 1),
    (1, -1),
    (-1, 1),
    (1, 1),
    (-1, 0),
    (0, -1),
    (2, 0),
    (2, -1),
    (0, 2),
    (-1, 2),
];

/// The weight of each node of [`STENCIL`] at the point with barycentric
/// coordinates `u`, `v`, `w` on the three corners.
#[allow(
    clippy::many_single_char_names,
    reason = "barycentric coordinates and powers"
)]
pub(super) fn weights(u: f64, v: f64, w: f64) -> [f64; 12] {
    // A corner, `a` being the coordinate that is 1 there.
    let corner = |a: f64, b: f64, c: f64| {
        let (s, p) = (b + c, b * c);
        // In the sum and product of the other two, which it is symmetric in.
        let low = s * s * (s * s + 2.0 * p) + 2.0 * p * p;
        a * (a * (a * (6.0 * a + 24.0 * s) + 24.0 * s * s + 12.0 * p)
            + 8.0 * s * s * s
            + 12.0 * s * p)
            + low
    };
    // The node across the side joining the corners of `a` and `b`.
    let across = |a: f64, b: f64, c: f64| {
        let (a2, b2, p) = (a * a, b * b, a * b);
        a2 * a2
            + b2 * b2
            + p * (6.0 * (a2 + b2) + 12.0 * p)
            + c * (2.0 * (a2 * a + b2 * b) + 6.0 * p * (a + b))
    };
    // A node beyond the corner of `a`, in line with a side from it; `other` is
    // the coordinate of the corner not on that side.
    let outer = |a: f64, other: f64| a * a * a * (a + 2.0 * other);
    [
        corner(u, v, w),
        corner(v, w, u),
        corner(w, u, v),
        across(u, v, w),
        across(u, w, v),
        across(v, w, u),
        outer(u, w),
        outer(u, v),
        outer(v, w),
        outer(v, u),
        outer(w, v),
        outer(w, u),
    ]
    .map(|weight| weight * (1.0 / 12.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where node `(i, j)` is in the plane.
    fn place((i, j): (i32, i32)) -> [f64; 2] {
        [
            f64::from(i) + f64::from(j) / 2.0,
            f64::from(j) * 3f64.sqrt() / 2.0,
        ]
    }

    fn points() -> impl Iterator<Item = [f64; 3]> {
        (0..=10).flat_map(|i| {
            (0..=10 - i).map(move |j| [10 - i - j, i, j].map(|c| f64::from(c) / 10.0))
        })
    }

    #[track_caller]
    fn near(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-14, "{got} != {want}");
    }

    /// A box spline reproduces constants and planes, and spreads each node as a
    /// bell of variance a quarter of the lattice step squared along every line.
    #[test]
    fn moments_are_those_of_the_box_spline() {
        for [u, v, w] in points() {
            let weights = weights(u, v, w);
            let at = [v + w / 2.0, w * 3f64.sqrt() / 2.0];
            let sum = |f: &dyn Fn([f64; 2]) -> f64| {
                STENCIL
                    .iter()
                    .zip(weights)
                    .map(|(&node, weight)| weight * f(place(node)))
                    .sum::<f64>()
            };
            near(sum(&|_| 1.0), 1.0);
            near(sum(&|p| p[0]), at[0]);
            near(sum(&|p| p[1]), at[1]);
            near(sum(&|p| (p[0] - at[0]).powi(2)), 0.25);
            near(sum(&|p| (p[1] - at[1]).powi(2)), 0.25);
            near(sum(&|p| (p[0] - at[0]) * (p[1] - at[1])), 0.0);
            assert!(weights.iter().all(|&w| w >= 0.0), "{u} {v} {w}");
        }
    }

    /// Turning or mirroring the triangle carries each node's weight with it.
    #[test]
    fn the_weights_have_the_triangles_symmetries() {
        let weight = |node: (i32, i32), at: [f64; 3]| {
            let n = STENCIL.iter().position(|&s| s == node).expect("a node");
            weights(at[0], at[1], at[2])[n]
        };
        for [u, v, w] in points() {
            for &(i, j) in &STENCIL {
                // A third of a turn takes corner u to v to w.
                near(weight((i, j), [u, v, w]), weight((1 - i - j, i), [w, u, v]));
                // The mirror swapping v and w.
                near(weight((i, j), [u, v, w]), weight((j, i), [u, w, v]));
            }
        }
    }

    /// At a corner: the node itself half, and its six neighbours a twelfth each.
    #[test]
    fn a_corner_is_the_loop_limit_point() {
        let got = weights(1.0, 0.0, 0.0);
        let ring = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)];
        for (node, weight) in STENCIL.iter().zip(got) {
            let want = if *node == (0, 0) {
                0.5
            } else if ring.contains(node) {
                1.0 / 12.0
            } else {
                0.0
            };
            near(weight, want);
        }
    }
}
