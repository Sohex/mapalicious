//! What `mapalicious info` says about a NetCDF file.

use netcdf_reader::NcVariable;

use super::axes::{self, Axis, FoundBy, Kind, Spacing};
use super::choose::{Choice, Grid, choose, extras};
use super::decode::{Decoder, is_numeric, text};
use super::file::Dataset;
use super::survey::{Plan, Role, Survey, Why};
use crate::{Failure, Selection};

const WIDTH: usize = 80;

/// Lines for a terminal, long ones folded.
#[derive(Default)]
struct Page(String);

impl Page {
    /// Adds `text` after `indent` spaces, folded between words to fit, and
    /// further lines indented by two more. Control characters in names from the
    /// file are not passed on to the terminal.
    fn line(&mut self, indent: usize, text: &str) {
        let mut line = " ".repeat(indent);
        let mut empty = true;
        for word in text.split([' ', '\n']).filter(|w| !w.is_empty()) {
            let mut word: Vec<char> = word
                .chars()
                .map(|c| if c.is_control() { '?' } else { c })
                .collect();
            loop {
                let used = line.chars().count() + usize::from(!empty);
                if used + word.len() <= WIDTH {
                    break;
                }
                if empty {
                    // Longer than a line by itself.
                    let rest = word.split_off(WIDTH - used);
                    line.extend(word);
                    word = rest;
                }
                self.0 += &line;
                self.0.push('\n');
                line = " ".repeat(indent + 2);
                empty = true;
            }
            if !empty {
                line.push(' ');
            }
            line.extend(word);
            empty = false;
        }
        self.0 += &line;
        self.0.push('\n');
    }

    fn blank(&mut self) {
        self.0.push('\n');
    }
}

/// A number to at most four decimal places.
pub(super) fn short(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

fn units_of(var: &NcVariable) -> String {
    let units = text(var, "units").unwrap_or_default();
    match units.trim() {
        "" => String::new(),
        units => format!(", units {units}"),
    }
}

fn list_variables(page: &mut Page, survey: &Survey) {
    page.line(0, "Variables:");
    for (var, role) in survey.variables.iter().zip(&survey.roles) {
        let dimensions: Vec<String> = var
            .dimensions
            .iter()
            .map(|d| format!("{} {}", d.name, d.size))
            .collect();
        let dimensions = if dimensions.is_empty() {
            "single value".to_owned()
        } else {
            dimensions.join(", ")
        };
        page.line(2, &format!("{} ({dimensions}){}", var.name, units_of(var)));
        if let Some(long) = text(var, "long_name") {
            page.line(6, &long);
        }
        match role {
            Role::Grid(_) => page.line(6, "can be drawn"),
            Role::Coordinate => page.line(6, "coordinate"),
            Role::Not(why) => page.line(6, &format!("cannot be drawn: {}", why.reason())),
        }
    }
}

fn describe_axis(page: &mut Page, title: &str, axis: &Axis, kind: Kind) {
    let values = &axis.values;
    let found = match axis.found_by {
        FoundBy::Override => "as you named it",
        FoundBy::Cf => "by its CF attributes",
        FoundBy::Name => "by its name",
    };
    page.line(
        2,
        &format!(
            "{title}: {}, {found}, {} values",
            axis.variable,
            values.len()
        ),
    );
    let longitude = kind == Kind::Lon;
    let spacing = match axes::spacing(values, longitude) {
        Spacing::Even(step) => format!("every {} degrees", short(step)),
        Spacing::Gaussian => "Gaussian latitudes".to_owned(),
        Spacing::Uneven => "unevenly spaced".to_owned(),
    };
    let coverage = if longitude {
        if axes::goes_round(values) {
            "all the way round"
        } else {
            "only part of the way round"
        }
    } else if axes::reaches_poles(values) {
        "pole to pole"
    } else {
        "not as far as both poles"
    };
    let (first, last) = (values[0], values[values.len() - 1]);
    page.line(
        6,
        &format!("{} to {}, {spacing}; {coverage}", short(first), short(last)),
    );
}

fn list_axes(page: &mut Page, survey: &Survey) {
    let mut pairs: Vec<(&Plan, Vec<&str>)> = Vec::new();
    for (i, plan) in survey.grids() {
        let name = survey.variables[i].name.as_str();
        let same = |p: &&mut (&Plan, Vec<&str>)| {
            p.0.lat.variable == plan.lat.variable && p.0.lon.variable == plan.lon.variable
        };
        match pairs.iter_mut().find(same) {
            Some(pair) => pair.1.push(name),
            None => pairs.push((plan, vec![name])),
        }
    }
    for (plan, names) in &pairs {
        page.blank();
        if pairs.len() > 1 {
            page.line(0, &format!("Axes of {}:", names.join(", ")));
        } else {
            page.line(0, "Axes:");
        }
        describe_axis(page, "latitude", &plan.lat, Kind::Lat);
        describe_axis(page, "longitude", &plan.lon, Kind::Lon);
    }
}

impl Dataset {
    /// The first and last values of a dimension's coordinate, if it has one.
    fn ends(&self, survey: &Survey, dimension: &str) -> Result<Option<String>, Failure> {
        let coordinate = survey
            .variables
            .iter()
            .find(|v| v.name == dimension && v.dimensions.len() == 1 && is_numeric(&v.dtype));
        let Some(var) = coordinate else {
            return Ok(None);
        };
        let size = var.dimensions[0].size;
        if size == 0 {
            return Ok(None);
        }
        let decoder = Decoder::new(var);
        let mut ends = Vec::new();
        for index in [0, size - 1] {
            let stored = self.stored(&var.name, &[Some(index)])?;
            let value = stored.first().and_then(|&v| decoder.value(v));
            ends.push(value.map_or_else(|| "missing".to_owned(), short));
        }
        ends.dedup_by(|_, _| size == 1);
        let units = text(var, "units").map_or_else(String::new, |u| format!(" ({u})"));
        Ok(Some(format!("{}{units}", ends.join(" to "))))
    }

    fn list_dimensions(&self, page: &mut Page, survey: &Survey) -> Result<(), Failure> {
        let mut seen: Vec<(&str, u64)> = Vec::new();
        for (i, _) in survey.grids() {
            for extra in extras(survey, i) {
                if !seen.contains(&extra) {
                    seen.push(extra);
                }
            }
        }
        if seen.is_empty() {
            return Ok(());
        }
        page.blank();
        page.line(0, "Other dimensions:");
        for (name, size) in seen {
            let values = self
                .ends(survey, name)?
                .map_or_else(String::new, |v| format!(": {v}"));
            let choice = if size == 1 {
                "; chosen without asking".to_owned()
            } else {
                format!("; --at {name}=0 to {name}={}", size - 1)
            };
            let plural = if size == 1 { "" } else { "s" };
            page.line(2, &format!("{name}, {size} value{plural}{values}{choice}"));
        }
        Ok(())
    }

    /// Describes the file, and the values of what `selection` picks out.
    ///
    /// # Errors
    ///
    /// [`Failure::Usage`] if the selection does not fit the file,
    /// [`Failure::Failed`] if the file cannot be read.
    pub fn describe(&self, selection: &Selection) -> Result<String, Failure> {
        let survey = self.survey(selection)?;
        let mut page = Page::default();
        page.line(0, &format!("Format: {}", self.format()));
        if self.has_groups() {
            page.line(0, "It has groups too, whose variables are not read.");
        }
        page.blank();
        list_variables(&mut page, &survey);
        list_axes(&mut page, &survey);
        self.list_dimensions(&mut page, &survey)?;

        let grids: Vec<&str> = survey
            .grids()
            .map(|(i, _)| survey.variables[i].name.as_str())
            .collect();
        let asked = selection.var.is_some() || !selection.at.is_empty();
        if grids.is_empty() && !asked {
            page.blank();
            match survey.obstacle() {
                Some(why) => {
                    page.line(0, "Nothing in this file can be drawn.");
                    for line in format!("{}. {}", why.reason(), why.advice()).lines() {
                        page.line(0, line);
                    }
                    if why == &Why::UnknownAxes {
                        let ones: Vec<&str> = survey
                            .variables
                            .iter()
                            .filter(|v| v.dimensions.len() == 1 && is_numeric(&v.dtype))
                            .map(|v| v.name.as_str())
                            .collect();
                        page.line(0, &format!("One-dimensional: {}", ones.join(", ")));
                    }
                }
                None => page.line(
                    0,
                    "Nothing drawable: no variable of numbers on a latitude-longitude grid.",
                ),
            }
            return Ok(page.0);
        }

        if let Some(hint) = super::land::hint(&survey) {
            page.blank();
            page.line(0, &hint);
        }

        match choose(&survey, selection)? {
            Choice::Read(variable, ranges) if asked => {
                page.blank();
                summarise(
                    &mut page,
                    &self.grid(&survey, variable, &ranges)?,
                    selection,
                );
            }
            Choice::Needs(message) => {
                page.blank();
                page.line(0, "To take one grid, also give:");
                // The first line says what is missing, the rest how to say it.
                for line in message.lines().skip(1) {
                    page.line(2, line.trim_start());
                }
            }
            Choice::Read(..) => {}
        }
        Ok(page.0)
    }

    /// The options `render` needs beyond `selection` to draw from this file: a
    /// variable and an index for each dimension it leaves open, taking the first
    /// of each. `None` if nothing can be drawn as things are.
    pub(crate) fn suggest(
        &self,
        selection: &Selection,
    ) -> Result<Option<Vec<(&'static str, String)>>, Failure> {
        let survey = self.survey(selection)?;
        let grid = survey.grids().map(|(i, _)| i).find(|&i| {
            selection
                .var
                .as_ref()
                .is_none_or(|name| &survey.variables[i].name == name)
        });
        let Some(grid) = grid else {
            return Ok(None);
        };
        let mut options = Vec::new();
        if selection.var.is_none() && survey.grids().count() > 1 {
            options.push(("--var", survey.variables[grid].name.clone()));
        }
        for (name, size) in extras(&survey, grid) {
            if size > 1 && !selection.at.iter().any(|(n, _)| n == name) {
                options.push(("--at", format!("{name}=0")));
            }
        }
        Ok(Some(options))
    }
}

fn summarise(page: &mut Page, grid: &Grid, selection: &Selection) {
    let at: Vec<String> = selection
        .at
        .iter()
        .map(|(name, index)| format!(" {name}={index}"))
        .collect();
    let at = if at.is_empty() {
        String::new()
    } else {
        format!(" at{}", at.concat())
    };
    page.line(0, &format!("Selected: {}{at}", grid.name));
    let (low, high) = grid
        .values
        .iter()
        .zip(&grid.missing)
        .filter(|&(_, &missing)| !missing)
        .fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(low, high), (&v, _)| (low.min(v), high.max(v)),
        );
    if low <= high {
        page.line(2, &format!("values from {} to {}", short(low), short(high)));
    }
    let missing = grid.missing.iter().filter(|&&m| m).count();
    page.line(
        2,
        &format!("{missing} of {} cells missing", grid.missing.len()),
    );
    for (value, meaning) in &grid.flags {
        page.line(2, &format!("{} means {meaning}", short(*value)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(indent: usize, text: &str) -> Vec<String> {
        let mut page = Page::default();
        page.line(indent, text);
        page.0.lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_line_is_folded_between_words_at_80_columns() {
        let word = "x".repeat(39);
        // 39 + 1 + 39 is 79, and with the indent of 1 just fits.
        assert_eq!(
            folded(1, &format!("{word} {word}")),
            [format!(" {word} {word}")]
        );
        assert_eq!(
            folded(2, &format!("{word} {word}")),
            [format!("  {word}"), format!("    {word}")]
        );
    }

    #[test]
    fn further_lines_are_indented_two_more() {
        let word = "x".repeat(70);
        assert_eq!(
            folded(6, &format!("{word} {word}")),
            [format!("      {word}"), format!("        {word}")]
        );
    }

    #[test]
    fn a_word_longer_than_a_line_is_cut() {
        let got = folded(2, &format!("a {}", "y".repeat(200)));
        assert_eq!(got[0], "  a");
        assert_eq!(got[1], format!("    {}", "y".repeat(76)));
        assert_eq!(got[2], format!("    {}", "y".repeat(76)));
        assert_eq!(got[3], format!("    {}", "y".repeat(48)));
    }

    #[test]
    fn control_characters_do_not_reach_the_terminal() {
        assert_eq!(folded(0, "a\u{1b}[2J b\tc\nd"), ["a?[2J b?c d"]);
    }

    #[test]
    fn numbers_are_written_briefly() {
        for (value, want) in [
            (87.5, "87.5"),
            (-90.0, "-90"),
            (100.0, "100"),
            (1.875, "1.875"),
            (88.541_977, "88.542"),
            (-0.000_01, "0"),
            (0.0, "0"),
        ] {
            assert_eq!(short(value), want);
        }
    }
}
