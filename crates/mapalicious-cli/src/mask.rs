//! `mapalicious mask`.

use std::io::Write;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use mapalicious::{CONFIDENT, Detection, Doubt, LandMask};

use crate::args::MaskArgs;
use crate::output::{Format, Target};
use crate::source::{self, Request};
use crate::{Failure, preview};

/// Less land than this, or less sea, and something is probably wrong.
const NEARLY_NONE: f64 = 0.01;
/// The confidence from which a mask is said to be surer than fair.
const HIGH: f64 = 0.9;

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
    if found.detection.is_none() {
        // Detection has its own word for this.
        notes.extend(warning(fraction).map(str::to_owned));
    }
    let refused = found.detection.as_ref().and_then(|detection| {
        notes.extend(judgement(detection));
        refuses(detection.confidence, args.land.accept_low_confidence).then_some(detection.doubt)
    });

    // The sides of a picture are limited well below `u32`.
    let side = |n: usize| u32::try_from(n).expect("a picture's side");
    if refused.is_none() {
        target.write(|to| encode(to, mask))?;
        notes.push(format!(
            "wrote {} ({} x {}, land white)",
            args.output.display(),
            mask.width(),
            mask.height()
        ));
    }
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
    match refused {
        Some(doubt) => Err(Failure::Failed(refusal(args, doubt))),
        None => Ok(()),
    }
}

fn refuses(confidence: f64, accepted: bool) -> bool {
    confidence < CONFIDENT && !accepted
}

/// Cut off, not rounded, so that a low confidence never reads as enough.
fn two_places(confidence: f64) -> f64 {
    (confidence * 100.0).floor() / 100.0
}

/// How sure the look of the picture made us, and of what.
fn judgement(detection: &Detection) -> Vec<String> {
    let confidence = detection.confidence;
    let word = if confidence >= HIGH {
        "high"
    } else if confidence >= CONFIDENT {
        "fair"
    } else {
        "low"
    };
    let shown = two_places(confidence);
    let mut said = vec![format!("confidence {word}: {shown:.2} out of 1")];
    if detection.unsure >= 0.001 {
        said.push(format!(
            "unsure: {:.1}% of the globe has colours that do not say, and was settled by what \
             lies round it",
            detection.unsure * 100.0
        ));
    }
    if let Some(doubt) = detection.doubt {
        said.push(format!("against it: {doubt}"));
    }
    said
}

/// Why no mask was written, and what to do instead.
fn refusal(args: &MaskArgs, doubt: Option<Doubt>) -> String {
    let look = match &args.preview {
        Some(path) => format!("look at {}", path.display()),
        None => "run again with --preview FILE to see what was found".to_owned(),
    };
    let (heights, level) = if doubt == Some(Doubt::Grey) {
        (
            " A grey picture may be a height map: give --sea-level N. Or give",
            "",
        )
    } else {
        (" Give", " --sea-level N for a greyscale height map,")
    };
    format!(
        "{}: not sure enough what is land, so no mask is written; {look}.{heights} --mask \
         FILE,{level} --sea-color COLOUR or a NetCDF file with --land-file; or --accept-low-confidence to take the mask as it is",
        args.input.display()
    )
    .replace(char::is_control, "?")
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

    #[test]
    fn a_confidence_of_just_the_limit_is_enough() {
        assert!(!refuses(CONFIDENT, false));
        assert!(refuses(CONFIDENT - 1e-9, false));
        assert!(!refuses(0.0, true));
    }

    #[test]
    fn a_confidence_is_shown_cut_off() {
        assert!((two_places(0.599_9) - 0.59).abs() < 1e-12);
        assert!((two_places(1.0) - 1.0).abs() < 1e-12);
    }
}
