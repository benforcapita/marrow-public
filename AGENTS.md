# AGENTS.md: Marrow engine

Read this whole file before you change anything in this repository. It is the source of truth for what this project is for. If a task seems to conflict with it, stop and ask Ben.

## Mission

In Ben's words:

> The lightest engine possible, that can be infinitely extendable. You can build the bones of the game on top of the Marrow, and then you let people build systems on top of that.

Marrow is an agent-first game engine written in Rust. The name is "marrow" as in bone marrow: the engine is the core inside the bones, and games are built as systems on top of it.

## What this project is, and is not

- **It is:** a small, published, general-purpose engine kernel plus a library of swappable, reusable systems ("bricks"), designed so that AI agents can build games with it quickly and safely.
- **It is not:** a game. We do not build games here. Games appear only as samples, tests and proof that the engine works. If you find yourself adding game-specific logic to the kernel, stop: it belongs in a brick or in a sample game.
- **Why it exists:** to publish an engine that anyone can use with agents, and to build Ben's reputation with work that matters. Money may come later; it is not the goal and must not drive design decisions.

## Sister project

`narrow-lang` is the home of Narrow: a framework, not a language ([D088](docs/wiki/decisions.md#d088)). It is plain Rust with the guidelines and guardrails of this project built in as code: APIs, types, lints and checks. It has no syntax, interpreter or compiler of its own. It is optional and comes last in the build order, built only if what the engine teaches us shows the need ([D087](docs/wiki/decisions.md#d087)). Bricks are written in plain Rust, held to the rules below.

## The rule everything follows

**Bricks and entities never touch each other. They meet only through events.** ([D036](docs/wiki/decisions.md#d036) to [D042](docs/wiki/decisions.md#d042))

- A **brick** is a set of systems that read and send events. It cannot see, change, define or create an entity, it knows no other brick, and it has no memory.
- An **entity** subscribes to the events bricks send and changes its own values. Nothing else changes them. All state in a game lives in entities ([D042](docs/wiki/decisions.md#d042)).
- An **event** never changes after it is sent.
- The **runtime** creates and removes entities.

Never add an API, an example or a document that lets a brick reach an entity or keep state.

## Design principles (in priority order)

1. **Lightest possible.** Few crates, few dependencies, fast builds, small binaries. Every new dependency needs a reason written in the PR. Prefer removing code to adding it.
2. **The kernel knows no game feature.** Like the Linux kernel knows no applications. It holds only what every game needs, in five parts: the runtime (ticks, running systems and scripts, importing bricks), the ECS (entities), the scheduler, events and errors. Nothing else. Random numbers are not a kernel feature. The kernel stores state only inside entities. See [D017](docs/wiki/decisions.md#d017).
3. **Everything else is a brick.** Rendering, input mapping, collision, audio, UI, tweens, seeded random numbers, a 2D jumping system, WASD movement: all bricks. A game is a list of bricks plus config, scenes, assets and brick code.
4. **Bricks are swappable.** Two bricks can provide the same capability (for example `renderer`), and a game picks one. A brick knows no other brick and depends on none. It works through the events it exports, and the game connects bricks ([D036](docs/wiki/decisions.md#d036)).
5. **Bricks are reusable by name.** A system built for one game is exported (`eng brick export`) to a brick library with a version, and the next game adds it by name (`eng brick add platformer-controller@1.2`). A brick must not reach into anything outside its manifest.
6. **Agent-first, CLI only.** There is no editor UI and there will not be one. Everything a human would see in an editor is a command that returns JSON text or a PNG. The CLI and the live server (`eng serve`, JSON-RPC and MCP) share one command set.
7. **Deterministic.** Fixed timestep, random numbers only from a seed, no wall-clock reads in systems, ordered iteration where order matters. The same inputs must give the same frames.
8. **Ship fast.** Make the smallest thing that proves the loop: an agent writes, runs, sees, fixes and ships.

## Vision check

Every LLD answers each rule in its own `## Vision check` table before Ben sees it ([D070](docs/wiki/decisions.md#d070)). Write the answers from the design, not from memory, and link the part that shows each one. If the design does not meet a rule, change the design. If it cannot, start the answer with `Asks Ben:`.

| Rule | Question |
| --- | --- |
| V1 | **Who starts each interaction?** Entities use bricks, never the reverse. Name who sends every event and why it is the one to speak first. |
| V2 | **Is each brick agnostic?** It does its job for whoever sends a request, and knows no entity, no other brick and no game. |
| V3 | **Who remembers?** Bricks remember nothing. Name the entity that holds each value, settings included. |
| V4 | **Who changes a value?** Only the entity that owns it, and only when an event reaches it. |
| V5 | **What changes in the kernel?** List every addition. Each must be useful to any game and know no feature. |
| V6 | **Can it be swapped?** Say what a game changes to use another brick in its place. |
| V7 | **Is it the lightest version?** List each new crate, dependency and command, and what fails without it. |
| V8 | **Is it deterministic?** The same inputs give the same result. Name what could differ. |
| V9 | **Can an agent see it?** Name the command that shows the result as JSON or PNG. |
| V10 | **Where does each pattern come from?** Name what was copied from older code or documents and check it against V1 to V9. Old code is not proof that a pattern is right. |

`checks/consistency.py` rejects a design with a missing or empty answer, in `verify.sh` and in CI. Never remove a rule, excuse a design or switch the check off; its tests fail if you do. It cannot tell whether an answer is true, so an independent model checks the design too ([D072](docs/wiki/decisions.md#d072)):

1. **Before choosing an approach,** write a short draft of each real alternative in `target/` and run `checks/vision compare A.md B.md`. Show Ben the one that fits best and what the other one broke.
2. **After writing the LLD, and after each change to it,** run `checks/vision review NN`. It sends the design, without your answers, to TypeSafe's Jev. Jev compares it with the rules above, each architecture rule in this file and each decision in force about the engine, and the result is saved in `docs/reviews/`. A new decision reopens every design.
3. `conflicts` means that the design probably breaks the rule or decision. Find the cause and fix the design, never the number. If Jev is wrong, make the question in `checks/vision_questions.toml` clearer and run `checks/vision calibrate`; every known case must still be right.
4. Tell Ben about each `unsure` that you cannot settle from the documents when you show him the design.
5. Without a key the tool stops. Ask Ben to run `checks/vision key`. Never ask for the key in chat, print it or write it to a file here.

When Ben corrects a design, add or sharpen a rule here, a question and a case with his correction, in the same change. Every open design must then pass again.

## Architecture summary

- **Kernel crates:** `eng-core` (runtime, ECS, scheduler, events, errors) and `eng-brick` (the runtime's brick import: contract, manifests, registry, dependency and capability resolution, control bus).
- **Outside the kernel:** `eng-scene` (text scenes and prefabs, JSON schemas), `eng-assets` (loading, watching, hot reload, packing), `eng-control` (command set, JSON-RPC, MCP), `eng-gpu` (`wgpu` session custody, `GpuAccess` handoff, frame bookkeeping), `eng-platform` (`winit`, input, audio device). `eng-cli` is the shell (`eng`).
- **ECS:** use standalone `bevy_ecs` in `eng-core`. Do not depend on full Bevy.
- **ECS adapter layer (Option B):** Bevy stores entities and runs schedules behind Marrow-owned types. Never expose Bevy types, queries or the world. A system can ask only for `Tick`, `Reader` and `Writer`. Only `eng-core::ecs::adapter` imports `bevy_ecs`. Pin it exactly and isolate upgrades to the pin, adapter and its tests. See [LLD 01a](docs/lld/01a-ecs-adapter.md).
- **Brick contract:** each brick has a `brick.toml` declaring name, version, `provides` (capabilities), its systems and their order, events, and controls. It never names another brick; only the game orders bricks against each other. A host write control validates typed parameters and queues the brick's declared event for its assigned tick. Bricks cannot call controls ([D043](docs/wiki/decisions.md#d043)).
- **Rendering:** the first renderer brick, `render-retro`, draws low-resolution 2D sprites and tilemaps and low-poly PS1/PS2-style 3D in one pipeline, into a small offscreen target (for example 320x180 or 320x240) upscaled by a whole number with nearest-neighbour sampling. It covers 2D games, 2.5D side-scrollers and simple 3D platformers. It is swappable: a higher-end renderer can later provide the same `renderer` capability. Entities say what to draw by sending the renderer's events; only `eng-gpu` (device custody and frame bookkeeping) and renderer bricks (drawing calls) may call `wgpu` ([D064](docs/wiki/decisions.md#d064), [D065](docs/wiki/decisions.md#d065)).
- **System graph:** `eng graph` writes `graph.json`, a read-only HTML page and Mermaid text showing the kernel, the bricks a game uses, how they connect and each brick's status (planned, LLD written, in progress, implemented, tests passing or failing). Planned bricks get manifests with status `planned`, so the graph is also the development tracker.
- **Export:** `eng build --target windows|macos|linux|web` generates a runner that links exactly the bricks a game lists, packs assets, and builds per platform on native CI runners.

## Rules for brick code

- Work only through the brick's own systems and events. Never call a control or name or depend on another brick ([D036](docs/wiki/decisions.md#d036), [D043](docs/wiki/decisions.md#d043)).
- Never handle an entity or its values. Announce what happened and let the entity react. An entity's ID may appear in an event only to say who it is for.
- Events are immutable. An entity subscribes to events and changes only its own values, one step per tick ([D039](docs/wiki/decisions.md#d039), [D040](docs/wiki/decisions.md#d040)).
- A brick has no memory: no counters, lists, caches or statics. What must be remembered goes in an entity's values. A system may hold only fixed `Copy` constants.
- No global mutable state, no wall-clock time, no unseeded randomness.
- One brick, one crate. No imports from another brick's internals.

## Guardrails, not reviews

We follow Lauren Tan's (@poteto) approach: trust comes from constraints, not from humans reading every diff.

- Before editing, read [Rust development and failure prevention](docs/rust-guardrails.md) and the relevant LLD. Identify the invariant at risk and the check that protects it. This applies to changes to the development workflow and agent instructions too.
- During each change, run the narrowest relevant check. For Rust, start with `cargo check -p <package> --all-targets` and the affected test or lint. For instructions, exercise the documented commands and check that local and CI guidance agree.
- On failure, reproduce the cause, fix it and rerun the original command. If an existing check caught the mistake early, reuse it. If protection is missing, add it with the fix and demonstrate both the rejected and allowed cases. Never weaken a gate just to pass.
- When an agent makes the same mistake twice, fix it with API design, a type or a lint, in that order of preference. A note in this file is the last resort.
- Custom lints live in this repo and run with Dylint. Every lint message names the correct replacement and where it lives, so the agent can fix the code in the same turn.
- Design wrong options out: if something should never happen, make it unrepresentable in the types or unreachable through the API.
- Do not leave workaround comments or dead code; agents copy patterns they see. Delete instead.
- Lints that keep firing are candidates for the Narrow framework, where the API can make the mistake impossible.
- When a workflow changes, update the instructions and verification entry point in the same change. Keep this file authoritative; agent-specific instructions must not weaken it.

| Rule | Enforced by |
| --- | --- |
| When the project root is missing, `asset.pack` must return `project.not_found` both offline and in a paused session. | [`live_and_offline_pack_report_a_missing_project_root`](tools/eng-control/tests/assets.rs) |

## How we build

Ben's aba-b stack runs the work: `aba-b-mode` picks one of six phases and opens the skills that fit ([D085](docs/wiki/decisions.md#d085)). This file wins over the stack.

| Phase | Use | Result |
| --- | --- | --- |
| 1. Brainstorming | `aba-b-mode` playbook 1, `keep-us-honest` | Direction only. The vision is this file and the HLD; there is no VISION.md, story map or roadmap. An idea that conflicts with the mission or principles stops |
| 2. Blueprint | `aba-b-mode` playbook 2, `blueprint` | The LLD in `docs/lld/`, with its [vision check](#vision-check) answered and `checks/vision review` passed, then small, testable tasks in `docs/plans/`. **Ben approves both together.** |
| 3. Build | `aba-b-mode` playbook 3, `test-driven-development`, `executing-plans` | A failing test before each behavior change, and `bash checks/verify.sh` before each commit |
| 4. Break | `aba-b-mode` playbook 4, `break-it`, `blast-radius` | A fresh agent tries to break the work — for risky work, an impact check runs first. Every problem it reports is one it can show, and each one is fixed or answered before the merge |
| 5. Merge | `aba-b-mode` playbook 5, `merge-page` | One page of evidence in the sections of this repository's PR template. **Ben approves the merge.** |
| 6. Learn | `aba-b-mode` playbook 6 | The root cause, the same mistake hunted elsewhere, and a guardrail if one was missing. For a bug found before the merge, this happens in the same PR |

- A change small enough to show whole in one message needs no LLD or plan. Show it to Ben and get his yes.
- Create the branch before writing the LLD. The LLD and plan merge with the step's first PR.
- Designs go in `docs/lld/` and plans in `docs/plans/NN-topic.md`, numbered like the LLD.
- No skill removes an approval above. If a choice made while building would change the approved LLD, the plan or an open decision, stop and ask Ben. Log other lasting choices in the [decision log](docs/wiki/decisions.md). Never offer or run a local merge into `main`; finish with a PR.
- Write the failing test first, even where a skill would skip it.
- Build in the main session. Break uses a fresh agent; use other subagents only when Ben asks. For a change that adds `unsafe` or alters the kernel's public API, suggest `interrogate`, which runs several.
- `.devin/config.json` pins the aba-b stack for Devin. Upgrade it in its own PR. In another agent, use `.process/` or install the same version; if you cannot, follow the table by hand and say so.
- The whole process is portable ([D063](docs/wiki/decisions.md#d063)): `tools/process/` is tracked (the process document and the sync script), and `bash tools/process/sync.sh` generates `.process/` — a gitignored copy of the pinned stack plus the process files, carryable to other projects. Run it in each fresh checkout or worktree. Read skills from `.process/` instead of a plugin cache only when `bash tools/process/sync.sh --check` passes; otherwise re-sync first. `.process/PROCESS.md` mirrors this workflow and this file wins where they differ; a workflow change updates both in the same change.

## Definition of done

Run `bash checks/bootstrap.sh` in each new checkout or worktree, and after toolchain changes. The lint tools live in that checkout's `target/`.
Run `bash checks/verify.sh` before committing and after any subsequent edits.
CI runs the same entry point. It covers workspace formatting, Clippy, Dylint,
dependency rules, positive and negative fixtures, Rust tests and doctests.
On Linux hosts without a GPU, offscreen GPU tests require a software Vulkan
driver (`mesa-vulkan-drivers` and `libvulkan1`, with `VK_DRIVER_FILES` set to
the lavapipe ICD manifest when needed, as CI does).
Also run the sample and visual checks below; the script does not yet run them.
Report failed, unavailable and pending CI checks separately from passes.
For new gaps or repeated mistakes, include the cause, permanent protection
and verification evidence in the PR. A change is done only when all required
checks pass locally and in CI:

- `cargo fmt --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo dylint --all` (project lints)
- `cargo test`
- `eng check` on every sample game
- `eng test` (assertions and golden frames) on every sample game, headless
- For anything visual, attach captured frames (`eng capture`) to the PR.

## Rules for working here

- Read the [development wiki](docs/README.md) and relevant [decision records](docs/wiki/decisions.md) before changing direction. Log every decision in the same change using the [record template](docs/wiki/contributing.md#record-every-decision). Preserve prior decisions, distinguish proposals from approvals, update affected pages and cite decision IDs in the PR.
- **Nothing is merged, deployed, published or released without Ben's written approval.** Open a PR and stop. Never push to `main`. Never publish crates, binaries or the web build.
- Work on a branch per change. Keep PRs small and focused on one LLD step.
- Follow the LLD for the area you are changing. If there is no LLD yet, write one and get it approved before writing code, except for the [small changes](#how-we-build) above.
- Do not decide an open decision silently. Ask.
- No `unsafe` without a comment explaining why and a test that covers it.
- No editor, no GUI tooling, no "temporary" debug UI in the kernel. Debug views are bricks.
- Errors and logs are JSON lines with a stable code, a message, file and line where relevant, and a `hint` that says what to change.

## Build order (LLDs)

An LLD number is assigned once and stays fixed, like a decision ID; when the order changes, the numbers do not move ([D087](docs/wiki/decisions.md#d087)).

Build in this order: kernel runtime (01, with 01a, the ECS adapter layer), brick system (02), control API and CLI (03), system graph view (04), scenes, prefabs and reflection (05), platform and GPU (06), the `render-retro` brick (07), input and record/replay (08), assets and hot reload (10), gameplay bricks (11: `collision`, `audio`, `tween`, `hud`, `debug`), testing harness (12), brick packaging and library (14), build and export (15).

Last and entirely optional, both in `narrow-lang`: the Narrow framework (09), then Narrow verification (13), which runs its checks in any game project. Nothing else in the engine needs them. After step 15 is done, decide from what the project taught us — mistakes that lints cannot stop, lints that keep firing — whether Narrow is worth building at all.

## Open decisions (ask Ben)

- Collision: our own light AABB and capsule, Rapier later.
- Brick library location: a git repo is the leaning choice.

## Glossary

- **Kernel:** the five parts every game needs: runtime, ECS, scheduler, events and errors. Knows no game features.
- **Brick:** a packaged, versioned set of systems with a `brick.toml`. It works only through events and remembers nothing.
- **Entity:** something in the game that holds its own values, subscribes to events and changes only itself. A game defines the kinds; the runtime creates them.
- **Event:** a fact that a brick or an entity announces. It never changes and arrives on the next tick. Only `draw`, which is outside every tick, reads what the latest tick sent.
- **Capability:** a named slot a brick provides (`renderer`, `physics`); one provider per game.
- **Control:** a named, typed command the host can call to send a brick's event.
- **Narrow:** the framework from `narrow-lang`: plain Rust with this project's guidelines and guardrails built in. Optional and last.
- **Graph:** the read-only system graph from `eng graph`.

## References

- Design doc (research and HLD): https://claude.ai/artifact/WMgyoHofSutdW8gwvxAxGH
