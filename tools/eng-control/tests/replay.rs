//! `replay`: a recording played again, without a window, a keyboard or a clock.
//! The brick is the same as in `recording.rs`: one control, `push`.

use std::fs;
use std::path::Path;

use eng_brick::{GameManifest, NativeBrick, link, publish};
use eng_control::recording::Recorded;
use eng_control::replay::{Order, replay};
use eng_core::{EntitySnapshot, SystemError, Tick};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

publish!(Push { amount: i64 });

const BRICK: &str = r#"
name = "mover"
version = "0.1.0"
provides = ["motion"]

[capabilities.motion]
events = ["Push"]
controls = ["push"]

[events.Push]
fields = { amount = "i64" }

[controls.push]
effect = "write"
event = "Push"
params = { amount = "i64" }
"#;

struct Accumulator {
    x: i64,
}

/// The game, ready to play a recording. When `fail_at` is a tick, the entity
/// fails in it.
fn game(fail_at: Option<u64>) -> Result<Recorded, Box<dyn std::error::Error>> {
    let brick = NativeBrick::new("mover.toml", BRICK, |_| Ok(()))?
        .exports::<Push>()
        .writes::<Push>("push");
    let manifest = GameManifest::parse("game.toml", "[bricks.mover]\nversion = \"0.1.0\"\n")?;
    let mut linked = link(&manifest, &[brick])?;
    linked.entity("box", |kind| {
        kind.at_start(Accumulator { x: 0 })
            .inspect_with(|acc| {
                [("x".into(), eng_core::InspectValue::I64(acc.x))]
                    .into_iter()
                    .collect()
            })
            .on::<Push>(move |acc, push, me| {
                acc.x += push.amount;
                if fail_at == Some(me.tick().0) {
                    return Err(SystemError::new(
                        "test.planned_failure",
                        "the test asked for this",
                        "Do not fix it.",
                    ));
                }
                Ok(())
            });
    });
    Ok(Recorded::new(linked.initialize()?))
}

fn push(game: &mut Recorded, tick: u64, amount: i64) -> Result<(), eng_control::EngineError> {
    game.call("cap:motion/push", Tick(tick), &json!({ "amount": amount }))
}

/// The same game, but its `draw` fails every time.
fn game_failing_draw() -> Result<Recorded, Box<dyn std::error::Error>> {
    const BRICK_FAILING_DRAW: &str = r#"
name = "mover"
version = "0.1.0"
provides = ["motion"]

[capabilities.motion]
events = ["Push"]
controls = ["push"]

[events.Push]
fields = { amount = "i64" }

[controls.push]
effect = "write"
event = "Push"
params = { amount = "i64" }

[systems.crash]
phase = "draw"
"#;
    let brick = NativeBrick::new(
        "mover.toml",
        BRICK_FAILING_DRAW,
        |brick: &mut eng_core::Brick| {
            brick.draw("crash", move |_now: Tick| {
                Err(SystemError::new(
                    "test.planned_draw_failure",
                    "the test asked for this",
                    "Do not fix it.",
                ))
            });
            Ok(())
        },
    )?
    .exports::<Push>()
    .writes::<Push>("push");
    let manifest = GameManifest::parse("game.toml", "[bricks.mover]\nversion = \"0.1.0\"\n")?;
    let mut linked = link(&manifest, &[brick])?;
    linked.entity("box", |kind| {
        kind.at_start(Accumulator { x: 0 })
            .inspect_with(|acc| {
                [("x".into(), eng_core::InspectValue::I64(acc.x))]
                    .into_iter()
                    .collect()
            })
            .on::<Push>(move |acc, push, _me| {
                acc.x += push.amount;
                Ok(())
            });
    });
    Ok(Recorded::new(linked.initialize()?))
}

/// A file with this text, named for the test. Tests run at once, so every
/// caller passes its own `name`, unique inside the test binary.
fn file(name: &str, text: &str) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("marrow-replay-{name}-{}", std::process::id()));
    fs::write(&path, text)?;
    Ok(path)
}

/// The standard recording: pushes of 2 in ticks 3, 4 and 5 and of 7 in tick 5,
/// ended at tick 8. Also the entities of every tick, noted while recording.
/// The recording's file, and the entities of every tick noted while recording.
type Noted = (std::path::PathBuf, Vec<Vec<EntitySnapshot>>);

fn recorded(name: &str) -> Result<Noted, Box<dyn std::error::Error>> {
    let mut original = game(None)?;
    push(&mut original, 3, 2)?;
    push(&mut original, 4, 2)?;
    push(&mut original, 5, 2)?;
    push(&mut original, 5, 7)?;
    let mut noted = vec![original.runtime().inspect()?];
    while original.runtime().tick().0 < 8 {
        original.step()?;
        noted.push(original.runtime().inspect()?);
    }
    let path = file(name, "")?;
    original.record(&path)?;
    Ok((path, noted))
}

fn run(game: &mut Recorded, file: &Path) -> Result<Value, eng_control::EngineError> {
    let order = Order::parse(&json!({ "file": file.display().to_string() }))?;
    replay(game, None, &order, || false)
}

fn check_step_limit(limit: u64) -> impl FnMut() -> bool {
    let mut steps = 0;
    move || {
        assert!(steps < limit, "replay tried to step past tick {limit}");
        steps += 1;
        false
    }
}

#[test]
fn a_replay_ends_the_same() -> TestResult {
    let (path, noted) = recorded("same")?;
    let mut played = game(None)?;
    let result = run(&mut played, &path)?;
    assert_eq!(result["tick"], json!(8));
    assert_eq!(result["same_end"], json!(true));
    assert_eq!(played.runtime().inspect()?, noted[8]);
    // Every tick matches what was noted while recording.
    for tick in 0..=8u64 {
        let mut fresh = game(None)?;
        let order = Order::parse(&json!({ "file": path.display().to_string(), "until": tick }))?;
        replay(&mut fresh, None, &order, check_step_limit(tick))?;
        assert_eq!(fresh.runtime().tick(), Tick(tick));
        assert_eq!(
            fresh.runtime().inspect()?,
            noted[tick as usize],
            "tick {tick}"
        );
    }
    let _ = fs::remove_file(&path);
    Ok(())
}

#[test]
fn recording_a_replay_gives_the_same_bytes() -> TestResult {
    let (path, _) = recorded("bytes")?;
    let mut played = game(None)?;
    run(&mut played, &path)?;
    let again = file("again", "")?;
    played.record(&again)?;
    assert_eq!(fs::read(&path)?, fs::read(&again)?);
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&again);
    Ok(())
}

#[test]
fn a_different_end_is_a_result() -> TestResult {
    let (path, _) = recorded("different-source")?;
    let mut text = fs::read_to_string(&path)?;
    // Another fingerprint at the end: the same calls, another end state.
    let last = text.lines().last().ok_or("no lines")?;
    let mut end: Value = serde_json::from_str(last)?;
    end["state"] = json!("0".repeat(64));
    text = text.replacen(last, &end.to_string(), 1);
    let broken = file("different", &text)?;
    let mut played = game(None)?;
    let result = run(&mut played, &broken)?;
    assert_eq!(result["tick"], json!(8));
    assert_eq!(result["same_end"], json!(false));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&broken);
    Ok(())
}

#[test]
fn a_file_written_by_hand_plays() -> TestResult {
    let text = "{\"recording\":1}\n\
{\"from\":2,\"to\":2,\"calls\":[{\"control\":\"cap:motion/push\",\"params\":{\"amount\":5}}]}\n\
{\"end\":4}\n";
    let path = file("hand", text)?;
    let mut played = game(None)?;
    let result = run(&mut played, &path)?;
    assert_eq!(result["tick"], json!(4));
    assert_eq!(result["same_end"], json!(Value::Null));
    let x = &played.runtime().inspect()?[0].values["x"];
    assert_eq!(*x, eng_core::InspectValue::I64(5));
    let _ = fs::remove_file(&path);
    Ok(())
}

#[test]
fn a_failure_comes_back() -> TestResult {
    // Record the game that fails in tick 4.
    let mut original = game(Some(4))?;
    push(&mut original, 4, 5)?;
    for _ in 0..3 {
        original.step()?;
    }
    original.step().err().ok_or("tick 4 did not fail")?;
    let path = file("failure", "")?;
    original.record(&path)?;
    // The same fault fails the replay in the same tick: that is the same end.
    let mut same_fault = game(Some(4))?;
    let result = run(&mut same_fault, &path)?;
    assert_eq!(result["tick"], json!(4));
    assert_eq!(result["same_end"], json!(true));
    assert_eq!(result["failed"], json!("runtime.entity_failed"));
    // Without the fault the end differs: a result, not an error.
    let mut fixed = game(None)?;
    let result = run(&mut fixed, &path)?;
    assert_eq!(result["same_end"], json!(false));
    // A failure the file does not record is returned as the error that it is.
    let text = "{\"recording\":1}\n\
{\"from\":4,\"to\":4,\"calls\":[{\"control\":\"cap:motion/push\",\"params\":{\"amount\":5}}]}\n\
{\"end\":8}\n";
    let surprise = file("surprise", text)?;
    let mut faulty = game(Some(4))?;
    let error = run(&mut faulty, &surprise).err().ok_or("no error")?;
    assert_eq!(error.code, "runtime.entity_failed");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&surprise);
    Ok(())
}

#[test]
fn until_leaves_the_rest_waiting() -> TestResult {
    let (path, noted) = recorded("until")?;
    let mut played = game(None)?;
    let order = Order::parse(&json!({ "file": path.display().to_string(), "until": 4 }))?;
    let result = replay(&mut played, None, &order, || false)?;
    assert_eq!(result["tick"], json!(4));
    assert_eq!(result["same_end"], json!(Value::Null));
    assert_eq!(played.runtime().inspect()?, noted[4]);
    // The rest of the calls waited, so stepping continues the replay.
    for _ in 0..4 {
        played.step()?;
    }
    assert_eq!(played.runtime().inspect()?, noted[8]);
    let _ = fs::remove_file(&path);
    Ok(())
}

/// Every broken file returns `replay.invalid_file` naming its line, and nothing
/// has run: the game is still at tick 0.
#[test]
fn every_broken_line_is_named() -> TestResult {
    let header = "{\"recording\":1}";
    let span = "{\"from\":2,\"to\":2,\"calls\":[{\"control\":\"cap:motion/push\",\"params\":{\"amount\":5}}]}";
    let end = "{\"end\":4}";
    let cases: &[(&str, String, u64)] = &[
        ("empty", String::new(), 1),
        ("no-header", format!("{span}\n{end}\n"), 1),
        ("version-2", format!("{{\"recording\":2}}\n{end}\n"), 1),
        ("not-json", format!("hello\n{end}\n"), 1),
        (
            "unknown-field",
            format!("{{\"recording\":1,\"bogus\":true}}\n{end}\n"),
            1,
        ),
        (
            "from-0",
            format!(
                "{header}\n{{\"from\":0,\"to\":1,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":5}}}}]}}\n{end}\n"
            ),
            2,
        ),
        (
            "from-after-to",
            format!(
                "{header}\n{{\"from\":3,\"to\":2,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":5}}}}]}}\n{end}\n"
            ),
            2,
        ),
        (
            "overlap",
            format!(
                "{header}\n{{\"from\":2,\"to\":3,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":5}}}}]}}\n{{\"from\":3,\"to\":4,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":5}}}}]}}\n{{\"end\":5}}\n"
            ),
            3,
        ),
        (
            "to-after-end",
            format!(
                "{header}\n{{\"from\":2,\"to\":9,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":5}}}}]}}\n{end}\n"
            ),
            2,
        ),
        ("no-end", format!("{header}\n{span}\n"), 2),
        ("after-end", format!("{header}\n{end}\n{span}\n"), 3),
        (
            "state-and-failed",
            format!("{header}\n{{\"end\":4,\"state\":\"aa\",\"failed\":\"x\"}}\n"),
            2,
        ),
        (
            "unknown-control",
            format!(
                "{header}\n{{\"from\":2,\"to\":2,\"calls\":[{{\"control\":\"cap:motion/jump\",\"params\":{{\"amount\":5}}}}]}}\n{end}\n"
            ),
            2,
        ),
        (
            "wrong-type",
            format!(
                "{header}\n{{\"from\":2,\"to\":2,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":\"lots\"}}}}]}}\n{end}\n"
            ),
            2,
        ),
        (
            "missing-param",
            format!(
                "{header}\n{{\"from\":2,\"to\":2,\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{}}}}]}}\n{end}\n"
            ),
            2,
        ),
    ];
    for (name, text, line) in cases {
        let path = file(name, text)?;
        let mut played = game(None)?;
        let error = run(&mut played, &path)
            .err()
            .ok_or(format!("{name} played"))?;
        assert_eq!(error.code, "replay.invalid_file", "{name}");
        let shown = format!("{error}");
        assert!(
            shown.contains(&format!(":{line}:")),
            "{name} should name line {line}: {shown}"
        );
        assert!(
            shown.contains("marrow-replay-"),
            "{name} should name the file: {shown}"
        );
        assert_eq!(played.runtime().tick(), Tick(0), "{name} ran");
        let _ = fs::remove_file(&path);
    }
    Ok(())
}

#[test]
fn another_start_is_refused() -> TestResult {
    let zero = "0".repeat(64);
    let text = format!("{{\"recording\":1,\"start\":\"{zero}\"}}\n{{\"end\":2}}\n");
    let path = file("other-start", &text)?;
    let mut played = game(None)?;
    let error = run(&mut played, &path).err().ok_or("played anyway")?;
    assert_eq!(error.code, "replay.different_start");
    assert_eq!(played.runtime().tick(), Tick(0));
    let _ = fs::remove_file(&path);
    Ok(())
}

#[test]
fn a_game_that_ran_is_refused() -> TestResult {
    let (path, _) = recorded("ran")?;
    // One that already ticked.
    let mut stepped = game(None)?;
    stepped.step()?;
    let error = run(&mut stepped, &path).err().ok_or("played anyway")?;
    assert_eq!(error.code, "replay.already_started");
    // One at tick 0 with a call already queued.
    let mut queued = game(None)?;
    push(&mut queued, 3, 2)?;
    let error = run(&mut queued, &path).err().ok_or("played anyway")?;
    assert_eq!(error.code, "replay.already_started");
    let _ = fs::remove_file(&path);
    Ok(())
}

#[test]
fn arguments_must_fit_together() -> TestResult {
    let (path, _) = recorded("args")?;
    let file = path.display().to_string();
    let parse_cases = [
        json!({ "frames": [2] }),
        json!({ "file": file, "frames": [2] }),
        json!({ "file": file, "out": "shots" }),
        json!({ "file": file, "until": 3, "frames": [5], "out": "shots" }),
        json!({ "file": file, "frames": [], "out": "shots" }),
        json!({ "file": file, "frames": [0, 5], "out": "shots" }),
        json!({ "file": file, "frames": [2, 2], "out": "shots" }),
        json!({ "file": file, "bogus": true }),
    ];
    for params in parse_cases {
        let error = Order::parse(&params)
            .err()
            .ok_or(format!("{params} passed"))?;
        assert_eq!(error.code, "replay.invalid_args", "{params}");
    }
    // Rising frames pass, and the last frame may land exactly on `until`.
    Order::parse(&json!({ "file": file, "frames": [1, 59], "out": "shots" }))
        .map_err(|e| format!("rising frames refused: {e}"))?;
    Order::parse(&json!({ "file": file, "until": 5, "frames": [5], "out": "shots" }))
        .map_err(|e| format!("frame on `until` refused: {e}"))?;
    // `until` after the end is only wrong once the file is read.
    let order = Order::parse(&json!({ "file": file, "until": 9 }))?;
    let mut played = game(None)?;
    let error = replay(&mut played, None, &order, || false)
        .err()
        .ok_or("until 9 played")?;
    assert_eq!(error.code, "replay.invalid_args");
    let _ = fs::remove_file(&path);
    Ok(())
}

#[test]
fn a_huge_file_costs_no_memory_before_it_runs() -> TestResult {
    let max = u64::MAX;
    let text = format!(
        "{{\"recording\":1}}\n{{\"from\":2,\"to\":{max},\"calls\":[{{\"control\":\"cap:motion/push\",\"params\":{{\"amount\":5}}}}]}}\n{{\"end\":{max}}}\n"
    );
    let path = file("huge", &text)?;
    let mut played = game(None)?;
    let order = Order::parse(&json!({ "file": path.display().to_string(), "until": 3 }))?;
    let result = replay(&mut played, None, &order, || false)?;
    assert_eq!(result["tick"], json!(3));
    assert_eq!(result["same_end"], json!(Value::Null));
    // The one call of the span landed in ticks 2 and 3.
    let x = &played.runtime().inspect()?[0].values["x"];
    assert_eq!(*x, eng_core::InspectValue::I64(10));
    let _ = fs::remove_file(&path);
    Ok(())
}

#[test]
fn stop_between_ticks_leaves_the_replay_where_it_is() -> TestResult {
    let (path, noted) = recorded("stop")?;
    let mut played = game(None)?;
    let mut ticks = 0;
    let result = replay(
        &mut played,
        None,
        &Order::parse(&json!({ "file": path.display().to_string() }))?,
        || {
            ticks += 1;
            ticks > 5
        },
    )?;
    assert_eq!(result["tick"], json!(5));
    assert_eq!(result["same_end"], json!(Value::Null));
    assert_eq!(played.runtime().inspect()?, noted[5]);
    let _ = fs::remove_file(&path);
    Ok(())
}

/// A replay stopped before the first tick leaves the game at tick 0 with the
/// whole recording waiting. A second replay must not start over it.
#[test]
fn a_second_replay_over_a_waiting_one_is_refused() -> TestResult {
    let (path, _) = recorded("twice")?;
    let mut played = game(None)?;
    let order = Order::parse(&json!({ "file": path.display().to_string() }))?;
    let result = replay(&mut played, None, &order, || true)?;
    assert_eq!(result["tick"], json!(0));
    assert_eq!(result["same_end"], json!(Value::Null));
    let error = replay(&mut played, None, &order, || false)
        .err()
        .ok_or("a second replay played")?;
    assert_eq!(error.code, "replay.already_started");
    let _ = fs::remove_file(&path);
    Ok(())
}

/// `record` before the first tick is legal: the game is paused at tick 0.
/// The file has zero ticks, and a replay plays zero ticks with the same start.
#[test]
fn a_zero_tick_recording_replays() -> TestResult {
    let original = game(None)?;
    let path = file("zero", "")?;
    original.record(&path)?;
    let mut played = game(None)?;
    let order = Order::parse(&json!({"file": path}))?;
    let result = replay(&mut played, None, &order, check_step_limit(0))?;
    assert_eq!(result["tick"], json!(0));
    assert_eq!(result["same_end"], json!(true));
    let _ = fs::remove_file(&path);
    Ok(())
}

/// A replay asked for frames writes them and names them in the result.
#[test]
fn a_replay_writes_its_frames() -> TestResult {
    let (path, _) = recorded("shots")?;
    let mut played = game(None)?;
    let mut camera: eng_control::capture::TakePicture = Box::new(|| {
        Ok(eng_control::capture::Picture {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        })
    });
    let out_dir =
        std::env::temp_dir().join(format!("marrow-replay-shots-out-{}", std::process::id()));
    let order = Order::parse(&json!({
        "file": path.display().to_string(),
        "frames": [2, 5],
        "out": out_dir.display().to_string(),
    }))?;
    let result = replay(&mut played, Some(&mut camera), &order, || false)?;
    let frames = result["frames"]
        .as_array()
        .ok_or("the result names no frames")?;
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0]["frame"], json!(2));
    assert_eq!(frames[1]["frame"], json!(5));
    for entry in frames {
        let written = entry["path"].as_str().ok_or("frame without a path")?;
        assert!(std::path::Path::new(written).exists(), "{written} missing");
    }
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(&out_dir);
    Ok(())
}

/// A replay that errors leaves nothing of the recording waiting: later steps
/// must not inject calls of a replay the command reported as failed.
#[test]
fn an_error_leaves_no_calls_waiting() -> TestResult {
    let (path, _) = recorded("leak")?;
    let mut played = game(None)?;
    let mut camera: eng_control::capture::TakePicture = Box::new(|| {
        Err(eng_control::EngineError::io(
            "io.failed",
            "no pictures in this test",
            "Pass a camera that works.",
        ))
    });
    let out_dir =
        std::env::temp_dir().join(format!("marrow-replay-leak-out-{}", std::process::id()));
    let order = Order::parse(&json!({
        "file": path.display().to_string(),
        "frames": [3],
        "out": out_dir.display().to_string(),
    }))?;
    let error = replay(&mut played, Some(&mut camera), &order, || false)
        .err()
        .ok_or("the broken camera shot the frame")?;
    assert_eq!(error.code, "io.failed");
    // Tick 3 added its push of 2 before the shot failed; ticks 4 and 5 must
    // add nothing.
    played.step()?;
    played.step()?;
    let x = &played.runtime().inspect()?[0].values["x"];
    assert_eq!(*x, eng_core::InspectValue::I64(2));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(&out_dir);
    Ok(())
}

#[test]
fn a_draw_failure_must_match_both_the_recorded_tick_and_code() -> TestResult {
    let path = file("draw-mismatch", "")?;
    let out = path.with_added_extension("shots");
    let order = Order::parse(&json!({"file": path, "frames": [1], "out": out}))?;
    let mut camera: eng_control::capture::TakePicture = Box::new(|| {
        Err(eng_control::EngineError::io(
            "io.failed",
            "No picture.",
            "Retry.",
        ))
    });
    for (end, failed) in [(2, "runtime.system_failed"), (1, "runtime.entity_failed")] {
        let last = json!({"end": end, "failed": failed});
        fs::write(&path, format!("{{\"recording\":1}}\n{last}\n"))?;
        let mut played = game_failing_draw()?;
        assert_eq!(
            replay(&mut played, Some(&mut camera), &order, || false).map_err(|e| e.code),
            Err("runtime.system_failed".into()),
            "{last}"
        );
    }
    fs::remove_dir_all(out)?;
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn a_draw_failure_ends_at_the_drawn_tick() -> TestResult {
    let mut original = game_failing_draw()?;
    push(&mut original, 1, 5)?;
    original.step()?;
    original
        .draw()
        .err()
        .ok_or("the draw of tick 1 did not fail")?;
    let path = file("draw-failure", "")?;
    original.record(&path)?;
    let text = fs::read_to_string(&path)?;
    let end: Value = serde_json::from_str(text.lines().last().ok_or("empty recording")?)?;
    assert_eq!(end["end"], 1);
    assert_eq!(end["failed"], "runtime.system_failed");
    let expected = json!({"tick": 1, "same_end": true, "failed": end["failed"]});
    let mut played = game_failing_draw()?;
    assert_eq!(run(&mut played, &path)?, expected);
    let mut framed = game_failing_draw()?;
    let out_dir =
        std::env::temp_dir().join(format!("marrow-replay-draw-out-{}", std::process::id()));
    let order = Order::parse(&json!({
        "file": path.display().to_string(),
        "frames": [1],
        "out": out_dir.display().to_string(),
    }))?;
    let mut camera: eng_control::capture::TakePicture = Box::new(|| {
        Ok(eng_control::capture::Picture {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 0],
        })
    });
    let result = replay(&mut framed, Some(&mut camera), &order, || false)?;
    assert_eq!(result, expected);
    assert!(!out_dir.join("frame-000001.png").exists());
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(&out_dir);
    Ok(())
}

/// Asking a poisoned game to step or draw again fails again; the recording
/// keeps the first failure, its tick and its code.
#[test]
fn a_second_failure_does_not_move_the_end() -> TestResult {
    let mut original = game(Some(4))?;
    push(&mut original, 4, 5)?;
    for _ in 0..3 {
        original.step()?;
    }
    original.step().err().ok_or("tick 4 did not fail")?;
    original.draw().err().ok_or("a failed game drew")?;
    original.step().err().ok_or("a failed game stepped")?;
    let path = file("second", "")?;
    original.record(&path)?;
    let text = fs::read_to_string(&path)?;
    let last = text.lines().last().ok_or("empty recording")?;
    assert_eq!(last, "{\"end\":4,\"failed\":\"runtime.entity_failed\"}");
    let _ = fs::remove_file(&path);
    Ok(())
}

mod assets {
    use super::*;
    use eng_control::{EngineError, GameHost, Request, SessionHandle, capture::Picture, png};
    use std::path::PathBuf;

    type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

    #[derive(Default)]
    struct Host(eng_scene::TypeRegistry);

    impl GameHost for Host {
        fn registry(&self) -> &eng_scene::TypeRegistry {
            &self.0
        }

        fn build(
            &mut self,
            game: &GameManifest,
            _: eng_assets::Content,
            _: Option<eng_scene::ExpandedScene>,
        ) -> Result<eng_brick::LinkedRuntime, EngineError> {
            let brick = NativeBrick::new("mover.toml", BRICK, |_| Ok(()))?
                .exports::<Push>()
                .writes::<Push>("push");
            Ok(link(game, &[brick])?.initialize()?)
        }

        fn forget_uploads(&mut self) -> Result<(), EngineError> {
            Ok(())
        }
    }

    struct Fixture {
        root: PathBuf,
        project: PathBuf,
        recording: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Test<Self> {
            let root =
                std::env::temp_dir().join(format!("marrow-pinned-{tag}-{}", std::process::id()));
            let project = root.join("game");
            let recording = root.join("run.jsonl");
            fs::create_dir_all(&project)?;
            fs::write(
                project.join("game.toml"),
                "[bricks.mover]\nversion = '0.1.0'\n",
            )?;
            fs::write(
                project.join("assets.json"),
                r#"{"schema_version":1,"images":{"hero":"hero.png"}}"#,
            )?;
            let fixture = Self {
                root,
                project,
                recording,
            };
            fixture.edit(11)?;
            Ok(fixture)
        }

        fn edit(&self, shade: u8) -> Test {
            fs::write(
                self.project.join("hero.png"),
                png::encode(&Picture {
                    width: 1,
                    height: 1,
                    rgba: vec![shade; 4],
                }),
            )?;
            Ok(())
        }

        fn open(&self) -> Test<Recorded> {
            Ok(Recorded::hosted(
                Box::<Host>::default(),
                Box::new(eng_assets::Folder::new(&self.project)?),
            )?)
        }

        fn across_reload(tag: &str) -> Test<Self> {
            let fixture = Self::new(tag)?;
            let mut original = fixture.open()?;
            push(&mut original, 1, 3)?;
            push(&mut original, 3, 7)?;
            original.step()?;
            original.step()?;
            fixture.edit(22)?;
            original.reload(false)?;
            original.step()?;
            original.record(&fixture.recording)?;
            Ok(fixture)
        }

        fn pack(&self, index: usize) -> Test<PathBuf> {
            let digest = self.assets()?[index]["digest"]
                .as_str()
                .ok_or("missing digest")?
                .to_owned();
            Ok(self
                .recording
                .with_added_extension("assets")
                .join(format!("{digest}.pack")))
        }

        fn assets(&self) -> Test<Value> {
            let text = fs::read_to_string(&self.recording)?;
            Ok(
                serde_json::from_str::<Value>(text.lines().next().ok_or("no header")?)?["assets"]
                    .take(),
            )
        }

        fn until(&self, game: &mut Recorded, tick: u64) -> Result<Value, EngineError> {
            replay(
                game,
                None,
                &Order::parse(&json!({"file":self.recording,"until":tick}))?,
                check_step_limit(tick),
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn published(session: &SessionHandle) -> Test<Value> {
        Ok(session.dispatch(&Request::new("status", json!({})))?["assets"]["published"].take())
    }

    #[test]
    fn a_replay_shows_the_recorded_content() -> Test {
        let fixture = Fixture::new("content")?;
        let mut original = fixture.open()?;
        let digest = original.reload(false)?["digest"].take();
        original.step()?;
        original.record(&fixture.recording)?;
        fixture.edit(22)?;
        let session = SessionHandle::start(fixture.open()?);
        assert_ne!(published(&session)?, digest);
        session.dispatch(&Request::new("replay", json!({"file":fixture.recording})))?;
        assert_eq!(published(&session)?, digest);
        Ok(())
    }

    #[test]
    fn a_replay_needs_no_project_files() -> Test {
        let fixture = Fixture::across_reload("deleted")?;
        fs::remove_dir_all(&fixture.project)?;
        let mut game = Recorded::pinned(Box::<Host>::default(), &fixture.recording)?;
        let first = fixture.assets()?[0]["digest"].take();
        let initial = fixture.root.join("initial");
        game.record(&initial)?;
        assert!(
            initial
                .with_added_extension("assets")
                .join(fixture.pack(0)?.file_name().ok_or("no pack")?)
                .is_file()
        );
        assert_eq!(game.runtime().tick(), Tick(0));
        assert_eq!(fixture.until(&mut game, 1)?["tick"], 1);
        fs::remove_dir_all(fixture.recording.with_added_extension("assets"))?;
        let session = SessionHandle::start(game);
        session.dispatch(&Request::new("step", json!({})))?;
        assert_eq!(published(&session)?, first);
        session.dispatch(&Request::new("step", json!({})))?;
        assert_eq!(published(&session)?, fixture.assets()?[1]["digest"]);
        Ok(())
    }

    #[test]
    fn missing_and_altered_packs_stop_before_tick_one() -> Test {
        let fixture = Fixture::across_reload("missing")?;
        let mut game = fixture.open()?;
        let later = fixture.pack(1)?;
        fs::remove_file(&later)?;
        for replacement in [None, Some(fs::read(fixture.pack(0)?)?), Some(vec![0])] {
            if let Some(bytes) = replacement {
                fs::write(&later, bytes)?;
            }
            let error = fixture
                .until(&mut game, 1)
                .err()
                .ok_or("accepted a missing or altered pack")?;
            assert_eq!(error.code, "replay.missing_revision");
            assert_eq!(error.file(), later.to_str());
            assert_eq!(error.jsonrpc_code(), -32002);
            assert_eq!(game.runtime().tick(), Tick(0));
        }
        assert_eq!(
            published(&SessionHandle::start(game))?,
            fixture.assets()?[1]["digest"]
        );
        Ok(())
    }

    #[test]
    fn an_oversize_pack_is_refused_before_it_is_read() -> Test {
        let fixture = Fixture::across_reload("oversize")?;
        let digest = fixture.assets()?[1]["digest"].take();
        let digest = digest.as_str().ok_or("missing digest")?;
        let later = fixture.pack(1)?;
        let mut game = fixture.open()?;
        let limit = eng_assets::Pack::MAX_BYTES;
        for length in [1 << 40, limit + 1] {
            fs::File::create(&later)?.set_len(length)?;
            let error = fixture
                .until(&mut game, 1)
                .err()
                .ok_or("accepted an oversize pack")?;
            assert_eq!(
                (error.code.as_str(), error.message.as_str()),
                (
                    "replay.missing_revision",
                    format!(
                        "Cannot read revision {digest}: The pack size of {length} bytes exceeds the limit of {limit} bytes."
                    )
                    .as_str()
                )
            );
            assert_eq!(error.file(), later.to_str());
            assert_eq!(game.runtime().tick(), Tick(0));
        }
        Ok(())
    }

    #[test]
    fn a_game_built_in_code_refuses_assets() -> Test {
        let fixture = Fixture::across_reload("code")?;
        let mut game = game(None)?;
        assert_eq!(
            run(&mut game, &fixture.recording).map_err(|e| e.code),
            Err("replay.invalid_file".into())
        );
        Ok(())
    }

    #[test]
    fn a_reload_during_a_pinned_replay_is_refused() -> Test {
        let fixture = Fixture::across_reload("pending")?;
        let mut game = fixture.open()?;
        fixture.until(&mut game, 1)?;
        fixture.edit(33)?;
        let error = game.reload(false).err().ok_or("reloaded during replay")?;
        assert_eq!(error.code, "reload.replay_pending");
        assert_eq!(error.jsonrpc_code(), -32001);
        game.step()?;
        game.step()?;
        assert_eq!(game.reload(false)?["state"], "staged");
        Ok(())
    }

    #[test]
    fn a_restart_drops_pending_revisions_and_calls() -> Test {
        let fixture = Fixture::across_reload("restart")?;
        let mut game = fixture.open()?;
        fixture.until(&mut game, 1)?;
        fixture.edit(33)?;
        let reset = game.reload(true)?;
        assert_eq!(reset["state"], "restarted");
        for _ in 0..3 {
            game.step()?;
        }
        game.record(&fixture.recording)?;
        assert_eq!(
            fixture.assets()?,
            json!([{"from":0,"digest":reset["digest"]}])
        );
        assert_eq!(fs::read_to_string(&fixture.recording)?.lines().count(), 2);
        Ok(())
    }

    #[test]
    fn a_recording_made_mid_replay_is_cut_at_its_tick() -> Test {
        let fixture = Fixture::across_reload("cut")?;
        let mut game = fixture.open()?;
        fixture.until(&mut game, 2)?;
        let cut = fixture.root.join("cut");
        game.record(&cut)?;
        let lines: Vec<Value> = fs::read_to_string(&cut)?
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        assert_eq!(lines[0]["assets"], json!([fixture.assets()?[0]]));
        assert_eq!(fs::read_dir(cut.with_added_extension("assets"))?.count(), 1);
        assert_eq!(lines[1]["to"], 1);
        assert_eq!(lines[2]["end"], 2);
        Ok(())
    }

    #[test]
    fn recording_a_replay_gives_the_same_bytes() -> Test {
        let fixture = Fixture::across_reload("same")?;
        let mut game = fixture.open()?;
        assert_eq!(run(&mut game, &fixture.recording)?["same_end"], true);
        let again = fixture.root.join("again");
        game.record(&again)?;
        assert_eq!(fs::read(&fixture.recording)?, fs::read(&again)?);
        for index in 0..2 {
            let pack = fixture.pack(index)?;
            assert_eq!(
                fs::read(&pack)?,
                fs::read(
                    again
                        .with_added_extension("assets")
                        .join(pack.file_name().ok_or("no pack")?)
                )?
            );
        }
        Ok(())
    }

    #[test]
    fn a_bad_schedule_is_refused_before_replacing_the_world() -> Test {
        let fixture = Fixture::across_reload("bad")?;
        let assets = fixture.assets()?;
        let first = &assets[0];
        let last = &assets[1];
        let a = &first["digest"];
        let b = &last["digest"];
        let mut game = fixture.open()?;
        for schedule in [
            json!([[0, a]]),
            json!([first,{"from":0,"digest":b}]),
            json!(null),
            json!([]),
            json!([last]),
            json!([first, first]),
            json!([first, last, {"from":2,"digest":a}]),
            json!([first,{"from":4,"digest":b}]),
            json!([first,{"from":1,"digest":a}]),
            json!([{"from":0,"digest":"1234"}]),
            json!([{"from":0,"digest":"z".repeat(64)}]),
            json!([{"from":0,"digest":a,"extra":1}]),
        ] {
            fs::write(
                &fixture.recording,
                format!(
                    "{}\n{{\"end\":3}}\n",
                    json!({"recording":1,"assets":schedule})
                ),
            )?;
            assert_eq!(
                run(&mut game, &fixture.recording).map_err(|e| e.code),
                Err("replay.invalid_file".into()),
                "{schedule}"
            );
            assert_eq!(game.runtime().tick(), Tick(0));
        }
        assert_eq!(published(&SessionHandle::start(game))?, *b);
        Ok(())
    }

    #[test]
    fn a_later_pack_must_fit_the_previous_revision() -> Test {
        let fixture = Fixture::across_reload("incompatible")?;
        let mut game = fixture.open()?;
        fs::write(
            fixture.project.join("assets.json"),
            r#"{"schema_version":1}"#,
        )?;
        let incompatible = fixture.open()?;
        let mut assets = fixture.assets()?;
        incompatible.record(&fixture.recording)?;
        assets[1]["digest"] = fixture.assets()?[0]["digest"].take();
        fs::write(
            &fixture.recording,
            format!(
                "{}\n{{\"end\":3}}\n",
                json!({"recording":1,"assets":assets})
            ),
        )?;
        assert_eq!(
            fixture.until(&mut game, 1).map_err(|e| e.code),
            Err("replay.invalid_file".into())
        );
        assert_eq!(game.runtime().tick(), Tick(0));
        Ok(())
    }

    #[test]
    fn replay_headers_and_publications_are_strict_objects() -> Test {
        let fixture = Fixture::new("header")?;
        let mut game = fixture.open()?;
        for header in [
            r#"[1]"#,
            r#"{"recording":1,"start":null}"#,
            r#"{"recording":1,"assets":[],"assets":[]}"#,
            r#"{"recording":1,"assets":[{"from":0,"from":0,"digest":"0000000000000000000000000000000000000000000000000000000000000000"}]}"#,
        ] {
            fs::write(&fixture.recording, format!("{header}\n{{\"end\":0}}\n"))?;
            let error = run(&mut game, &fixture.recording)
                .err()
                .ok_or("accepted a malformed header")?;
            assert_eq!(error.code, "replay.invalid_file");
            if header == "[1]" {
                assert!(error.message.contains("a JSON object"));
            }
            assert_eq!(error.line(), Some(1));
            assert_eq!(error.file(), fixture.recording.to_str());
        }
        Ok(())
    }

    #[test]
    fn a_matching_camera_error_is_not_a_game_failure() -> Test {
        let fixture = Fixture::new("camera-error")?;
        fs::write(
            &fixture.recording,
            "{\"recording\":1}\n{\"end\":1,\"failed\":\"io.failed\"}\n",
        )?;
        let mut game = fixture.open()?;
        let mut camera: eng_control::capture::TakePicture =
            Box::new(|| Err(EngineError::io("io.failed", "No picture.", "Retry.")));
        let order =
            Order::parse(&json!({"file":fixture.recording,"frames":[1],"out":fixture.root}))?;
        assert_eq!(
            replay(&mut game, Some(&mut camera), &order, || false).map_err(|e| e.code),
            Err("io.failed".into())
        );
        game.step()?;
        Ok(())
    }

    #[test]
    fn a_failed_capture_drops_pending_revisions() -> Test {
        let fixture = Fixture::across_reload("cancel")?;
        let mut game = fixture.open()?;
        let mut camera: eng_control::capture::TakePicture =
            Box::new(|| Err(EngineError::io("io.failed", "No picture.", "Retry.")));
        let order =
            Order::parse(&json!({"file":fixture.recording,"frames":[1],"out":fixture.root}))?;
        assert_eq!(
            replay(&mut game, Some(&mut camera), &order, || false).map_err(|e| e.code),
            Err("io.failed".into())
        );
        game.step()?;
        game.step()?;
        assert_eq!(game.reload(false)?["state"], "staged");
        Ok(())
    }

    #[test]
    fn pending_revisions_alone_block_a_second_replay() -> Test {
        let fixture = Fixture::across_reload("only-assets")?;
        fs::write(
            &fixture.recording,
            format!(
                "{}\n{{\"end\":3}}\n",
                json!({"recording":1,"assets":fixture.assets()?})
            ),
        )?;
        let mut game = fixture.open()?;
        fixture.until(&mut game, 0)?;
        assert_eq!(
            run(&mut game, &fixture.recording).map_err(|e| e.code),
            Err("replay.already_started".into())
        );
        Ok(())
    }
}
