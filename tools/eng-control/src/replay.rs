//! `replay`: a recording played again, without a window, a keyboard or a
//! clock. The file is read and checked whole before anything runs. A different
//! end is a result and not an error, because a fixed bug should end
//! differently.

use std::collections::VecDeque;
use std::fs;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use eng_assets::Pack;
use eng_brick::LinkedRuntime;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::assets::read_pack;
use crate::capture::{self, TakePicture, no_renderer};
use crate::codec;
use crate::dispatch::{expect_object, reject_unknown_keys, required_str};
use crate::error::EngineError;
use crate::png;
use crate::recording::{Pending, Publication, Recorded, fingerprint};

const HINT: &str =
    "Pass { \"file\": \"path\", \"until\"?: tick, \"frames\"?: [ticks], \"out\"?: \"folder\" }.";

pub(crate) fn no_game() -> EngineError {
    EngineError::project(
        "replay.no_game",
        "This host has no game linked in, so there is nothing to replay in.",
        "Run `replay` in a live session, or link the game in Rust. `eng` links the bricks of a project from step 15.",
    )
}

/// The checked arguments of one `replay`.
pub struct Order {
    file: PathBuf,
    until: Option<u64>,
    frames: Vec<u64>,
    out: Option<PathBuf>,
}

impl Order {
    pub fn parse(params: &Value) -> Result<Self, EngineError> {
        const CODE: &str = "replay.invalid_args";
        let obj = expect_object(params, CODE, HINT)?;
        reject_unknown_keys(obj, &["file", "until", "frames", "out"], CODE, HINT)?;
        let file = required_str(obj, "file", CODE, HINT)?;
        fn invalid(problem: impl Into<String>) -> EngineError {
            EngineError::usage(CODE, problem, HINT)
        }
        let until = match obj.get("until") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .ok_or_else(|| invalid("`until` must be a tick number."))?,
            ),
        };
        let frames: Option<Vec<u64>> = match obj.get("frames") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_array()
                    .and_then(|frames| frames.iter().map(Value::as_u64).collect())
                    .ok_or_else(|| invalid("`frames` must be a list of tick numbers."))?,
            ),
        };
        let out = match obj.get("out") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_str()
                    .ok_or_else(|| invalid("`out` must be a folder path."))?,
            ),
        };
        match (&frames, &out) {
            (Some(_), None) => return Err(invalid("`frames` needs `out`.")),
            (None, Some(_)) => return Err(invalid("`out` needs `frames`.")),
            _ => {}
        }
        if let Some(frames) = &frames {
            if frames.is_empty() || frames[0] == 0 || !frames.is_sorted_by(|a, b| a < b) {
                return Err(invalid("`frames` must rise from tick 1."));
            }
            if let (Some(last), Some(until)) = (frames.last(), until)
                && *last > until
            {
                return Err(invalid(format!(
                    "Frame {last} is after `until` ({until}); it would never be drawn."
                )));
            }
        }
        Ok(Self {
            file: file.into(),
            until,
            frames: frames.unwrap_or_default(),
            out: out.map(PathBuf::from),
        })
    }
}

struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(fields)).map(Object)
            }
        }

        input.deserialize_map(Fields(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    recording: u64,
    #[serde(default, deserialize_with = "present")]
    start: Option<String>,
    #[serde(default, deserialize_with = "present")]
    assets: Option<Vec<Object<Publication>>>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

impl Publication {
    pub(crate) fn read(&self, recording: &Path) -> Result<Pack, EngineError> {
        let path = recording
            .with_added_extension("assets")
            .join(format!("{}.pack", self.digest));
        let missing = |problem: String| {
            EngineError::project(
                "replay.missing_revision",
                format!("Cannot read revision {}: {problem}", self.digest),
                "Restore the original .assets folder beside the recording.",
            )
            .with_file(path.display().to_string())
        };
        let bytes = read_pack(&path).map_err(|cause| missing(cause.message))?;
        if crate::sha256::hex_digest(&bytes) != self.digest {
            return Err(missing("The pack digest differs.".into()));
        }
        Pack::open(bytes)
            .map_err(|cause| broken(&recording.display().to_string(), 1, cause.message))
    }
}

impl Recorded {
    pub fn pinned(host: Box<dyn crate::GameHost>, recording: &Path) -> Result<Self, EngineError> {
        Self::pinned_or(host, recording, || {
            Err(broken(
                &recording.display().to_string(),
                1,
                "This recording has no assets. Supply a project or pack.",
            ))
        })
    }

    pub fn pinned_or(
        host: Box<dyn crate::GameHost>,
        recording: &Path,
        fallback: impl FnOnce() -> Result<Box<dyn eng_assets::Source>, EngineError>,
    ) -> Result<Self, EngineError> {
        let parsed = parse_file(recording)?;
        match parsed.assets.as_ref().and_then(|entries| entries.front()) {
            Some(first) => Self::hosted(host, Box::new(first.read(recording)?)),
            None => Self::hosted(host, fallback()?),
        }
    }
}

/// A whole recording, checked. Nothing has run yet.
struct Parsed {
    assets: Option<VecDeque<Publication>>,
    start: Option<String>,
    spans: Vec<Pending>,
    end: u64,
    state: Option<String>,
    failed: Option<String>,
}

/// A broken line stops everything before anything runs, and names where.
pub(crate) fn broken(file: &str, line: usize, problem: impl Into<String>) -> EngineError {
    EngineError::usage(
        "replay.invalid_file",
        format!("{file}:{line}: {}", problem.into()),
        "Fix the recording, or write it again with `record`.",
    )
    .with_file(file)
    .with_line(u32::try_from(line).unwrap_or(u32::MAX))
}

fn object_at(
    file: &str,
    line: usize,
    text: &str,
) -> Result<serde_json::Map<String, Value>, EngineError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| broken(file, line, format!("not one JSON object: {error}")))?;
    match value {
        Value::Object(object) => Ok(object),
        _ => Err(broken(file, line, "not one JSON object.")),
    }
}

fn keys_fit(
    file: &str,
    line: usize,
    object: &serde_json::Map<String, Value>,
    keys: &[&str],
) -> Result<(), EngineError> {
    for key in object.keys() {
        if !keys.contains(&key.as_str()) {
            return Err(broken(file, line, format!("unknown field {key:?}.")));
        }
    }
    Ok(())
}

fn tick_at(
    file: &str,
    line: usize,
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<u64, EngineError> {
    object
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| broken(file, line, format!("{key:?} must be a tick number.")))
}

fn parse_file(path: &Path) -> Result<Parsed, EngineError> {
    let text = fs::read_to_string(path).map_err(|error| cannot_read(path, &error))?;
    let shown = path.display().to_string();
    let file = shown.as_str();
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Err(broken(file, 1, "the file is empty."));
    }
    if lines.len() < 2 {
        return Err(broken(file, 1, "the file has no last line with `end`."));
    }
    let Object(Header {
        recording,
        start,
        assets,
    }) = serde_json::from_str(lines[0]).map_err(|cause| broken(file, 1, cause.to_string()))?;
    let assets: Option<VecDeque<_>> =
        assets.map(|entries| entries.into_iter().map(|Object(entry)| entry).collect());
    if recording != 1 {
        return Err(broken(file, 1, "`recording` must be 1."));
    }
    let last = lines.len();
    let end_line = object_at(file, last, lines[last - 1])?;
    keys_fit(file, last, &end_line, &["end", "state", "failed"])?;
    let end = tick_at(file, last, &end_line, "end")?;
    if let Some(entries) = &assets {
        if entries.front().map(|p| p.from) != Some(0) {
            return Err(broken(file, 1, "Revisions must start at tick 0."));
        }
        let mut previous: Option<&Publication> = None;
        for entry in entries {
            if entry.digest.len() != 64
                || !entry
                    .digest
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Err(broken(file, 1, "Expected a lowercase SHA-256 digest."));
            }
            if entry.from > end
                || previous
                    .is_some_and(|last| last.from >= entry.from || last.digest == entry.digest)
            {
                return Err(broken(
                    file,
                    1,
                    "Revisions must change at increasing ticks through `end`.",
                ));
            }
            previous = Some(entry);
        }
    }
    let string = |key: &str| -> Result<Option<String>, EngineError> {
        match end_line.get(key) {
            None => Ok(None),
            Some(Value::String(it)) => Ok(Some(it.clone())),
            _ => Err(broken(file, last, format!("{key:?} must be a text."))),
        }
    };
    let state = string("state")?;
    let failed = string("failed")?;
    if state.is_some() && failed.is_some() {
        return Err(broken(
            file,
            last,
            "`state` and `failed` cannot both be there.",
        ));
    }
    let mut spans = Vec::new();
    let mut reached = 0;
    for (index, text) in lines[1..last - 1].iter().enumerate() {
        let line = index + 2;
        let object = object_at(file, line, text)?;
        keys_fit(file, line, &object, &["from", "to", "calls"])?;
        let from = tick_at(file, line, &object, "from")?;
        let to = tick_at(file, line, &object, "to")?;
        if from == 0 {
            return Err(broken(file, line, "`from` must be at least 1."));
        }
        if from > to {
            return Err(broken(file, line, "`from` is after `to`."));
        }
        if from <= reached {
            return Err(broken(file, line, "the ticks overlap the line before."));
        }
        if to > end {
            return Err(broken(file, line, "`to` is after `end`."));
        }
        reached = to;
        let calls = object
            .get("calls")
            .and_then(Value::as_array)
            .filter(|calls| !calls.is_empty())
            .ok_or_else(|| broken(file, line, "`calls` must be a non-empty list."))?;
        let mut checked = Vec::with_capacity(calls.len());
        for call in calls {
            let object = call
                .as_object()
                .ok_or_else(|| broken(file, line, "a call is not one JSON object."))?;
            keys_fit(file, line, object, &["control", "params"])?;
            let control = object
                .get("control")
                .and_then(Value::as_str)
                .filter(|control| !control.is_empty())
                .ok_or_else(|| broken(file, line, "`control` must be a control address."))?;
            let params = object
                .get("params")
                .and_then(Value::as_object)
                .ok_or_else(|| broken(file, line, "`params` must be an object."))?;
            checked.push((control.to_owned(), Value::Object(params.clone())));
        }
        spans.push(Pending {
            from,
            to,
            calls: checked,
        });
    }
    Ok(Parsed {
        assets,
        start,
        spans,
        end,
        state,
        failed,
    })
}

fn cannot_read(file: &Path, error: &std::io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("The recording could not be read: {error}"),
        "Pass the path of a recording written by `record`.",
    )
    .with_file(file.display().to_string())
}

/// Writes the picture of the reached tick into `out`, as `capture` does.
fn shoot_frame(
    game: &mut Recorded,
    take: &mut TakePicture,
    frame: u64,
    out: &Path,
) -> Result<Value, EngineError> {
    let picture = capture::shoot(game, take)?;
    let path = out.join(format!("frame-{frame:06}.png"));
    capture::write_atomic(&path, &png::encode(&picture))
        .map_err(|error| capture::cannot_write(frame, &path, &error))?;
    Ok(json!({
        "frame": frame,
        "path": path.display().to_string(),
        "width": picture.width,
        "height": picture.height,
    }))
}

fn finished(tick: u64, same_end: Value, shots: &[Value]) -> Value {
    let mut result = json!({ "tick": tick, "same_end": same_end });
    if !shots.is_empty() {
        result["frames"] = json!(shots);
    }
    result
}

/// Plays the recording in `order.file` on `game`, which must be at tick 0 with
/// nothing queued. `stop` is asked before each tick; when it says yes, the
/// replay stops there with `same_end` null and the rest of the calls waiting.
pub fn replay(
    game: &mut Recorded,
    take: Option<&mut TakePicture>,
    order: &Order,
    mut stop: impl FnMut() -> bool,
) -> Result<Value, EngineError> {
    let mut parsed = parse_file(&order.file)?;
    let live = game.runtime();
    if live.tick().0 != 0 || live.controls().pending_count() != 0 || game.replay_pending() {
        return Err(EngineError::session_state(
            "replay.already_started",
            "The game already ran or has calls queued.",
            "Replay onto a fresh game at tick 0.",
        ));
    }
    let target = order.until.unwrap_or(parsed.end);
    if target > parsed.end {
        return Err(EngineError::usage(
            "replay.invalid_args",
            format!(
                "`until` ({target}) is after the end of the recording ({}).",
                parsed.end
            ),
            HINT,
        ));
    }
    if let Some(last) = order.frames.last()
        && *last > target
    {
        return Err(EngineError::usage(
            "replay.invalid_args",
            format!("Frame {last} is after the replay stops ({target})."),
            HINT,
        ));
    }
    // `frames` and `out` go together, and a frame needs a way to take it.
    let mut camera = match &order.out {
        Some(out) => {
            fs::create_dir_all(out).map_err(|error| {
                EngineError::io(
                    "io.failed",
                    format!("The folder for the frames could not be created: {error}"),
                    "Pass a folder in `out` that can be created and written to.",
                )
                .with_file(out.display().to_string())
            })?;
            Some((out.clone(), take.ok_or_else(no_renderer)?))
        }
        None => None,
    };
    let check = |live: &LinkedRuntime| {
        let file = order.file.display().to_string();
        let descriptors = live.controls().describe();
        for (index, span) in parsed.spans.iter().enumerate() {
            let line = index + 2;
            for (control, params) in &span.calls {
                let descriptor = descriptors
                    .iter()
                    .find(|d| d.address == *control)
                    .ok_or_else(|| {
                        broken(&file, line, format!("the game has no control {control:?}."))
                    })?;
                codec::decode_args(&descriptor.params, params, |bits| {
                    live.entity_from_bits(bits)
                })
                .map_err(|error| broken(&file, line, error.message))?;
            }
        }
        if let Some(start) = &parsed.start
            && fingerprint(&live.inspect()?) != *start
        {
            return Err(EngineError::project(
                "replay.different_start",
                "The game does not start as the recording did.",
                "To play it anyway, remove `start` from the first line.",
            ));
        }
        Ok(())
    };
    match parsed.assets.take() {
        Some(assets) => game.rebuild_replay(&order.file, assets, check)?,
        None => check(live)?,
    }
    game.queue_replay(parsed.spans);
    let mut shots = Vec::new();
    let failure = loop {
        let tick = game.runtime().tick().0;
        let draw = if order.frames.contains(&tick)
            && let Some((out, take)) = camera.as_mut()
        {
            shoot_frame(game, take, tick, out).map(|shot| shots.push(shot))
        } else if tick == parsed.end && parsed.failed.is_some() {
            game.draw()
        } else {
            Ok(())
        };
        if let Err(error) = draw {
            break Some((tick, error));
        }
        if tick >= target {
            break None;
        }
        if stop() {
            return Ok(finished(tick, Value::Null, &shots));
        }
        if let Err(error) = game.step() {
            break Some((tick + 1, error));
        }
    };
    if let Some((tick, error)) = failure {
        if tick == parsed.end
            && game.runtime().is_failed()
            && parsed.failed.as_deref() == Some(error.code.as_str())
        {
            let mut result = finished(tick, json!(true), &shots);
            result["failed"] = json!(error.code);
            return Ok(result);
        }
        game.cancel_replay();
        return Err(error);
    }
    let same_end = match (target == parsed.end, &parsed.state, &parsed.failed) {
        (false, _, _) => Value::Null,
        (_, Some(state), None) => json!(fingerprint(&game.runtime().inspect()?) == *state),
        (_, None, Some(_)) => json!(false),
        (_, None, None) => Value::Null,
        (_, Some(_), Some(_)) => unreachable!("the parser refuses both"),
    };
    Ok(finished(target, same_end, &shots))
}
