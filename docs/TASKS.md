# Marrow MVP build checklist

Follow the [HLD](hld/marrow-mvp.md) in the [build order](../AGENTS.md#build-order-llds);
LLD numbers are stable identifiers, not positions ([D087](wiki/decisions.md#d087)).
"Needs" lists its direct dependencies, not every earlier step. Approve each LLD and plan before coding. Use a
branch and a focused PR per change. Update the [decision log](wiki/decisions.md)
and affected wiki pages as part of each step. See [open decisions](README.md#decisions-for-ben) and the
[definition of done](../AGENTS.md#definition-of-done). Commands here are targets,
not claims about what works today.

## Where we left off

**1 January 2027: step 10, assets and hot reload, is built on the branch `build/10-assets-pr6`. It is not merged and waits for Ben.**
Update this section whenever work stops. The [trace](wiki/traceability.md#29-assets-and-hot-reload-build) has the reasoning and evidence.

| Part | State |
| --- | --- |
| Kernel (step 01) | Built: runtime, scheduler, ECS, events and errors. Bricks cannot reach entities or remember anything ([D041](wiki/decisions.md#d041), [D042](wiki/decisions.md#d042)) |
| Brick system (step 02) | Built: manifests and resolution ([D038](wiki/decisions.md#d038)), native linking ([D044](wiki/decisions.md#d044)), and typed controls ([D045](wiki/decisions.md#d045)) |
| Control API & CLI (step 03) | Built and merged ([D056](wiki/decisions.md#d056)): `eng-control`, `eng` CLI, host-only `inspect`, live session worker, JSON-RPC `eng serve`, MCP stdio adapter, and cross-adapter parity suite |
| System graph (step 04) | Built ([D057](wiki/decisions.md#d057)): `BrickStatus` + `resolve()` maturity guard, seven planned MVP brick manifests (`bricks/<name>/brick.toml`), pure-`std` SHA-256 + `test-results.json` staleness, `GraphModel`, JSON/HTML/Mermaid renderers, and `graph` command across CLI, JSON-RPC `eng serve`, and MCP with cross-adapter parity tests |
| Scenes (step 05) | Built ([D058](wiki/decisions.md#d058)): `TypeRegistry`, `.scene.json` and `.prefab.json` files, nested prefabs with overrides, all-or-nothing startup spawning, saving, JSON Schema export, `start_scene` in `game.toml`, and scene checks in `eng check` |
| Production bricks | `render-retro` draws 2D and 3D (step 07). `input` turns keys and mouse buttons into actions (step 08). Five manifest-only planned MVP bricks (`audio`, `collision`, `hud`, `tween`, `debug`) follow in step 11 ([D033](wiki/decisions.md#d033), [D057](wiki/decisions.md#d057)) |
| [Testing suite](wiki/kernel.md#the-testing-suite) | Seven test bricks (including `testing-renderer`), four kinds of entity, six kernel scenarios, four offscreen GPU proofs, four renderer scenarios (`flat` and `deep`), the game `walk` that keys move, the game [`gallery`](wiki/kernel.md#a-game-made-of-files) that is made of files, three windowed proofs, four-adapter control parity suite, and cross-adapter graph parity suite, all passing. Run `cargo run -p testing-suite`, or `-- play --game walk` to play one in a window |
| Platform & GPU (step 06) | Built ([PR #48](https://github.com/benforcapita/marrow-public/commit/d895257fb3d95737857f718789265a72e30acea4) for `eng-gpu`, `testing-keys`, `testing-renderer`, and offscreen proofs; [PR #49](https://github.com/benforcapita/marrow-public/commit/e5fc71fd9e5721fddf4dad58e3cd67483487613b) for `eng-platform` and windowed lifecycle proof; [PR #52](https://github.com/benforcapita/marrow-public/commit/26b14abd366447560bca195f45ba1580e9874daa) for Issues #51 and #50 hardening, [D066](wiki/decisions.md#d066)). Manual macOS keyboard pass done 2026-12-29 (`cargo run -p testing-suite -- --manual-keyboard`): arrow-key events injected at the macOS level by the agent's computer-control tool, not typed by hand, moved the marker exactly: right, right, down, from (1,1) to (3,2). Left and up were not tried. Clean close, exit 0. |
| Renderer (step 07) | Built ([D073](wiki/decisions.md#d073)): `every_tick`, `eng-assets`, the picture target, 2D, 3D, text, `capture`, and whole-number enlarging in a window |
| Input and replay (step 08) | Built ([D082](wiki/decisions.md#d082)): `draw` shows what the latest tick sent ([D080](wiki/decisions.md#d080)); the `input` brick, held keys on every tick, and the game `walk` ([D081](wiki/decisions.md#d081)); `record` and `replay` in the CLI, JSON-RPC and MCP, with the same answer in all three |
| Assets and hot reload (step 10) | Built, not merged ([D090](wiki/decisions.md#d090) to [D099](wiki/decisions.md#d099)): `assets.json`, PNG, WAV and glTF files, packs, `eng asset list`, `eng asset pack`, `eng reload`, recordings that keep their content, and `play --watch`. Still open: the proof of `play --watch` on macOS. It ran on a virtual Linux display only |
| Steps 11, 12, 14 and 15 | Not started; build in that order |
| Steps 09 and 13 (the Narrow framework) | Optional and last; built only if the finished engine shows the need ([D087](wiki/decisions.md#d087), [D088](wiki/decisions.md#d088)) |

**Pick up here:**

**Step 10 is built and waits for Ben.** Its six parts are on the branches `build/10-assets-pr1` to
`build/10-assets-pr6`, each on top of the one before. Before the step closes, edit an image during
`play --watch` on macOS and attach the two pictures. Next is gameplay bricks (step 11).
The default brick list remains [open](README.md#decisions-for-ben) until work on bricks starts.

## Before implementation

- [ ] Review [LLD 00: Architecture and dependency boundaries](lld/00-architecture.md). Confirm which dependencies belong in development tools versus shipped games.
- [ ] Review the [Rust development rules](rust-guardrails.md) and how to verify new guardrails.

## First proof: drive a headless world

### 01. [Kernel runtime](lld/01-kernel-runtime.md)

Needs: none.

- [x] Select the ECS: standalone `bevy_ecs`.
- [x] Start LLD 01 with the private adapter from [LLD 01a](lld/01a-ecs-adapter.md).
- [x] Choose Option B: wrap brick-facing operations with Marrow types and keep Bevy private.
- [x] Pin `bevy_ecs` exactly and keep every import of it inside the `eng-core` adapter module. Reject direct `bevy_ecs` dependencies elsewhere.
- [x] Create the Rust workspace and `eng-core` value types. Configure CI for formatting, Clippy, Dylint and tests.
- [x] Pin toolchains, check workspace lint inheritance and test the dependency rules against valid and forbidden fixture graphs.
- [x] Verify the lint harness rejects a missing plugin or empty negative fixtures. Check a prohibited simulation wall-clock call and an allowed simulation clock read.
- [x] Add compile-fail and valid examples for typed tick and frame arguments.
- [x] Create the minimal `eng-cli` entry point and test startup ownership and read-only presentation access.
- [x] Implement fixed schedules, simulation time, events and JSON-line diagnostics.
- [x] Verify `eng run --headless --frames 120` ends at tick 120 and repeats exactly.

### 02. [Brick system](lld/02-brick-system.md)

Needs: 01.

- [x] Give systems typed events as declared access. Test real order conflicts and read-only drawing ([D019](wiki/decisions.md#d019), [D041](wiki/decisions.md#d041)).
- [x] Parse and validate `brick.toml` and `game.toml`, including schemas and access declarations ([D034](wiki/decisions.md#d034)). Typed config was removed again by [D055](wiki/decisions.md#d055).
- [x] Define linked `Brick` registrations and validate their bindings against the manifest ([D044](wiki/decisions.md#d044)).
- [x] Run `prepare`, `simulate` and `react` in every tick, with a separate read-only `draw` ([D021](wiki/decisions.md#d021)).
- [x] Keep creation, interaction and removal on separate ticks ([D027](wiki/decisions.md#d027)). Only the runtime creates entities ([D037](wiki/decisions.md#d037)).
- [x] Read events on the next tick in every phase; drawing reads what the latest tick sent ([D028](wiki/decisions.md#d028), [D080](wiki/decisions.md#d080)).
- [x] Let a game change the phase and order a brick recommends ([D020](wiki/decisions.md#d020)).
- [x] Support offering a default selection with phases and order at import ([D020](wiki/decisions.md#d020)). An offered default is an ordinary `game.toml`; no production defaults in step 02.
- [x] Resolve versions, capabilities and named ordering before registration. Reject order cycles, competing providers and any dependency between bricks ([D038](wiki/decisions.md#d038)).
- [x] Reject duplicate `after` and `after_bricks` entries in `game.toml`, as `brick.toml` already does.
- [x] Run independent systems in brick then system name order, whatever order they were imported in ([D030](wiki/decisions.md#d030)). Test with shuffled imports.
- [x] Revise LLD 02 for [D036](wiki/decisions.md#d036) to [D040](wiki/decisions.md#d040).
- [x] Get the rest of LLD 02 approved ([D043](wiki/decisions.md#d043)).
- [x] Let entities subscribe to events and change only themselves ([D039](wiki/decisions.md#d039)), one step per tick ([D040](wiki/decisions.md#d040)).
- [x] Take components out of `brick.toml`, and every way to reach an entity out of the brick API. Prove it with compile-fail tests ([D041](wiki/decisions.md#d041)).
- [x] Keep all state in entities: systems and reactions capture only fixed `Copy` constants, and a lint rejects statics that hold state ([D042](wiki/decisions.md#d042)). Settings were the exception until [D055](wiki/decisions.md#d055) removed them.
- [x] Move the [testing suite](wiki/kernel.md#the-testing-suite) to events. Health and score are now entities, not bricks.
- [x] Reject unknown field types in event and control declarations.
- [x] Load a native test brick from a `game.toml`. Swap providers without changing the entity.
- [x] Call a control through the bus and get the same result as from the matching event ([D045](wiki/decisions.md#d045)).

### 03. [Control API and CLI](lld/03-control-api.md)

Needs: 01, 02. Establish this interface before visual work.

- [x] Route `eng` and `eng serve` through one `eng-control` command set with JSON-RPC and MCP adapters.
- [x] Support project and brick scaffolding, listing, `schema`, `check`, `run`, `inspect`, `ctl`, live edits and single stepping.
- [x] Discover and call the test control through all three interfaces. Compare results and invalid-parameter diagnostics.

### 04. [System graph](lld/04-system-graph.md)

Needs: 02, 03.

- [x] Add planned manifests for the seven MVP bricks. Combine manifests, game selection and test status into nodes and edges.
- [x] Compare `eng graph` JSON with live output. Check read-only HTML and Mermaid show the same declared capabilities, ordering, controls, events and statuses.

## Second proof: see and reproduce a frame

### 05. [Scenes, prefabs and reflection](lld/05-scenes.md)

Needs: 01, 02.

- [x] Confirm the scene format and sample. Generate schemas from registered types and implement prefab expansion, loading and saving in `eng-scene`.
- [x] Round-trip a fixture without changing its world. Run `eng check` on a bad field and verify the location and fix.

### 06. [Platform and GPU](lld/06-platform.md)

Needs: 01.

- [x] Define `eng-platform` window, device, input and audio lifecycles. Keep drawing in the renderer brick.
- [x] Verify window creation and offscreen readback without a display, including a software adapter on Linux CI.

### 07. [`render-retro`](lld/07-render-retro.md)

Needs: 02, 05, 06.

- [x] Provide `renderer` through camera, sprite, atlas, tilemap, mesh, material, light and text data. Test side, follow and free cameras.
- [x] Combine vertex-lit meshes, fog, sprites and text in one virtual target. Present at integer nearest-neighbour scale.
- [x] Capture frames 2, 60 and 120 of the 2D and mixed 3D fixtures through the testing suite ([D068](wiki/decisions.md#d068)). Verify virtual-size PNGs and attach them to the PR.

### 08. [Input and record/replay](lld/08-input-replay.md)

Needs: 02, 03, 06, 07.

- [x] Let `draw` read the events sent in the latest tick ([D080](wiki/decisions.md#d080)).
- [x] Map device events to named actions in `input` ([D081](wiki/decisions.md#d081)).
- [x] Record the tick-ordered input stream.
- [x] Replay a recording headlessly with `eng replay` and compare state and captured frames with the original.

## Third proof: edit and test a playable sample

### 10. [Assets and hot reload](lld/10-assets.md)

Needs: 01, 05.

- [x] Follow [LLD 10a](lld/10a-asset-compilation.md) to validate asset inputs and compare packed and loose assets.
- [x] Load images, audio and glTF through `eng-assets`. Define watching, scene reload and the packed asset format.
- [x] Edit an asset and observe the next capture without restarting. Verify a malformed replacement produces a useful diagnostic.
- [ ] Edit an image during `play --watch` on macOS and attach the two pictures. The step stays open until this is done.

### 11. [Gameplay bricks](lld/11-gameplay.md)

Needs: 02, 07.

- [ ] Let an entity receive the commands of `hud` and `debug` ([D083](wiki/decisions.md#d083)).
- [ ] Confirm collision scope. Build `collision` and its kinematic controller; test contact, separation and movement.
- [ ] Implement `audio`, `tween`, `hud` and `debug` as independent bricks with declared interfaces and isolated tests.
- [ ] Assemble the chosen sample outside the kernel. Play and replay a short interaction with debug overlays disabled.

### 12. [Testing harness](lld/12-testing.md)

Needs: 03, 07, 08.

- [ ] Implement headless `eng test` assertions and golden-frame comparisons with explicit tolerances and JSON results.
- [ ] Exercise a failing assertion and a changed frame. Verify actionable diffs and nonzero exits, then run every sample in CI.

## Final proof: reuse and export

### 14. [Brick packaging and library](lld/14-brick-library.md)

Needs: 02, 12.

- [ ] Confirm library storage. Implement isolated `eng brick export`, version checks, `search` and `add` by name and version.
- [ ] Reject undeclared dependencies and incompatible schema changes. Import a tested brick into a clean second project without the original game.

### 15. [Build and export](lld/15-build-export.md)

Needs: 02, 10.

- [ ] Follow [LLD 15a](lld/15a-build-orchestration.md) to coordinate native builds and verify failure handling.
- [ ] Generate a runner from `game.toml` with only selected bricks. Pack scenes and assets and produce ready-to-zip output.
- [ ] Exercise `eng build --target` for Windows, macOS, Linux and web in CI. Smoke-test each output outside the source tree.
- [ ] Repeat the full CLI workflow from an empty folder: create, add, inspect, run, capture, fix, replay, test and build. Stop at local or CI artifacts; publication requires Ben's written approval.

## Optional and last: the Narrow framework

Steps 09 and 13 live in `narrow-lang`. Narrow is a framework: plain Rust with
the guidelines and guardrails of this project built in as code, not a language
([D088](wiki/decisions.md#d088)). Build it only if the finished engine shows
the need: mistakes that lints cannot stop, or lints that keep firing
([D087](wiki/decisions.md#d087)).

### 09. [Narrow framework](lld/09-narrow-framework.md)

Needs: 02, 03, 05.

- [ ] List every guideline and guardrail in this repository. Give each its strongest form: an API that makes the mistake impossible, then a type, then a lint.
- [ ] In `narrow-lang`, build the supported way to write a brick, an entity, an event, a control and a scene kind on the engine's public API. A call that the engine cannot close is allowed only inside the framework, and a lint rejects it elsewhere.
- [ ] Prove each rule with a rejected and an accepted example. Each message names the correct replacement.

### 13. [Narrow verification](lld/13-narrow-verification.md)

Needs: 09, 12.

- [ ] Run every Narrow check with one command in a project outside this repository, locally and in CI. A missing or silenced check fails.
- [ ] Write one existing brick again with Narrow and replay one recording with both. Compare world state and captures; verify the release runner contains no lint or check tool.
