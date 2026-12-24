//! `cargo run -p testing-suite` shows the fight and runs every scenario.

use std::process::ExitCode;

fn main() -> ExitCode {
    match testing_suite::watch() {
        Ok(pictures) => println!("{}", pictures.join("\n")),
        Err(error) => println!("The fight stopped: {error}"),
    }
    let mut failed = false;
    for scenario in testing_suite::ALL {
        match (scenario.run)() {
            Ok(()) => println!("ok      {}", scenario.name),
            Err(error) => {
                failed = true;
                println!("FAILED  {}: {error}", scenario.name);
            }
        }
    }
    ExitCode::from(u8::from(failed))
}
