//! The projections besides the tetrahedral rectangle, and the one list of all
//! of them.
//!
//! Each is a fixed inverse in a rest position, but for the Dymaxion, whose net
//! is chosen for a world. A central meridian is a turn
//! about the polar axis ([`Orientation::about_poles`](crate::Orientation::about_poles)),
//! and no parameter of the projection.

pub(crate) mod dymaxion;
pub(crate) mod equal_earth;
pub(crate) mod lambert;
pub(crate) mod net;
pub(crate) mod winkel;

pub use dymaxion::{DymaxionNet, NetError};
pub use equal_earth::EqualEarth;
pub use lambert::Lambert;
pub use net::{MOST_FACES, NetFace, PolyhedralNet};
pub use winkel::WinkelTripel;

use crate::{Cuts, Sweep, TetraRect};

/// How far past its outline, in the plane or in radians, a point still counts
/// as on a map: rounding, so that the border is on it.
const SLACK: f64 = 1e-12;

/// The corners a curved cut is given by. The chords between them keep within a
/// few millionths of the outline.
const CORNERS: u32 = 720;

/// The unit vector at a longitude and latitude given by their sines and cosines.
fn vector((sin_lon, cos_lon): (f64, f64), (sin_lat, cos_lat): (f64, f64)) -> [f64; 3] {
    [cos_lat * sin_lon, sin_lat, cos_lat * cos_lon]
}

/// The right-hand side of a map whose pole lines are straight and whose sides
/// are the antimeridian, from the south, `forward` taking a latitude to it.
fn side(forward: impl Fn(f64) -> (f64, f64)) -> Vec<Vec<(f64, f64)>> {
    let latitude = |i: u32| (f64::from(i) / f64::from(CORNERS) - 0.5) * std::f64::consts::PI;
    vec![(0..=CORNERS).map(|i| forward(latitude(i))).collect()]
}

/// How the orientation that suits a world is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// The solver's search over all rotations: [`Solver`](crate::Solver).
    Search,
    /// A sweep over meridians.
    Sweep(Sweep),
    /// A search for an attitude and a net to go with it:
    /// [`solve_dymaxion`](crate::solve_dymaxion).
    Net,
}

/// Every projection there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionKind {
    TetraRect,
    EqualEarth,
    Lambert,
    LambertPolar,
    WinkelTripel,
    Butterfly,
    Dymaxion,
}

impl ProjectionKind {
    /// All of them.
    pub const ALL: [Self; 7] = [
        Self::TetraRect,
        Self::EqualEarth,
        Self::Lambert,
        Self::LambertPolar,
        Self::WinkelTripel,
        Self::Butterfly,
        Self::Dymaxion,
    ];

    /// The name in commands and files.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::TetraRect => "tetra-rect",
            Self::EqualEarth => "equal-earth",
            Self::Lambert => "lambert",
            Self::LambertPolar => "lambert-polar",
            Self::WinkelTripel => "winkel-tripel",
            Self::Butterfly => "butterfly",
            Self::Dymaxion => "dymaxion",
        }
    }

    /// The name for people.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::TetraRect => "Tetrahedral rectangle",
            Self::EqualEarth => "Equal Earth",
            Self::Lambert => "Lambert equal-area hemispheres",
            Self::LambertPolar => "Lambert equal-area hemispheres, polar",
            Self::WinkelTripel => "Winkel tripel",
            Self::Butterfly => "Cahill butterfly",
            Self::Dymaxion => "Dymaxion",
        }
    }

    /// The projection of this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// How its orientation is found.
    #[must_use]
    pub fn method(self) -> Method {
        match self {
            Self::TetraRect => Method::Search,
            Self::EqualEarth | Self::WinkelTripel => Method::Sweep(Sweep::CentralMeridian),
            Self::Lambert => Method::Sweep(Sweep::HemisphereMeridian),
            Self::LambertPolar => Method::Sweep(Sweep::PolarMeridian),
            Self::Butterfly => Method::Sweep(Sweep::Butterfly),
            Self::Dymaxion => Method::Net,
        }
    }

    /// The projection itself, the Dymaxion in its
    /// [standard net](DymaxionNet::standard).
    #[must_use]
    pub fn build(self) -> Box<dyn Cuts> {
        self.build_with(None)
    }

    /// The projection itself, the Dymaxion unfolded as `net` says. The others
    /// have no use for one.
    #[must_use]
    pub fn build_with(self, net: Option<&DymaxionNet>) -> Box<dyn Cuts> {
        match self {
            Self::TetraRect => Box::new(TetraRect::new()),
            Self::EqualEarth => Box::new(EqualEarth),
            Self::Lambert => Box::new(Lambert::equatorial()),
            Self::LambertPolar => Box::new(Lambert::polar()),
            Self::WinkelTripel => Box::new(WinkelTripel),
            Self::Butterfly => Box::new(PolyhedralNet::butterfly()),
            Self::Dymaxion => Box::new(net.copied().unwrap_or_else(DymaxionNet::standard).map()),
        }
    }
}
