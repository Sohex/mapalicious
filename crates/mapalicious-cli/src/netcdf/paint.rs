//! Deciding what colour each value of a grid is, and saying what was decided.

use mapalicious::BACKGROUND;

use super::choose::Grid;
use super::colour;
use crate::Failure;
use crate::style::{Colormap, Style, Values};

/// The most distinct whole values taken for categories without being told.
const FEW: usize = 32;
/// The most categories there can be.
const MOST: usize = 256;
/// The most categories listed.
const LISTED: usize = 24;

/// How a grid's values become colours.
#[derive(Debug, PartialEq)]
pub(super) enum Paint {
    /// Every value is missing.
    Nothing,
    /// A colour map stretched between two values, `low <= high`.
    Scale {
        map: Colormap,
        low: f64,
        high: f64,
        reversed: bool,
    },
    /// A colour for each of the values, in order.
    Classes {
        values: Vec<f64>,
        colours: Vec<[u8; 3]>,
    },
}

impl Paint {
    /// Whether a cell is one thing or another, with nothing between.
    pub(super) fn is_categories(&self) -> bool {
        matches!(self, Self::Classes { .. })
    }

    /// The colour of a value; the background's if it is missing.
    pub(super) fn colour(&self, value: f64) -> [u8; 3] {
        if value.is_nan() {
            return BACKGROUND;
        }
        match self {
            Self::Nothing => BACKGROUND,
            &Self::Scale {
                map,
                low,
                high,
                reversed,
            } => {
                let value = value.clamp(low, high);
                let t = fraction(value, low, high);
                let t = if reversed { 1.0 - t } else { t };
                match map {
                    Colormap::Viridis | Colormap::OkabeIto => colour::viridis(t),
                    Colormap::BlueRed => colour::blue_red(t),
                    // The shore is at 0 whatever the range.
                    Colormap::Elevation if value > 0.0 => {
                        colour::land(fraction(value, low.max(0.0), high))
                    }
                    Colormap::Elevation => colour::sea(fraction(value, low, high.min(0.0))),
                }
            }
            Self::Classes { values, colours } => values
                .binary_search_by(|v| v.total_cmp(&(value + 0.0)))
                .map_or(BACKGROUND, |i| colours[i]),
        }
    }
}

/// How far `value` is from `low` to `high`; half way if they are the same.
fn fraction(value: f64, low: f64, high: f64) -> f64 {
    if high > low {
        // Halved, so that the widest range does not overflow.
        (value / 2.0 - low / 2.0) / (high / 2.0 - low / 2.0)
    } else {
        0.5
    }
}

/// The distinct numbers among `values`, in order, or `None` if there are more
/// than `most`. Missing ones are passed over.
fn distinct(values: impl Iterator<Item = f64>, most: usize) -> Option<Vec<f64>> {
    let mut found: Vec<f64> = Vec::new();
    for value in values.filter(|v| !v.is_nan()) {
        // One zero, not two.
        let value = value + 0.0;
        if let Err(at) = found.binary_search_by(|v| v.total_cmp(&value)) {
            if found.len() == most {
                return None;
            }
            found.insert(at, value);
        }
    }
    Some(found)
}

/// Why a grid's values look like categories, if they do.
fn why_categories(grid: &Grid) -> Option<&'static str> {
    if !grid.flags.is_empty() {
        return Some("it has flag_values");
    }
    let unitless = matches!(grid.units.as_deref().map(str::trim), None | Some("" | "1"));
    let few = || {
        distinct(grid.values.iter().copied(), FEW)
            .is_some_and(|v| !v.is_empty() && v.iter().all(|v| v.fract() == 0.0))
    };
    (unitless && few()).then_some("a few whole numbers and no units")
}

/// A number to at most four decimal places.
fn short(value: f64) -> String {
    super::report::short(value)
}

fn flag(grid: &Grid, value: f64) -> Option<&str> {
    #[allow(clippy::float_cmp, reason = "the very value the file names")]
    let named = grid.flags.iter().find(|(v, _)| *v == value);
    named.map(|(_, meaning)| meaning.as_str())
}

/// Categories, each with its colour, and what to say of them.
fn classes(grid: &Grid, map: Colormap) -> Result<(Paint, Vec<String>), Failure> {
    let flagged = grid.flags.iter().map(|&(v, _)| v);
    let values = distinct(flagged.chain(grid.values.iter().copied()), MOST).ok_or_else(|| {
        Failure::Usage(format!(
            "{} has more than {MOST} different values, too many to be categories",
            grid.name
        ))
    })?;
    let mut colours = Vec::new();
    let mut listed = Vec::new();
    #[allow(clippy::cast_precision_loss, reason = "at most MOST")]
    for (i, &value) in values.iter().enumerate() {
        let (colour, name) = if map == Colormap::OkabeIto {
            colour::class(i)
        } else {
            // Spread evenly along the map, as for classes that have an order.
            let t = fraction(i as f64, 0.0, (values.len() - 1) as f64);
            let paint = Paint::Scale {
                map,
                low: 0.0,
                high: 1.0,
                reversed: false,
            };
            let colour = paint.colour(t);
            let [r, g, b] = colour;
            (colour, format!("#{r:02x}{g:02x}{b:02x}"))
        };
        colours.push(colour);
        let meaning = flag(grid, value).map_or_else(String::new, |m| format!(" ({m})"));
        listed.push(format!("{}{meaning} {name}", short(value)));
    }
    let mut notes = Vec::new();
    if listed.len() > LISTED {
        let more = listed.len() - LISTED;
        listed.truncate(LISTED);
        listed.push(format!("and {more} more"));
    }
    if !listed.is_empty() {
        notes.push(format!("colours: {}", listed.join(", ")));
    }
    if map == Colormap::OkabeIto && values.len() > colour::CLASS_COLOURS {
        notes.push(format!(
            "warning: {} categories are more than there are colours, so some share one",
            values.len()
        ));
    }
    Ok((Paint::Classes { values, colours }, notes))
}

/// Chooses how to colour a grid, and says what was chosen and why.
pub(super) fn paint(grid: &Grid, style: &Style) -> Result<(Paint, Vec<String>), Failure> {
    let looks = why_categories(grid);
    let categories = match style.values {
        Some(values) => values == Values::Categories,
        None => style.colormap == Some(Colormap::OkabeIto) || looks.is_some(),
    };
    let present = grid.values.iter().copied().filter(|v| !v.is_nan());
    let (low, high) = present.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| {
        (low.min(v), high.max(v))
    });
    let mut notes = Vec::new();
    let units = grid.units.as_deref().map(str::trim).unwrap_or_default();
    let units = match units {
        "" | "1" => String::new(),
        units => format!(" {units}"),
    };
    if low <= high {
        notes.push(format!(
            "values from {} to {}{units}",
            short(low),
            short(high)
        ));
    }

    if categories {
        let map = style.colormap.unwrap_or(Colormap::OkabeIto);
        let why = match (style.values, style.colormap, looks) {
            (Some(_), ..) => "as you said",
            (None, Some(Colormap::OkabeIto), None) => "as okabe-ito is for them",
            _ => looks.unwrap_or_default(),
        };
        notes.push(format!(
            "drawn as categories, {why}, with colour map {map}; --values continuous to blend \
             between cells instead"
        ));
        if style.range.is_some() {
            notes
                .push("warning: a range means nothing for categories, so it is ignored".to_owned());
        }
        let (paint, more) = classes(grid, map)?;
        notes.extend(more);
        return Ok((paint, notes));
    }

    let map = style.colormap.unwrap_or(Colormap::Viridis);
    if map == Colormap::OkabeIto {
        return Err(Failure::Usage(
            "colour map okabe-ito is for categories, not --values continuous".to_owned(),
        ));
    }
    let (low, high, source) = match style.range {
        Some([low, high]) => (low, high, "the range you gave"),
        None if low <= high => (low, high, "the range of the data"),
        None => {
            notes.push("warning: every value is missing, so only the background shows".to_owned());
            return Ok((Paint::Nothing, notes));
        }
    };
    let backwards = low > high;
    let (low, high) = (low.min(high), low.max(high));
    notes.push(format!(
        "drawn as continuous, with colour map {map} over {source}, {} to {}{units}; values \
         beyond it take the end colours",
        short(low),
        short(high)
    ));
    if backwards {
        notes.push(if map == Colormap::Elevation {
            "the range runs backwards; elevation has its sea and land, so it is turned round"
                .to_owned()
        } else {
            "the range runs backwards, so the colour map is reversed".to_owned()
        });
    }
    #[allow(clippy::float_cmp, reason = "one value in the whole grid")]
    if low == high {
        notes.push("the field is constant, so it is all one colour".to_owned());
    }
    let paint = Paint::Scale {
        map,
        low,
        high,
        reversed: backwards && map != Colormap::Elevation,
    };
    Ok((paint, notes))
}

#[cfg(test)]
mod tests {
    use super::super::axes::{Axis, FoundBy};
    use super::*;

    fn grid(units: Option<&str>, values: &[f64]) -> Grid {
        let axis = || Axis {
            variable: String::new(),
            dimension: String::new(),
            found_by: FoundBy::Cf,
            values: Vec::new(),
        };
        Grid {
            name: "v".to_owned(),
            units: units.map(str::to_owned),
            long_name: None,
            flags: Vec::new(),
            lat: axis(),
            lon: axis(),
            values: values.to_vec(),
            missing: values.iter().map(|v| v.is_nan()).collect(),
        }
    }

    fn made(grid: &Grid, style: &Style) -> (Paint, String) {
        let (paint, notes) = paint(grid, style).unwrap();
        (paint, notes.join("\n"))
    }

    fn style(colormap: Option<Colormap>, range: Option<[f64; 2]>) -> Style {
        Style {
            colormap,
            range,
            values: None,
        }
    }

    const PLAIN: Style = Style {
        colormap: None,
        range: None,
        values: None,
    };

    #[test]
    fn a_few_whole_numbers_without_units_are_categories() {
        let many: Vec<f64> = (0..33).map(f64::from).collect();
        for (units, values, want) in [
            (None, &[0.0, 1.0, f64::NAN][..], true),
            (Some("1"), &[0.0, 1.0], true),
            (Some(" "), &[0.0, 1.0], true),
            (None, &many[..32], true),
            (None, &many, false),
            (None, &[0.0, 0.5], false),
            (Some("m"), &[0.0, 1.0], false),
            (Some("%"), &[0.0, 100.0], false),
            (None, &[f64::NAN], false),
        ] {
            let got = why_categories(&grid(units, values)).is_some();
            assert_eq!(got, want, "{units:?} {values:?}");
        }
        let mut flagged = grid(Some("m"), &[0.5]);
        flagged.flags = vec![(0.0, "sea".to_owned())];
        assert_eq!(why_categories(&flagged), Some("it has flag_values"));
    }

    #[test]
    fn categories_take_their_colours_in_order_of_value() {
        let mut grid = grid(None, &[5.0, -0.0, 5.0, 2.0]);
        grid.flags = vec![(0.0, "sea".to_owned()), (9.0, "ice".to_owned())];
        let (paint, notes) = made(&grid, &PLAIN);
        // A class listed but not present keeps its place.
        assert_eq!(paint.colour(0.0), [0, 114, 178]);
        assert_eq!(paint.colour(-0.0), [0, 114, 178]);
        assert_eq!(paint.colour(2.0), [230, 159, 0]);
        assert_eq!(paint.colour(5.0), [0, 158, 115]);
        assert_eq!(paint.colour(9.0), [240, 228, 66]);
        assert_eq!(paint.colour(f64::NAN), BACKGROUND);
        assert_eq!(paint.colour(3.0), BACKGROUND);
        assert!(notes.contains("colours: 0 (sea) blue, 2 orange, 5 bluish green, 9 (ice) yellow"));
        assert!(notes.contains("it has flag_values"), "{notes}");
    }

    #[test]
    fn categories_on_a_sequential_map_are_spread_along_it() {
        let grid = grid(None, &[1.0, 2.0, 3.0]);
        let (paint, notes) = made(&grid, &style(Some(Colormap::Viridis), None));
        assert!(paint.is_categories());
        assert_eq!(paint.colour(1.0), colour::viridis(0.0));
        assert_eq!(paint.colour(2.0), colour::viridis(0.5));
        assert_eq!(paint.colour(3.0), colour::viridis(1.0));
        assert!(notes.contains("1 #440154"), "{notes}");
        assert!(!notes.contains("share"), "{notes}");
    }

    #[test]
    fn many_categories_are_listed_in_part_and_warned_of() {
        let values: Vec<f64> = (0..30).map(f64::from).collect();
        let forced = Style {
            values: Some(Values::Categories),
            ..PLAIN
        };
        let (_, notes) = made(&grid(None, &values), &forced);
        assert!(
            notes.contains("23 dark grey") || notes.contains("23 light grey"),
            "{notes}"
        );
        assert!(notes.contains("and 6 more"), "{notes}");
        assert!(
            notes.contains("30 categories are more than there are colours"),
            "{notes}"
        );
        assert!(notes.contains("as you said"), "{notes}");
        let (_, notes) = made(&grid(None, &values[..24]), &forced);
        assert!(!notes.contains("more"), "{notes}");

        let most: Vec<f64> = (0..256).map(f64::from).collect();
        assert!(paint(&grid(None, &most), &forced).is_ok());
        let over: Vec<f64> = (0..257).map(f64::from).collect();
        let got = paint(&grid(None, &over), &forced).unwrap_err();
        assert!(got.to_string().contains("more than 256"), "{got}");
    }

    #[test]
    fn okabe_ito_means_categories_and_a_range_nothing_to_them() {
        let grid = grid(Some("K"), &[1.5, 2.5]);
        let (paint_, notes) = made(&grid, &style(Some(Colormap::OkabeIto), Some([0.0, 1.0])));
        assert!(paint_.is_categories());
        assert!(notes.contains("as okabe-ito is for them"), "{notes}");
        assert!(notes.contains("a range means nothing"), "{notes}");
        let refused = Style {
            values: Some(Values::Continuous),
            ..style(Some(Colormap::OkabeIto), None)
        };
        assert_eq!(paint(&grid, &refused).unwrap_err().status(), 2);
    }

    #[test]
    fn a_quantity_is_coloured_over_the_data_or_the_range_given() {
        let grid = grid(Some("K"), &[10.0, f64::NAN, 30.0]);
        let (got, notes) = made(&grid, &PLAIN);
        assert_eq!(got.colour(10.0), colour::viridis(0.0));
        assert_eq!(got.colour(15.0), colour::viridis(0.25));
        assert_eq!(got.colour(30.0), colour::viridis(1.0));
        assert!(notes.contains("values from 10 to 30 K"), "{notes}");
        assert!(
            notes.contains("the range of the data, 10 to 30 K"),
            "{notes}"
        );
        assert!(!notes.contains("backwards") && !notes.contains("constant"));

        let (got, notes) = made(&grid, &style(Some(Colormap::BlueRed), Some([0.0, 20.0])));
        assert_eq!(got.colour(5.0), colour::blue_red(0.25));
        // Beyond the ends are the end colours.
        assert_eq!(got.colour(-7.0), colour::blue_red(0.0));
        assert_eq!(got.colour(30.0), colour::blue_red(1.0));
        assert!(notes.contains("the range you gave, 0 to 20 K"), "{notes}");

        let (got, notes) = made(&grid, &style(None, Some([20.0, 0.0])));
        assert_eq!(got.colour(5.0), colour::viridis(0.75));
        assert_eq!(got.colour(30.0), colour::viridis(0.0));
        assert!(notes.contains("so the colour map is reversed"), "{notes}");
    }

    #[test]
    fn elevation_has_its_shore_at_zero_whatever_the_range() {
        let grid = grid(Some("m"), &[-100.0, 300.0]);
        let elevation = |range| made(&grid, &style(Some(Colormap::Elevation), range));
        let (got, _) = elevation(None);
        assert_eq!(got.colour(-100.0), colour::sea(0.0));
        assert_eq!(got.colour(-50.0), colour::sea(0.5));
        assert_eq!(got.colour(0.0), colour::sea(1.0));
        assert_eq!(got.colour(150.0), colour::land(0.5));
        assert_eq!(got.colour(300.0), colour::land(1.0));
        // All land, and all sea, take the whole of their half.
        let (got, _) = elevation(Some([100.0, 300.0]));
        assert_eq!(got.colour(200.0), colour::land(0.5));
        assert_eq!(got.colour(-100.0), colour::land(0.0));
        let (got, _) = elevation(Some([-300.0, -100.0]));
        assert_eq!(got.colour(-200.0), colour::sea(0.5));
        assert_eq!(got.colour(300.0), colour::sea(1.0));
        // Turned round, not reversed.
        let (got, notes) = elevation(Some([300.0, -100.0]));
        assert_eq!(got.colour(300.0), colour::land(1.0));
        assert!(notes.contains("so it is turned round"), "{notes}");
    }

    #[test]
    fn a_constant_field_is_one_colour_and_an_empty_one_none() {
        let (got, notes) = made(&grid(Some("K"), &[7.0, 7.0]), &PLAIN);
        assert_eq!(got.colour(7.0), colour::viridis(0.5));
        assert!(notes.contains("the field is constant"), "{notes}");
        assert!(!notes.contains("backwards"), "{notes}");

        let (got, notes) = made(&grid(Some("K"), &[f64::NAN]), &PLAIN);
        assert_eq!(got, Paint::Nothing);
        assert_eq!(got.colour(1.0), BACKGROUND);
        assert!(notes.contains("every value is missing"), "{notes}");
        assert!(!notes.contains("values from"), "{notes}");
    }

    #[test]
    fn the_widest_range_does_not_overflow() {
        assert_eq!(
            fraction(0.0, -f64::MAX, f64::MAX).to_bits(),
            0.5_f64.to_bits()
        );
        assert_eq!(fraction(3.0, 3.0, 3.0).to_bits(), 0.5_f64.to_bits());
    }
}
