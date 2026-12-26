//! `mapalicious mask`.

use std::io::Write;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use mapalicious::LandMask;

use crate::args::MaskArgs;
use crate::output::{Format, Target};
use crate::source::{self, Request};
use crate::{Failure, preview};

/// Less land than this, or less sea, and something is probably wrong.
const NEARLY_NONE: f64 = 0.01;

pub(crate) fn run(args: &MaskArgs, log: &mut dyn Write) -> Result<(), Failure> {
    // Everything that can be wrong with the names is checked first.
    if Format::of(&args.output)? != Format::Png {
        return Err(Failure::Usage(format!(
            "{}: a mask is written as .png, which keeps it exactly",
            args.output.display()
        )));
    }
    let format = args.preview.as_deref().map(Format::of).transpose()?;
    let target = Target::new(&args.output, &args.input)?;
    let preview_to = match &args.preview {
        Some(path) => Some(Target::new(path, &args.input)?),
        None => None,
    };
    if args.preview.as_deref().is_some_and(|p| target.is(p)) {
        return Err(Failure::Usage(
            "--preview and --output are the same file".to_owned(),
        ));
    }

    let found = source::find(&Request {
        input: &args.input,
        land: &args.land,
        netcdf: &args.netcdf,
        center_lon: args.center_lon,
        picture: args.preview.is_some(),
    })?;
    for file in &found.read {
        if target.is(file) || preview_to.as_ref().is_some_and(|p| p.is(file)) {
            return Err(Failure::Failed(format!(
                "{}: would be written over, but is read; give another name",
                file.display()
            )));
        }
    }
    let mask = &found.mask;
    let fraction = mask.land_fraction();
    let mut notes = found.notes;
    notes.push(format!("land from {}", found.from));
    notes.push(format!(
        "{:.1}% of the globe's area is land",
        fraction * 100.0
    ));
    notes.extend(warning(fraction).map(str::to_owned));

    // The sides of a picture are limited well below `u32`.
    let side = |n: usize| u32::try_from(n).expect("a picture's side");
    target.write(|to| encode(to, mask))?;
    notes.push(format!(
        "wrote {} ({} x {}, land white)",
        args.output.display(),
        mask.width(),
        mask.height()
    ));
    if let (Some(to), Some(format), Some(picture), Some(path)) =
        (preview_to, format, found.picture, &args.preview)
    {
        let shown = preview::preview(&picture, mask);
        let (width, height) = (side(shown.width), side(shown.height));
        to.write(|to| format.encode(to, width, height, &shown.rgb))?;
        notes.push(format!("wrote {} ({width} x {height})", path.display()));
    }
    for said in notes {
        // Names from a file must not steer the terminal. The files are written
        // whether or not anyone hears of it.
        let said = said.replace(char::is_control, "?");
        let _ = writeln!(log, "mapalicious: {said}");
    }
    Ok(())
}

fn warning(fraction: f64) -> Option<&'static str> {
    if fraction < NEARLY_NONE {
        Some(
            "warning: hardly any of it is land; the test or the source is probably wrong or \
             backwards",
        )
    } else if fraction > 1.0 - NEARLY_NONE {
        Some(
            "warning: hardly any of it is sea; the test or the source is probably wrong or \
             backwards",
        )
    } else {
        None
    }
}

/// A grey PNG, white for land and black for sea.
fn encode(to: &mut dyn Write, mask: &LandMask) -> image::ImageResult<()> {
    let (width, height) = (mask.width(), mask.height());
    let grey: Vec<u8> = (0..height)
        .flat_map(|row| (0..width).map(move |col| (row, col)))
        .map(|(row, col)| if mask.get(row, col) { 255 } else { 0 })
        .collect();
    let side = |n: usize| u32::try_from(n).expect("a mask's side");
    PngEncoder::new_with_quality(to, CompressionType::Fast, FilterType::Adaptive).write_image(
        &grey,
        side(width),
        side(height),
        ExtendedColorType::L8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_world_with_hardly_any_of_one_is_warned_of() {
        for fraction in [0.01, 0.5, 0.99] {
            assert_eq!(warning(fraction), None, "{fraction}");
        }
        assert!(warning(0.0099).unwrap().contains("land"));
        assert!(warning(0.9901).unwrap().contains("sea"));
    }
}
