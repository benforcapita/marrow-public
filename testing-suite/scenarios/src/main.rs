//! `cargo run -p testing-suite` shows the fight and runs every scenario.

use std::process::ExitCode;

use eng_gpu::{Mode, Session};
use eng_platform::windowed::adapter_override_from_env;

fn error_json(code: &str, message: &str, hint: &str) -> String {
    serde_json::json!({
        "code": code,
        "message": message,
        "hint": hint,
    })
    .to_string()
}

fn offscreen_check() -> ExitCode {
    let adapter = match adapter_override_from_env() {
        Ok(adapter) => adapter,
        Err(error) => {
            eprintln!("{}", error_json(error.code, &error.message, &error.hint));
            return ExitCode::FAILURE;
        }
    };
    let mode = Mode::Offscreen {
        width: 64,
        height: 36,
    };
    match Session::create(&mode, adapter) {
        Ok(_) => {
            println!("{}", serde_json::json!({ "status": "ok" }));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", error_json(error.code, &error.message, &error.hint));
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    if std::env::args().any(|arg| arg == "--offscreen-check") {
        return offscreen_check();
    }
    if std::env::args().any(|arg| arg == "--manual-keyboard") {
        return match testing_suite::gpu::manual_keyboard() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if std::env::args().any(|arg| arg == "--windowed-fail-check") {
        return match testing_suite::gpu::windowed_failure_releases_session() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    match testing_suite::watch() {
        Ok(pictures) => println!("{}", pictures.join("\n")),
        Err(error) => println!("The fight stopped: {error}"),
    }
    let mut failed = false;
    for scenario in testing_suite::ALL {
        if let Some(reason) = (scenario.skip_reason)() {
            println!("skipped {} ({reason})", scenario.name);
            continue;
        }
        match (scenario.run)() {
            Ok(()) => println!("ok      {}", scenario.name),
            Err(error) => {
                failed = true;
                println!("FAILED  {}: {error}", scenario.name);
            }
        }
    }
    if failed {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
