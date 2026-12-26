use std::process::ExitCode;

fn main() -> ExitCode {
    mapalicious_cli::run(
        std::env::args_os(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
}
