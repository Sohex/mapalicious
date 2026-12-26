//! Latitudes and longitudes: which variables they are, and what their numbers
//! say about the grid.

use netcdf_reader::NcVariable;

use super::decode::text;

/// How far past a pole, or round a full turn, rounding may take a coordinate.
pub(super) const SLACK: f64 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Lat,
    Lon,
}

/// What made a variable an axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FoundBy {
    /// `--lat-var` or `--lon-var`.
    Override,
    /// CF attributes.
    Cf,
    /// A common name.
    Name,
}

/// One side of a grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    /// The coordinate variable.
    pub variable: String,
    /// The dimension it runs along.
    pub dimension: String,
    pub found_by: FoundBy,
    /// Degrees, as stored.
    pub values: Vec<f64>,
}

/// Units that measure a length.
pub(super) fn is_length(units: &str) -> bool {
    matches!(
        units.trim(),
        "m" | "km"
            | "meter"
            | "meters"
            | "metre"
            | "metres"
            | "kilometer"
            | "kilometers"
            | "kilometre"
            | "kilometres"
    )
}

fn units_kind(units: &str) -> Option<Kind> {
    let rest = units.trim().strip_prefix("degree")?;
    match rest.strip_prefix('s').unwrap_or(rest) {
        "_north" | "_N" | "N" => Some(Kind::Lat),
        "_east" | "_E" | "E" => Some(Kind::Lon),
        _ => None,
    }
}

/// Whether nothing says the numbers are anything but degrees.
fn may_be_degrees(units: &str) -> bool {
    matches!(units.trim(), "" | "degrees" | "degree")
}

/// What the CF attributes make of a variable. `Err` if they say it is something
/// else, so that its name is not to be believed either.
pub(super) fn cf_kind(var: &NcVariable) -> Result<Option<Kind>, ()> {
    let standard = text(var, "standard_name").unwrap_or_default();
    let units = text(var, "units").unwrap_or_default();
    match standard.trim() {
        "latitude" => return Ok(Some(Kind::Lat)),
        "longitude" => return Ok(Some(Kind::Lon)),
        "" => {}
        _ => return Err(()),
    }
    if let Some(kind) = units_kind(&units) {
        return Ok(Some(kind));
    }
    if !may_be_degrees(&units) {
        return Err(());
    }
    Ok(match text(var, "axis").as_deref().map(str::trim) {
        Some("Y") => Some(Kind::Lat),
        Some("X") => Some(Kind::Lon),
        _ => None,
    })
}

fn name_kind(var: &NcVariable) -> Option<Kind> {
    match var.name.to_ascii_lowercase().as_str() {
        "lat" | "latitude" | "y" => Some(Kind::Lat),
        "lon" | "longitude" | "x" => Some(Kind::Lon),
        _ => None,
    }
}

/// What a one-dimensional variable is, and how that is known.
pub(super) fn kind_of(var: &NcVariable) -> Option<(Kind, FoundBy)> {
    match cf_kind(var) {
        Ok(Some(kind)) => Some((kind, FoundBy::Cf)),
        Ok(None) => name_kind(var).map(|kind| (kind, FoundBy::Name)),
        Err(()) => None,
    }
}

/// What a variable over two dimensions is, as curved grids have them.
pub(super) fn kind_of_curved(var: &NcVariable) -> Option<Kind> {
    match cf_kind(var) {
        Ok(Some(kind)) => Some(kind),
        Ok(None) => match var.name.to_ascii_lowercase().as_str() {
            "lat" | "latitude" | "nav_lat" => Some(Kind::Lat),
            "lon" | "longitude" | "nav_lon" => Some(Kind::Lon),
            _ => None,
        },
        Err(()) => None,
    }
}

/// Whether these are the numbers of rows or columns, counted from 0 or 1.
#[allow(clippy::float_cmp, reason = "whole numbers")]
pub(super) fn are_indices(values: &[f64]) -> bool {
    values.first().is_some_and(|&first| {
        (first == 0.0 || first == 1.0) && values.windows(2).all(|w| w[1] - w[0] == 1.0)
    })
}

/// The step from one longitude to the next, the short way round.
pub(super) fn turn(from: f64, to: f64) -> f64 {
    let step = (to - from).rem_euclid(360.0);
    if step > 180.0 { step - 360.0 } else { step }
}

fn steps(values: &[f64], kind: Kind) -> Vec<f64> {
    values
        .windows(2)
        .map(|w| match kind {
            Kind::Lat => w[1] - w[0],
            Kind::Lon => turn(w[0], w[1]),
        })
        .collect()
}

/// Whether the numbers can be an axis of this kind.
pub(super) fn check(values: &[f64], kind: Kind) -> Result<(), &'static str> {
    if values.len() < 2 {
        return Err("has fewer than two values");
    }
    if !values.iter().all(|v| v.is_finite()) {
        return Err("has missing values");
    }
    if kind == Kind::Lat && values.iter().any(|v| v.abs() > 90.0 + SLACK) {
        return Err("goes outside -90 to 90, so it is not in degrees of latitude");
    }
    let steps = steps(values, kind);
    if !(steps.iter().all(|&s| s > 0.0) || steps.iter().all(|&s| s < 0.0)) {
        return Err("does not run steadily one way");
    }
    if kind == Kind::Lon && steps.iter().sum::<f64>().abs() > 360.0 + SLACK {
        return Err("goes more than once round the globe");
    }
    Ok(())
}

/// How the values of an axis are spaced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spacing {
    /// Every so many degrees.
    Even(f64),
    /// At the latitudes of a Gaussian grid.
    Gaussian,
    Uneven,
}

/// The spacing of checked latitudes, or longitudes if `longitude`.
#[must_use]
pub fn spacing(values: &[f64], longitude: bool) -> Spacing {
    let kind = if longitude { Kind::Lon } else { Kind::Lat };
    let steps = steps(values, kind);
    #[allow(clippy::cast_precision_loss, reason = "an axis is short")]
    let mean = steps.iter().sum::<f64>() / steps.len() as f64;
    // Coordinates are often stored as f32.
    if steps.iter().all(|s| (s - mean).abs() <= SLACK * mean.abs()) {
        Spacing::Even(mean.abs())
    } else if !longitude && is_gaussian(values) {
        Spacing::Gaussian
    } else {
        Spacing::Uneven
    }
}

/// Whether the latitudes are those of the Gaussian grid with as many rows: the
/// angles whose sines are the roots of the Legendre polynomial of that degree.
fn is_gaussian(values: &[f64]) -> bool {
    let mut from_north = values.to_vec();
    from_north.sort_by(|a, b| b.total_cmp(a));
    from_north.iter().enumerate().all(|(row, value)| {
        (legendre_root(values.len(), row).asin().to_degrees() - value).abs() <= SLACK
    })
}

/// Root `row`, counting from the largest, by Newton's method.
#[allow(clippy::cast_precision_loss, reason = "an axis is short")]
fn legendre_root(degree: usize, row: usize) -> f64 {
    let n = degree as f64;
    let mut x = (std::f64::consts::PI * (row as f64 + 0.75) / (n + 0.5)).cos();
    for _ in 0..3 {
        let (mut value, mut before) = (x, 1.0);
        for k in 2..=degree {
            let k = k as f64;
            let next = ((2.0 * k - 1.0) * x * value - (k - 1.0) * before) / k;
            (value, before) = (next, value);
        }
        let slope = n * (x * value - before) / (x * x - 1.0);
        x -= value / slope;
    }
    x
}

/// Whether latitudes reach both poles: no further from each than one more row
/// would be.
pub(super) fn reaches_poles(values: &[f64]) -> bool {
    let mut rows = values.to_vec();
    rows.sort_by(f64::total_cmp);
    let (Some(&[south, above]), Some(&[below, north])) = (rows.first_chunk(), rows.last_chunk())
    else {
        return false;
    };
    south + 90.0 <= above - south + SLACK && 90.0 - north <= north - below + SLACK
}

/// Whether longitudes go all the way round: what is left is no wider than a
/// column.
pub(super) fn goes_round(values: &[f64]) -> bool {
    let steps = steps(values, Kind::Lon);
    let left = 360.0 - steps.iter().sum::<f64>().abs();
    let widest = steps[0].abs().max(steps[steps.len() - 1].abs());
    left <= 1.5 * widest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cf_units_are_known_in_their_spellings() {
        for units in [
            "degrees_north",
            "degree_north",
            "degree_N",
            "degrees_N",
            "degreeN",
            "degreesN",
        ] {
            assert_eq!(units_kind(units), Some(Kind::Lat), "{units}");
        }
        for units in ["degrees_east", "degree_E", "degreesE"] {
            assert_eq!(units_kind(units), Some(Kind::Lon), "{units}");
        }
        for units in ["degrees", "degree", "m", "north", "degrees_north_of"] {
            assert_eq!(units_kind(units), None, "{units}");
        }
    }

    #[test]
    fn lengths_are_told_from_degrees() {
        for units in ["m", "km", " metres ", "kilometer"] {
            assert!(is_length(units), "{units}");
        }
        assert!(!is_length("degrees") && !is_length("K"));
    }

    #[test]
    fn row_numbers_are_told_from_coordinates() {
        assert!(are_indices(&[0.0, 1.0, 2.0]));
        assert!(are_indices(&[1.0, 2.0]));
        for values in [&[2.0, 3.0][..], &[0.0, 2.0], &[0.5, 1.5], &[1.0, 0.0], &[]] {
            assert!(!are_indices(values), "{values:?}");
        }
    }

    #[test]
    fn what_cannot_be_an_axis_is_refused() {
        use Kind::{Lat, Lon};
        for (values, kind) in [
            (&[90.0, 0.0, -90.0][..], Lat),
            (&[-90.0, 90.0], Lat),
            (&[350.0, 0.0, 10.0], Lon),
            (&[10.0, 0.0, -10.0], Lon),
            (&[0.0, 180.0, 360.0], Lon),
            // Half a turn is eastwards, and rounding may take a pole or a whole
            // turn a little too far.
            (&[0.0, 90.0, 270.0], Lon),
            (&[90.0 + SLACK, -90.0 - SLACK], Lat),
            // Its steps add up to exactly a turn and the allowance.
            (&[-180.0, -60.0, 60.0, -179.999_000_000_000_05], Lon),
        ] {
            assert_eq!(check(values, kind), Ok(()), "{values:?}");
        }
        for (values, kind, why) in [
            (&[1.0][..], Lat, "fewer than two"),
            (&[0.0, f64::NAN], Lon, "missing"),
            (&[0.0, 90.01], Lat, "outside"),
            (&[-90.01, 0.0], Lat, "outside"),
            (&[0.0, 1.0, 1.0], Lat, "steadily"),
            (&[0.0, 1.0, 0.5], Lon, "steadily"),
            (&[0.0, 90.0, 180.0, 270.0, 0.0, 90.0], Lon, "more than once"),
        ] {
            let got = check(values, kind).unwrap_err();
            assert!(got.contains(why), "{values:?}: {got}");
        }
    }

    #[test]
    fn gaussian_latitudes_are_told_from_others() {
        // The two and three point Gauss rules.
        let two = (1.0_f64 / 3.0).sqrt().asin().to_degrees();
        let three = 0.6_f64.sqrt().asin().to_degrees();
        for values in [[three, 0.0, -three], [-three, 0.0, three]] {
            assert!(is_gaussian(&values));
        }
        assert!(is_gaussian(&[two, -two]));
        assert!(!is_gaussian(&[two + 0.01, -two]));
        assert_eq!(spacing(&[3.0, 2.0, 1.0], false), Spacing::Even(1.0));
        assert_eq!(spacing(&[350.0, 0.0, 10.0], true), Spacing::Even(10.0));
        assert_eq!(spacing(&[0.0, 10.0, 30.0], true), Spacing::Uneven);
        assert_eq!(spacing(&[0.0, 10.0, 30.0], false), Spacing::Uneven);
        // The allowance for rounding is in proportion to the step.
        assert_eq!(spacing(&[0.0, 0.1, 0.201], false), Spacing::Uneven);
    }

    #[test]
    fn poles_are_reached_from_within_a_row() {
        assert!(reaches_poles(&[67.5, 22.5, -22.5, -67.5]));
        assert!(reaches_poles(&[-90.0, 0.0, 90.0]));
        assert!(!reaches_poles(&[67.5, 22.5, -22.5]));
        assert!(!reaches_poles(&[22.5, -22.5, -67.5]));
        // Just a row from each pole.
        assert!(reaches_poles(&[30.0, -30.0]));
        // By the rows at that end, not the middle of the grid.
        assert!(!reaches_poles(&[80.0, 60.0, 0.0, -50.0, -60.0]));
        assert!(!reaches_poles(&[60.0, 50.0, 0.0, -60.0, -80.0]));
        assert!(!reaches_poles(&[0.0]));
    }

    #[test]
    fn a_turn_is_complete_within_a_column() {
        assert!(goes_round(&[0.0, 90.0, 180.0, 270.0]));
        assert!(goes_round(&[0.0, 90.0, 180.0, 270.0, 360.0]));
        assert!(goes_round(&[270.0, 180.0, 90.0, 0.0]));
        assert!(!goes_round(&[0.0, 90.0, 180.0]));
        assert!(goes_round(&[0.0, 90.0, 180.0, 250.0]));
    }
}
