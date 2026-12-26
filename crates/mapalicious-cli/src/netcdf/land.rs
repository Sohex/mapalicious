//! A land mask from a variable of a NetCDF file and a test of its values.

use std::path::Path;

use mapalicious::LandMask;
use netcdf_reader::NcVariable;

use super::axes::{goes_round, reaches_poles, turn};
use super::choose::{Choice, Grid, choose, extras};
use super::decode::text;
use super::file::Dataset;
use super::raster;
use super::survey::{Role, Survey};
use crate::land_test::{Comparison, LandTest};
use crate::{Failure, Selection};

/// The narrowest mask made of a grid.
const COLUMNS: usize = 2048;
/// The most variables suggested.
const SUGGESTED: usize = 8;
/// The most of a description repeated back, in characters.
const DESCRIPTION: usize = 100;
/// Parts of names and descriptions that suggest a variable could say where land
/// is. Only ever for suggesting it: none of them chooses one.
const HINTS: [&str; 10] = [
    "land", "lsm", "mask", "ocean", "elev", "topo", "orog", "relief", "class", "cover",
];

pub(crate) struct NetcdfMask {
    pub(crate) mask: LandMask,
    /// The variable it came from.
    pub(crate) variable: String,
    /// What made it, and what to know about it.
    pub(crate) from: String,
    pub(crate) notes: Vec<String>,
}

/// What a CF `standard_name` can say about a variable's being land.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Declared {
    /// 1 for land.
    Binary,
    /// How much of each cell is land.
    Fraction,
}

fn declared(var: &NcVariable) -> Option<Declared> {
    match text(var, "standard_name")?.trim() {
        "land_binary_mask" => Some(Declared::Binary),
        "land_area_fraction" => Some(Declared::Fraction),
        _ => None,
    }
}

/// The variables that can be read and say they are land.
fn declaring(survey: &Survey) -> Vec<usize> {
    survey
        .grids()
        .map(|(i, _)| i)
        .filter(|&i| declared(&survey.variables[i]).is_some())
        .collect()
}

fn description(var: &NcVariable) -> String {
    let mut said = text(var, "long_name")
        .or_else(|| text(var, "standard_name"))
        .unwrap_or_default();
    if let Some(meanings) = text(var, "flag_meanings") {
        said = format!("{said} [{meanings}]");
    }
    said.trim().to_owned()
}

/// The variables to suggest: those that look as if they could be about land, or
/// failing that all of them.
fn suggestions(survey: &Survey) -> Vec<usize> {
    let all: Vec<usize> = survey.grids().map(|(i, _)| i).collect();
    let likely: Vec<usize> = all
        .iter()
        .copied()
        .filter(|&i| {
            let var = &survey.variables[i];
            let said = format!("{} {}", var.name, description(var)).to_ascii_lowercase();
            HINTS.iter().any(|hint| said.contains(hint))
        })
        .collect();
    if likely.is_empty() { all } else { likely }
}

fn listed(survey: &Survey, places: &[usize]) -> String {
    let mut lines: Vec<String> = places
        .iter()
        .take(SUGGESTED)
        .map(|&i| {
            let var = &survey.variables[i];
            let said = description(var);
            let said = match said.char_indices().nth(DESCRIPTION) {
                Some((end, _)) => format!("{}...", &said[..end]),
                None => said,
            };
            // One line each, whatever the file holds.
            let line = format!("{}: {said}", var.name).replace(char::is_control, " ");
            format!("\n  {}", line.trim_end_matches([':', ' ']))
        })
        .collect();
    if places.len() > SUGGESTED {
        lines.push(format!("\n  and {} more", places.len() - SUGGESTED));
    }
    lines.concat()
}

/// The land variable: the one named, or the only one that says it is land.
fn variable(survey: &Survey, named: Option<&str>) -> Result<usize, Failure> {
    let grid = |i: usize| matches!(survey.roles[i], Role::Grid(_));
    if let Some(name) = named {
        let found = survey.variables.iter().position(|v| v.name == name);
        if let Some(i) = found.filter(|&i| grid(i)) {
            return Ok(i);
        }
        let why = match found.map(|i| &survey.roles[i]) {
            Some(Role::Not(why)) => format!("{}. {}", why.reason(), why.advice()),
            Some(_) => "it is a coordinate".to_owned(),
            None => "there is no variable of that name".to_owned(),
        };
        let others: Vec<usize> = survey.grids().map(|(i, _)| i).collect();
        let others = if others.is_empty() {
            String::new()
        } else {
            format!("\nIt can be one of:{}", listed(survey, &others))
        };
        return Err(Failure::Usage(format!(
            "--land-var {name}: {}{others}",
            why.trim_end()
        )));
    }
    let declaring = declaring(survey);
    match declaring[..] {
        [only] => Ok(only),
        [] => {
            if survey.grids().next().is_none() {
                let why = survey.obstacle().map_or_else(
                    || "no variable of numbers on a latitude-longitude grid".to_owned(),
                    |why| format!("{}. {}", why.reason(), why.advice()),
                );
                return Err(Failure::Failed(format!(
                    "no land in it: {}",
                    why.trim_end()
                )));
            }
            Err(Failure::Usage(format!(
                "no variable says by its CF standard_name that it is land. Name one with \
                 --land-var and give --land-when. It could be one of:{}",
                listed(survey, &suggestions(survey))
            )))
        }
        _ => Err(Failure::Usage(format!(
            "more than one variable says it is land; choose one with --land-var:{}",
            listed(survey, &declaring)
        ))),
    }
}

/// The test that goes with what a variable declares itself to be.
fn usual_test(var: &NcVariable, values: &[f64]) -> Result<LandTest, Failure> {
    let name = &var.name;
    let units = text(var, "units").unwrap_or_default();
    let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let half = |of: f64| Ok(LandTest::Compare(Comparison::AtLeast, of / 2.0));
    match (declared(var), units.trim()) {
        (Some(Declared::Binary), _) => Ok(LandTest::Compare(Comparison::Equal, 1.0)),
        (Some(Declared::Fraction), "%" | "percent") => half(100.0),
        // A fraction above 1 is a percentage under the wrong units.
        (Some(Declared::Fraction), "1" | "") if most <= 1.001 => half(1.0),
        (Some(Declared::Fraction), units) => Err(Failure::Usage(format!(
            "{name} is a land area fraction, but with units \"{units}\" and values up to {most} \
             it is unclear what is half; give --land-when"
        ))),
        (None, _) => {
            let least = values.iter().copied().fold(f64::INFINITY, f64::min);
            let range = if least <= most {
                format!(", which holds values from {least} to {most}")
            } else {
                String::new()
            };
            Err(Failure::Usage(format!(
                "give --land-when to say which values of {name} are land{range}; for example \
                 --land-when \"== 1\", \">= 0.5\" or \"> 0\""
            )))
        }
    }
}

/// The `--at` choices that are for this variable.
pub(super) fn at_for(survey: &Survey, variable: usize, at: &[(String, u64)]) -> Vec<(String, u64)> {
    let dimensions = extras(survey, variable);
    at.iter()
        .filter(|(name, _)| dimensions.iter().any(|d| d.0 == name))
        .cloned()
        .collect()
}

/// The width of the mask of a grid: at least [`COLUMNS`], and a whole number of
/// pixels to each half column of the grid, so that the edges of an even grid's
/// cells fall between pixels.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`as` saturates, and the result is limited"
)]
fn mask_columns(lat: &[f64], lon: &[f64]) -> usize {
    let wanted = raster::picture_columns(COLUMNS / 2, lat, lon);
    let finest = lon
        .windows(2)
        .map(|w| turn(w[0], w[1]).abs())
        .fold(360.0, f64::min);
    let halves = ((360.0 / finest).round() as usize).saturating_mul(2);
    match wanted.checked_next_multiple_of(halves) {
        Some(aligned) if aligned <= raster::MAX_COLUMNS => aligned,
        _ => wanted,
    }
}

/// The mask of the cells that pass `test`, and the share of the globe's area
/// that the grid does not reach. Cells with no data, and what is not reached,
/// are sea.
fn rasterise(grid: &Grid, test: &LandTest) -> (LandMask, f64) {
    let across = mask_columns(&grid.lat.values, &grid.lon.values);
    let down = across / 2;
    let (rows, columns) = raster::places(&grid.lat.values, &grid.lon.values, across);
    let width = grid.lon.values.len();
    let mut land = vec![false; across * down];
    let mut unreached = vec![false; across * down];
    let lines = land
        .chunks_exact_mut(across)
        .zip(unreached.chunks_exact_mut(across));
    for ((land, unreached), row) in lines.zip(&rows) {
        let Some(row) = row else {
            unreached.fill(true);
            continue;
        };
        let cells = &grid.values[row.nearest() * width..][..width];
        for ((land, unreached), column) in land.iter_mut().zip(unreached).zip(&columns) {
            let Some(column) = column else {
                *unreached = true;
                continue;
            };
            let value = cells[column.nearest()];
            *land = !value.is_nan() && test.holds(value);
        }
    }
    let mask =
        |of: &[bool]| LandMask::from_bools(across, down, of).expect("a value for each pixel");
    (mask(&land), mask(&unreached).land_fraction())
}

/// The mask of a NetCDF file: of the variable `named`, or the one that says it
/// is land, where its value passes `test`.
pub(crate) fn mask(
    path: &Path,
    named: Option<&str>,
    test: Option<&LandTest>,
    selection: &Selection,
) -> Result<NetcdfMask, Failure> {
    let file = Dataset::open(path)?;
    let survey = file.survey(selection)?;
    let chosen = variable(&survey, named)?;
    let var = &survey.variables[chosen];
    let selection = Selection {
        var: Some(var.name.clone()),
        at: at_for(&survey, chosen, &selection.at),
        ..selection.clone()
    };
    let ranges = match choose(&survey, &selection)? {
        Choice::Read(_, ranges) => ranges,
        Choice::Needs(message) => {
            return Err(Failure::Usage(format!("for {}, {message}", var.name)));
        }
    };
    let grid = file.grid(&survey, chosen, &ranges)?;
    let test = match test {
        Some(test) => test.clone(),
        None => usual_test(var, &grid.values)?,
    };
    let at: Vec<String> = selection
        .at
        .iter()
        .map(|(name, index)| format!(" at {name}={index}"))
        .collect();
    let why = match (named, text(var, "standard_name")) {
        (None, Some(standard)) => {
            format!(", taken because its standard_name is {}", standard.trim())
        }
        _ => String::new(),
    };
    let from = format!(
        "{} in {}{} where {test}{why}",
        grid.name,
        path.display(),
        at.concat()
    );

    let (mask, unreached) = rasterise(&grid, &test);
    let mut notes = Vec::new();
    let missing = grid.missing.iter().filter(|&&m| m).count();
    if missing > 0 {
        notes.push(format!(
            "{missing} of {} cells are missing, and count as sea",
            grid.missing.len()
        ));
    }
    if !(goes_round(&grid.lon.values) && reaches_poles(&grid.lat.values)) {
        notes.push(format!(
            "warning: the grid does not cover the whole globe; the {:.1}% of its area that it \
             does not reach counts as sea",
            unreached * 100.0
        ));
    }
    Ok(NetcdfMask {
        mask,
        variable: grid.name,
        from,
        notes,
    })
}

impl Dataset {
    /// Whether any variable has a dimension of this name.
    pub(crate) fn has_dimension(&self, name: &str) -> Result<bool, Failure> {
        Ok(self
            .variables()?
            .iter()
            .any(|v| v.dimensions.iter().any(|d| d.name == name)))
    }

    /// The `--at` choices of `selection` that are for its variable, or all of
    /// them if it names none that can be read.
    pub(crate) fn narrowed(&self, selection: &Selection) -> Result<Selection, Failure> {
        let survey = self.survey(selection)?;
        let found = survey
            .grids()
            .map(|(i, _)| i)
            .find(|&i| Some(&survey.variables[i].name) == selection.var.as_ref());
        Ok(match found {
            Some(variable) => Selection {
                at: at_for(&survey, variable, &selection.at),
                ..selection.clone()
            },
            None => selection.clone(),
        })
    }
}

/// What `info` says of where a mask could come from.
pub(super) fn hint(survey: &Survey) -> Option<String> {
    let names = |places: &[usize]| {
        let names: Vec<&str> = places
            .iter()
            .take(SUGGESTED)
            .map(|&i| survey.variables[i].name.as_str())
            .collect();
        names.join(", ")
    };
    survey.grids().next()?;
    Some(match declaring(survey)[..] {
        [only] => format!(
            "Land: {} says it is land, and `mask` takes it unasked.",
            survey.variables[only].name
        ),
        [] => format!(
            "Land: no variable says it is land; for `mask`, give --land-var, perhaps one of {}, \
             and --land-when.",
            names(&suggestions(survey))
        ),
        ref several => format!(
            "Land: {} each say they are land; choose with --land-var.",
            names(several)
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_is_fine_and_lines_up_with_the_grid() {
        let lat = [45.0, -45.0];
        // 72 columns: 144 goes into 2160 first from 2048.
        let lon: Vec<f64> = (0..72).map(|c| f64::from(c) * 5.0).collect();
        assert_eq!(mask_columns(&lat, &lon), 2160);
        // 128 columns go into 2048 itself.
        let lon: Vec<f64> = (0..128).map(|c| f64::from(c) * 2.8125).collect();
        assert_eq!(mask_columns(&lat, &lon), 2048);
        // Cells too many for two pixels each are left as they fall.
        let lon = [0.0, 360.0 / 10_000.0, 10.0];
        assert_eq!(mask_columns(&lat, &lon), 10_000);
        let lon = [0.0, 1e-9];
        assert_eq!(mask_columns(&lat, &lon), raster::MAX_COLUMNS);
    }
}
