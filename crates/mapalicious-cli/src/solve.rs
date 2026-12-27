//! `mapalicious solve`.

use std::io::Write;
use std::time::Instant;

use mapalicious::{Samples, Score, SearchOptions, SolveError, Solver, TetraRect, verdict};
use serde_json::{Map, Value};

use crate::Failure;
use crate::args::SolveArgs;
use crate::mask::{Preview, Refused, account, refusal, say, spare_what_was_read};
use crate::orientation_file::OrientationFile;
use crate::output::Target;
use crate::source::{self, Request};

pub(crate) fn run(args: &SolveArgs, log: &mut dyn Write) -> Result<(), Failure> {
    // Everything that can be wrong with the names is checked first.
    let extension = args.output.extension().and_then(|e| e.to_str());
    if !extension.is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        return Err(Failure::Usage(format!(
            "{}: an orientation is written as .json",
            args.output.display()
        )));
    }
    let target = Target::new(&args.output, &args.input)?;
    let preview = Preview::new(args.preview.as_deref(), &args.input, &target)?;

    let start = Instant::now();
    let found = source::find(&Request {
        input: &args.input,
        land: &args.land,
        netcdf: &args.netcdf,
        center_lon: args.center_lon,
        picture: preview.is_some(),
    })?;
    spare_what_was_read(&found, &target, preview.as_ref())?;
    let (mut notes, refused) = account(&found, args.land.accept_low_confidence);
    if let (Some(preview), Some(picture)) = (&preview, &found.picture) {
        notes.push(preview.write(picture, &found.mask)?);
    }
    let read = start.elapsed();
    // Said now, so that what is being solved is known while it is.
    say(log, notes);
    if let Some(Refused(doubt)) = refused {
        return Err(Failure::Failed(refusal(
            &args.input,
            args.preview.as_deref(),
            doubt,
            "nothing is solved",
        )));
    }

    let start = Instant::now();
    let fail = |e: SolveError| Failure::Failed(format!("{}: {e}", args.input.display()));
    let map = TetraRect::new();
    let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
    let solver = Solver::new(&found.mask, &samples).map_err(fail)?;
    let found = solver.solve(options(args), &judge, |_| {}).map_err(fail)?;
    let taken = start.elapsed();

    let file = OrientationFile {
        orientation: found.orientation,
        score: Some(recorded(found.score)),
    };
    target.write(|to| to.write_all(file.to_json().as_bytes()))?;
    let mut notes = verdict(&found);
    notes.push(format!(
        "wrote {}: land {:.1} s, solved {:.1} s",
        args.output.display(),
        read.as_secs_f64(),
        taken.as_secs_f64(),
    ));
    say(log, notes);
    Ok(())
}

fn options(args: &SolveArgs) -> SearchOptions {
    let defaults = SearchOptions::default();
    SearchOptions {
        seed: args.seed.unwrap_or(defaults.seed),
        trials: args.trials.unwrap_or(defaults.trials),
        ..defaults
    }
}

/// The score as an orientation file holds it.
fn recorded(score: Score) -> Map<String, Value> {
    [
        ("cut", score.cut),
        ("shape_excess", score.shape_excess),
        ("misscaled", score.misscaled),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.into()))
    .collect()
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::args::{Cli, Command};

    fn parsed(flags: &[&str]) -> SearchOptions {
        let line = [&["mapalicious", "solve", "in.png", "-o", "o.json"], flags].concat();
        let Command::Solve(args) = Cli::try_parse_from(line).unwrap().command else {
            panic!("not solve");
        };
        options(&args)
    }

    #[test]
    fn the_options_are_the_librarys_unless_given() {
        assert_eq!(parsed(&[]), SearchOptions::default());
        let want = SearchOptions {
            seed: 7,
            trials: 9,
            ..SearchOptions::default()
        };
        assert_eq!(parsed(&["--seed", "7", "--trials", "9"]), want);
    }
}
