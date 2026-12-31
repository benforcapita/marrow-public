//! The commands of `cargo run -p testing-suite`: `capture`, `play` and
//! `replay`. They live in the library so the tests can exercise them without
//! spawning the binary.

use std::ffi::OsString;

use eng_control::EngineError;
use eng_gpu::AdapterOverride;
use eng_platform::windowed::adapter_override_from_env;

use crate::retro;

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

fn adapter() -> Result<AdapterOverride, EngineError> {
    adapter_override_from_env()
        .map_err(|error| EngineError::usage(error.code, error.message, error.hint))
}

fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// `capture --game flat --frames 2,60 --out shots/`. As strict as `eng capture`,
/// which will do this for any project from step 15.
pub fn capture(args: impl Iterator<Item = OsString>) -> Result<serde_json::Value, EngineError> {
    let hint = format!(
        "Use capture --game {} --frames N,N,... --out <dir>.",
        retro::names()
    );
    let usage = |problem| EngineError::usage("capture.invalid_args", problem, &hint);
    let [Some(game), Some(frames), Some(out)] =
        flags(args, ["--game", "--frames", "--out"], usage)?
    else {
        return Err(usage("An argument is missing.".into()));
    };
    let frames: Option<Vec<u64>> = frames.split(',').map(number).collect();
    let frames = frames.ok_or_else(|| {
        let problem = "--frames is not a list of tick numbers.";
        EngineError::usage("capture.invalid_frames", problem, &hint)
    })?;
    retro::capture_game(&game, adapter()?, &frames, out.as_ref())
}

/// `play --game flat`: a window until it is closed. `--resize 500x300` is for the
/// proof, which has nobody to close it. `--record FILE` writes the keys and
/// clicks when the window closes or the game fails; `--fail-at N` links in the
/// proof's failing brick.
pub fn play(args: impl Iterator<Item = OsString>) -> Result<String, EngineError> {
    let hint = format!(
        "Use play --game {} [--resize WIDTHxHEIGHT] [--record FILE] [--fail-at N].",
        retro::names()
    );
    let usage = |problem| EngineError::usage("play.invalid_args", problem, &hint);
    let [game, resize, record, fail_at] =
        flags(args, ["--game", "--resize", "--record", "--fail-at"], usage)?;
    let game = game.ok_or_else(|| usage("Name a game to play.".into()))?;
    let size = |text: String| {
        let (width, height) = text.split_once('x')?;
        Some((number(width)?, number(height)?)).filter(|(width, height)| *width > 0 && *height > 0)
    };
    let resize = resize
        .map(|text| size(text).ok_or_else(|| usage("--resize is not a size.".into())))
        .transpose()?;
    let fail_at = fail_at
        .map(|text| number(&text).ok_or_else(|| usage("--fail-at is not a tick number.".into())))
        .transpose()?;
    retro::play(
        &game,
        adapter()?,
        resize,
        record.map(std::path::PathBuf::from),
        fail_at,
    )
}

/// `replay --game walk --file bug.jsonl [--until N] [--frames N,N,... --out DIR]`.
/// As strict as `eng replay`, which will do this for any project from step 15.
pub fn replay(args: impl Iterator<Item = OsString>) -> Result<serde_json::Value, EngineError> {
    let hint = format!(
        "Use replay --game {} --file <file> [--until N] [--frames N,N,... --out <dir>].",
        retro::names()
    );
    let usage = |problem| EngineError::usage("replay.invalid_args", problem, &hint);
    let [Some(game), Some(file), until, frames, out] = flags(
        args,
        ["--game", "--file", "--until", "--frames", "--out"],
        usage,
    )?
    else {
        return Err(usage("An argument is missing.".into()));
    };
    let until = until
        .map(|text| number(&text).ok_or_else(|| usage("--until is not a tick number.".into())))
        .transpose()?;
    let frames: Option<Vec<u64>> = match frames {
        Some(text) => {
            let parsed: Option<Vec<u64>> = text.split(',').map(number).collect();
            Some(parsed.ok_or_else(|| {
                EngineError::usage(
                    "capture.invalid_frames",
                    "--frames is not a list of tick numbers.",
                    &hint,
                )
            })?)
        }
        None => None,
    };
    retro::replay_game(
        &game,
        adapter()?,
        &file,
        until,
        frames.as_deref().unwrap_or(&[]),
        out.as_deref(),
    )
}
