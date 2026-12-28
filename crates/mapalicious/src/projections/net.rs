//! A net of flat triangles, each the gnomonic image of a spherical triangle.
//!
//! The gnomonic projection keeps great circles straight, so the spherical
//! triangle between three of a polyhedron's vertices maps onto the flat
//! triangle between them, and the inverse is barycentric coordinates: the
//! weights that place a point in the flat triangle place it, the sum then
//! normalised, in the spherical one.
//!
//! The nets here are the butterfly and the [`DymaxionNet`](crate::DymaxionNet)s.

use std::f64::consts::SQRT_2;

use crate::{Cuts, Extent, Projection, Seam};

/// The most triangles a net has, which is what a shader has to hold.
pub const MOST_FACES: usize = 20;

/// How far below zero a barycentric weight may be and the point still be in the
/// triangle, so that no point of a shared side falls between its two faces.
const EDGE: f64 = 1e-9;

/// The spare left round a net, as a share of its width.
pub(crate) const PAD: f64 = 0.02;

/// One triangle of a net: all that inverting it takes.
///
/// A plane point `p` has the weights `w0 = rows[0] . (p - origin)`,
/// `w1 = rows[1] . (p - origin)` and `w2 = 1 - w0 - w1`. It is in the triangle
/// if none is below zero, and shows the direction of
/// `w0 sphere[0] + w1 sphere[1] + w2 sphere[2]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetFace {
    /// The corners in the plane.
    pub plane: [[f64; 2]; 3],
    /// The same corners on the globe, as unit vectors.
    pub sphere: [[f64; 3]; 3],
    /// The third corner in the plane.
    pub origin: [f64; 2],
    pub rows: [[f64; 2]; 2],
}

impl NetFace {
    #[allow(clippy::many_single_char_names, reason = "corners")]
    fn new(plane: [[f64; 2]; 3], sphere: [[f64; 3]; 3]) -> Self {
        let [a, b, c] = plane;
        let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        Self {
            plane,
            sphere,
            origin: c,
            rows: [
                [(b[1] - c[1]) / det, (c[0] - b[0]) / det],
                [(c[1] - a[1]) / det, (a[0] - c[0]) / det],
            ],
        }
    }

    /// The vector at a plane point, if the point is in the triangle.
    #[inline]
    #[allow(clippy::many_single_char_names, reason = "coordinates and corners")]
    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let (px, py) = (x - self.origin[0], y - self.origin[1]);
        let w0 = self.rows[0][0] * px + self.rows[0][1] * py;
        let w1 = self.rows[1][0] * px + self.rows[1][1] * py;
        let w2 = 1.0 - w0 - w1;
        let inside = w0 >= -EDGE && w1 >= -EDGE && w2 >= -EDGE;
        if !inside {
            return None;
        }
        let [a, b, c] = self.sphere;
        let v: [f64; 3] = std::array::from_fn(|i| w0 * a[i] + w1 * b[i] + w2 * c[i]);
        let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        Some(v.map(|c| c / length))
    }
}

/// A polyhedron unfolded flat, each face in the gnomonic projection.
#[derive(Clone, Debug)]
pub struct PolyhedralNet {
    faces: Vec<NetFace>,
    extent: Extent,
    seams: Vec<Seam>,
    cuts: Vec<Vec<(f64, f64)>>,
}

impl PolyhedralNet {
    /// A net of the polyhedron with these `vertices` and `faces`, each face
    /// drawn at the plane corners of `plane`, corner for corner. `joined` are
    /// the pairs of faces that stay joined along the side they share.
    pub(crate) fn new(
        vertices: &[[f64; 3]],
        faces: &[[usize; 3]],
        plane: &[[[f64; 2]; 3]],
        joined: &[(usize, usize)],
    ) -> Self {
        let made: Vec<NetFace> = faces
            .iter()
            .zip(plane)
            .map(|(face, &plane)| NetFace::new(plane, face.map(|v| vertices[v])))
            .collect();

        // Each side of each face: the face, its two vertices and two corners.
        let sides = || {
            faces.iter().zip(plane).enumerate().flat_map(|(f, (v, p))| {
                [(0, 1), (1, 2), (2, 0)].map(|(i, j)| (f, [v[i], v[j]], [p[i], p[j]]))
            })
        };
        let (mut seams, mut cuts) = (Vec::new(), Vec::new());
        for (face, ends, line) in sides() {
            // The face across this side on the globe.
            let across = sides()
                .find(|&(g, other, _)| g != face && ends.iter().all(|v| other.contains(v)))
                .map(|(g, ..)| g);
            let folded =
                across.is_some_and(|g| joined.contains(&(face, g)) || joined.contains(&(g, face)));
            // Sides shared on the globe are taken once, from the first face.
            if across.is_some_and(|g| g < face) {
                if !folded {
                    // The other bank is still a place where the map stops.
                    seams.push(seam(line, false));
                }
                continue;
            }
            seams.push(seam(line, folded));
            if !folded {
                cuts.push(line.map(|[x, y]| (x, y)).to_vec());
            }
        }
        Self {
            extent: padded(plane),
            faces: made,
            seams,
            cuts,
        }
    }

    /// The Cahill butterfly: two fans of four of the octahedron's faces, about
    /// opposite vertices on the equator, which touch at a third vertex of the
    /// equator and are cut at the fourth.
    ///
    /// In its rest position the fans are about longitudes 0, on the left, and
    /// 180, and they touch at 90. Where the vertices are, and which two the
    /// fans are about, is all a turn about the polar axis.
    #[must_use]
    pub fn butterfly() -> Self {
        let vertices = [
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
        ];
        let (north, join, cut, south) = (0, 2, 4, 5);
        // The side of a face, and its height.
        let side = SQRT_2;
        let high = 1.5_f64.sqrt();
        let (mut faces, mut plane) = (Vec::new(), Vec::new());
        for (centre, out) in [(1, 1.0), (3, -1.0)] {
            // How far from the join, outwards from the middle of the map.
            let at = |from_join: f64, y: f64| [-out * from_join * side, y];
            let middle = at(1.0, 0.0);
            for (pole, y) in [(north, high), (south, -high)] {
                faces.push([centre, pole, join]);
                plane.push([middle, at(0.5, y), at(0.0, 0.0)]);
                faces.push([centre, pole, cut]);
                plane.push([middle, at(0.5, y), at(1.5, y)]);
            }
        }
        let joined = [(0, 1), (0, 2), (2, 3), (4, 5), (4, 6), (6, 7)];
        Self::new(&vertices, &faces, &plane, &joined)
    }

    /// The triangles, at most [`MOST_FACES`]. Where a point is in two, the
    /// first counts.
    #[must_use]
    pub fn faces(&self) -> &[NetFace] {
        &self.faces
    }
}

fn seam(line: [[f64; 2]; 2], folded: bool) -> Seam {
    Seam {
        ends: line.map(|[x, y]| (x, y)),
        folded,
    }
}

/// The box round a net, with [`PAD`] of its width to spare on every side.
fn padded(plane: &[[[f64; 2]; 3]]) -> Extent {
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for corner in plane.iter().flatten() {
        for i in 0..2 {
            low[i] = low[i].min(corner[i]);
            high[i] = high[i].max(corner[i]);
        }
    }
    let pad = PAD * (high[0] - low[0]);
    Extent {
        x_min: low[0] - pad,
        x_max: high[0] + pad,
        y_min: low[1] - pad,
        y_max: high[1] + pad,
    }
}

impl Projection for PolyhedralNet {
    fn extent(&self) -> Extent {
        self.extent
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        self.faces.iter().find_map(|face| face.inverse(x, y))
    }
}

impl Cuts for PolyhedralNet {
    /// Each side of the polyhedron that the net tears, along the bank of the
    /// first face that has it.
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        self.cuts.clone()
    }

    fn seams(&self) -> Vec<Seam> {
        self.seams.clone()
    }
}
