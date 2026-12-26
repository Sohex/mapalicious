//! The tetrahedral rectangle's properties.

// Plane coordinates, lattice coordinates and vectors have one-letter names.
#![allow(clippy::many_single_char_names)]

mod support;

use mapalicious::{Extent, Projection, TetraRect};
use proptest::prelude::*;
use std::sync::LazyLock;

const SQRT_3: f64 = 1.732_050_807_568_877_2;

/// Sub-triangles along a face's side.
const N: i32 = 16;

static MAP: LazyLock<TetraRect> = LazyLock::new(TetraRect::new);

fn at(x: f64, y: f64) -> [f64; 3] {
    MAP.inverse(x, y)
        .unwrap_or_else(|| panic!("({x}, {y}) is on the map"))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = length(v);
    v.map(|c| c / n)
}

/// The 4 x 256 spherical triangles the faces are cut into, each anticlockwise
/// seen from outside, built from the Python's mesh.
fn sphere_triangles() -> Vec<[[f64; 3]; 3]> {
    let ijk = support::read_i32("mesh/face_vertices_ijk.npy");
    let weights = support::read_f64("mesh/face_weights.npy");
    let corners = support::read_f64("mesh/tetrahedron_vertices.npy");
    let corners = corners.data.as_chunks::<3>().0;
    let mut out = Vec::new();
    for face in [[0, 1, 2], [0, 2, 3], [0, 3, 1], [1, 3, 2]] {
        let vertex = |i: i32, j: i32| {
            let key = [i, j, N - i - j];
            let m = ijk.data.as_chunks::<3>().0.iter().position(|v| *v == key);
            let w = &weights.data.as_chunks::<3>().0[m.unwrap()];
            unit(std::array::from_fn(|axis| {
                (0..3).map(|c| w[c] * corners[face[c]][axis]).sum()
            }))
        };
        let mut push = |a, b, c| {
            let outward = dot(cross(sub(b, a), sub(c, a)), a) > 0.0;
            out.push(if outward { [a, b, c] } else { [a, c, b] });
        };
        for i in 0..N {
            for j in 0..N - i {
                push(vertex(i + 1, j), vertex(i, j + 1), vertex(i, j));
                if i + j <= N - 2 {
                    push(vertex(i + 1, j + 1), vertex(i + 1, j), vertex(i, j + 1));
                }
            }
        }
    }
    out
}

fn holding(triangles: &[[[f64; 3]; 3]], v: [f64; 3]) -> Vec<usize> {
    (0..triangles.len())
        .filter(|&t| {
            let [a, b, c] = triangles[t];
            // The last test keeps out the triangle on the far side of the globe.
            dot(cross(a, b), v) > 0.0
                && dot(cross(b, c), v) > 0.0
                && dot(cross(c, a), v) > 0.0
                && dot(a, v) > 0.0
        })
        .collect()
}

/// No step on the map moves further than this times its length.
///
/// On each plane sub-triangle (equilateral, side 1/16) the map is linear onto
/// a chord triangle, then normalised. The linear part stretches by at most its
/// largest singular value; normalising divides by no less than the length of
/// the shortest interpolated vector, which is at least the root of the smallest
/// dot product between corners.
static STRETCH: LazyLock<f64> = LazyLock::new(|| {
    let side = 1.0 / f64::from(N);
    sphere_triangles()
        .into_iter()
        .map(|[a, b, c]| {
            let (u, v) = (sub(b, a), sub(c, a));
            let (uu, uv, vv) = (dot(u, u), dot(u, v), dot(v, v));
            // Eigenvalues of G^-1 E'E, G = side^2 [[1, 1/2], [1/2, 1]].
            let trace = (uu - uv + vv) * 4.0 / (3.0 * side * side);
            let det = (uu * vv - uv * uv) / (0.75 * side.powi(4));
            let largest = trace / 2.0 + (trace * trace / 4.0 - det).max(0.0).sqrt();
            let shortest = dot(a, b).min(dot(b, c)).min(dot(c, a)).sqrt();
            largest.sqrt() / shortest
        })
        .fold(0.0, f64::max)
});

#[test]
fn the_extent_is_one_by_root_three() {
    assert_eq!(
        TetraRect::default().extent(),
        Extent {
            x_min: 0.0,
            x_max: 3f64.sqrt(),
            y_min: 0.0,
            y_max: 1.0
        }
    );
}

#[test]
fn the_border_is_on_the_map_and_nothing_beyond_it_is() {
    for x in [0.0, -0.0, SQRT_3 / 2.0, SQRT_3] {
        for y in [0.0, -0.0, 0.5, 1.0] {
            assert!((length(at(x, y)) - 1.0).abs() < 1e-15);
        }
    }
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
        assert_eq!(MAP.inverse(bad, 0.5), None);
        assert_eq!(MAP.inverse(0.5, bad), None);
    }
    for (x, y) in [
        (0f64.next_down(), 0.5),
        (SQRT_3.next_up(), 0.5),
        (0.5, 0f64.next_down()),
        (0.5, 1f64.next_up()),
    ] {
        assert_eq!(MAP.inverse(x, y), None, "({x}, {y})");
    }
}

#[test]
fn every_fine_lattice_point_and_its_neighbours_map_somewhere() {
    let step = SQRT_3 / 32.0;
    for column in 0..=32 {
        for row in 0..=64 {
            let (x, y) = (f64::from(column) * step, f64::from(row) / 64.0);
            for x in [x.next_down(), x, x.next_up()] {
                for y in [y.next_down(), y, y.next_up()] {
                    if let Some(v) = MAP.inverse(x, y) {
                        assert!((length(v) - 1.0).abs() < 1e-15, "({x}, {y})");
                    } else {
                        assert!(!(0.0..=SQRT_3).contains(&x) || !(0.0..=1.0).contains(&y));
                    }
                }
            }
        }
    }
}

/// The side midpoints are the tetrahedron's vertices: (+-1, +-1, +-1)/sqrt(3).
#[test]
fn the_side_midpoints_are_the_four_vertices() {
    for (x, y, corner) in [
        (SQRT_3 / 2.0, 0.0, [-1.0, -1.0, 1.0]),
        (SQRT_3, 0.5, [1.0, 1.0, 1.0]),
        (SQRT_3 / 2.0, 1.0, [-1.0, 1.0, -1.0]),
        (0.0, 0.5, [1.0, -1.0, -1.0]),
    ] {
        let got = at(x, y);
        assert!(
            length(sub(got, unit(corner))) < 1e-15,
            "({x}, {y}): {got:?}"
        );
    }
}

#[test]
fn the_sub_triangles_tile_the_sphere() {
    let triangles = sphere_triangles();
    assert_eq!(triangles.len(), 1024);
    // Van Oosterom and Strackee's signed spherical excess.
    let area: f64 = triangles
        .iter()
        .map(|&[a, b, c]| {
            let excess = dot(a, cross(b, c));
            let den = 1.0 + dot(a, b) + dot(b, c) + dot(c, a);
            assert!(excess > 0.0);
            2.0 * excess.atan2(den)
        })
        .sum();
    assert!((area - 4.0 * std::f64::consts::PI).abs() < 1e-12, "{area}");
    // Directions spread evenly by the golden angle.
    for k in 0..4000 {
        let y = 1.0 - (f64::from(k) + 0.5) / 2000.0;
        let turn = f64::from(k) * std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let r = (1.0 - y * y).sqrt();
        let v = [r * turn.sin(), y, r * turn.cos()];
        assert_eq!(holding(&triangles, v).len(), 1, "{v:?}");
    }
}

/// The rectangle shows each of the 1024 sub-triangles exactly once.
///
/// Six points in general position in every plane sub-triangle make a set that
/// the lattice's symmetries preserve and that avoids every side of the
/// rectangle. So exactly the images of six land in each spherical sub-triangle.
#[test]
fn the_rectangle_covers_the_sphere_exactly_once() {
    let triangles = sphere_triangles();
    let mut hits = vec![0; triangles.len()];
    let n = f64::from(N);
    let inner = [0.5, 0.3, 0.2];
    // p runs along (0, 1) and q along (sqrt(3)/2, 1/2), from the bottom
    // midpoint, in sub-triangle sides.
    for p in -3 * N..3 * N {
        for q in -N - 1..=N {
            let [p, q] = [f64::from(p), f64::from(q)];
            let halves = [
                [(p, q), (p + 1.0, q), (p, q + 1.0)],
                [(p + 1.0, q + 1.0), (p, q + 1.0), (p + 1.0, q)],
            ];
            for corners in halves {
                for [i, j, k] in [
                    [0, 1, 2],
                    [0, 2, 1],
                    [1, 0, 2],
                    [1, 2, 0],
                    [2, 0, 1],
                    [2, 1, 0],
                ] {
                    let w = [inner[i], inner[j], inner[k]];
                    let p: f64 = (0..3).map(|c| w[c] * corners[c].0).sum::<f64>() / n;
                    let q: f64 = (0..3).map(|c| w[c] * corners[c].1).sum::<f64>() / n;
                    let (x, y) = (SQRT_3 / 2.0 * (1.0 + q), p + q / 2.0);
                    if let Some(v) = MAP.inverse(x, y) {
                        let found = holding(&triangles, v);
                        assert_eq!(found.len(), 1, "({x}, {y})");
                        hits[found[0]] += 1;
                    }
                }
            }
        }
    }
    assert_eq!(hits, vec![6; 1024]);
}

/// Steps of `2 * h` across `(x, y)` in direction `angle` move no more than the
/// stretch allows.
fn no_jump(x: f64, y: f64, angle: f64, h: f64) -> Result<(), TestCaseError> {
    let (sin, cos) = angle.sin_cos();
    let a = (x - h * cos, y - h * sin);
    let b = (x + h * cos, y + h * sin);
    let (Some(u), Some(v)) = (MAP.inverse(a.0, a.1), MAP.inverse(b.0, b.1)) else {
        return Ok(());
    };
    let step = (b.0 - a.0).hypot(b.1 - a.1);
    let moved = length(sub(u, v));
    prop_assert!(
        moved <= *STRETCH * step + 4e-15,
        "{moved} across ({x}, {y}), step {step}"
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn every_point_maps_to_a_unit_vector(x in 0.0..=SQRT_3, y in 0.0..=1.0f64) {
        prop_assert!((length(at(x, y)) - 1.0).abs() < 1e-15);
    }

    #[test]
    fn there_is_no_jump_anywhere(
        x in 0.0..SQRT_3,
        y in 0.0..1.0f64,
        angle in 0.0..7.0f64,
        h in prop::sample::select(vec![1e-12, 1e-9, 1e-6, 1e-3]),
    ) {
        no_jump(x, y, angle, h)?;
    }

    /// The same, centred on the sides of sub-triangles, which include the sides
    /// of the faces. The three families of sides hold p, q or p + q whole.
    #[test]
    fn there_is_no_jump_across_an_edge(
        family in 0..3,
        line in -48..48,
        along in -48.0..48.0f64,
        angle in 0.0..7.0f64,
        h in prop::sample::select(vec![1e-12, 1e-9, 1e-6]),
    ) {
        let line = f64::from(line);
        let (p, q) = match family {
            0 => (line, along),
            1 => (along, line),
            _ => (along, line - along),
        };
        let (p, q) = (p / f64::from(N), q / f64::from(N));
        no_jump(SQRT_3 / 2.0 * (1.0 + q), p + q / 2.0, angle, h)?;
    }

    /// Cutting along the border and gluing by a half turn about each side's
    /// midpoint gives back the tetrahedron.
    #[test]
    fn the_border_glues_by_half_turns(t in 0.0..=1.0f64) {
        let x = t * SQRT_3;
        for (a, b) in [
            ((x, 0.0), (SQRT_3 - x, 0.0)),
            ((x, 1.0), (SQRT_3 - x, 1.0)),
            ((0.0, t), (0.0, 1.0 - t)),
            ((SQRT_3, t), (SQRT_3, 1.0 - t)),
        ] {
            let moved = length(sub(at(a.0, a.1), at(b.0, b.1)));
            prop_assert!(moved < 4e-15, "{a:?} and {b:?} differ by {moved}");
        }
    }

    #[test]
    fn nothing_panics(x in prop::num::f64::ANY, y in prop::num::f64::ANY) {
        let _ = MAP.inverse(x, y);
    }
}

/// The bound used above is finite and not vacuous.
#[test]
fn the_stretch_bound_is_moderate() {
    println!("stretch bound {}", *STRETCH);
    assert!(*STRETCH > 1.0 && *STRETCH < 10.0, "{}", *STRETCH);
}
