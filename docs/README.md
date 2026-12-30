# Marrow development wiki

Marrow is a Rust kernel with swappable game systems called **bricks**.
This wiki lives in Git so each branch documents the code you are reading.

**The rule everything follows:** bricks and entities never touch each other. A
brick sends events and has no memory. An entity subscribes to them and changes
its own values, and all state lives in entities.
The runtime creates and removes entities. [See it in code](wiki/kernel.md#bricks-and-entities).

| I want to... | Start here |
| --- | --- |
| Run my first command | [Set up the tools](../README.md#development-checks), then [run the kernel](../README.md#run-the-kernel) |
| See where we left off and what is next | [Current state](TASKS.md#where-we-left-off) |
| Review the development history step by step | [Illustrated trace: from design to a running kernel](wiki/traceability.md) |
| Understand how bricks and entities work together | [Bricks and entities](wiki/kernel.md#bricks-and-entities) |
| Understand what happens in one tick | [Kernel walkthrough](wiki/kernel.md) |
| Understand a term like capability or control | [Project glossary](../AGENTS.md#glossary) |
| Find out why we chose something | [Decision log](wiki/decisions.md) |
| See what still needs Ben's input | [Open decisions](#decisions-for-ben) |
| Pick up an implementation task | [Build checklist and LLDs](TASKS.md) |
| Change code, instructions or a design | [Contributor workflow](wiki/contributing.md) |
| Diagnose a failed check | [Failure prevention](rust-guardrails.md#when-a-failure-happens) |

**Works now:** the five-part kernel, entities that react to events, a [testing suite](wiki/kernel.md#the-testing-suite)
of bricks, games that [start from a `game.toml`](wiki/kernel.md#brick-and-game-manifests),
the host-side [control bus](lld/02-brick-system.md#control-bus), the shared
[control API and CLI](lld/03-control-api.md) (`eng`, JSON-RPC `eng serve`, MCP, `inspect`, `ctl`),
the deterministic [system graph](lld/04-system-graph.md) (`eng graph`, JSON/HTML/Mermaid, seven planned MVP manifests),
text [scenes and prefabs](lld/05-scenes.md) (`eng-scene`, checked by `eng check`),
[platform and GPU](lld/06-platform.md) (`eng-gpu`, `eng-platform`, offscreen and windowed proofs),
and 2D and 3D pictures with [`render-retro`](lld/07-render-retro.md) (sprites, tilemaps, meshes, text, `capture` to PNG and windows).
**Next:** [LLD 08: input and record/replay](lld/08-input-replay.md).
See [where we left off](TASKS.md#where-we-left-off). The other commands in the design
documents describe targets, not necessarily installed features.

## Design references

- [Research and MVP high-level design](hld/marrow-mvp.md): Ben's original December 20 export, preserved verbatim. It explains the tradeoffs behind the architecture.
- [LLD 00: Architecture](lld/00-architecture.md): review kernel, toolchain and brick boundaries before implementation.
- [LLD 01: Kernel runtime](lld/01-kernel-runtime.md): deterministic headless runner and tests.
- [LLD 01a: ECS adapter layer](lld/01a-ecs-adapter.md): Marrow-owned interfaces over a private `bevy_ecs` backend.
- Build pipeline: [Narrow front end](lld/09-narrow-interpreter.md), [asset compilation](lld/10a-asset-compilation.md), [Rust generation](lld/13-narrow-rust.md) and [build orchestration](lld/15a-build-orchestration.md).
- [LLD 02: Brick system](lld/02-brick-system.md): manifests, resolution, native linking and the host control bus are implemented.
- [LLD 03: Control API and CLI](lld/03-control-api.md): `eng-control`, `eng` CLI, host-only `inspect`, JSON-RPC `eng serve` and MCP are implemented ([D056](wiki/decisions.md#d056)).
- [LLD 04: System graph](lld/04-system-graph.md): `BrickStatus`, seven planned MVP manifests, `GraphModel`, JSON/HTML/Mermaid renderers, and `eng graph` across CLI, JSON-RPC and MCP are implemented ([D057](wiki/decisions.md#d057)).
- [LLD 05: Scenes, prefabs and reflection](lld/05-scenes.md): `TypeRegistry`, scene and prefab files, prefab overrides, startup spawning, saving and JSON Schema export are implemented ([D058](wiki/decisions.md#d058)).
- [LLD index and tasks](TASKS.md): each numbered heading links to a design. Steps 03-15 include outlines and separate [gameplay brick designs](lld/11-gameplay.md).
- [Project rules](../AGENTS.md): authoritative boundaries and definition of done.
- [Rust development and failure prevention](rust-guardrails.md): what to do after a failure, how to select a guardrail and how to prove it works.

Expand each outline in `lld/NN-topic.md` before coding that step.
Include status, dependencies, scope, public contracts,
failure cases, tests and a runnable exit check. Record Ben's approval of it and of the plan before implementation.

## How to read the HLD

- The HLD lists eight kernel crates and puts the RNG in `eng-core`. [D017](wiki/decisions.md#d017) reduces the kernel to five parts and [D018](wiki/decisions.md#d018) keeps the RNG outside it.
- The module list names **seven** MVP bricks, despite the diagram caption saying eight. `eng-cli` is the shell, not a brick.
- The HLD both includes and defers Rust generation. The repository build order explicitly includes Narrow-to-Rust in step 13. Steps 09 and 13 belong in `narrow-lang`; Marrow owns the `eng-script` host and integration tests. Start with native Rust bricks.
- The project rules settle the name (Marrow) and agent transports (JSON-RPC and MCP over one command set). There is no editor. The graph is read-only.
- The HLD mentions both a 2D proof and a side-scroller. The first sample is a 2.5D side-scroller ([D058](wiki/decisions.md#d058)); keep using neutral fixtures until sample gameplay arrives in step 11. No sample mechanics belong in the kernel.

## Decisions for Ben

Recommendations are not approvals. Once decided, add a permanent record
to the [decision log](wiki/decisions.md) and remove the resolved question here.
For timing questions, prefer responsiveness over throughput when they conflict ([D024](wiki/decisions.md#d024)).

| Needed by | Decision | Current recommendation, not approval |
| --- | --- | --- |
| Any time | Links in the documents go only to the public `marrow-public` ([D078](wiki/decisions.md#d078)) | Keep it. It is built, and a check enforces it. |
| After work on bricks starts | Default bricks and their order | Deliberately left open until then. Each brick needs a recommended phase ([D020](wiki/decisions.md#d020)). |
| 11 | What the controls `show-text` of `hud` and `set-overlay` of `debug` do, since `draw` no longer sees what a control sends ([D080](wiki/decisions.md#d080)) | An entity receives the event, keeps the value and asks to be drawn on every tick. Then reject a control whose event the brick's own `draw` reads, so that the mistake cannot come back. |
| 11 | Collision implementation | Lightweight AABB and capsule tests first; defer Rapier. |
| 14 | Shared brick library | Git repository rather than a local folder or registry. |
