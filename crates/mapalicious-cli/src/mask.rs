//! `mapalicious mask`.

use std::io::Write;
use std::path::{Path, PathBuf};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use mapalicious::{CONFIDENT, Doubt, LandMask, confidence_report, land_warning};

use crate::args::MaskArgs;
use crate::output::{Format, Target};
use crate::picture::Picture;
use crate::source::{self, Found, Request};
use crate::{Failure, preview};

pub(crate) fn run(args: &MaskArgs, log: &mut dyn Write) -> Result<(), Failure> {
    // Everything that can be wrong with the names is checked first.
    if Format::of(&args.output)? != Format::Png {
        return Err(Failure::Usage(format!(
            "{}: a mask is written as .png, which keeps it exactly",
            args.output.display()
        )));
    }
    let target = Target::new(&args.output, &args.input)?;
    let preview = Preview::new(args.preview.as_deref(), &args.input, &target)?;

    let found = source::find(&Request {
        input: &args.input,
        land: &args.land,
        netcdf: &args.netcdf,
        center_lon: args.center_lon,
        picture: preview.is_some(),
    })?;
    spare_what_was_read(&found, &target, preview.as_ref())?;
    let (mut notes, refused) = account(&found, args.land.accept_low_confidence);
    let mask = &found.mask;

    if refused.is_none() {
        target.write(|to| encode(to, mask))?;
        notes.push(format!(
            "wrote {} ({} x {}, land white)",
            args.output.display(),
            mask.width(),
            mask.height()
        ));
    }
    if let (Some(preview), Some(picture)) = (preview, &found.picture) {
        notes.push(preview.write(picture, mask)?);
    }
    say(log, notes);
    match refused {
        Some(Refused(doubt)) => Err(Failure::Failed(refusal(
            &args.input,
            args.preview.as_deref(),
            doubt,
            "no mask is written",
        ))),
        None => Ok(()),
    }
}

/// Where the picture that marks land and sea goes.
pub(crate) struct Preview {
    target: Target,
    format: Format,
    path: PathBuf,
}

impl Preview {
    /// Checks that `path`, if given, can be written and is neither `input` nor
    /// the command's `output`.
    pub(crate) fn new(
        path: Option<&Path>,
        input: &Path,
        output: &Target,
    ) -> Result<Option<Self>, Failure> {
        let Some(path) = path else {
            return Ok(None);
        };
        let format = Format::of(path)?;
        let target = Target::new(path, input)?;
        if output.is(path) {
            return Err(Failure::Usage(
                "--preview and --output are the same file".to_owned(),
            ));
        }
        Ok(Some(Self {
            target,
            format,
            path: path.to_owned(),
        }))
    }

    /// Writes it, and says so.
    pub(crate) fn write(&self, picture: &Picture, mask: &LandMask) -> Result<String, Failure> {
        let shown = preview::preview(picture, mask);
        let (width, height) = (side(shown.width), side(shown.height));
        self.target
            .write(|to| self.format.encode(to, width, height, &shown.rgb))?;
        Ok(format!(
            "wrote {} ({width} x {height})",
            self.path.display()
        ))
    }
}

/// The sides of a picture are limited well below `u32`.
fn side(n: usize) -> u32 {
    u32::try_from(n).expect("a picture's side")
}

/// Refuses to write over a file that the land was read from.
pub(crate) fn spare_what_was_read(
    found: &Found,
    output: &Target,
    preview: Option<&Preview>,
) -> Result<(), Failure> {
    for file in &found.read {
        if output.is(file) || preview.is_some_and(|p| p.target.is(file)) {
            return Err(Failure::Failed(format!(
                "{}: would be written over, but is read; give another name",
                file.display()
            )));
        }
    }
    Ok(())
}

/// A mask that is not to be used, and what weighs against it.
pub(crate) struct Refused(pub(crate) Option<Doubt>);

/// What to say of the land that was found, and whether it is to be used.
pub(crate) fn account(found: &Found, accepted: bool) -> (Vec<String>, Option<Refused>) {
    let fraction = found.mask.land_fraction();
    let mut notes = found.notes.clone();
    notes.push(format!("land from {}", found.from));
    notes.push(format!(
        "{:.1}% of the globe's area is land",
        fraction * 100.0
    ));
    if found.detection.is_none() {
        // Detection has its own word for this.
        notes.extend(land_warning(fraction).map(str::to_owned));
    }
    let refused = found.detection.as_ref().and_then(|detection| {
        notes.extend(confidence_report(
            detection.confidence,
            detection.unsure,
            detection.doubt,
        ));
        refuses(detection.confidence, accepted).then_some(Refused(detection.doubt))
    });
    (notes, refused)
}

pub(crate) fn say(log: &mut dyn Write, notes: Vec<String>) {
    for said in notes {
        // Names from a file must not steer the terminal. The files are written
        // whether or not anyone hears of it.
        let said = said.replace(char::is_control, "?");
        let _ = writeln!(log, "mapalicious: {said}");
    }
}

fn refuses(confidence: f64, accepted: bool) -> bool {
    confidence < CONFIDENT && !accepted
}

/// Why the command stopped, `stopped` saying what it did not do, and what to
/// do instead.
pub(crate) fn refusal(
    input: &Path,
    preview: Option<&Path>,
    doubt: Option<Doubt>,
    stopped: &str,
) -> String {
    let look = match preview {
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
        "{}: not sure enough what is land, so {stopped}; {look}.{heights} --mask \
         FILE,{level} --sea-color COLOUR or a NetCDF file with --land-file; or --accept-low-confidence to take the mask as it is",
        input.display()
    )
    .replace(char::is_control, "?")
}

/// A grey PNG, white for land and black for sea.
fn encode(to: &mut dyn Write, mask: &LandMask) -> image::ImageResult<()> {
    let (width, height) = (mask.width(), mask.height());
    let grey = mask.grey();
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
    fn a_confidence_of_just_the_limit_is_enough() {
        assert!(!refuses(CONFIDENT, false));
        assert!(refuses(CONFIDENT - 1e-9, false));
        assert!(!refuses(0.0, true));
    }
}
