//! `mapalicious info`.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use image::ImageFormat;

use crate::args::InfoArgs;
use crate::kind::is_netcdf;
use crate::{Failure, Selection, picture};

/// The longest signature told apart.
const SIGNATURE: u64 = 8;

pub(crate) fn run(args: &InfoArgs, out: &mut dyn Write) -> Result<(), Failure> {
    let text = describe(&args.input, &args.selection())?;
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        // Whoever was reading has had enough, as `head` does.
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            Err(Failure::Failed(format!("cannot write: {e}")))
        }
        _ => Ok(()),
    }
}

fn describe(path: &Path, selection: &Selection) -> Result<String, Failure> {
    let name = path.display();
    let fail = |why: String| Failure::Failed(format!("{name}: {why}"));
    let mut head = Vec::new();
    File::open(path)
        .and_then(|f| f.take(SIGNATURE).read_to_end(&mut head))
        .map_err(|e| fail(format!("cannot read the file: {e}")))?;
    if head.is_empty() {
        return Err(fail("the file is empty".to_owned()));
    }
    if is_netcdf(&head) {
        #[cfg(feature = "netcdf")]
        return netcdf(path, selection);
        #[cfg(not(feature = "netcdf"))]
        return Err(fail(crate::kind::WITHOUT.to_owned()));
    }
    if !matches!(
        image::guess_format(&head),
        Ok(ImageFormat::Png | ImageFormat::Jpeg)
    ) {
        return Err(fail(
            "not a PNG, JPEG or NetCDF file, or a damaged one".to_owned(),
        ));
    }
    if selection != &Selection::default() {
        return Err(Failure::Usage(format!(
            "{name}: --var, --at, --lat-var and --lon-var are for NetCDF files"
        )));
    }
    let (format, width, height) = picture::size(path)?;
    let format = if format == ImageFormat::Png {
        "PNG"
    } else {
        "JPEG"
    };
    let shape = if u64::from(width) == 2 * u64::from(height) {
        "Twice as wide as tall, as an equirectangular picture of the whole globe is."
    } else {
        "Not twice as wide as tall, so probably not an equirectangular picture of the\nwhole globe."
    };
    Ok(format!(
        "{name}: {format} image, {width} x {height}\n{shape}\n"
    ))
}

#[cfg(feature = "netcdf")]
fn netcdf(path: &Path, selection: &Selection) -> Result<String, Failure> {
    let name = path.display();
    let named = |failure| match failure {
        Failure::Failed(why) => Failure::Failed(format!("{name}: {why}")),
        Failure::Usage(why) => Failure::Usage(format!("{name}: {why}")),
    };
    let text = crate::netcdf::Dataset::open(path)
        .and_then(|file| file.describe(selection))
        .map_err(named)?;
    Ok(format!("{name}\n{text}"))
}
