//! Canonical, deterministic `GraphModel` builder for `eng graph` (LLD 04).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use eng_brick::{BrickManifest, ControlDescriptor, GameManifest, Version, resolve};
use eng_core::Slot;
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::schema::field_type_name;
use crate::sha256;

/// Renders one path segment losslessly for manifests and diagnostics: valid
/// UTF-8 passes through, while `%` and non-UTF-8 bytes become `%XX` escapes,
/// so distinct directory names never collapse into one displayed path.
pub fn escape_path_segment(raw: &std::ffi::OsStr) -> String {
    fn push_valid(out: &mut String, valid: &str) {
        for ch in valid.chars() {
            if ch == '%' {
                out.push_str("%25");
            } else {
                out.push(ch);
            }
        }
    }

    let mut out = String::new();
    let mut rest = raw.as_encoded_bytes();
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                push_valid(&mut out, valid);
                break;
            }
            Err(error) => {
                let good = error.valid_up_to();
                // valid_up_to bytes are valid UTF-8, so lossy conversion loses nothing.
                push_valid(&mut out, &String::from_utf8_lossy(&rest[..good]));
                let bad_len = error.error_len().unwrap_or(rest.len() - good);
                for byte in &rest[good..good + bad_len] {
                    out.push_str(&format!("%{byte:02X}"));
                }
                rest = &rest[good + bad_len..];
            }
        }
    }
    out
}

/// System summary attached to a `brick:*` node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrickSystemInfo {
    pub name: String,
    pub phase: String,
}

/// Control descriptor serialized inside `GraphModel.session.controls`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphControlInfo {
    pub address: String,
    pub brick: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    pub effect: String,
    pub params: BTreeMap<String, String>,
}

/// Live runtime snapshot supplied by `SessionHandle` when building a live graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSnapshot {
    pub state: String,
    pub tick: u64,
    pub controls: Vec<ControlDescriptor>,
    pub entity_kinds: Vec<String>,
}

/// Live session metadata attached to `GraphModel` in live mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSessionInfo {
    pub state: String,
    pub tick: u64,
    pub binding: String,
    pub controls: Vec<GraphControlInfo>,
}

/// One node in the canonical system graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_test_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<BrickSystemInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability_aliases: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_by: Option<Vec<String>>,
}

impl GraphNode {
    fn base(id: String, kind: &str, name: String) -> Self {
        Self {
            id,
            kind: kind.to_owned(),
            name,
            version: None,
            status: None,
            selection: None,
            test_status: None,
            last_test_status: None,
            summary: None,
            manifest_path: None,
            manifest_sha256: None,
            systems: Vec::new(),
            providers: None,
            selected_provider: None,
            address: None,
            capability_aliases: None,
            event: None,
            params: None,
            usage: None,
            fields: None,
            exported_by: None,
        }
    }
}

/// One directed edge in the canonical system graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
}

/// One resolved schedule entry in slot order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    pub slot: String,
    pub brick: String,
    pub system: String,
    pub after: Vec<String>,
    pub after_bricks: Vec<String>,
    pub sources: Vec<String>,
}

/// One non-fatal diagnostic recorded in `GraphModel.diagnostics`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphDiagnostic {
    pub code: String,
    pub message: String,
    pub hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Canonical, sorted system graph shared by JSON, HTML, Mermaid, JSON-RPC, and MCP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphModel {
    pub schema_version: u32,
    pub mode: String,
    pub project_root: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub schedule: Vec<ScheduleEntry>,
    pub diagnostics: Vec<GraphDiagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<LiveSessionInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestResultsFile {
    schema_version: u32,
    results: Vec<TestResultEntry>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum TestResultStatus {
    Passing,
    Failing,
}

impl TestResultStatus {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Passing => "passing",
            Self::Failing => "failing",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestResultEntry {
    brick: String,
    version: Version,
    status: TestResultStatus,
    manifest_sha256: String,
    #[serde(default)]
    summary: Option<String>,
}

struct ParsedTestResults {
    exact: BTreeMap<(String, Version), (TestResultStatus, String, Option<String>)>,
    by_brick: BTreeMap<String, BTreeMap<Version, TestResultStatus>>,
}

struct DiscoveredBrick {
    manifest: BrickManifest,
    manifest_path: String,
    manifest_sha256: String,
}

fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::Startup => "startup",
        Slot::Prepare => "prepare",
        Slot::Simulate => "simulate",
        Slot::React => "react",
        Slot::Draw => "draw",
    }
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "module" => 0,
        "capability" => 1,
        "brick" => 2,
        "entity" => 3,
        "control" => 4,
        "event" => 5,
        _ => 6,
    }
}

fn io_err(path: &Path, err: &std::io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("{}: {err}", path.display()),
        "Check the path and filesystem permissions.",
    )
    .with_file(path.display().to_string())
}

fn is_lower_hex_64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn load_test_results(
    project_root: &Path,
    explicit_path: Option<&Path>,
) -> Result<Option<ParsedTestResults>, EngineError> {
    let path = match explicit_path {
        Some(path) => {
            if !path.is_file() {
                return Err(EngineError::io(
                    "io.failed",
                    format!("Test results file '{}' does not exist.", path.display()),
                    "Pass an existing test-results JSON file or omit --test-results.",
                )
                .with_file(path.display().to_string()));
            }
            path.to_path_buf()
        }
        None => {
            let default_path = project_root.join(".marrow").join("test-results.json");
            if !default_path.is_file() {
                return Ok(None);
            }
            default_path
        }
    };

    let bytes = fs::read(&path).map_err(|err| io_err(&path, &err))?;
    let raw = String::from_utf8(bytes).map_err(|err| {
        EngineError::usage(
            "graph.invalid_test_results",
            format!("Invalid UTF-8 in test-results '{}': {err}", path.display()),
            "Provide a UTF-8 schema_version 1 JSON file with valid brick, version, status, and manifest_sha256 entries.",
        )
        .with_file(path.display().to_string())
    })?;
    let parsed: TestResultsFile = serde_json::from_str(&raw).map_err(|err| {
        EngineError::usage(
            "graph.invalid_test_results",
            format!("Invalid test-results JSON in '{}': {err}", path.display()),
            "Provide a schema_version 1 JSON file with valid brick, version, status, and manifest_sha256 entries.",
        )
        .with_file(path.display().to_string())
    })?;

    if parsed.schema_version != 1 {
        return Err(EngineError::usage(
            "graph.invalid_test_results",
            format!(
                "Unsupported test-results schema_version {} (expected 1).",
                parsed.schema_version
            ),
            "Set schema_version to 1.",
        )
        .with_file(path.display().to_string()));
    }

    let mut exact = BTreeMap::new();
    let mut by_brick: BTreeMap<String, BTreeMap<Version, TestResultStatus>> = BTreeMap::new();
    for entry in parsed.results {
        if entry.brick.is_empty() {
            return Err(EngineError::usage(
                "graph.invalid_test_results",
                "Test result entry has an empty brick name.",
                "Set brick to a valid brick name.",
            )
            .with_file(path.display().to_string()));
        }
        if !is_lower_hex_64(&entry.manifest_sha256) {
            return Err(EngineError::usage(
                "graph.invalid_test_results",
                format!(
                    "Invalid manifest_sha256 {:?} for {}@{}.",
                    entry.manifest_sha256, entry.brick, entry.version
                ),
                "Provide a lowercase 64-character hexadecimal SHA-256 digest.",
            )
            .with_file(path.display().to_string()));
        }
        let key = (entry.brick.clone(), entry.version);
        if exact
            .insert(key, (entry.status, entry.manifest_sha256, entry.summary))
            .is_some()
        {
            return Err(EngineError::usage(
                "graph.invalid_test_results",
                format!(
                    "Duplicate test-results entry for {}@{}.",
                    entry.brick, entry.version
                ),
                "Keep at most one result per (brick, version).",
            )
            .with_file(path.display().to_string()));
        }
        by_brick
            .entry(entry.brick)
            .or_default()
            .insert(entry.version, entry.status);
    }

    Ok(Some(ParsedTestResults { exact, by_brick }))
}

fn discover_bricks(project_root: &Path) -> Result<(bool, Vec<DiscoveredBrick>), EngineError> {
    let bricks_dir = project_root.join("bricks");
    if !bricks_dir.is_dir() {
        return Ok((false, Vec::new()));
    }

    let mut dirs: Vec<(std::ffi::OsString, PathBuf)> = Vec::new();
    let entries = fs::read_dir(&bricks_dir).map_err(|err| io_err(&bricks_dir, &err))?;
    for entry in entries {
        let entry = entry.map_err(|err| io_err(&bricks_dir, &err))?;
        let path = entry.path();
        if path.is_dir() {
            dirs.push((entry.file_name(), path));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    let mut bricks = Vec::new();
    let mut seen: BTreeMap<(String, Version), String> = BTreeMap::new();
    for (raw_name, dir_path) in dirs {
        let dir_name = escape_path_segment(&raw_name);
        let manifest_file = dir_path.join("brick.toml");
        if !manifest_file.is_file() {
            continue;
        }
        let rel_path = format!("bricks/{dir_name}/brick.toml");
        let bytes = fs::read(&manifest_file).map_err(|err| io_err(&manifest_file, &err))?;
        let digest = sha256::hex_digest(&bytes);
        let source = String::from_utf8(bytes).map_err(|err| {
            EngineError::project(
                "brick.invalid_manifest",
                format!("{rel_path} is not valid UTF-8: {err}"),
                "Save brick.toml as valid UTF-8.",
            )
            .with_file(rel_path.clone())
        })?;
        let manifest = BrickManifest::parse(&rel_path, &source)?;
        let key = (manifest.name().to_owned(), manifest.version());
        if let Some(first_path) = seen.insert(key, rel_path.clone()) {
            return Err(EngineError::project(
                "brick.invalid_manifest",
                format!(
                    "{} {} is declared twice, in {} and {}.",
                    manifest.name(),
                    manifest.version(),
                    first_path,
                    rel_path
                ),
                "Keep one manifest per (name, version) under bricks/.",
            )
            .with_file(rel_path));
        }
        bricks.push(DiscoveredBrick {
            manifest,
            manifest_path: rel_path,
            manifest_sha256: digest,
        });
    }

    Ok((true, bricks))
}

fn evaluate_test_status(
    brick_name: &str,
    version: Version,
    actual_sha256: &str,
    results: Option<&ParsedTestResults>,
) -> (String, Option<String>, Option<String>) {
    let Some(results) = results else {
        return ("missing".to_owned(), None, None);
    };
    if let Some((status, recorded_sha, summary)) =
        results.exact.get(&(brick_name.to_owned(), version))
    {
        if recorded_sha == actual_sha256 {
            return (status.as_str().to_owned(), None, summary.clone());
        }
        return ("stale".to_owned(), Some(status.as_str().to_owned()), None);
    }
    if let Some(versions) = results.by_brick.get(brick_name)
        && let Some((_, highest_status)) = versions.iter().next_back()
    {
        return (
            "stale".to_owned(),
            Some(highest_status.as_str().to_owned()),
            None,
        );
    }
    ("missing".to_owned(), None, None)
}

fn compute_schedule_entries(
    game: &GameManifest,
    bricks_by_name_ver: &BTreeMap<(String, Version), &BrickManifest>,
    plan: &eng_brick::Plan,
) -> Vec<ScheduleEntry> {
    let planned = plan.systems();

    // Simulate Kahn's ready-set ordering per slot (matching eng_core::schedule::order)
    // so `kernel_tie_break` is recorded only for systems that actually competed in a
    // ready set of size > 1 (never for dependency-blocked systems whose predecessors
    // had not yet run).
    let mut by_slot: BTreeMap<Slot, Vec<usize>> = BTreeMap::new();
    for (idx, sys) in planned.iter().enumerate() {
        by_slot.entry(sys.slot).or_default().push(idx);
    }

    let mut tied_systems: BTreeSet<(String, String)> = BTreeSet::new();
    for slot_indices in by_slot.values() {
        let mut key_by_str: BTreeMap<String, (String, String)> = BTreeMap::new();
        for &i in slot_indices {
            let tuple = (planned[i].brick.clone(), planned[i].name.clone());
            key_by_str.insert(format!("{}/{}", planned[i].brick, planned[i].name), tuple);
        }
        let mut in_degree: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut dependents: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();
        for &i in slot_indices {
            let key = (planned[i].brick.clone(), planned[i].name.clone());
            let mut deg = 0usize;
            for pred in &planned[i].after {
                if let Some(pred_tuple) = key_by_str.get(pred) {
                    deg += 1;
                    dependents
                        .entry(pred_tuple.clone())
                        .or_default()
                        .push(key.clone());
                }
            }
            in_degree.insert(key, deg);
        }
        let mut ready: BTreeSet<(String, String)> = in_degree
            .iter()
            .filter(|&(_, &deg)| deg == 0)
            .map(|(k, _)| k.clone())
            .collect();
        while let Some(next) = ready.pop_first() {
            if !ready.is_empty() {
                tied_systems.insert(next.clone());
                for peer in &ready {
                    tied_systems.insert(peer.clone());
                }
            }
            if let Some(deps) = dependents.get(&next) {
                for dep in deps {
                    if let Some(deg) = in_degree.get_mut(dep) {
                        *deg = deg.saturating_sub(1);
                        if *deg == 0 {
                            ready.insert(dep.clone());
                        }
                    }
                }
            }
        }
    }

    let mut entries = Vec::with_capacity(planned.len());
    for sys in planned {
        let key = (sys.brick.clone(), sys.name.clone());
        let mut after: Vec<String> = sys.after.clone();
        after.sort();
        after.dedup();

        let override_entry = game
            .bricks()
            .get(&sys.brick)
            .and_then(|gb| gb.systems.get(&sys.name));

        let mut after_bricks = override_entry
            .and_then(|ov| ov.after_bricks.clone())
            .unwrap_or_default();
        after_bricks.sort();
        after_bricks.dedup();

        let mut sources = BTreeSet::new();
        let has_game_override = override_entry.is_some_and(|ov| {
            ov.phase.is_some() || ov.after.is_some() || ov.after_bricks.is_some()
        });
        if has_game_override {
            sources.insert("game_manifest".to_owned());
        }

        let phase_from_brick = override_entry.is_none_or(|ov| ov.phase.is_none());
        let brick_declared_after = game
            .bricks()
            .get(&sys.brick)
            .and_then(|gb| bricks_by_name_ver.get(&(sys.brick.clone(), gb.version)))
            .and_then(|bm| bm.systems().get(&sys.name))
            .is_some_and(|s| !s.after.is_empty());
        let after_from_brick =
            brick_declared_after && override_entry.is_none_or(|ov| ov.after.is_none());
        if phase_from_brick || after_from_brick {
            sources.insert("brick_manifest".to_owned());
        }

        if tied_systems.contains(&key) {
            sources.insert("kernel_tie_break".to_owned());
        }

        entries.push(ScheduleEntry {
            slot: slot_name(sys.slot).to_owned(),
            brick: sys.brick.clone(),
            system: sys.name.clone(),
            after,
            after_bricks,
            sources: sources.into_iter().collect(),
        });
    }
    entries
}

fn verify_invariants(model: &GraphModel) -> Result<(), EngineError> {
    for edge in &model.edges {
        if !matches!(
            edge.source.as_str(),
            "brick_manifest" | "game_manifest" | "runtime"
        ) {
            return Err(EngineError::project(
                "graph.invariant_violation",
                format!("Edge carries invalid source {:?}.", edge.source),
                "Use one of the closed edge sources: brick_manifest, game_manifest, or runtime.",
            ));
        }
        if edge.from.starts_with("brick:")
            && (edge.to.starts_with("entity:")
                || edge.to.starts_with("brick:")
                || edge.to.starts_with("control:"))
        {
            return Err(EngineError::project(
                "graph.invariant_violation",
                format!("Forbidden structural edge {} -> {}.", edge.from, edge.to),
                "Bricks may only connect to capabilities and their own events.",
            ));
        }
    }
    Ok(())
}

/// Builds the canonical, sorted [`GraphModel`] for `project_root`.
pub fn build_graph(
    project_root: &Path,
    test_results_path: Option<&Path>,
    live: Option<&LiveSnapshot>,
) -> Result<GraphModel, EngineError> {
    if !project_root.is_dir() {
        return Err(EngineError::io(
            "io.failed",
            format!(
                "Project directory '{}' does not exist.",
                project_root.display()
            ),
            "Pass --path pointing to an existing directory.",
        )
        .with_file(project_root.display().to_string()));
    }

    let test_results = load_test_results(project_root, test_results_path)?;

    let game_toml = project_root.join("game.toml");
    let has_game = game_toml.is_file();
    let game = if has_game {
        let bytes = fs::read(&game_toml).map_err(|err| io_err(&game_toml, &err))?;
        let raw = String::from_utf8(bytes).map_err(|err| {
            EngineError::project(
                "brick.invalid_manifest",
                format!("Invalid UTF-8 in 'game.toml': {err}"),
                "Save game.toml as valid UTF-8 TOML.",
            )
            .with_file("game.toml")
        })?;
        Some(GameManifest::parse("game.toml", &raw)?)
    } else {
        None
    };

    let (has_bricks_dir, discovered) = discover_bricks(project_root)?;
    let has_static_files = has_game || has_bricks_dir;

    let mut nodes: Vec<GraphNode> = Vec::new();
    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut diagnostics: Vec<GraphDiagnostic> = Vec::new();

    // Fixed engine architecture role nodes.
    for role in ["eng-core", "eng-brick", "eng-control", "eng-cli"] {
        nodes.push(GraphNode::base(
            format!("module:{role}"),
            "module",
            role.to_owned(),
        ));
    }
    if has_game {
        nodes.push(GraphNode::base(
            "module:game".to_owned(),
            "module",
            "game".to_owned(),
        ));
    }

    // Resolve game selection when game.toml is present.
    let manifests: Vec<&BrickManifest> = discovered.iter().map(|d| &d.manifest).collect();
    let mut bricks_by_name_ver: BTreeMap<(String, Version), &BrickManifest> = BTreeMap::new();
    for item in &discovered {
        bricks_by_name_ver.insert(
            (item.manifest.name().to_owned(), item.manifest.version()),
            &item.manifest,
        );
    }

    let resolved_plan = match &game {
        Some(game_manifest) => match resolve(game_manifest, &manifests) {
            Ok(plan) => Some(plan),
            Err(err) => {
                diagnostics.push(GraphDiagnostic {
                    code: err.code.to_owned(),
                    message: err.message,
                    hint: err.hint.to_owned(),
                    file: err.file,
                    line: err.line.and_then(|l| u32::try_from(l).ok()),
                });
                None
            }
        },
        None => None,
    };

    let selected_set: BTreeSet<(String, Version)> = match &game {
        Some(game_manifest) => game_manifest
            .bricks()
            .iter()
            .map(|(name, gb)| (name.clone(), gb.version))
            .collect(),
        None => BTreeSet::new(),
    };

    let schedule = match (&game, &resolved_plan) {
        (Some(game_manifest), Some(plan)) => {
            compute_schedule_entries(game_manifest, &bricks_by_name_ver, plan)
        }
        _ => Vec::new(),
    };

    // Track capabilities across all discovered bricks.
    let mut cap_providers: BTreeMap<String, usize> = BTreeMap::new();
    let mut cap_selected_candidates: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for item in &discovered {
        let bm = &item.manifest;
        let name = bm.name();
        let ver = bm.version();
        let ver_str = ver.to_string();
        let brick_id = format!("brick:{name}@{ver_str}");
        let is_selected = selected_set.contains(&(name.to_owned(), ver));

        let (test_status, last_test_status, test_summary) =
            evaluate_test_status(name, ver, &item.manifest_sha256, test_results.as_ref());

        let systems: Vec<BrickSystemInfo> = bm
            .systems()
            .iter()
            .map(|(sys_name, sys)| BrickSystemInfo {
                name: sys_name.clone(),
                phase: slot_name(sys.phase).to_owned(),
            })
            .collect();

        let mut brick_node = GraphNode::base(brick_id.clone(), "brick", name.to_owned());
        brick_node.version = Some(ver_str.clone());
        brick_node.status = Some(bm.status().as_str().to_owned());
        brick_node.selection = Some(if is_selected { "selected" } else { "available" }.to_owned());
        brick_node.test_status = Some(test_status);
        brick_node.last_test_status = last_test_status;
        brick_node.summary = test_summary;
        brick_node.manifest_path = Some(item.manifest_path.clone());
        brick_node.manifest_sha256 = Some(item.manifest_sha256.clone());
        brick_node.systems = systems;
        nodes.push(brick_node);

        if is_selected {
            edges.push(GraphEdge {
                from: "module:game".to_owned(),
                to: brick_id.clone(),
                kind: "selects".to_owned(),
                source: "game_manifest".to_owned(),
                system: None,
                usage: None,
            });
        }

        // Capabilities provided by this brick.
        for cap in bm.provides() {
            *cap_providers.entry(cap.clone()).or_insert(0) += 1;
            if is_selected {
                cap_selected_candidates
                    .entry(cap.clone())
                    .or_default()
                    .push(name.to_owned());
            }
            edges.push(GraphEdge {
                from: brick_id.clone(),
                to: format!("capability:{cap}"),
                kind: "provides".to_owned(),
                source: "brick_manifest".to_owned(),
                system: None,
                usage: None,
            });
        }

        // Reverse index of capability exports for events and controls.
        let mut event_exported_by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut control_cap_aliases: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (cap, cap_def) in bm.capabilities() {
            for ev in &cap_def.events {
                event_exported_by
                    .entry(ev.clone())
                    .or_default()
                    .insert(cap.clone());
                edges.push(GraphEdge {
                    from: format!("capability:{cap}"),
                    to: format!("event:{name}@{ver_str}/{ev}"),
                    kind: "exports_event".to_owned(),
                    source: "brick_manifest".to_owned(),
                    system: None,
                    usage: None,
                });
            }
            for ctl in &cap_def.controls {
                control_cap_aliases
                    .entry(ctl.clone())
                    .or_default()
                    .insert(format!("cap:{cap}/{ctl}"));
                edges.push(GraphEdge {
                    from: format!("capability:{cap}"),
                    to: format!("control:{name}@{ver_str}/{ctl}"),
                    kind: "exports_control".to_owned(),
                    source: "brick_manifest".to_owned(),
                    system: None,
                    usage: None,
                });
            }
        }

        // Event nodes.
        for (ev_name, schema) in bm.events() {
            let ev_id = format!("event:{name}@{ver_str}/{ev_name}");
            let mut ev_node = GraphNode::base(ev_id, "event", ev_name.clone());
            ev_node.fields = Some(
                schema
                    .fields
                    .iter()
                    .map(|(k, v)| (k.clone(), field_type_name(*v).to_owned()))
                    .collect(),
            );
            ev_node.exported_by = Some(
                event_exported_by
                    .get(ev_name)
                    .map(|caps| caps.iter().cloned().collect())
                    .unwrap_or_default(),
            );
            nodes.push(ev_node);
        }

        // Control nodes + triggers edges.
        for (ctl_name, ctl) in bm.controls() {
            let ctl_id = format!("control:{name}@{ver_str}/{ctl_name}");
            let ev_id = format!("event:{name}@{ver_str}/{}", ctl.event);
            let mut ctl_node = GraphNode::base(ctl_id.clone(), "control", ctl_name.clone());
            ctl_node.address = Some(format!("{name}/{ctl_name}"));
            ctl_node.capability_aliases = Some(
                control_cap_aliases
                    .get(ctl_name)
                    .map(|aliases| aliases.iter().cloned().collect())
                    .unwrap_or_default(),
            );
            ctl_node.event = Some(ev_id.clone());
            ctl_node.params = Some(
                ctl.params
                    .iter()
                    .map(|(k, v)| (k.clone(), field_type_name(*v).to_owned()))
                    .collect(),
            );
            ctl_node.usage = Some("unknown".to_owned());
            nodes.push(ctl_node);

            edges.push(GraphEdge {
                from: ctl_id,
                to: ev_id,
                kind: "triggers".to_owned(),
                source: "brick_manifest".to_owned(),
                system: None,
                usage: Some("unknown".to_owned()),
            });
        }

        // System sends / reads edges.
        for (sys_name, sys) in bm.systems() {
            for sent in &sys.sends {
                edges.push(GraphEdge {
                    from: brick_id.clone(),
                    to: format!("event:{}@{ver_str}/{}", sent.brick, sent.name),
                    kind: "sends".to_owned(),
                    source: "brick_manifest".to_owned(),
                    system: Some(sys_name.clone()),
                    usage: None,
                });
            }
            for recv in &sys.receives {
                edges.push(GraphEdge {
                    from: brick_id.clone(),
                    to: format!("event:{}@{ver_str}/{}", recv.brick, recv.name),
                    kind: "reads".to_owned(),
                    source: "brick_manifest".to_owned(),
                    system: Some(sys_name.clone()),
                    usage: None,
                });
            }
        }
    }

    // Capability nodes.
    for (cap, count) in cap_providers {
        let mut cap_node = GraphNode::base(format!("capability:{cap}"), "capability", cap.clone());
        cap_node.providers = Some(count);
        cap_node.selected_provider = match &resolved_plan {
            Some(plan) => plan.providers().get(&cap).cloned(),
            None => cap_selected_candidates
                .get(&cap)
                .filter(|providers| providers.len() == 1)
                .and_then(|providers| providers.first().cloned()),
        };
        nodes.push(cap_node);
    }

    // Live session enrichment.
    let (mode, session) = match live {
        Some(snapshot) => {
            let entity_kinds: BTreeSet<String> = snapshot.entity_kinds.iter().cloned().collect();
            for kind in entity_kinds {
                nodes.push(GraphNode::base(format!("entity:{kind}"), "entity", kind));
            }

            let mut live_controls: Vec<GraphControlInfo> = snapshot
                .controls
                .iter()
                .map(|c| GraphControlInfo {
                    address: c.address.clone(),
                    brick: c.brick.clone(),
                    name: c.name.clone(),
                    capability: c.capability.clone(),
                    effect: "write".to_owned(),
                    params: c
                        .params
                        .iter()
                        .map(|(k, v)| (k.clone(), field_type_name(*v).to_owned()))
                        .collect(),
                })
                .collect();
            live_controls.sort_by(|a, b| a.address.cmp(&b.address));

            let binding = if has_static_files {
                "unverified".to_owned()
            } else {
                "runtime_only".to_owned()
            };

            // Emit session.project_mismatch when static selected project controls
            // contradict live session.controls addresses (including when resolve()
            // failed on a broken project while a live session exposes controls).
            if has_static_files {
                let live_addresses: BTreeSet<String> =
                    live_controls.iter().map(|c| c.address.clone()).collect();
                if let Some(plan) = &resolved_plan {
                    let mut expected_addresses = BTreeSet::new();
                    for (brick_name, ver) in plan.bricks() {
                        if let Some(bm) = bricks_by_name_ver.get(&(brick_name.clone(), *ver)) {
                            for ctl_name in bm.controls().keys() {
                                expected_addresses.insert(format!("{brick_name}/{ctl_name}"));
                                for (cap, cap_spec) in bm.capabilities() {
                                    if cap_spec.controls.iter().any(|c| c == ctl_name) {
                                        expected_addresses.insert(format!("cap:{cap}/{ctl_name}"));
                                    }
                                }
                            }
                        }
                    }
                    if expected_addresses != live_addresses {
                        diagnostics.push(GraphDiagnostic {
                            code: "session.project_mismatch".to_owned(),
                            message: format!(
                                "Live session controls {:?} do not match selected project controls {:?}.",
                                live_addresses, expected_addresses
                            ),
                            hint: "Pass --path pointing to the project running in the live session, or inspect session.controls directly.".to_owned(),
                            file: Some("game.toml".to_owned()),
                            line: None,
                        });
                    }
                } else if has_game && !live_addresses.is_empty() {
                    diagnostics.push(GraphDiagnostic {
                        code: "session.project_mismatch".to_owned(),
                        message: format!(
                            "Live session controls {:?} cannot match a project that failed resolution.",
                            live_addresses
                        ),
                        hint: "Fix the project manifest/resolution errors or pass --path matching the live session.".to_owned(),
                        file: Some("game.toml".to_owned()),
                        line: None,
                    });
                }
            }

            (
                "live".to_owned(),
                Some(LiveSessionInfo {
                    state: snapshot.state.clone(),
                    tick: snapshot.tick,
                    binding,
                    controls: live_controls,
                }),
            )
        }
        None => ("offline".to_owned(), None),
    };

    // Canonical sorting (LLD 04).
    nodes.sort_by(|a, b| {
        kind_rank(&a.kind)
            .cmp(&kind_rank(&b.kind))
            .then_with(|| a.id.cmp(&b.id))
    });
    edges.sort_by(|a, b| {
        a.from
            .cmp(&b.from)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.to.cmp(&b.to))
            .then_with(|| a.source.cmp(&b.source))
            .then_with(|| a.system.cmp(&b.system))
    });
    edges.dedup();
    diagnostics.sort_by(|a, b| {
        a.code
            .cmp(&b.code)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.message.cmp(&b.message))
    });

    let model = GraphModel {
        schema_version: 1,
        mode,
        project_root: ".".to_owned(),
        nodes,
        edges,
        schedule,
        diagnostics,
        session,
    };
    verify_invariants(&model)?;
    Ok(model)
}
