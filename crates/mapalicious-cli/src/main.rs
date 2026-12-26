use std::ffi::OsString;
use std::process::ExitCode;

const VERSION: &str = concat!("mapalicious ", env!("CARGO_PKG_VERSION"));

const HELP: &str = "\
Usage: mapalicious [--help | --version]

Draw a world map from an equirectangular image.
No commands are implemented yet.

Options:
  -h, --help     Print this help
  -V, --version  Print the version";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let text = match args.as_slice() {
        [] => HELP,
        [a] if a == "-h" || a == "--help" => HELP,
        [a] if a == "-V" || a == "--version" => VERSION,
        _ => {
            eprintln!("mapalicious: unsupported arguments {args:?}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    println!("{text}");
    ExitCode::SUCCESS
}
