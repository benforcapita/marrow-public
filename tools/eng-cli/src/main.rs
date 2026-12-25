use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    eng_cli::execute(std::env::args_os().skip(1), &mut stdout, &mut stderr)
}
