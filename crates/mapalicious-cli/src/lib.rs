//! The `mapalicious` command: files in, maps out.

mod args;
mod error;
pub mod orientation_file;
pub mod output;
pub mod picture;
mod render;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

use clap::Parser;

pub use error::Failure;

/// Runs the command line `args`, the program's name first. Warnings, errors and
/// the summary go to `log`; help and the version go to stdout.
pub fn run(args: impl IntoIterator<Item = OsString>, log: &mut dyn Write) -> ExitCode {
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
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            let _ = writeln!(log, "mapalicious: error: {failure}");
            ExitCode::from(failure.status())
        }
    }
}
