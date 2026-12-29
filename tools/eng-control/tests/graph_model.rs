use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use eng_brick::{BrickManifest, BrickStatus, ControlDescriptor, FieldType};
use eng_control::graph::{LiveSnapshot, build_graph};
use eng_control::graph_render::{render_html, render_json, render_mermaid, write_graph_files};
use eng_control::sha256;

fn temp_dir(label: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir =
        std::env::temp_dir().join(format!("marrow_graph_model_{label}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn repo_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .ok_or("could not resolve repo root from CARGO_MANIFEST_DIR")?;
    Ok(root.to_path_buf())
}

#[test]
fn repo_root_has_the_seven_mvp_bricks_and_only_built_ones_have_a_crate() -> TestResult {
    let bricks_dir = repo_root()?.join("bricks");
    assert!(
        bricks_dir.is_dir(),
        "expected repo-root bricks/ directory at {}",
        bricks_dir.display()
    );

    let mut found = BTreeMap::new();
    for entry in fs::read_dir(&bricks_dir)? {
        let entry = entry?;
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("brick.toml");
        let raw = fs::read_to_string(&manifest_path)?;
        let rel = format!("bricks/{}/brick.toml", entry.file_name().display());
        let parsed = BrickManifest::parse(&rel, &raw)?;
        assert_eq!(
            parsed.status() != BrickStatus::Planned,
            dir.join("Cargo.toml").exists(),
            "{} must have a crate once it is more than planned, and no placeholder before",
            dir.display()
        );
        assert_eq!(parsed.version().to_string(), "0.1.0");
        found.insert(parsed.name().to_owned(), parsed);
    }

    let expected = BTreeMap::from([
        ("audio", "audio"),
        ("collision", "collision"),
        ("debug", "debug"),
        ("hud", "hud"),
        ("input", "input"),
        ("render-retro", "renderer"),
        ("tween", "tween"),
    ]);

    let found_names: Vec<&str> = found.keys().map(String::as_str).collect();
    let expected_names: Vec<&str> = expected.keys().copied().collect();
    assert_eq!(found_names, expected_names);

    for (name, capability) in expected {
        let brick = &found[name];
        assert_eq!(brick.provides(), &[capability.to_owned()]);
        assert!(
            brick.capabilities().contains_key(capability),
            "{name} should declare [capabilities.{capability}]"
        );
        assert!(
            !brick.events().is_empty(),
            "{name} should declare initial event contracts"
        );
        assert!(
            !brick.systems().is_empty(),
            "{name} should declare at least one recommended system slot"
        );
    }
    Ok(())
}

#[test]
fn multi_version_bricks_have_distinct_ids_and_duplicate_version_is_rejected() -> TestResult {
    let dir = temp_dir("multiver")?;
    let v1_dir = dir.join("bricks/wind-v1");
    let v2_dir = dir.join("bricks/wind-v2");
    fs::create_dir_all(&v1_dir)?;
    fs::create_dir_all(&v2_dir)?;
    let make_manifest = |ver: &str| {
        format!(
            r#"
name = "wind"
version = "{ver}"
provides = ["weather"]

[capabilities.weather]
events = ["Gust"]
controls = ["blow"]

[events.Gust]
fields = {{ strength = "f32" }}

[controls.blow]
effect = "write"
event = "Gust"
params = {{ strength = "f32" }}

[systems.push]
phase = "simulate"
sends = ["wind/Gust"]
"#
        )
    };
    fs::write(v1_dir.join("brick.toml"), make_manifest("0.1.0"))?;
    fs::write(v2_dir.join("brick.toml"), make_manifest("0.2.0"))?;

    let model = build_graph(&dir, None, None)?;
    assert_eq!(model.project_root, ".");
    assert_eq!(model.mode, "offline");
    let ids: Vec<&str> = model.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains(&"brick:wind@0.1.0"));
    assert!(ids.contains(&"brick:wind@0.2.0"));
    assert!(ids.contains(&"event:wind@0.1.0/Gust"));
    assert!(ids.contains(&"event:wind@0.2.0/Gust"));
    assert!(ids.contains(&"control:wind@0.1.0/blow"));
    assert!(ids.contains(&"control:wind@0.2.0/blow"));

    // Duplicate (name, version) without game.toml must fail with brick.invalid_manifest.
    let dup_dir = dir.join("bricks/wind-v1-dup");
    fs::create_dir_all(&dup_dir)?;
    fs::write(dup_dir.join("brick.toml"), make_manifest("0.1.0"))?;
    let err = build_graph(&dir, None, None)
        .err()
        .ok_or("expected duplicate (name, version) failure")?;
    assert_eq!(err.code, "brick.invalid_manifest");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn test_results_five_case_matrix_and_duplicate_parsed_version_rejection() -> TestResult {
    let dir = temp_dir("test_results")?;
    let bricks = [
        ("alpha", "1.0.0"),
        ("beta", "1.0.0"),
        ("gamma", "1.0.0"),
        ("delta", "2.0.0"),
        ("epsilon", "1.0.0"),
    ];
    let mut hashes = BTreeMap::new();
    for (name, ver) in bricks {
        let bdir = dir.join("bricks").join(name);
        fs::create_dir_all(&bdir)?;
        let content = format!("name = \"{name}\"\nversion = \"{ver}\"\n");
        hashes.insert(name, sha256::hex_digest(content.as_bytes()));
        fs::write(bdir.join("brick.toml"), content)?;
    }

    let marrow_dir = dir.join(".marrow");
    fs::create_dir_all(&marrow_dir)?;
    let results_json = format!(
        r#"{{
  "schema_version": 1,
  "results": [
    {{ "brick": "alpha", "version": "1.0.0", "status": "passing", "manifest_sha256": "{}" }},
    {{ "brick": "beta", "version": "1.0.0", "status": "failing", "manifest_sha256": "{}", "summary": "2 assertions failed" }},
    {{ "brick": "gamma", "version": "1.0.0", "status": "passing", "manifest_sha256": "0000000000000000000000000000000000000000000000000000000000000000" }},
    {{ "brick": "delta", "version": "0.9.0", "status": "passing", "manifest_sha256": "1111111111111111111111111111111111111111111111111111111111111111" }},
    {{ "brick": "delta", "version": "1.10.0", "status": "failing", "manifest_sha256": "2222222222222222222222222222222222222222222222222222222222222222" }},
    {{ "brick": "delta", "version": "1.2.0", "status": "passing", "manifest_sha256": "3333333333333333333333333333333333333333333333333333333333333333" }}
  ]
}}"#,
        hashes["alpha"], hashes["beta"]
    );
    fs::write(marrow_dir.join("test-results.json"), results_json)?;

    let model = build_graph(&dir, None, None)?;
    let node = |id: &str| {
        model
            .nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| format!("missing node {id}"))
    };
    assert_eq!(
        node("brick:alpha@1.0.0")?.test_status.as_deref(),
        Some("passing")
    );
    assert_eq!(
        node("brick:beta@1.0.0")?.test_status.as_deref(),
        Some("failing")
    );
    assert_eq!(
        node("brick:beta@1.0.0")?.summary.as_deref(),
        Some("2 assertions failed")
    );
    assert_eq!(
        node("brick:gamma@1.0.0")?.test_status.as_deref(),
        Some("stale")
    );
    assert_eq!(
        node("brick:gamma@1.0.0")?.last_test_status.as_deref(),
        Some("passing")
    );
    // delta has no 2.0.0 entry -> stale with highest parsed Version (1.10.0 > 1.2.0 > 0.9.0 -> failing).
    assert_eq!(
        node("brick:delta@2.0.0")?.test_status.as_deref(),
        Some("stale")
    );
    assert_eq!(
        node("brick:delta@2.0.0")?.last_test_status.as_deref(),
        Some("failing")
    );
    assert_eq!(
        node("brick:epsilon@1.0.0")?.test_status.as_deref(),
        Some("missing")
    );

    // Duplicate parsed Version ("01.0.0" vs "1.0.0") must fail with graph.invalid_test_results.
    let dup_results = dir.join("dup.json");
    fs::write(
        &dup_results,
        format!(
            r#"{{
  "schema_version": 1,
  "results": [
    {{ "brick": "alpha", "version": "01.0.0", "status": "passing", "manifest_sha256": "{}" }},
    {{ "brick": "alpha", "version": "1.0.0", "status": "failing", "manifest_sha256": "{}" }}
  ]
}}"#,
            hashes["alpha"], hashes["alpha"]
        ),
    )?;
    let err = build_graph(&dir, Some(&dup_results), None)
        .err()
        .ok_or("expected duplicate parsed version error")?;
    assert_eq!(err.code, "graph.invalid_test_results");
    assert_eq!(err.cli_exit_code(), 2);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn schedule_rows_broken_project_and_structural_invariants_hold() -> TestResult {
    let dir = temp_dir("schedule_broken")?;
    let a_dir = dir.join("bricks/alpha");
    let b_dir = dir.join("bricks/beta");
    let c_dir = dir.join("bricks/competing");
    fs::create_dir_all(&a_dir)?;
    fs::create_dir_all(&b_dir)?;
    fs::create_dir_all(&c_dir)?;

    fs::write(
        a_dir.join("brick.toml"),
        r#"
name = "alpha"
version = "1.0.0"
provides = ["motion"]

[capabilities.motion]
events = ["Moved"]
controls = ["nudge"]

[events.Moved]
fields = { dx = "f32" }

[controls.nudge]
effect = "write"
event = "Moved"
params = { dx = "f32" }

[systems.step]
phase = "simulate"
sends = ["alpha/Moved"]
"#,
    )?;
    fs::write(
        b_dir.join("brick.toml"),
        r#"
name = "beta"
version = "1.0.0"

[systems.follow]
phase = "simulate"
"#,
    )?;
    fs::write(
        c_dir.join("brick.toml"),
        r#"
name = "competing"
version = "1.0.0"
provides = ["motion"]
"#,
    )?;

    // Valid game.toml with game-level after_bricks override.
    fs::write(
        dir.join("game.toml"),
        r#"
[bricks.alpha]
version = "1.0.0"

[bricks.beta]
version = "1.0.0"

[bricks.beta.systems.follow]
after_bricks = ["alpha"]
"#,
    )?;

    let model = build_graph(&dir, None, None)?;
    assert!(model.diagnostics.is_empty());
    let follow = model
        .schedule
        .iter()
        .find(|s| s.brick == "beta" && s.system == "follow")
        .ok_or("missing beta/follow in schedule")?;
    assert_eq!(follow.after, vec!["alpha/step"]);
    assert_eq!(follow.after_bricks, vec!["alpha"]);
    assert!(follow.sources.contains(&"game_manifest".to_owned()));

    // Structural invariants: zero brick->entity, brick->brick, or brick->control edges.
    for edge in &model.edges {
        assert!(
            matches!(
                edge.source.as_str(),
                "brick_manifest" | "game_manifest" | "runtime"
            ),
            "unexpected edge source: {}",
            edge.source
        );
        if edge.from.starts_with("brick:") {
            assert!(!edge.to.starts_with("entity:"), "forbidden brick->entity");
            assert!(!edge.to.starts_with("brick:"), "forbidden brick->brick");
            assert!(!edge.to.starts_with("control:"), "forbidden brick->control");
        }
    }

    // Broken project: competing providers + missing brick.
    fs::write(
        dir.join("game.toml"),
        r#"
[bricks.alpha]
version = "1.0.0"

[bricks.competing]
version = "1.0.0"

[bricks.ghost]
version = "1.0.0"
"#,
    )?;
    let broken = build_graph(&dir, None, None)?;
    assert!(!broken.diagnostics.is_empty());
    assert!(broken.schedule.is_empty());
    // Must not emit dangling selects edge for ghost@1.0.0.
    assert!(
        !broken
            .edges
            .iter()
            .any(|e| e.kind == "selects" && e.to == "brick:ghost@1.0.0")
    );
    // Must omit ambiguous selected_provider on capability:motion.
    let motion = broken
        .nodes
        .iter()
        .find(|n| n.id == "capability:motion")
        .ok_or("missing capability:motion")?;
    assert!(motion.selected_provider.is_none());

    // Live mode on an empty directory uses runtime_only and does not fabricate control:* nodes.
    let empty_dir = temp_dir("runtime_only")?;
    let snapshot = LiveSnapshot {
        state: "paused".into(),
        tick: 4,
        controls: vec![ControlDescriptor {
            address: "spawner/spawn".into(),
            brick: "spawner".into(),
            name: "spawn".into(),
            capability: None,
            params: BTreeMap::from([("count".into(), FieldType::U64)]),
        }],
        entity_kinds: vec!["enemy".into(), "player".into()],
    };
    let live = build_graph(&empty_dir, None, Some(&snapshot))?;
    assert_eq!(live.mode, "live");
    let session = live.session.as_ref().ok_or("missing live session")?;
    assert_eq!(session.binding, "runtime_only");
    assert_eq!(session.tick, 4);
    assert_eq!(session.controls.len(), 1);
    assert!(live.nodes.iter().any(|n| n.id == "entity:enemy"));
    assert!(live.nodes.iter().any(|n| n.id == "entity:player"));
    assert!(
        !live.nodes.iter().any(|n| n.kind == "control"),
        "live runtime_only must not fabricate control:* nodes"
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&empty_dir);
    Ok(())
}

#[test]
fn renderers_escape_hostile_payloads_and_are_byte_identical_across_directories() -> TestResult {
    let dir_a = temp_dir("render_a")?;
    let dir_b = temp_dir("render_b")?;

    let alpha_toml = r#"
name = "alpha"
version = "1.0.0"
status = "in-progress"
provides = ["motion"]

[capabilities.motion]
events = ["Moved"]
controls = ["nudge"]

[events.Moved]
fields = { dx = "f32" }

[controls.nudge]
effect = "write"
event = "Moved"
params = { dx = "f32" }

[systems.step]
phase = "simulate"
sends = ["alpha/Moved"]
"#;
    let beta_toml = r#"
name = "beta"
version = "0.1.0"
status = "planned"
provides = ["audio"]

[capabilities.audio]
events = ["Beep"]

[events.Beep]
fields = { tone = "f32" }

[systems.play]
phase = "react"
receives = ["beta/Beep"]
"#;
    let game_toml = "[bricks.alpha]\nversion = \"1.0.0\"\n";
    let alpha_sha = sha256::hex_digest(alpha_toml.as_bytes());
    let hostile_results = format!(
        r#"{{
  "schema_version": 1,
  "results": [
    {{
      "brick": "alpha",
      "version": "1.0.0",
      "status": "failing",
      "manifest_sha256": "{alpha_sha}",
      "summary": "<script>alert('xss')</script> & \"quotes\" [brackets]"
    }}
  ]
}}"#
    );

    // Populate dir_a in forward order and dir_b in reverse order.
    fs::create_dir_all(dir_a.join("bricks/alpha"))?;
    fs::create_dir_all(dir_a.join("bricks/beta"))?;
    fs::create_dir_all(dir_a.join(".marrow"))?;
    fs::write(dir_a.join("bricks/alpha/brick.toml"), alpha_toml)?;
    fs::write(dir_a.join("bricks/beta/brick.toml"), beta_toml)?;
    fs::write(dir_a.join("game.toml"), game_toml)?;
    fs::write(dir_a.join(".marrow/test-results.json"), &hostile_results)?;

    fs::create_dir_all(dir_b.join("bricks/beta"))?;
    fs::create_dir_all(dir_b.join("bricks/alpha"))?;
    fs::create_dir_all(dir_b.join(".marrow"))?;
    fs::write(dir_b.join("bricks/beta/brick.toml"), beta_toml)?;
    fs::write(dir_b.join("bricks/alpha/brick.toml"), alpha_toml)?;
    fs::write(dir_b.join("game.toml"), game_toml)?;
    fs::write(dir_b.join(".marrow/test-results.json"), &hostile_results)?;

    let model_a = build_graph(&dir_a, None, None)?;
    let model_b = build_graph(&dir_b, None, None)?;
    assert_eq!(model_a, model_b);

    let out_a = temp_dir("out_a")?;
    let out_b = temp_dir("out_b")?;
    let summary_a = write_graph_files(&model_a, &out_a)?;
    let summary_b = write_graph_files(&model_b, &out_b)?;
    assert_eq!(
        summary_a.files,
        vec!["graph.json", "graph.html", "graph.mmd"]
    );
    assert_eq!(summary_a.node_count, summary_b.node_count);
    assert_eq!(summary_a.edge_count, summary_b.edge_count);

    for file in ["graph.json", "graph.html", "graph.mmd"] {
        assert_eq!(
            fs::read(out_a.join(file))?,
            fs::read(out_b.join(file))?,
            "{file} must be byte-identical across directories"
        );
    }

    let html = render_html(&model_a);
    assert!(!html.contains("http://") && !html.contains("https://"));
    assert!(!html.contains("<form") && !html.contains("<button"));
    assert!(!html.contains("<script>alert"));
    assert!(html.contains("&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt;"));
    assert!(html.contains("&amp; &quot;quotes&quot;"));
    assert!(html.contains("failing"));
    assert!(html.contains("no test results"));

    let mmd = render_mermaid(&model_a);
    assert!(mmd.starts_with("flowchart LR\n"));
    assert!(mmd.contains("classDef planned"));
    assert!(mmd.contains("classDef failing"));
    assert!(mmd.contains("classDef stale"));
    assert!(mmd.contains("classDef missing"));
    assert!(mmd.contains("brick_manifest"));

    let json_text = render_json(&model_a)?;
    assert_eq!(json_text, fs::read_to_string(out_a.join("graph.json"))?);

    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
    let _ = fs::remove_dir_all(&out_a);
    let _ = fs::remove_dir_all(&out_b);
    Ok(())
}

#[test]
fn live_capability_control_aliases_match_and_dependency_blocked_system_is_not_tied() -> TestResult {
    let dir = temp_dir("alias_and_tie")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::create_dir_all(dir.join("bricks/beta"))?;

    // alpha has a single system `early` in `simulate` plus a capability-exported control.
    // beta has `first` -> `second` in `simulate`.
    // In Kahn ready-set order:
    //   step 1: ready = {alpha/early, beta/first} -> tie between alpha/early and beta/first; pop alpha/early
    //   step 2: ready = {beta/first}              -> pop beta/first, unlock beta/second
    //   step 3: ready = {beta/second}             -> pop beta/second (NEVER competed with alpha/early!)
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        r#"
name = "alpha"
version = "1.0.0"
provides = ["motion"]

[capabilities.motion]
events = ["Moved"]
controls = ["nudge"]

[events.Moved]
fields = { dx = "f32" }

[controls.nudge]
effect = "write"
event = "Moved"
params = { dx = "f32" }

[systems.early]
phase = "simulate"
sends = ["alpha/Moved"]
"#,
    )?;
    fs::write(
        dir.join("bricks/beta/brick.toml"),
        r#"
name = "beta"
version = "1.0.0"

[events.Step]
fields = { n = "u64" }

[systems.first]
phase = "simulate"
sends = ["beta/Step"]

[systems.second]
phase = "simulate"
after = ["first"]
receives = ["beta/Step"]
"#,
    )?;
    fs::write(
        dir.join("game.toml"),
        "[bricks.alpha]\nversion = \"1.0.0\"\n[bricks.beta]\nversion = \"1.0.0\"\n",
    )?;

    // Live snapshot matches ControlBus::describe() output: both concrete and capability alias.
    let mut params = BTreeMap::new();
    params.insert("dx".into(), FieldType::F32);
    let snapshot = LiveSnapshot {
        state: "paused".into(),
        tick: 0,
        controls: vec![
            ControlDescriptor {
                address: "alpha/nudge".into(),
                brick: "alpha".into(),
                name: "nudge".into(),
                capability: None,
                params: params.clone(),
            },
            ControlDescriptor {
                address: "cap:motion/nudge".into(),
                brick: "alpha".into(),
                name: "nudge".into(),
                capability: Some("motion".into()),
                params,
            },
        ],
        entity_kinds: vec![],
    };

    let model = build_graph(&dir, None, Some(&snapshot))?;
    // No false session.project_mismatch when capability aliases are present.
    assert!(
        !model
            .diagnostics
            .iter()
            .any(|d| d.code == "session.project_mismatch"),
        "expected no session.project_mismatch, got: {:?}",
        model.diagnostics
    );

    // beta/second was dependency-blocked while alpha/early ran and never competed in ready set.
    let early = model
        .schedule
        .iter()
        .find(|s| s.brick == "alpha" && s.system == "early")
        .ok_or("missing alpha/early")?;
    let first = model
        .schedule
        .iter()
        .find(|s| s.brick == "beta" && s.system == "first")
        .ok_or("missing beta/first")?;
    let second = model
        .schedule
        .iter()
        .find(|s| s.brick == "beta" && s.system == "second")
        .ok_or("missing beta/second")?;
    assert!(early.sources.iter().any(|s| s == "kernel_tie_break"));
    assert!(first.sources.iter().any(|s| s == "kernel_tie_break"));
    assert!(
        !second.sources.iter().any(|s| s == "kernel_tie_break"),
        "dependency-blocked beta/second must not carry kernel_tie_break: {:?}",
        second.sources
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn hyphenated_brick_tie_break_matches_tuple_ordering() -> TestResult {
    let dir = temp_dir("hyphen_tie")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::create_dir_all(dir.join("bricks/alpha-beta"))?;

    // Tuple order compares ("alpha", "first") < ("alpha-beta", "peer"),
    // whereas ASCII string order would wrongly sort "alpha-beta/peer" < "alpha/first"
    // because '-' (45) < '/' (47).
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        r#"
name = "alpha"
version = "1.0.0"

[events.Step]
fields = { n = "u64" }

[systems.first]
phase = "simulate"
sends = ["alpha/Step"]

[systems.second]
phase = "simulate"
after = ["first"]
receives = ["alpha/Step"]
"#,
    )?;
    fs::write(
        dir.join("bricks/alpha-beta/brick.toml"),
        r#"
name = "alpha-beta"
version = "1.0.0"

[events.Ping]
fields = { n = "u64" }

[systems.peer]
phase = "simulate"
sends = ["alpha-beta/Ping"]
"#,
    )?;
    fs::write(
        dir.join("game.toml"),
        "[bricks.alpha]\nversion = \"1.0.0\"\n[bricks.alpha-beta]\nversion = \"1.0.0\"\n",
    )?;

    let model = build_graph(&dir, None, None)?;
    let second = model
        .schedule
        .iter()
        .find(|s| s.brick == "alpha" && s.system == "second")
        .ok_or("missing alpha/second")?;
    assert!(
        second.sources.iter().any(|s| s == "kernel_tie_break"),
        "alpha/second competes with alpha-beta/peer under tuple order: {:?}",
        second.sources
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn write_graph_files_is_atomic_on_target_directory_conflict() -> TestResult {
    let dir = temp_dir("atomic_write")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
    )?;
    let model = build_graph(&dir, None, None)?;

    let out = dir.join("out");
    fs::create_dir_all(out.join("graph.html"))?;
    fs::write(out.join("graph.json"), "PREVIOUS_JSON")?;

    let err = write_graph_files(&model, &out)
        .err()
        .ok_or("expected io.failed when graph.html is a directory")?;
    assert_eq!(err.code, "io.failed");
    assert_eq!(
        fs::read_to_string(out.join("graph.json"))?,
        "PREVIOUS_JSON",
        "prior graph.json must not be overwritten on failure"
    );
    assert!(!out.join("graph.mmd").exists());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn invalid_utf8_test_results_returns_graph_invalid_test_results() -> TestResult {
    let dir = temp_dir("utf8_results")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
    )?;
    let bad_report = dir.join("bad-results.json");
    fs::write(&bad_report, [0xff_u8])?;

    let err = build_graph(&dir, Some(&bad_report), None)
        .err()
        .ok_or("expected graph.invalid_test_results for invalid UTF-8")?;
    assert_eq!(err.code, "graph.invalid_test_results");

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

// Runs on macOS too: escaping is pure byte work and never touches the disk.
#[cfg(unix)]
#[test]
fn non_utf8_directory_names_escape_into_distinct_graph_paths() -> TestResult {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let fe = eng_control::graph::escape_path_segment(OsStr::from_bytes(&[0xfe]));
    let ff = eng_control::graph::escape_path_segment(OsStr::from_bytes(&[0xff]));
    assert_ne!(fe, ff, "distinct directory names collapsed into one path");
    assert_eq!(
        eng_control::graph::escape_path_segment(OsStr::from_bytes(b"alpha")),
        "alpha"
    );
    assert_eq!(
        eng_control::graph::escape_path_segment(OsStr::from_bytes(b"a%b")),
        "a%25b",
        "a literal percent must escape, or escapes stop being injective"
    );
    assert_eq!(
        eng_control::graph::escape_path_segment(OsStr::from_bytes(&[b'a', 0xfe, b'b'])),
        "a%FEb"
    );
    assert_eq!(
        eng_control::graph::escape_path_segment(OsStr::from_bytes("a-b".as_bytes())),
        "a-b"
    );
    // A name ending mid-sequence escapes the dangling bytes too.
    assert_eq!(
        eng_control::graph::escape_path_segment(OsStr::from_bytes(&[0xc3])),
        "%C3"
    );
    assert_eq!(
        eng_control::graph::escape_path_segment(OsStr::from_bytes(&[b'a', 0xc3])),
        "a%C3"
    );
    Ok(())
}

// macOS refuses non-UTF-8 directory names at the filesystem layer, so the
// end-to-end fixture can only exist on other unixes.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn distinct_non_utf8_brick_directories_do_not_collapse() -> TestResult {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = temp_dir("non_utf8_dirs")?;
    let d1 = dir.join("bricks").join(OsStr::from_bytes(&[0xfe]));
    let d2 = dir.join("bricks").join(OsStr::from_bytes(&[0xff]));
    fs::create_dir_all(&d1)?;
    fs::create_dir_all(&d2)?;
    fs::write(
        d1.join("brick.toml"),
        "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
    )?;
    fs::write(
        d2.join("brick.toml"),
        "name = \"beta\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
    )?;

    let model = build_graph(&dir, None, None)?;
    assert!(model.nodes.iter().any(|n| n.id == "brick:alpha@0.1.0"));
    assert!(model.nodes.iter().any(|n| n.id == "brick:beta@0.1.0"));
    let paths: Vec<&str> = model
        .nodes
        .iter()
        .filter_map(|n| n.manifest_path.as_deref())
        .collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert_ne!(paths[0], paths[1], "both bricks claim the same file");

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn mermaid_escape_preserves_literal_hash_entity_sequences_and_as_str_takes_ref() -> TestResult {
    let as_str_fn: fn(&eng_brick::BrickStatus) -> &'static str = eng_brick::BrickStatus::as_str;
    assert_eq!(as_str_fn(&eng_brick::BrickStatus::Planned), "planned");

    let escaped = eng_control::graph_render::escape_mermaid("literal #65; and #quot; and end");
    assert_eq!(escaped, "literal #35;65; and #35;quot; and end");

    let dir = temp_dir("cycle_and_competing")?;
    fs::create_dir_all(dir.join("bricks/p1"))?;
    fs::create_dir_all(dir.join("bricks/p2"))?;
    fs::write(
        dir.join("bricks/p1/brick.toml"),
        "name = \"p1\"\nversion = \"1.0.0\"\nprovides = [\"renderer\"]\n[capabilities.renderer]\nevents = []\n",
    )?;
    fs::write(
        dir.join("bricks/p2/brick.toml"),
        "name = \"p2\"\nversion = \"1.0.0\"\nprovides = [\"renderer\"]\n[capabilities.renderer]\nevents = []\n",
    )?;
    fs::write(
        dir.join("game.toml"),
        "[bricks.p1]\nversion = \"1.0.0\"\n[bricks.p2]\nversion = \"1.0.0\"\n",
    )?;

    let model = build_graph(&dir, None, None)?;
    assert!(
        model
            .diagnostics
            .iter()
            .any(|d| d.code == "brick.competing_providers"),
        "expected brick.competing_providers diagnostic: {:?}",
        model.diagnostics
    );
    let cap = model
        .nodes
        .iter()
        .find(|n| n.id == "capability:renderer")
        .ok_or("missing capability:renderer")?;
    assert!(
        cap.selected_provider.is_none(),
        "ambiguous capability must omit selected_provider"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn concurrent_write_graph_files_succeeds_without_temp_collisions() -> TestResult {
    use std::sync::{Arc, Barrier};
    use std::thread;

    let dir = temp_dir("concurrent_write")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
    )?;
    let model = Arc::new(build_graph(&dir, None, None)?);
    let out = Arc::new(dir.join("out"));
    fs::create_dir_all(&*out)?;

    let barrier = Arc::new(Barrier::new(16));
    let mut handles = Vec::with_capacity(16);
    for _ in 0..16 {
        let model = Arc::clone(&model);
        let out = Arc::clone(&out);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            barrier.wait();
            write_graph_files(&model, &out)
        }));
    }

    for handle in handles {
        let res = handle.join().map_err(|_panic| "worker thread panicked")?;
        assert!(res.is_ok(), "concurrent write_graph_files failed: {res:?}");
    }

    assert!(out.join("graph.json").is_file());
    assert!(out.join("graph.html").is_file());
    assert!(out.join("graph.mmd").is_file());
    for entry in fs::read_dir(&*out)? {
        let name = entry?.file_name().display().to_string();
        assert!(!name.starts_with(".graph.tmp."), "leftover staging: {name}");
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn concurrent_different_model_writes_never_leave_mixed_generation_output() -> TestResult {
    use std::sync::{Arc, Barrier};
    use std::thread;

    let dir = temp_dir("concurrent_multi_model")?;
    let names = ["alpha", "beta", "gamma", "delta"];
    let mut models = Vec::new();
    for name in names {
        let proj = dir.join(format!("proj_{name}"));
        fs::create_dir_all(proj.join(format!("bricks/{name}")))?;
        fs::write(
            proj.join(format!("bricks/{name}/brick.toml")),
            format!("name = \"{name}\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n"),
        )?;
        models.push(Arc::new(build_graph(&proj, None, None)?));
    }

    let out = Arc::new(dir.join("out"));
    fs::create_dir_all(&*out)?;

    for round in 0..20 {
        let barrier = Arc::new(Barrier::new(16));
        let mut handles = Vec::with_capacity(16);
        for idx in 0..16 {
            let model = Arc::clone(&models[idx % models.len()]);
            let out = Arc::clone(&out);
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                write_graph_files(&model, &out)
            }));
        }
        for handle in handles {
            let res = handle.join().map_err(|_panic| "worker thread panicked")?;
            assert!(res.is_ok(), "round {round} write failed: {res:?}");
        }

        let json_text = fs::read_to_string(out.join("graph.json"))?;
        let html_text = fs::read_to_string(out.join("graph.html"))?;
        let mmd_text = fs::read_to_string(out.join("graph.mmd"))?;

        let winner = names
            .iter()
            .copied()
            .find(|name| json_text.contains(&format!("brick:{name}@0.1.0")))
            .ok_or("graph.json did not match any written model")?;
        assert!(
            html_text.contains(&format!("brick:{winner}@0.1.0")),
            "round {round}: graph.html did not match graph.json winner {winner}"
        );
        assert!(
            mmd_text.contains(&format!("{winner}@0.1.0")),
            "round {round}: graph.mmd did not match graph.json winner {winner}"
        );
        for other in names.iter().copied().filter(|n| *n != winner) {
            assert!(
                !html_text.contains(&format!("brick:{other}@0.1.0")),
                "round {round}: graph.html leaked other model {other}"
            );
            assert!(
                !mmd_text.contains(&format!("{other}@0.1.0")),
                "round {round}: graph.mmd leaked other model {other}"
            );
        }
        for entry in fs::read_dir(&*out)? {
            let name = entry?.file_name().display().to_string();
            assert!(
                !name.starts_with(".graph.tmp."),
                "round {round}: leftover staging entry {name}"
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn graph_contract_invariants_and_renderer_outputs_are_locked_down() -> TestResult {
    let dir = temp_dir("contract_invariants")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::create_dir_all(dir.join("bricks/beta"))?;
    fs::create_dir_all(dir.join("bricks/gamma"))?;
    fs::create_dir_all(dir.join("bricks/delta"))?;
    fs::create_dir_all(dir.join("bricks/unused"))?;

    fs::write(
        dir.join("game.toml"),
        r#"[bricks.alpha]
version = "1.0.0"

[bricks.beta]
version = "1.0.0"

[bricks.gamma]
version = "1.0.0"

[bricks.delta]
version = "1.0.0"
"#,
    )?;
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        r#"name = "alpha"
version = "1.0.0"
provides = ["renderer"]

[capabilities.renderer]
events = ["Drawn"]
controls = ["poke"]

[events.Drawn]
fields = { frame = "i64" }

[events.Internal]
fields = { x = "i64" }

[controls.poke]
effect = "write"
event = "Drawn"
params = { frame = "i64" }

[controls.local-only]
effect = "write"
event = "Internal"
params = { x = "i64" }

[systems.draw-sys]
phase = "react"
sends = ["alpha/Drawn"]

[systems.sim-a]
phase = "simulate"
sends = ["alpha/Internal"]

[systems.sim-b]
phase = "simulate"
after = ["sim-a"]
"#,
    )?;
    for (name, ver) in [
        ("beta", "1.0.0"),
        ("gamma", "1.0.0"),
        ("delta", "1.0.0"),
        ("unused", "1.0.0"),
    ] {
        fs::write(
            dir.join(format!("bricks/{name}/brick.toml")),
            format!("name = \"{name}\"\nversion = \"{ver}\"\nstatus = \"implemented\"\n"),
        )?;
    }

    let alpha_sha =
        eng_control::sha256::hex_digest(&fs::read(dir.join("bricks/alpha/brick.toml"))?);
    let beta_sha = eng_control::sha256::hex_digest(&fs::read(dir.join("bricks/beta/brick.toml"))?);
    let wrong_sha = "0".repeat(64);
    fs::create_dir_all(dir.join(".marrow"))?;
    fs::write(
        dir.join(".marrow/test-results.json"),
        serde_json::json!({
            "schema_version": 1,
            "results": [
                { "brick": "alpha", "version": "1.0.0", "status": "passing", "manifest_sha256": alpha_sha },
                { "brick": "beta", "version": "1.0.0", "status": "failing", "manifest_sha256": beta_sha, "summary": "2 assertions failed" },
                { "brick": "gamma", "version": "1.0.0", "status": "passing", "manifest_sha256": wrong_sha },
                { "brick": "delta", "version": "0.9.0", "status": "failing", "manifest_sha256": wrong_sha }
            ]
        })
        .to_string(),
    )?;

    // 1. Live session with mismatched controls verifies binding="unverified" and session.project_mismatch.
    let mismatch_snap = LiveSnapshot {
        state: "paused".to_owned(),
        tick: 5,
        controls: vec![eng_brick::ControlDescriptor {
            address: "other/ctl".to_owned(),
            brick: "other".to_owned(),
            name: "ctl".to_owned(),
            capability: None,
            params: std::collections::BTreeMap::new(),
        }],
        entity_kinds: Vec::new(),
    };
    let model = build_graph(&dir, None, Some(&mismatch_snap))?;

    // module:game emitted.
    assert!(
        model
            .nodes
            .iter()
            .any(|n| n.id == "module:game" && n.kind == "module")
    );
    // selection selected vs available.
    let alpha = model
        .nodes
        .iter()
        .find(|n| n.id == "brick:alpha@1.0.0")
        .ok_or("missing alpha")?;
    let unused = model
        .nodes
        .iter()
        .find(|n| n.id == "brick:unused@1.0.0")
        .ok_or("missing unused")?;
    assert_eq!(alpha.selection.as_deref(), Some("selected"));
    assert_eq!(unused.selection.as_deref(), Some("available"));
    // failing brick summary field (LLD 04 line 199: `summary`).
    let beta = model
        .nodes
        .iter()
        .find(|n| n.id == "brick:beta@1.0.0")
        .ok_or("missing beta")?;
    assert_eq!(beta.test_status.as_deref(), Some("failing"));
    assert_eq!(beta.summary.as_deref(), Some("2 assertions failed"));
    // selected_provider set on healthy project.
    let cap = model
        .nodes
        .iter()
        .find(|n| n.id == "capability:renderer")
        .ok_or("missing capability:renderer")?;
    assert_eq!(cap.selected_provider.as_deref(), Some("alpha"));
    // capability_aliases and exported_by present even when empty, and populated when exported.
    let poke = model
        .nodes
        .iter()
        .find(|n| n.id == "control:alpha@1.0.0/poke")
        .ok_or("missing poke")?;
    assert_eq!(
        poke.capability_aliases.as_deref(),
        Some(&["cap:renderer/poke".to_owned()][..])
    );
    assert_eq!(poke.usage.as_deref(), Some("unknown"));
    let local_ctl = model
        .nodes
        .iter()
        .find(|n| n.id == "control:alpha@1.0.0/local-only")
        .ok_or("missing local-only")?;
    assert_eq!(local_ctl.capability_aliases.as_deref(), Some(&[][..]));
    let drawn = model
        .nodes
        .iter()
        .find(|n| n.id == "event:alpha@1.0.0/Drawn")
        .ok_or("missing Drawn")?;
    assert_eq!(
        drawn.exported_by.as_deref(),
        Some(&["renderer".to_owned()][..])
    );
    let internal_ev = model
        .nodes
        .iter()
        .find(|n| n.id == "event:alpha@1.0.0/Internal")
        .ok_or("missing Internal")?;
    assert_eq!(internal_ev.exported_by.as_deref(), Some(&[][..]));
    // Verify JSON serialization retains empty capability_aliases / exported_by and `summary`.
    let json_val: serde_json::Value = serde_json::from_str(&render_json(&model)?)?;
    let json_nodes = json_val["nodes"].as_array().ok_or("nodes array")?;
    let json_beta = json_nodes
        .iter()
        .find(|n| n["id"] == "brick:beta@1.0.0")
        .ok_or("json beta")?;
    assert_eq!(json_beta["summary"], "2 assertions failed");
    let json_local_ctl = json_nodes
        .iter()
        .find(|n| n["id"] == "control:alpha@1.0.0/local-only")
        .ok_or("json local-only")?;
    assert_eq!(json_local_ctl["capability_aliases"], serde_json::json!([]));
    let json_internal_ev = json_nodes
        .iter()
        .find(|n| n["id"] == "event:alpha@1.0.0/Internal")
        .ok_or("json Internal")?;
    assert_eq!(json_internal_ev["exported_by"], serde_json::json!([]));

    // Edge kinds: selects, sends, triggers; and strict edge sort order.
    assert!(model.edges.iter().any(|e| {
        e.from == "module:game" && e.to == "brick:alpha@1.0.0" && e.kind == "selects"
    }));
    assert!(model.edges.iter().any(|e| {
        e.from == "brick:alpha@1.0.0" && e.to == "event:alpha@1.0.0/Drawn" && e.kind == "sends"
    }));
    assert!(model.edges.iter().any(|e| {
        e.from == "control:alpha@1.0.0/poke"
            && e.to == "event:alpha@1.0.0/Drawn"
            && e.kind == "triggers"
    }));
    let mut sorted_edges = model.edges.clone();
    sorted_edges.sort_by(|a, b| {
        (
            a.from.as_str(),
            a.kind.as_str(),
            a.to.as_str(),
            a.source.as_str(),
            a.system.as_deref().unwrap_or(""),
        )
            .cmp(&(
                b.from.as_str(),
                b.kind.as_str(),
                b.to.as_str(),
                b.source.as_str(),
                b.system.as_deref().unwrap_or(""),
            ))
    });
    assert_eq!(
        model.edges, sorted_edges,
        "edges must be canonically sorted"
    );

    // Schedule has brick_manifest source.
    assert!(
        model
            .schedule
            .iter()
            .any(|row| row.system == "sim-b" && row.sources.iter().any(|s| s == "brick_manifest")),
        "expected brick_manifest schedule provenance"
    );

    // Live binding = "unverified" and session.project_mismatch emitted.
    let session = model.session.as_ref().ok_or("missing session")?;
    assert_eq!(session.binding, "unverified");
    assert_eq!(session.tick, 5);
    assert!(
        model
            .diagnostics
            .iter()
            .any(|d| d.code == "session.project_mismatch"),
        "expected session.project_mismatch diagnostic"
    );

    // HTML contains passing/failing/stale/missing badges, diagnostics, and schedule.
    let html = render_html(&model);
    assert!(html.contains("test-passing"));
    assert!(html.contains("test-failing"));
    assert!(html.contains("2 assertions failed"));
    assert!(html.contains("test-stale"));
    assert!(html.contains("stale (was passing)"));
    assert!(html.contains("stale (was failing)"));
    assert!(html.contains("test-missing"));
    assert!(html.contains("session.project_mismatch"));
    assert!(html.contains("sim-b"));

    // Mermaid contains passing/failing/stale/missing classes and escapes ", <, >, &, \n, ].
    let mmd = render_mermaid(&model);
    assert!(mmd.contains(":::passing"));
    assert!(mmd.contains(":::failing"));
    assert!(mmd.contains(":::stale"));
    assert!(mmd.contains(":::missing"));
    let mut hostile_model = model.clone();
    hostile_model
        .nodes
        .iter_mut()
        .find(|n| n.kind == "brick")
        .ok_or("missing brick node")?
        .name = "a\"b<script>&\nc\rd[e]".to_owned();
    let hostile_mmd = render_mermaid(&hostile_model);
    assert!(hostile_mmd.contains("#quot;"));
    assert!(hostile_mmd.contains("&lt;script&gt;"));
    assert!(hostile_mmd.contains("&amp;"));
    assert!(hostile_mmd.contains("#91;e#93;"));
    assert!(!hostile_mmd.contains("<script>"));
    assert!(
        !hostile_mmd
            .lines()
            .any(|l| l.contains("a#quot;b") && l.contains('\r'))
    );

    // 2. Test-results validation errors: schema_version != 1, bad sha256, malformed JSON, missing explicit file.
    let bad_ver = dir.join("bad_ver.json");
    fs::write(&bad_ver, r#"{"schema_version": 2, "results": []}"#)?;
    assert_eq!(
        build_graph(&dir, Some(&bad_ver), None)
            .err()
            .ok_or("expected bad schema_version error")?
            .code,
        "graph.invalid_test_results"
    );

    let bad_sha = dir.join("bad_sha.json");
    fs::write(
        &bad_sha,
        r#"{"schema_version": 1, "results": [{"brick": "alpha", "version": "1.0.0", "status": "passing", "manifest_sha256": "not-64-hex"}]}"#,
    )?;
    assert_eq!(
        build_graph(&dir, Some(&bad_sha), None)
            .err()
            .ok_or("expected bad sha error")?
            .code,
        "graph.invalid_test_results"
    );

    let malformed = dir.join("malformed.json");
    fs::write(&malformed, "{not valid json")?;
    assert_eq!(
        build_graph(&dir, Some(&malformed), None)
            .err()
            .ok_or("expected malformed json error")?
            .code,
        "graph.invalid_test_results"
    );

    let missing_explicit = dir.join("does_not_exist.json");
    assert_eq!(
        build_graph(&dir, Some(&missing_explicit), None)
            .err()
            .ok_or("expected missing explicit test-results error")?
            .code,
        "io.failed"
    );

    // 3. Non-UTF-8 game.toml returns brick.invalid_manifest with relative file "game.toml".
    let bad_game_dir = temp_dir("non_utf8_game_toml")?;
    fs::write(bad_game_dir.join("game.toml"), [0xffu8, 0xfe, 0x00])?;
    let game_err = build_graph(&bad_game_dir, None, None)
        .err()
        .ok_or("expected non-UTF-8 game.toml error")?;
    assert_eq!(game_err.code, "brick.invalid_manifest");
    assert_eq!(game_err.file(), Some("game.toml"));

    // 5. eng brick new writes status = "in-progress" so empty stubs never appear as implemented.
    let scaffold_dir = temp_dir("brick_new_status")?;
    fs::write(scaffold_dir.join("game.toml"), "")?;
    eng_control::project::new_brick(&scaffold_dir, "wip-brick", &[])?;
    let scaffold_graph = build_graph(&scaffold_dir, None, None)?;
    let wip = scaffold_graph
        .nodes
        .iter()
        .find(|n| n.id == "brick:wip-brick@0.1.0")
        .ok_or("missing wip-brick node")?;
    assert_eq!(wip.status.as_deref(), Some("in-progress"));
    let _ = fs::remove_dir_all(&scaffold_dir);

    // 4. Broken project (resolve failure) with live controls still emits session.project_mismatch.
    let broken_dir = temp_dir("broken_live_mismatch")?;
    fs::write(
        broken_dir.join("game.toml"),
        "[bricks.missing-brick]\nversion = \"1.0.0\"\n",
    )?;
    let broken_model = build_graph(&broken_dir, None, Some(&mismatch_snap))?;
    assert!(
        broken_model
            .diagnostics
            .iter()
            .any(|d| d.code == "session.project_mismatch"),
        "expected session.project_mismatch on broken project with live controls"
    );

    // 4b. Brick catalog without game.toml + live controls does NOT emit session.project_mismatch.
    let catalog_only = temp_dir("catalog_only_live")?;
    fs::create_dir_all(catalog_only.join("bricks/alpha"))?;
    fs::write(
        catalog_only.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"1.0.0\"\nstatus = \"planned\"\n",
    )?;
    let catalog_model = build_graph(&catalog_only, None, Some(&mismatch_snap))?;
    assert!(
        !catalog_model
            .diagnostics
            .iter()
            .any(|d| d.code == "session.project_mismatch"),
        "brick catalog without game.toml must not emit session.project_mismatch"
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad_game_dir);
    let _ = fs::remove_dir_all(&broken_dir);
    let _ = fs::remove_dir_all(&catalog_only);
    Ok(())
}

#[test]
fn orphan_stage_dirs_are_swept_lock_dir_points_at_lockfile_and_tween_is_stateless() -> TestResult {
    // 1. Orphaned .graph.tmp.* staging dir from an interrupted/killed writer is swept on next write.
    let dir = temp_dir("orphan_sweep_and_lock_dir")?;
    fs::create_dir_all(dir.join("bricks/alpha"))?;
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
    )?;
    let model = build_graph(&dir, None, None)?;

    let out = dir.join("out");
    let orphan = out.join(".graph.tmp.99999.0");
    fs::create_dir_all(&orphan)?;
    fs::write(orphan.join("graph.json"), b"partial")?;
    let unrelated_file = out.join(".graph.tmp.notes");
    fs::write(&unrelated_file, b"keep me")?;
    let unrelated_dir = out.join(".graph.tmp.archive");
    fs::create_dir_all(&unrelated_dir)?;
    fs::write(unrelated_dir.join("saved.txt"), b"keep me too")?;
    let numeric_file = out.join(".graph.tmp.12345.0");
    fs::write(&numeric_file, b"file not dir")?;
    write_graph_files(&model, &out)?;
    assert!(
        !orphan.exists(),
        "orphaned writer staging dir must be swept under the lock"
    );
    assert!(
        unrelated_file.is_file(),
        "unrelated .graph.tmp.* regular file must be preserved"
    );
    assert!(
        unrelated_dir.join("saved.txt").is_file(),
        "unrelated .graph.tmp.* directory must be preserved"
    );
    assert!(
        numeric_file.is_file(),
        "regular file matching .graph.tmp.<u32>.<u64> must not be deleted"
    );
    assert!(out.join("graph.json").is_file());

    // 2. Pre-existing `.graph.lock` directory returns io.failed pointing at `.graph.lock`.
    let bad_out = dir.join("bad_out");
    let bad_lock = bad_out.join(".graph.lock");
    fs::create_dir_all(&bad_lock)?;
    let err = write_graph_files(&model, &bad_out)
        .err()
        .ok_or("expected io.failed when .graph.lock is a directory")?;
    assert_eq!(err.code, "io.failed");
    assert!(
        err.message.contains(".graph.lock"),
        "expected .graph.lock in error message, got: {}",
        err.message
    );
    assert!(
        err.file().is_some_and(|f| f.ends_with(".graph.lock")),
        "expected .graph.lock in error file, got: {:?}",
        err.file()
    );

    // 3. bricks/tween/brick.toml declares stateless D042 / LLD 11c TweenSample (no brick memory).
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or("repo root")?
        .to_path_buf();
    let repo_graph = build_graph(&repo_root, None, None)?;
    let tween_sample = repo_graph
        .nodes
        .iter()
        .find(|n| n.id == "event:tween@0.1.0/TweenSample")
        .ok_or("missing stateless TweenSample event in bricks/tween/brick.toml")?;
    let fields = tween_sample
        .fields
        .as_ref()
        .ok_or("missing TweenSample fields")?;
    for key in [
        "target",
        "key",
        "start",
        "end",
        "elapsed_ticks",
        "duration_ticks",
    ] {
        assert!(fields.contains_key(key), "TweenSample missing field {key}");
    }
    assert!(
        !repo_graph
            .nodes
            .iter()
            .any(|n| n.id == "event:tween@0.1.0/StartTween"),
        "stateful StartTween event must not exist in bricks/tween/brick.toml"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
