# Control API and CLI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task in the main session, with one fresh reviewer at the end ([D046](../wiki/decisions.md#d046)). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the shared `eng-control` command set, host-only entity inspection, unified `EngineError` model, and CLI, JSON-RPC (`eng serve`), and MCP adapters outside the kernel without breaking D041, D045, or D055.

**Architecture:** `eng-control` owns every command handler, schema export, session state machine (`Offline`, `Paused`, `Running`, `Failed`), and `EngineError` mapping. `eng-cli`, JSON-RPC `eng serve`, and MCP (`eng serve --mcp`) are thin adapters over `eng-control` only. `eng-core` and `eng-brick` receive only the narrow host-only snapshot hook Ben approved in [D056](../wiki/decisions.md#d056) (`Kind::inspect_with`, `Runtime::inspect`, `LinkedRuntime::inspect`, `ControlBus::describe`); `Brick`, `System`, `ReadSystem`, `Me`, and [docs/wiki/kernel.md](../wiki/kernel.md) remain unchanged.

**Tech Stack:** Rust 2024 (workspace toolchain), `serde`, `serde_json`, `std::io`/`std::net`/`std::thread` (no async runtime), Dylint project lints, Python 3.11+ verification scripts.

**Spec:** [docs/lld/03-control-api.md](../lld/03-control-api.md) (approved by Ben on 2026-12-25 with Q1=B, Q2=A, Q3=between-ticks + paused `draw`; [D056](../wiki/decisions.md#d056)).

## Global Constraints

- Follow the three-PR sequence from [LLD 03 Q2](../lld/03-control-api.md#q2-what-order-do-the-commands-land-in-and-which-transport-comes-first): PR 1 (`eng-control` foundation + CLI), PR 2 (live session + `inspect` + JSON-RPC `eng serve`), PR 3 (MCP adapter + testing-suite parity). Each PR is green on its own.
- Write the failing test first for every behavior change. Run `bash checks/verify.sh` before every commit; never weaken a gate.
- No new heavy dependencies: no `tokio`, no external RPC/MCP/CLI framework; use `std` and existing workspace crates (`serde`, `serde_json`). Never add `serde_json` to `eng-core` ([LLD 01](../lld/01-kernel-runtime.md#implementation-boundary)).
- Workspace lints apply everywhere: `unsafe_code = "forbid"`, `HashMap`/`HashSet`/`RandomState` forbidden (`BTreeMap`/`BTreeSet` only), `unwrap`/`expect`/`panic` denied, `marrow_handwritten_event` enforced even in host crates ([D047](../wiki/decisions.md#d047), [D053](../wiki/decisions.md#d053)).
- Do not edit `docs/wiki/kernel.md`. Never expose `World`, `Body`, or entity inspection to `Brick`, `System`, `ReadSystem`, or `Me` ([D041](../wiki/decisions.md#d041)). Controls remain write-only ([D055](../wiki/decisions.md#d055)).
- Preserve LLD 01's exact CLI contract for `eng run --headless --frames N`: stdout `{"frames":N}`, exit `0`, invalid flags exit `2` with empty stdout.
- Never merge or push to `main`. Each PR stops for Ben's written approval.

## Review Focus

1. **Silent JSON type coercion in `ctl`:** Passing `"1"` for `i64`, `1.5` for `u64`, `-1` for `u64`/`entity`, `NaN`/non-finite floats for `f32`, or `1` for `bool` must fail with `control.invalid_params` before touching `ControlBus`. Pinned in Task 7.
2. **Invalid or stale `Entity` bit patterns in `ctl` / `inspect`:** Passing an unknown or already-left entity ID to `inspect { entity }` must return `inspect.unknown_entity`, and passing an invalid `u64` bit pattern for `FieldType::Entity` in `ctl` must return `control.invalid_params` (never panic). Pinned in Task 5 and Task 7.
3. **Stream separation on CLI errors and stdout write failures:** Every CLI error leaves stdout completely empty, emits exactly one JSON line on stderr, and returns exit `2` (usage/validation) or `1` (session/manifest/runtime/IO). Pinned in Task 4.
4. **Mid-tick pause and past/current-tick `ctl` races:** Issuing `pause` while a batch is running must let the in-progress tick finish all phases and entity reactions before entering `Paused`; `ctl` for tick `<= opened` must fail with `control.invalid_params` without mutating `ControlBus::pending`. Pinned in Task 9.
5. **Partial/malformed JSON-RPC and MCP frames on disconnect:** Truncated JSON lines, invalid JSON-RPC `jsonrpc` version, or abrupt EOF/pipe close must return structured parse errors or shut down cleanly at the tick boundary without panicking or losing acknowledged future controls on socket disconnect. Pinned in Task 8 and Task 10.

## File Structure

- **PR 1 (`eng-control` foundation + CLI):**
  - Modify: `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`, `lints/src/lib.rs`, `tools/eng-cli/Cargo.toml`, `tools/eng-cli/src/main.rs`, `tools/eng-cli/tests/headless.rs`
  - Create: `tools/eng-control/Cargo.toml`, `tools/eng-control/src/lib.rs`, `tools/eng-control/src/error.rs`, `tools/eng-control/src/project.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/tests/project.rs`, `tools/eng-cli/tests/cli.rs`
- **PR 2 (Live session + `inspect` + JSON-RPC `eng serve`):**
  - Modify: `kernel/eng-core/src/ecs/adapter/entity.rs`, `kernel/eng-core/src/ecs/adapter.rs`, `kernel/eng-core/src/runtime.rs`, `kernel/eng-core/src/lib.rs`, `kernel/eng-brick/src/control.rs`, `kernel/eng-brick/src/lib.rs`, `tools/eng-control/src/lib.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-cli/src/main.rs`
  - Create: `tools/eng-control/src/session.rs`, `tools/eng-control/src/codec.rs`, `tools/eng-control/src/jsonrpc.rs`, `tools/eng-control/tests/session.rs`, `tools/eng-control/tests/jsonrpc.rs`
- **PR 3 (MCP adapter + testing-suite parity):**
  - Modify: `tools/eng-control/src/lib.rs`, `tools/eng-cli/src/main.rs`, `testing-suite/bricks/spawner/{brick.toml,src/lib.rs}` (or dedicated fixture control), `testing-suite/scenarios/Cargo.toml`, `testing-suite/scenarios/src/entities.rs`, `testing-suite/scenarios/src/lib.rs`, `docs/lld/03-control-api.md`, `docs/TASKS.md`, `docs/wiki/traceability.md`
  - Create: `tools/eng-control/src/mcp.rs`, `tools/eng-control/tests/mcp.rs`, `testing-suite/scenarios/tests/control_parity.rs`

---

## PR 1: `eng-control` foundation and CLI

### Task 1: Crate setup, boundary checks, and unified `EngineError`

**Files:**
- Create: `tools/eng-control/Cargo.toml`, `tools/eng-control/src/lib.rs`, `tools/eng-control/src/error.rs`
- Modify: `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`, `lints/src/lib.rs`

**Interfaces:**
- Consumes: `eng_core::RuntimeError`, `eng_brick::{ManifestError, ControlError}`.
- Produces:
  - `eng_control::ErrorClass::{Usage, SessionState, Project, Runtime, Io}`
  - `eng_control::EngineError { code: String, message: String, hint: String, file: Option<String>, line: Option<u32>, slot: Option<String>, system: Option<String>, tick: Option<u64>, cause: Option<String>, class: ErrorClass }`
  - `EngineError::cli_exit_code(&self) -> u8` (`2` for `Usage`, `1` for all others)
  - `EngineError::jsonrpc_code(&self) -> i32` (`-32601` for `command.unknown`, `-32602` for other `Usage`, `-32001` `SessionState`, `-32002` `Project`, `-32003` `Runtime`, `-32004` `Io`)
  - `From<RuntimeError>`, `From<ManifestError>`, `From<ControlError>` for `EngineError`
  - `Serialize` on `EngineError` omitting `class` and any `None` optional fields.

- [ ] **Step 1: Write the failing architecture and error-mapping tests**

In `checks/test_architecture.py`, add a test asserting `ALLOWED_LOCAL["eng-control"] == {"eng-core", "eng-brick"}` and that a brick crate depending on `eng-control` is reported as a violation. In `tools/eng-control/src/error.rs` (`#[cfg(test)]`), write `maps_kernel_brick_and_control_errors_losslessly`: convert a `RuntimeError` with `cause`/`location`/`slot`/`system`/`tick`, a `ManifestError` with `file`/`line`, and a `ControlError` (`control.invalid_params`), and assert `code`, `message`, `hint`, optional fields, `cli_exit_code()`, and `jsonrpc_code()` match [LLD 03](../lld/03-control-api.md#error-model-and-transport-mapping).

- [ ] **Step 2: Run tests to verify they fail**

Run: `PYTHONPATH=checks python3 -m unittest -v test_architecture` and `cargo test -p eng-control`
Expected: FAIL — `eng-control` is not yet registered or implemented.

- [ ] **Step 3: Add `tools/eng-control`, update `architecture.py` and `lints/src/lib.rs`, and implement `error.rs`**

Add `"tools/eng-control"` to root `Cargo.toml` members with `[lints] workspace = true` and normal deps `eng-core`, `eng-brick`, `serde`, `serde_json`. Add `"eng-control": {"eng-core", "eng-brick"}` to `ALLOWED_LOCAL` in `checks/architecture.py` (keep `"eng-cli"` updated in Task 4 so the workspace stays green here). Add `"eng_control"` to `HOST` in `lints/src/lib.rs`. Implement `ErrorClass` and `EngineError` in `tools/eng-control/src/error.rs`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control` and `PYTHONPATH=checks python3 -m unittest -v test_architecture`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Add eng-control crate, boundaries, and unified EngineError"`

### Task 2: Project commands (`new`, `brick.new`, `brick.list`, `check`)

**Files:**
- Create: `tools/eng-control/src/project.rs`, `tools/eng-control/tests/project.rs`
- Modify: `tools/eng-control/src/lib.rs`

**Interfaces:**
- Consumes: `eng_brick::{BrickManifest, GameManifest, resolve}`, `EngineError`.
- Produces:
  - `project::new_project(path: &Path, name: &str) -> Result<Value, EngineError>`
  - `project::new_brick(root: &Path, name: &str, provides: &[String]) -> Result<Value, EngineError>`
  - `project::list_bricks(root: &Path) -> Result<Value, EngineError>`
  - `project::check_project(root: &Path) -> Result<Value, EngineError>`

- [ ] **Step 1: Write the failing project command tests**

In `tools/eng-control/tests/project.rs`, add tests using temporary directories:
1. `new_and_brick_new_produce_valid_project_that_passes_check`: run `new_project`, `new_brick("wind", &["weather"])`, `list_bricks` (verify sorted output, no config/settings fields), add the brick to `game.toml`, and assert `check_project` returns `{ "ok": true, ... }` with the planned systems.
2. `rejects_bad_names_existing_dirs_and_invalid_manifests`: assert non-kebab names return `project.invalid_args`, non-empty target returns `project.already_exists`, missing `game.toml` returns `project.not_found`, and a malformed `brick.toml` returns `brick.invalid_manifest` preserving `file` and `line`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test project`
Expected: FAIL — `project` module does not exist yet.

- [ ] **Step 3: Implement `tools/eng-control/src/project.rs`**

Validate lowercase kebab-case names. `new_project` writes a valid empty `game.toml` and creates `bricks/`. `new_brick` writes `bricks/<name>/brick.toml` (with optional `provides` and `[capabilities.<cap>]`, zero `[config]` or component keys) and a minimal `src/lib.rs` stub using `NativeBrick::new`. `list_bricks` reads `bricks/*/brick.toml` into a `BTreeMap` by brick name and returns `{ bricks: [...] }`. `check_project` parses `game.toml` and all discovered `brick.toml` files, calls `eng_brick::resolve`, and maps `ManifestError` directly into `EngineError`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control --test project`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Implement eng-control project scaffolding, listing, and check"`

### Task 3: Command registry, `schema`, and bounded `run`

**Files:**
- Create: `tools/eng-control/src/schema.rs`, `tools/eng-control/src/dispatch.rs`
- Modify: `tools/eng-control/src/lib.rs`

**Interfaces:**
- Consumes: `eng_core::{FrameCount, RuntimeBuilder}`, `project::*`, `EngineError`.
- Produces:
  - `eng_control::CommandSpec { name, scope, valid_states, effect, input_schema, result_schema }`
  - `eng_control::Request { command: String, params: Value }`
  - `eng_control::command_specs() -> &'static [CommandSpec]`
  - `eng_control::dispatch_offline(request: &Request) -> Result<Value, EngineError>`
  - `schema::describe(target: &str, path: Option<&Path>, live_controls: Option<&[ControlInfo]>) -> Result<Value, EngineError>`

- [ ] **Step 1: Write the failing tests for registry, `schema`, and bounded `run`**

In `tools/eng-control/src/dispatch.rs` (`#[cfg(test)]`), add:
1. `schema_lists_all_canonical_commands_and_six_field_types`: call `dispatch_offline` for `schema` (`target: "commands"`) and assert every command in [LLD 03](../lld/03-control-api.md#command-set) and all six `FieldType` variants appear in deterministic order; for `target: "project"`, assert declared `brick/control` and `cap:capability/control` entries are returned.
2. `offline_run_matches_lld01_and_rejects_session_only_commands`: assert `run { headless: true, frames: 120 }` returns `{"frames": 120}`, missing/non-headless returns `run.invalid_args`, and calling `ctl`, `inspect`, `pause`, `step`, `resume`, `draw`, or `shutdown` offline returns `session.not_running`; unknown command returns `command.unknown` (`jsonrpc_code == -32601`, `cli_exit_code == 2`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control dispatch`
Expected: FAIL — `schema` and `dispatch` modules do not exist yet.

- [ ] **Step 3: Implement `schema.rs` and `dispatch.rs`**

Define the canonical command table in `schema.rs` (one source of truth reused later by MCP `tools/list`). Implement `dispatch_offline` in `dispatch.rs` routing `new`, `brick.new`, `brick.list`, `check`, `schema`, `run`, `status` (reporting `Offline`), and rejecting session-only commands with `session.not_running`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Add eng-control command registry, schema, and offline dispatch"`

### Task 4: Migrate `eng-cli` to dispatch solely through `eng-control`

**Files:**
- Modify: `tools/eng-cli/Cargo.toml`, `tools/eng-cli/src/main.rs`, `tools/eng-cli/tests/headless.rs`, `checks/architecture.py`
- Create: `tools/eng-cli/tests/cli.rs`

**Interfaces:**
- Consumes: `eng_control::{Request, EngineError, dispatch_offline}`.
- Produces: `eng` binary supporting `new`, `brick new`, `brick list`, `check`, `schema`, `run --headless --frames N`, and `status`, with `eng-cli` depending only on `eng-control` (no direct `eng-core` edge).

- [ ] **Step 1: Write the failing CLI process tests**

In `tools/eng-cli/tests/cli.rs`, spawn the `eng` binary and assert:
1. `eng new`, `eng brick new`, `eng brick list`, `eng check`, and `eng schema` each write valid JSON on stdout, empty stderr, and exit `0`.
2. Every error case (unknown subcommand, bad `--frames`, missing project, invalid `brick.toml`, offline `eng ctl`/`eng inspect`) leaves stdout **empty**, writes one JSON line with `code`, `message`, `hint` on stderr, and exits `2` (usage/validation) or `1` (project/session/runtime/IO).
3. Existing `tools/eng-cli/tests/headless.rs` continues to pass unchanged.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-cli --test cli`
Expected: FAIL — `eng-cli` currently parses only `run`.

- [ ] **Step 3: Migrate `eng-cli` and tighten `architecture.py`**

Replace `eng-core` with `eng-control` in `tools/eng-cli/Cargo.toml`, and update `ALLOWED_LOCAL["eng-cli"]` in `checks/architecture.py` to `{"eng-control"}`. Rewrite `tools/eng-cli/src/main.rs` as a thin argument-to-`Request` translator calling `eng_control::dispatch_offline`, printing one JSON line to stdout on `Ok` (returning `run.output_failed` exit `1` if writing fails) and one JSON `EngineError` line to stderr with `error.cli_exit_code()` on `Err`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-cli` and `python3 checks/architecture.py`
Expected: PASS.

- [ ] **Step 5: Verify and commit PR 1**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Route eng-cli through eng-control and tighten CLI dependency boundary"`

---

## PR 2: Live session, host-only `inspect`, and JSON-RPC `eng serve`

### Task 5: Narrow host-only inspection hook in `eng-core` and `eng-brick` (Q1 Option B)

**Files:**
- Modify: `kernel/eng-core/src/ecs/adapter/entity.rs`, `kernel/eng-core/src/ecs/adapter.rs`, `kernel/eng-core/src/runtime.rs`, `kernel/eng-core/src/lib.rs`, `kernel/eng-brick/src/control.rs`, `kernel/eng-brick/src/lib.rs`
- Test: `kernel/eng-core/tests/kernel.rs`, `kernel/eng-brick/tests/control.rs`

**Interfaces:**
- Consumes: existing `Kind<V>`, `Entity(BevyEntity)`, `Runtime`, `LinkedRuntime`, `ControlBus`.
- Produces:
  - `eng_core::InspectValue::{Bool(bool), I64(i64), U64(u64), F32(f32), String(String), Entity(Entity)}`
  - `eng_core::EntitySnapshot { pub id: Entity, pub kind: String, pub values: BTreeMap<String, InspectValue> }`
  - `Entity::to_bits(self) -> u64` and `Entity::from_bits(bits: u64) -> Option<Self>`
  - `Kind::inspect_with(&mut self, read: fn(&V) -> BTreeMap<String, InspectValue>) -> &mut Self`
  - `Runtime::tick(&self) -> Tick` and `Runtime::inspect(&self) -> Result<Vec<EntitySnapshot>, RuntimeError>`
  - `eng_brick::ControlDescriptor { pub address: String, pub brick: String, pub name: String, pub capability: Option<String>, pub params: BTreeMap<String, FieldType> }`
  - `ControlBus::describe(&self) -> Vec<ControlDescriptor>`
  - `LinkedRuntime::tick(&self) -> Tick` and `LinkedRuntime::inspect(&self) -> Result<Vec<EntitySnapshot>, RuntimeError>`

- [ ] **Step 1: Write the failing tests and compile-fail proof**

In `kernel/eng-core/tests/kernel.rs`, add:
1. `host_inspects_entities_at_tick_zero_and_after_steps_in_deterministic_order`: define two kinds (`"board"` and `"enemy"`) with `inspect_with`, verify `inspect()` at tick 0 returns sorted snapshots without advancing ticks, reflects updates after `step()`, excludes entities that called `me.leave()`, and returns `runtime.failed` on a poisoned runtime.
2. `entity_bit_round_trip_rejects_invalid_bits`: verify `Entity::to_bits` -> `Entity::from_bits` round-trips for live entities and returns `None` for invalid bit patterns.
3. Doctest (`compile_fail`) on `Runtime::inspect` proving a brick system (`Brick::simulate` / `Brick::draw`) still cannot take `&Runtime` or inspect entities ([D041](../wiki/decisions.md#d041)).
In `kernel/eng-brick/tests/control.rs`, add `describe_lists_concrete_and_capability_controls_sorted`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-core --test kernel host_inspects` and `cargo test -p eng-brick --test control describe_lists`
Expected: FAIL — `inspect_with`, `inspect`, and `describe` do not exist yet.

- [ ] **Step 3: Implement the host-only hooks without touching `Brick`, `System`, `ReadSystem`, or `Me`**

In `kernel/eng-core/src/ecs/adapter/entity.rs`, add `InspectValue`, `EntitySnapshot`, `Entity::to_bits`/`from_bits` (via `BevyEntity::to_bits`/`try_from_bits`), and an optional `inspector: Option<fn(&V) -> BTreeMap<String, InspectValue>>` on `Kind<V>` (defaulting to empty values map if unregistered). Add `Runner::inspect(&self) -> Vec<EntitySnapshot>` iterating kinds in sorted name order and `living` in creation order. Expose `Runtime::tick` and `Runtime::inspect` (rejecting failed runtimes with `runtime.failed`). In `kernel/eng-brick/src/control.rs`, add `ControlDescriptor`, `ControlBus::describe`, `LinkedRuntime::tick`, and `LinkedRuntime::inspect`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-core -p eng-brick`
Expected: PASS (including all existing D041 compile-fail doctests).

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Add host-only entity snapshot and control descriptor hooks"`

### Task 6: Live session state machine (`pause`, `step`, `resume`, `draw`, `status`, `shutdown`)

**Files:**
- Create: `tools/eng-control/src/session.rs`, `tools/eng-control/tests/session.rs`
- Modify: `tools/eng-control/src/lib.rs`, `tools/eng-control/src/dispatch.rs`

**Interfaces:**
- Consumes: `eng_brick::LinkedRuntime`, `eng_core::{FrameCount, Tick}`, `EngineError`.
- Produces:
  - `eng_control::SessionState::{Offline, Paused, Running, Failed}`
  - `eng_control::SessionHandle` (`Send + Clone` command channel to dedicated worker thread owning `LinkedRuntime`)
  - `SessionHandle::start(runtime: LinkedRuntime) -> Self` (starts in `Paused` at tick 0)
  - `SessionHandle::dispatch(&self, request: &Request) -> Result<Value, EngineError>`
  - `SessionHandle::shutdown(&self) -> Result<Value, EngineError>`

- [ ] **Step 1: Write the failing session lifecycle tests**

In `tools/eng-control/tests/session.rs`, add tests covering:
1. Initial state is `Paused` at tick `0`; `step` defaults to `frames: 1` and returns `{ "frames": 1, "state": "paused" }`; `run { frames: 5 }` advances 5 ticks and stays `Paused`.
2. `resume` transitions to `Running`; calling `step` or `inspect` while `Running` returns `session.invalid_state`; `pause` returns `{ "state": "paused", "tick": T }`.
3. `draw` succeeds while `Paused` without changing `tick`, fails with `session.invalid_state` while `Running`.
4. After a system failure, state becomes `Failed`, `status` reports `failed: true`, and `step`/`draw`/`ctl` return `runtime.failed`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test session`
Expected: FAIL — `session` module does not exist yet.

- [ ] **Step 3: Implement `tools/eng-control/src/session.rs`**

Spawn one `std::thread` owning `LinkedRuntime`, receiving ordered commands over `std::sync::mpsc`. When `Running`, advance one complete tick per loop iteration and poll the command channel **only between ticks**, so `pause`, `ctl`, `status`, and `shutdown` never preempt an active tick. On `RuntimeError` during `step`/`draw`, transition to `Failed` while keeping the worker alive for `status`, `schema`, and `shutdown`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control --test session`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Implement eng-control live session state machine on worker thread"`

### Task 7: Strict parameter codec, `ctl`, and `inspect` dispatch

**Files:**
- Create: `tools/eng-control/src/codec.rs`
- Modify: `tools/eng-control/src/session.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/lib.rs`
- Test: `tools/eng-control/tests/session.rs`

**Interfaces:**
- Consumes: `ControlBus::describe`, `LinkedRuntime::enqueue`, `LinkedRuntime::inspect`, `InspectValue`, `Entity::to_bits`/`from_bits`.
- Produces:
  - `codec::decode_args(schema: &BTreeMap<String, FieldType>, raw: &Value) -> Result<ControlArgs, EngineError>`
  - `codec::encode_snapshots(tick: Tick, snapshots: &[EntitySnapshot], kind: Option<&str>, entity: Option<u64>) -> Result<Value, EngineError>`
  - Live `ctl`, `inspect`, and `schema { target: "session" }` handlers in `SessionHandle::dispatch`.

- [ ] **Step 1: Write the failing codec, `ctl`, and `inspect` tests**

In `tools/eng-control/tests/session.rs`, add:
1. `ctl_rejects_coercion_missing_extra_and_bad_entity_bits`: assert `"1"` for `i64`, `1.5` for `u64`, `-1` for `u64`/`entity`, `1` for `bool`, non-finite float for `f32`, missing param, extra param, and invalid entity bits all return `control.invalid_params` without touching `pending_controls`.
2. `ctl_queues_for_default_next_tick_and_inspect_observes_result`: discover a fixture write control via `schema { target: "session" }`, invoke via `brick/control` and `cap:capability/control`, step to the assigned tick, and verify `inspect` returns updated values; verify `inspect { kind: "missing" }` returns `inspect.unknown_kind` and `inspect { entity: 999999 }` returns `inspect.unknown_entity`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test session ctl_`
Expected: FAIL — `codec` and live `ctl`/`inspect` handlers do not exist yet.

- [ ] **Step 3: Implement `tools/eng-control/src/codec.rs` and wire into `session.rs`**

Decode each `FieldType` strictly from `serde_json::Value` (`as_bool`, `as_i64`, `as_u64`, finite `f64 -> f32`, `as_str`, `as_u64().and_then(Entity::from_bits)`). For `ctl`, resolve `address` against `ControlBus::describe()` (returning `control.unknown` if absent), decode args with `codec::decode_args`, default `tick` to `current_tick + 1`, and call `LinkedRuntime::enqueue`. For `inspect`, call `LinkedRuntime::inspect`, apply optional `kind`/`entity` filters, and serialize with canonical `u64` entity IDs via `Entity::to_bits()`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control --test session`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Implement strict control parameter codec, live ctl, and inspect"`

### Task 8: JSON-RPC 2.0 transport (`eng serve`) and disconnect handling

**Files:**
- Create: `tools/eng-control/src/jsonrpc.rs`, `tools/eng-control/tests/jsonrpc.rs`
- Modify: `tools/eng-control/src/lib.rs`, `tools/eng-cli/src/main.rs`

**Interfaces:**
- Consumes: `SessionHandle`, `Request`, `EngineError::jsonrpc_code`.
- Produces:
  - `jsonrpc::serve_reader_writer(session: Option<&SessionHandle>, reader: impl BufRead, writer: impl Write) -> Result<(), EngineError>`
  - `jsonrpc::serve_tcp(session: Option<&SessionHandle>, addr: &str) -> Result<(), EngineError>`
  - CLI subcommand `eng serve [--stdio | --listen ADDR]` (default `--stdio`).

- [ ] **Step 1: Write the failing JSON-RPC and disconnect tests**

In `tools/eng-control/tests/jsonrpc.rs`, add:
1. `dispatches_requests_and_maps_engine_errors_with_exact_data`: send `schema`, `ctl`, `step`, `inspect`, unknown method (`-32601`), invalid params (`-32602`), invalid session state (`-32001`), and malformed JSON (`-32700`), asserting exact `error.code`, `error.message`, and `error.data` matching `EngineError`.
2. `stdio_eof_shuts_down_cleanly_and_socket_disconnect_keeps_queued_controls`: (a) close stdio reader mid-session and assert clean `Ok(())` exit after the active tick finishes; (b) on TCP `--listen 127.0.0.1:0`, enqueue a `ctl` for tick `T`, disconnect client 1, reconnect client 2, `step` to `T`, and assert the acknowledged control executed.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test jsonrpc`
Expected: FAIL — `jsonrpc` module does not exist yet.

- [ ] **Step 3: Implement `tools/eng-control/src/jsonrpc.rs` and wire `eng serve` in `eng-cli`**

Parse line-delimited JSON-RPC 2.0 requests (`jsonrpc == "2.0"`, `id`, `method`, optional `params` defaulting to `{}`), dispatch to `SessionHandle` (or `dispatch_offline` when no session is attached), and write one JSON response line per request. On stdio EOF or broken pipe, call `SessionHandle::shutdown()` and return `Ok(())`. On TCP client disconnect, drop only that client connection while keeping the session and its acknowledged `ControlBus` queue intact.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control --test jsonrpc` and `cargo test --locked -p eng-cli`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Add JSON-RPC 2.0 eng serve transport and disconnect handling"`

### Task 9: Ordering and adversarial invariant tests

**Files:**
- Modify: `tools/eng-control/tests/session.rs`

**Interfaces:**
- Consumes: `SessionHandle`, `LinkedRuntime`, `NativeBrick`.
- Produces: regression proofs for all five invariants in [LLD 03](../lld/03-control-api.md#invariant-and-adversarial-tests).

- [ ] **Step 1: Write the invariant tests**

In `tools/eng-control/tests/session.rs`, add:
1. `cannot_pause_mid_tick`: use a test brick whose `prepare`, `simulate`, `react` and entity reaction each record phase execution; while `Running`, send `pause` and assert every completed tick up to the paused tick ran all three phases plus entity reaction with zero half-ticks.
2. `cannot_jump_the_queue`: enqueue controls `A`, `B` for tick `T` and `C` for tick `T + 1`, plus attempt tick `<= opened` (must return `control.invalid_params`); assert delivery order is `[A, B]` on tick `T`, `[C]` on tick `T + 1`, and the rejected call left `pending_controls` unchanged.
3. `draw_twice_while_paused_is_idempotent_and_read_only`: call `draw` twice at paused tick `T`, assert tick stays `T`, entity snapshots are unchanged, and both drawings observe the identical latest-tick batch ([D051](../wiki/decisions.md#d051)).

- [ ] **Step 2: Run tests to verify they pass (and mutate one invariant to prove each test catches breaks)**

Run: `cargo test --locked -p eng-control --test session`
Expected: PASS.

- [ ] **Step 3: Verify and commit PR 2**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Add tick-boundary pause, queue-ordering, and paused-draw invariant tests"`

---

## PR 3: MCP adapter and testing-suite cross-adapter parity

### Task 10: MCP stdio adapter (`eng serve --mcp`)

**Files:**
- Create: `tools/eng-control/src/mcp.rs`, `tools/eng-control/tests/mcp.rs`
- Modify: `tools/eng-control/src/lib.rs`, `tools/eng-cli/src/main.rs`

**Interfaces:**
- Consumes: `command_specs()`, `SessionHandle`, `dispatch_offline`, `EngineError`.
- Produces:
  - `mcp::serve_stdio(session: Option<&SessionHandle>, reader: impl BufRead, writer: impl Write) -> Result<(), EngineError>`
  - CLI flag `eng serve --mcp`.

- [ ] **Step 1: Write the failing MCP tests**

In `tools/eng-control/tests/mcp.rs`, add:
1. `mcp_initialize_lists_all_tools_and_calls_commands`: send `initialize`, `tools/list` (assert every canonical `eng-control` command appears with its `inputSchema`), and `tools/call` for `schema`, `ctl`, `step`, `inspect`.
2. `mcp_error_returns_is_error_true_with_exact_engine_error_json`: call `tools/call` with invalid `ctl` parameters and assert `result.isError == true` and the parsed JSON text content equals the exact `EngineError` (`code`, `message`, `hint`) produced by CLI and JSON-RPC; verify EOF shuts down cleanly.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test mcp`
Expected: FAIL — `mcp` module does not exist yet.

- [ ] **Step 3: Implement `tools/eng-control/src/mcp.rs` and wire `--mcp` in `eng-cli`**

Handle MCP JSON-RPC 2.0 over stdio: `initialize` (returning protocol version + `tools` capability), `notifications/initialized` (no response), `tools/list` (derived directly from `command_specs()`), and `tools/call` (routing `params.name` + `params.arguments` into `SessionHandle::dispatch` or `dispatch_offline`, wrapping `Ok(val)` in `content: [{ type: "text", text }]`, `isError: false`, and `Err(err)` in `isError: true` with serialized `EngineError`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p eng-control --test mcp` and `cargo test --locked -p eng-cli`
Expected: PASS.

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Add MCP stdio adapter over eng-control"`

### Task 11: Testing-suite fixture control and cross-adapter parity proof

**Files:**
- Modify: `testing-suite/bricks/spawner/brick.toml`, `testing-suite/bricks/spawner/src/lib.rs`, `testing-suite/scenarios/Cargo.toml`, `testing-suite/scenarios/src/entities.rs`, `testing-suite/scenarios/src/lib.rs`, `checks/architecture.py`
- Create: `testing-suite/scenarios/tests/control_parity.rs`

**Interfaces:**
- Consumes: `eng_control::{dispatch_offline, SessionHandle, jsonrpc, mcp}`, `eng-cli` binary.
- Produces: fixture write control `spawner/spawn` (also exported via capability `cap:spawner/spawn`), `inspect_with` on test entities (`enemy`, `board`, `director`), and end-to-end parity test across CLI, JSON-RPC, and MCP.

- [ ] **Step 1: Write the failing cross-adapter parity test**

In `testing-suite/scenarios/tests/control_parity.rs`, add `fixture_control_behaves_identically_across_cli_jsonrpc_and_mcp`:
1. Start three identical linked testing-suite sessions driven through (a) direct `eng-control`/CLI adapter, (b) JSON-RPC `serve_reader_writer`, and (c) MCP `serve_stdio`.
2. In each adapter: call `schema` to discover `spawner/spawn` and `cap:spawner/spawn`; invoke `ctl` with valid parameters; `step` to the assigned tick; call `inspect` and assert all three return identical entity values.
3. In each adapter: invoke `ctl` with missing param, extra param, wrong type, and past tick; assert all three return byte-for-byte identical `code` and `hint`, and assert `inspect` shows zero world mutation.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p testing-suite --test control_parity`
Expected: FAIL — fixture control and `inspect_with` registrations do not exist yet.

- [ ] **Step 3: Wire the fixture control, `inspect_with`, and parity test**

Add `[controls.spawn]` (`effect = "write"`, `event = "Due"`, `params = { place = "u64", health = "i64" }`) and capability export `spawner` to `testing-suite/bricks/spawner/{brick.toml,src/lib.rs}` (bound via `.writes::<Due>("spawn")`). Register `inspect_with` on `Enemy`, `Board`, and `Director` in `testing-suite/scenarios/src/entities.rs`. Add `"eng-control"` to `ALLOWED_LOCAL["testing-suite"]` in `checks/architecture.py` (never to any `testing-*` brick crate). Keep all six existing scenarios and `fight.txt` unchanged and green.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --locked -p testing-suite` and `cargo run --locked -p testing-suite`
Expected: PASS (all 6 existing scenarios + `control_parity`).

- [ ] **Step 5: Verify and commit**

Run `bash checks/verify.sh`, then commit:
`git commit -m "Prove fixture control discovery, invocation, inspection, and error parity"`

### Task 12: Wiki updates and final verification

**Files:**
- Modify: `docs/lld/03-control-api.md`, `docs/TASKS.md`, `docs/wiki/traceability.md`

**Interfaces:**
- Consumes: completed PR 1–3 evidence.
- Produces: updated LLD 03 state table (`Built`), checked step 03 tasks in `docs/TASKS.md`, and session trace in `docs/wiki/traceability.md`. `docs/wiki/kernel.md` remains untouched.

- [ ] **Step 1: Update docs and verify `kernel.md` is untouched**

Mark LLD 03 parts `Built`, check off the three step 03 items in `docs/TASKS.md` and update "Where we left off", and record the step 03 build evidence in `docs/wiki/traceability.md`. Confirm `git diff main -- docs/wiki/kernel.md` is empty.

- [ ] **Step 2: Run full verification suite and mutation check**

Run:
```sh
cargo test --locked -p eng-control -p eng-cli
cargo run --locked -p testing-suite
bash checks/verify.sh
bash checks/mutants.sh
```
Expected: all checks PASS with zero surviving mutants on changed lines.

- [ ] **Step 3: Commit PR 3**

`git commit -m "Update LLD 03, tasks, and trace after step 03 completion"`
