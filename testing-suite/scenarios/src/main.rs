//! `cargo run -p testing-suite` shows the fight and runs every scenario.

use std::process::ExitCode;

use eng_gpu::{AdapterOverride, Mode, Session};

fn json_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn gpu_error_json(error: &eng_gpu::GpuError) -> String {
    format!(
        "{{\"code\":\"{}\",\"message\":\"{}\",\"hint\":\"{}\"}}",
        json_escape(error.code),
        json_escape(&error.message),
        json_escape(&error.hint),
    )
}

fn offscreen_check() -> ExitCode {
    let adapter = match std::env::var("ENG_GPU_ADAPTER") {
        Err(std::env::VarError::NotPresent) => AdapterOverride::Auto,
        Ok(value) => match value.as_str() {
            "" | "auto" => AdapterOverride::Auto,
            "software" => AdapterOverride::Software,
            "none" => AdapterOverride::None,
            other => {
                let error = eng_gpu::GpuError::new(
                    "platform.invalid_adapter_override",
                    format!("Unknown ENG_GPU_ADAPTER value `{other}`."),
                    "Use `auto`, `software`, or `none` (or unset ENG_GPU_ADAPTER).",
                );
                eprintln!("{}", gpu_error_json(&error));
                return ExitCode::FAILURE;
            }
        },
        Err(std::env::VarError::NotUnicode(_)) => {
            let error = eng_gpu::GpuError::new(
                "platform.invalid_adapter_override",
                "ENG_GPU_ADAPTER is not valid UTF-8.",
                "Use `auto`, `software`, or `none` (or unset ENG_GPU_ADAPTER).",
            );
            eprintln!("{}", gpu_error_json(&error));
            return ExitCode::FAILURE;
        }
    };
    let mode = Mode::Offscreen {
        width: 64,
        height: 36,
    };
    match Session::create(&mode, adapter) {
        Ok(_) => {
            println!("{{\"status\":\"ok\"}}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", gpu_error_json(&error));
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    if std::env::args().any(|arg| arg == "--offscreen-check") {
        return offscreen_check();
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
        if scenario.name == "a window survives resize, suspension and a clean close"
            && !testing_suite::gpu::windowed_proof_enabled()
        {
            println!(
                "skipped {} (set ENG_WINDOWED_PROOF=1 to run)",
                scenario.name
            );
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
    ExitCode::from(u8::from(failed))
}
