//! The tetrahedral rectangle's properties.

// Plane coordinates, lattice coordinates and vectors have one-letter names.
#![allow(clippy::many_single_char_names)]

mod support;

use mapalicious::{Extent, Projection, TetraRect};
use proptest::prelude::*;
use std::sync::LazyLock;

const SQRT_3: f64 = 1.732_050_807_568_877_2;

/// Sub-triangles along a face's side in the mesh.
const N: i32 = 16;

/// Table points along a face's side.
const FINE: i32 = 128;

/// Within this distance of a vertex, in face sides, the map may still have
/// corners.
const BLEND: f64 = 0.02;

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

/// No step on the map moves further than this times its length.
///
/// On each plane sub-triangle (equilateral, side 1/16) the mesh map is linear
/// onto a chord triangle, then normalised. The linear part stretches by at most
/// its largest singular value; normalising divides by no less than the length of
/// the shortest interpolated vector, which is at least the root of the smallest
/// dot product between corners.
///
/// Smoothing multiplies that by less than 3.2. Averaging over a disc whose
/// radius grows by 0.8 of the distance moved: at most 1.8. A spline's slope
/// along a lattice axis is a mean of its points' differences, so at most
/// 2 / sqrt(3) more in any other direction. And where the spline gives way to
/// linear interpolation, the two differ by no more than one table step (1/128)
/// of stretch, and the weight changes by at most 2.3 / 0.02 to a unit: at most
/// 0.9 added. The last 3% is for normalising the spline's points.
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
        * 3.2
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
fn every_table_point_and_its_neighbours_map_somewhere() {
    let step = SQRT_3 / f64::from(2 * FINE);
    for column in 0..=2 * FINE {
        for row in 0..=2 * FINE {
            let (x, y) = (
                f64::from(column) * step,
                f64::from(row) / f64::from(2 * FINE),
            );
            for (x, y) in [
                (x, y),
                (x.next_down(), y.next_up()),
                (x.next_up(), y.next_down()),
            ] {
                if let Some(v) = MAP.inverse(x, y) {
                    assert!((length(v) - 1.0).abs() < 1e-15, "({x}, {y})");
                } else {
                    assert!(!(0.0..=SQRT_3).contains(&x) || !(0.0..=1.0).contains(&y));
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

/// The signed area of a spherical triangle, by Van Oosterom and Strackee:
/// positive anticlockwise seen from outside.
fn excess([a, b, c]: [[f64; 3]; 3]) -> f64 {
    let den = 1.0 + dot(a, b) + dot(b, c) + dot(c, a);
    2.0 * dot(a, cross(b, c)).atan2(den)
}

/// The rectangle shows the sphere exactly once, nowhere folded.
///
/// The border is glued to itself by half turns, so the triangles of a grid over
/// the rectangle make a closed surface on the sphere, whose signed areas add up
/// to a whole number of spheres: the number of times it is covered. With every
/// triangle the same way round, none of that cancels.
///
/// A right angle at a vertex is a straight line on the sphere, so a triangle
/// with one there is flat. The cells are therefore split so that those at a
/// vertex are split through it.
#[test]
fn the_rectangle_covers_the_sphere_exactly_once_without_a_fold() {
    // Both even, so that the four vertices are grid points.
    let (columns, rows) = (444, 256);
    let grid: Vec<[f64; 3]> = (0..=rows)
        .flat_map(|row| {
            (0..=columns).map(move |column| {
                let x = (f64::from(column) / f64::from(columns) * SQRT_3).min(SQRT_3);
                at(x, f64::from(row) / f64::from(rows))
            })
        })
        .collect();
    let width = usize::try_from(columns).unwrap() + 1;
    let mut total = 0.0;
    for row in 0..usize::try_from(rows).unwrap() {
        for column in 0..width - 1 {
            let low = row * width + column;
            let [a, b, c, d] = [low, low + 1, low + width + 1, low + width].map(|i| grid[i]);
            // Every vertex's column and row add up to an even number.
            let halves = if (row + column) % 2 == 0 {
                [[a, b, c], [a, c, d]]
            } else {
                [[a, b, d], [b, c, d]]
            };
            for triangle in halves {
                let area = excess(triangle);
                assert!(area > 0.0, "column {column}, row {row}: {area}");
                total += area;
            }
        }
    }
    assert!(
        (total - 4.0 * std::f64::consts::PI).abs() < 1e-10,
        "{total}"
    );
}

/// The point of the rectangle that shows lattice point `(p, q)`, in face sides:
/// the map repeats every two along each axis, and is unchanged by a half turn
/// about the lattice's origin.
fn on_lattice(p: f64, q: f64) -> [f64; 3] {
    let q = (q + 1.0).rem_euclid(2.0) - 1.0;
    let y = (p + q / 2.0).rem_euclid(2.0);
    let (q, y) = if y > 1.0 { (-q, 2.0 - y) } else { (q, y) };
    at((SQRT_3 / 2.0 * (1.0 + q)).clamp(0.0, SQRT_3), y)
}

/// The rest tetrahedron's corners.
fn corners() -> [[f64; 3]; 4] {
    [
        [1.0, 1.0, 1.0],
        [1.0, -1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
    ]
    .map(unit)
}

/// `v` under the linear map that takes corner `i` to corner `to[i]`. The four
/// unit corners' outer products add up to 4/3 of the identity.
fn permuted(v: [f64; 3], to: [usize; 4]) -> [f64; 3] {
    let corners = corners();
    std::array::from_fn(|axis| {
        (0..4)
            .map(|i| 0.75 * dot(v, corners[i]) * corners[to[i]][axis])
            .sum()
    })
}

/// Distance to the nearest tetrahedron vertex, in face sides.
fn to_vertex(x: f64, y: f64) -> f64 {
    [
        (SQRT_3 / 2.0, 0.0),
        (SQRT_3, 0.5),
        (SQRT_3 / 2.0, 1.0),
        (0.0, 0.5),
    ]
    .iter()
    .map(|&(a, b)| (x - a).hypot(y - b))
    .fold(f64::INFINITY, f64::min)
}

/// Central differences at `(x, y)`, `h` each way.
fn slopes(x: f64, y: f64, h: f64) -> [[f64; 3]; 2] {
    [
        sub(at(x + h, y), at(x - h, y)),
        sub(at(x, y + h), at(x, y - h)),
    ]
    .map(|d| d.map(|c| c / (2.0 * h)))
}

/// Round each vertex, down to where rounding stops the measuring, the map turns
/// the same way as everywhere else and shrinks no area to nothing.
#[test]
fn the_map_does_not_collapse_at_a_vertex() {
    // The mean area scale: the sphere over the rectangle.
    let mean = 4.0 * std::f64::consts::PI / SQRT_3;
    let mut smallest = f64::INFINITY;
    for (x, y, inward) in [
        (SQRT_3 / 2.0, 0.0, 0.25),
        (SQRT_3, 0.5, 0.5),
        (SQRT_3 / 2.0, 1.0, 0.75),
        (0.0, 0.5, 0.0),
    ] {
        for radius in (0..60).map(|i| 1e-8 * 1.3_f64.powi(i)) {
            // Half way round, into the rectangle.
            for k in 0..180 {
                let turn = (inward - 0.25 + (f64::from(k) + 0.5) / 360.0) * std::f64::consts::TAU;
                let h = radius / 100.0;
                let (px, py) = (x + radius * turn.cos(), y + radius * turn.sin());
                if !(h..=SQRT_3 - h).contains(&px) || !(h..=1.0 - h).contains(&py) {
                    continue;
                }
                let [dx, dy] = slopes(px, py, h);
                let area = dot(cross(dx, dy), at(px, py));
                assert!(area > 0.0, "({px}, {py}), {radius} out: {area}");
                smallest = smallest.min(area / mean);
            }
        }
    }
    println!("smallest area scale by a vertex, over the mean: {smallest}");
    // A cone point smoothed over would take this to nothing.
    assert!(smallest > 0.04, "{smallest}");
}

/// The same close to a vertex, down to where rounding stops the measuring. The
/// cone point turns lines sharply there, but by a curve at every size. Straight
/// steps laid end to end round each ring would catch a bend anywhere on it.
#[test]
fn there_are_no_corners_close_to_a_vertex() {
    let steps = 1500;
    let mut worst: f64 = 0.0;
    for (x, y, inward) in [
        (SQRT_3 / 2.0, 0.0, 0.25),
        (SQRT_3, 0.5, 0.5),
        (SQRT_3 / 2.0, 1.0, 0.75),
        (0.0, 0.5, 0.0),
    ] {
        for radius in (0..28).map(|i| 1e-5 * 1.35_f64.powi(i)) {
            let h = radius * std::f64::consts::PI / f64::from(steps);
            // Half way round, just clear of the border.
            for k in 1..steps - 1 {
                let turn = (inward - 0.25 + (f64::from(k) + 0.5) / f64::from(2 * steps))
                    * std::f64::consts::TAU;
                let (sin, cos) = turn.sin_cos();
                let point = |along: f64| {
                    at(
                        x + radius * cos - along * sin,
                        y + radius * sin + along * cos,
                    )
                };
                let [a, b, c] = [point(-h), point(0.0), point(h)];
                let second: [f64; 3] = std::array::from_fn(|i| c[i] - 2.0 * b[i] + a[i]);
                worst = worst.max(length(second) / h);
            }
        }
    }
    println!("largest change of slope near a vertex: {worst}");
    assert!(worst < 0.05, "{worst}");
}

/// A line on the globe has no corner: across the sides of the table's cells,
/// where an interpolation without a continuous slope would bend it, the slope
/// is the same on both sides. A kink as slight as a hundredth of a degree
/// would fail this.
#[test]
fn there_are_no_corners_away_from_the_vertices() {
    let h = 1e-6;
    let step = 1.0 / f64::from(FINE);
    let mut worst: f64 = 0.0;
    let mut tried = 0;
    // Sides along each lattice direction hold p, q or p + q whole.
    for line in (-FINE..FINE).step_by(3) {
        for k in 0..97 {
            let line = f64::from(line) * step;
            let along = (f64::from(k) + 0.37) / 97.0 * 2.0 - 1.0;
            for (p, q) in [(line, along), (along, line), (along, line - along)] {
                let (x, y) = (SQRT_3 / 2.0 * (1.0 + q), p + q / 2.0);
                if !(h..=SQRT_3 - h).contains(&x)
                    || !(h..=1.0 - h).contains(&y)
                    || to_vertex(x, y) < BLEND
                {
                    continue;
                }
                tried += 1;
                for (dx, dy) in [(h, 0.0), (0.0, h)] {
                    let second: [f64; 3] = std::array::from_fn(|i| {
                        at(x + dx, y + dy)[i] - 2.0 * at(x, y)[i] + at(x - dx, y - dy)[i]
                    });
                    worst = worst.max(length(second) / h);
                }
            }
        }
    }
    assert!(tried > 10_000, "{tried}");
    // The change of slope over 2e-6: curvature alone, a few thousandths at most.
    println!("largest change of slope across a cell side: {worst}");
    assert!(worst < 2e-4, "{worst}");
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

    /// The same, centred on the sides of the table's cells, which include the
    /// sides of the faces. The three families of sides hold p, q or p + q whole.
    #[test]
    fn there_is_no_jump_across_an_edge(
        family in 0..3,
        line in -3 * FINE..3 * FINE,
        along in -3.0 * f64::from(FINE)..3.0 * f64::from(FINE),
        angle in 0.0..7.0f64,
        h in prop::sample::select(vec![1e-12, 1e-9, 1e-6]),
    ) {
        let line = f64::from(line);
        let (p, q) = match family {
            0 => (line, along),
            1 => (along, line),
            _ => (along, line - along),
        };
        let (p, q) = (p / f64::from(FINE), q / f64::from(FINE));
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

    /// Turning a face a third of the way round, mirroring it, and moving it
    /// onto its neighbour each permute the tetrahedron's corners, and the map
    /// goes along.
    #[test]
    fn the_map_has_the_tetrahedron_s_symmetries(p in -1.0..1.0f64, q in -1.0..1.0f64) {
        // Corners 3, 2, 0 and 1 are at lattice points (0, 0), (1, 0), (0, 1)
        // and (1, 1).
        let here = on_lattice(p, q);
        for (image, to) in [
            ((1.0 - p - q, p), [3, 1, 0, 2]),
            ((q, p), [2, 1, 0, 3]),
            ((p + 1.0, q), [1, 0, 3, 2]),
        ] {
            let moved = length(sub(on_lattice(image.0, image.1), permuted(here, to)));
            prop_assert!(moved < 1e-14, "{image:?}: {moved}");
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
    assert!(*STRETCH > 3.0 && *STRETCH < 30.0, "{}", *STRETCH);
}
