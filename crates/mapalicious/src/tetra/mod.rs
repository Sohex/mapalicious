//! The tetrahedral rectangle.
//!
//! A flat tetrahedron is the plane folded by half turns about the points of a
//! triangular lattice, so a `sqrt(3)` by 1 rectangle with lattice points at its
//! four side midpoints unfolds the whole of it.
//!
//! The lattice here starts at the middle of the bottom side, `(sqrt(3)/2, 0)`,
//! with basis `e1 = (0, 1)` and `e2 = (sqrt(3)/2, 1/2)`. The parity of a lattice
//! point's two coordinates says which tetrahedron vertex it is, and lattice
//! coordinates here are along `e1` and `e2`. Cutting each face into smaller
//! triangles just refines the lattice, and the whole development repeats every
//! two faces, so one table of points on the sphere serves the entire plane.
//! That is also the shape of a repeating texture.
//!
//! The mesh map is linear between 16 x 16 such points to a face. [`smooth`]
//! averages it into a table of 128 x 128, and [`spline`] draws a smooth surface
//! with those as its control points.
//!
//! Since the map tiles the plane, where it is cut is a choice: see [`Frame`].

mod mesh;
#[cfg(test)]
pub(crate) use mesh::support as mesh_support;
pub(crate) mod smooth;
pub(crate) mod spline;

use crate::{Cuts, Extent, Orientation, Projection};

pub(crate) const SQRT_3: f64 = 1.732_050_807_568_877_2;

/// The height of the wide frame, the distance between two rows of lattice
/// points.
pub(crate) const ROW: f64 = SQRT_3 / 2.0;

/// The width of the wide frame: the period of the map along a row.
pub(crate) const WIDE: f64 = 2.0;

/// Which piece of the plane is shown. The map repeats over the plane, so each
/// frame is a different way of cutting the same map: shapes and sizes are those
/// of the same places on the globe whichever is used.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Frame {
    /// `sqrt(3)` by 1, with the middle of each side on a vertex.
    #[default]
    Classic,
    /// 2 by `sqrt(3)/2`, its long sides along rows of lattice points, slid
    /// sideways. It shows every place once wherever it is slid to.
    Wide(Slide),
}

/// How far the wide frame is slid along its rows, in face sides: 0 or more and
/// less than 2, after which the map repeats. A slide of 1 shows what a half
/// turn of the globe would show without it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slide(f64);

impl Slide {
    /// `None` unless `slide` is at least 0 and less than 2.
    #[must_use]
    pub fn new(slide: f64) -> Option<Self> {
        (0.0..WIDE).contains(&slide).then_some(Self(slide))
    }

    #[must_use]
    pub fn get(self) -> f64 {
        self.0
    }
}

/// The same picture upside down: the orientation and frame of the map that
/// shows at each point what this one shows at the point as far from the middle
/// the other way. The tiling has a half turn about every such middle, so it has
/// the same cuts and shapes.
pub(crate) fn turned_over(q: Orientation, frame: Frame) -> (Orientation, Frame) {
    // Half turns of the globe under the map, applied first: each swaps the
    // tetrahedron's corners in two pairs.
    let half = |x, y| Orientation::new(0.0, x, y, 0.0).expect("a rotation");
    match frame {
        Frame::Classic => (half(1.0, 0.0).then(q), Frame::Classic),
        Frame::Wide(Slide(slide)) => {
            // A slide of 1 more is a half turn about another axis, so the
            // answer's slide is below 1, as the slides of a search are.
            let over = (0.5 - slide).rem_euclid(WIDE);
            if over < 1.0 {
                (half(1.0, 0.0).then(q), Frame::Wide(Slide(over)))
            } else {
                (half(0.0, 1.0).then(q), Frame::Wide(Slide(over - 1.0)))
            }
        }
    }
}

/// The rest tetrahedron, four corners of a cube.
pub(crate) const CORNERS: [[f64; 3]; 4] = [
    [1.0, 1.0, 1.0],
    [1.0, -1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
];

/// Which corner is at lattice point `(i, j)`, indexed by `[i mod 2][j mod 2]`.
pub(crate) const VERTEX: [[usize; 2]; 2] = [[3, 0], [2, 1]];

/// Within this distance of a vertex, in face sides, the spline gives way to a
/// cone. A spline is smooth, and a smooth map has no slope at a cone point.
pub(crate) const BLEND: f64 = 0.02;

/// A tabulation of the sphere points at the points of a refined lattice.
#[derive(Clone, Debug)]
struct Table {
    /// Table points along each side of a face, a power of two.
    n: u8,
    /// The points over one period, two faces each way, at [`slot`](Self::slot).
    grid: Vec<[f64; 3]>,
}

/// The tetrahedral rectangle: a tetrahedron unfolded into a rectangle,
/// continuous inside and cut only along its border. Inspired by the
/// `AuthaGraph` map, though it is not that projection. It is `0..sqrt(3)` by
/// `0..1` unless given another [`Frame`].
#[derive(Clone, Debug)]
pub struct TetraRect {
    table: Table,
    frame: Frame,
}

fn normalise(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / length)
}

/// The sum of the points, each times its weight.
fn blend<const K: usize>(weights: [f64; K], points: [[f64; 3]; K]) -> [f64; 3] {
    std::array::from_fn(|axis| weights.iter().zip(&points).map(|(w, p)| w * p[axis]).sum())
}

/// The squared distance from lattice point `(p, q)`, in face sides, to the
/// nearest tetrahedron vertex, which are the whole numbers. Exact when the
/// distance is under half a side, and never too small.
fn to_vertex(p: f64, q: f64) -> f64 {
    let (p, q) = (p - p.floor(), q - q.floor());
    let square = |dp: f64, dq: f64| dp * dp + dp * dq + dq * dq;
    // The corners of the rhombus holding the point.
    square(p, q)
        .min(square(p - 1.0, q))
        .min(square(p, q - 1.0))
        .min(square(p - 1.0, q - 1.0))
}

/// The half of the lattice cell holding `(p, q)`: the corner it is measured
/// from, the direction of its sides, and the coordinates along them. The upper
/// half is the lower one turned half way round.
#[allow(clippy::many_single_char_names, reason = "coordinates")]
fn locate(p: f64, q: f64) -> ((i32, i32), i32, (f64, f64)) {
    let (pa, qb) = (p.floor(), q.floor());
    let (g, h) = (p - pa, q - qb);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "whole numbers within a few periods of zero"
    )]
    let (a, b) = (pa as i32, qb as i32);
    if g + h > 1.0 {
        ((a + 1, b + 1), -1, (1.0 - g, 1.0 - h))
    } else {
        ((a, b), 1, (g, h))
    }
}

impl Table {
    /// Where table point `(a, b)` is kept.
    fn slot(&self, a: i32, b: i32) -> usize {
        let period = 2 * usize::from(self.n);
        #[allow(
            clippy::cast_sign_loss,
            reason = "the period is a power of two, so the low bits wrap"
        )]
        let wrap = |c: i32| c as usize & (period - 1);
        wrap(a) * period + wrap(b)
    }

    fn at(&self, a: i32, b: i32) -> [f64; 3] {
        self.grid[self.slot(a, b)]
    }

    /// Fills a table from the four corner weights of each face's points, which
    /// `weights` gives for barycentric integers summing to `n`.
    fn develop(n: u8, weights: impl Fn([u8; 3]) -> [f64; 3]) -> Self {
        let corners = CORNERS.map(normalise);
        let period = 2 * usize::from(n);
        let mut table = Self {
            n,
            grid: vec![[0.0; 3]; period * period],
        };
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
                        let point = normalise(blend(weights([n - u - v, u, v]), face));
                        let a = i32::from(i) * i32::from(n) + i32::from(u);
                        let b = i32::from(j) * i32::from(n) + i32::from(v);
                        for (a, b) in [(a, b), (-a, -b)] {
                            let slot = table.slot(a, b);
                            table.grid[slot] = point;
                        }
                    }
                }
            }
        }
        table
    }

    /// Linear interpolation at lattice point `(p, q)`, in face sides, not yet
    /// normalised: a point of the chord between the table's.
    #[allow(clippy::many_single_char_names, reason = "coordinates")]
    fn chord(&self, p: f64, q: f64) -> [f64; 3] {
        let n = f64::from(self.n);
        let ((a, b), step, (g, h)) = locate(p * n, q * n);
        blend(
            [1.0 - g - h, g, h],
            [self.at(a, b), self.at(a + step, b), self.at(a, b + step)],
        )
    }

    /// The spline controlled by the table at `(p, q)`, not yet normalised.
    #[allow(clippy::many_single_char_names, reason = "coordinates")]
    fn spline(&self, p: f64, q: f64) -> [f64; 3] {
        let n = f64::from(self.n);
        let ((a, b), step, (g, h)) = locate(p * n, q * n);
        let points = spline::STENCIL.map(|(i, j)| self.at(a + step * i, b + step * j));
        blend(spline::weights(1.0 - g - h, g, h), points)
    }

    /// The smooth surface at `(p, q)`, in face sides.
    #[allow(clippy::many_single_char_names, reason = "coordinates")]
    fn surface(&self, p: f64, q: f64) -> [f64; 3] {
        let smooth = self.spline(p, q);
        // The vertex, if one is within BLEND: they are the whole numbers.
        let (vp, vq) = (p.round(), q.round());
        let (dp, dq) = (p - vp, q - vq);
        let near = (dp * dp + dp * dq + dq * dq) / (BLEND * BLEND);
        if near >= 1.0 {
            return normalise(smooth);
        }
        let vertex = self.chord(vp, vq);
        if near <= 0.0 {
            return vertex;
        }
        // A cone: what the spline shows BLEND out in the same direction, drawn
        // in towards the vertex in proportion.
        let out = near.sqrt();
        let ring = self.spline(vp + dp / out, vq + dq / out);
        let keep = near * near * (3.0 - 2.0 * near);
        normalise(std::array::from_fn(|i| {
            let cone = vertex[i] + out * (ring[i] - vertex[i]);
            cone + keep * (smooth[i] - cone)
        }))
    }
}

/// The corner weights of each smoothed table point of a face, for barycentric
/// integers in descending order, at `[first][second]`. The rest follow by
/// symmetry.
pub(crate) fn smoothed_weights() -> Vec<Vec<[f64; 3]>> {
    let mesh = Table::develop(mesh::N, mesh::weights);
    let disc = smooth::disc();
    let corners = CORNERS.map(normalise);
    // The face with its first corner at lattice point (0, 0), and the others at
    // (1, 0) and (0, 1); the one it does not use is at (1, 1).
    let face = [VERTEX[0][0], VERTEX[1][0], VERTEX[0][1]];
    let missing = corners[VERTEX[1][1]];
    let n = smooth::FINE;
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    (0..=n)
        .map(|i| {
            (0..=n)
                .map(|j| {
                    if j > i || j > n - i || n - i - j > j {
                        return [0.0; 3];
                    }
                    let k = n - i - j;
                    let [p, q] = [j, k].map(|c| f64::from(c) / f64::from(n));
                    let point = normalise(smooth::average(&mesh, &disc, p, q));
                    // The corners' dot products with one another are all -1/3.
                    face.map(|c| 0.75 * (dot(point, corners[c]) - dot(point, missing)))
                })
                .collect()
        })
        .collect()
}

impl TetraRect {
    /// Smooths the mesh and tabulates it, which takes a few milliseconds.
    #[must_use]
    pub fn new() -> Self {
        let weights = smoothed_weights();
        let table = Table::develop(smooth::FINE, |ijk| {
            mesh::arrange(ijk, |sorted| {
                weights[usize::from(sorted[0])][usize::from(sorted[1])]
            })
        });
        Self {
            table,
            frame: Frame::Classic,
        }
    }

    /// The same map in another frame.
    #[must_use]
    pub fn with_frame(mut self, frame: Frame) -> Self {
        self.frame = frame;
        self
    }

    #[must_use]
    pub fn frame(&self) -> Frame {
        self.frame
    }

    /// What the classic frame shows at `(x, y)`, which the map need not be in.
    pub(crate) fn classic(&self, x: f64, y: f64) -> [f64; 3] {
        // Lattice coordinates along e1 and e2, in face sides.
        let q = x * (2.0 / SQRT_3) - 1.0;
        self.table.surface(y - q / 2.0, q)
    }

    /// What the wide frame slid by `slide` shows at `(x, y)`. The map runs on
    /// beyond the frame, so the point and the slide may be any near it.
    pub(crate) fn slid(&self, slide: f64, x: f64, y: f64) -> [f64; 3] {
        // Lattice coordinates along e1 and e2, in face sides. The rows run
        // along e2, with e1 a sixth of a turn anticlockwise from it, so that
        // the map is turned and not mirrored.
        let p = y * (2.0 / SQRT_3);
        self.table.surface(p, x + slide - p / 2.0)
    }
}

impl Default for TetraRect {
    fn default() -> Self {
        Self::new()
    }
}

/// The classic frame's box.
pub(crate) const CLASSIC: Extent = Extent {
    x_min: 0.0,
    x_max: SQRT_3,
    y_min: 0.0,
    y_max: 1.0,
};

impl Projection for TetraRect {
    fn extent(&self) -> Extent {
        match self.frame {
            Frame::Classic => CLASSIC,
            Frame::Wide(_) => Extent {
                x_max: WIDE,
                y_max: ROW,
                ..CLASSIC
            },
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let e = self.extent();
        if !((e.x_min..=e.x_max).contains(&x) && (e.y_min..=e.y_max).contains(&y)) {
            return None;
        }
        Some(match self.frame {
            Frame::Classic => self.classic(x, y),
            Frame::Wide(slide) => self.slid(slide.0, x, y),
        })
    }
}

impl Cuts for TetraRect {
    /// A side folded about a vertex of the tetrahedron shows a cut twice.
    ///
    /// Each side of the classic frame is folded about its middle, so half of
    /// each side is the whole of a cut. The long sides of the wide frame are
    /// two faces long, of which a face side from one vertex to the next is the
    /// whole of a cut, and its short sides are the two banks of one cut.
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        match self.frame {
            Frame::Classic => {
                let half = SQRT_3 / 2.0;
                vec![
                    vec![(0.0, 0.0), (half, 0.0)],
                    vec![(0.0, 1.0), (half, 1.0)],
                    vec![(0.0, 0.0), (0.0, 0.5)],
                    vec![(SQRT_3, 0.0), (SQRT_3, 0.5)],
                ]
            }
            Frame::Wide(slide) => {
                // Where the first vertex is along the bottom, and the top.
                let [low, high] = [0.0, 0.5].map(|at: f64| (at - slide.0).rem_euclid(1.0));
                vec![
                    vec![(low, 0.0), (low + 1.0, 0.0)],
                    vec![(high, ROW), (high + 1.0, ROW)],
                    vec![(0.0, 0.0), (0.0, ROW)],
                ]
            }
        }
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
        let mesh = Table::develop(mesh::N, mesh::weights);
        assert_eq!(map.table.grid.len(), 256 * 256);
        assert_eq!(mesh.grid.len(), 32 * 32);
        for v in map.table.grid.iter().chain(&mesh.grid) {
            let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            assert!((length - 1.0).abs() < 1e-15, "{v:?}");
        }
    }

    /// Against brute force over the lattice points around.
    #[test]
    fn the_distance_to_a_vertex_is_the_nearest_whole_point() {
        for i in -40..40 {
            for j in -40..40 {
                let (p, q) = (f64::from(i) / 17.0, f64::from(j) / 13.0);
                let mut least = f64::INFINITY;
                for a in -5..6 {
                    for b in -5..6 {
                        // In the plane, x = sqrt(3)/2 q and y = p + q/2.
                        let (dp, dq) = (p - f64::from(a), q - f64::from(b));
                        least = least.min((SQRT_3 / 2.0 * dq).powi(2) + (dp + dq / 2.0).powi(2));
                    }
                }
                let got = to_vertex(p, q);
                assert!(got >= least - 1e-12, "({p}, {q})");
                if least < 0.25 {
                    assert!((got - least).abs() < 1e-12, "({p}, {q}): {got} {least}");
                }
            }
        }
    }

    #[test]
    fn a_cell_is_split_along_its_short_diagonal() {
        assert_eq!(locate(2.25, -0.5), ((2, -1), 1, (0.25, 0.5)));
        assert_eq!(locate(2.75, -0.5), ((3, 0), -1, (0.25, 0.5)));
        // On the diagonal either would do; it is the lower.
        assert_eq!(locate(2.25, -0.25), ((2, -1), 1, (0.25, 0.75)));
    }

    /// The expected picture is the map's own, read from the other end: a half
    /// turn of the page about its middle.
    #[test]
    fn turned_over_is_the_same_picture_upside_down() {
        let map = TetraRect::new();
        let q = Orientation::new(0.3, -0.5, 0.7, 0.2).unwrap();
        let slides = [
            0.0, 0.125, 0.4, 0.5, 0.501, 0.75, 0.999, 1.0, 1.3, 1.5, 1.999,
        ];
        let frames = std::iter::once(Frame::Classic)
            .chain(slides.map(|s| Frame::Wide(Slide::new(s).unwrap())));
        for frame in frames {
            let (over, turned) = turned_over(q, frame);
            assert_ne!(over, q);
            match (frame, turned) {
                (Frame::Classic, Frame::Classic) => {}
                // Below 1, as a search's is, and half past the other way.
                (Frame::Wide(a), Frame::Wide(b)) => {
                    assert!((0.0..1.0).contains(&b.get()), "{b:?}");
                    let sum = (a.get() + b.get() - 0.5).rem_euclid(1.0);
                    assert!(sum.min(1.0 - sum) < 1e-15, "{a:?} {b:?}");
                }
                other => panic!("{other:?}"),
            }
            let (here, there) = (
                map.clone().with_frame(frame),
                map.clone().with_frame(turned),
            );
            let e = here.extent();
            for i in 0..=40 {
                for j in 0..=20 {
                    let x = e.x_max * f64::from(i) / 40.0;
                    let y = e.y_max * f64::from(j) / 20.0;
                    let want = q.rotate(here.inverse(e.x_max - x, e.y_max - y).unwrap());
                    let got = over.rotate(there.inverse(x, y).unwrap());
                    for (got, want) in got.iter().zip(want) {
                        assert!((got - want).abs() < 1e-12, "{frame:?} at {x} {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_width_is_the_square_root_of_three() {
        assert_eq!(SQRT_3.to_bits(), 3f64.sqrt().to_bits());
    }
}
