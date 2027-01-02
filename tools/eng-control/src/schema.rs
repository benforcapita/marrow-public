use std::collections::BTreeMap;
use std::path::Path;

use eng_brick::FieldType;
use eng_scene::TypeRegistry;
use serde::Serialize;
use serde_json::{Value, json};

use crate::error::EngineError;
use crate::project;

/// Static metadata for a canonical `eng-control` command.
#[derive(Clone, Debug, Serialize)]
pub struct CommandSpec {
    pub name: &'static str,
    pub scope: &'static str,
    pub valid_states: &'static [&'static str],
    pub effect: &'static str,
    pub description: &'static str,
}

/// Live or project-declared write control descriptor exported by `schema`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ControlInfo {
    pub address: String,
    pub brick: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    pub effect: &'static str,
    pub params: BTreeMap<String, String>,
}

pub fn field_type_name(ty: FieldType) -> &'static str {
    match ty {
        FieldType::Bool => "bool",
        FieldType::I64 => "i64",
        FieldType::U64 => "u64",
        FieldType::F32 => "f32",
        FieldType::String => "string",
        FieldType::Entity => "entity",
    }
}

const ALL_STATES: &[&str] = &["offline", "paused", "running", "failed"];
const OFFLINE_ONLY: &[&str] = &["offline"];
const OFFLINE_OR_PAUSED: &[&str] = &["offline", "paused"];
const PAUSED_ONLY: &[&str] = &["paused"];
const PAUSED_OR_RUNNING: &[&str] = &["paused", "running"];
const LIVE_STATES: &[&str] = &["paused", "running", "failed"];

const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "asset.list",
        scope: "project",
        valid_states: ALL_STATES,
        effect: "read",
        description: "List the items, scenes and prefabs of a project folder or a pack, with who uses whom.",
    },
    CommandSpec {
        name: "asset.pack",
        scope: "project",
        valid_states: &["offline", "paused", "failed"],
        effect: "write_fs",
        description: "Check a project and write its files as one pack into `out`. In a live session, `out` must be inside the project.",
    },
    CommandSpec {
        name: "brick.list",
        scope: "project",
        valid_states: ALL_STATES,
        effect: "read",
        description: "List bricks declared under a Marrow project in deterministic order.",
    },
    CommandSpec {
        name: "brick.new",
        scope: "project",
        valid_states: OFFLINE_ONLY,
        effect: "write_fs",
        description: "Scaffold a new stateless brick manifest and source stub.",
    },
    CommandSpec {
        name: "capture",
        scope: "hybrid",
        valid_states: OFFLINE_OR_PAUSED,
        effect: "advance_ticks",
        description: "Play to each chosen tick, draw it and write the picture as a PNG file into `out`, replacing one that is there.",
    },
    CommandSpec {
        name: "check",
        scope: "project",
        valid_states: ALL_STATES,
        effect: "read",
        description: "Validate game.toml, brick manifests, assets and scene files and resolve the system plan.",
    },
    CommandSpec {
        name: "ctl",
        scope: "session",
        valid_states: PAUSED_OR_RUNNING,
        effect: "write_control",
        description: "Validate typed parameters and queue a host write control for a future tick.",
    },
    CommandSpec {
        name: "draw",
        scope: "session",
        valid_states: PAUSED_ONLY,
        effect: "read_draw",
        description: "Invoke the read-only draw slot for the latest completed tick without advancing simulation.",
    },
    CommandSpec {
        name: "graph",
        scope: "hybrid",
        valid_states: ALL_STATES,
        effect: "read",
        description: "Inspect the deterministic system graph offline or enriched with live session data.",
    },
    CommandSpec {
        name: "inspect",
        scope: "session",
        valid_states: PAUSED_ONLY,
        effect: "read",
        description: "Return a deterministic host-only snapshot of live entity values at the current tick.",
    },
    CommandSpec {
        name: "new",
        scope: "project",
        valid_states: OFFLINE_ONLY,
        effect: "write_fs",
        description: "Scaffold a minimal Marrow project with game.toml and bricks/.",
    },
    CommandSpec {
        name: "pause",
        scope: "session",
        valid_states: &["paused", "running"],
        effect: "session_state",
        description: "Pause a running session after the current tick finishes.",
    },
    CommandSpec {
        name: "record",
        scope: "session",
        valid_states: &["paused", "failed"],
        effect: "write_fs",
        description: "Write the control calls the game received since tick 0 as one recording file.",
    },
    CommandSpec {
        name: "reload",
        scope: "session",
        valid_states: LIVE_STATES,
        effect: "session_state",
        description: "Stage content for the next tick, or restart a paused or failed game at tick 0.",
    },
    CommandSpec {
        name: "replay",
        scope: "session",
        valid_states: PAUSED_ONLY,
        effect: "advance_ticks",
        description: "Play a recording headlessly: send each call in its tick, run to the end and compare it.",
    },
    CommandSpec {
        name: "resume",
        scope: "session",
        valid_states: PAUSED_ONLY,
        effect: "session_state",
        description: "Resume continuous tick execution from a paused session.",
    },
    CommandSpec {
        name: "run",
        scope: "hybrid",
        valid_states: OFFLINE_OR_PAUSED,
        effect: "advance_ticks",
        description: "Run a bounded number of headless ticks offline or in a paused session.",
    },
    CommandSpec {
        name: "schema",
        scope: "hybrid",
        valid_states: ALL_STATES,
        effect: "read",
        description: "Describe commands, project contracts, or live session write controls.",
    },
    CommandSpec {
        name: "serve",
        scope: "session",
        valid_states: &["offline"],
        effect: "transport",
        description: "Host the live control session over JSON-RPC 2.0 or MCP.",
    },
    CommandSpec {
        name: "shutdown",
        scope: "session",
        valid_states: LIVE_STATES,
        effect: "session_state",
        description: "Stop the live session cleanly after any in-progress tick finishes.",
    },
    CommandSpec {
        name: "status",
        scope: "session",
        valid_states: ALL_STATES,
        effect: "read",
        description: "Report current session state, tick, pending control count, and failure flag.",
    },
    CommandSpec {
        name: "step",
        scope: "session",
        valid_states: PAUSED_ONLY,
        effect: "advance_ticks",
        description: "Advance a paused session by a bounded number of complete ticks.",
    },
];

pub fn command_specs() -> &'static [CommandSpec] {
    COMMANDS
}

pub fn command_input_schema(name: &str) -> Value {
    command_input_schema_for_mode(name, false)
}

pub fn command_input_schema_for_mode(name: &str, live: bool) -> Value {
    match name {
        "new" => json!({
            "type": "object",
            "required": ["path", "name"],
            "additionalProperties": false,
            "properties": {
                "path": { "type": "string" },
                "name": { "type": "string" }
            }
        }),
        "brick.new" => json!({
            "type": "object",
            "required": ["name"],
            "additionalProperties": false,
            "properties": {
                "path": { "type": "string" },
                "name": { "type": "string" },
                "provides": { "type": "array", "items": { "type": "string" } }
            }
        }),
        "brick.list" | "check" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "path": { "type": "string" }
            }
        }),
        "asset.list" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "path": { "type": "string", "minLength": 1, "description": "A project folder. Not together with `pack`." },
                "pack": { "type": "string", "minLength": 1, "description": "A pack file. Not together with `path`." }
            }
        }),
        "asset.pack" => json!({
            "type": "object",
            "required": ["out"],
            "additionalProperties": false,
            "properties": {
                "out": { "type": "string", "minLength": 1 },
                "path": { "type": "string", "minLength": 1 }
            }
        }),
        "graph" => {
            if live {
                json!({
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "path": { "type": "string" },
                        "test_results": { "type": "string" }
                    }
                })
            } else {
                json!({
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "path": { "type": "string" },
                        "test_results": { "type": "string" },
                        "out": { "type": "string" }
                    }
                })
            }
        }
        "schema" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "target": { "type": "string", "enum": ["commands", "project", "session"] },
                "path": { "type": "string" }
            }
        }),
        "run" => {
            let frames = if live {
                json!({
                    "type": "integer",
                    "minimum": 0,
                    "maximum": crate::session::MAX_STEP_FRAMES,
                    "description": "Number of ticks to run (live sessions cap each call at 10000 frames)."
                })
            } else {
                json!({
                    "type": "integer",
                    "minimum": 0,
                    "description": "Number of ticks to run (live sessions cap each call at 10000 frames)."
                })
            };
            json!({
                "type": "object",
                "required": ["headless", "frames"],
                "additionalProperties": false,
                "properties": {
                    "headless": { "const": true },
                    "frames": frames
                }
            })
        }
        "step" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "frames": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": crate::session::MAX_STEP_FRAMES
                }
            }
        }),
        "capture" => json!({
            "type": "object",
            "required": ["frames", "out"],
            "additionalProperties": false,
            "properties": {
                "frames": {
                    "type": "array",
                    "minItems": 1,
                    "items": { "type": "integer", "minimum": 1 },
                    "description": "Rising tick numbers. A live session plays at most 10000 ticks in one call."
                },
                "out": { "type": "string", "minLength": 1 }
            }
        }),
        "record" => json!({
            "type": "object",
            "required": ["out"],
            "additionalProperties": false,
            "properties": {
                "out": { "type": "string", "minLength": 1 }
            }
        }),
        "reload" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": { "restart": { "type": "boolean" } }
        }),
        "replay" => json!({
            "type": "object",
            "required": ["file"],
            "additionalProperties": false,
            "properties": {
                "file": { "type": "string", "minLength": 1 },
                "until": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Stop at this tick; the rest of the calls wait."
                },
                "frames": {
                    "type": "array",
                    "minItems": 1,
                    "items": { "type": "integer", "minimum": 1 },
                    "description": "Rising tick numbers to draw into `out`."
                },
                "out": { "type": "string", "minLength": 1 }
            }
        }),
        "inspect" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "kind": { "type": "string" },
                "entity": { "type": "integer", "minimum": 0 }
            }
        }),
        "ctl" => json!({
            "type": "object",
            "required": ["address"],
            "additionalProperties": false,
            "properties": {
                "address": { "type": "string" },
                "tick": { "type": "integer", "minimum": 1 },
                "params": { "type": "object" }
            }
        }),
        "serve" => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "stdio": { "type": "boolean" },
                "listen": { "type": "string" },
                "mcp": { "type": "boolean" }
            }
        }),
        _ => json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {}
        }),
    }
}

const FIELD_TYPES: &[&str] = &["bool", "i64", "u64", "f32", "string", "entity"];

fn commands_payload(live: bool) -> Vec<Value> {
    COMMANDS
        .iter()
        .map(|spec| {
            json!({
                "name": spec.name,
                "scope": spec.scope,
                "valid_states": spec.valid_states,
                "effect": spec.effect,
                "description": spec.description,
                "input_schema": command_input_schema_for_mode(spec.name, live),
            })
        })
        .collect()
}

/// The `project` schema, plus the scene and prefab JSON Schema under
/// `scene_schema` when the game supplies its registry.
pub fn project_schema_with_registry(
    root: &Path,
    registry: Option<&TypeRegistry>,
) -> Result<Value, EngineError> {
    let mut payload = describe("project", Some(root), None)?;
    if let Some(registry) = registry {
        payload["scene_schema"] = registry.to_json_schema()?;
    }
    Ok(payload)
}

pub fn describe(
    target: &str,
    path: Option<&Path>,
    live_controls: Option<&[ControlInfo]>,
) -> Result<Value, EngineError> {
    match target {
        "commands" => Ok(json!({
            "target": "commands",
            "field_types": FIELD_TYPES,
            "commands": commands_payload(live_controls.is_some()),
        })),
        "project" => {
            let root = path.unwrap_or_else(|| Path::new("."));
            let game = project::load_game(root)?;
            let bricks = project::load_bricks(root)?;
            let available: Vec<_> = bricks.iter().map(|(_, m)| m).collect();
            let plan = eng_brick::resolve(&game, &available)?;

            let mut controls = Vec::new();
            for (_, brick) in &bricks {
                if plan.bricks().get(brick.name()) != Some(&brick.version()) {
                    continue;
                }
                for (name, control) in brick.controls() {
                    let params: BTreeMap<String, String> = control
                        .params
                        .iter()
                        .map(|(k, v)| (k.clone(), field_type_name(*v).to_owned()))
                        .collect();
                    controls.push(ControlInfo {
                        address: format!("{}/{name}", brick.name()),
                        brick: brick.name().to_owned(),
                        name: name.clone(),
                        capability: None,
                        effect: "write",
                        params: params.clone(),
                    });
                    for (cap, cap_spec) in brick.capabilities() {
                        if cap_spec.controls.iter().any(|c| c == name) {
                            controls.push(ControlInfo {
                                address: format!("cap:{cap}/{name}"),
                                brick: brick.name().to_owned(),
                                name: name.clone(),
                                capability: Some(cap.clone()),
                                effect: "write",
                                params: params.clone(),
                            });
                        }
                    }
                }
            }
            controls.sort_by(|a, b| a.address.cmp(&b.address));
            Ok(json!({
                "target": "project",
                "field_types": FIELD_TYPES,
                "commands": commands_payload(live_controls.is_some()),
                "controls": controls,
            }))
        }
        "session" => match live_controls {
            Some(controls) => Ok(json!({
                "target": "session",
                "field_types": FIELD_TYPES,
                "commands": commands_payload(true),
                "controls": controls,
            })),
            None => Err(EngineError::session_state(
                "session.not_running",
                "No live session is active.",
                "Start a live session with `eng serve` or use `schema` with target 'commands' or 'project'.",
            )),
        },
        other => Err(EngineError::usage(
            "schema.invalid_target",
            format!("Unknown schema target {other:?}."),
            "Use 'commands', 'project', or 'session'.",
        )),
    }
}
