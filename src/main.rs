//! The `zugzip` command.
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments = std::env::args().skip(1);
    zugzip::cli::run(arguments, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()).into()
}
