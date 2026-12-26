//! `mapalicious render`.

use std::io::Write;
use std::time::Instant;

use mapalicious::{
    Orientation, RenderError, RenderOptions, TetraRect, map_size, render_overwriting,
};

use crate::args::RenderArgs;
use crate::orientation_file::OrientationFile;
use crate::output::{Format, Target};
use crate::{Failure, picture};

pub(crate) fn run(args: &RenderArgs, log: &mut dyn Write) -> Result<(), Failure> {
    // Everything that can be wrong is checked before the slow parts.
    let projection = TetraRect::new();
    let options = options(args);
    let bad_options = |e: RenderError| Failure::Usage(e.to_string());
    map_size(&projection, &options).map_err(bad_options)?;
    let format = Format::of(&args.output)?;
    let orientation = match (&args.orientation, args.quaternion) {
        (Some(path), _) => Some(OrientationFile::read(path)?.orientation),
        (None, orientation) => orientation,
    };
    let target = Target::new(&args.output, &args.input)?;

    let start = Instant::now();
    let mut picture = picture::read(&args.input)?;
    let name = args.input.display();
    // Said only once nothing is left that could stop the drawing.
    let orientation = orientation.unwrap_or_else(|| {
        note(
            log,
            "no --orientation or --quaternion, so the globe is in its rest position",
        );
        Orientation::IDENTITY
    });
    if picture.was_transparent {
        note(
            log,
            &format!("{name}: transparent parts are blended onto white"),
        );
    }
    let (width, height) = (picture.width, picture.height);
    if width != 2 * height {
        note(
            log,
            &format!(
                "warning: {name} is {width} x {height}, not twice as wide as tall, so it is \
                 probably not an equirectangular picture of the whole globe; drawing it as \
                 if it were"
            ),
        );
    }
    picture.recentre(args.center_lon);
    let read = start.elapsed();

    let start = Instant::now();
    let map = render_overwriting(
        (width, height),
        &mut picture.rgb,
        &projection,
        orientation,
        &options,
    )
    .map_err(|e| Failure::Failed(format!("{name}: {e}")))?;
    drop(picture);
    let drawn = start.elapsed();

    let start = Instant::now();
    // The sides of a map are limited well below `u32`.
    let side = |n: usize| u32::try_from(n).expect("a map's side");
    target.write(|to| format.encode(to, side(map.width), side(map.height), &map.data))?;
    let saved = start.elapsed();

    note(
        log,
        &format!(
            "wrote {} ({} x {}): read {:.1} s, drawn {:.1} s, saved {:.1} s",
            args.output.display(),
            map.width,
            map.height,
            read.as_secs_f64(),
            drawn.as_secs_f64(),
            saved.as_secs_f64(),
        ),
    );
    Ok(())
}

fn options(args: &RenderArgs) -> RenderOptions {
    let defaults = RenderOptions::default();
    RenderOptions {
        width: args.width.unwrap_or(defaults.width),
        supersample: args.supersample,
        graticule: if args.no_graticule {
            None
        } else {
            args.graticule.or(defaults.graticule)
        },
        outline: !args.no_outline,
    }
}

fn note(log: &mut dyn Write, message: &str) {
    // The map matters more than telling anyone about it.
    let _ = writeln!(log, "mapalicious: {message}");
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::args::{Cli, Command};

    fn parsed(flags: &[&str]) -> RenderOptions {
        let line = [&["mapalicious", "render", "in.png", "-o", "out.png"], flags].concat();
        let Command::Render(args) = Cli::try_parse_from(line).unwrap().command else {
            panic!("not render");
        };
        options(&args)
    }

    #[test]
    fn the_options_are_the_librarys_unless_given() {
        assert_eq!(parsed(&[]), RenderOptions::default());
        let flags = [
            "--width",
            "7",
            "--supersample",
            "3",
            "--graticule",
            "15",
            "--no-outline",
        ];
        let want = RenderOptions {
            width: 7,
            supersample: Some(3),
            graticule: Some(15.0),
            outline: false,
        };
        assert_eq!(parsed(&flags), want);
        assert_eq!(parsed(&["--no-graticule"]).graticule, None);
    }
}
