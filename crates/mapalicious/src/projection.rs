//! What every projection provides.

/// The bounding box of a map in plane coordinates, y pointing up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
}

/// A map projection, given as its inverse: from the plane to the globe.
///
/// A projection is fixed. To turn the world under the map, apply an
/// [`Orientation`](crate::Orientation) to what [`inverse`](Self::inverse)
/// returns.
pub trait Projection: Sync {
    /// The box holding the whole map.
    fn extent(&self) -> Extent;

    /// The unit vector shown at a plane point, in the rest position, with y
    /// north. `None` if the point is off the map or not finite. The map's
    /// border counts as on it.
    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]>;
}

/// A projection that says where its map tears the globe, which judging it
/// needs: see [`Survey`](crate::Survey).
pub trait Cuts: Projection {
    /// The cuts, each once: a line of the plane, as its corners, along **one**
    /// of the two banks, with every point of it on the map. A globe cut along a
    /// curve shows it twice on the map's border, and only one of the two is
    /// given.
    fn cuts(&self) -> Vec<Vec<(f64, f64)>>;

    /// The straight lines of the plane along which the map's scale or direction
    /// jumps: the sides of a polyhedron's faces. A map that is smooth inside
    /// its border has none.
    fn seams(&self) -> Vec<Seam> {
        Vec::new()
    }
}

/// A straight line of a map where its derivatives jump.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seam {
    pub ends: [(f64, f64); 2],
    /// Whether the map runs on across it, so that a great circle bends there.
    /// Otherwise it is one bank of a cut.
    pub folded: bool,
}
