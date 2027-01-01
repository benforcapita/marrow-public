//! `cargo run -p testing-suite` shows the fight and runs every scenario.

use std::process::ExitCode;

use eng_control::EngineError;
use eng_gpu::{AdapterOverride, Mode, Session};
use eng_platform::windowed::adapter_override_from_env;
use testing_suite::{commands, retro};

fn offscreen_check() -> Result<serde_json::Value, EngineError> {
    let mode = Mode::Offscreen {
        width: 64,
        height: 36,
    };
    Session::create(&mode, adapter()?).map_err(retro::to_engine)?;
    Ok(serde_json::json!({ "status": "ok" }))
}

fn adapter() -> Result<AdapterOverride, EngineError> {
    adapter_override_from_env()
        .map_err(|error| EngineError::usage(error.code, error.message, error.hint))
}

/// Prints the JSON of a command, or its error.
fn finish(result: Result<impl std::fmt::Display, EngineError>) -> ExitCode {
    end(result.map(|report| println!("{report}")))
}

fn end(result: Result<(), EngineError>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", serde_json::json!(error));
            ExitCode::from(error.cli_exit_code())
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|first| first.to_str()) {
        Some("capture") => return finish(commands::capture(args)),
        Some("play") => return finish(commands::play(args)),
        Some("replay") => return finish(commands::replay(args)),
        Some("serve") => return end(commands::serve(args)),
        _ => {}
    }
    if std::env::args().any(|arg| arg == "--offscreen-check") {
        return finish(offscreen_check());
    }
    if std::env::args().any(|arg| arg == "--manual-keyboard") {
        return finish(adapter().and_then(|adapter| {
            testing_suite::gpu::manual_keyboard(adapter).map_err(retro::from_platform)
        }));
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
