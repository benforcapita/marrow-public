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
        replay(&mut fresh, None, &order, || false)?;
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
    let result = run(&mut played, &path)?;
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

/// A failing `draw` belongs to the tick it draws: the step of that tick
/// succeeded, so the recording ends there, not one tick later.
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
    let last = text.lines().last().ok_or("empty recording")?;
    assert!(
        last.contains("\"end\":1"),
        "the end is the drawn tick: {last}"
    );
    assert!(
        last.contains("\"failed\""),
        "the failure is recorded: {last}"
    );
    // A replay runs exactly what ran: one tick. The failure lives in the draw,
    // which a replay without frames never performs, so the end differs.
    let mut played = game_failing_draw()?;
    let result = run(&mut played, &path)?;
    assert_eq!(result["tick"], json!(1));
    assert_eq!(result["same_end"], json!(false));
    // Asking for the frame surfaces the failure as the error that it is.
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
    let error = replay(&mut framed, Some(&mut camera), &order, || false)
        .err()
        .ok_or("the failing draw shot a frame")?;
    assert_eq!(error.code, "runtime.system_failed");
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
