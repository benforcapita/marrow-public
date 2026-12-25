use std::fs;
use std::path::PathBuf;

use eng_control::{Request, dispatch_offline, project};
use serde_json::json;

fn temp_dir(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("marrow-eng-control-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn new_and_brick_new_produce_valid_project_that_passes_check()
-> Result<(), Box<dyn std::error::Error>> {
    let root = temp_dir("valid");
    let created = project::new_project(&root, "demo-game")?;
    assert_eq!(created["name"], "demo-game");

    let scaffolded = project::new_brick(&root, "wind", &["weather".into()])?;
    assert_eq!(scaffolded["name"], "wind");
    assert_eq!(scaffolded["provides"], json!(["weather"]));

    // Add a write control to wind and select wind in game.toml.
    let brick_toml = root.join("bricks/wind/brick.toml");
    fs::write(
        &brick_toml,
        r#"
name = "wind"
version = "0.1.0"
provides = ["weather"]

[capabilities.weather]
events = ["Gust"]
controls = ["gust"]

[events.Gust]
fields = { force = "i64" }

[controls.gust]
effect = "write"
event = "Gust"
params = { force = "i64" }
"#,
    )?;
    fs::write(
        root.join("game.toml"),
        "[bricks.wind]\nversion = \"0.1.0\"\n",
    )?;

    let listed = project::list_bricks(&root)?;
    assert_eq!(listed["bricks"][0]["name"], "wind");
    assert_eq!(listed["bricks"][0]["path"], "bricks/wind/brick.toml");
    assert_eq!(listed["bricks"][0]["controls"], json!(["gust"]));

    let checked = project::check_project(&root)?;
    assert_eq!(checked["ok"], true);
    assert_eq!(
        checked["bricks"],
        json!([{ "name": "wind", "version": "0.1.0" }])
    );
    assert_eq!(checked["providers"]["weather"], "wind");

    let schema = dispatch_offline(&Request::new(
        "schema",
        json!({ "target": "project", "path": root.display().to_string() }),
    ))?;
    let addresses: Vec<&str> = schema["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["address"].as_str())
        .collect();
    assert_eq!(addresses, vec!["cap:weather/gust", "wind/gust"]);

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn rejects_bad_names_existing_dirs_and_invalid_manifests() -> Result<(), Box<dyn std::error::Error>>
{
    let root = temp_dir("errors");
    let bad_name = project::new_project(&root, "Bad_Name").err();
    assert_eq!(
        bad_name.as_ref().map(|e| e.code.as_str()),
        Some("project.invalid_args")
    );
    assert_eq!(bad_name.as_ref().map(|e| e.cli_exit_code()), Some(2));

    let _ = project::new_project(&root, "ok-game")?;
    let exists = project::new_project(&root, "ok-game").err();
    assert_eq!(
        exists.as_ref().map(|e| e.code.as_str()),
        Some("project.already_exists")
    );

    let missing = temp_dir("missing");
    let not_found = project::check_project(&missing).err();
    assert_eq!(
        not_found.as_ref().map(|e| e.code.as_str()),
        Some("project.not_found")
    );

    fs::create_dir_all(root.join("bricks/broken"))?;
    fs::write(root.join("bricks/broken/brick.toml"), "name = 42\n")?;
    let invalid = project::check_project(&root).err();
    assert_eq!(
        invalid.as_ref().map(|e| e.code.as_str()),
        Some("brick.invalid_manifest")
    );
    assert_eq!(
        invalid.as_ref().and_then(|e| e.file()),
        Some("bricks/broken/brick.toml")
    );
    assert_eq!(invalid.as_ref().and_then(|e| e.line()), Some(1));

    let empty_path = project::new_project(std::path::Path::new(""), "ok-game").err();
    assert_eq!(
        empty_path.as_ref().map(|e| e.code.as_str()),
        Some("project.invalid_args")
    );

    let dup_caps =
        project::new_brick(&root, "dup-cap", &["weather".into(), "weather".into()]).err();
    assert_eq!(
        dup_caps.as_ref().map(|e| e.code.as_str()),
        Some("project.invalid_args")
    );

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn load_bricks_preserves_multiple_versions_and_flags_duplicates()
-> Result<(), Box<dyn std::error::Error>> {
    let root = temp_dir("versions");
    let _ = project::new_project(&root, "multi-ver")?;
    fs::create_dir_all(root.join("bricks/wind-v1"))?;
    fs::create_dir_all(root.join("bricks/wind-v2"))?;
    fs::write(
        root.join("bricks/wind-v1/brick.toml"),
        "name = \"wind\"\nversion = \"0.1.0\"\n\n[systems.blow]\nphase = \"simulate\"\n",
    )?;
    fs::write(
        root.join("bricks/wind-v2/brick.toml"),
        "name = \"wind\"\nversion = \"0.2.0\"\n",
    )?;
    fs::write(
        root.join("game.toml"),
        "[bricks.wind]\nversion = \"0.1.0\"\n",
    )?;

    let checked = project::check_project(&root)?;
    assert_eq!(
        checked["bricks"],
        json!([{ "name": "wind", "version": "0.1.0" }])
    );
    assert_eq!(checked["systems"][0]["system"], "blow");

    // Duplicate same-name same-version is surfaced to eng_brick::resolve.
    fs::write(
        root.join("bricks/wind-v2/brick.toml"),
        "name = \"wind\"\nversion = \"0.1.0\"\n",
    )?;
    let dup = project::check_project(&root).err();
    assert!(dup.is_some());

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn scaffolded_brick_stub_compiles_against_eng_brick() -> Result<(), Box<dyn std::error::Error>> {
    let root = temp_dir("stub-compile");
    let _ = project::new_project(&root, "stub-game")?;
    let _ = project::new_brick(&root, "breeze", &["weather".into()])?;

    let lib_rs = root.join("bricks/breeze/src/lib.rs");
    let exe = std::env::current_exe()?;
    let deps_dir = exe
        .parent()
        .ok_or("test binary has no parent deps directory")?;
    let eng_brick_rlib = fs::read_dir(deps_dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("libeng_brick-") && n.ends_with(".rlib"))
        })
        .max_by_key(|path| fs::metadata(path).and_then(|m| m.modified()).ok())
        .ok_or("libeng_brick-*.rlib not found in target deps")?;

    let out_file = root.join("libbreeze.rmeta");
    let output = std::process::Command::new("rustc")
        .args([
            "--edition=2024",
            "--crate-type=lib",
            "--crate-name=breeze",
            "--emit=metadata",
        ])
        .arg("-o")
        .arg(&out_file)
        .arg("-L")
        .arg(format!("dependency={}", deps_dir.display()))
        .arg("--extern")
        .arg(format!("eng_brick={}", eng_brick_rlib.display()))
        .arg(&lib_rs)
        .output()?;

    assert!(
        output.status.success(),
        "generated brick stub failed to compile:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn project_schema_includes_commands_field_types_and_controls()
-> Result<(), Box<dyn std::error::Error>> {
    let root = temp_dir("schema-project-contract");
    let _ = project::new_project(&root, "fresh")?;
    let payload = dispatch_offline(&Request::new(
        "schema",
        json!({ "target": "project", "path": root.display().to_string() }),
    ))?;
    assert_eq!(payload["target"], "project");
    assert_eq!(
        payload["field_types"],
        json!(["bool", "i64", "u64", "f32", "string", "entity"])
    );
    assert!(
        payload["commands"]
            .as_array()
            .is_some_and(|cmds| cmds.iter().any(|c| c["name"] == "schema"))
    );
    assert_eq!(payload["controls"], json!([]));
    let _ = fs::remove_dir_all(&root);
    Ok(())
}
