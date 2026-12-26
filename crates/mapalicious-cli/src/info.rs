//! `mapalicious info`.

use std::io::{ErrorKind, Write};
use std::path::Path;

use image::ImageFormat;

use crate::args::InfoArgs;
use crate::config::InputConfig;
use crate::kind::{head, is_netcdf};
use crate::style::Style;
use crate::{Failure, Selection, picture};

pub(crate) fn run(args: &InfoArgs, out: &mut dyn Write) -> Result<(), Failure> {
    let text = describe(args)?;
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        // Whoever was reading has had enough, as `head` does.
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            Err(Failure::Failed(format!("cannot write: {e}")))
        }
        _ => Ok(()),
    }
}

fn describe(args: &InfoArgs) -> Result<String, Failure> {
    let path: &Path = &args.input;
    let mut selection = args.netcdf.selection();
    if let Some(config) = &args.netcdf.input_config {
        (selection, _) = InputConfig::read(config)?.under(selection, Style::default());
    }
    let name = path.display();
    let fail = |why: String| Failure::Failed(format!("{name}: {why}"));
    let head = head(path).map_err(|e| fail(format!("cannot read the file: {e}")))?;
    if head.is_empty() {
        return Err(fail("the file is empty".to_owned()));
    }
    if is_netcdf(&head) {
        #[cfg(feature = "netcdf")]
        return netcdf(args, &selection);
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
    if selection != Selection::default() || args.netcdf.input_config.is_some() {
        return Err(Failure::Usage(format!(
            "{name}: --var, --at, --lat-var, --lon-var and --input-config are for NetCDF files"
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
fn netcdf(args: &InfoArgs, selection: &Selection) -> Result<String, Failure> {
    let path: &Path = &args.input;
    let name = path.display();
    let named = |failure| match failure {
        Failure::Failed(why) => Failure::Failed(format!("{name}: {why}")),
        Failure::Usage(why) => Failure::Usage(format!("{name}: {why}")),
    };
    let file = crate::netcdf::Dataset::open(path).map_err(named)?;
    let text = file.describe(selection).map_err(named)?;
    let draw = file
        .suggest(selection)
        .map_err(named)?
        .map(|missing| command(args, &missing))
        // A name that could steer the terminal cannot be shown to be pasted.
        .filter(|command| !command.contains(char::is_control))
        .map_or_else(String::new, |command| {
            format!("\nTo draw it:\n  {command}\n")
        });
    Ok(format!("{name}\n{text}{draw}"))
}

/// The `render` command that draws what was asked about, with the options
/// `missing` from it. On one line, so that it can be pasted.
#[cfg(feature = "netcdf")]
fn command(args: &InfoArgs, missing: &[(&'static str, String)]) -> String {
    let given = &args.netcdf;
    let mut words = vec!["mapalicious".to_owned(), "render".to_owned()];
    let input = args.input.display().to_string();
    // A name that starts with a dash would be read as an option.
    words.push(quoted(&if input.starts_with('-') {
        format!("./{input}")
    } else {
        input
    }));
    let mut option = |name: &str, value: &str| {
        if value.starts_with('-') {
            words.push(quoted(&format!("{name}={value}")));
        } else {
            words.push(name.to_owned());
            words.push(quoted(value));
        }
    };
    if let Some(config) = &given.input_config {
        option("--input-config", &config.display().to_string());
    }
    for (name, value) in [
        ("--var", &given.var),
        ("--lat-var", &given.lat_var),
        ("--lon-var", &given.lon_var),
    ] {
        if let Some(value) = value {
            option(name, value);
        }
    }
    for (dimension, index) in &given.at {
        option("--at", &format!("{dimension}={index}"));
    }
    for (name, value) in missing {
        option(name, value);
    }
    option("-o", "map.png");
    words.join(" ")
}

/// A word as a shell takes it.
#[cfg(feature = "netcdf")]
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./=:+-,@%".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(all(test, feature = "netcdf"))]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_quoted_only_if_a_shell_would_change_it() {
        for word in ["world.nc", "time=0", "./-x", "a_b:c+d,e@f%g"] {
            assert_eq!(quoted(word), word);
        }
        assert_eq!(quoted("my world.nc"), "'my world.nc'");
        assert_eq!(quoted("a$b"), "'a$b'");
        assert_eq!(quoted(""), "''");
        assert_eq!(quoted("it's"), r"'it'\''s'");
    }
}
