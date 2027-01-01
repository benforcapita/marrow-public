# LLD 03: Control API and CLI

**Approved by Ben on 25 December 2026** ([D056](../wiki/decisions.md#d056)). Needs [00](00-architecture.md),
[01](01-kernel-runtime.md) and [02](02-brick-system.md). Follows
[D002](../wiki/decisions.md#d002), [D032](../wiki/decisions.md#d032),
[D041](../wiki/decisions.md#d041), [D045](../wiki/decisions.md#d045),
[D046](../wiki/decisions.md#d046), [D080](../wiki/decisions.md#d080),
[D055](../wiki/decisions.md#d055) and [D056](../wiki/decisions.md#d056).

| Part | State |
| --- | --- |
| [Open decisions for Ben](#open-decisions-for-ben) | Approved ([D056](../wiki/decisions.md#d056)) |
| [Architecture and boundaries](#architecture-and-boundaries) | Implemented |
| [Session states and command set](#command-set) | Implemented |
| [Inspection without breaking D041](#inspection) | Implemented (Q1 Option B) |
| [Live edit flow, pause/step and disconnects](#live-edit-flow-and-ordering) | Implemented (Q3) |
| [Unified error model and transport mapping](#error-model-and-transport-mapping) | Implemented |
| [Testing suite parity and invariant proofs](#verification-and-proof) | Implemented |

## Boundary and scope

The kernel (`eng-core` and `eng-brick`) is built, approved and tested.
Step 03 lives outside the kernel: `eng-control` owns the command set,
session lifecycle, schemas and error model, while `eng-cli`, JSON-RPC
(`eng serve`) and MCP only translate requests into `eng-control` and
serialize its results ([D002](../wiki/decisions.md#d002)).

Nothing in this step changes [the kernel view](../wiki/kernel.md).
Bricks still have no settings and no memory ([D042](../wiki/decisions.md#d042),
[D055](../wiki/decisions.md#d055)), all state lives in entities, controls
are writes only ([D045](../wiki/decisions.md#d045)), and no brick ever
gains a path to an entity ([D041](../wiki/decisions.md#d041)).

**Out of scope for step 03:** system graph generation ([step 04](04-system-graph.md)),
scenes, prefabs and reflection ([step 05](05-scenes.md)), windows, GPU and
rendering ([steps 06–07](06-platform.md)), device input and replay
([step 08](08-input-replay.md)), Narrow ([step 09](09-narrow-framework.md)),
brick library downloads ([step 14](14-brick-library.md)) and runner codegen
([step 15](15-build-export.md)). Later steps register their own commands into
`eng-control` rather than adding parallel CLI or RPC paths.

## Open decisions for Ben

Three questions need Ben's call before writing the implementation plan
([D046](../wiki/decisions.md#d046)):

### Q1. How does `inspect` read an entity's values without breaking D041?

In the current kernel (`eng-core`), `World` and each entity's `Body<V>` are
private inside `eng_core::ecs::adapter`, `Runtime` has no read method,
entity structs `V` have no reflection until step 05, and `architecture.py`
forbids `bevy_ecs` outside `eng-core`. Two mechanisms are possible:

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Event-driven query (zero kernel edits)** | Host sends a query event through `TickInput`; entities subscribe and reply with plain-value answer events (the way `collision` asks `Locate` -> `Body` and `checker` asks `Roll` -> `Here`). A host-only `draw`-slot observer captures the latest tick's answers. | Keeps `eng-core` and `eng-brick` 100% untouched. **Cost:** because events arrive next tick ([D028](../wiki/decisions.md#d028), [D040](../wiki/decisions.md#d040)), asking and answering takes ticks, so you cannot inspect a paused tick on demand without advancing simulation time (or relying on continuous every-tick reporting with 1-tick lag). Every inspectable entity kind must hand-write query/answer reactions, and capturing from a `Copy` `draw` system without touching `eng-core` requires a leaked handle like `testing-suite/environment`. |
| **B. Narrow host-only snapshot hook (Recommended)** | Add a strictly host-only read snapshot on `Runtime` (`eng-core`) forwarded by `LinkedRuntime` (`eng-brick`), fed by a read-only snapshot closure registered on `Kind` at `game.entity(...)` time (replaced by reflection in step 05). `Brick`, `System`, `ReadSystem`, `Me` and entity reactions stay untouched. | Enables zero-tick, non-mutating `inspect` at tick 0 and while paused (`pause -> ctl -> step -> inspect`), with no `&'static` handle leak and no opt-in event round-trip. D041 compile-fail proofs and [kernel.md](../wiki/kernel.md) remain 100% true: bricks still have zero path to entities. **Cost:** requires a small, scoped, host-only addition to `eng-core` and `eng-brick`, which is an explicit exception to leaving the kernel untouched. |

**Recommendation:** **Option B** if Ben accepts that narrow host-only read
hook on `Runtime`/`LinkedRuntime`, because an agent debugging loop
(`pause -> ctl -> step -> inspect`) needs exact, non-mutating reads at the
current tick. If the kernel freeze is strict for step 03, use **Option A**
and document the 1-tick reporting lag and opt-in reaction requirement until
step 05 reflection.

### Q2. What order do the commands land in, and which transport comes first?

| Option | Sequence | Trade-offs |
| --- | --- | --- |
| **A. `eng-control` + CLI first, then JSON-RPC `eng serve`, then MCP (Recommended)** | **PR 1:** `eng-control` core (command registry, unified `EngineError`, schemas, offline project commands `new`, `brick new`, `brick list`, `check`, `schema`, and bounded `run`) + migrate `eng-cli` to dispatch solely through `eng-control`. **PR 2:** live session state machine, `pause`/`step`/`resume`/`draw`, `ctl`, `inspect`, and JSON-RPC 2.0 `eng serve` + CLI wiring. **PR 3:** MCP stdio adapter + testing-suite cross-transport parity and invariant proofs. | Small, independently verifiable PRs. `eng-control` is the single handler layer from PR 1, so no throwaway CLI-only logic is written. |
| **B. CLI + JSON-RPC `eng serve` together from PR 1** | Build offline commands, live session lifecycle and JSON-RPC transport in the first PR, then MCP in PR 2. | Proves two transports earlier, but bundles project scaffolding with the live session state machine into a much larger first PR. |

**Recommendation:** **Option A** — land `eng-control` + CLI offline
commands and bounded `run` first, then live session + JSON-RPC `eng serve`,
then MCP + full cross-adapter parity tests.

### Q3. What does `pause`/`step` mean exactly, and is `draw` part of a paused session?

**Recommendation:**

- **Pause is strictly between ticks, never mid-tick.** A tick
  (`deliver -> prepare -> simulate -> react -> entities`) is atomic in
  `eng-core`. A `pause` request received during an active tick lets that
  tick finish and commit its tick counter, then halts the session in
  `Paused` before the next tick opens.
- **`step` advances `N` complete ticks** (default `1`) from `Paused`,
  draining any controls queued for those ticks at each tick's opening,
  and returns to `Paused`.
- **Explicit `draw` is allowed while paused.** Under
  [D080](../wiki/decisions.md#d080), `Runtime::draw()` is read-only and
  reads what the latest completed tick sent; calling it repeatedly while
  paused returns the same picture and changes no simulation state.
  Headless `step` does not call `draw` automatically unless the caller
  explicitly requests it.

## Architecture and boundaries

```mermaid
flowchart LR
    CLI["eng-cli<br/>(flags, stdout/stderr, exit code)"] --> CTRL
    RPC["JSON-RPC<br/>(eng serve)"] --> CTRL
    MCP["MCP<br/>(eng serve --mcp)"] --> CTRL
    CTRL["eng-control<br/>(command set, session state,<br/>schemas, EngineError)"] --> BRICK["eng-brick<br/>(manifests, resolve, link,<br/>LinkedRuntime, ControlBus)"]
    CTRL --> CORE["eng-core<br/>(Runtime, FrameCount,<br/>Tick, RuntimeError)"]
```

- **One command set:** `eng-control` owns validation, dispatch, session
  lifecycle, schema export and error construction. Transport layers own
  only argument parsing, wire framing and exit/status serialization
  ([LLD 00](00-architecture.md#workspace-and-contracts)).
- **Dependency rules (`checks/architecture.py`):**
  - `eng-control` may depend on `eng-core` and `eng-brick` (and standard
    workspace serialization crates `serde`, `serde_json`). No CLI argument
    parser, no GPU/window crate, no async runtime.
  - `eng-cli` depends on `eng-control` only (replacing its direct
    `eng-core` edge from step 01), preventing `eng-cli` from growing a
    second loop or bypassing `eng-control`.
  - No brick crate may depend on `eng-control` or `eng-cli`.
- **Lint coverage (`lints/src/lib.rs`):** `eng-control` is a host crate
  (it owns filesystem project operations, stdio/socket framing and
  session threads, alongside `eng` and `eng_platform`), so host I/O is
  allowed there while `marrow_handwritten_event`, `unsafe_code = "forbid"`,
  and workspace Clippy rules (`HashMap`/`HashSet` forbidden, no
  `unwrap`/`expect`/`panic`) remain enforced.
- **Dependencies:** keep the crate graph light. Prefer `std::io`,
  `std::net`, `std::thread` and `serde`/`serde_json` (already in the
  lockfile) over pulling in `tokio` or a heavyweight RPC framework.
  `LinkedRuntime` is already `Send` ([D047](../wiki/decisions.md#d047)),
  so `eng serve` can run the world on a dedicated thread without an async
  runtime.

## Session states

Every command declares whether it is a **project operation** (no running
world) or a **session operation** (requires a linked runtime), and which
session states accept it:

| State | Meaning | Allowed operations |
| --- | --- | --- |
| `Offline` | No runtime attached; operates on project files on disk | `new`, `brick new`, `brick list`, `asset list`, `asset pack`, `check`, `schema` (static/project), `run` (bounded one-shot), `serve` |
| `Paused` | Linked runtime initialized and halted cleanly between ticks at tick `T` (`T >= 0`) | `reload`, `step`, `resume`, `run`, `ctl` (for tick `> T`), `inspect`, `draw`, `schema` (live), `status`, `shutdown` |
| `Running` | Linked runtime actively advancing ticks in a hosted session | `reload` without restart, `pause`, `ctl` (for future tick `> opened`), `schema` (live), `status`, `shutdown` |
| `Failed` | A system or entity failed ([D011](../wiki/decisions.md#d011)), or the host failed to clear uploads at publication | `reload`, `schema`, `status`, `shutdown`. Use `reload --restart` to start a fresh hosted game |

While `Offline`, `reload` returns `reload.no_game`. Other session-only
commands return `session.not_running`. Calling `step`, `resume` or `inspect` while
`Running` (before pausing) returns `session.invalid_state` with a hint to
`pause` first (or waits for the next tick boundary only where explicitly
specified below).

## Command set

All commands share canonical names (`new`, `brick.new`, `brick.list`,
`asset.list`, `asset.pack`, `check`, `graph`, `schema`, `run`, `capture`, `record`, `reload`, `replay`, `pause`, `step`, `resume`, `draw`, `inspect`,
`ctl`, `status`, `shutdown`, `serve`). In `eng-cli`, dotted names map to
subcommands (`eng brick new`, `eng brick list`, `eng asset list`,
`eng asset pack`); in JSON-RPC and MCP, they
use the canonical name directly.

| Command | Scope | Valid states | Effect | Input schema (key fields) | Result (JSON) | Primary errors |
| --- | --- | --- | --- | --- | --- | --- |
| `new` | Project | `Offline` | Write | `{ path, name }` | `{ path, name, files: [...] }` | `project.invalid_args`, `project.already_exists`, `io.failed` |
| `brick.new` | Project | `Offline` | Write | `{ path?, name, provides?: [string] }` | `{ name, path, files: [...] }` | `project.invalid_args`, `brick.invalid_manifest`, `project.already_exists`, `io.failed` |
| `brick.list` | Project | `Offline`, `Paused`, `Running`, `Failed` | Read | `{ path? }` | `{ bricks: [{ name, version, provides, events, controls, path }] }` | `project.not_found`, `brick.invalid_manifest`, `io.failed` |
| `check` | Project | `Offline`, `Paused`, `Running`, `Failed` | Read | `{ path? }` | `{ ok: true, bricks: [...], systems: [{ slot, brick, system }] }` | `project.not_found`, `brick.invalid_manifest`, `brick.registration_mismatch`, `brick.competing_providers`, `schedule.*`, `asset.*`, `scene.*`, `io.failed` |
| `asset.list` | Project | `Offline`, `Paused`, `Running`, `Failed` | Read | `{ path?, pack? }`, not both | `{ digest, items: [...], files: [...] }` ([LLD 10](10-assets.md#commands)) | `asset.*`, `project.not_found`, `brick.invalid_manifest`, `scene.*`, `io.failed` |
| `asset.pack` | Project | `Offline`, `Paused`, `Running`, `Failed` | Writes file | `{ out: string, path? }` | `{ path, digest, files: u64, bytes: u64 }` ([LLD 10](10-assets.md#commands)) | `asset.*`, `project.not_found`, `brick.invalid_manifest`, `scene.*`, `io.failed` |
| `graph` | Hybrid | `Offline`, `Paused`, `Running`, `Failed` | Read | `{ path?, test_results? }` | Canonical `GraphModel` JSON (`schema_version`, `mode`, `project_root`, `nodes`, `edges`, `schedule`, `diagnostics`, `session?`) | `graph.invalid_args`, `graph.invalid_test_results`, `brick.invalid_manifest`, `io.failed` |
| `schema` | Project / Session | Any | Read | `{ target?: "commands" \| "project" \| "session", path? }` | `{ commands: [...], field_types: [...], controls?: [...] }` | `project.not_found`, `brick.invalid_manifest`, `session.not_running` |
| `run` | Session / One-shot | `Offline`, `Paused` | Mutates world | `{ headless: bool, frames: u64 }` | `{ frames: u64 }` | `run.invalid_args`, `run.invalid_frames`, `runtime.tick_overflow`, `runtime.system_failed`, `runtime.entity_failed`, `runtime.failed` |
| `pause` | Session | `Running`, `Paused` | State transition | `{}` | `{ state: "paused", tick: u64 }` | `session.not_running`, `runtime.failed` |
| `step` | Session | `Paused` | Mutates world | `{ frames?: u64 (default 1) }` | `{ frames: u64, state: "paused" }` | `session.not_running`, `session.invalid_state`, `runtime.*` |
| `resume` | Session | `Paused` | State transition | `{}` | `{ state: "running", tick: u64 }` | `session.not_running`, `session.invalid_state`, `runtime.failed` |
| `draw` | Session | `Paused` | Read-only render slot | `{}` | `{ tick: u64 }` | `session.not_running`, `session.invalid_state`, `runtime.system_failed`, `runtime.failed` |
| `inspect` | Session | `Paused` | Read-only snapshot | `{ entity?: u64, kind?: string }` | `{ tick: u64, entities: [{ id, kind, values }] }` | `session.not_running`, `session.invalid_state`, `inspect.unknown_entity`, `inspect.unknown_kind`, `runtime.failed` |
| `ctl` | Session | `Paused`, `Running` | Queues write event | `{ address: string, params: object, tick?: u64 }` | `{ queued: true, address, tick: u64 }` | `session.not_running`, `control.unknown`, `control.invalid_params`, `runtime.failed` |
| `capture` | Session / One-shot | `Offline`, `Paused` | Mutates world, writes files | `{ frames: [u64], out: string }` | `{ frames: [{ frame, path, width, height }] }` ([LLD 07](07-render-retro.md#capture)) | `capture.invalid_args`, `capture.invalid_frames`, `capture.no_renderer`, `platform.no_picture`, `io.failed`, `runtime.*` |
| `record` | Session | `Paused`, `Failed` | Writes file | `{ out: string }` | `{ path: string, ticks: u64 }` ([LLD 08](08-input-replay.md)) | `session.not_running`, `session.invalid_state`, `record.invalid_args`, `record.late_start`, `io.failed` |
| `reload` | Session | `Paused`, `Failed`, `Running` without restart | Stages content or replaces the world | `{ restart?: bool }` | `{ state, digest, changed, from_tick?, reasons? }` ([LLD 10](10-assets.md#commands)) | `reload.invalid_args`, `reload.no_game`, `reload.rebuild_needed`, `session.invalid_state`, `asset.*`, `scene.*`, `brick.*`, `io.failed` |
| `replay` | Session / One-shot | `Offline` (only through a host with a game), `Paused` | Mutates world, writes files | `{ file: string, until?: u64, frames?: [u64], out?: string }` | `{ tick: u64, same_end: bool\|null, frames: [...] }` ([LLD 08](08-input-replay.md)) | `replay.invalid_args`, `replay.invalid_file`, `replay.different_start`, `replay.already_started`, `replay.no_game`, `capture.invalid_frames`, `capture.no_renderer`, `io.failed`, `runtime.*` |
| `status` | Session | Any | Read | `{}` | `{ state, tick: u64, pending_controls: u64, failed: bool, assets?: { published, staged, rejected } }` | (none) |
| `shutdown` | Session | `Paused`, `Running`, `Failed` | Stops session | `{}` | `{ stopped: true, tick: u64 }` | `session.not_running` |
| `serve` | Transport | `Offline` (CLI entry) | Hosts session | `{ transport: "jsonrpc" \| "mcp", stdio?: bool, listen?: string }` | Transport stream until shutdown | `serve.invalid_args`, `io.failed` |

### Command line flags

| Command | Flags |
| --- | --- |
| `eng new <path>` | `--name <kebab-name>`; the folder name otherwise |
| `eng brick new <name>` | `--path <dir>`, `--provides <capability>` (repeatable) |
| `eng brick list`, `eng check` | `--path <dir>` |
| `eng asset list` | `--path <dir>` or `--pack <file>`, `--connect <host:port>` |
| `eng asset pack` | `--out <file>`, `--path <dir>` |
| `eng schema` | `--target commands\|project\|session`, `--path <dir>`, `--connect <host:port>` |
| `eng run` | `--headless`, `--frames N` |
| `eng step` | `--frames N`, `--connect <host:port>` |
| `eng capture` | `--frames N,N,...`, `--out <dir>`, `--connect <host:port>` |
| `eng record` | `--out <file>`, `--connect <host:port>` |
| `eng reload` | `--restart`, `--connect <host:port>` |
| `eng replay` | `--file <file>`, `--until N`, `--frames N,N,...`, `--out <dir>`, `--connect <host:port>` |
| `eng ctl <address>` | `--tick N`, `--params <json>`, `--connect <host:port>` |
| `eng inspect` | `--kind <kind>`, `--entity <id>`, `--connect <host:port>` |
| `eng pause`, `eng resume`, `eng draw`, `eng status`, `eng shutdown` | `--connect <host:port>` |
| `eng serve` | `--stdio`, `--listen ADDR` or `--mcp` |

The flags of `eng graph` are in [LLD 04](04-system-graph.md).

### Command contract details

- **`new`:** creates `<path>/game.toml` (valid empty brick selection) and
  `<path>/bricks/`. Rejects non-kebab names and existing non-empty target
  directories. Writes no settings (`[config]`) and no game-specific code.
- **`brick.new`:** creates `bricks/<name>/brick.toml` and a minimal native
  Rust stub (`NativeBrick::new` + `publish!` placeholder) that passes
  `eng_brick::BrickManifest::parse` and all project lints on creation.
  Never writes `[config]` or component fields ([D041](../wiki/decisions.md#d041),
  [D055](../wiki/decisions.md#d055)).
- **`brick.list`:** scans `bricks/*/brick.toml` under the project root,
  validates each with `eng_brick::BrickManifest::parse`, and returns
  entries sorted deterministically by brick name (`BTreeMap`).
- **`check`:** parses `game.toml` and discovered `brick.toml` files, runs
  `eng_brick::resolve`, and returns the ordered system plan (`slot`,
  `brick`, `system`). Surfaces the exact `ManifestError` code, message,
  hint, `file` and `line` on any failure. It also loads every asset and
  expands every scene and prefab ([LLD 10](10-assets.md#loading)), all from
  one copy of the files, and reports the first mistake.
- **`asset.list`, `asset.pack`:** make the same copy, without the bricks.
  `asset.pack` replaces the file in `out` only when the whole pack is
  written, so a pack that fails keeps the old one. With no arguments in a
  hosted session, `asset.list` reads the published revision.
- **`reload`** checks a new revision. A compatible edit takes effect when the
  next tick opens, before its calls. An unchanged revision or one that needs
  a restart clears the staged edit. A rejected edit leaves both revisions
  intact. `status.assets` reports the published digest, the staged digest and
  tick, and the last rejection. Stock and offline commands return
  `reload.no_game` for a valid reload request.
- **`reload --restart`** replaces the world and its recording only after
  startup succeeds. The new game starts paused at tick 0. Pause a running
  game first. See [LLD 10](10-assets.md#a-changed-scene).
- **`schema`:** returns self-describing JSON schemas for all registered
  `eng-control` commands, the six `FieldType` variants (`bool`, `i64`,
  `u64`, `f32`, `string`, `entity`), and — when invoked against a project
  or live session — every write control addressable as `brick/control` or
  `cap:capability/control` with its exact parameter names and types.
- **`run`:** preserves [LLD 01](01-kernel-runtime.md#cli-and-failure-contract)'s
  exact contract for `eng run --headless --frames N`: stdout is
  `{"frames":N}`, exit code `0`, invalid flags exit `2` with empty stdout.
  In a hosted session, `run` advances `N` ticks from `Paused` (equivalent
  to `step { frames: N }`).
- **`ctl`:** accepts `brick/control` or `cap:capability/control`, a JSON
  object of parameters, and an optional target `tick` (defaults to
  `current_tick + 1` when `Paused`, or `opened_tick + 1` when `Running`).
  Strictly validates JSON types against `FieldType` (no lossy or implicit
  coercion: a JSON string `"1"` is rejected for `i64`, a non-finite float
  is rejected for `f32`, negative numbers are rejected for `u64`/`entity`)
  before calling `LinkedRuntime::enqueue`. Read controls do not exist
  ([D055](../wiki/decisions.md#d055)).

## Inspection

`inspect` returns a machine-readable JSON snapshot of entities at the
current tick:

```json
{
  "tick": 12,
  "entities": [
    { "id": 1, "kind": "board", "values": { "score": 3 } },
    { "id": 2, "kind": "enemy", "values": { "place": 10, "health": 2 } }
  ]
}
```

- **Deterministic order:** entities are always ordered by kind name
  (`BTreeMap`), then by creation order within each kind — matching the
  kernel's entity reaction order ([LLD 02](02-brick-system.md#one-step-per-tick)).
- **Filtering:** optional `kind` filters to one entity kind (unknown kind
  returns `inspect.unknown_kind`); optional `entity` filters to one entity
  ID (unknown or already-left entity returns `inspect.unknown_entity`).
- **Brick isolation invariant:** whichever option Ben picks in [Q1](#q1-how-does-inspect-read-an-entitys-values-without-breaking-d041),
  no brick ever receives an inspection handle, a `World`, a `Body`, or a
  callback that can read another entity. The host (`eng-control`) is the
  only caller of `inspect`.
- **Entity ID representation:** entity IDs in `inspect` and `ctl` (`FieldType::Entity`)
  use one canonical unsigned integer encoding (`u64`) across all three
  transports, so an agent can read an entity `id` from `inspect` and pass
  it back as an `entity` parameter to `ctl`.

## Live edit flow and ordering

### Trace of a live write control (`ctl`)

1. **Receive & parse:** CLI, JSON-RPC or MCP parses the request and calls
   `eng_control::dispatch(session, request)`.
2. **State check:** `eng-control` verifies the session is `Paused` or
   `Running` (not `Offline` or `Failed`).
3. **Parameter decode:** `eng-control` converts the JSON parameter object
   into `eng_brick::ControlArgs` using strict type checking. Any unknown
   control, missing parameter, extra parameter or type mismatch fails here
   with `control.unknown` or `control.invalid_params` — the runtime is not
   touched.
4. **Queue at tick boundary:** `eng-control` calls
   `LinkedRuntime::enqueue(address, target_tick, &args)`. `ControlBus`
   rejects any `target_tick <= opened_tick` and appends the validated
   event to `pending[target_tick]` in FIFO host order. `eng-control`
   returns `{ "queued": true, "address": ..., "tick": target_tick }`.
5. **Tick opening:** when `step` or `run` opens `target_tick`,
   `LinkedRuntime::run_with_input` delivers direct game input first, then
   `ControlBus::open(target_tick, input)` injects every control queued for
   `target_tick` in FIFO order before `prepare` runs.
6. **Simulation & entity step:** bricks run `prepare -> simulate -> react`
   reading the event via `Reader<E>`; subscribed entities react at the end
   of `target_tick` and update their own values ([D040](../wiki/decisions.md#d040)).
7. **Observe:** once `target_tick` commits, `inspect` returns the updated
   entity values.

### Ordering against `step`, `pause`, `inspect` and `draw`

- **Single command queue:** a hosted session processes commands in arrival
  order at tick boundaries only. Nothing preempts an in-progress tick.
- **No mid-tick pause:** a `pause` received while tick `T` is executing
  waits for `prepare`, `simulate`, `react` and entity reactions of tick `T`
  to finish and commit, then halts before tick `T + 1` opens.
- **No queue jumping:** controls targeting tick `T` execute in the exact
  order they were enqueued. Controls targeting tick `T + 1` never execute
  during tick `T`. Controls targeting any tick `<= opened_tick` are
  rejected before mutating the queue.
- **Inspection and drawing:** both observe committed tick boundaries only.
  Calling `draw` while `Paused` runs the read-only `Draw` slot against the
  latest completed tick ([D080](../wiki/decisions.md#d080)) and never
  advances the tick counter or alters entity values.

### Client disconnects

- **Stdio (`eng serve` / `eng serve --mcp`):** EOF or a broken output pipe
  is treated as a graceful `shutdown` request. If a tick is currently
  executing, it finishes to its boundary; then the session drops the
  runtime and the process exits cleanly (`0`). Never abort mid-tick or
  leave a dangling background thread.
- **Socket (`eng serve --listen`):** if a client disconnects mid-session,
  any already-acknowledged `ctl` events remain queued in `ControlBus`
  (preserving deterministic timeline semantics), any unacknowledged write
  is discarded, and the session stays healthy for reconnection or
  explicit `shutdown`.

## Error model and transport mapping

`eng-control` defines one canonical error type, `EngineError`, which wraps
`eng_core::RuntimeError`, `eng_brick::ManifestError`,
`eng_brick::ControlError` and `eng-control`'s own errors without losing
fields:

```json
{
  "code": "control.invalid_params",
  "message": "test-switch/flip requires parameter \"target\" of type Entity",
  "hint": "Supply all declared parameters with their exact types."
}
```

Optional structured fields (`file`, `line`, `slot`, `system`, `tick`,
`cause`) are included whenever the underlying error carries them and
omitted when `None`, matching [LLD 01](01-kernel-runtime.md#cli-and-failure-contract).

### Mapping one `EngineError` to all three transports

| Error class | Examples | CLI exit code & streams | JSON-RPC 2.0 error | MCP tool result |
| --- | --- | --- | --- | --- |
| Usage / validation / unknown target | `run.invalid_args`, `run.invalid_frames`, `control.unknown`, `control.invalid_params`, `inspect.unknown_entity`, `inspect.unknown_kind`, `project.invalid_args`, `serve.invalid_args` | Exit `2`; stdout empty; one JSON line (`EngineError`) on stderr | `code: -32601` (unknown command) or `-32602` (invalid params); `message: error.message`; `data: EngineError` | `isError: true`; JSON text content containing `EngineError` |
| Session state error | `session.not_running`, `session.invalid_state` | Exit `1`; stdout empty; `EngineError` on stderr | `code: -32001`; `message: error.message`; `data: EngineError` | `isError: true`; JSON text content containing `EngineError` |
| Project / manifest / schedule error | `project.not_found`, `project.already_exists`, `brick.invalid_manifest`, `brick.registration_mismatch`, `brick.competing_providers`, `brick.contract_mismatch`, `schedule.*`, `ecs.*` | Exit `1`; stdout empty; `EngineError` on stderr | `code: -32002`; `message: error.message`; `data: EngineError` | `isError: true`; JSON text content containing `EngineError` |
| Runtime failure | `runtime.tick_overflow`, `runtime.system_failed`, `runtime.entity_failed`, `runtime.failed`, `runtime.duplicate_brick`, `brick.sends_to_itself`, `entity.*`, `input.unknown_event` | Exit `1`; stdout empty; `EngineError` on stderr | `code: -32003`; `message: error.message`; `data: EngineError` | `isError: true`; JSON text content containing `EngineError` |
| Output / filesystem I/O failure | `run.output_failed`, `io.failed` | Exit `1`; `EngineError` on stderr if writable | `code: -32004`; `message: error.message`; `data: EngineError` | `isError: true`; JSON text content containing `EngineError` |

### Codes of the commands and the transports

The kernel's codes are in [LLD 01](01-kernel-runtime.md#cli-and-failure-contract)
and [LLD 02](02-brick-system.md), scene codes in
[LLD 05](05-scenes.md#diagnostic-codes), platform codes in
[LLD 06](06-platform.md#failure-cases-and-diagnostic-codes) and asset codes in
[LLD 10](10-assets.md#failures). The rest are
here, with the class that sets their exit code and JSON-RPC code above.
`checks/consistency.py` fails when the code gains one that no LLD names.

| Code | Class | When |
| --- | --- | --- |
| `command.unknown` | Usage | No command or `eng` subcommand has that name. |
| `draw.invalid_args`, `inspect.invalid_args`, `pause.invalid_args`, `resume.invalid_args`, `shutdown.invalid_args`, `status.invalid_args` | Usage | An unknown, repeated or malformed argument for that command. |
| `step.invalid_frames` | Usage | `step` got something other than a frame count. |
| `schema.invalid_target` | Usage | `target` is not `commands`, `project` or `session`. |
| `serve.transport_required` | Usage | `serve` was sent as a request; only a transport can start it. |
| `serve.unsupported_game` | Project | `game.toml` selects bricks, which `eng serve` cannot link before step 15. |
| `graph.invariant_violation` | Project | The built graph breaks its own rules; an engine defect. |
| `graph.serialize_failed` | Project | The graph could not be written as JSON; an engine defect. |
| `session.busy` | Session state | A second client connected to `eng serve --listen`. |
| `rpc.parse_error` | Usage | The line is not UTF-8 or not JSON. JSON-RPC code `-32700`. |
| `rpc.invalid_request` | Usage | The JSON is not a JSON-RPC 2.0 request. JSON-RPC code `-32600`. |
| `rpc.remote_error` | From the server's JSON-RPC code | `--connect` got an error that carries no `EngineError`. |
| `mcp.invalid_params` | Usage | `tools/call` has no usable `name` or `arguments`. |

Across all three adapters, `code`, `message`, `hint` and all present
optional fields are byte-for-byte identical for the same failure.
Machine-readable results never share a stream with diagnostics.

## Verification and proof

### Testing suite parity proof

Extend the [testing suite](../wiki/kernel.md#the-testing-suite) with a
fixture write control (on a test brick linked with an entity that reacts
to its event) and run the same sequence through **CLI**, **JSON-RPC** and
**MCP**:

1. **Discover:** call `schema` and locate the fixture control by both
   `brick/control` and `cap:capability/control`, verifying its exact
   parameter schema.
2. **Invoke & inspect:** call `ctl` with valid arguments, `step` to the
   assigned tick, and call `inspect`; verify all three adapters return the
   same updated entity values.
3. **Invalid parameters:** call `ctl` with a missing parameter, an extra
   parameter, a wrong type and a past tick; verify all three adapters
   return the exact same `code` and `hint` and that `inspect` shows zero
   world change.

### Invariant and adversarial tests

| Invariant | Proof |
| --- | --- |
| Cannot pause mid-tick | Issue `pause` while a multi-phase tick is executing; assert `prepare`, `simulate`, `react` and entity reactions all ran and committed tick `T` before `Paused` was observed. |
| Cannot jump the queue | Enqueue controls `A`, `B` for tick `T` and `C` for tick `T + 1`, plus attempt tick `<= opened`; assert delivery order is `[A, B]` on tick `T`, `[C]` on tick `T + 1`, and the past-tick call returns `control.invalid_params` without altering pending events. |
| Cannot reach an entity | Compile-fail and `architecture.py` checks confirm no brick can depend on `eng-control` or obtain an entity reference, and `ctl` only enqueues declared events through `ControlBus`. |
| Draw while paused is read-only | Call `draw` twice while `Paused` at tick `T`; assert tick remains `T`, entity values from `inspect` are unchanged, and both drawings match ([D080](../wiki/decisions.md#d080)). |
| Disconnect safety | Close stdio / drop client mid-session and mid-batch; assert the active tick completes cleanly, no panic occurs, and the server exits cleanly. |
| Project commands | Run `new`, `brick new`, `brick list`, `check` in a temp directory; verify scaffolded manifests pass `check` and invalid manifests report `file` and `line`. |

### Runnable exit check

```sh
cargo test --locked -p eng-control -p eng-cli
cargo run -p testing-suite
bash checks/verify.sh
```

## Proposed build order (after approval)

After Ben approves this LLD and answers [Q1–Q3](#open-decisions-for-ben),
write the detailed task plan in `docs/plans/03-control-api.md` and stop
for plan approval ([D046](../wiki/decisions.md#d046)). Assuming the
recommended option in [Q2](#q2-what-order-do-the-commands-land-in-and-which-transport-comes-first):

1. **PR 1 (`eng-control` foundation + CLI):** crate setup, `architecture.py`
   and lint registration, unified `EngineError`, command registry, `new`,
   `brick.new`, `brick.list`, `check`, `schema`, bounded `run`, and
   `eng-cli` migration.
2. **PR 2 (Live session + JSON-RPC `eng serve`):** session state machine,
   `pause`/`step`/`resume`/`draw`, `ctl`, `inspect` (per Q1), JSON-RPC 2.0
   `eng serve`, disconnect handling and ordering/invariant tests.
3. **PR 3 (MCP adapter + testing-suite parity):** MCP stdio adapter over
   `eng-control`, cross-adapter parity scenarios in `testing-suite`, and
   full `checks/verify.sh` + `checks/mutants.sh` verification.
