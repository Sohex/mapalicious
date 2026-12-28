//! `mapalicious render`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use mapalicious::{
    Cuts, Image, Map, Orientation, ProjectionKind, RenderError, RenderOptions, map_size, render,
    render_overwriting,
};

use crate::args::RenderArgs;
use crate::config::InputConfig;
use crate::orientation_file::Chosen;
use crate::output::{self, Format, Target};
use crate::picture::Picture;
use crate::style::Style;
use crate::{Failure, Selection, kind, picture};

/// One map to be drawn.
struct Job {
    projection: Box<dyn Cuts>,
    orientation: Option<Orientation>,
    /// What to say of the choice of map.
    note: Option<&'static str>,
    output: PathBuf,
    target: Target,
}

/// The maps asked for, each with everything that can be checked of it.
fn jobs(args: &RenderArgs, options: &RenderOptions) -> Result<Vec<Job>, Failure> {
    let frame = args.shape.frame()?;
    let bad_options = |e: RenderError| Failure::Usage(e.to_string());
    let kinds = if args.all {
        ProjectionKind::ALL.map(Some).to_vec()
    } else {
        vec![args.projection]
    };
    let job = |asked: Option<ProjectionKind>| {
        let (file, output) = match asked {
            Some(kind) if args.all => (
                args.orientation
                    .as_deref()
                    .map(|path| output::named(path, kind.name())),
                output::named(&args.output, kind.name()),
            ),
            _ => (args.orientation.clone(), args.output.clone()),
        };
        // With --all, the frame is for the one map that has frames.
        let frame = frame.filter(|_| !args.all || asked == Some(ProjectionKind::TetraRect));
        let chosen = Chosen::read(file.as_deref(), asked, args.quaternion, frame)?;
        let projection = chosen.map();
        map_size(projection.as_ref(), options).map_err(bad_options)?;
        Ok((projection, chosen, output))
    };
    let checked = kinds
        .into_iter()
        .map(job)
        .collect::<Result<Vec<_>, Failure>>()?;
    checked
        .into_iter()
        .map(|(projection, chosen, output)| {
            Ok(Job {
                projection,
                orientation: chosen.orientation,
                note: chosen.note(),
                target: Target::new(&output, &args.input)?,
                output,
            })
        })
        .collect()
}

pub(crate) fn run(args: &RenderArgs, log: &mut dyn Write) -> Result<(), Failure> {
    // Everything that can be wrong is checked before the slow parts.
    let options = options(args);
    let format = Format::of(&args.output)?;
    if args.transparent && format == Format::Jpeg {
        return Err(Failure::Usage(format!(
            "{}: a JPEG cannot be transparent; write a .png, or leave out --transparent",
            args.output.display()
        )));
    }
    let (selection, style) = choices(args)?;
    let netcdf = kind::is_netcdf_file(&args.input);
    check_kind(args, netcdf)?;
    let jobs = jobs(args, &options)?;

    let start = Instant::now();
    let (mut picture, notes) = if netcdf {
        grid(&args.input, &selection, &style, options.width)?
    } else {
        (picture::read(&args.input)?, Vec::new())
    };
    let name = args.input.display();
    // Said only once nothing is left that could stop the drawing.
    if jobs.iter().any(|job| job.orientation.is_none()) {
        note(
            log,
            "no --orientation or --quaternion, so the globe is in its rest position",
        );
    }
    for said in jobs.iter().filter_map(|job| job.note) {
        note(log, said);
    }
    if picture.was_transparent {
        note(
            log,
            &format!("{name}: transparent parts are blended onto white"),
        );
    }
    for said in notes {
        note(log, &said);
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
    picture.recentre(args.center_lon.unwrap_or(0.0));
    let read = start.elapsed();

    let failed = |e: RenderError| Failure::Failed(format!("{name}: {e}"));
    let mut jobs = jobs.into_iter().peekable();
    while let Some(job) = jobs.next() {
        let start = Instant::now();
        let orientation = job.orientation.unwrap_or(Orientation::IDENTITY);
        let projection = job.projection.as_ref();
        // The last map may use the picture up, which saves memory.
        let map: Map = if jobs.peek().is_some() {
            Image::new(width, height, &picture.rgb)
                .and_then(|image| render(&image, projection, orientation, &options))
        } else {
            let rgb = &mut picture.rgb;
            render_overwriting((width, height), rgb, projection, orientation, &options)
        }
        .map_err(failed)?;
        let drawn = start.elapsed();

        let start = Instant::now();
        // The sides of a map are limited well below `u32`.
        let side = |n: usize| u32::try_from(n).expect("a map's side");
        job.target
            .write(|to| format.encode(to, side(map.width), side(map.height), &map.data))?;
        let saved = start.elapsed();

        note(
            log,
            &format!(
                "wrote {} ({} x {}): read {:.1} s, drawn {:.1} s, saved {:.1} s",
                job.output.display(),
                map.width,
                map.height,
                read.as_secs_f64(),
                drawn.as_secs_f64(),
                saved.as_secs_f64(),
            ),
        );
    }
    Ok(())
}

/// What was chosen of a NetCDF file: on the command line, and failing that in
/// the input config.
fn choices(args: &RenderArgs) -> Result<(Selection, Style), Failure> {
    let (selection, style) = (args.netcdf.selection(), args.style());
    Ok(match &args.netcdf.input_config {
        Some(path) => InputConfig::read(path)?.under(selection, style),
        None => (selection, style),
    })
}

/// Refuses options that are for the other kind of input.
fn check_kind(args: &RenderArgs, netcdf: bool) -> Result<(), Failure> {
    let name = args.input.display();
    if netcdf {
        if args.center_lon.is_some() {
            return Err(Failure::Usage(format!(
                "{name}: --center-lon is for pictures; a NetCDF file gives its own longitudes"
            )));
        }
    } else if args.netcdf.selection() != Selection::default()
        || args.netcdf.input_config.is_some()
        || args.style() != Style::default()
    {
        // A file that cannot be read says so itself.
        if args.input.exists() {
            return Err(Failure::Usage(format!(
                "{name}: --var, --at, --lat-var, --lon-var, --colormap, --range, --values and \
                 --input-config are for NetCDF files"
            )));
        }
    }
    Ok(())
}

/// The picture of a NetCDF file's grid, for a map `width` pixels wide, and
/// what to say of it.
fn grid(
    path: &Path,
    selection: &Selection,
    style: &Style,
    width: usize,
) -> Result<(Picture, Vec<String>), Failure> {
    let name = path.display();
    #[cfg(feature = "netcdf")]
    {
        crate::netcdf::picture(path, selection, style, width).map_err(|failure| match failure {
            Failure::Failed(why) => Failure::Failed(format!("{name}: {why}")),
            Failure::Usage(why) => Failure::Usage(format!("{name}: {why}")),
        })
    }
    #[cfg(not(feature = "netcdf"))]
    {
        let _ = (selection, style, width);
        Err(Failure::Failed(format!("{name}: {}", kind::WITHOUT)))
    }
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
        transparent: args.transparent,
    }
}

fn note(log: &mut dyn Write, message: &str) {
    // Names from a file must not steer the terminal. The map matters more than
    // telling anyone about it.
    let message = message.replace(char::is_control, "?");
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
            "--transparent",
        ];
        let want = RenderOptions {
            width: 7,
            supersample: Some(3),
            graticule: Some(15.0),
            outline: false,
            transparent: true,
        };
        assert_eq!(parsed(&flags), want);
        assert_eq!(parsed(&["--no-graticule"]).graticule, None);
    }
}
