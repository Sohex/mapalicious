//! From a file to the picture that is drawn, and what to say about it.

use std::path::Path;

use super::axes::{goes_round, reaches_poles};
use super::file::Dataset;
use super::{paint, raster};
use crate::picture::Picture;
use crate::style::Style;
use crate::{Failure, Selection};

/// The most of a variable's description repeated back, in characters.
const DESCRIPTION: usize = 60;

/// The start of a description, marked if there was more.
fn brief(text: &str) -> String {
    match text.char_indices().nth(DESCRIPTION) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

/// Reads the grid `selection` comes to and colours it, for a map `width` pixels
/// wide. The sentences say what was taken and what was made of it.
pub(crate) fn picture(
    path: &Path,
    selection: &Selection,
    style: &Style,
    width: usize,
) -> Result<(Picture, Vec<String>), Failure> {
    let grid = Dataset::open(path)?.read(selection)?;
    let (paint, choices) = paint::paint(&grid, style)?;
    let at: Vec<String> = selection
        .at
        .iter()
        .map(|(name, index)| format!(" at {name}={index}"))
        .collect();
    let at = at.concat();
    let long = grid
        .long_name
        .as_ref()
        .map_or_else(String::new, |long| format!(" ({})", brief(long)));
    let mut notes = vec![format!(
        "drawing {}{long}{at}, latitudes from {} and longitudes from {}",
        grid.name, grid.lat.variable, grid.lon.variable
    )];
    notes.extend(choices);
    let missing = grid.missing.iter().filter(|&&m| m).count();
    if missing > 0 {
        notes.push(format!(
            "{missing} of {} cells are missing, and show as the background",
            grid.missing.len()
        ));
    }
    if !(goes_round(&grid.lon.values) && reaches_poles(&grid.lat.values)) {
        notes.push(
            "warning: the grid does not cover the whole globe; the rest is left as background"
                .to_owned(),
        );
    }
    Ok((raster::picture(&grid, &paint, width), notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_description_is_cut_and_marked() {
        let whole = "é".repeat(DESCRIPTION);
        assert_eq!(brief(&whole), whole);
        assert_eq!(brief(&format!("{whole}x")), format!("{whole}..."));
    }
}
