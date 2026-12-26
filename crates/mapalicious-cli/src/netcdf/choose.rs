//! Choosing a variable and a slice of it, and reading them.

use super::axes::Axis;
use super::decode::{Decoder, numbers, text};
use super::file::{Dataset, damaged};
use super::survey::{Role, Survey};
use crate::{Failure, Selection};

/// One variable's values on a latitude-longitude grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub name: String,
    pub units: Option<String>,
    pub long_name: Option<String>,
    /// What the values of a variable of categories mean, where it says.
    pub flags: Vec<(f64, String)>,
    pub lat: Axis,
    pub lon: Axis,
    /// A row for each latitude and in it a value for each longitude, both in the
    /// order of the axes. NaN where missing.
    pub values: Vec<f64>,
    /// Which cells hold no data.
    pub missing: Vec<bool>,
}

/// What a selection comes to.
pub(super) enum Choice {
    /// The variable's place, and the index to take along each of its
    /// dimensions, `None` for the whole of an axis.
    Read(usize, Vec<Option<u64>>),
    /// More must be said, as the message asks.
    Needs(String),
}

/// An extra dimension's name and length.
pub(super) type Extra<'a> = (&'a str, u64);

/// The dimensions of a grid other than its axes.
pub(super) fn extras<'a>(survey: &Survey<'a>, variable: usize) -> Vec<Extra<'a>> {
    let Role::Grid(plan) = &survey.roles[variable] else {
        return Vec::new();
    };
    survey.variables[variable]
        .dimensions
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != plan.lat_at && i != plan.lon_at)
        .map(|(_, d)| (d.name.as_str(), d.size))
        .collect()
}

/// The message for a file in which nothing can be drawn.
fn nothing(survey: &Survey) -> Failure {
    let Some(why) = survey.obstacle() else {
        return Failure::Failed(
            "nothing drawable: no variable of numbers on a latitude-longitude grid".to_owned(),
        );
    };
    let message = format!("{}. {}", why.reason(), why.advice());
    let message = message.trim_end().to_owned();
    // Naming the axes is something the command line can do.
    if why == &super::survey::Why::UnknownAxes {
        Failure::Usage(message)
    } else {
        Failure::Failed(message)
    }
}

pub(super) fn choose(survey: &Survey, selection: &Selection) -> Result<Choice, Failure> {
    let names = |places: &[usize]| {
        places
            .iter()
            .map(|&i| survey.variables[i].name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut wanted: Vec<usize> = survey.grids().map(|(i, _)| i).collect();
    if let Some(name) = &selection.var {
        let found = survey.variables.iter().position(|v| &v.name == name);
        let why = match found.map(|i| &survey.roles[i]) {
            Some(Role::Grid(_)) => None,
            Some(Role::Coordinate) => Some("it is a coordinate".to_owned()),
            Some(Role::Not(why)) => Some(why.reason()),
            None => Some("there is no variable of that name".to_owned()),
        };
        if let Some(why) = why {
            let others = if wanted.is_empty() {
                String::new()
            } else {
                format!("; can be drawn: {}", names(&wanted))
            };
            return Err(Failure::Usage(format!("--var {name}: {why}{others}")));
        }
        wanted = found.into_iter().collect();
    }
    if wanted.is_empty() {
        return Err(nothing(survey));
    }

    let mut dimensions: Vec<Extra> = Vec::new();
    for &i in &wanted {
        for extra in extras(survey, i) {
            if !dimensions.iter().any(|d| d.0 == extra.0) {
                dimensions.push(extra);
            }
        }
    }
    for (at, (name, index)) in selection.at.iter().enumerate() {
        let Some(&(_, size)) = dimensions.iter().find(|d| d.0 == name) else {
            return Err(Failure::Usage(format!(
                "--at {name}={index}: {} has no extra dimension {name}",
                names(&wanted)
            )));
        };
        if *index >= size {
            return Err(Failure::Usage(format!(
                "--at {name}={index}: {name} has {size} values, numbered 0 to {}",
                size - 1
            )));
        }
        if selection.at[..at].iter().any(|(other, _)| other == name) {
            return Err(Failure::Usage(format!("--at gives {name} twice")));
        }
    }

    let chosen = |name: &str| selection.at.iter().find(|(n, _)| n == name).map(|a| a.1);
    let open: Vec<Extra> = dimensions
        .into_iter()
        .filter(|&(name, size)| size > 1 && chosen(name).is_none())
        .collect();
    if wanted.len() > 1 || !open.is_empty() {
        let mut what = Vec::new();
        let mut options = Vec::new();
        if wanted.len() > 1 {
            what.push("a variable".to_owned());
            options.push(format!("\n  --var NAME, one of {}", names(&wanted)));
        }
        for (name, size) in open {
            what.push(format!("a {name}"));
            options.push(format!("\n  --at {name}=N, N from 0 to {}", size - 1));
        }
        let last = what.pop().unwrap_or_default();
        let what = if what.is_empty() {
            last
        } else {
            format!("{} and {last}", what.join(", "))
        };
        let why = if wanted.len() > 1 {
            "several variables can be drawn: "
        } else {
            ""
        };
        let options = options.concat();
        return Ok(Choice::Needs(format!("{why}choose {what}{options}")));
    }

    let variable = wanted[0];
    let Role::Grid(plan) = &survey.roles[variable] else {
        return Err(nothing(survey));
    };
    let ranges = survey.variables[variable]
        .dimensions
        .iter()
        .enumerate()
        .map(|(i, d)| (i != plan.lat_at && i != plan.lon_at).then(|| chosen(&d.name).unwrap_or(0)))
        .collect();
    Ok(Choice::Read(variable, ranges))
}

impl Dataset {
    /// Reads the variable and slice that `selection` comes to.
    ///
    /// # Errors
    ///
    /// [`Failure::Usage`] if more has to be chosen or the selection does not fit
    /// the file, [`Failure::Failed`] if nothing in the file can be drawn.
    pub fn read(&self, selection: &Selection) -> Result<Grid, Failure> {
        let survey = self.survey(selection)?;
        match choose(&survey, selection)? {
            Choice::Read(variable, ranges) => self.grid(&survey, variable, &ranges),
            Choice::Needs(message) => Err(Failure::Usage(message)),
        }
    }

    pub(super) fn grid(
        &self,
        survey: &Survey,
        variable: usize,
        ranges: &[Option<u64>],
    ) -> Result<Grid, Failure> {
        let var = &survey.variables[variable];
        let Role::Grid(plan) = &survey.roles[variable] else {
            return Err(nothing(survey));
        };
        let stored = self.stored(&var.name, ranges)?;
        let (rows, columns) = (plan.lat.values.len(), plan.lon.values.len());
        if stored.len() != rows * columns {
            return Err(damaged("a variable is not the size it says"));
        }
        let mut values = if plan.lat_at < plan.lon_at {
            stored
        } else {
            (0..rows)
                .flat_map(|row| (0..columns).map(move |column| column * rows + row))
                .map(|at| stored[at])
                .collect()
        };
        let decoder = Decoder::new(var);
        for value in &mut values {
            *value = decoder.value(*value).unwrap_or(f64::NAN);
        }
        let missing = values.iter().map(|v| v.is_nan()).collect();

        let meanings = text(var, "flag_meanings").unwrap_or_default();
        let meanings: Vec<&str> = meanings.split_whitespace().collect();
        let flags = numbers(var, "flag_values")
            .filter(|f| f.len() == meanings.len())
            .into_iter()
            .flatten()
            .zip(meanings)
            .map(|(value, meaning)| (value, meaning.to_owned()))
            .collect();
        Ok(Grid {
            name: var.name.clone(),
            units: text(var, "units"),
            long_name: text(var, "long_name"),
            flags,
            lat: plan.lat.clone(),
            lon: plan.lon.clone(),
            values,
            missing,
        })
    }
}
