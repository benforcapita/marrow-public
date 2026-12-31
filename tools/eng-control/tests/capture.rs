//! `capture`: plays to each chosen tick and writes what it shows as a PNG.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};

use eng_brick::{GameManifest, LinkedRuntime, link};
use eng_control::capture::{Picture, TakePicture, capture};
use eng_control::recording::Recorded;
use eng_control::{EngineError, ErrorClass, Request, SessionHandle, dispatch_offline, png};
use serde_json::{Value, json};

type Failure = Box<dyn std::error::Error>;

/// A folder of its own for each test, gone when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        Self(std::env::temp_dir().join(format!("marrow-shots-{}-{test}", std::process::id())))
    }

    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries
            .map(|entry| entry.file_name().display().to_string())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn game() -> Result<LinkedRuntime, Failure> {
    let game = GameManifest::parse("game.toml", "[bricks]\n")?;
    Ok(link(&game, &[])?
        .initialize()
        .map_err(|error| format!("{error:?}"))?)
}

/// 3x2 pixels: red, green, blue, white, black, half clear gray.
fn colors() -> Picture {
    let rgba = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
        [0, 0, 0, 255],
        [128, 128, 128, 128],
    ];
    Picture {
        width: 3,
        height: 2,
        rgba: rgba.concat(),
    }
}

fn camera() -> TakePicture {
    Box::new(|| Ok(colors()))
}

fn code<T>(result: Result<T, EngineError>) -> Option<String> {
    result.err().map(|error| error.code)
}

#[test]
fn it_plays_to_each_tick_and_writes_a_file_for_it() -> Result<(), Failure> {
    let folder = Folder::new("ticks");
    let out = folder.0.join("made/for/it");
    let mut runtime = Recorded::new(game()?);
    let shots = capture(&mut runtime, &mut camera(), &[2, 60, 1_234_567], &out)?;
    let path = |name| out.join(name).display().to_string();
    assert_eq!(
        shots,
        json!({ "frames": [
            { "frame": 2, "path": path("frame-000002.png"), "width": 3, "height": 2 },
            { "frame": 60, "path": path("frame-000060.png"), "width": 3, "height": 2 },
            { "frame": 1_234_567, "path": path("frame-1234567.png"), "width": 3, "height": 2 },
        ]})
    );
    assert_eq!(runtime.runtime().tick().0, 1_234_567);
    assert_eq!(
        fs::read(out.join("frame-000060.png"))?,
        png::encode(&colors())
    );
    // The current tick may be the first, and a file that is there is replaced.
    fs::write(out.join("frame-1234567.png"), "old")?;
    capture(&mut runtime, &mut camera(), &[1_234_567], &out)?;
    assert_eq!(
        fs::read(out.join("frame-1234567.png"))?,
        png::encode(&colors())
    );
    Ok(())
}

#[test]
fn frames_that_make_no_sense_are_refused_before_anything_happens() -> Result<(), Failure> {
    let folder = Folder::new("refused");
    let mut runtime = Recorded::new(game()?);
    for _ in 0..4 {
        runtime.step().map_err(|error| format!("{error:?}"))?;
    }
    for frames in [&[][..], &[0], &[5, 5], &[9, 7], &[3], &[3, 9]] {
        let refused = code(capture(&mut runtime, &mut camera(), frames, &folder.0));
        assert_eq!(
            refused.as_deref(),
            Some("capture.invalid_frames"),
            "{frames:?}"
        );
    }
    assert_eq!(runtime.runtime().tick().0, 4);
    assert!(!folder.0.exists());
    Ok(())
}

/// Fails on the calls named in `lost`, and reports each call.
fn failing(lost: &'static [usize], code: &'static str, calls: Sender<usize>) -> TakePicture {
    let mut call = 0;
    Box::new(move || {
        call += 1;
        let _ = calls.send(call);
        if lost.contains(&call) {
            return Err(EngineError::new(
                ErrorClass::Runtime,
                code,
                "gone",
                "restart",
            ));
        }
        Ok(colors())
    })
}

#[test]
fn a_lost_device_gets_a_second_try_and_nothing_else_does() -> Result<(), Failure> {
    let lost = "platform.device_lost";
    for (fails, with, result, calls) in [
        (&[1][..], lost, None, 2),
        (&[1, 2], lost, Some(lost), 2),
        (&[1], "platform.no_picture", Some("platform.no_picture"), 1),
    ] {
        let folder = Folder::new("lost");
        let (sender, receiver) = channel();
        let mut camera = failing(fails, with, sender);
        let shot = capture(&mut Recorded::new(game()?), &mut camera, &[3], &folder.0);
        assert_eq!(code(shot).as_deref(), result);
        assert_eq!(receiver.try_iter().count(), calls);
        assert_eq!(folder.files().len(), usize::from(result.is_none()));
    }
    Ok(())
}

fn session(take: TakePicture) -> Result<SessionHandle, Failure> {
    Ok(SessionHandle::start_with_pictures(
        Recorded::new(game()?),
        take,
    ))
}

fn ask(frames: &Value, folder: &Folder) -> Request {
    Request::new(
        "capture",
        json!({ "frames": frames, "out": folder.0.display().to_string() }),
    )
}

#[test]
fn a_paused_session_captures_from_where_it_is_and_stays_paused() -> Result<(), Failure> {
    let folder = Folder::new("paused");
    let session = session(camera())?;
    session.dispatch(&Request::new("step", json!({ "frames": 5 })))?;
    let shots = session.dispatch(&ask(&json!([5, 8]), &folder))?;
    assert_eq!(shots["frames"][1]["frame"], 8);
    let status = session.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(
        (&status["state"], &status["tick"]),
        (&json!("paused"), &json!(8))
    );
    // 10,000 ticks ahead is the most that one call may play.
    let far = session.dispatch(&ask(&json!([9, 10_009]), &folder));
    assert_eq!(code(far).as_deref(), Some("capture.invalid_frames"));
    session.dispatch(&ask(&json!([10_008]), &folder))?;
    session.dispatch(&Request::new("resume", json!({})))?;
    let running = session.dispatch(&ask(&json!([99_999]), &folder));
    assert_eq!(code(running).as_deref(), Some("session.invalid_state"));
    Ok(())
}

#[test]
fn a_file_that_cannot_be_written_is_named_and_the_session_goes_on() -> Result<(), Failure> {
    let folder = Folder::new("blocked");
    // A folder stands where the second file should go.
    fs::create_dir_all(folder.0.join("frame-000004.png/inside"))?;
    let session = session(camera())?;
    let failed = session
        .dispatch(&ask(&json!([2, 4, 6]), &folder))
        .err()
        .ok_or("it was written")?;
    assert_eq!(failed.code, "io.failed");
    assert!(failed.message.contains("frame 4"), "{}", failed.message);
    assert_eq!(folder.files(), ["frame-000002.png", "frame-000004.png"]);
    let step = session.dispatch(&Request::new("step", json!({})))?;
    assert_eq!(step["tick"], 5);
    // Nor can a file stand where the folder should be.
    let blocked = Folder(folder.0.join("frame-000002.png/shots"));
    let failed = session.dispatch(&ask(&json!([7]), &blocked));
    assert_eq!(code(failed).as_deref(), Some("io.failed"));
    let status = session.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(
        (&status["tick"], &status["failed"]),
        (&json!(5), &json!(false))
    );
    Ok(())
}

#[test]
fn arguments_are_checked_and_a_host_without_pictures_says_so() -> Result<(), Failure> {
    let folder = Folder::new("arguments");
    let out = folder.0.display().to_string();
    let live = session(camera())?;
    let blind = SessionHandle::start(Recorded::new(game()?));
    let cases = [
        (json!({ "out": out }), "capture.invalid_args"),
        (json!({ "frames": [2] }), "capture.invalid_args"),
        (json!({ "frames": [2], "out": "" }), "capture.invalid_args"),
        (json!({ "frames": [2], "out": 7 }), "capture.invalid_args"),
        (
            json!({ "frames": [2], "out": out, "size": 3 }),
            "capture.invalid_args",
        ),
        (json!([2]), "capture.invalid_args"),
        (json!({ "frames": 2, "out": out }), "capture.invalid_frames"),
        (
            json!({ "frames": ["2"], "out": out }),
            "capture.invalid_frames",
        ),
        (
            json!({ "frames": [2.5], "out": out }),
            "capture.invalid_frames",
        ),
        (
            json!({ "frames": [-2], "out": out }),
            "capture.invalid_frames",
        ),
    ];
    for (params, expected) in cases {
        let request = Request::new("capture", params.clone());
        for refused in [
            live.dispatch(&request),
            blind.dispatch(&request),
            dispatch_offline(&request),
        ] {
            assert_eq!(code(refused).as_deref(), Some(expected), "{params}");
        }
    }
    let good = ask(&json!([2]), &folder);
    for refused in [blind.dispatch(&good), dispatch_offline(&good)] {
        assert_eq!(code(refused).as_deref(), Some("capture.no_renderer"));
    }
    assert!(!folder.0.exists());
    Ok(())
}

/// The parts of a PNG: name and data. Fails on a broken length or checksum.
fn chunks(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Failure> {
    let mut rest = bytes
        .strip_prefix(b"\x89PNG\r\n\x1a\n")
        .ok_or("no signature")?;
    let mut chunks = Vec::new();
    while !rest.is_empty() {
        let (length, after) = rest.split_first_chunk::<4>().ok_or("cut length")?;
        let length = u32::from_be_bytes(*length) as usize;
        let name = String::from_utf8(after.get(..4).ok_or("cut name")?.to_vec())?;
        chunks.push((name, after.get(4..4 + length).ok_or("cut data")?.to_vec()));
        rest = after.get(length + 8..).ok_or("cut checksum")?;
    }
    Ok(chunks)
}

/// checks/decode_png.py decodes a whole file with zlib; this pins the layout.
#[test]
fn a_png_has_its_parts_and_blocks_no_longer_than_allowed() -> Result<(), Failure> {
    let parts = chunks(&png::encode(&colors()))?;
    let names: Vec<_> = parts.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["IHDR", "sRGB", "IDAT", "IEND"]);
    assert_eq!(parts[0].1, [0, 0, 0, 3, 0, 0, 0, 2, 8, 2, 0, 0, 0]);
    let rows = [
        [0, 255, 0, 0, 0, 255, 0, 0, 0, 255],
        [0, 255, 255, 255, 0, 0, 0, 128, 128, 128],
    ];
    let data = &parts[2].1;
    // Header, one last stored block of 20 bytes, its complement, the bytes.
    assert_eq!(data[..7], [0x78, 0x01, 1, 20, 0, 235, 255]);
    assert_eq!(data[7..27], rows.concat());
    let wide = Picture {
        width: 200,
        height: 200,
        rgba: vec![9; 200 * 200 * 4],
    };
    let data = &chunks(&png::encode(&wide))?[2].1;
    // 120,200 bytes need two blocks, and only the second one is the last.
    assert_eq!(data[2..5], [0, 255, 255]);
    assert_eq!(data[2 + 5 + 65_535], 1);
    assert_eq!(data.len(), 2 + 2 * 5 + 120_200 + 4);
    Ok(())
}

#[test]
fn a_host_that_returns_too_few_bytes_gets_no_file() -> Result<(), Failure> {
    let folder = Folder::new("short");
    let mut camera: TakePicture = Box::new(|| {
        Ok(Picture {
            rgba: vec![0; 20],
            ..colors()
        })
    });
    let shot = capture(&mut Recorded::new(game()?), &mut camera, &[2], &folder.0);
    assert_eq!(code(shot).as_deref(), Some("platform.no_picture"));
    assert_eq!(folder.files(), [""; 0]);
    Ok(())
}

#[test]
fn the_schema_names_what_capture_needs() {
    let schema = eng_control::command_input_schema("capture");
    assert_eq!(schema["required"], json!(["frames", "out"]));
    assert_eq!(schema["properties"]["frames"]["items"]["minimum"], 1);
}

#[test]
fn whatever_stops_a_capture_names_its_frame() -> Result<(), Failure> {
    let folder = Folder::new("named");
    let (sender, _calls) = channel();
    let mut camera = failing(&[2], "platform.no_picture", sender);
    let failed = capture(
        &mut Recorded::new(game()?),
        &mut camera,
        &[2, 60, 120],
        &folder.0,
    );
    let failed = failed.err().ok_or("it went on")?;
    assert_eq!(
        (failed.code.as_str(), failed.hint.as_str()),
        ("platform.no_picture", "restart")
    );
    assert!(failed.message.contains("frame 60"), "{}", failed.message);
    assert_eq!(folder.files(), ["frame-000002.png"]);
    Ok(())
}

#[test]
fn a_folder_without_a_name_is_refused_by_the_rust_api_too() -> Result<(), Failure> {
    let mut runtime = Recorded::new(game()?);
    let shot = capture(&mut runtime, &mut camera(), &[2], "".as_ref());
    assert_eq!(code(shot).as_deref(), Some("capture.invalid_args"));
    assert_eq!(runtime.runtime().tick().0, 0);
    Ok(())
}

/// The result names each file in JSON, which cannot hold such a name.
#[cfg(unix)]
#[test]
fn a_folder_that_is_not_utf8_is_refused_before_anything_happens() -> Result<(), Failure> {
    use std::os::unix::ffi::OsStrExt;
    let mut runtime = Recorded::new(game()?);
    let out = std::path::Path::new(std::ffi::OsStr::from_bytes(b"shots-\xff"));
    let shot = capture(&mut runtime, &mut camera(), &[2], out);
    assert_eq!(code(shot).as_deref(), Some("capture.invalid_args"));
    assert_eq!(runtime.runtime().tick().0, 0);
    assert!(!out.exists());
    Ok(())
}

#[test]
fn frame_zero_is_named_as_too_early_not_as_past() -> Result<(), Failure> {
    let refused = capture(
        &mut Recorded::new(game()?),
        &mut camera(),
        &[0],
        "never".as_ref(),
    );
    let refused = refused.err().ok_or("captured tick 0")?;
    assert_eq!(refused.code, "capture.invalid_frames");
    assert_eq!(
        refused.message,
        "Frame 0 has no picture. The first one is usually at tick 1."
    );
    Ok(())
}
