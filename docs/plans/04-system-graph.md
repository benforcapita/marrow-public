# System Graph Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task in the main session, with one fresh reviewer at the end ([D046](../wiki/decisions.md#d046)). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the read-only, deterministic `eng graph` system graph (`graph.json`, self-contained read-only `graph.html`, and `graph.mmd`) in `eng-control` across CLI, JSON-RPC (`eng serve`), and MCP (`eng_graph`), add brick `status` metadata and `brick.not_implemented` resolve guard in `eng-brick`, and add the seven planned MVP brick manifests at `bricks/<name>/brick.toml`.

**Architecture:** `eng-brick` gains an optional hyphenated `status` field (`planned`, `lld-written`, `in-progress`, `implemented`, defaulting to `implemented`) on `BrickData`/`BrickManifest` and rejects selected `planned`/`lld-written` bricks in `resolve()` with `brick.not_implemented` whenever the manifest is visible. `eng-control` owns the canonical sorted `GraphModel`, pure-`std` SHA-256 manifest hashing, `test-results.json` staleness evaluation, HTML/Mermaid renderers, and both offline and live `graph` dispatch. `eng-cli`, JSON-RPC `eng serve`, and MCP (`eng serve --mcp`) remain thin adapters over `eng-control`. `eng-core` and [docs/wiki/kernel.md](../wiki/kernel.md) are not changed.

**Tech Stack:** Rust 2024 (workspace toolchain), `serde`, `serde_json`, `std` (zero new external dependencies), Dylint project lints, Python 3.11+ verification scripts.

**Spec:** [docs/lld/04-system-graph.md](../lld/04-system-graph.md) (approved by Ben on 2026-12-25 with Q1=A, Q2=A, Q3=A; [D057](../wiki/decisions.md#d057)).

## Global Constraints

- Follow a two-PR stack: **PR 1** (`eng-brick` `status` + resolve guard, seven planned MVP manifests, canonical `GraphModel`, SHA-256 + `test-results.json` loader, HTML/Mermaid renderers) and **PR 2** (`graph` command registration in `eng-control`, live session + JSON-RPC + MCP + CLI adapters, cross-adapter and linked-fixture parity suite, step 04 doc closeout). Each PR is green on its own.
- Write the failing test first for every behavior change. Every behavior and every QA finding must have a real regression test or guardrail (test, architecture check, or lint) committed in the repo; mutation runs (`checks/mutants.sh`) are supplemental and never count as the sole test. Run `bash checks/verify.sh` before every commit; never weaken a gate.
- Zero new external dependencies: use pure `std` for SHA-256 and HTML/Mermaid escaping, and existing workspace crates (`serde`, `serde_json`, `eng-brick`).
- Workspace lints apply everywhere: `unsafe_code = "forbid"`, `HashMap`/`HashSet`/`RandomState` forbidden (`BTreeMap`/`BTreeSet` only), `unwrap`/`expect`/`panic` denied, `marrow_handwritten_event` enforced ([D047](../wiki/decisions.md#d047), [D053](../wiki/decisions.md#d053)).
- Do not edit `eng-core` or `docs/wiki/kernel.md`. Never emit `brick -> entity`, `brick -> brick`, or `brick -> control` edges ([D036](../wiki/decisions.md#d036), [D041](../wiki/decisions.md#d041), [D043](../wiki/decisions.md#d043)).
- Never merge or push to `main`. Each PR stops for Ben's written approval.

## Review Focus

1. **Version-qualified node IDs and duplicate-manifest rejection:** `event:<brick>@<version>/<name>` and `control:<brick>@<version>/<name>` must never collide when two versions of one brick sit under `bricks/`, while duplicate `(name, version)` manifests must fail with `brick.invalid_manifest` even with no `game.toml`. Pinned in Task 3.
2. **Broken-project rendering without dangling edges:** When `game.toml` is valid TOML but `resolve()` fails (missing selected brick, `brick.competing_providers`, `brick.not_implemented`, `schedule.*`), `eng graph` must record the error in `diagnostics` with `schedule: []`, omit unresolved `selects` edges and ambiguous `selected_provider?`, and still render valid JSON/HTML/Mermaid. Pinned in Task 3 and Task 4.
3. **Parsed `Version` matching and mutually exclusive stale rules:** `test-results.json` must parse `version` through `eng-brick`'s `Version`, reject duplicate `(brick, Version)` (including `"01.0.0"` vs `"1.0.0"`) with `graph.invalid_test_results`, and distinguish exact-version `manifest_sha256` mismatch from no-exact-version highest-`Version` fallback. Pinned in Task 3 and Task 8.
4. **Live `session.binding` and runtime-only honesty:** Live `graph` must never fabricate versioned `control:*` nodes from `ControlDescriptor` (keep live descriptors in `session.controls`), must set `session.binding` to `"runtime_only"` or `"unverified"` (plus `session.project_mismatch` diagnostic when static project controls contradict live `session.controls`), must reject `out` in RPC params, and must resolve `--connect --out` locally on the CLI client. Pinned in Task 6 and Task 7.
5. **Cross-directory byte-identity and strict HTML/Mermaid escaping:** Pass normalized relative POSIX path labels (`game.toml`, `bricks/<dir>/brick.toml`) into `eng-brick`'s parser and resolver so neither fields nor diagnostic messages embed host paths; escape `<script>`, `</script>`, `&`, `"`, `'` in `graph.html` and special tokens in `graph.mmd`. Pinned in Task 3, Task 4, and Task 8.

## File Structure

- **PR 1 (Status metadata, planned manifests, `GraphModel`, and renderers):**
  - Modify: `kernel/eng-brick/src/manifest.rs`, `kernel/eng-brick/src/resolve.rs`, `kernel/eng-brick/src/lib.rs`, `kernel/eng-brick/tests/manifests.rs`, `kernel/eng-brick/tests/resolve.rs`, `tools/eng-control/src/lib.rs`
  - Create: `bricks/render-retro/brick.toml`, `bricks/input/brick.toml`, `bricks/audio/brick.toml`, `bricks/collision/brick.toml`, `bricks/hud/brick.toml`, `bricks/tween/brick.toml`, `bricks/debug/brick.toml`, `tools/eng-control/src/sha256.rs`, `tools/eng-control/src/graph.rs`, `tools/eng-control/src/graph_render.rs`, `tools/eng-control/tests/graph_model.rs`
- **PR 2 (`graph` command across CLI/JSON-RPC/MCP, live parity, and doc closeout):**
  - Modify: `tools/eng-control/src/schema.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/src/jsonrpc.rs`, `tools/eng-control/src/mcp.rs`, `tools/eng-cli/src/lib.rs`, `tools/eng-cli/tests/cli.rs`, `docs/lld/04-system-graph.md`, `docs/TASKS.md`, `docs/wiki/traceability.md`
  - Create: `testing-suite/scenarios/tests/graph_parity.rs` (plus unit/integration tests in `tools/eng-control/tests/graph_model.rs` and `tools/eng-cli/tests/cli.rs`)

---

## PR 1: Brick `status`, planned MVP manifests, `GraphModel`, and renderers

### Task 1: Add `BrickStatus` and `resolve()` maturity guard in `eng-brick`

**Files:**
- Modify: `kernel/eng-brick/src/manifest.rs`, `kernel/eng-brick/src/resolve.rs`, `kernel/eng-brick/src/lib.rs`
- Test: `kernel/eng-brick/tests/manifests.rs`, `kernel/eng-brick/tests/resolve.rs`

**Interfaces:**
- Produces:
  - `eng_brick::BrickStatus::{Planned, LldWritten, InProgress, Implemented}` (`#[serde(rename_all = "kebab-case")]`, `Default` = `Implemented`, `as_str(&self) -> &'static str`)
  - `BrickManifest::status(&self) -> BrickStatus`
  - `eng_brick::resolve()` returns `ManifestError` with code `"brick.not_implemented"` when a selected brick present in `available` has status `Planned` or `LldWritten`.

- [ ] **Step 1: Write failing manifest and resolve tests**

In `kernel/eng-brick/tests/manifests.rs`, add tests verifying:
- Omitted `status` defaults to `BrickStatus::Implemented`.
- Valid hyphenated values `"planned"`, `"lld-written"`, `"in-progress"`, and `"implemented"` parse cleanly.
- Invalid spellings (e.g. `"lld_written"`, `"in_progress"`, `"wip"`) fail with `brick.invalid_manifest` and source location.

In `kernel/eng-brick/tests/resolve.rs`, add tests verifying:
- Selecting a `planned` or `lld-written` brick in `game.toml` fails `resolve()` with `brick.not_implemented` and an actionable hint.
- Selecting an `in-progress` or `implemented` brick succeeds.
- Unselected `planned` bricks in `available` are ignored by `resolve()`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-brick`
Expected: FAIL — `BrickStatus` and `brick.not_implemented` do not exist yet.

- [ ] **Step 3: Implement `BrickStatus` and the `resolve()` guard**

Add `BrickStatus` to `kernel/eng-brick/src/manifest.rs`, re-export it from `kernel/eng-brick/src/lib.rs`, add `#[serde(default)] status: BrickStatus` to private `BrickData` (keeping `deny_unknown_fields`), expose `BrickManifest::status(&self) -> BrickStatus`, and check `brick.status()` in `select()` inside `kernel/eng-brick/src/resolve.rs` after finding the unique matching `(name, version)` brick.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-brick` and `bash checks/verify.sh`
Expected: PASS.

---

### Task 2: Add the seven planned MVP brick manifests at `bricks/<name>/brick.toml`

**Files:**
- Create: `bricks/render-retro/brick.toml`, `bricks/input/brick.toml`, `bricks/audio/brick.toml`, `bricks/collision/brick.toml`, `bricks/hud/brick.toml`, `bricks/tween/brick.toml`, `bricks/debug/brick.toml`
- Test: `tools/eng-control/tests/graph_model.rs` (repo-root planned manifest test)

**Interfaces:**
- Produces seven valid `brick.toml` manifests (no `Cargo.toml`, no placeholder Rust crates, no `Cargo.toml` workspace member changes), each with `status = "planned"`, `version = "0.1.0"`, declared capability (`renderer`, `input`, `audio`, `collision`, `hud`, `tween`, `debug`), recommended slot, and initial event/control contracts per [LLD 04](../lld/04-system-graph.md#seven-planned-mvp-brick-manifests).

- [ ] **Step 1: Write failing test loading all seven repo-root planned manifests**

In `tools/eng-control/tests/graph_model.rs`, write a test that scans `<repo-root>/bricks/*/brick.toml`, parses each via `eng_brick::BrickManifest::parse`, and asserts all seven expected names (`audio`, `collision`, `debug`, `hud`, `input`, `render-retro`, `tween`) exist with `BrickStatus::Planned` and valid capability/event/control declarations.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p eng-control --test graph_model`
Expected: FAIL — `bricks/` does not exist yet.

- [ ] **Step 3: Author the seven `bricks/<name>/brick.toml` manifests**

Create each manifest with `status = "planned"`, `version = "0.1.0"`, its capability, its declared events/controls (all controls matching local declared events with valid `FieldType`s, no settings, no cross-brick references), and its recommended phase/slot.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-control --test graph_model` and `bash checks/verify.sh`
Expected: PASS (including `checks/architecture.py` confirming zero placeholder crates).

---

### Task 3: Pure-`std` SHA-256, `test-results.json` loader, and canonical `GraphModel` builder

**Files:**
- Create: `tools/eng-control/src/sha256.rs`, `tools/eng-control/src/graph.rs`
- Modify: `tools/eng-control/src/lib.rs`
- Test: `tools/eng-control/tests/graph_model.rs`

**Interfaces:**
- Consumes: `eng_brick::{BrickManifest, BrickStatus, GameManifest, Version, resolve}`, `eng_brick::ControlDescriptor`, `crate::error::EngineError`.
- Produces:
  - `sha256::hex_digest(bytes: &[u8]) -> String` (lowercase 64-char hex, FIPS 180-4)
  - `graph::GraphModel`, `graph::GraphNode`, `graph::GraphEdge`, `graph::ScheduleEntry`, `graph::GraphDiagnostic`, `graph::LiveSessionInfo`, `graph::LiveSnapshot`
  - `graph::build_graph(project_root: &Path, test_results_path: Option<&Path>, live: Option<&LiveSnapshot>) -> Result<GraphModel, EngineError>`

**Key contract details to implement:**
- Fixed `module:*` architecture role nodes (`module:eng-core`, `module:eng-brick`, `module:eng-control`, `module:eng-cli`, plus `module:game` when `game.toml` is present).
- Version-qualified IDs: `brick:<n>@<v>`, `capability:<c>`, `entity:<k>`, `control:<n>@<v>/<c>` (with unversioned `address: "<n>/<c>"` field), `event:<n>@<v>/<e>`.
- Reject duplicate `(name, version)` brick manifests under `bricks/` with `brick.invalid_manifest` even when no `game.toml` is present.
- Pass normalized relative POSIX path labels (`game.toml`, `bricks/<dir>/brick.toml`) into `BrickManifest::parse` and `GameManifest::parse`, and serialize `project_root` as `"."`.
- Closed edge `source` values (`"brick_manifest"`, `"game_manifest"`, `"runtime"`). Never emit `brick -> entity`, `brick -> brick`, or `brick -> control` edges; unknown control callers serialize as `"unknown"`.
- Schedule rows carry `{ slot, brick, system, after, after_bricks, sources }` where `sources` is a deterministic sorted subset of `["brick_manifest", "game_manifest", "kernel_tie_break"]`.
- When `game.toml` is valid TOML but `resolve()` fails, record the error in `diagnostics`, set `schedule: []`, and omit unresolved `selects` edges and ambiguous `selected_provider?` fields.
- `test-results.json` (`schema_version: 1`) parses `version` via `eng_brick::Version`, rejects duplicate `(brick, Version)` entries with `graph.invalid_test_results` (`Usage`), validates lowercase 64-char hex `manifest_sha256`, and evaluates exact-version match (`passing`/`failing` vs `stale` with `last_test_status`), no-exact-version fallback (`stale` with `last_test_status` from highest parsed `Version`), or `missing`.
- Live mode attaches `session: { state, tick, binding, controls }` (`"runtime_only"` if no static project files, `"unverified"` if static files exist, plus `session.project_mismatch` diagnostic if live `session.controls` addresses contradict selected project controls) and live `entity:<kind>` nodes without fabricating `control:*` nodes.
- All collections use `BTreeMap`/`BTreeSet` and canonical sort keys matching [LLD 04](../lld/04-system-graph.md#deterministic-outputs): `(kind_rank, id)` for `nodes` (`module < capability < brick < entity < control < event`), `(from, kind, to, source, system)` for `edges`, and `(code, file, line, message)` for `diagnostics`.

- [ ] **Step 1: Write failing unit and integration tests**

In `tools/eng-control/src/sha256.rs` (`#[cfg(test)]`), add FIPS 180-4 test vectors (`""`, `"abc"`, multi-block message).
In `tools/eng-control/tests/graph_model.rs`, add tests covering:
- Multi-version brick coexistence (same brick name at `0.1.0` and `0.2.0` -> distinct version-qualified `event:` and `control:` IDs).
- Duplicate `(name, version)` rejection with `brick.invalid_manifest` without `game.toml`.
- Five-case `test-results.json` matrix (`passing`, `failing`, `stale` exact-version SHA mismatch, `stale` highest-parsed-`Version` fallback, `missing`) plus duplicate `(brick, Version)` (`"01.0.0"` vs `"1.0.0"`) rejection with `graph.invalid_test_results`.
- Schedule row `after`, `after_bricks`, and `sources` accuracy when `game.toml` overrides ordering.
- Broken-project rendering (missing selected brick, competing providers, `brick.not_implemented`) recording diagnostics with `schedule: []` and zero dangling `selects` edges or ambiguous `selected_provider`.
- Structural invariant assertion: zero `brick -> entity`, `brick -> brick`, or `brick -> control` edges.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control`
Expected: FAIL — `sha256` and `graph` modules do not exist yet.

- [ ] **Step 3: Implement `sha256.rs` and `graph.rs`**

Implement the pure-`std` SHA-256 helper and canonical `GraphModel` builder following every constraint above.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-control` and `bash checks/verify.sh`
Expected: PASS.

---

### Task 4: Deterministic JSON, read-only HTML, and Mermaid renderers + file writer

**Files:**
- Create: `tools/eng-control/src/graph_render.rs`
- Modify: `tools/eng-control/src/lib.rs`
- Test: `tools/eng-control/tests/graph_model.rs`

**Interfaces:**
- Produces:
  - `graph_render::render_json(model: &GraphModel) -> Result<String, EngineError>`
  - `graph_render::render_html(model: &GraphModel) -> String`
  - `graph_render::render_mermaid(model: &GraphModel) -> String`
  - `graph_render::write_graph_files(model: &GraphModel, out_dir: &Path) -> Result<GraphWriteSummary, EngineError>` (writes `graph.json`, `graph.html`, `graph.mmd` and returns `{ out, files, node_count, edge_count }`).

- [ ] **Step 1: Write failing renderer and determinism tests**

In `tools/eng-control/tests/graph_model.rs`, add tests verifying:
- `render_html` is self-contained (zero `http://`/`https://` external links, zero mutation controls/forms), escapes `<script>`, `</script>`, `&`, `"`, `'` in summaries/diagnostics/labels, and distinguishes `status` and `test_status` (`passing`, `failing`, `stale`, `missing`).
- `render_mermaid` emits valid `flowchart LR` with escaped labels, distinct classes for `status` and `test_status`, and all edge kinds with provenance.
- `write_graph_files` produces byte-identical `graph.json`, `graph.html`, and `graph.mmd` across shuffled directory copy orders and different working directories given identical input bytes.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test graph_model`
Expected: FAIL — `graph_render` does not exist yet.

- [ ] **Step 3: Implement `graph_render.rs`**

Implement deterministic pretty JSON serialization, self-contained escaped read-only HTML generation, escaped Mermaid generation, and atomic/clean directory creation + file writing in `write_graph_files`.

- [ ] **Step 4: Run PR 1 full verification and supplemental mutation check**

Run: `bash checks/verify.sh`, `bash checks/mutants.sh` (supplemental mutation check covering the `eng-brick` changes from Task 1; never a substitute for the committed regression tests and guardrails in Tasks 1–4), and `git diff main -- docs/wiki/kernel.md`
Expected: PASS with every PR 1 behavior covered by committed tests/guardrails, zero missed mutants on changed `eng-brick` code, and 0-line diff on `docs/wiki/kernel.md`. PR 1 is ready for review.

---

## PR 2: Canonical `graph` command across CLI, JSON-RPC, and MCP + parity & closeout

### Task 5: Register `graph` in `eng-control` schema and offline dispatch

**Files:**
- Modify: `tools/eng-control/src/schema.rs`, `tools/eng-control/src/dispatch.rs`
- Test: `testing-suite/scenarios/tests/graph_parity.rs` and `tools/eng-control/tests/graph_model.rs`

**Interfaces:**
- Adds `"graph"` to `COMMANDS` (`scope: "hybrid"`, `valid_states: ALL_STATES` = `["offline", "paused", "running", "failed"]`, `effect: "read"`).
- Adds input schema `{ path?: string, test_results?: string }` (`additionalProperties: false`).
- Rejects unknown params (including `out`) with `graph.invalid_args` (`Usage`, CLI exit `2`, JSON-RPC `-32602`).
- Wires `dispatch_offline("graph", params)` to `graph::build_graph(..., None)`.

- [ ] **Step 1: Write failing schema and offline dispatch tests**

In `testing-suite/scenarios/tests/graph_parity.rs`, add tests verifying `schema` lists `"graph"` with `ALL_STATES` and `effect == "read"`, offline `dispatch_offline("graph", ...)` returns the canonical `GraphModel` JSON, and passing `{"out": "/tmp/x"}` or non-string `path` fails with `graph.invalid_args`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control --test graph`
Expected: FAIL — `graph` is not registered yet.

- [ ] **Step 3: Implement schema registration and offline dispatch**

Update `tools/eng-control/src/schema.rs` and `tools/eng-control/src/dispatch.rs`.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-control`
Expected: PASS.

---

### Task 6: Live `graph` dispatch in `SessionHandle`, JSON-RPC, and MCP (`eng_graph`)

**Files:**
- Modify: `tools/eng-control/src/session.rs`, `tools/eng-control/src/jsonrpc.rs`, `tools/eng-control/src/mcp.rs`
- Test: `testing-suite/scenarios/tests/graph_parity.rs`, `tools/eng-control/tests/jsonrpc.rs`, `tools/eng-control/tests/mcp.rs`

**Interfaces:**
- `SessionHandle::dispatch("graph", params)` works in `Paused`, `Running`, and `Failed` states:
  - Captures live snapshot `{ state, tick, entity_kinds: LinkedRuntime::entity_kinds(), controls: ControlBus::describe() }`.
  - Resolves relative `path` / `test_results` against the server's working directory.
  - Rejects `out` and unknown params with `graph.invalid_args` (`-32602`).
  - Returns canonical `GraphModel` JSON with `mode: "live"` and `session: { state, tick, binding, controls }`.
- JSON-RPC `method: "graph"` and MCP tool `eng_graph` expose the exact same command and error mapping automatically through `eng-control` schema + dispatch.

- [ ] **Step 1: Write failing live session, JSON-RPC, and MCP tests**

Add tests verifying:
- Live `graph` succeeds in `Paused`, `Running`, and `Failed` states (reporting `session.state == "failed"` on a failing-system fixture).
- Runtime-only live `graph` (no `game.toml`, no `bricks/`) sets `session.binding == "runtime_only"`, lists live `ControlDescriptor`s under `session.controls`, and emits no fabricated `control:*` nodes.
- Live `graph` with static project files sets `session.binding == "unverified"` and emits `session.project_mismatch` diagnostic when live controls contradict selected project controls.
- Passing `out` in live JSON-RPC or MCP `eng_graph` returns `graph.invalid_args` (`-32602` / MCP `isError: true`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-control`
Expected: FAIL — live `graph` dispatch is not wired yet.

- [ ] **Step 3: Implement live `graph` dispatch in `session.rs` and verify JSON-RPC/MCP wiring**

Update `tools/eng-control/src/session.rs` (and ensure `mcp.rs` includes `"graph"` in live tool listing).

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-control`
Expected: PASS.

---

### Task 7: Wire `eng graph` CLI subcommand (offline, `--json`, `--out`, `--connect`)

**Files:**
- Modify: `tools/eng-cli/src/lib.rs`
- Test: `tools/eng-cli/tests/cli.rs`

**Interfaces:**
- `eng graph [--path DIR] [--test-results FILE] [--out DIR] [--json] [--connect HOST:PORT]`:
  - Offline default (no `--json`, no `--connect`): calls `eng_control::graph::build_graph`, writes `graph.json`, `graph.html`, `graph.mmd` to `--out DIR` (default `<path>/.marrow/graph`), prints summary JSON `{ out, files, node_count, edge_count }` to stdout.
  - `--json` (or `--connect` without `--out`): prints `GraphModel` JSON directly to stdout without writing files.
  - `--json --out`: rejected with `graph.invalid_args` (stderr JSON, empty stdout, exit `2`).
  - `--connect HOST:PORT --out DIR`: fetches `GraphModel` over JSON-RPC `graph` and renders/writes `graph.json`, `graph.html`, `graph.mmd` locally relative to the CLI client's working directory (never sends `out` to the server).
  - Missing flag values (`--path`, `--test-results`, `--out`, `--connect`) emit `graph.invalid_args` (exit `2`).

- [ ] **Step 1: Write failing CLI tests**

In `tools/eng-cli/tests/cli.rs`, add tests covering:
- Default offline `eng graph --path <dir>` writes all three files under `<dir>/.marrow/graph` and prints summary JSON.
- `eng graph --path <dir> --json` prints `GraphModel` JSON and writes no files.
- `eng graph --json --out <dir>` exits `2` with `graph.invalid_args`, empty stdout.
- `eng graph --connect <addr>` and `eng graph --connect <addr> --out <local-dir>` against stock `eng serve --listen 127.0.0.1:0` match offline static subset and write files client-side.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p eng-cli`
Expected: FAIL — `graph` subcommand is not parsed yet.

- [ ] **Step 3: Implement `eng graph` in `tools/eng-cli/src/lib.rs`**

Add `graph` flag parsing and dispatch using `eng_control::graph_render::write_graph_files` for offline and `--connect --out`.

- [ ] **Step 4: Run verification**

Run: `cargo test -p eng-cli`
Expected: PASS.

---

### Task 8: End-to-end acceptance & parity suite + Step 04 doc closeout

**Files:**
- Create: `testing-suite/scenarios/tests/graph_parity.rs`
- Modify: `docs/lld/04-system-graph.md`, `docs/TASKS.md`, `docs/wiki/traceability.md`

**Interfaces:**
- Proves all 7 acceptance criteria in [LLD 04](../lld/04-system-graph.md#proof-and-runnable-exit-check) end-to-end:
  1. Repo-root tracker (`eng graph --path .` renders all seven planned MVP bricks as `status: "planned"`, `selection: "available"`, `test_status: "missing"`).
  2. Five-case test-evidence matrix + duplicate `(brick, Version)` rejection (`"01.0.0"` vs `"1.0.0"`).
  3. Structural invariants (zero `brick -> entity`, `brick -> brick`, `brick -> control` edges; unknown control callers shown as `"unknown"`).
  4. Broken-project rendering (diagnostics populated, `schedule: []`, no dangling `selects` or ambiguous `selected_provider`).
  5. Live parity on both stock empty `eng serve` and a linked-Rust `testing-suite` fixture (proving live `entity:<kind>` nodes from `LinkedRuntime::entity_kinds()`, CLI `--connect` / JSON-RPC / MCP parity, and `Failed` state `graph` success on a failing-system fixture).
  6. HTML/Mermaid escaping against hostile `<script>` / `</script>` / `&` / `"` / `'` payloads.
  7. Byte-identical `graph.json`, `graph.html`, and `graph.mmd` across shuffled discovery orders and working directories.

- [ ] **Step 1: Write `testing-suite/scenarios/tests/graph_parity.rs`**

Implement the linked-Rust fixture parity test following `testing-suite/scenarios/tests/control_parity.rs` and `tools/eng-control/tests/session.rs`.

- [ ] **Step 2: Run full verification**

Run: `bash checks/verify.sh`
Expected: PASS across all workspace tests, lints, architecture checks, and `graph_parity`, confirming every PR 1/PR 2 behavior and any QA finding has a committed regression test or guardrail in the repo (`checks/mutants.sh` is supplemental on `eng-core`/`eng-brick`, covered in PR 1 Task 4).

- [ ] **Step 3: Update Step 04 docs**

Mark Step 04 checkboxes complete in `docs/TASKS.md`, update `docs/lld/04-system-graph.md` status and `docs/wiki/traceability.md` closeout entry, and verify `git diff main -- docs/wiki/kernel.md` is empty.

- [ ] **Step 4: Final verification**

Run: `bash checks/verify.sh`
Expected: PASS. PR 2 is ready for Ben's review (do not merge).
