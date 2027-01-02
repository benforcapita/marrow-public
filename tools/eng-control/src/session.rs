use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use eng_brick::ControlDescriptor;
use eng_core::Tick;
use serde_json::{Value, json};

use crate::capture::{Order, TakePicture, capture_within, no_renderer};
use crate::codec;
use crate::dispatch::{
    Request, dispatch_offline, expect_object, missing_run_frames_error, optional_non_null_str,
    optional_str, reject_unknown_keys, required_str,
};
use crate::error::EngineError;
use crate::graph::{self, LiveSnapshot};
use crate::recording::Recorded;
use crate::replay;
use crate::schema::{self, ControlInfo, field_type_name};

/// Lifecycle state of a live control session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Offline,
    Paused,
    Running,
    Failed,
}

impl SessionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Paused => "paused",
            Self::Running => "running",
            Self::Failed => "failed",
        }
    }
}

struct SessionMsg {
    request: Request,
    reply: Sender<Result<Value, EngineError>>,
}

/// Thread-safe handle to a live [`Recorded`] worker thread.
///
/// The worker advances one complete tick at a time and polls commands strictly
/// between ticks, so `pause`, `ctl`, `inspect`, and `shutdown` can never
/// preempt a tick mid-phase.
#[derive(Clone)]
pub struct SessionHandle {
    tx: Sender<SessionMsg>,
}

impl SessionHandle {
    /// Starts a live session in the `Paused` state at tick `0`.
    pub fn start(recorded: Recorded) -> Self {
        Self::spawn(recorded, None)
    }

    /// Starts a live session that can `capture`: `take` returns the picture of
    /// the latest draw.
    pub fn start_with_pictures(recorded: Recorded, take: TakePicture) -> Self {
        Self::spawn(recorded, Some(take))
    }

    fn spawn(recorded: Recorded, take: Option<TakePicture>) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || run_worker(recorded, take, rx));
        Self { tx }
    }

    /// Starts an empty live session (no bricks) in the `Paused` state at tick `0`.
    pub fn start_empty() -> Result<Self, EngineError> {
        let game = eng_brick::GameManifest::parse("game.toml", "[bricks]\n")?;
        let linked = eng_brick::link(&game, &[])?;
        let runtime = linked.initialize()?;
        Ok(Self::start(Recorded::new(runtime)))
    }

    /// Dispatches a canonical [`Request`] against the live session.
    pub fn dispatch(&self, request: &Request) -> Result<Value, EngineError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(SessionMsg {
                request: request.clone(),
                reply: reply_tx,
            })
            .map_err(|_unsent| {
                EngineError::session_state(
                    "session.not_running",
                    "The live session has shut down.",
                    "Start a new session before issuing session commands.",
                )
            })?;
        reply_rx.recv().map_err(|_closed| {
            EngineError::session_state(
                "session.not_running",
                "The live session terminated before replying.",
                "Start a new session.",
            )
        })?
    }

    /// Stops the live session cleanly after any in-progress tick finishes.
    pub fn shutdown(&self) -> Result<Value, EngineError> {
        self.dispatch(&Request::new("shutdown", json!({})))
    }
}

fn descriptors_to_info(descriptors: &[ControlDescriptor]) -> Vec<ControlInfo> {
    descriptors
        .iter()
        .map(|d| {
            let params: BTreeMap<String, String> = d
                .params
                .iter()
                .map(|(k, v)| (k.clone(), field_type_name(*v).to_owned()))
                .collect();
            ControlInfo {
                address: d.address.clone(),
                brick: d.brick.clone(),
                name: d.name.clone(),
                capability: d.capability.clone(),
                effect: "write",
                params,
            }
        })
        .collect()
}

/// Maximum frames allowed in a single `step` or `run` call so one request
/// cannot monopolize a single-stream transport indefinitely.
pub const MAX_STEP_FRAMES: u64 = 10_000;

fn run_worker(mut recorded: Recorded, mut take: Option<TakePicture>, rx: Receiver<SessionMsg>) {
    let mut state = if recorded.is_failed() {
        SessionState::Failed
    } else {
        SessionState::Paused
    };
    let mut last_error: Option<EngineError> = None;
    let mut deferred: VecDeque<SessionMsg> = VecDeque::new();

    loop {
        match state {
            SessionState::Running => {
                loop {
                    let next = match deferred.pop_front() {
                        Some(msg) => Ok(msg),
                        None => rx.try_recv(),
                    };
                    match next {
                        Ok(msg) => {
                            let (response, stop) = handle_message(
                                &mut recorded,
                                &mut take,
                                &mut state,
                                &mut last_error,
                                &msg.request,
                                &rx,
                                &mut deferred,
                            );
                            let _ = msg.reply.send(response);
                            if stop {
                                return;
                            }
                            if state != SessionState::Running {
                                break;
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                if state == SessionState::Running {
                    match recorded.step() {
                        Ok(_) => {
                            // Yield between ticks so concurrent control messages
                            // are observed promptly without ever splitting a tick.
                            thread::yield_now();
                        }
                        Err(err) => {
                            last_error = Some(err);
                            state = SessionState::Failed;
                        }
                    }
                }
            }
            SessionState::Paused | SessionState::Failed | SessionState::Offline => {
                let msg = match deferred.pop_front() {
                    Some(msg) => msg,
                    None => match rx.recv() {
                        Ok(msg) => msg,
                        Err(_) => return,
                    },
                };
                let (response, stop) = handle_message(
                    &mut recorded,
                    &mut take,
                    &mut state,
                    &mut last_error,
                    &msg.request,
                    &rx,
                    &mut deferred,
                );
                let _ = msg.reply.send(response);
                if stop {
                    return;
                }
            }
        }
    }
}

fn handle_message(
    runtime: &mut Recorded,
    take: &mut Option<TakePicture>,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    request: &Request,
    rx: &Receiver<SessionMsg>,
    deferred: &mut VecDeque<SessionMsg>,
) -> (Result<Value, EngineError>, bool) {
    match request.command.as_str() {
        "asset.list"
            if request.params == json!({})
                && let Some(hosted) = &runtime.hosted =>
        {
            (Ok(hosted.published.listing()), false)
        }
        "brick.list" | "check" | "asset.list" => (dispatch_offline(request), false),
        "asset.pack" => (handle_pack(*state, &request.params), false),
        "new" | "brick.new" => (
            Err(EngineError::session_state(
                "session.invalid_state",
                format!("Command `{}` is only valid offline.", request.command),
                "Run project scaffolding offline outside a live session.",
            )),
            false,
        ),
        "schema" => (handle_schema(runtime, &request.params), false),
        "graph" => (handle_graph(runtime, *state, &request.params), false),
        "reload" => (
            handle_reload(runtime, state, last_error, &request.params),
            false,
        ),
        "status" => (
            handle_status(runtime, *state, last_error.as_ref(), &request.params),
            false,
        ),
        "step" => (
            handle_step(runtime, state, last_error, &request.params, rx, deferred),
            false,
        ),
        "run" => (
            handle_run(runtime, state, last_error, &request.params, rx, deferred),
            false,
        ),
        "capture" => (
            handle_capture(runtime, take, state, last_error, &request.params),
            false,
        ),
        "record" => (handle_record(runtime, *state, &request.params), false),
        "replay" => (
            handle_replay(
                runtime,
                take,
                state,
                last_error,
                &request.params,
                rx,
                deferred,
            ),
            false,
        ),
        "pause" => (handle_pause(runtime, state, &request.params), false),
        "resume" => (handle_resume(runtime, state, &request.params), false),
        "draw" => (
            handle_draw(runtime, state, last_error, &request.params),
            false,
        ),
        "ctl" => (handle_ctl(runtime, *state, &request.params), false),
        "inspect" => (handle_inspect(runtime, *state, &request.params), false),
        "shutdown" => handle_shutdown(runtime, state, &request.params),
        "serve" => (
            Err(EngineError::session_state(
                "session.invalid_state",
                "A live session is already running.",
                "Send commands to the active session instead of calling `serve`.",
            )),
            false,
        ),
        other => (
            Err(EngineError::usage(
                "command.unknown",
                format!("Unknown command {other:?}."),
                "Run `schema` to list valid commands.",
            )),
            false,
        ),
    }
}

fn handle_schema(runtime: &Recorded, params: &Value) -> Result<Value, EngineError> {
    let hint =
        "Pass { \"target\"?: \"commands\" | \"project\" | \"session\", \"path\"?: \"...\" }.";
    let obj = expect_object(params, "schema.invalid_target", hint)?;
    reject_unknown_keys(obj, &["target", "path"], "schema.invalid_target", hint)?;
    let target = optional_str(obj, "target", "schema.invalid_target", hint)?.unwrap_or("commands");
    let path = optional_str(obj, "path", "schema.invalid_target", hint)?.map(PathBuf::from);
    let live = descriptors_to_info(&runtime.runtime().controls().describe());
    schema::describe(target, path.as_deref(), Some(&live))
}

fn handle_graph(
    runtime: &Recorded,
    state: SessionState,
    params: &Value,
) -> Result<Value, EngineError> {
    let hint = "Pass { \"path\"?: \"...\", \"test_results\"?: \"...\" } (live RPC `graph` is read-only and does not accept \"out\").";
    let obj = expect_object(params, "graph.invalid_args", hint)?;
    reject_unknown_keys(obj, &["path", "test_results"], "graph.invalid_args", hint)?;
    let root = PathBuf::from(
        optional_non_null_str(obj, "path", "graph.invalid_args", hint)?.unwrap_or("."),
    );
    let test_results =
        optional_non_null_str(obj, "test_results", "graph.invalid_args", hint)?.map(PathBuf::from);
    let live = runtime.runtime();
    let snapshot = LiveSnapshot {
        state: state.as_str().to_owned(),
        tick: live.tick().0,
        controls: live.controls().describe(),
        entity_kinds: live.entity_kinds(),
    };
    let model = graph::build_graph(&root, test_results.as_deref(), Some(&snapshot))?;
    serde_json::to_value(model).map_err(|err| {
        EngineError::project(
            "graph.serialize_failed",
            format!("Failed to serialize GraphModel: {err}"),
            "Report this internal serialization error.",
        )
    })
}

fn handle_reload(
    runtime: &mut Recorded,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    params: &Value,
) -> Result<Value, EngineError> {
    let restart = crate::reload::restart_flag(params)?;
    if restart && *state == SessionState::Running {
        require_paused(*state, "reload --restart")?;
    }
    let answer = runtime.reload(restart)?;
    if restart {
        *state = SessionState::Paused;
        *last_error = None;
    }
    Ok(answer)
}

fn handle_status(
    runtime: &Recorded,
    state: SessionState,
    last_error: Option<&EngineError>,
    params: &Value,
) -> Result<Value, EngineError> {
    let hint = "Pass {} to query status.";
    let obj = expect_object(params, "status.invalid_args", hint)?;
    reject_unknown_keys(obj, &[], "status.invalid_args", hint)?;
    let mut payload = serde_json::Map::new();
    payload.insert("state".into(), json!(state.as_str()));
    let live = runtime.runtime();
    payload.insert("tick".into(), json!(live.tick().0));
    payload.insert(
        "pending_controls".into(),
        json!(live.controls().pending_count()),
    );
    payload.insert(
        "failed".into(),
        json!(state == SessionState::Failed || live.is_failed()),
    );
    if let Some(hosted) = &runtime.hosted {
        payload.insert("assets".into(), hosted.status());
    }
    if let Some(err) = last_error {
        payload.insert("error".into(), json!(err));
    }
    Ok(Value::Object(payload))
}

fn require_paused(state: SessionState, command: &str) -> Result<(), EngineError> {
    match state {
        SessionState::Paused => Ok(()),
        SessionState::Failed => Err(EngineError::new(
            crate::ErrorClass::Runtime,
            "runtime.failed",
            format!("Cannot run `{command}`: the runtime already failed."),
            "Fix the first error and start a new runtime.",
        )),
        other => Err(EngineError::session_state(
            "session.invalid_state",
            format!(
                "Command `{command}` requires state 'paused', but session is '{}'.",
                other.as_str()
            ),
            "Call `pause` first before invoking this command.",
        )),
    }
}

fn run_bounded_ticks(
    runtime: &mut Recorded,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    frames: u64,
    rx: &Receiver<SessionMsg>,
    deferred: &mut VecDeque<SessionMsg>,
) -> Result<(u64, u64), EngineError> {
    let mut ran = 0u64;
    for _ in 0..frames {
        while let Ok(msg) = rx.try_recv() {
            deferred.push_back(msg);
        }
        if deferred
            .iter()
            .any(|msg| matches!(msg.request.command.as_str(), "pause" | "shutdown"))
        {
            break;
        }
        match runtime.step() {
            Ok(_) => ran += 1,
            Err(err) => {
                if runtime.is_failed() {
                    *last_error = Some(err.clone());
                    *state = SessionState::Failed;
                }
                return Err(err);
            }
        }
    }
    Ok((ran, runtime.runtime().tick().0))
}

fn handle_step(
    runtime: &mut Recorded,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    params: &Value,
    rx: &Receiver<SessionMsg>,
    deferred: &mut VecDeque<SessionMsg>,
) -> Result<Value, EngineError> {
    require_paused(*state, "step")?;
    let hint = "Pass { \"frames\"?: positive integer (at most 10000) } (default 1).";
    let obj = expect_object(params, "step.invalid_frames", hint)?;
    reject_unknown_keys(obj, &["frames"], "step.invalid_frames", hint)?;
    let frames = match obj.get("frames") {
        None => 1,
        Some(v) => match v.as_u64() {
            Some(n) if (1..=MAX_STEP_FRAMES).contains(&n) => n,
            _ => {
                return Err(EngineError::usage(
                    "step.invalid_frames",
                    "Invalid `frames` value for `step`.",
                    hint,
                ));
            }
        },
    };
    let (ran, tick) = run_bounded_ticks(runtime, state, last_error, frames, rx, deferred)?;
    Ok(json!({ "frames": ran, "tick": tick, "state": "paused" }))
}

fn handle_run(
    runtime: &mut Recorded,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    params: &Value,
    rx: &Receiver<SessionMsg>,
    deferred: &mut VecDeque<SessionMsg>,
) -> Result<Value, EngineError> {
    require_paused(*state, "run")?;
    let hint = "Pass { \"headless\": true, \"frames\": non-negative integer (at most 10000) }.";
    let obj = expect_object(params, "run.invalid_args", hint)?;
    reject_unknown_keys(obj, &["frames", "headless"], "run.invalid_args", hint)?;
    if obj.get("headless").and_then(Value::as_bool) != Some(true) {
        return Err(EngineError::usage(
            "run.invalid_args",
            "Missing or false `headless` flag.",
            hint,
        ));
    }
    let frames = match obj.get("frames") {
        None => return Err(missing_run_frames_error()),
        Some(v) => v
            .as_u64()
            .filter(|&n| n <= MAX_STEP_FRAMES)
            .ok_or_else(|| {
                EngineError::usage("run.invalid_frames", "Invalid frames value.", hint)
            })?,
    };
    let (ran, tick) = run_bounded_ticks(runtime, state, last_error, frames, rx, deferred)?;
    Ok(json!({ "frames": ran, "tick": tick }))
}

/// Finishes once started: a `pause` or `shutdown` that arrives waits for it.
fn handle_capture(
    runtime: &mut Recorded,
    take: &mut Option<TakePicture>,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    params: &Value,
) -> Result<Value, EngineError> {
    require_paused(*state, "capture")?;
    let order = Order::parse(params)?;
    let take = take.as_mut().ok_or_else(no_renderer)?;
    let limit = Some(MAX_STEP_FRAMES);
    let shots = capture_within(runtime, take, &order.frames, &order.out, limit);
    if let Err(error) = &shots
        && runtime.is_failed()
    {
        *last_error = Some(error.clone());
        *state = SessionState::Failed;
    }
    shots
}

fn handle_pack(state: SessionState, params: &Value) -> Result<Value, EngineError> {
    if state != SessionState::Failed {
        require_paused(state, "asset.pack")?;
    }
    crate::assets::pack_to(params, project_pack_output)
}

fn project_pack_output(root: &Path, out: &str) -> Result<PathBuf, EngineError> {
    let invalid = |message: String| {
        EngineError::usage(
            "asset.invalid_args",
            message,
            "Choose a pack file in an existing folder inside the project.",
        )
        .with_file(out)
    };
    let resolve = |path: &Path| {
        path.canonicalize().map_err(|cause| {
            invalid(format!(
                "Cannot resolve folder '{}': {cause}.",
                path.display()
            ))
        })
    };
    let path = Path::new(".").join(out);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|&name| out.ends_with(name));
    let (Some(parent), Some(name)) = (path.parent(), name) else {
        return Err(invalid("The pack output needs a file name.".into()));
    };
    let output = resolve(parent)?.join(name);
    if !output.starts_with(resolve(root)?) || output.is_symlink() {
        return Err(invalid(
            "The pack output must be a file inside the project.".into(),
        ));
    }
    Ok(output)
}

fn handle_record(
    runtime: &Recorded,
    state: SessionState,
    params: &Value,
) -> Result<Value, EngineError> {
    match state {
        SessionState::Paused | SessionState::Failed => {}
        other => {
            return Err(EngineError::session_state(
                "session.invalid_state",
                format!(
                    "Cannot record: session is '{}', expected 'paused' or 'failed'.",
                    other.as_str()
                ),
                "Pause the session first; a failed game can be recorded as it ended.",
            ));
        }
    }
    let hint = "Pass { \"out\": \"path\" } to write the recording.";
    let obj = expect_object(params, "record.invalid_args", hint)?;
    reject_unknown_keys(obj, &["out"], "record.invalid_args", hint)?;
    let out = required_str(obj, "out", "record.invalid_args", hint)?;
    runtime.record(Path::new(out))
}

fn handle_replay(
    runtime: &mut Recorded,
    take: &mut Option<TakePicture>,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    params: &Value,
    rx: &Receiver<SessionMsg>,
    deferred: &mut VecDeque<SessionMsg>,
) -> Result<Value, EngineError> {
    require_paused(*state, "replay")?;
    let order = replay::Order::parse(params)?;
    let mut stop = || {
        while let Ok(msg) = rx.try_recv() {
            deferred.push_back(msg);
        }
        deferred
            .iter()
            .any(|msg| matches!(msg.request.command.as_str(), "pause" | "shutdown"))
    };
    let result = replay::replay(runtime, take.as_mut(), &order, &mut stop);
    match &result {
        Ok(value) => {
            // The recorded failure came back: the runtime is poisoned even
            // though the replay is a success. `status` names it like every
            // other failure.
            if let Some(code) = value.get("failed").and_then(Value::as_str)
                && runtime.is_failed()
            {
                *state = SessionState::Failed;
                *last_error = Some(EngineError::new(
                    crate::ErrorClass::Runtime,
                    code,
                    "The recorded failure came back in its own tick.",
                    "Fix the cause in the game and replay the recording again.",
                ));
            }
        }
        Err(error) => {
            if runtime.is_failed() {
                *last_error = Some(error.clone());
                *state = SessionState::Failed;
            }
        }
    }
    result
}

fn handle_pause(
    runtime: &Recorded,
    state: &mut SessionState,
    params: &Value,
) -> Result<Value, EngineError> {
    let hint = "Pass {} to pause.";
    let obj = expect_object(params, "pause.invalid_args", hint)?;
    reject_unknown_keys(obj, &[], "pause.invalid_args", hint)?;
    match *state {
        SessionState::Running | SessionState::Paused => {
            *state = SessionState::Paused;
            Ok(json!({ "state": "paused", "tick": runtime.runtime().tick().0 }))
        }
        SessionState::Failed => Err(EngineError::new(
            crate::ErrorClass::Runtime,
            "runtime.failed",
            "Cannot run `pause`: the runtime already failed.",
            "Fix the first error and start a new runtime.",
        )),
        other => Err(EngineError::session_state(
            "session.invalid_state",
            format!(
                "Cannot pause: session is '{}', expected 'running' or 'paused'.",
                other.as_str()
            ),
            "Only a running or paused session can be paused.",
        )),
    }
}

fn handle_shutdown(
    runtime: &Recorded,
    state: &mut SessionState,
    params: &Value,
) -> (Result<Value, EngineError>, bool) {
    let hint = "Pass {} to shut down the session.";
    let obj = match expect_object(params, "shutdown.invalid_args", hint) {
        Ok(obj) => obj,
        Err(err) => return (Err(err), false),
    };
    if let Err(err) = reject_unknown_keys(obj, &[], "shutdown.invalid_args", hint) {
        return (Err(err), false);
    }
    let tick = runtime.runtime().tick().0;
    *state = SessionState::Offline;
    (
        Ok(json!({ "stopped": true, "state": "offline", "tick": tick })),
        true,
    )
}

fn handle_resume(
    runtime: &Recorded,
    state: &mut SessionState,
    params: &Value,
) -> Result<Value, EngineError> {
    let hint = "Pass {} to resume.";
    let obj = expect_object(params, "resume.invalid_args", hint)?;
    reject_unknown_keys(obj, &[], "resume.invalid_args", hint)?;
    require_paused(*state, "resume")?;
    *state = SessionState::Running;
    Ok(json!({ "state": "running", "tick": runtime.runtime().tick().0 }))
}

fn handle_draw(
    runtime: &mut Recorded,
    state: &mut SessionState,
    last_error: &mut Option<EngineError>,
    params: &Value,
) -> Result<Value, EngineError> {
    let hint = "Pass {} to draw.";
    let obj = expect_object(params, "draw.invalid_args", hint)?;
    reject_unknown_keys(obj, &[], "draw.invalid_args", hint)?;
    require_paused(*state, "draw")?;
    match runtime.draw() {
        Ok(()) => Ok(json!({ "tick": runtime.runtime().tick().0 })),
        Err(err) => {
            if runtime.is_failed() {
                *last_error = Some(err.clone());
                *state = SessionState::Failed;
            }
            Err(err)
        }
    }
}

fn handle_ctl(
    runtime: &mut Recorded,
    state: SessionState,
    params: &Value,
) -> Result<Value, EngineError> {
    if state == SessionState::Failed {
        return Err(EngineError::new(
            crate::ErrorClass::Runtime,
            "runtime.failed",
            "Cannot enqueue control: the runtime already failed.",
            "Fix the first error and start a new runtime.",
        ));
    }
    if !matches!(state, SessionState::Paused | SessionState::Running) {
        return Err(EngineError::session_state(
            "session.invalid_state",
            format!("Cannot invoke `ctl` in state '{}'.", state.as_str()),
            "Start or resume a live session before invoking `ctl`.",
        ));
    }
    let hint = "Pass { \"address\": \"brick/control\", \"tick\"?: u64, \"params\"?: { ... } }.";
    let obj = expect_object(params, "control.invalid_params", hint)?;
    reject_unknown_keys(
        obj,
        &["address", "tick", "params"],
        "control.invalid_params",
        hint,
    )?;
    let address = required_str(obj, "address", "control.invalid_params", hint)?;

    let tick = match obj.get("tick") {
        None | Some(Value::Null) => runtime.runtime().tick().0.checked_add(1).ok_or_else(|| {
            EngineError::usage(
                "control.invalid_params",
                "Target tick would overflow u64.",
                "Assign a smaller tick.",
            )
        })?,
        Some(v) => v.as_u64().ok_or_else(|| {
            EngineError::usage(
                "control.invalid_params",
                "Parameter \"tick\" must be a u64.",
                "Assign the control to a future tick.",
            )
        })?,
    };

    let empty = Value::Object(serde_json::Map::new());
    let raw_params = obj.get("params").unwrap_or(&empty);
    runtime.call(address, Tick(tick), raw_params)?;

    Ok(json!({
        "queued": true,
        "address": address,
        "tick": tick,
        "pending_controls": runtime.runtime().controls().pending_count(),
    }))
}

fn handle_inspect(
    runtime: &Recorded,
    state: SessionState,
    params: &Value,
) -> Result<Value, EngineError> {
    require_paused(state, "inspect")?;
    let hint = "Pass { \"kind\"?: string, \"entity\"?: u64 }.";
    let obj = expect_object(params, "inspect.invalid_args", hint)?;
    reject_unknown_keys(obj, &["kind", "entity"], "inspect.invalid_args", hint)?;
    let kind = optional_str(obj, "kind", "inspect.invalid_args", hint)?;
    let entity = match obj.get("entity") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| {
            EngineError::usage(
                "inspect.invalid_args",
                "Parameter \"entity\" must be an unsigned integer id.",
                hint,
            )
        })?),
    };
    let live = runtime.runtime();
    let snapshots = live.inspect()?;
    let kinds = live.entity_kinds();
    codec::encode_snapshots(live.tick(), &snapshots, &kinds, kind, entity)
}
