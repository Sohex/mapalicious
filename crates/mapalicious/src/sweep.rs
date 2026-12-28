//! The orientation searches of the projections that only turn about the poles:
//! try every whole degree, or half degree for the butterfly, and keep the one
//! that cuts through least land.

use crate::{LandMask, Orientation, SolveError};

/// Latitudes a meridian is sampled at, from -89.9 to 89.9.
const LATITUDES: u32 = 720;
const END: f64 = 89.9;
/// Longitudes the equator is sampled at, from -180 with the end left out.
const LONGITUDES: u32 = 1440;

/// Which meridian is looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sweep {
    /// The middle of a map cut along the meridian opposite.
    CentralMeridian,
    /// The middle of the first of two hemispheres, cut along the meridians a
    /// quarter turn either side of it.
    HemisphereMeridian,
    /// As [`CentralMeridian`](Self::CentralMeridian), for the polar plate,
    /// which is cut along the equator whatever the meridian.
    PolarMeridian,
    /// The longitude of the butterfly's vertex on the equator, from 0 to 89.5
    /// by halves, and which of the four is where its wings touch.
    Butterfly,
}

/// What a sweep found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swept {
    /// The longitude brought to the middle, in degrees from -180 to 179. For
    /// the butterfly, that of its vertex on the equator from 0 to 89.5.
    pub meridian: f64,
    /// For the butterfly, which vertex its wings touch at, 0 to 3, counted
    /// eastward from `meridian`.
    pub join: Option<u8>,
    /// The turn that brings it there.
    pub orientation: Orientation,
    /// The share of the map's cut that is on land.
    pub cut: f64,
}

/// A longitude in -180..180.
fn wrap(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

fn share(land: u32, of: u32) -> f64 {
    f64::from(land) / f64::from(of)
}

/// The share of a meridian that is land.
fn meridian(mask: &LandMask, lon: f64) -> f64 {
    let step = 2.0 * END / f64::from(LATITUDES - 1);
    // As `numpy.linspace` has them; the last comes to the end exactly.
    let lat = |i: u32| f64::from(i) * step - END;
    let land = (0..LATITUDES).filter(|&i| mask.at(lon, lat(i))).count();
    share(u32::try_from(land).expect("few"), LATITUDES)
}

fn equator(mask: &LandMask) -> f64 {
    let lon = |i: u32| f64::from(i) * (360.0 / f64::from(LONGITUDES)) - 180.0;
    let land = (0..LONGITUDES).filter(|&i| mask.at(lon(i), 0.0)).count();
    share(u32::try_from(land).expect("few"), LONGITUDES)
}

/// The share of the half of the equator about `lon` that is land.
fn half_equator(mask: &LandMask, lon: f64) -> f64 {
    let step = 2.0 * END / f64::from(LATITUDES - 1);
    let along = |i: u32| wrap(lon - END + f64::from(i) * step);
    let land = (0..LATITUDES).filter(|&i| mask.at(along(i), 0.0)).count();
    share(u32::try_from(land).expect("few"), LATITUDES)
}

/// The butterfly's vertex longitude and join, for each of its costs.
fn butterflies() -> impl Iterator<Item = (f64, u8)> {
    (0..180_u32).flat_map(|i| (0..4).map(move |join| (f64::from(i) * 0.5, join)))
}

/// What the butterfly's cuts run over: the meridians through the vertex its
/// wings touch at and the one opposite, and the half of the equator about that
/// opposite vertex, along which both wings are notched. The Python leaves the
/// last out, and so cannot tell the two joins opposite each other apart.
fn butterfly_cost(mask: &LandMask, vertex: f64, join: u8) -> f64 {
    let at = |k: u8| wrap(vertex + 90.0 * f64::from(k));
    // The opposite vertex, two on: `wrap` takes care of passing the fourth.
    let torn = at(join + 2);
    meridian(mask, torn) + meridian(mask, at(join)) + half_equator(mask, torn)
}

impl Sweep {
    /// What each meridian costs, from -180 to 179 degrees: the land along the
    /// cut it gives, as a share of one meridian, so that the two cuts of the
    /// hemispheres add up to as much as 2.
    ///
    /// The butterfly has a cost for each vertex longitude and join, the joins
    /// of a longitude together, and its three cuts add up to as much as 3.
    #[must_use]
    pub fn costs(self, mask: &LandMask) -> Vec<f64> {
        if self == Self::Butterfly {
            return butterflies()
                .map(|(vertex, join)| butterfly_cost(mask, vertex, join))
                .collect();
        }
        (-180..180)
            .map(|c| {
                let c = f64::from(c);
                match self {
                    Self::CentralMeridian | Self::PolarMeridian => meridian(mask, wrap(c + 180.0)),
                    Self::HemisphereMeridian => {
                        meridian(mask, wrap(c + 90.0)) + meridian(mask, wrap(c - 90.0))
                    }
                    Self::Butterfly => unreachable!("returned above"),
                }
            })
            .collect()
    }

    /// The meridian that costs least, the first of them from -180 if several
    /// do.
    ///
    /// # Errors
    ///
    /// [`SolveError`] for a world with hardly any land, or hardly any sea, as
    /// [`Solver::new`](crate::Solver::new) has it.
    ///
    /// # Panics
    ///
    /// Never: there are 360 meridians.
    pub fn best(self, mask: &LandMask) -> Result<Swept, SolveError> {
        SolveError::check(mask)?;
        let costs = self.costs(mask);
        let mut best = 0;
        for (i, &cost) in costs.iter().enumerate() {
            if cost < costs[best] {
                best = i;
            }
        }
        if self == Self::Butterfly {
            let (vertex, join) = butterflies().nth(best).expect("a cost each");
            // At rest the wings touch at longitude 90, which is join 1 from 0.
            let turn = vertex + 90.0 * (f64::from(join) - 1.0);
            return Ok(Swept {
                meridian: vertex,
                join: Some(join),
                orientation: Orientation::about_poles(turn),
                cut: costs[best] / 3.0,
            });
        }
        let degrees = f64::from(u16::try_from(best).expect("a degree")) - 180.0;
        let cut = match self {
            Self::CentralMeridian => costs[best],
            Self::HemisphereMeridian => costs[best] / 2.0,
            Self::PolarMeridian => equator(mask),
            Self::Butterfly => unreachable!("returned above"),
        };
        Ok(Swept {
            meridian: degrees,
            join: None,
            orientation: Orientation::about_poles(degrees),
            cut,
        })
    }
}
