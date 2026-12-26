//! How the numbers of a grid are to be turned into colours, as far as the user
//! says.

use std::fmt;

use clap::ValueEnum;
use serde::Deserialize;

/// A compiled-in colour map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Colormap {
    /// Perceptually uniform, dark blue to yellow
    Viridis,
    /// Diverging: blue, white, red
    BlueRed,
    /// Sea up to 0, land above it
    Elevation,
    /// Distinct colours for categories
    OkabeIto,
}

impl fmt::Display for Colormap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Viridis => "viridis",
            Self::BlueRed => "blue-red",
            Self::Elevation => "elevation",
            Self::OkabeIto => "okabe-ito",
        })
    }
}

/// What the numbers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Values {
    /// Quantities: interpolated between cells
    Continuous,
    /// Classes: each cell is one of them, and nothing lies between
    Categories,
}

/// What is left to the file and the defaults is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Style {
    pub(crate) colormap: Option<Colormap>,
    /// The values at the two ends of the colour map.
    pub(crate) range: Option<[f64; 2]>,
    pub(crate) values: Option<Values>,
}

/// Whether two numbers can be the ends of a colour map.
pub(crate) fn check_range([low, high]: [f64; 2]) -> Result<[f64; 2], String> {
    if !(low.is_finite() && high.is_finite()) {
        return Err("the ends of a range must be numbers".to_owned());
    }
    #[allow(clippy::float_cmp, reason = "only the very same number is no range")]
    if low == high {
        return Err("the two ends of a range must differ".to_owned());
    }
    Ok([low, high])
}

/// Reads `MIN,MAX`.
pub(crate) fn range(text: &str) -> Result<[f64; 2], String> {
    let wanted = || "expected MIN,MAX, such as -40,40".to_owned();
    let (low, high) = text.split_once(',').ok_or_else(wanted)?;
    let number = |part: &str| part.trim().parse().map_err(|_| wanted());
    check_range([number(low)?, number(high)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_two_numbers_that_differ() {
        assert_eq!(range("-40, 40.5"), Ok([-40.0, 40.5]));
        assert_eq!(range("3,-3"), Ok([3.0, -3.0]));
        for (text, want) in [
            ("1", "MIN,MAX"),
            ("a,2", "MIN,MAX"),
            ("1,b", "MIN,MAX"),
            ("1,2,3", "MIN,MAX"),
            ("nan,1", "must be numbers"),
            ("0,inf", "must be numbers"),
            ("2,2.0", "must differ"),
        ] {
            let got = range(text).unwrap_err();
            assert!(got.contains(want), "{text}: {got}");
        }
    }

    #[test]
    fn colour_maps_are_shown_as_they_are_typed() {
        for map in Colormap::value_variants() {
            let typed = map.to_possible_value().unwrap();
            assert_eq!(map.to_string(), typed.get_name());
        }
    }
}
