# Scenes, Prefabs and Reflection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task in the main session, with one fresh reviewer at the end ([D046](../wiki/decisions.md#d046)). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `engine/eng-scene` (reflected `TypeRegistry`, deterministic Draft 2020-12 JSON Schema generation, `.scene.json` / `.prefab.json` parsing, depth-first prefab expansion with cycle detection and override precedence, two-phase atomic spawning, and deterministic lossless saving), add narrow host-only startup/inspect hooks in `eng-core`/`eng-brick`, and integrate scene checking, schema export, and non-finite float guarding into `eng-control` and `eng-cli`.

**Architecture:** `eng-scene` lives outside `kernel/` at `engine/eng-scene` with a single local dependency (`eng-core`) so exported games can ship it without `eng-control` or `eng-cli`. `eng-core` adds `InspectValue::Null` and a host-only `StartupPlan` hook executed inside `Runner::build` (`Brick::startup -> Kind::at_start -> StartupPlan` before tick 0); `eng-brick` adds optional `GameData::start_scene` and a thin `LinkedGame::with_startup_plan` passthrough. Neither `eng-core` nor `eng-brick` depends on `eng-scene`. `eng-control` adds `eng-scene` to unify `eng check` (offline structural pass + registry-backed typed pass) and `eng schema` (`project_schema_with_registry`), and guards non-finite `InspectValue::F32` in `codec.rs`. [docs/wiki/kernel.md](../wiki/kernel.md) is not changed.

**Tech Stack:** Rust 2024 (workspace toolchain), `serde`, `serde_json`, `std` (zero new external dependencies; no `bevy_reflect`, no `schemars`), Dylint project lints, Python 3.11+ verification scripts.

**Spec:** [docs/lld/05-scenes.md](../lld/05-scenes.md) (approved by Ben on 2026-12-26 with Q1=A, Q2=A, Q3=A, Q4=A; [D058](../wiki/decisions.md#d058)).

## Global Constraints

- Follow a two-PR stack: **PR 1** (`eng-core`/`eng-brick` additive host-only hooks, `checks/architecture.py` guardrails, and the complete `engine/eng-scene` crate with unit/integration tests) and **PR 2** (`eng-control` non-finite `inspect` guard across CLI/JSON-RPC/MCP, `eng check` + `eng schema` scene integration, `testing-suite` 5-proof acceptance suite, and Step 05 doc closeout). Each PR is green on its own.
- Write the failing test first for every behavior change. Per Ben's standing rule, every behavior, edge case, and QA finding must have a real committed regression test or guardrail (test, architecture check, or lint) in the repo; `checks/mutants.sh` is supplemental only and never replaces committed tests. Run `bash checks/verify.sh` before every commit; never weaken a gate.
- Zero new external dependencies: use `serde`, `serde_json`, and `std` only.
- Workspace lints apply everywhere, including `eng-scene`: `unsafe_code = "forbid"`, `HashMap`/`HashSet`/`RandomState` forbidden (`BTreeMap`/`BTreeSet` only), `unwrap`/`expect`/`panic` denied, and `eng-scene` is **not** exempted from `MARROW_SIMULATION_WALL_CLOCK` or `MARROW_HIDDEN_MEMORY` in `lints/src/lib.rs` ([D047](../wiki/decisions.md#d047), [D053](../wiki/decisions.md#d053)) — atomic temp files must use `OpenOptions::create_new(true)` with `std::process::id()` plus a local sequential attempt counter.
- Do not edit [docs/wiki/kernel.md](../wiki/kernel.md). Keep `StartupPlan` and `InspectValue::Null` strictly host-only (never reachable from `Brick`, `System`, `ReadSystem`, or `Me`), keep `eng-core` and `eng-brick` free of `eng-scene`, and keep `eng-cli` free of direct `eng-scene` imports.
- Never merge or push to `main`. Each PR stops for Ben's written approval.

## Review Focus

1. **Standalone `.prefab.json` vs. instantiated scene validation:** Standalone prefab typed validation must unconditionally defer all root-anchored (`/...`) refs (so `/player` never binds to a same-named local child) and skip `scene.missing_field` (matching partial `#/$defs/<kind>_override` schemas), while checking `"self"` and local unqualified refs for `target_kind` and enforcing effective required fields and dangling fallback refs (`"laeder"`) when instantiated in a scene. Pinned in Task 3 and Task 7.
2. **Flattened slash-ID reload and lexical reference scope:** Direct `.scene.json` `entities` must accept canonical slash-separated logical IDs (`^[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*$`, rejecting `"self"` in any segment) so saved prefab-origin IDs like `"wave-a/scout"` reload cleanly, while unqualified `entity` refs in `overrides` resolve in the authoring file's lexical scope (local instance prefix then direct scene root; never walking intermediate ancestor prefixes). Pinned in Task 3 and Task 4.
3. **Canonical file identity cycle detection and path/symlink containment:** Path normalization must convert `\` to `/`, reject absolute paths, Windows drive/root prefixes, any `..` segment (even `prefabs/../prefabs/a.prefab.json`), and symlink escapes outside canonical project root, while cycle detection keys on `fs::canonicalize` file identity and formats full cycle chains (`a -> b -> c -> a`) using normalized project-relative display paths. Pinned in Task 3.
4. **Atomic two-phase startup and `SceneError` preservation without reverse kernel edges:** `prepare_scene_startup(expanded, &registry)` returns `(eng_core::StartupPlan, SceneStartupHandle)` executed in `Runner::build` (`Brick::startup -> Kind::at_start -> StartupPlan`), drops the unstarted `World` on failure, and `SceneStartupHandle::finish(...)` preserves `StartupLoadError::Scene(SceneError)` across both `RuntimeBuilder::initialize()` and `LinkedGame::initialize()` while passing unrelated `RuntimeError`s through unchanged. Pinned in Task 1 and Task 4.
5. **`InspectValue::Null` wire safety and fail-closed save-time parity:** `tools/eng-control/src/codec.rs` must encode `InspectValue::Null => Value::Null` and reject non-finite `InspectValue::F32` with `EngineError::new(ErrorClass::Runtime, "inspect.non_finite_float", ...)` (JSON-RPC `-32003` + `data.code`, MCP `isError: true` + `structuredContent.code`, CLI exit `1`); `save_scene` must fail closed on despawned handles (`scene.dangling_ref`), `target_kind` mismatch (`scene.type_mismatch`), unregistered kinds (`scene.unknown_kind`), missing/extra/mismatched inspector keys (`scene.missing_field`/`scene.unknown_field`/`scene.type_mismatch`), and non-finite `f32`, normalizing `-0.0` to `0.0`. Pinned in Task 4 and Task 5.

## File Structure

- **PR 1 (Host-only startup/inspect hooks, architecture guardrails, and `engine/eng-scene`):**
  - Modify: `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`, `kernel/eng-core/src/ecs/adapter.rs`, `kernel/eng-core/src/ecs/adapter/entity.rs`, `kernel/eng-core/src/runtime.rs`, `kernel/eng-core/src/lib.rs`, `kernel/eng-core/tests/inspect.rs`, `kernel/eng-brick/src/manifest.rs`, `kernel/eng-brick/src/control.rs`, `kernel/eng-brick/tests/manifests.rs`, `kernel/eng-brick/tests/control.rs`, `tools/eng-control/src/codec.rs`
  - Create: `engine/eng-scene/Cargo.toml`, `engine/eng-scene/src/lib.rs`, `engine/eng-scene/src/error.rs`, `engine/eng-scene/src/registry.rs`, `engine/eng-scene/src/schema.rs`, `engine/eng-scene/src/format.rs`, `engine/eng-scene/src/expand.rs`, `engine/eng-scene/src/spawn.rs`, `engine/eng-scene/src/save.rs`, `engine/eng-scene/tests/registry_schema.rs`, `engine/eng-scene/tests/expand_validate.rs`, `engine/eng-scene/tests/spawn_save.rs`
- **PR 2 (`eng-control`/`eng-cli` integration, non-finite `inspect` guard, `testing-suite` 5-proof acceptance suite, and Step 05 doc closeout):**
  - Modify: `tools/eng-control/Cargo.toml`, `tools/eng-control/src/codec.rs`, `tools/eng-control/src/error.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/src/jsonrpc.rs`, `tools/eng-control/src/mcp.rs`, `tools/eng-control/src/project.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/lib.rs`, `tools/eng-cli/tests/cli.rs`, `testing-suite/scenarios/Cargo.toml`, `docs/lld/05-scenes.md`, `docs/TASKS.md`, `docs/wiki/traceability.md`, `docs/README.md`
  - Create: `tools/eng-control/tests/scene_integration.rs`, `testing-suite/scenarios/tests/scenes.rs`

---

## PR 1: Additive host-only hooks, architecture guardrails, and `engine/eng-scene`

### Task 1: Host-only startup/inspect hooks in `eng-core`/`eng-brick` and `checks/architecture.py` guardrails

**Files:**
- Modify: `checks/architecture.py`, `checks/test_architecture.py`
- Modify: `kernel/eng-core/src/ecs/adapter/entity.rs`, `kernel/eng-core/src/ecs/adapter.rs`, `kernel/eng-core/src/runtime.rs`, `kernel/eng-core/src/lib.rs`, `kernel/eng-core/tests/inspect.rs`
- Modify: `kernel/eng-brick/src/manifest.rs`, `kernel/eng-brick/src/control.rs`, `kernel/eng-brick/tests/manifests.rs`, `kernel/eng-brick/tests/control.rs`
- Modify: `tools/eng-control/src/codec.rs` (temporary `InspectValue::Null => Value::Null` arm so workspace compilation stays green in PR 1; Task 5 adds the non-finite `F32` guard and transport tests in PR 2)

**Interfaces:**
- Produces in `eng-core`:
  - `InspectValue::Null` variant on `eng_core::InspectValue`.
  - Host-only `StartupPlan` (built via `StartupPlan::new(...)`) and `StartupContext` / `EntityResolver` allowing phase-1 `Entity` pre-allocation in deterministic order and phase-2 `spawn_prepared<V: Send + Sync + 'static>(entity: Entity, values: V) -> Result<(), RuntimeError>` attaching `Body<V>` and registering `entity` in `Kind<V>`'s `living` list (returning `Err(RuntimeError)` if `Kind<V>` was not registered on the builder or if the callback fails). ([D079](../wiki/decisions.md#d079) added the kind's name later.)
  - `RuntimeBuilder::with_startup_plan(&mut self, plan: StartupPlan) -> &mut Self` (rejects attaching two startup plans with a deterministic `RuntimeError`, executes in `Runner::build` strictly after `Brick::startup` and `Kind::at_start` before tick 0, and drops the unstarted `World` atomically on error).
- Produces in `eng-brick`:
  - `start_scene: Option<String>` on `GameData` (`#[serde(deny_unknown_fields)]`) and `GameManifest::start_scene(&self) -> Option<&str>`.
  - `LinkedGame::with_startup_plan(&mut self, plan: eng_core::StartupPlan) -> &mut Self` delegating directly to its private `RuntimeBuilder`.
- Produces in `checks/architecture.py`:
  - `ALLOWED_LOCAL["eng-scene"] = {"eng-core"}`
  - `ALLOWED_LOCAL["eng-control"] = {"eng-core", "eng-brick", "eng-scene"}`
  - `ALLOWED_LOCAL["eng-cli"] = {"eng-control", "eng-core", "eng-brick", "eng-scene"}` and `FORBIDDEN_DIRECT["eng-cli"] = {"eng-core", "eng-brick", "eng-scene"}`
  - `ALLOWED_LOCAL["testing-suite"]` adds `"eng-scene"`.

- [ ] **Step 1: Write failing architecture, kernel, and manifest tests**

In `checks/test_architecture.py`, add fixture tests verifying:
- `eng-scene -> eng-core` is accepted; `eng-scene -> bevy_ecs`, `eng-scene -> eng-brick`, `eng-scene -> eng-control`, and `eng-core -> eng-scene` are rejected.
- `eng-control -> eng-scene` and `eng-cli -> eng-control -> eng-scene` are accepted; direct `eng-cli -> eng-scene` is rejected by `FORBIDDEN_DIRECT`.

In `kernel/eng-core/tests/inspect.rs`, add tests verifying:
- `InspectValue::Null` is preserved in `Runtime::inspect()`.
- `RuntimeBuilder::with_startup_plan` allocates handles before construction (supporting mutual `A <-> B` entity references), runs strictly after `Brick::startup` and `Kind::at_start` before tick 0, and drops the unstarted world atomically when phase 2 returns `Err(RuntimeError)`.
- Calling `RuntimeBuilder::with_startup_plan` twice fails `initialize()` with a deterministic `RuntimeError`.
- Calling `spawn_prepared<V>` for a `Kind<V>` not registered on the `RuntimeBuilder` fails `initialize()` with a deterministic `RuntimeError` and drops the unstarted world.
- Compile-fail doctest proving `StartupPlan` / `StartupContext` cannot be accessed from a `Brick`, `System`, `ReadSystem`, or `Me`.

In `kernel/eng-brick/tests/manifests.rs`, add tests verifying:
- `game.toml` with `start_scene = "scenes/arena.scene.json"` parses cleanly and returns `Some("scenes/arena.scene.json")` from `GameManifest::start_scene()`.
- Omitting `start_scene` returns `None`; non-string `start_scene` or unknown fields still fail with `brick.invalid_manifest`.

In `kernel/eng-brick/tests/control.rs`, add tests verifying:
- `LinkedGame::with_startup_plan` spawns prepared entities into the linked runtime before tick 0 (visible via `LinkedRuntime::inspect()`) and aborts `LinkedGame::initialize()` atomically when the plan returns `Err(RuntimeError)`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `python3 -m unittest checks/test_architecture.py && cargo test -p eng-core -p eng-brick`
Expected: FAIL — `eng-scene` rules, `InspectValue::Null`, `StartupPlan`, and `start_scene` do not exist yet.

- [ ] **Step 3: Implement the additive hooks and architecture guardrails**

Update `checks/architecture.py` (update the `FORBIDDEN_DIRECT` hint if needed so it accurately describes routing `eng-cli` through `eng-control`), add `InspectValue::Null` and `StartupPlan` / `RuntimeBuilder::with_startup_plan` inside `eng-core` (keeping all `bevy_ecs` imports strictly inside `kernel/eng-core/src/ecs/adapter/`), and add `start_scene` + `LinkedGame::with_startup_plan` in `eng-brick`. Update `tools/eng-control/src/codec.rs` with a temporary exhaustive `InspectValue::Null => Value::Null` arm so workspace compilation stays green in PR 1 (Task 5 adds the non-finite `F32` guard and full transport tests in PR 2).

- [ ] **Step 4: Run verification**

Run: `bash checks/verify.sh` and `git diff main -- docs/wiki/kernel.md`
Expected: PASS and 0-line diff on `docs/wiki/kernel.md`.

---

### Task 2: Scaffold `engine/eng-scene`, `SceneError`, `TypeRegistry`, and deterministic Draft 2020-12 JSON Schema generation

**Files:**
- Modify: `Cargo.toml` (add `"engine/eng-scene"` to workspace members)
- Create: `engine/eng-scene/Cargo.toml`, `engine/eng-scene/src/lib.rs`, `engine/eng-scene/src/error.rs`, `engine/eng-scene/src/registry.rs`, `engine/eng-scene/src/schema.rs`
- Test: `engine/eng-scene/tests/registry_schema.rs`

**Interfaces:**
- Produces in `eng-scene`:
  - `SceneError { pub code: &'static str, pub message: String, pub file: Option<String>, pub path: Option<String>, pub hint: String }` covering all 11 `scene.*` codes from [LLD 05](../lld/05-scenes.md#diagnostic-codes): `scene.invalid_format`, `scene.unsupported_version`, `scene.prefab_not_found`, `scene.prefab_cycle`, `scene.duplicate_entity`, `scene.unknown_kind`, `scene.unknown_field`, `scene.type_mismatch`, `scene.missing_field`, `scene.dangling_ref`, `scene.invalid_override`.
  - `SceneFieldType::{Bool, I64, U64, F32, String, Entity}`
  - `SceneValue::{Bool(bool), I64(i64), U64(u64), F32(f32), String(String), Entity(String), Null}`
  - `ResolvedValue::{Bool(bool), I64(i64), U64(u64), F32(f32), String(String), Entity(eng_core::Entity), Null}`
  - `FieldSpec { pub name: String, pub field_type: SceneFieldType, pub optional: bool, pub default: Option<SceneValue>, pub target_kind: Option<String> }`
  - `KindSchema` + `TypeRegistry`:
    - `TypeRegistry::new() -> Self`
    - `TypeRegistry::register<V: Send + Sync + 'static>(&mut self, schema: KindSchema, construct: ..., inspect: ...) -> Result<&mut Self, SceneError>` (validates kind name `^[a-z][a-z0-9-]*$`, unique kind name, unique Rust `TypeId`, field name `^[a-z][a-z0-9_]*$`, default type match, finite `F32` default, `SceneValue::Null` default forbidden when `optional == false`, non-null default forbidden on `Entity` fields, `target_kind` allowed only on `Entity` fields — does **not** reject not-yet-registered `target_kind`).
    - `TypeRegistry::validate(&self) -> Result<(), SceneError>` (validates every `target_kind` references a registered kind, supporting self- and mutually-referencing kinds registered in any order).
    - `TypeRegistry::to_json_schema(&self) -> Result<serde_json::Value, SceneError>` (calls `validate()`, emits deterministic Draft 2020-12 `{ "scene": ..., "prefab": ... }` bundle using `BTreeMap` everywhere).

**Key JSON Schema contract details:**
- `$defs` lists every registered kind in sorted kind-name order with both `<kind>` (full `values` object, `additionalProperties: false`, `required` containing every field where `!optional && default.is_none()`) and `<kind>_override` (partial `values` object, `additionalProperties: false`, no `required` array).
- Top-level `scene` schema enforces `additionalProperties: false` on envelopes and dispatches direct `entities[]` by `kind` via `oneOf` (`"kind": { "const": "<name>" }`, `"values": { "$ref": "#/$defs/<name>" }`, adding `"values"` to that branch's `required` whenever `<name>` has at least one required field).
- Top-level `prefab` schema dispatches `entities[]` by `kind` against `#/$defs/<kind>_override` (partial `values`, no required fields) so base prefabs can omit required fields completed by scene overrides.
- `prefabs[].overrides` values accept `anyOf` of `#/$defs/<kind>_override`.
- `entity` fields emit `"type": "string"` (or `["string", "null"]` when `optional`), `"pattern": "^(self|/?[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*)$"`, and `"x-marrow-target-kind": "<target>"` when `target_kind` is set.

- [ ] **Step 1: Write failing `TypeRegistry` and JSON Schema tests**

In `engine/eng-scene/tests/registry_schema.rs`, add tests verifying:
- Self-referencing (`fighter.target -> fighter`) and mutually-referencing (`a -> b`, `b -> a`) kinds register in any order and pass `TypeRegistry::validate()`.
- Unknown `target_kind` fails `TypeRegistry::validate()` and `to_json_schema()` with `scene.unknown_kind`.
- Invalid kind name, duplicate kind name, duplicate Rust `TypeId` across two kind names, invalid field name (e.g. `"Health"` or `"foo-bar"`), mismatched default type, non-finite `F32` default (`NaN` / `±Infinity`), `SceneValue::Null` default on a non-optional field, non-null default on `Entity`, and `target_kind` on non-`Entity` all fail `register()` with deterministic `SceneError` (never panicking).
- `to_json_schema()` returns `{ "scene", "prefab" }` with sorted `$defs` (`<kind>` + `<kind>_override`), `oneOf` kind dispatch on direct scene entities (requiring `"values"` when the kind has required fields), partial `#/$defs/<kind>_override` dispatch on prefab entities, `entity` regex `^(self|/?[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*)$` + `x-marrow-target-kind`, and byte-identical JSON across repeated calls and reversed registration orders.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-scene --test registry_schema`
Expected: FAIL — `eng-scene` crate does not exist yet.

- [ ] **Step 3: Implement `engine/eng-scene` scaffold, `error.rs`, `registry.rs`, and `schema.rs`**

Add `engine/eng-scene` to root `Cargo.toml` (inheriting workspace lints, depending only on `eng-core`, `serde`, `serde_json`), implement `SceneError`, `TypeRegistry`, and `to_json_schema()` using `BTreeMap`/`BTreeSet` only.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-scene --test registry_schema` and `bash checks/verify.sh`
Expected: PASS.

---

### Task 3: Scene/prefab parsing, path/symlink containment, prefab expansion, override precedence, and structural/typed validation

**Files:**
- Create: `engine/eng-scene/src/format.rs`, `engine/eng-scene/src/expand.rs`
- Modify: `engine/eng-scene/src/lib.rs`
- Test: `engine/eng-scene/tests/expand_validate.rs`

**Interfaces:**
- Consumes: `crate::error::SceneError`, `crate::registry::{FieldSpec, KindSchema, SceneFieldType, SceneValue, TypeRegistry}`.
- Produces:
  - `NormalizedPath` / `resolve_project_path(project_root: &Path, raw_rel: &str) -> Result<(PathBuf, String), SceneError>` (converts `\` -> `/`, rejects empty/absolute/Windows drive-or-root prefixes and any `..` segment including `prefabs/../prefabs/a.prefab.json`, collapses `./` and `//`, canonicalizes via `fs::canonicalize`, and verifies resolved path stays within canonical project root).
  - `ExpandedEntity { pub id: String, pub kind: String, pub values: BTreeMap<String, SceneValue>, pub source_file: String }`
  - `ExpandedScene { pub name: Option<String>, pub entities: BTreeMap<String, ExpandedEntity>, pub source_file: String }`
  - `expand_scene_structural(project_root: &Path, scene_rel: &str) -> Result<ExpandedScene, SceneError>`
  - `expand_and_validate_scene(project_root: &Path, scene_rel: &str, registry: &TypeRegistry) -> Result<ExpandedScene, SceneError>`
  - `validate_prefab_structural(project_root: &Path, prefab_rel: &str) -> Result<(), SceneError>`
  - `validate_prefab_typed(project_root: &Path, prefab_rel: &str, registry: &TypeRegistry) -> Result<(), SceneError>`
  - `validate_project_structural(project_root: &Path, start_scene: Option<&str>) -> Result<ProjectCheckSummary, SceneError>`
  - `validate_project(project_root: &Path, start_scene: Option<&str>, registry: &TypeRegistry) -> Result<ProjectCheckSummary, SceneError>`

**Key contract details to enforce:**
- Envelope parsing: UTF-8 check (`scene.invalid_format` on invalid UTF-8), JSON syntax, `schema_version == 1` (`scene.unsupported_version`), `#[serde(deny_unknown_fields)]`.
- Logical ID grammar:
  - Prefab local entity IDs and prefab instance IDs: `^[a-z][a-z0-9-]*$`, rejecting `"self"`.
  - Direct scene entity IDs and expanded IDs: `^[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*$`, rejecting `"self"` in any segment (so saved prefab-origin IDs like `"wave-a/scout"` reload cleanly).
- Depth-first prefab expansion:
  - Active recursion stack `Vec<(PathBuf, String)>` keyed on canonical file identity (`fs::canonicalize`) with normalized project-relative display paths; diamond DAGs succeed, canonical cycles fail immediately with `scene.prefab_cycle` formatting the full chain (`a -> b -> c -> a`, noting symlink target if aliased).
  - Duplicate expanded entity IDs fail with `scene.duplicate_entity` naming both conflicting sources.
  - Override keys must match an entity produced by that prefab instance (`scene.invalid_override`); overrides merge per field in strict order `schema default -> base prefab values -> nested prefab overrides (innermost to outermost) -> top-level scene overrides`.
  - Explicit `null` in `overrides` clears an optional field (even with a non-null default) to `SceneValue::Null`, and fails with `scene.type_mismatch` when `optional == false`.
- Strict JSON value validation: reject decimal notation (`1.0`) for `i64`/`u64`, enforce exact `i64::MIN..=i64::MAX` and `0..=u64::MAX`, reject non-finite/overflowing `f32`.
- Lexical entity reference resolution:
  - `"self"` -> target entity's own expanded ID.
  - Root-anchored `"/<path>"` -> exact expanded ID `<path>` from scene root.
  - Unqualified `"<path>"` -> authoring scope prefix `<author_prefix>/<path>` (if non-empty) then direct scene-root `<path>` fallback; never walks intermediate ancestor prefixes.
- Standalone `.prefab.json` typed validation (`validate_prefab_typed` / `validate_project`):
  - Enforces kind existence, unknown fields, exact field types, and finite `f32`.
  - Skips `scene.missing_field` (enforced only after override merging on instantiated scenes).
  - Unconditionally defers **all** root-anchored (`/...`) refs so `/player` never binds to a same-named local child.
  - Validates `"self"` and unqualified refs matching an entity in the prefab's own expansion against `target_kind` (`scene.type_mismatch`); defers unresolved unqualified fallback refs until scene instantiation.
- Discovery order in `validate_project*`: `start_scene` (if set) plus all `*.scene.json` recursively under `scenes/` and `*.prefab.json` recursively under `prefabs/` sorted lexicographically by normalized project-relative path (deduplicating `start_scene` if already under `scenes/`), applying the unified `fs::canonicalize` project-root containment check to every discovered file and directory entry so symlinks inside `scenes/` or `prefabs/` cannot escape the project root.

- [ ] **Step 1: Write failing parsing, expansion, override, reference, and validation tests**

In `engine/eng-scene/tests/expand_validate.rs`, add committed regression tests covering:
- Multi-instance nested prefab expansion with per-field overrides (`default -> prefab -> nested override -> scene override`), explicit `null` clearing an optional field that has a non-null default, and diamond DAG (same leaf prefab instantiated twice under distinct instance IDs) succeeding.
- Direct `.scene.json` entity with slash-separated ID `"wave-a/scout"` accepted; `"self"` or `"wave-a/self"` rejected with `scene.invalid_format`.
- Lexical scope: override written in scene referencing `"leader"` resolves at scene root even when target prefab has a child `"leader"`; nested prefab at `"room-1/squad-a"` does NOT walk intermediate `"room-1/leader"`; `"self"` in an outer override resolves to the overridden child's expanded ID; `"/player"` resolves at root.
- Standalone `.prefab.json` typed validation:
  - Prefab with local `player` child of a different kind + root-anchored `"/player"` ref is **accepted** (proving `/...` never binds locally).
  - Resolved unqualified internal ref violating `target_kind` fails with `scene.type_mismatch`.
  - Partial base prefab omitting a required field is **accepted** standalone and when completed by a scene override, while an uncompleted scene instance fails with `scene.missing_field`.
  - Instantiated prefab with typo'd unqualified fallback ref (`"laeder"`) fails with `scene.dangling_ref`.
- All failure diagnostics: 3-hop cycle (`a -> b -> c -> a` full chain), in-root symlink alias cycle caught on first revisit, `..` path traversal (`prefabs/../prefabs/a.prefab.json`), absolute path, symlink escape outside project root, invalid UTF-8, `schema_version != 1`, unknown envelope field, duplicate expanded ID, invalid override target, float `1.0` for `i64`/`u64`, out-of-range integer, `f32` overflow to infinity, `null` for non-optional field, unknown kind, unknown field, and `target_kind` mismatch — each asserting exact `code`, normalized `file`, entity/field `path`, and non-empty `hint`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-scene --test expand_validate`
Expected: FAIL — `format` and `expand` modules do not exist yet.

- [ ] **Step 3: Implement `format.rs` and `expand.rs`**

Implement path normalization/containment, strict JSON parsing, depth-first canonical-identity expansion, override merging, lexical reference resolution, and structural + typed project validation.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-scene --test expand_validate` and `bash checks/verify.sh`
Expected: PASS.

---

### Task 4: Two-phase spawning (`prepare_scene_startup` / `SceneStartupHandle`) and deterministic lossless saving

**Files:**
- Create: `engine/eng-scene/src/spawn.rs`, `engine/eng-scene/src/save.rs`
- Modify: `engine/eng-scene/src/lib.rs`
- Test: `engine/eng-scene/tests/spawn_save.rs`

**Interfaces:**
- Consumes: `eng_core::{Entity, EntitySnapshot, InspectValue, Runtime, RuntimeError, StartupPlan}`, `crate::registry::TypeRegistry`, `crate::expand::ExpandedScene`, `crate::error::SceneError`.
- Produces:
  - `LogicalIdMap` (bijective `BTreeMap<String, Entity>` + `BTreeMap<Entity, String>` with `entity(&self, logical_id: &str) -> Option<Entity>` and `logical_id(&self, entity: Entity) -> Option<&str>`).
  - `StartupLoadError::{Scene(SceneError), Runtime(RuntimeError)}`
  - `SceneStartupHandle` + `prepare_scene_startup(expanded: ExpandedScene, registry: &TypeRegistry) -> Result<(eng_core::StartupPlan, SceneStartupHandle), SceneError>`
  - `SceneStartupHandle::finish<R>(self, init_result: Result<R, RuntimeError>) -> Result<(R, LogicalIdMap), StartupLoadError>` (extracts preserved `SceneError` on constructor failure, passes through unrelated `RuntimeError`, returns `(runtime_or_linked_runtime, LogicalIdMap)` on success).
  - `save_scene(snapshots: &[EntitySnapshot], registry: &TypeRegistry, ids: Option<&LogicalIdMap>, name: Option<&str>) -> Result<String, SceneError>`
  - `save_scene_file(path: &Path, snapshots: &[EntitySnapshot], registry: &TypeRegistry, ids: Option<&LogicalIdMap>, name: Option<&str>) -> Result<(), SceneError>` (atomic sibling temp file via `OpenOptions::create_new(true)` using `std::process::id()` + local sequential attempt counter — zero wall-clock or mutable static usage — followed by rename).

**Key save contract details:**
- Preserves original logical IDs from `LogicalIdMap`; assigns dynamically spawned living entities `<kind>-<0001>`, `<kind>-<0002>`, ... in creation order, skipping any ID already taken.
- Rewrites `InspectValue::Entity(target)` to target's logical ID; fails closed with `scene.dangling_ref` if `target` is not in the living snapshot set, and with `scene.type_mismatch` if `FieldSpec::target_kind` does not match the target's `kind`.
- Validates inspector parity: unregistered kind (`scene.unknown_kind`), missing declared field (`scene.missing_field` — catches non-empty kind missing `inspect_with`, while zero-field kinds legitimately save `values: {}`), extra undeclared key (`scene.unknown_field`), mismatched `InspectValue` variant (`scene.type_mismatch`), non-finite `f32` (`scene.type_mismatch`).
- Maps `InspectValue::Null` to JSON `null`, normalizes `-0.0_f32` to `0.0_f32`, sorts `entities` lexicographically by `id`, emits `values` keys in `BTreeMap` order, pretty-printed 2-space UTF-8 JSON with a single trailing `\n` (`prefabs: []`).

- [ ] **Step 1: Write failing spawn and save tests**

In `engine/eng-scene/tests/spawn_save.rs`, add committed regression tests covering:
- Forward and mutual (`A <-> B`) entity references spawned via `prepare_scene_startup` + `RuntimeBuilder::with_startup_plan` + `SceneStartupHandle::finish`, verifying deterministic allocation order and exact `LogicalIdMap`.
- Constructor `SceneError` after phase-1 allocation preserves exact `StartupLoadError::Scene(SceneError)` (`code`, `file`, `path`, `hint`) with zero partial runtime, while an unrelated kernel `RuntimeError` passes through as `StartupLoadError::Runtime(RuntimeError)`.
- `save_scene` round-trip: flattened slash-IDs (`"wave-a/scout"`), dynamic entities (`fighter-0001` skipping taken IDs), explicit `InspectValue::Null` preserved as JSON `null` over non-null default, `-0.0` normalized to `0.0`, zero ephemeral `Entity::to_bits()` integers on disk, byte-identical output on repeated saves, and reload into a fresh `Runtime` matching all logical IDs, scalars, and resolved links.
- Fail-closed save diagnostics: despawned `Entity` handle (`scene.dangling_ref`), living target with wrong `target_kind` (`scene.type_mismatch`), unregistered kind (`scene.unknown_kind`), non-empty kind missing `inspect_with` (`scene.missing_field`), zero-field kind allowed (`values: {}`), extra undeclared key (`scene.unknown_field`), wrong `InspectValue` variant (`scene.type_mismatch`), and non-finite `f32` (`scene.type_mismatch`).
- Atomic `save_scene_file` leaves pre-existing file untouched on failure and writes clean LF JSON on success (and passes `cargo dylint --all`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-scene --test spawn_save`
Expected: FAIL — `spawn` and `save` modules do not exist yet.

- [ ] **Step 3: Implement `spawn.rs` and `save.rs`**

Implement `prepare_scene_startup`, `SceneStartupHandle`, `LogicalIdMap`, `save_scene`, and `save_scene_file`.

- [ ] **Step 4: Run PR 1 full verification and supplemental mutation check**

Run: `bash checks/verify.sh`, `bash checks/mutants.sh` (supplemental mutation check on changed `eng-core`/`eng-brick` code; never a substitute for the committed tests and guardrails in Tasks 1–4), and `git diff main -- docs/wiki/kernel.md`
Expected: PASS with zero missed mutants on changed kernel/brick code and 0-line diff on `docs/wiki/kernel.md`. PR 1 is ready for review.

---

## PR 2: `eng-control` / `eng-cli` integration, non-finite `inspect` guard, acceptance proofs, and Step 05 doc closeout

### Task 5: Guard `InspectValue::Null` and non-finite `InspectValue::F32` across `eng-control` transports

**Files:**
- Modify: `tools/eng-control/src/codec.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/src/jsonrpc.rs`, `tools/eng-control/src/mcp.rs`
- Test: `tools/eng-control/tests/scene_integration.rs`

**Interfaces:**
- Produces:
  - `codec::encode_inspect_value(entity: Entity, field: &str, value: &InspectValue) -> Result<serde_json::Value, EngineError>` mapping `InspectValue::Null => Ok(Value::Null)` and rejecting non-finite `InspectValue::F32` (`NaN` / `±Infinity`) with `EngineError::new(ErrorClass::Runtime, "inspect.non_finite_float", ..., ...)` naming the entity ID and field key.
  - Propagates `inspect.non_finite_float` across live `SessionHandle::dispatch("inspect", ...)`, JSON-RPC (`error.code == -32003`, `error.data.code == "inspect.non_finite_float"`), MCP (`isError: true`, `structuredContent.code == "inspect.non_finite_float"`), and CLI (`exit 1`).

- [ ] **Step 1: Write failing live `inspect` transport tests**

In `tools/eng-control/tests/scene_integration.rs`, add tests verifying:
- An entity whose `inspect_with` returns `InspectValue::Null` encodes as JSON `null` across `SessionHandle`, JSON-RPC, and MCP.
- An entity whose `inspect_with` returns `InspectValue::F32(f32::NAN)` or `InspectValue::F32(f32::INFINITY)` fails live `inspect` with:
  - JSON-RPC error code `-32003` and `data.code == "inspect.non_finite_float"` (naming entity ID and field key).
  - MCP response `isError == true` and `structuredContent.code == "inspect.non_finite_float"`.
  - CLI exit code mapping `ErrorClass::Runtime` -> `1`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test scene_integration`
Expected: FAIL — `encode_inspect_value` currently returns `Value` and encodes `NaN` as JSON `null`.

- [ ] **Step 3: Implement fallible `encode_inspect_value` and propagate errors in `session.rs`**

Update `tools/eng-control/src/codec.rs` and `tools/eng-control/src/session.rs` using `EngineError::new(ErrorClass::Runtime, "inspect.non_finite_float", ...)` (verifying JSON-RPC `-32003` and MCP `isError: true` + `structuredContent` mapping in `jsonrpc.rs` / `mcp.rs`).

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-control`
Expected: PASS.

---

### Task 6: Wire `eng-scene` into `eng-control` (`eng check` and `eng schema`)

**Files:**
- Modify: `tools/eng-control/Cargo.toml`, `tools/eng-control/src/error.rs`, `tools/eng-control/src/project.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/lib.rs`
- Test: `tools/eng-control/tests/scene_integration.rs`, `tools/eng-cli/tests/cli.rs`

**Interfaces:**
- Consumes: `eng_scene::{SceneError, TypeRegistry, validate_project, validate_project_structural}`.
- Produces:
  - `From<SceneError> for EngineError` mapping all 11 `scene.*` codes to `ErrorClass::Project` (CLI exit `1`, JSON-RPC `-32002`), setting `ErrorDetail.file` to the normalized project-relative `file`, formatting `SceneError.path` (entity/field path) into `EngineError.message` (preserving existing `ErrorDetail` shape without adding fields), and preserving `code` and `hint`.
  - `project::check_project(root: &Path) -> Result<Value, EngineError>` runs `eng-brick` manifest/resolve checks **plus** `eng_scene::validate_project_structural(root, game.start_scene())` when `start_scene` is set or `scenes/`/`prefabs/` contain files (existing projects with no scenes/prefabs continue passing unchanged).
  - `project::check_project_with_registry(root: &Path, registry: &TypeRegistry) -> Result<Value, EngineError>` runs `eng-brick` checks **plus** `eng_scene::validate_project(root, game.start_scene(), registry)`.
  - `schema::project_schema_with_registry(root: &Path, registry: Option<&TypeRegistry>) -> Result<Value, EngineError>` returns the standard `describe("project", ...)` payload plus `"scene_schema": registry.to_json_schema()?` when `Some(registry)` is supplied (omitted when `None`, keeping stock `eng schema` backward compatible).
  - Re-exported cleanly from `tools/eng-control/src/lib.rs`. `eng-cli` gains zero direct `eng-scene` dependencies.

- [ ] **Step 1: Write failing `eng-control` and `eng-cli` scene check/schema tests**

In `tools/eng-control/tests/scene_integration.rs` and `tools/eng-cli/tests/cli.rs`, add tests verifying:
- Offline `eng check` CLI (structural pass) catches malformed JSON, `schema_version != 1`, unknown envelope fields, missing prefab, 3-hop prefab cycle with full chain, duplicate expanded ID, invalid override target, invalid UTF-8, and `..`/symlink escape with exit `1` and structured JSON-line `scene.*` diagnostic (`code`, normalized `file`, entity/field path, `hint`).
- Offline `eng check` CLI **accepts** registry-only failures (unknown kind, unknown field, wrong scalar type, missing required field, dangling `entity` ref), whereas `check_project_with_registry(&root, &registry)` **rejects** each of them with the exact `scene.*` code, normalized `file`, entity/field path, and `hint`.
- `project_schema_with_registry(&root, Some(&registry))` embeds the exact byte-identical `TypeRegistry::to_json_schema()` bundle, while `project_schema_with_registry(&root, None)` omits it and matches stock `eng schema --target project`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test scene_integration && cargo test -p eng-cli --test cli`
Expected: FAIL — `eng-scene` is not wired into `eng-control` yet.

- [ ] **Step 3: Implement `eng-scene` integration in `eng-control`**

Add `eng-scene` to `tools/eng-control/Cargo.toml`, add `From<SceneError> for EngineError` in `error.rs`, wire structural/typed checks in `project.rs`, and add `project_schema_with_registry` in `schema.rs`.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-control -p eng-cli` and `bash checks/verify.sh`
Expected: PASS (including `checks/architecture.py` verifying `eng-cli` has no direct `eng-scene` edge).

---

### Task 7: End-to-end `testing-suite` 5-proof acceptance suite and Step 05 doc closeout

**Files:**
- Modify: `testing-suite/scenarios/Cargo.toml` (add `eng-scene`)
- Create: `testing-suite/scenarios/tests/scenes.rs`
- Modify: `docs/lld/05-scenes.md`, `docs/TASKS.md`, `docs/wiki/traceability.md`, `docs/README.md`

**Interfaces:**
- Proves all 5 runnable exit checks in [LLD 05](../lld/05-scenes.md#verification-and-runnable-exit-checks) end-to-end against neutral engine fixtures (no sample gameplay mechanics):
  1. **Prefab overrides and lossless round-trip proof:** two instances of a multi-entity nested prefab with distinct overrides, explicit `null` clearing an optional defaulted field, forward & mutual entity references, save to flattened `.scene.json` with slash-separated IDs (`"wave-a/scout"`, no `Entity::to_bits()`), reload into a fresh `Runtime`, assert identical logical IDs, scalar values, and resolved links.
  2. **Adversarial failure and `eng check` diagnostic proof:** structural CLI pass vs. typed `check_project_with_registry` pass across all broken fixtures (including `"laeder"` typo in instantiated prefab, 3-hop + symlink-alias cycles, standalone prefab `/player` shadowing test + resolved internal `target_kind` failure, partial base prefab standalone/override-completed/uncompleted-instance tests, float-for-`i64`, non-finite `f32`, load/save `target_kind` and `missing_field`, duplicate ID, invalid override, invalid UTF-8, `..`/symlink escape) plus live `inspect` JSON-RPC `-32003` / MCP `isError: true` non-finite float assertions.
  3. **Atomic spawn cleanup, `SceneError` preservation, and `LinkedGame` proof:** constructor `SceneError` after allocation on both `RuntimeBuilder::initialize()` and `LinkedGame::initialize()` returns `StartupLoadError::Scene(SceneError)` with zero partial world state; unrelated kernel errors pass through as `StartupLoadError::Runtime(RuntimeError)`; valid startup preserves `Brick::startup -> at_start -> scene` order.
  4. **Schema parity and cross-OS determinism proof:** `TypeRegistry::to_json_schema()` matches `eng_control::project_schema_with_registry(&root, Some(&registry))` byte-for-byte across repeated calls/directories, and repeated saves produce byte-identical UTF-8 LF JSON with `-0.0 -> 0.0` normalization.
  5. **Architecture and manifest guardrail proof:** confirmed via `checks/test_architecture.py` and `eng-brick` `start_scene` tests in `bash checks/verify.sh`.

- [ ] **Step 1: Write `testing-suite/scenarios/tests/scenes.rs`**

Implement the 5 end-to-end proofs using neutral fixtures and `LinkedGame` + `RuntimeBuilder` + `eng_control` + `eng-cli`.

- [ ] **Step 2: Run full verification**

Run: `bash checks/verify.sh`
Expected: PASS across all workspace tests, lints, architecture checks, and `scenes` proofs.

- [ ] **Step 3: Update Step 05 docs**

Mark Step 05 checkboxes complete in `docs/TASKS.md`, update `docs/lld/05-scenes.md` status, `docs/README.md`, and `docs/wiki/traceability.md` closeout entry, and verify `git diff main -- docs/wiki/kernel.md` is empty.

- [ ] **Step 4: Final verification**

Run: `bash checks/verify.sh`
Expected: PASS. PR 2 is ready for Ben's review (do not merge).
