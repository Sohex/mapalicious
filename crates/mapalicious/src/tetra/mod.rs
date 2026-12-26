//! The tetrahedral rectangle.
//!
//! A flat tetrahedron is the plane folded by half turns about the points of a
//! triangular lattice, so a `sqrt(3)` by 1 rectangle with lattice points at its
//! four side midpoints unfolds the whole of it.
//!
//! The lattice here starts at the middle of the bottom side, `(sqrt(3)/2, 0)`,
//! with basis `e1 = (0, 1)` and `e2 = (sqrt(3)/2, 1/2)`. The parity of a lattice
//! point's two coordinates says which tetrahedron vertex it is. Cutting each
//! face into 16 x 16 just refines the lattice, and the whole development repeats
//! every two faces, so one 32 x 32 table of points on the sphere serves the
//! entire plane. That is also the shape of a repeating texture.

mod mesh;

use crate::{Extent, Projection};

const SQRT_3: f64 = 1.732_050_807_568_877_2;

/// The rest tetrahedron, four corners of a cube.
const CORNERS: [[f64; 3]; 4] = [
    [1.0, 1.0, 1.0],
    [1.0, -1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
];

/// Which corner is at lattice point `(i, j)`, indexed by `[i mod 2][j mod 2]`.
const VERTEX: [[usize; 2]; 2] = [[3, 0], [2, 1]];

/// Fine lattice points before the table repeats, along each basis vector.
const PERIOD: i32 = 2 * mesh::N as i32;

/// The tetrahedral rectangle, `0..sqrt(3)` by `0..1`: a tetrahedron unfolded
/// into a rectangle, continuous inside and cut only along its border. Inspired
/// by the `AuthaGraph` map, though it is not that projection.
#[derive(Clone, Debug)]
pub struct TetraRect {
    /// The sphere point of each fine lattice point, at [`slot`].
    grid: Vec<[f64; 3]>,
}

/// Where fine lattice point `(a, b)` is kept.
fn slot(a: i32, b: i32) -> usize {
    let wrap = |c: i32| c.rem_euclid(PERIOD).unsigned_abs() as usize;
    wrap(a) * PERIOD.unsigned_abs() as usize + wrap(b)
}

fn normalise(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / length)
}

/// The sum of the points, each times its weight.
fn blend<const K: usize>(weights: [f64; K], points: [[f64; 3]; K]) -> [f64; 3] {
    std::array::from_fn(|axis| weights.iter().zip(&points).map(|(w, p)| w * p[axis]).sum())
}

impl TetraRect {
    /// Builds the table of fine lattice points.
    #[must_use]
    pub fn new() -> Self {
        let n = mesh::N;
        let corners = CORNERS.map(normalise);
        let mut grid = vec![[0.0; 3]; slot(-1, -1) + 1];
        // The four faces whose corners are (i, j), (i+1, j) and (i, j+1). A half
        // turn about the origin gives the four whose third side is opposite.
        for i in 0..2_u8 {
            for j in 0..2_u8 {
                let [row, column] = [usize::from(i), usize::from(j)];
                let face = [
                    VERTEX[row][column],
                    VERTEX[1 - row][column],
                    VERTEX[row][1 - column],
                ]
                .map(|c| corners[c]);
                for u in 0..=n {
                    for v in 0..=n - u {
                        let point = normalise(blend(mesh::weights([n - u - v, u, v]), face));
                        let a = i32::from(i * n + u);
                        let b = i32::from(j * n + v);
                        grid[slot(a, b)] = point;
                        grid[slot(-a, -b)] = point;
                    }
                }
            }
        }
        Self { grid }
    }
}

impl Default for TetraRect {
    fn default() -> Self {
        Self::new()
    }
}

impl Projection for TetraRect {
    fn extent(&self) -> Extent {
        Extent {
            x_min: 0.0,
            x_max: SQRT_3,
            y_min: 0.0,
            y_max: 1.0,
        }
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "the usual names in the formula"
    )]
    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        if !((0.0..=SQRT_3).contains(&x) && (0.0..=1.0).contains(&y)) {
            return None;
        }
        // Fine lattice coordinates, along e1 and e2.
        let n = f64::from(mesh::N);
        let q = (x * (2.0 / SQRT_3) - 1.0) * n;
        let p = y * n - q / 2.0;
        let (pa, qb) = (p.floor(), q.floor());
        let (g, h) = (p - pa, q - qb);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "whole numbers within two periods of zero"
        )]
        let (a, b) = (pa as i32, qb as i32);

        // The point is in one half of the rhombus (a, b)..(a+1, b+1). Weighting
        // all four corners, with `c` moving weight to the far one, needs no
        // branch, so the two halves agree on their shared side.
        let c = (g + h - 1.0).max(0.0);
        let weights = [1.0 - g - h + c, g - c, h - c, c];
        let points =
            [(a, b), (a + 1, b), (a, b + 1), (a + 1, b + 1)].map(|(a, b)| self.grid[slot(a, b)]);
        Some(normalise(blend(weights, points)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};

    /// Develops the lattice as the Python does, by walking across shared edges:
    /// the two shared corners keep their vertices and the new corner takes the
    /// one the face left behind did not use.
    #[test]
    fn parity_gives_the_vertex_at_every_lattice_point() {
        // A cell is (i, j, upper).
        type Cell = (i32, i32, bool);
        fn points((i, j, upper): Cell) -> [(i32, i32); 3] {
            if upper {
                [(i + 1, j + 1), (i, j + 1), (i + 1, j)]
            } else {
                [(i, j), (i + 1, j), (i, j + 1)]
            }
        }
        // The Python's seed face, (0, 1, 2), in this lattice's coordinates.
        let mut known = HashMap::from([((0, 1), 0), ((1, 1), 1), ((1, 0), 2)]);
        let mut queue = VecDeque::from([(0, 0, true)]);
        let mut seen = std::collections::HashSet::from([(0, 0, true)]);
        while let Some(cell) = queue.pop_front() {
            let here = points(cell);
            let (i, j, upper) = cell;
            let step = if upper { 1 } else { -1 };
            for next in [(i, j, !upper), (i + step, j, !upper), (i, j + step, !upper)] {
                if next.0.abs() > 5 || next.1.abs() > 5 {
                    continue;
                }
                let there = points(next);
                let shared: Vec<_> = there.iter().filter(|p| here.contains(p)).collect();
                assert_eq!(shared.len(), 2, "{cell:?} {next:?}");
                let unused = 6 - here.iter().map(|p| known[p]).sum::<usize>();
                for p in there {
                    if !here.contains(&p) {
                        assert_eq!(*known.entry(p).or_insert(unused), unused, "{p:?}");
                    }
                }
                if seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        assert_eq!(seen.len(), 2 * 11 * 11);
        for ((i, j), vertex) in known {
            let parity = |c: i32| usize::from(c % 2 != 0);
            assert_eq!(VERTEX[parity(i)][parity(j)], vertex, "({i}, {j})");
        }
    }

    /// The same rule against the Python's table of cells.
    #[test]
    fn parity_agrees_with_the_python_table() {
        // From fixtures/mesh/manifest.json.
        let (i0, j0) = (-4, -2);
        let triples = [
            [0, 1, 2],
            [1, 3, 2],
            [3, 1, 0],
            [0, 2, 3],
            [1, 0, 3],
            [3, 2, 1],
            [2, 0, 1],
            [2, 3, 0],
        ];
        let id = super::mesh::support::read_i32("mesh/lattice_face_id.npy");
        let swap = super::mesh::support::read_u8("mesh/lattice_swap.npy");
        assert_eq!(id.shape, [9, 8, 2]);
        assert_eq!(swap.shape, [9, 8, 2]);
        for (flat, (&face, &swapped)) in id.data.iter().zip(&swap.data).enumerate() {
            let flat = i32::try_from(flat).unwrap();
            let (i, j, up) = (flat / 16 + i0, flat / 2 % 8 + j0, flat % 2 == 1);
            // The Python's lower-left ("up") and upper-right cell corners.
            let corners = if up {
                [(i, j), (i + 1, j), (i, j + 1)]
            } else {
                [(i + 1, j), (i, j + 1), (i + 1, j + 1)]
            };
            let mut triple = triples[usize::try_from(face).unwrap()];
            if swapped == 1 {
                triple.swap(1, 2);
            }
            for ((a, b), vertex) in corners.into_iter().zip(triple) {
                // The Python's lattice point (a, b) is (a + b, 1 - b) here.
                let parity = |c: i32| usize::from(c % 2 != 0);
                let got = VERTEX[parity(a + b)][parity(1 - b)];
                assert_eq!(got, vertex, "cell ({i}, {j}, {up})");
            }
        }
    }

    #[test]
    fn every_table_entry_is_a_unit_vector() {
        let map = TetraRect::new();
        assert_eq!(map.grid.len(), 32 * 32);
        for v in &map.grid {
            let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            assert!((length - 1.0).abs() < 1e-15, "{v:?}");
        }
    }

    #[test]
    fn the_width_is_the_square_root_of_three() {
        assert_eq!(SQRT_3.to_bits(), 3f64.sqrt().to_bits());
    }
}
