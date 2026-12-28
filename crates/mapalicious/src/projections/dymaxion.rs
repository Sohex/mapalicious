//! The Dymaxion map: the icosahedron, unfolded into a net. Which of its sides
//! stay joined is chosen to suit a world, so the net is data, a
//! [`DymaxionNet`], where every other map is fixed.

use std::error::Error;
use std::f64::consts::TAU;
use std::fmt;

use super::PolyhedralNet;
use crate::vector_from_lonlat;

/// The icosahedron's faces, anticlockwise seen from outside: five about the
/// north pole, the band's five pointing south and five pointing north, and five
/// about the south pole.
pub(crate) const FACES: [[usize; 3]; 20] = {
    let mut faces = [[0; 3]; 20];
    let mut k = 0;
    while k < 5 {
        let (north, south) = (1 + k, 6 + k);
        let (next_north, next_south) = (1 + (k + 1) % 5, 6 + (k + 1) % 5);
        faces[k] = [0, north, next_north];
        faces[5 + k] = [north, south, next_north];
        faces[10 + k] = [next_north, south, next_south];
        faces[15 + k] = [11, next_south, south];
        k += 1;
    }
    faces
};

/// The icosahedron at rest: a vertex at each pole, and one of the northern ring
/// at longitude -180.
pub(crate) fn vertices() -> [[f64; 3]; 12] {
    let ring = 0.5_f64.atan().to_degrees();
    std::array::from_fn(|i| match i {
        0 => [0.0, 1.0, 0.0],
        11 => [0.0, -1.0, 0.0],
        _ => {
            // Five to a ring, so those of the second go once round and on.
            let k = u8::try_from(i - 1).expect("ten");
            let (from, lat) = if i < 6 {
                (180.0, ring)
            } else {
                (-144.0, -ring)
            };
            vector_from_lonlat(from + 72.0 * f64::from(k), lat)
        }
    })
}

/// The two vertices that two faces both have, in the order of the first, if
/// they have exactly two.
pub(crate) fn shared(a: usize, b: usize) -> Option<[usize; 2]> {
    let mut both = FACES[a].into_iter().filter(|v| FACES[b].contains(v));
    let pair = [both.next()?, both.next()?];
    both.next().is_none().then_some(pair)
}

/// Why something is not a net.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NetError {
    /// Not an entry for each of the 20 faces.
    Length(usize),
    /// A parent that is no face, nor -1.
    NotAFace { face: usize, parent: i64 },
    /// Not one face with no parent.
    Roots(usize),
    /// A face hung from one it shares no side with.
    Apart { face: usize, parent: usize },
    /// A face whose parents go round in a circle and never reach the root.
    Loop(usize),
    /// An angle that is not a finite number.
    Angle(f64),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Length(n) => write!(f, "tree_parent must have 20 entries, one a face, not {n}"),
            Self::NotAFace { face, parent } => write!(
                f,
                "face {face} has the parent {parent}, which is neither a face, 0 to 19, nor -1"
            ),
            Self::Roots(n) => write!(f, "tree_parent must have exactly one -1, the root, not {n}"),
            Self::Apart { face, parent } => write!(
                f,
                "face {face} cannot be unfolded from face {parent}: they share no side"
            ),
            Self::Loop(face) => write!(
                f,
                "tree_parent is no tree: face {face}'s parents never reach the root"
            ),
            Self::Angle(angle) => write!(f, "the angle must be a finite number, not {angle}"),
        }
    }
}

impl Error for NetError {}

/// How the icosahedron is unfolded: the tree of faces, each joined to the one
/// it is unfolded from, and the turn of the whole net on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DymaxionNet {
    parents: [Option<usize>; 20],
    angle: f64,
}

/// The corners of each face laid flat, in the order of [`FACES`].
pub(crate) type Layout = [[[f64; 2]; 3]; 20];

/// The third corner of the equilateral triangle on the side from `p` to `q`, on
/// the side away from `other`.
fn third_corner(p: [f64; 2], q: [f64; 2], other: [f64; 2]) -> [f64; 2] {
    let middle = [f64::midpoint(p[0], q[0]), f64::midpoint(p[1], q[1])];
    // Across the side, as long as the triangle is high.
    let height = 3.0_f64.sqrt() / 2.0;
    let across = [(p[1] - q[1]) * height, (q[0] - p[0]) * height];
    let towards = across[0] * (other[0] - middle[0]) + across[1] * (other[1] - middle[1]);
    let sign = -towards.signum();
    std::array::from_fn(|i| middle[i] + sign * across[i])
}

/// The length of a side, which is the chord between two neighbouring vertices.
pub(crate) fn side() -> f64 {
    let v = vertices();
    let [a, b, _] = FACES[0];
    (0..3)
        .map(|i| (v[a][i] - v[b][i]).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Lays the faces flat along a tree, which must be one: the root on the x axis,
/// then each face against its parent.
pub(crate) fn unfold(parents: &[Option<usize>; 20]) -> Layout {
    let side = side();
    let mut layout: Layout = [[[0.0; 2]; 3]; 20];
    let mut waiting: Vec<usize> = (0..20).filter(|&f| parents[f].is_none()).collect();
    for &root in &waiting {
        layout[root] = [
            [0.0, 0.0],
            [side, 0.0],
            [side / 2.0, side * 3.0_f64.sqrt() / 2.0],
        ];
    }
    while let Some(parent) = waiting.pop() {
        for face in (0..20).filter(|&f| parents[f] == Some(parent)) {
            let [p, q] = shared(face, parent).expect("a tree of neighbours");
            let at = |v: usize| {
                let corner = FACES[parent].iter().position(|&w| w == v);
                layout[parent][corner.expect("a shared vertex")]
            };
            let odd = FACES[parent]
                .into_iter()
                .find(|&v| v != p && v != q)
                .expect("a third vertex");
            let (p_at, q_at) = (at(p), at(q));
            let third = third_corner(p_at, q_at, at(odd));
            layout[face] = FACES[face].map(|v| match v {
                _ if v == p => p_at,
                _ if v == q => q_at,
                _ => third,
            });
            waiting.push(face);
        }
    }
    layout
}

/// A layout turned about the origin, anticlockwise by `angle` radians.
pub(crate) fn turned(layout: &Layout, angle: f64) -> Layout {
    let (sin, cos) = angle.sin_cos();
    layout.map(|face| face.map(|[x, y]| [cos * x - sin * y, sin * x + cos * y]))
}

impl DymaxionNet {
    /// A net from the face each face is unfolded from, -1 for the one it
    /// starts at, and the angle in radians the whole is turned by,
    /// anticlockwise.
    ///
    /// # Errors
    ///
    /// A [`NetError`] if that is not a tree over all 20 faces, joining only
    /// faces that share a side.
    ///
    /// Every such tree's net lies flat: no unfolding of the icosahedron along
    /// its sides overlaps itself (Horiyama and Shoji, "Edge unfoldings of
    /// Platonic solids never overlap", 2011; a test here goes through all
    /// 5,184,000), so there is nothing more to check.
    pub fn new(tree_parent: &[i64], angle: f64) -> Result<Self, NetError> {
        if tree_parent.len() != 20 {
            return Err(NetError::Length(tree_parent.len()));
        }
        if !angle.is_finite() {
            return Err(NetError::Angle(angle));
        }
        let mut parents = [None; 20];
        for (face, &parent) in tree_parent.iter().enumerate() {
            if parent == -1 {
                continue;
            }
            let parent = usize::try_from(parent)
                .ok()
                .filter(|&p| p < 20)
                .ok_or(NetError::NotAFace { face, parent })?;
            if shared(face, parent).is_none() {
                return Err(NetError::Apart { face, parent });
            }
            parents[face] = Some(parent);
        }
        let roots = parents.iter().filter(|p| p.is_none()).count();
        if roots != 1 {
            return Err(NetError::Roots(roots));
        }
        for face in 0..20 {
            // A path to the root passes each face at most once.
            let mut at = Some(face);
            for _ in 0..20 {
                at = at.and_then(|f| parents[f]);
            }
            if at.is_some() {
                return Err(NetError::Loop(face));
            }
        }
        Ok(Self { parents, angle })
    }

    /// The net drawn when none has been chosen for a world: the ten faces of
    /// the band in a level strip, west to east from longitude -180, with the
    /// five about each pole standing on it and hanging from it.
    ///
    /// Fuller's own layout cuts two faces into pieces, which a net of whole
    /// faces cannot do, and it goes with his way of placing the icosahedron.
    ///
    /// # Panics
    ///
    /// Never: the tree is one.
    #[must_use]
    pub fn standard() -> Self {
        // Each face of the strip hangs from the one west of it, and each cap
        // from its face of the strip; the strip starts under face 0.
        let tree = [
            -1, 6, 7, 8, 9, 0, 10, 11, 12, 13, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14,
        ];
        // The root's third side, which the strip is joined to, is turned level
        // with the face above it.
        Self::new(&tree, 2.0 * TAU / 3.0).expect("a net")
    }

    /// The face each face is unfolded from, or -1.
    ///
    /// # Panics
    ///
    /// Never: there are 20 faces.
    #[must_use]
    pub fn tree_parent(&self) -> [i64; 20] {
        self.parents
            .map(|p| p.map_or(-1, |p| i64::try_from(p).expect("a face")))
    }

    /// The turn of the net on the page, anticlockwise, in radians.
    #[must_use]
    pub fn angle(&self) -> f64 {
        self.angle
    }

    /// The map: the icosahedron at rest, unfolded this way.
    #[must_use]
    pub fn map(&self) -> PolyhedralNet {
        let joined: Vec<(usize, usize)> = (0..20)
            .filter_map(|f| self.parents[f].map(|p| (f, p)))
            .collect();
        let layout = turned(&unfold(&self.parents), self.angle.rem_euclid(TAU));
        PolyhedralNet::new(&vertices(), &FACES, &layout, &joined)
    }
}

#[cfg(test)]
mod tests;
