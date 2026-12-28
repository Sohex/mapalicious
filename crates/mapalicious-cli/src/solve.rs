//! `mapalicious solve`.

use std::io::Write;
use std::time::Instant;

use mapalicious::{
    DymaxionOptions, LandMask, Method, ProjectionKind, Samples, Score, SearchOptions, SolveError,
    Solver, Sweep, TetraRect, solve_dymaxion, verdict,
};
use serde_json::{Map, Value};

use crate::Failure;
use crate::args::SolveArgs;
use crate::mask::{Preview, Refused, account, refusal, say, spare_what_was_read};
use crate::orientation_file::OrientationFile;
use crate::output::{self, Target};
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
    let kinds = if args.all {
        ProjectionKind::ALL.to_vec()
    } else {
        vec![args.projection.unwrap_or(ProjectionKind::TetraRect)]
    };
    let searches = kinds
        .iter()
        .any(|kind| matches!(kind.method(), Method::Search | Method::Net));
    if !searches && (args.seed.is_some() || args.trials.is_some()) {
        let tried = if kinds[0].method() == Method::Sweep(Sweep::Butterfly) {
            "every half degree and join"
        } else {
            "every meridian"
        };
        return Err(Failure::Usage(format!(
            "--seed and --trials are for the searches of tetra-rect and dymaxion; {} tries \
             {tried}",
            kinds[0].name()
        )));
    }
    let mut jobs = Vec::new();
    for kind in kinds {
        let path = if args.all {
            output::named(&args.output, kind.name())
        } else {
            args.output.clone()
        };
        let target = Target::new(&path, &args.input)?;
        jobs.push((kind, path, target));
    }
    let mut preview = None;
    for (.., target) in &jobs {
        preview = Preview::new(args.preview.as_deref(), &args.input, target)?;
    }

    let start = Instant::now();
    let found = source::find(&Request {
        input: &args.input,
        land: &args.land,
        netcdf: &args.netcdf,
        center_lon: args.center_lon,
        picture: preview.is_some(),
    })?;
    for (.., target) in &jobs {
        spare_what_was_read(&found, target, preview.as_ref())?;
    }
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

    // Everything is solved before anything is written.
    let start = Instant::now();
    let fail = |e: SolveError| Failure::Failed(format!("{}: {e}", args.input.display()));
    let mut solved = Vec::new();
    for (kind, path, target) in jobs {
        let (file, notes) = solve(kind, &found.mask, args).map_err(fail)?;
        solved.push((path, target, file, notes));
    }
    let taken = start.elapsed();

    for (path, target, file, mut notes) in solved {
        target.write(|to| to.write_all(file.to_json().as_bytes()))?;
        notes.push(format!(
            "wrote {}: land {:.1} s, solved {:.1} s",
            path.display(),
            read.as_secs_f64(),
            taken.as_secs_f64(),
        ));
        say(log, notes);
    }
    Ok(())
}

/// The orientation that suits a world in one projection, and what to say of it.
fn solve(
    kind: ProjectionKind,
    mask: &LandMask,
    args: &SolveArgs,
) -> Result<(OrientationFile, Vec<String>), SolveError> {
    let mut net = None;
    let (orientation, score, notes) = match kind.method() {
        Method::Search => {
            let map = TetraRect::new();
            let (samples, judge) = (Samples::new(&map), Samples::dense(&map));
            let solver = Solver::new(mask, &samples)?;
            let found = solver.solve(options(args), &judge, |_| {})?;
            (found.orientation, recorded(found.score), verdict(&found))
        }
        Method::Sweep(sweep) => {
            let found = sweep.best(mask)?;
            let place = match found.join {
                Some(join) => format!("vertex at longitude {}, join {join}", found.meridian),
                None => format!("longitude {} in the middle", found.meridian),
            };
            let note = format!(
                "{}: {place}, {:.1}% of the cut on land",
                kind.name(),
                found.cut * 100.0
            );
            let score = [("cut".to_owned(), found.cut.into())].into_iter().collect();
            (found.orientation, score, vec![note])
        }
        Method::Net => {
            let found = solve_dymaxion(mask, &net_options(args))?;
            net = Some(found.net);
            let note = format!(
                "{}: {:.1}% of the cut on land, the net filling {:.1}% of a page {:.2} times as \
                 wide as tall",
                kind.name(),
                found.torn * 100.0,
                found.fill * 100.0,
                found.aspect
            );
            let score = [("cut", found.torn), ("fill", found.fill)]
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.into()))
                .collect();
            (found.orientation, score, vec![note])
        }
    };
    let file = OrientationFile {
        projection: kind,
        orientation,
        net,
        score: Some(score),
    };
    Ok((file, notes))
}

fn options(args: &SolveArgs) -> SearchOptions {
    let defaults = SearchOptions::default();
    SearchOptions {
        seed: args.seed.unwrap_or(defaults.seed),
        trials: args.trials.unwrap_or(defaults.trials),
        ..defaults
    }
}

fn net_options(args: &SolveArgs) -> DymaxionOptions {
    let defaults = DymaxionOptions::default();
    DymaxionOptions {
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

    fn solve_args(flags: &[&str]) -> SolveArgs {
        let line = [&["mapalicious", "solve", "in.png", "-o", "o.json"], flags].concat();
        let Command::Solve(args) = Cli::try_parse_from(line).unwrap().command else {
            panic!("not solve");
        };
        args
    }

    fn parsed(flags: &[&str]) -> SearchOptions {
        options(&solve_args(flags))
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
        assert_eq!(net_options(&solve_args(&[])), DymaxionOptions::default());
        let want = DymaxionOptions {
            seed: 7,
            trials: 9,
            ..DymaxionOptions::default()
        };
        assert_eq!(
            net_options(&solve_args(&["--seed", "7", "--trials", "9"])),
            want
        );
    }
}
