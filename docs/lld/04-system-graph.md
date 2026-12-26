# LLD 04: System graph

**Approved ([D057](../wiki/decisions.md#d057)); plan in [plan 04](../plans/04-system-graph.md).** Needs [00](00-architecture.md),
[02](02-brick-system.md) and [03](03-control-api.md). Follows
[D002](../wiki/decisions.md#d002), [D036](../wiki/decisions.md#d036) to
[D042](../wiki/decisions.md#d042), [D043](../wiki/decisions.md#d043),
[D045](../wiki/decisions.md#d045), [D046](../wiki/decisions.md#d046),
[D055](../wiki/decisions.md#d055), [D056](../wiki/decisions.md#d056) and
[D057](../wiki/decisions.md#d057).

| Part | State |
| --- | --- |
| [Open decisions for Ben](#open-decisions-for-ben) | Settled ([D057](../wiki/decisions.md#d057)) |
| [Boundary and scope](#boundary-and-scope) | Approved |
| [Graph model, node IDs and edges](#graph-model-node-ids-and-edges) | Approved |
| [Status and test evidence](#status-and-test-evidence) | Approved |
| [Deterministic outputs](#deterministic-outputs) | Approved |
| [Command surface and live parity](#command-surface-and-live-parity) | Approved |
| [Seven planned MVP brick manifests](#seven-planned-mvp-brick-manifests) | Approved |
| [Failure cases and verification](#failure-cases-and-verification) | Approved |

## Boundary and scope

`eng graph` describes a Marrow project statically without building or starting
the runtime, and exposes the identical sorted graph model through `eng-control`
for live JSON-RPC and MCP queries ([D002](../wiki/decisions.md#d002)).

- **Outside the kernel:** graph assembly, sorting, HTML rendering and Mermaid
  rendering live in `eng-control` (with `eng-cli` only forwarding arguments,
  writing local `--out` files, and printing results). No graph parser or
  HTML/Mermaid generator is ever linked into a shipped game runner
  ([LLD 00](00-architecture.md)).
- **Read-only:** there are no editor actions, no mutation controls and no
  client-side scripts that modify manifests or session state.
- **Preserves the brick/entity rule:** nothing in this step changes
  [the kernel view](../wiki/kernel.md). The graph enforces that there is never
  an edge from a brick to an entity ([D041](../wiki/decisions.md#d041)), from a
  brick to another brick ([D036](../wiki/decisions.md#d036)), or from a brick to
  a control ([D043](../wiki/decisions.md#d043)).
- **Declaration graph scope in step 04:** brick manifests forbid cross-brick
  event references (`kernel/eng-brick/src/manifest.rs`) and `Runtime` does not
  expose entity event subscriptions yet (`kernel/eng-core/src/ecs/adapter/entity.rs`).
  Step 04 therefore produces a **declaration graph** of modules, capabilities,
  bricks, declared events/controls, resolved schedules, and live entity kinds;
  entity `subscribes` edges remain deferred until declarative scene/reflection
  or runtime subscription metadata is designed (a proposed future contract, not
  yet specified in [LLD 05](05-scenes.md)).
- **Zero new external dependencies:** JSON uses existing `serde`/`serde_json`,
  TOML uses existing `eng-brick` parsing, HTML/Mermaid escaping is pure `std`,
  and manifest content hashing uses a small self-contained SHA-256 helper
  (lowercase 64-char hex) with no new crate dependencies.

**Out of scope for step 04:** scene/prefab parsing and entity reflection
([step 05](05-scenes.md)), executing tests or hashing Rust source trees inside
`eng graph` ([step 12](12-testing.md)), brick library downloads
([step 14](14-brick-library.md)), and interactive editor UI (never,
[D002](../wiki/decisions.md#d002)).

## Open decisions for Ben

Settled by Ben on 2026-12-25 in [D057](../wiki/decisions.md#d057) (Q1=A, Q2=A,
Q3=A); implementation tasks live in [plan 04](../plans/04-system-graph.md).

### Q1. Where does a brick's development `status` live?

`AGENTS.md` states that planned bricks carry manifests with `status = "planned"`,
and the HLD lists four brick statuses (`planned`, `lld-written`, `in-progress`,
`implemented`). Today, private `BrickData` in `kernel/eng-brick/src/manifest.rs`
uses `#[serde(deny_unknown_fields)]` and has no `status` field.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Optional `status` field in `brick.toml` (Recommended)** | Add optional `status` (`"planned"`, `"lld-written"`, `"in-progress"`, `"implemented"`, defaulting to `"implemented"` when omitted) to `BrickData` / `BrickManifest` in `eng-brick`. Existing manifests remain valid unchanged. `eng-brick::resolve()` rejects selecting a `"planned"` or `"lld-written"` brick in `game.toml` with `brick.not_implemented` whenever that manifest is visible in `resolve()`'s available slice (`eng check` from disk, or `eng-brick::link()` when a `NativeBrick` carries a `planned`/`lld-written` manifest; if a manifest-only planned brick has no `NativeBrick`, `link()` still reports `brick.registration_mismatch`). `"in-progress"` and `"implemented"` bricks are linkable and testable; unselected planned bricks in `bricks/` are ignored by `resolve()` and shown as `selection: "available"` by `eng graph`. | Directly matches `AGENTS.md` and keeps each brick's contract and status in one file. Preserves `deny_unknown_fields`, surfaces `brick.not_implemented` in `eng check` and manifest-visible `resolve()`, and leaves `eng-core` and [kernel.md](../wiki/kernel.md) untouched. **Cost:** one small additive metadata field and resolve guard in `eng-brick`. |
| **B. Sidecar status file outside `brick.toml`** | Keep `eng-brick` 100% untouched and read brick statuses from a separate file such as `bricks/status.toml` or `.marrow/brick-status.toml`. | Zero changes to `eng-brick`. **Cost:** splits a brick's status away from its `brick.toml`, diverges from `AGENTS.md`, and invites drift when bricks move or are exported in step 14. |

**Recommendation:** **Option A** — add an optional hyphenated `status` field
(`"planned"`, `"lld-written"`, `"in-progress"`, `"implemented"`, defaulting to
`"implemented"`) to `BrickManifest` in `eng-brick`.

### Q2. Where do the seven planned MVP brick manifests live?

The HLD names seven MVP bricks (`render-retro`, `input`, `audio`, `collision`,
`hud`, `tween`, `debug`). Today the repository has no top-level `bricks/`
directory.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Top-level `bricks/<name>/brick.toml`, manifest-only (Recommended)** | Create `bricks/<name>/brick.toml` at the repository root with `status = "planned"` and no `Cargo.toml` or placeholder Rust crate (honoring [LLD 00](00-architecture.md): "No placeholder packages"). When each brick is implemented in steps 07, 08 and 11, its crate lands in place alongside its existing manifest. | Matches the project layout (`bricks/<name>/brick.toml`) so `eng graph` graphs the real engine tracker with zero special-case paths and zero future file moves. |
| **B. Under `docs/planned-bricks/` or `testing-suite/fixtures/`** | Store the seven planned manifests in a docs or test-fixture folder and move them to `bricks/` when implemented. | Keeps root layout unchanged until step 07, but splits the development tracker from the real `bricks/` directory and creates rename churn later. |

**Recommendation:** **Option A** — place the seven manifest-only planned bricks
under `bricks/<name>/brick.toml` with no placeholder Cargo crates.

### Q3. How does `eng graph` read test evidence and detect staleness before step 12 (`eng test`)?

Step 04 must distinguish `passing`, `failing`, `missing` and `stale` test
results without starting the runtime or waiting for step 12.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Versioned deterministic JSON file (`.marrow/test-results.json` or `--test-results PATH`) (Recommended)** | `eng graph` reads an optional JSON report (`schema_version: 1`) containing per-brick entries `{ brick, version, status: "passing" \| "failing", manifest_sha256, summary? }`. Staleness is determined strictly by comparing `version` and lowercase 64-char hex SHA-256 of `brick.toml` bytes — never wall-clock age. Step 04 tracks **manifest-level freshness** (since planned bricks have no Rust crates yet); this JSON schema is proposed as the contract for future step 12 (`eng test`, not yet specified in [LLD 12](12-testing.md)), which may add source/test fingerprinting. | 100% deterministic, works without running binaries or wall-clock checks, and gives step 12 a clean proposed output contract from day one. **Limitation:** editing Rust source without touching `brick.toml` does not mark a result stale unless step 12 later adds source digests. |
| **B. Invoke `cargo test` inside `eng graph`** | Run Cargo tests on demand to populate test status. | Violates the rule that `eng graph` describes a project without building or starting it, fails on planned bricks without binaries, and makes `eng graph` slow and non-hermetic. |

**Recommendation:** **Option A** — read an optional deterministic JSON
test-results file keyed by `(brick, version, manifest_sha256)` using SHA-256.

## Graph model, node IDs and edges

Every output (`graph.json`, `graph.html`, `graph.mmd`, and live `graph`
responses) is derived from one canonical, sorted `GraphModel`.

### Stable node IDs

Node IDs are globally unique across multiple versions of the same brick, stable
across runs, and independent of filesystem discovery order:

| Kind | ID format | Example | Notes |
| --- | --- | --- | --- |
| `module` | `module:<name>` | `module:eng-core` | Fixed engine architecture role nodes (`eng-core`, `eng-brick`, `eng-control`, `eng-cli`) — always emitted without reading `Cargo.toml` so standalone game projects match the engine workspace — plus `module:game` when `game.toml` is present. |
| `brick` | `brick:<name>@<major>.<minor>.<patch>` | `brick:render-retro@0.1.0` | Carries `status`, `selection` (`selected` \| `available`), `test_status`, `last_test_status?`, `manifest_path` (normalized relative POSIX path), `manifest_sha256`, `systems` (name + phase). |
| `capability` | `capability:<name>` | `capability:renderer` | Carries `providers` count and `selected_provider?` from `game.toml`. |
| `entity` | `entity:<kind>` | `entity:enemy` | Populated from live `LinkedRuntime::entity_kinds()` in live sessions (empty offline until step 05 scenes/reflection). Never fabricated. |
| `control` | `control:<brick>@<major>.<minor>.<patch>/<name>` | `control:spawner@0.1.0/spawn` | Version-qualified so multiple versions of one brick never collide. Write controls only ([D045](../wiki/decisions.md#d045), [D055](../wiki/decisions.md#d055)). Carries unversioned bus `address` (`<brick>/<name>`), `capability_aliases` (`cap:<cap>/<name>`), `event` node ID, `params` schema, and `usage` (`"unknown"` statically; never assumes a brick calls it). |
| `event` | `event:<brick>@<major>.<minor>.<patch>/<name>` | `event:spawner@0.1.0/Due` | Version-qualified so multiple versions of one brick never collide. Carries `name`, `fields` schema, and `exported_by` capability list. |

Duplicate `(name, version)` brick manifests under `bricks/` are rejected with
`brick.invalid_manifest` even when no `game.toml` is present, preventing
ambiguous `brick:<name>@<version>` IDs.

### Edge kinds and provenance

Every edge carries `{ from, to, kind, source, system?, usage? }`:

| `kind` | `from` -> `to` | `source` | Meaning |
| --- | --- | --- | --- |
| `provides` | `brick:<n>@<v>` -> `capability:<c>` | `"brick_manifest"` | Brick declares `provides = ["<c>"]`. |
| `exports_event` | `capability:<c>` -> `event:<n>@<v>/<e>` | `"brick_manifest"` | Capability exports event `e`. |
| `exports_control` | `capability:<c>` -> `control:<n>@<v>/<k>` | `"brick_manifest"` | Capability exports write control `k`. |
| `sends` | `brick:<n>@<v>` -> `event:<n>@<v>/<e>` | `"brick_manifest"` | Brick's `system` declares `sends = ["<n>/<e>"]`. |
| `reads` | `brick:<n>@<v>` -> `event:<n>@<v>/<e>` | `"brick_manifest"` | Brick's `system` declares `receives = ["<n>/<e>"]`. |
| `triggers` | `control:<n>@<v>/<k>` -> `event:<n>@<v>/<e>` | `"brick_manifest"` | Write control `k` queues event `e`; `usage` is `"unknown"` when no caller is observed. |
| `subscribes` | `entity:<kind>` -> `event:<n>@<v>/<e>` | `"runtime"` / `"scene"` (step 05+) | Entity kind subscribes to event `e`. Omitted (never invented) in step 04 because subscriptions are not observable from `Runtime` yet. |
| `selects` | `module:game` -> `brick:<n>@<v>` | `"game_manifest"` | `game.toml` selects this exact brick version. |

### Hard structural invariants

The graph builder asserts and tests these invariants on every constructed
`GraphModel`:

1. **No `brick -> entity` edge** ([D041](../wiki/decisions.md#d041)).
2. **No `brick -> brick` edge** ([D036](../wiki/decisions.md#d036)). Game-level
   `after_bricks` ordering overrides from `game.toml` are recorded in the
   top-level `schedule` array — each entry carrying `slot`, `brick`, `system`,
   `after` (sorted list of resolved same-slot predecessor system IDs from
   `resolve()`), `after_bricks` (sorted list of `game.toml` brick-level
   overrides applied to this brick, empty when none), and `sources` (a
   deterministic sorted subset of `["brick_manifest", "game_manifest",
   "kernel_tie_break"]` naming every ordering rule that contributed to that
   system's position) — never as brick-to-brick edges.
3. **No `brick -> control` edge** ([D043](../wiki/decisions.md#d043)). Controls
   are host-only; a declared control carries `usage: "unknown"` rather than
   inventing a brick caller.
4. **Every edge has an explicit `source`** from the closed set
   `"brick_manifest"`, `"game_manifest"`, `"runtime"` (with `"scene"` reserved
   for step 05+). Unknown usage is shown as `"unknown"`, never guessed.

## Status and test evidence

Development status and test evidence are kept strictly orthogonal so a planned
brick with no tests is never confused with a failing brick:

| Field | Allowed values | Meaning |
| --- | --- | --- |
| `status` | `planned`, `lld-written`, `in-progress`, `implemented` | Implementation maturity declared in `brick.toml` (defaults to `implemented` when omitted). |
| `selection` | `selected`, `available` | Whether `game.toml` selects this exact brick version (`available` when no `game.toml` exists or unselected). |
| `test_status` | `passing`, `failing`, `missing`, `stale` | Derived by matching `(brick, version, manifest_sha256)` against the optional test-results JSON file. |

**Duplicate and tie-break rules for `test-results.json`:**
- Every entry's `version` is parsed with `eng-brick`'s exact semantic `Version`
  (`<major>.<minor>.<patch>`). Duplicate checks, exact matching, and version
  ordering compare parsed numeric `Version` tuples (not raw strings, so
  `"01.0.0"` and `"1.0.0"` normalize identically).
- Duplicate `(brick, Version)` entries in one test-results file are rejected
  with `graph.invalid_test_results` (`-32602`).
- If an exact `(brick, Version)` entry exists: matching lowercase 64-char hex
  `manifest_sha256` yields `"passing"` or `"failing"`; mismatched
  `manifest_sha256` yields `"stale"` with `last_test_status` from that entry.
- If no exact `(brick, Version)` entry exists, but one or more entries exist
  for the same `brick` with other versions: yields `"stale"` with
  `last_test_status` taken from the highest parsed `Version` entry for that
  `brick`.
- Otherwise: yields `"missing"`.

How `missing`, `stale` and `failing` differ across all outputs:

| Condition | `graph.json` | `graph.html` | `graph.mmd` |
| --- | --- | --- | --- |
| Matching passing result | `test_status: "passing"` | Green `passing` badge | `:::passing` |
| Matching failing result | `test_status: "failing"` (plus optional `summary`) | Red `failing` badge with summary | `:::failing` |
| Result exists, hash or version differs | `test_status: "stale"`, `last_test_status: "passing" \| "failing"` | Amber `stale (was <last>)` badge | `:::stale` |
| No result entry or no results file | `test_status: "missing"` | Neutral grey `no test results` badge | `:::missing` |

## Deterministic outputs

All three outputs are generated from the exact same sorted `GraphModel`:

- **Path normalization & determinism scope:** every path label passed to
  `eng-brick`'s parser and resolver (`game.toml`, `bricks/<dir>/brick.toml`)
  and stored in `GraphModel` (`manifest_path`, diagnostic `file`) is normalized
  relative to `project_root` with forward slashes (`/`), and `project_root`
  itself is serialized as `"."` so neither fields nor resolver diagnostic
  messages embed host-specific absolute paths or backslashes. Output bytes are
  therefore byte-identical across working directories, discovery orders, and
  machines given identical normalized manifest paths and bytes, identical
  test-results bytes (or absence), and identical mode / live session snapshot
  (`state`, `tick`, `binding`, `controls`, `entity:*`); raw-byte SHA-256
  differs if a checkout converts LF to CRLF.
- **Canonical ordering:**
  - `nodes` sorted by `(kind_rank, id)` where `kind_rank` is
    `module < capability < brick < entity < control < event`.
  - `edges` sorted by `(from, kind, to, source, system)`.
  - `schedule` sorted by `Slot` order (`startup`, `prepare`, `simulate`,
    `react`, `draw`) and resolved system order.
  - `diagnostics` sorted by `(code, file, line, message)`.
  - Directory traversal results are sorted before parsing, so reordering
    manifest discovery produces byte-identical `graph.json`, `graph.html` and
    `graph.mmd`.
- **`graph.json`:** `schema_version: 1`, `mode` (`"offline"` \| `"live"`),
  `project_root` (`"."`), `nodes`, `edges`, `schedule`, `diagnostics`, and
  optional `session` (`{ state, tick, binding, controls }` in live mode only).
- **`graph.html`:** single self-contained, read-only HTML document with inline
  CSS and clean semantic tables/cards of nodes, edges, statuses, provenance,
  schedule and diagnostics. Zero external URLs/CDNs, zero mutation/editor
  controls, and strict HTML escaping (`&`, `<`, `>`, `"`, `'`) on every string
  derived from manifests or test summaries.
- **`graph.mmd`:** deterministic Mermaid `flowchart LR` with subgraphs per node
  kind, escaped labels, edge labels showing `kind (source)`, and `classDef`
  styles distinguishing `planned`, `lld-written`, `in-progress`, `implemented`,
  `passing`, `failing`, `stale` and `missing`.

## Command surface and live parity

`graph` is registered as one canonical command in `eng-control`
([LLD 03](03-control-api.md#command-set)), available across all three adapters:

| Adapter | Invocation | Behavior |
| --- | --- | --- |
| **CLI (`eng`)** | `eng graph [--path DIR] [--test-results FILE] [--out DIR] [--json] [--connect HOST:PORT]` | Default offline (no `--json`): writes `graph.json`, `graph.html` and `graph.mmd` to `--out DIR` (defaulting to `<path>/.marrow/graph`, matching `AGENTS.md`) and prints `{ "out", "files", "node_count", "edge_count" }` to stdout. With `--json` (or `--connect` without `--out`), prints `GraphModel` JSON directly to stdout without writing files. Combining `--json` and `--out` is rejected with `graph.invalid_args` (exit `2`). With `--connect HOST:PORT --out DIR`, fetches `GraphModel` over JSON-RPC and writes the three files locally relative to the CLI client's working directory (no server-side writes). |
| **JSON-RPC (`eng serve`)** | `method: "graph"`, `params: { path?, test_results? }` | Returns the canonical `GraphModel` JSON (`mode: "live"`, `session: { state, tick, binding, controls }`, live `entity:<kind>` nodes from `LinkedRuntime::entity_kinds()`). Relative `path` / `test_results` resolve against the server's working directory (clients may pass absolute paths). Strictly read-only: passing `out` in RPC params is rejected with `graph.invalid_args` (`-32602`). |
| **MCP (`eng serve --mcp`)** | `tool: "eng_graph"`, `arguments: { path?, test_results? }` | Returns the identical `GraphModel` JSON in `structuredContent` + JSON text content. |

Valid session states: `Offline`, `Paused`, `Running`, `Failed` (`ALL_STATES`,
matching `schema` and `status` in [LLD 03](03-control-api.md#command-set)).
In `Failed` state, `graph` still succeeds as a read-only query and reports
`session: { state: "failed", tick, binding, controls }`.

**Live enrichment & project-root honesty:** `control:*` graph nodes remain
strictly manifest-backed in step 04 (because `ControlDescriptor` carries
neither brick version nor event ID), and `SessionHandle` is not bound to a
project root:
- If `path` is omitted and `.` contains neither `game.toml` nor `bricks/`, live
  `graph` emits `module:*` and live `entity:*` nodes, and lists the active
  runtime's `ControlDescriptor`s under `session.controls` (with
  `session.binding: "runtime_only"`), without fabricating `control:*` nodes.
- If `path` (or `.`) contains static project files, live `graph` sets
  `session.binding: "unverified"` (since address equality alone is inconclusive
  when a brick declares zero controls or two versions share addresses) and
  additionally emits a `session.project_mismatch` diagnostic whenever live
  `session.controls` addresses contradict the selected project's controls.

**Parity guarantee:** for the same project directory and test-results file, the
static subset (`nodes` excluding live `entity:*` nodes, `edges` excluding
`"runtime"`-sourced edges, `schedule`, static `diagnostics`, and all brick/test
statuses) returned by offline `eng graph --json`, JSON-RPC `graph`, and MCP
`eng_graph` MUST be identical.

## Seven planned MVP brick manifests

With Q1 Option A and Q2 Option A approved, step 04 adds seven manifest-only
`bricks/<name>/brick.toml` files (`version = "0.1.0"`, `status = "planned"`,
zero `[config]` per [D055](../wiki/decisions.md#d055), write controls only per
[D045](../wiki/decisions.md#d045), no `Cargo.toml`):

| Brick | Capability (`provides`) | Planned role (from HLD / LLDs) |
| --- | --- | --- |
| `render-retro` | `renderer` | Low-res 2D sprites/tilemaps and low-poly 3D into one virtual offscreen target ([LLD 07](07-render-retro.md)). |
| `input` | `input` | Maps device input to named action events and tick-ordered streams ([LLD 08](08-input-replay.md)). |
| `audio` | `audio` | Plays and mixes audio clips in response to events ([LLD 11b](11b-audio.md)). |
| `collision` | `collision` | Lightweight AABB/capsule contact detection and kinematic movement events ([LLD 11a](11a-collision.md)). |
| `hud` | `hud` | Minimal in-game UI drawn via renderer events ([LLD 11d](11d-hud.md)). |
| `tween` | `tween` | Deterministic timers and interpolation events ([LLD 11c](11c-tween.md)). |
| `debug` | `debug` | Read-only debug draw and overlay events ([LLD 11e](11e-debug.md)). |

Each planned manifest declares its identity, `status = "planned"`, `provides`,
and initial high-level capability/event outline (clearly marked `planned`, so
later step LLDs can refine fields before implementation).

## Failure cases and verification

### Canonical error mapping and diagnostics

Structural parse/IO failures return an `EngineError`. When `game.toml` is
valid TOML but `eng_brick::resolve()` fails (missing selected brick,
`brick.competing_providers`, `brick.not_implemented`, or `schedule.*`),
`eng graph` records the failure in `GraphModel.diagnostics` with `schedule: []`
so the graph still renders the broken project for debugging. In that broken
state, unresolved `selects` edges (missing target `brick:<n>@<v>`) and
ambiguous `selected_provider?` fields (competing providers) are omitted rather
than emitting dangling edges or picking a provider arbitrarily.

| Failure | `EngineError` code | Status | Class | CLI exit | JSON-RPC |
| --- | --- | --- | --- | --- | --- |
| Malformed `brick.toml` or `game.toml`, unknown `status`, or duplicate `(name, version)` | `brick.invalid_manifest` | Existing | `Project` | `1` | `-32002` |
| Selecting a `planned`/`lld-written` brick when its manifest is visible to `resolve()` (`eng check`, or `link()` with a matching `NativeBrick`) | `brick.not_implemented` | New in step 04 | `Project` | `1` | `-32002` |
| Malformed `--test-results` JSON, bad `schema_version`, invalid SHA-256, or duplicate `(brick, version)` | `graph.invalid_test_results` | New in step 04 | `Usage` | `2` | `-32602` |
| Missing explicit `--test-results` path or unwritable `--out` dir | `io.failed` | Existing | `Io` | `1` | `-32004` |
| Invalid `graph` parameters (e.g. `out` in live RPC, unknown flags) | `graph.invalid_args` | New in step 04 | `Usage` | `2` | `-32602` |

### Proof and runnable exit check

Step 04 is done only when all of the following pass under `bash checks/verify.sh`:

1. **Planned-brick proof (no binaries):** `eng graph --path . --out <tmp>`
   graphs all seven planned MVP bricks (`bricks/*/brick.toml`) with zero Cargo
   crates or binaries, showing `status: "planned"` and `test_status: "missing"`.
2. **Test-evidence proof (`failing` vs `stale` vs `missing`):** adding a
   fixture `.marrow/test-results.json` covering five distinct cases — one
   `passing`, one `failing`, one `stale` via exact-version `manifest_sha256`
   mismatch, one `stale` via no-exact-version fallback (picking the highest
   parsed `Version`), and one omitted (`missing`) brick — produces the exact
   same statuses across `graph.json`, `graph.html`, `graph.mmd`, live JSON-RPC
   `graph`, and MCP `eng_graph`. Duplicate `(brick, Version)` entries
   (including normalized forms like `"01.0.0"` and `"1.0.0"`) are rejected with
   `graph.invalid_test_results`.
3. **Determinism & multi-version proof:** reversing/shuffling manifest
   discovery order produces byte-identical `graph.json`, `graph.html` and
   `graph.mmd` (including across different working directories). Two versions
   of the same brick (`wind@0.1.0`, `wind@0.2.0`) produce distinct
   version-qualified event/control node IDs with zero collisions.
4. **Structural invariant proof:** automated tests assert zero `brick -> entity`,
   zero `brick -> brick`, and zero `brick -> control` edges, verify every edge
   carries a `source` from the closed set, verify declared controls show
   `usage: "unknown"`, and verify HTML/Mermaid escaping against special
   characters (`<script>`, `&`, `"`, `]`).
5. **Live parity proof:**
   - **Stock `eng serve` (empty runtime):** verifies live `graph` dispatch,
     `mode: "live"`, `session: { state, tick, binding, controls }`, `--connect`
     with and without `--out`, `--json --out` rejection, and static-subset
     parity with offline `eng graph --json`.
   - **Linked-Rust fixture (`testing-suite/scenarios/tests/control_parity.rs` and `tools/eng-control/tests/session.rs` pattern):**
     links a fixture brick with defined entity kinds to prove live
     `entity:<kind>` nodes from `LinkedRuntime::entity_kinds()` and full CLI
     (`--connect`), JSON-RPC, and MCP parity, plus a failing-system fixture to
     prove `graph` succeeds in `Failed` state with `session.state == "failed"`.
6. **Kernel view untouched:** `git diff main -- docs/wiki/kernel.md` is empty.
