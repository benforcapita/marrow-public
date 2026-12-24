use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use eng_core::{FrameCount, RunReport, RuntimeBuilder, RuntimeError};
use serde_json::{Value, json};

fn usage() -> Value {
    json!({"code":"run.invalid_args", "message":"Invalid run arguments",
           "hint":"Use eng run --headless --frames N."})
}

fn frame_count(value: Option<OsString>) -> Result<FrameCount, Value> {
    let raw = value
        .as_deref()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    if raw.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = raw.parse()
    {
        return Ok(FrameCount(n));
    }
    Err(
        json!({"code":"run.invalid_frames", "message":format!("Invalid --frames value: {raw}"),
        "hint":format!("Pass --frames with a decimal integer from 0 to {}.", u64::MAX)}),
    )
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<FrameCount, Value> {
    if args.next().as_deref() != Some("run".as_ref()) {
        return Err(usage());
    }
    let mut headless = false;
    let mut frames = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--headless") if !headless => headless = true,
            Some("--frames") if frames.is_none() => {
                frames = Some(frame_count(args.next())?);
            }
            _ => return Err(usage()),
        }
    }
    if !headless {
        return Err(usage());
    }
    frames.ok_or_else(|| {
        json!({"code":"run.invalid_frames",
        "message":"Missing frame count", "hint":"Pass --frames with a non-negative integer."})
    })
}

fn diagnostic(error: RuntimeError) -> Value {
    let mut fields = json!({"code":error.code, "message":error.message, "hint":error.hint});
    let cause = error.cause.as_deref();
    let location = cause.and_then(|cause| cause.location);
    let extra = [
        ("slot", error.slot.map(|slot| json!(format!("{slot:?}")))),
        ("system", error.system.map(Value::from)),
        ("tick", error.tick.map(|tick| json!(tick.0))),
        ("cause", cause.map(|cause| json!(cause.code))),
        ("file", location.map(|(file, _)| json!(file))),
        ("line", location.map(|(_, line)| json!(line))),
    ];
    for (name, value) in extra {
        if let Some(value) = value {
            fields[name] = value;
        }
    }
    fields
}

fn output(result: Result<RunReport, RuntimeError>, mut out: impl Write) -> Result<(), Value> {
    let report = result.map_err(diagnostic)?;
    let payload = json!({"frames":report.frames.0});
    writeln!(out, "{payload}").and_then(|_| out.flush()).map_err(|err| {
        json!({"code":"run.output_failed", "message":err.to_string(), "hint":"Check the output stream."})
    })
}

fn main() -> ExitCode {
    let (status, error) = match parse(std::env::args_os().skip(1)) {
        Err(error) => (2, error),
        Ok(frames) => {
            let run = RuntimeBuilder::new()
                .initialize()
                .and_then(|mut runtime| runtime.run(frames));
            match output(run, io::stdout().lock()) {
                Ok(()) => return ExitCode::SUCCESS,
                Err(error) => (1, error),
            }
        }
    };
    let _ = writeln!(io::stderr().lock(), "{error}");
    ExitCode::from(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eng_core::SystemError;

    #[test]
    fn failure_preserves_source_and_writes_no_report() {
        let mut builder = RuntimeBuilder::new();
        builder.import("fixture", |b| {
            b.simulate("load", || {
                Err(SystemError {
                    code: "fixture.bad_input",
                    message: "missing \"value\"".into(),
                    hint: "Supply a value.",
                    location: Some(("fixture", 5)),
                })
            });
        });
        let run = builder
            .initialize()
            .and_then(|mut game| game.run(FrameCount(1)));
        let mut stdout = Vec::new();
        assert_eq!(
            output(run, &mut stdout),
            Err(json!({
                "code":"runtime.system_failed", "cause":"fixture.bad_input",
                "message":"missing \"value\"", "hint":"Supply a value.",
                "file":"fixture", "line":5, "slot":"Simulate", "system":"fixture/load", "tick":1
            }))
        );
        assert!(stdout.is_empty());
    }

    #[test]
    fn broken_output_is_not_success() {
        let report = RunReport {
            frames: FrameCount(0),
        };
        let result = output(Ok(report), &mut [][..]);
        assert!(matches!(result, Err(e) if e["code"] == "run.output_failed"));
    }
}
