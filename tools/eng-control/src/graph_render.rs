//! Deterministic JSON, self-contained read-only HTML, and Mermaid renderers
//! for [`GraphModel`] (LLD 04).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::graph::{GraphModel, GraphNode};

/// Summary returned by [`write_graph_files`] and `eng graph --out`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphWriteSummary {
    pub out: String,
    pub files: Vec<String>,
    pub node_count: usize,
    pub edge_count: usize,
}

/// Escapes HTML special characters strictly so manifest or test strings cannot
/// inject markup or scripts.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Escapes Mermaid label characters so hostile strings cannot break flowchart
/// syntax.
pub fn escape_mermaid(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '#' => out.push_str("#35;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("#quot;"),
            '\'' => out.push_str("#39;"),
            '[' => out.push_str("#91;"),
            ']' => out.push_str("#93;"),
            '(' => out.push_str("#40;"),
            ')' => out.push_str("#41;"),
            '{' => out.push_str("#123;"),
            '}' => out.push_str("#125;"),
            '|' => out.push_str("#124;"),
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// Serializes `model` as deterministic pretty-printed JSON with a trailing newline.
pub fn render_json(model: &GraphModel) -> Result<String, EngineError> {
    let mut json = serde_json::to_string_pretty(model).map_err(|err| {
        EngineError::project(
            "graph.serialize_failed",
            format!("Failed to serialize GraphModel to JSON: {err}"),
            "Report this internal serialization error.",
        )
    })?;
    json.push('\n');
    Ok(json)
}

fn test_badge_html(node: &GraphNode) -> String {
    match node.test_status.as_deref() {
        Some("passing") => "<span class=\"badge test-passing\">passing</span>".to_owned(),
        Some("failing") => {
            let mut out = "<span class=\"badge test-failing\">failing</span>".to_owned();
            if let Some(summary) = &node.summary {
                let _ = write!(
                    out,
                    " <span class=\"muted\">({})</span>",
                    escape_html(summary)
                );
            }
            out
        }
        Some("stale") => {
            let last = node.last_test_status.as_deref().unwrap_or("unknown");
            format!(
                "<span class=\"badge test-stale\">stale (was {})</span>",
                escape_html(last)
            )
        }
        Some("missing") => "<span class=\"badge test-missing\">no test results</span>".to_owned(),
        Some(other) => format!("<span class=\"badge\">{}</span>", escape_html(other)),
        None => String::new(),
    }
}

fn status_badge_html(status: &str) -> String {
    let class = match status {
        "planned" => "status-planned",
        "lld-written" => "status-lld-written",
        "in-progress" => "status-in-progress",
        "implemented" => "status-implemented",
        _ => "status-other",
    };
    format!(
        "<span class=\"badge {class}\">{}</span>",
        escape_html(status)
    )
}

/// Renders `model` as a single self-contained, read-only HTML document.
pub fn render_html(model: &GraphModel) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<title>Marrow System Graph</title>\n<style>\n");
    out.push_str(
        "body{font-family:system-ui,-apple-system,sans-serif;margin:24px;color:#111827;background:#f9fafb;line-height:1.45}\n\
         h1,h2{margin:16px 0 8px}\n\
         .meta{display:flex;gap:16px;flex-wrap:wrap;margin-bottom:16px;font-size:14px;color:#374151}\n\
         table{width:100%;border-collapse:collapse;margin:8px 0 24px;background:#fff;border:1px solid #e5e7eb}\n\
         th,td{text-align:left;padding:8px 10px;border-bottom:1px solid #e5e7eb;font-size:13px;vertical-align:top}\n\
         th{background:#f3f4f6;font-weight:600}\n\
         code{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px}\n\
         .badge{display:inline-block;padding:2px 7px;border-radius:10px;font-size:11px;font-weight:600}\n\
         .status-planned{background:#e5e7eb;color:#374151}\n\
         .status-lld-written{background:#dbeafe;color:#1e40af}\n\
         .status-in-progress{background:#fef3c7;color:#92400e}\n\
         .status-implemented{background:#dcfce7;color:#166534}\n\
         .test-passing{background:#dcfce7;color:#166534}\n\
         .test-failing{background:#fee2e2;color:#991b1b}\n\
         .test-stale{background:#fef3c7;color:#92400e}\n\
         .test-missing{background:#f3f4f6;color:#4b5563}\n\
         .muted{color:#6b7280}\n",
    );
    out.push_str("</style>\n</head>\n<body>\n");
    out.push_str("<h1>Marrow System Graph</h1>\n");
    let _ = writeln!(
        out,
        "<div class=\"meta\"><span><strong>Mode:</strong> {}</span><span><strong>Project root:</strong> <code>{}</code></span><span><strong>Nodes:</strong> {}</span><span><strong>Edges:</strong> {}</span><span><strong>Diagnostics:</strong> {}</span></div>",
        escape_html(&model.mode),
        escape_html(&model.project_root),
        model.nodes.len(),
        model.edges.len(),
        model.diagnostics.len(),
    );

    if let Some(session) = &model.session {
        out.push_str("<h2>Live Session</h2>\n");
        let _ = writeln!(
            out,
            "<div class=\"meta\"><span><strong>State:</strong> {}</span><span><strong>Tick:</strong> {}</span><span><strong>Binding:</strong> <code>{}</code></span><span><strong>Live controls:</strong> {}</span></div>",
            escape_html(&session.state),
            session.tick,
            escape_html(&session.binding),
            session.controls.len(),
        );
        if !session.controls.is_empty() {
            out.push_str("<table><thead><tr><th>Address</th><th>Brick</th><th>Capability</th><th>Effect</th><th>Params</th></tr></thead><tbody>\n");
            for ctl in &session.controls {
                let params = ctl
                    .params
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(
                    out,
                    "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
                    escape_html(&ctl.address),
                    escape_html(&ctl.brick),
                    escape_html(ctl.capability.as_deref().unwrap_or("-")),
                    escape_html(&ctl.effect),
                    escape_html(&params),
                );
            }
            out.push_str("</tbody></table>\n");
        }
    }

    if !model.diagnostics.is_empty() {
        out.push_str("<h2>Diagnostics</h2>\n");
        out.push_str("<table><thead><tr><th>Code</th><th>File</th><th>Line</th><th>Message</th><th>Hint</th></tr></thead><tbody>\n");
        for diag in &model.diagnostics {
            let line = diag.line.map_or_else(String::new, |l| l.to_string());
            let _ = writeln!(
                out,
                "<tr><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(&diag.code),
                escape_html(diag.file.as_deref().unwrap_or("-")),
                escape_html(&line),
                escape_html(&diag.message),
                escape_html(&diag.hint),
            );
        }
        out.push_str("</tbody></table>\n");
    }

    out.push_str("<h2>Nodes</h2>\n");
    out.push_str("<table><thead><tr><th>ID</th><th>Kind</th><th>Name</th><th>Status / Details</th><th>Test Evidence</th></tr></thead><tbody>\n");
    for node in &model.nodes {
        let mut details = Vec::new();
        if let Some(status) = &node.status {
            details.push(status_badge_html(status));
        }
        if let Some(sel) = &node.selection {
            details.push(format!("selection: <code>{}</code>", escape_html(sel)));
        }
        if let Some(path) = &node.manifest_path {
            details.push(format!("path: <code>{}</code>", escape_html(path)));
        }
        if let Some(providers) = node.providers {
            details.push(format!("providers: {providers}"));
        }
        if let Some(selected) = &node.selected_provider {
            details.push(format!("selected: <code>{}</code>", escape_html(selected)));
        }
        if let Some(addr) = &node.address {
            details.push(format!("address: <code>{}</code>", escape_html(addr)));
        }
        if let Some(usage) = &node.usage {
            details.push(format!("usage: <code>{}</code>", escape_html(usage)));
        }
        if let Some(exporters) = &node.exported_by
            && !exporters.is_empty()
        {
            details.push(format!(
                "exported_by: <code>{}</code>",
                escape_html(&exporters.join(", "))
            ));
        }
        let _ = writeln!(
            out,
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&node.id),
            escape_html(&node.kind),
            escape_html(&node.name),
            details.join(" &middot; "),
            test_badge_html(node),
        );
    }
    out.push_str("</tbody></table>\n");

    out.push_str("<h2>Edges</h2>\n");
    out.push_str("<table><thead><tr><th>From</th><th>Kind</th><th>To</th><th>Source</th><th>System / Usage</th></tr></thead><tbody>\n");
    for edge in &model.edges {
        let mut extra = Vec::new();
        if let Some(sys) = &edge.system {
            extra.push(format!("system: <code>{}</code>", escape_html(sys)));
        }
        if let Some(usage) = &edge.usage {
            extra.push(format!("usage: <code>{}</code>", escape_html(usage)));
        }
        let _ = writeln!(
            out,
            "<tr><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td><td>{}</td></tr>",
            escape_html(&edge.from),
            escape_html(&edge.kind),
            escape_html(&edge.to),
            escape_html(&edge.source),
            extra.join(" &middot; "),
        );
    }
    out.push_str("</tbody></table>\n");

    out.push_str("<h2>Schedule</h2>\n");
    if model.schedule.is_empty() {
        out.push_str("<p class=\"muted\">No resolved schedule entries.</p>\n");
    } else {
        out.push_str("<table><thead><tr><th>Slot</th><th>Brick</th><th>System</th><th>After</th><th>After Bricks</th><th>Sources</th></tr></thead><tbody>\n");
        for row in &model.schedule {
            let _ = writeln!(
                out,
                "<tr><td><code>{}</code></td><td>{}</td><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td></tr>",
                escape_html(&row.slot),
                escape_html(&row.brick),
                escape_html(&row.system),
                escape_html(&row.after.join(", ")),
                escape_html(&row.after_bricks.join(", ")),
                escape_html(&row.sources.join(", ")),
            );
        }
        out.push_str("</tbody></table>\n");
    }

    out.push_str("</body>\n</html>\n");
    out
}

/// Renders `model` as a deterministic Mermaid `flowchart LR` diagram.
pub fn render_mermaid(model: &GraphModel) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str("flowchart LR\n");
    out.push_str("  classDef planned fill:#e5e7eb,stroke:#6b7280,color:#111827\n");
    out.push_str("  classDef lld-written fill:#dbeafe,stroke:#2563eb,color:#1e3a8a\n");
    out.push_str("  classDef in-progress fill:#fef3c7,stroke:#d97706,color:#78350f\n");
    out.push_str("  classDef implemented fill:#dcfce7,stroke:#16a34a,color:#14532d\n");
    out.push_str("  classDef passing stroke:#16a34a,stroke-width:2px\n");
    out.push_str("  classDef failing fill:#fee2e2,stroke:#dc2626,stroke-width:2px,color:#7f1d1d\n");
    out.push_str(
        "  classDef stale fill:#fef3c7,stroke:#d97706,stroke-dasharray:4 2,color:#78350f\n",
    );
    out.push_str("  classDef missing stroke:#9ca3af,stroke-dasharray:2 2\n");

    // Assign stable Mermaid identifiers by sorted node index.
    let mut id_map: BTreeMap<&str, String> = BTreeMap::new();
    for (idx, node) in model.nodes.iter().enumerate() {
        id_map.insert(node.id.as_str(), format!("n{idx}"));
    }

    for (kind, title) in [
        ("module", "Modules"),
        ("capability", "Capabilities"),
        ("brick", "Bricks"),
        ("entity", "Entities"),
        ("control", "Controls"),
        ("event", "Events"),
    ] {
        let group: Vec<&GraphNode> = model.nodes.iter().filter(|n| n.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        let _ = writeln!(out, "  subgraph {kind}[\"{title}\"]");
        for node in group {
            let mid = &id_map[node.id.as_str()];
            let label = match node.kind.as_str() {
                "brick" => {
                    let ver = node.version.as_deref().unwrap_or("");
                    let status = node.status.as_deref().unwrap_or("implemented");
                    let test = match node.test_status.as_deref() {
                        Some("stale") => {
                            let last = node.last_test_status.as_deref().unwrap_or("unknown");
                            format!("stale (was {last})")
                        }
                        Some(other) => other.to_owned(),
                        None => "missing".to_owned(),
                    };
                    format!("{}@{ver} [{status} / {test}]", node.name)
                }
                _ => node.id.clone(),
            };
            let class_suffix = match node.test_status.as_deref() {
                Some("passing") => ":::passing",
                Some("failing") => ":::failing",
                Some("stale") => ":::stale",
                Some("missing") => ":::missing",
                _ => "",
            };
            let _ = writeln!(
                out,
                "    {mid}[\"{}\"]{class_suffix}",
                escape_mermaid(&label)
            );
            if let Some(status) = &node.status {
                let _ = writeln!(out, "    class {mid} {}", escape_mermaid(status));
            }
        }
        out.push_str("  end\n");
    }

    for edge in &model.edges {
        if let (Some(from_id), Some(to_id)) =
            (id_map.get(edge.from.as_str()), id_map.get(edge.to.as_str()))
        {
            let mut label = format!("{} ({})", edge.kind, edge.source);
            if let Some(sys) = &edge.system {
                let _ = write!(label, " [{sys}]");
            }
            if let Some(usage) = &edge.usage {
                let _ = write!(label, " usage:{usage}");
            }
            let _ = writeln!(
                out,
                "  {from_id} -->|\"{}\"| {to_id}",
                escape_mermaid(&label)
            );
        }
    }

    out
}

/// Writes `graph.json`, `graph.html`, and `graph.mmd` into `out_dir`.
pub fn write_graph_files(
    model: &GraphModel,
    out_dir: &Path,
) -> Result<GraphWriteSummary, EngineError> {
    write_graph_files_with(model, out_dir, |from, to| fs::rename(from, to))
}

struct FileLock(fs::File);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn acquire_file_lock(out_dir: &Path) -> Result<FileLock, (std::path::PathBuf, std::io::Error)> {
    let lock_path = out_dir.join(".graph.lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|err| (lock_path.clone(), err))?;
    file.lock().map_err(|err| (lock_path, err))?;
    Ok(FileLock(file))
}

fn is_writer_stage_dir_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(".graph.tmp.") else {
        return false;
    };
    let Some((pid, attempt)) = rest.split_once('.') else {
        return false;
    };
    !pid.is_empty()
        && !attempt.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && attempt.bytes().all(|b| b.is_ascii_digit())
        && pid.parse::<u32>().is_ok()
        && attempt.parse::<u64>().is_ok()
}

fn sweep_orphaned_stage_dirs(out_dir: &Path) {
    if let Ok(entries) = fs::read_dir(out_dir) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(is_writer_stage_dir_name)
                && entry.file_type().is_ok_and(|ft| ft.is_dir())
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

fn create_unique_stage_dir(out_dir: &Path) -> Result<std::path::PathBuf, std::io::Error> {
    let pid = std::process::id();
    for attempt in 0u64..100_000 {
        let candidate = out_dir.join(format!(".graph.tmp.{pid}.{attempt}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted unique staging directory attempts",
    ))
}

fn write_graph_files_with<F>(
    model: &GraphModel,
    out_dir: &Path,
    mut rename_fn: F,
) -> Result<GraphWriteSummary, EngineError>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    let io_err = |path: &Path, err: &std::io::Error| {
        EngineError::io(
            "io.failed",
            format!("{}: {err}", path.display()),
            "Check the output directory path and filesystem permissions.",
        )
        .with_file(path.display().to_string())
    };

    fs::create_dir_all(out_dir).map_err(|err| io_err(out_dir, &err))?;

    let json_text = render_json(model)?;
    let html_text = render_html(model);
    let mmd_text = render_mermaid(model);

    let json_path = out_dir.join("graph.json");
    let html_path = out_dir.join("graph.html");
    let mmd_path = out_dir.join("graph.mmd");

    // Pre-check that no destination is an existing directory so a failure does
    // not leave earlier files overwritten.
    for target in [&json_path, &html_path, &mmd_path] {
        if target.is_dir() {
            return Err(EngineError::io(
                "io.failed",
                format!("{}: destination is an existing directory", target.display()),
                "Remove the conflicting directory or choose a different --out path.",
            )
            .with_file(target.display().to_string()));
        }
    }

    // Serialize staging, orphan cleanup, and the backup + 3-file swap across
    // concurrent threads and processes targeting the same output directory using
    // an OS file lock (released automatically by the kernel on Ctrl-C / SIGTERM
    // / SIGKILL / crash).
    let _lock = acquire_file_lock(out_dir).map_err(|(lock_path, err)| io_err(&lock_path, &err))?;

    // Because every writer holds `_lock` before creating `.graph.tmp.*`, any
    // pre-existing `.graph.tmp.*` entry here is guaranteed to be an orphan from
    // an interrupted/killed writer and can be cleaned up safely.
    sweep_orphaned_stage_dirs(out_dir);

    let stage_dir = create_unique_stage_dir(out_dir).map_err(|err| io_err(out_dir, &err))?;
    let staged = [
        (
            "graph.json",
            stage_dir.join("graph.json"),
            &json_path,
            json_text,
        ),
        (
            "graph.html",
            stage_dir.join("graph.html"),
            &html_path,
            html_text,
        ),
        (
            "graph.mmd",
            stage_dir.join("graph.mmd"),
            &mmd_path,
            mmd_text,
        ),
    ];

    for (_, tmp_path, _, content) in &staged {
        if let Err(err) = fs::write(tmp_path, content) {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(io_err(tmp_path, &err));
        }
    }

    // Snapshot any existing target bytes before swapping so a late rename
    // failure can roll back earlier targets cleanly.
    let mut backups: [Option<Vec<u8>>; 3] = [None, None, None];
    for (idx, (_, _, target_path, _)) in staged.iter().enumerate() {
        match fs::read(target_path) {
            Ok(bytes) => backups[idx] = Some(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                let _ = fs::remove_dir_all(&stage_dir);
                return Err(io_err(target_path, &err));
            }
        }
    }

    for (idx, (_, tmp_path, target_path, _)) in staged.iter().enumerate() {
        if let Err(err) = rename_fn(tmp_path, target_path) {
            let mut rollback_failed = false;
            for prev_idx in (0..idx).rev() {
                let (prev_name, _, prev_target, _) = &staged[prev_idx];
                if let Some(old_bytes) = &backups[prev_idx] {
                    let restore_tmp = stage_dir.join(format!("restore_{prev_name}"));
                    if fs::write(&restore_tmp, old_bytes).is_err()
                        || rename_fn(&restore_tmp, prev_target).is_err()
                    {
                        rollback_failed = true;
                    }
                } else if fs::remove_file(prev_target).is_err() {
                    rollback_failed = true;
                }
            }
            let _ = fs::remove_dir_all(&stage_dir);
            if rollback_failed {
                return Err(EngineError::io(
                    "io.failed",
                    format!(
                        "{}: {err}; rollback also failed and output directory may contain mixed-generation files",
                        target_path.display()
                    ),
                    "Re-run `eng graph` after resolving the filesystem error to regenerate a coherent set of graph files.",
                )
                .with_file(target_path.display().to_string()));
            }
            return Err(io_err(target_path, &err));
        }
    }

    let _ = fs::remove_dir_all(&stage_dir);

    Ok(GraphWriteSummary {
        out: out_dir.display().to_string(),
        files: vec![
            "graph.json".to_owned(),
            "graph.html".to_owned(),
            "graph.mmd".to_owned(),
        ],
        node_count: model.nodes.len(),
        edge_count: model.edges.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::build_graph;

    #[test]
    fn late_rename_failure_rolls_back_earlier_files() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "marrow_graph_render_rollback_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bricks/alpha"))?;
        fs::write(
            dir.join("bricks/alpha/brick.toml"),
            "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
        )?;
        let model = build_graph(&dir, None, None)?;

        let out = dir.join("out");
        fs::create_dir_all(&out)?;
        fs::write(out.join("graph.json"), "OLD_JSON")?;
        fs::write(out.join("graph.html"), "OLD_HTML")?;
        fs::write(out.join("graph.mmd"), "OLD_MMD")?;

        // Inject EIO on the 2nd rename (graph.html).
        let mut calls = 0usize;
        let err = write_graph_files_with(&model, &out, |from, to| {
            calls += 1;
            if calls == 2 {
                return Err(std::io::Error::other("injected EIO on graph.html"));
            }
            fs::rename(from, to)
        })
        .err()
        .ok_or("expected io.failed on injected rename error")?;
        assert_eq!(err.code, "io.failed");
        assert_eq!(fs::read_to_string(out.join("graph.json"))?, "OLD_JSON");
        assert_eq!(fs::read_to_string(out.join("graph.html"))?, "OLD_HTML");
        assert_eq!(fs::read_to_string(out.join("graph.mmd"))?, "OLD_MMD");
        for entry in fs::read_dir(&out)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            assert!(!name.starts_with(".graph.tmp."), "leftover staging: {name}");
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn double_rename_failure_reports_rollback_failure_and_stale_lockfile_does_not_block()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "marrow_graph_render_double_fail_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bricks/alpha"))?;
        fs::write(
            dir.join("bricks/alpha/brick.toml"),
            "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\n",
        )?;
        let model = build_graph(&dir, None, None)?;

        let out = dir.join("out");
        fs::create_dir_all(&out)?;
        // A pre-existing unlocked .graph.lock file (e.g. after SIGKILL/Ctrl-C)
        // must never block a subsequent write.
        fs::write(out.join(".graph.lock"), b"")?;
        write_graph_files(&model, &out)?;
        assert!(out.join("graph.json").is_file());

        // Inject EIO on both the 2nd rename (graph.html) and the rollback rename.
        let mut calls = 0usize;
        let err = write_graph_files_with(&model, &out, |from, to| {
            calls += 1;
            if calls >= 2 {
                return Err(std::io::Error::other("persistent EIO"));
            }
            fs::rename(from, to)
        })
        .err()
        .ok_or("expected io.failed when rollback also fails")?;
        assert_eq!(err.code, "io.failed");
        assert!(
            err.message.contains("mixed-generation"),
            "expected mixed-generation warning on rollback failure, got: {}",
            err.message
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
