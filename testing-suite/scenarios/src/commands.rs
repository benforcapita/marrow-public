//! The commands of `cargo run -p testing-suite`: `capture`, `play`, `replay`
//! and `serve`. They live in the library so the tests can exercise them without
//! spawning the binary.

use std::ffi::OsString;

use eng_control::{EngineError, SessionHandle, jsonrpc, mcp};
use eng_gpu::AdapterOverride;
use eng_platform::windowed::adapter_override_from_env;

use crate::gallery::{self, Files};
use crate::retro::{self, PlayOrder};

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

fn files(project: Option<String>, pack: Option<String>) -> Result<Option<Files>, String> {
    match (project, pack) {
        (None, None) => Ok(None),
        (Some(root), None) => Ok(Some(Files::Project(root.into()))),
        (None, Some(file)) => Ok(Some(Files::Pack(file.into()))),
        (Some(_), Some(_)) => Err("--project and --pack name two sets of files.".into()),
    }
}

/// `capture --game flat --frames 2,60 --out shots/`, and for the gallery also
/// `--project DIR` or `--pack FILE`. As strict as `eng capture`, which will do
/// this for any project from step 15.
pub fn capture(args: impl Iterator<Item = OsString>) -> Result<serde_json::Value, EngineError> {
    let hint = format!(
        "Use capture --game {} --frames N,N,... --out <dir>, or capture --game {} with --project <dir> or --pack <file> as well.",
        retro::names(),
        gallery::NAME
    );
    let usage = |problem| EngineError::usage("capture.invalid_args", problem, &hint);
    let [Some(game), Some(frames), Some(out), project, pack] = flags(
        args,
        ["--game", "--frames", "--out", "--project", "--pack"],
        usage,
    )?
    else {
        return Err(usage("An argument is missing.".into()));
    };
    let frames: Option<Vec<u64>> = frames.split(',').map(number).collect();
    let frames = frames.ok_or_else(|| {
        let problem = "--frames is not a list of tick numbers.";
        EngineError::usage("capture.invalid_frames", problem, &hint)
    })?;
    let opened = match (game == gallery::NAME, files(project, pack).map_err(usage)?) {
        (true, Some(files)) => gallery::open(files, adapter()?)?,
        (false, None) => retro::open(&game, adapter()?)?,
        (true, None) => return Err(usage("The gallery needs --project or --pack.".into())),
        (false, Some(_)) => return Err(usage(format!("The game {game:?} has no files."))),
    };
    retro::capture_game(opened, &frames, out.as_ref())
}

enum Transport {
    Listen(String),
    Mcp,
}

pub fn serve(args: impl Iterator<Item = OsString>) -> Result<(), EngineError> {
    let hint = format!(
        "Use serve --game {} with --project <dir> or --pack <file>, and with --listen <host:port> or --mcp.",
        gallery::NAME
    );
    let usage = |problem| EngineError::usage("serve.invalid_args", problem, &hint);
    let (mcp_flags, valued): (Vec<_>, Vec<_>) = args.partition(|arg| arg == "--mcp");
    let [game, project, pack, listen] = flags(
        valued.into_iter(),
        ["--game", "--project", "--pack", "--listen"],
        usage,
    )?;
    if game.as_deref() != Some(gallery::NAME) {
        return Err(usage(format!("Only {} can be served.", gallery::NAME)));
    }
    let files = files(project, pack)
        .map_err(usage)?
        .ok_or_else(|| usage("The gallery needs --project or --pack.".into()))?;
    let transport = match (listen, mcp_flags.len()) {
        (Some(address), 0) => Transport::Listen(address),
        (None, 1) => Transport::Mcp,
        _ => return Err(usage("Pass either --listen or --mcp, once.".into())),
    };
    let (recorded, pictures) = gallery::open(files, adapter()?)?;
    let session = SessionHandle::start_with_pictures(recorded, retro::camera(pictures));
    match transport {
        Transport::Listen(address) => jsonrpc::serve_tcp(Some(&session), &address),
        Transport::Mcp => mcp::serve_stdio(
            Some(&session),
            std::io::stdin().lock(),
            std::io::stdout().lock(),
        ),
    }
}

pub fn parse_play(
    args: impl IntoIterator<Item = impl Into<OsString>>,
) -> Result<PlayOrder, EngineError> {
    let hint = format!(
        "Use play --game {} [--resize WIDTHxHEIGHT] [--record FILE] [--fail-at N], or play --game {} with --project <dir> [--watch] or --pack <file>, and without --fail-at.",
        retro::names(),
        gallery::NAME
    );
    let usage = |problem| EngineError::usage("play.invalid_args", problem, &hint);
    let (watch_flags, valued): (Vec<OsString>, Vec<OsString>) = args
        .into_iter()
        .map(Into::into)
        .partition(|arg| arg == "--watch");
    if watch_flags.len() > 1 {
        return Err(usage("Pass --watch once.".into()));
    }
    let watch = !watch_flags.is_empty();
    let [game, project, pack, resize, record, fail_at] = flags(
        valued.into_iter(),
        [
            "--game",
            "--project",
            "--pack",
            "--resize",
            "--record",
            "--fail-at",
        ],
        usage,
    )?;
    let game = game.ok_or_else(|| usage("Name a game to play.".into()))?;
    let files = files(project, pack).map_err(usage)?;
    match (game == gallery::NAME, &files) {
        (true, None) => return Err(usage("The gallery needs --project or --pack.".into())),
        (true, Some(Files::Pack(_))) if watch => {
            return Err(usage("A pack is never watched.".into()));
        }
        (true, Some(_)) if fail_at.is_some() => {
            return Err(usage("The gallery does not take --fail-at.".into()));
        }
        (false, Some(_)) => return Err(usage(format!("The game {game:?} has no files."))),
        (false, None) if watch => {
            return Err(usage(format!("The game {game:?} has no files to watch.")));
        }
        _ => {}
    }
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
    Ok(PlayOrder {
        game,
        files,
        watch,
        resize,
        record: record.map(Into::into),
        fail_at,
    })
}

/// `play --game flat`: a window until it is closed. `--resize 500x300` is for the
/// proof, which has nobody to close it. `--record FILE` writes the keys and
/// clicks when the window closes or the game fails; `--fail-at N` links in the
/// proof's failing brick. The gallery also takes `--project DIR`, with `--watch`
/// to show its edits, or `--pack FILE`.
pub fn play(args: impl Iterator<Item = OsString>) -> Result<String, EngineError> {
    retro::play(parse_play(args)?, adapter()?)
}

/// `replay --game walk --file bug.jsonl [--until N] [--frames N,N,... --out DIR]`.
/// As strict as `eng replay`, which will do this for any project from step 15.
pub fn replay(args: impl Iterator<Item = OsString>) -> Result<serde_json::Value, EngineError> {
    let hint = format!(
        "Use replay --game {}|gallery --file <file> [--until N] [--frames N,N,... --out <dir>] [--project <dir> | --pack <file>].",
        retro::names()
    );
    let usage = |problem| EngineError::usage("replay.invalid_args", problem, &hint);
    let [Some(game), Some(file), until, frames, out, project, pack] = flags(
        args,
        [
            "--game",
            "--file",
            "--until",
            "--frames",
            "--out",
            "--project",
            "--pack",
        ],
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
    let files = files(project, pack).map_err(usage)?;
    if files.is_some() && game != gallery::NAME {
        return Err(usage(format!("The game {game:?} has no files.")));
    }
    retro::replay_with_files(
        &game,
        adapter()?,
        &file,
        until,
        frames.as_deref().unwrap_or(&[]),
        out.as_deref(),
        files,
    )
}
