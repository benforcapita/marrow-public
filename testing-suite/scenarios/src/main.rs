//! `cargo run -p testing-suite` shows the fight and runs every scenario.

use std::ffi::OsString;
use std::process::ExitCode;

use eng_control::EngineError;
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

/// `capture --game flat --frames 2,60 --out shots/`. As strict as `eng capture`,
/// which will do this for any project from step 15.
fn capture(mut args: impl Iterator<Item = OsString>) -> Result<serde_json::Value, EngineError> {
    const USE: &str = "Use capture --game flat|deep --frames N,N,... --out <dir>.";
    let usage = |code: &str, problem: String| EngineError::usage(code, problem, USE);
    let (mut game, mut frames, mut out) = (None, None, None);
    while let Some(flag) = args.next() {
        let place = match flag.to_str() {
            Some("--game") => &mut game,
            Some("--frames") => &mut frames,
            Some("--out") => &mut out,
            _ => {
                return Err(usage(
                    "capture.invalid_args",
                    format!("Unknown argument {flag:?}."),
                ));
            }
        };
        let value = args.next().and_then(|value| value.into_string().ok());
        if place.is_some() || value.is_none() {
            return Err(usage(
                "capture.invalid_args",
                format!("Pass {flag:?} once, with a value."),
            ));
        }
        *place = value;
    }
    let (Some(game), Some(frames), Some(out)) = (game, frames, out) else {
        return Err(usage(
            "capture.invalid_args",
            "An argument is missing.".into(),
        ));
    };
    let number = |text: &str| {
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| text.parse::<u64>().ok()).flatten()
    };
    let frames: Option<Vec<u64>> = frames.split(',').map(number).collect();
    let frames = frames.ok_or_else(|| {
        usage(
            "capture.invalid_frames",
            "--frames is not a list of tick numbers.".into(),
        )
    })?;
    let adapter = adapter_override_from_env()
        .map_err(|error| EngineError::usage(error.code, error.message, error.hint))?;
    testing_suite::retro::capture_game(&game, adapter, &frames, out.as_ref())
}

fn main() -> ExitCode {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|first| first == "capture")
    {
        return match capture(std::env::args_os().skip(2)) {
            Ok(shots) => {
                println!("{shots}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", serde_json::json!(error));
                ExitCode::from(error.cli_exit_code())
            }
        };
    }
    if std::env::args().any(|arg| arg == "--offscreen-check") {
        return offscreen_check();
    }
    if std::env::args().any(|arg| arg == "--manual-keyboard") {
        return match testing_suite::gpu::manual_keyboard() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{}", error_json(error.code, &error.message, &error.hint));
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
