//! The `mapalicious` command: files in, maps out.

mod args;
mod config;
mod error;
mod info;
mod kind;
mod land_test;
mod mask;
mod measure;
#[cfg(feature = "netcdf")]
pub mod netcdf;
pub mod orientation_file;
pub mod output;
pub mod picture;
mod preview;
mod render;
mod selection;
mod solve;
mod source;
mod style;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

use clap::Parser;

pub use error::Failure;
pub use selection::Selection;

/// Runs the command line `args`, the program's name first. Warnings, errors and
/// summaries go to `log`, what `info` finds out goes to `out`, and help and the
/// version go to stdout.
pub fn run(
    args: impl IntoIterator<Item = OsString>,
    out: &mut dyn Write,
    log: &mut dyn Write,
) -> ExitCode {
    let cli = match args::Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            // Help and the version arrive here too, with status 0.
            let status = u8::from(e.use_stderr()) * 2;
            // Nothing can be done if the terminal has gone.
            let _ = if e.use_stderr() {
                write!(log, "{e}")
            } else {
                e.print()
            };
            return ExitCode::from(status);
        }
    };
    let done = match cli.command {
        args::Command::Render(args) => render::run(&args, log),
        args::Command::Mask(args) => mask::run(&args, log),
        args::Command::Solve(args) => solve::run(&args, log),
        args::Command::Measure(args) => measure::run(&args, out, log),
        args::Command::Info(args) => info::run(&args, out),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            // Names from a file must not steer the terminal.
            let message = failure
                .to_string()
                .replace(|c: char| c.is_control() && c != '\n', "?");
            let _ = writeln!(log, "mapalicious: error: {message}");
            ExitCode::from(failure.status())
        }
    }
}
