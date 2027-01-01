//! `capture`: plays a game to chosen ticks and writes what it shows. Whoever
//! linked the game supplies the pictures, so nothing here knows of a GPU.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::recording::Recorded;
use serde_json::{Value, json};

use crate::dispatch::{expect_object, reject_unknown_keys, required_str};
use crate::error::{EngineError, ErrorClass};
use crate::png;

const HINT: &str = "Pass { \"frames\": [rising tick numbers from 1], \"out\": \"folder\" }.";

/// What the latest drawn tick shows: RGBA8, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Returns the picture of the latest draw.
pub type TakePicture = Box<dyn FnMut() -> Result<Picture, EngineError> + Send>;

/// The checked arguments of one `capture`.
pub(crate) struct Order {
    pub frames: Vec<u64>,
    pub out: PathBuf,
}

impl Order {
    pub fn parse(params: &Value) -> Result<Self, EngineError> {
        const CODE: &str = "capture.invalid_args";
        let obj = expect_object(params, CODE, HINT)?;
        reject_unknown_keys(obj, &["frames", "out"], CODE, HINT)?;
        let out = required_str(obj, "out", CODE, HINT)?;
        if out.is_empty() {
            return Err(no_folder());
        }
        let frames = obj
            .get("frames")
            .ok_or_else(|| EngineError::usage(CODE, "`frames` is missing.", HINT))?;
        let frames = frames
            .as_array()
            .and_then(|frames| frames.iter().map(Value::as_u64).collect())
            .ok_or_else(|| invalid_frames("`frames` must be a list of tick numbers."))?;
        Ok(Self {
            frames,
            out: out.into(),
        })
    }
}

fn no_folder() -> EngineError {
    EngineError::usage(
        "capture.invalid_args",
        "The folder in `out` has no name, or one that is not UTF-8.",
        HINT,
    )
}

fn invalid_frames(problem: impl Into<String>) -> EngineError {
    EngineError::usage("capture.invalid_frames", problem, HINT)
}

pub(crate) fn no_renderer() -> EngineError {
    EngineError::project(
        "capture.no_renderer",
        "This host has no renderer, so there is nothing to capture.",
        "Link the game in Rust and pass a way to take pictures to SessionHandle::start_with_pictures. `eng` links the bricks of a project from step 15.",
    )
}

/// Checks that the frames rise and lie ahead of `tick`, at most `limit` ticks.
fn check_frames(frames: &[u64], tick: u64, limit: Option<u64>) -> Result<(), EngineError> {
    let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
        return Err(invalid_frames("`frames` is empty."));
    };
    if *first == 0 {
        return Err(invalid_frames(
            "Frame 0 has no picture. The first one is usually at tick 1.",
        ));
    }
    if *first < tick {
        return Err(invalid_frames(format!(
            "Frame {first} is already past; the game is at tick {tick}."
        )));
    }
    if !frames.is_sorted_by(|a, b| a < b) {
        return Err(invalid_frames(
            "Each frame must come after the one before it.",
        ));
    }
    match limit {
        Some(limit) if last - tick > limit => Err(invalid_frames(format!(
            "Frame {last} is more than {limit} ticks away; capture in several calls."
        ))),
        _ => Ok(()),
    }
}

/// Plays to each frame, draws it and writes `frame-NNNNNN.png` into `out`. The
/// files written before a failure stay.
pub fn capture(
    runtime: &mut Recorded,
    take: &mut TakePicture,
    frames: &[u64],
    out: &Path,
) -> Result<Value, EngineError> {
    capture_within(runtime, take, frames, out, None)
}

pub(crate) fn capture_within(
    runtime: &mut Recorded,
    take: &mut TakePicture,
    frames: &[u64],
    out: &Path,
    limit: Option<u64>,
) -> Result<Value, EngineError> {
    // The result names the files in JSON, which holds only UTF-8.
    if out.to_str().is_none_or(str::is_empty) {
        return Err(no_folder());
    }
    check_frames(frames, runtime.runtime().tick().0, limit)?;
    fs::create_dir_all(out).map_err(|error| cannot_write(frames[0], out, &error))?;
    let mut shots = Vec::with_capacity(frames.len());
    for &frame in frames {
        let ahead = frame - runtime.runtime().tick().0;
        let picture = (0..ahead)
            .try_for_each(|_| runtime.step())
            .and_then(|()| shoot(runtime, take))
            .map_err(|mut error| {
                error.message = format!("Capturing frame {frame} failed. {}", error.message);
                error
            })?;
        let path = out.join(format!("frame-{frame:06}.png"));
        write_atomic(&path, &png::encode(&picture))
            .map_err(|error| cannot_write(frame, &path, &error))?;
        shots.push(json!({
            "frame": frame,
            "path": path.display().to_string(),
            "width": picture.width,
            "height": picture.height,
        }));
    }
    Ok(json!({ "frames": shots }))
}

/// Drawing a tick again changes nothing, so a lost device gets a second try.
pub(crate) fn shoot(
    runtime: &mut Recorded,
    take: &mut TakePicture,
) -> Result<Picture, EngineError> {
    runtime.draw()?;
    let picture = match take() {
        Err(error) if error.code == "platform.device_lost" => {
            runtime.draw()?;
            take()
        }
        taken => taken,
    }?;
    let Picture {
        width,
        height,
        rgba,
    } = &picture;
    if rgba.len() as u64 != u64::from(*width) * u64::from(*height) * 4 || rgba.is_empty() {
        return Err(EngineError::new(
            ErrorClass::Runtime,
            "platform.no_picture",
            format!(
                "The host returned {} bytes for a picture of {width}x{height}.",
                rgba.len()
            ),
            "Return four bytes for each pixel from the function that takes pictures.",
        ));
    }
    Ok(picture)
}

/// A reader never sees half a file: it is moved into place when it is whole.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let written = fs::File::create_new(&part)?.write_all(bytes);
    written
        .and_then(|()| fs::rename(&part, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })
}

pub(crate) fn cannot_write(frame: u64, path: &Path, error: &std::io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("The picture of frame {frame} could not be written: {error}"),
        "Pass a folder in `out` that can be created and written to.",
    )
    .with_file(path.display().to_string())
}
