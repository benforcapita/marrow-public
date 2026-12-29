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

/// Reads `--name value` pairs. Each name may come once.
fn flags<const N: usize>(
    mut args: impl Iterator<Item = OsString>,
    names: [&str; N],
    usage: impl Fn(String) -> EngineError,
) -> Result<[Option<String>; N], EngineError> {
    let mut values = [const { None }; N];
    while let Some(flag) = args.next() {
        let place = names.iter().position(|name| flag == *name);
        let place = place.ok_or_else(|| usage(format!("Unknown argument {flag:?}.")))?;
        let value = args.next().and_then(|value| value.into_string().ok());
        if values[place].is_some() || value.is_none() {
            return Err(usage(format!("Pass {flag:?} once, with a value.")));
        }
        values[place] = value;
    }
    Ok(values)
}

fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// `capture --game flat --frames 2,60 --out shots/`. As strict as `eng capture`,
/// which will do this for any project from step 15.
fn capture(args: impl Iterator<Item = OsString>) -> Result<serde_json::Value, EngineError> {
    const USE: &str = "Use capture --game flat|deep --frames N,N,... --out <dir>.";
    let usage = |problem| EngineError::usage("capture.invalid_args", problem, USE);
    let [Some(game), Some(frames), Some(out)] =
        flags(args, ["--game", "--frames", "--out"], usage)?
    else {
        return Err(usage("An argument is missing.".into()));
    };
    let frames: Option<Vec<u64>> = frames.split(',').map(number).collect();
    let frames = frames.ok_or_else(|| {
        let problem = "--frames is not a list of tick numbers.";
        EngineError::usage("capture.invalid_frames", problem, USE)
    })?;
    let adapter = adapter_override_from_env()
        .map_err(|error| EngineError::usage(error.code, error.message, error.hint))?;
    testing_suite::retro::capture_game(&game, adapter, &frames, out.as_ref())
}

/// `play --game flat`: a window until it is closed. `--resize 500x300` is for the
/// proof, which has nobody to close it.
fn play(args: impl Iterator<Item = OsString>) -> Result<String, EngineError> {
    const USE: &str = "Use play --game flat|deep [--resize WIDTHxHEIGHT].";
    let usage = |problem| EngineError::usage("play.invalid_args", problem, USE);
    let [game, resize] = flags(args, ["--game", "--resize"], usage)?;
    let game = game.filter(|game| ["flat", "deep"].contains(&game.as_str()));
    let game = game.ok_or_else(|| usage("Name a game to play.".into()))?;
    let size = |text: String| {
        let (width, height) = text.split_once('x')?;
        Some((number(width)?, number(height)?)).filter(|(width, height)| *width > 0 && *height > 0)
    };
    let resize = resize
        .map(|text| size(text).ok_or_else(|| usage("--resize is not a size.".into())))
        .transpose()?;
    testing_suite::retro::play(&game, resize)
}

/// Prints the JSON of a command, or its error.
fn finish(result: Result<impl std::fmt::Display, EngineError>) -> ExitCode {
    match result {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", serde_json::json!(error));
            ExitCode::from(error.cli_exit_code())
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|first| first.to_str()) {
        Some("capture") => return finish(capture(args)),
        Some("play") => return finish(play(args)),
        _ => {}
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
