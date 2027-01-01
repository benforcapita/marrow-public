# Marrow decision log

[Wiki home](../README.md) | [Development trace](traceability.md) | [How to add a decision](contributing.md#record-every-decision) | [Open questions](../README.md#decisions-for-ben)

This is the history of choices, not a feature checklist. The first entries
were reconstructed from the project rules, Ben's direction and the code.
**Accepted** describes direction. **Implemented** describes a choice in
the code without implying separate approval. See [tasks](../TASKS.md) for progress.

| Area | Decisions |
| --- | --- |
| Product | [Kernel and bricks](#d001), [Five-part kernel](#d017), [Default bricks and order](#d020), [Responsiveness first](#d024), [Agent interface](#d002), [LLD 03 approved](#d056), [LLD 04 approved](#d057), [LLD 05 approved](#d058), [Schema, loader and prefab grammar agree](#d060), [Renderer](#d004), [MIT license](#d054), [Narrow optional and last](#d087), [Narrow is a framework](#d088) (replaces [D003](#d003)) |
| ECS | [Backend](#d005), [Option B](#d006), [System parameters](#d019) |
| Bricks | [Independent systems](#d036), [Entity creation](#d037), [Entities change themselves](#d039), [One step per tick](#d040), [Built into the API](#d041), [No memory in bricks](#d042), [LLD 02 approved](#d043), [Linking](#d044), [Host controls](#d045), [Resolver](#d038), [Same-phase order](#d030), [Manifest and resolution](#d031), [Typed control bus](#d032), [Shared infrastructure only](#d033), [Manifest parsing](#d034), [No self-send](#d049), [Known targets, no brick names](#d050), [Settings are entities](#d055) |
| Runtime | [Host errors](#d059), [World restore](#d062), [Kinds spawn by name](#d079), [Time](#d007), [Randomness](#d018) (replaces [D008](#d008)), [Phases](#d021), [Separate ticks](#d027) (replaces [D022](#d022), [D023](#d023), [D025](#d025)), [Events](#d009), [Event timing](#d028) (replaces [D026](#d026)), [Scheduling](#d010), [Failures](#d011), [CLI](#d012), [Plain-value events](#d048), [Newest-event drawing](#d080) (replaces [D051](#d051)), [Changed scenes need a new world](#d091), [Recordings keep their packs](#d098) |
| Development | [Testing suite](#d029), [Guardrails](#d013), [Toolchains](#d014), [Dependency checks](#d015), [Wiki](#d016), [Conversation record](#d035), [Build workflow](#d046), [Tight gates](#d047), [Real test bricks](#d052), [Lint overrides and aliases](#d053), [Non-UTF-8 directory escaping](#d061), [Vendored dev process](#d063), [Review mistakes as checks](#d067), [Designs answer the vision](#d070), [Independent design review](#d072), [Tool-sent keys count](#d074), [Links that outsiders can open](#d078), [The aba-b stack](#d085), [A faster mutation gate](#d086), [One test program for four more crates](#d089) |
| Platform | [GPU handoff](#d064), [LLD 06 approved](#d065), [Repeated device loss limit](#d066), [Renderer content and capture](#d068), [Entities tell the renderer](#d069), [LLD 07 approved, then restarted](#d071), [Restarted LLD 07 approved](#d073), [Maps and sizes in 3D](#d075), [2D and 3D stay one brick](#d076), [Number limits and leaning sprites](#d077), [A brick maps keys](#d081), [LLD 08 approved](#d082), [Entities receive drawing commands](#d083), [A click keeps its place](#d084), [Published content revisions](#d090), [Items named by manifest ID](#d092), [Own pack format](#d093), [PNG reader crate](#d094), [glTF reader crate](#d095), [WAV sound files](#d096), [Polling file watcher](#d097), [LLD 10 approved](#d099) |

## D001

- **Title:** Keep game features in swappable bricks
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** Ben's mission and [project rules](../../AGENTS.md#design-principles-in-priority-order).
- **Decision:** Marrow is a general-purpose Rust engine. A game selects versioned bricks and one provider per capability. Start with statically linked native bricks.
- **Why:** Hard-coding game systems would grow the kernel and couple unrelated games. Static registration avoids a dynamic Rust ABI.
- **Impact:** Changing native providers requires a rebuild. Test swaps through declared interfaces, never imports of another brick's internals.

## D002

- **Title:** Use a single command set instead of an editor
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** [Project rules](../../AGENTS.md) and [control design](../lld/03-control-api.md).
- **Decision:** CLI, JSON-RPC and MCP expose the same operations. Agents inspect JSON or captured frames. The system graph is read-only.
- **Why:** Separate editor and automation paths drift. Agents need reproducible commands, not UI navigation.
- **Impact:** A new operation needs one handler and transport parity tests. The live transports are planned, not yet available.

## D003

- **Title:** Separate the Narrow compiler from the runtime
- **Recorded:** 2026-12-21
- **Status:** Superseded
- **Source:** Ben's 2026-12-20 [two-project decision](../hld/marrow-mvp.md) and [toolchain design](../lld/00-architecture.md).
- **Decision:** Build Rust bricks first. `narrow-lang` owns the checked intermediate representation, development interpreter and Rust generation. Marrow hosts development and coordinates release builds.
- **Why:** Development needs fast reload; exported games should not carry a compiler or interpreter. Cargo and rustc already build native executables.
- **Impact:** Compare state and frames across both back ends. Inspect release dependencies and packaged files for development tools. Superseded on 2026-12-31 by [D088](#d088): Narrow is a framework in plain Rust, so there is no compiler to separate. Two parts carry over: Rust bricks come first, and an exported game holds no development tool.

## D004

- **Title:** Start with one replaceable retro renderer
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** [Architecture rules](../../AGENTS.md#architecture-summary) and [renderer plan](../lld/07-render-retro.md).
- **Decision:** `render-retro` will share one virtual target across sprites, tilemaps and low-poly 3D. Only renderer bricks issue GPU calls.
- **Why:** One small target supports 2D, 2.5D and simple 3D without three pipelines or a mandatory GPU for headless simulation.
- **Impact:** Capture before integer upscaling. Keep renderer-specific data out of game code. This does not choose the first sample game.

## D005

- **Title:** Use standalone `bevy_ecs`
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** Ben selected standalone ECS on 2026-12-21; [architecture](../lld/00-architecture.md).
- **Decision:** Use Bevy's ECS for storage, queries and scheduling. Marrow owns the loop. Do not depend on full Bevy.
- **Why:** A custom ECS duplicates mature machinery. Full Bevy brings higher-level engine choices into the kernel.
- **Impact:** The private adapter absorbs upgrade work. The dependency check rejects full Bevy even under a renamed import.

## D006

- **Title:** Option B: wrap brick-facing ECS boundaries
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** Ben chose Option B on 2026-12-21; [LLD 01a](../lld/01a-ecs-adapter.md).
- **Decision:** Use Marrow types and declared reads and writes. Preserve familiar query semantics, with no raw world or Bevy types in the public API. Add operations as bricks need them.
- **Why:** Re-exports would expose backend changes. An independent query engine would duplicate Bevy's work.
- **Impact:** Keep imports inside the adapter. Test read-only bindings and undeclared access in step 02. The exact query syntax is not settled by this decision. On 2026-12-23 [D041](#d041) removed queries from the public API. The private backend stays.

## D007

- **Title:** Measure simulation time in fixed ticks
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [Runtime contract](../lld/01-kernel-runtime.md) and [runtime loop](../../kernel/eng-core/src/runtime.rs).
- **Decision:** Count completed ticks at 60 Hz. Start at zero, run startup once and use the same path for one step and a batch. Reject overflow before any mutation.
- **Why:** Wall-clock time and accumulated floating-point deltas make runs harder to reproduce.
- **Impact:** A 120-tick run represents two simulation seconds, not a delay. Test batch equivalence and overflow at the counter limit.

## D008

- **Title:** Give every world one seeded SplitMix64 stream
- **Recorded:** 2026-12-21
- **Status:** Superseded
- **Source:** Generator and reference vectors in `kernel/eng-core/src/rng.rs`, since removed ([trace](traceability.md#06-follow-one-tick)).
- **Decision:** Use wrapping 64-bit arithmetic, seed once and expose draws only in simulation callbacks.
- **Why:** A fixed algorithm avoids an extra dependency and platform entropy. Global state would couple independent runs.
- **Impact:** Draw order matters. Check the known seed-zero vector and interleaved worlds. A sequence change requires a replay compatibility decision. Superseded on 2026-12-22 by [D018](#d018): not every game needs random numbers.

## D009

- **Title:** Deliver typed events on the next tick
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [Event store](../../kernel/eng-core/src/events.rs) and [worked example](kernel.md#example-two-readers-one-event).
- **Decision:** Swap current and pending batches at tick start. Preserve emission order and allow every reader to see the same immutable batch.
- **Why:** Immediate delivery depends on registration order; destructive reads starve later readers.
- **Impact:** Simulation events have one tick of latency. Test multiple readers and expiry. External input staging is a separate step 08 concern. [D028](#d028) confirms next-tick delivery for every phase and adds drawing.

## D010

- **Title:** Freeze registration and explicitly order systems
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [Builder](../../kernel/eng-core/src/runtime.rs) and [scheduler adapter](../../kernel/eng-core/src/ecs/adapter.rs).
- **Decision:** Consume the builder at initialization. Run startup, fixed-update and read-only update slots with ordered single-threaded schedules.
- **Why:** Single-threaded execution alone does not define order. Mutable presentation could change the simulation between captures.
- **Impact:** No parallel scheduling yet. Reject conflicting unordered writers and compare seeded traces with schedule shuffling enabled. On 2026-12-22 [D019](#d019) replaced registration order with explicit order and [D021](#d021) replaced the two per-tick slots.

## D011

- **Title:** Stop on the first failed callback
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [Runtime errors](../../kernel/eng-core/src/error.rs) and [failure tests](../../kernel/eng-core/tests/kernel.rs).
- **Decision:** Skip subsequent callbacks, do not count the failed tick and reject further steps. Report slot, ordinal, attempted tick and cause.
- **Why:** Earlier writes may already be visible. Retrying a partially applied tick is unsafe without rollback.
- **Impact:** Restart after a callback failure. A rejected oversized batch is different: it did not mutate state and a smaller request can proceed. [D019](#d019) replaced the ordinal with the system name on 2026-12-22.

## D012

- **Title:** Keep the first CLI bounded and machine-readable
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [CLI](../../tools/eng-cli/src/main.rs) and [process tests](../../tools/eng-cli/tests/headless.rs).
- **Decision:** Require `run --headless --frames N`, default the seed to zero and distinguish frame and seed types. Use `serde_json` in the CLI only. Exit 0 for success, 1 for runtime or output errors and 2 for invalid arguments.
- **Why:** A bounded run is easy to automate. Separate stdout and stderr let agents consume the result without parsing logs. A serializer escapes invalid input reliably.
- **Impact:** Check exact output, invalid flags and failed writes. Live sessions belong to the later control layer. [D018](#d018) removed the seed flag and report field on 2026-12-22.

## D013

- **Title:** Build failure prevention into every change
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** Ben's development-cycle direction and [Rust guardrails](../rust-guardrails.md).
- **Decision:** Investigate each failure. Reuse checks that already work. Close gaps through API design, types, lints or executable tests, including for tooling and instructions.
- **Why:** Reminders alone do not prevent repeat errors. A new lint for every compiler message would duplicate existing protection.
- **Impact:** Keep rejected and valid cases together. Run the same verification command locally and in CI. A missing lint library must fail the check.

## D014

- **Title:** Isolate the nightly lint toolchain
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [Stable pin](../../rust-toolchain.toml), [nightly pin](../../lints/rust-toolchain.toml) and [bootstrap script](../../checks/bootstrap.sh).
- **Decision:** Keep Rust 1.97.1 for the engine. Use nightly-2026-11-12 for Dylint 6.7.0 and compiler-private checks.
- **Why:** Dylint 6.7 needs Rust 1.98 or later and the plugin uses compiler internals. A separate pin avoids moving game builds to nightly.
- **Impact:** Developers need two toolchains for verification. Test upgrades against both the real workspace and lint fixtures.

## D015

- **Title:** Pin and check the ECS dependency
- **Recorded:** 2026-12-21
- **Status:** Implemented
- **Source:** [Workspace pin](../../Cargo.toml), [core features](../../kernel/eng-core/Cargo.toml) and [verification](../../checks/verify.sh).
- **Decision:** Pin `bevy_ecs` to 0.20.1 with defaults off and `std` enabled. Add `debug` for test shuffling only. Check resolved dependencies and deny exported private types.
- **Why:** A manifest text search misses renamed dependencies. A dependency graph alone misses types in public signatures.
- **Impact:** Upgrades are deliberate. The graph and public API checks do not by themselves police every private import within `eng-core`.

## D016

- **Title:** Keep the development wiki and decision history in Git
- **Recorded:** 2026-12-21
- **Status:** Accepted
- **Source:** Ben requested a development wiki and a record of every decision; [contributor workflow](contributing.md).
- **Decision:** Version the wiki alongside the engine. Record each decision with its source, reason and impact in the same change. Preserve replaced decisions.
- **Why:** A new contributor should be able to reconstruct a choice without access to chat history or an external workspace.
- **Impact:** Every PR identifies the relevant decisions. Link and record checks can catch broken documentation, but the author must identify decisions that have not been written down.

## D017

- **Title:** Keep only five parts in the kernel
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben's direction on 2026-12-22; [project rules](../../AGENTS.md#design-principles-in-priority-order).
- **Decision:** The kernel holds only what every game needs: the runtime (ticks, running systems and scripts, importing bricks), the ECS (entities), the scheduler, events and errors. State management is a brick if a game needs it.
- **Why:** The earlier rules also listed scenes, assets, the command interface and the platform layer. Not every game needs them, and a larger kernel works against the lightest possible engine.
- **Impact:** Refines [D001](#d001). The ECS adapter offers bricks no resource store. Each later LLD must say whether its part is a brick or a tool. [D019](#d019) and [D027](#d027) build entities and components; choosing bricks from a file is still step 02. On 2026-12-23 [D042](#d042) ruled out a state management brick: all state is in entities.

## D018

- **Title:** Make seeded random numbers a stateless brick
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben on 2026-12-21: "the random seed should not be in the kernel", and on 2026-12-22 that the seed should keep no state ([trace](traceability.md#11-the-five-part-kernel)). The original design is at `a91f8f9`, in `docs/lld/11f-seed-manager.md`.
- **Decision:** Replace [D008](#d008). The `seed-manager` brick calculates each number from the seed, tick, a label and an index. Remove the seed from the runtime, run report and CLI. The exact calculation is an implementation choice.
- **Why:** A shared generator needs stored state, and any new brick that draws from it shifts every other brick's numbers.
- **Impact:** Numbers differ from the D008 sequence; no recordings existed. Repeating a label and index in one tick repeats the number. Supersedes PR 4, closed unmerged, which planned a stored generator under its own number D017. [D033](#d033) removes the early implementation and supersedes the plan to wire it up in step 02; randomness remains outside the kernel.

## D019

- **Title:** Connect bricks through system parameters
- **Recorded:** 2026-12-22
- **Status:** Implemented
- **Source:** Ben asked on 2026-12-22 to bring the kernel up to its five parts; [how it works](kernel.md) and [kernel tests](../../kernel/eng-core/tests/kernel.rs).
- **Decision:** A system asks for `Query`, `Entities`, `Reader`, `Writer` and `Tick` as parameters, and that is its declared access. `import` adds a brick under a name. Systems that share data need an explicit order, or the game does not start. Every kernel failure is one `RuntimeError` with a code, message and hint.
- **Why:** The first kernel passed every system one shared context, so it had no entities, could never detect a missing order and named systems only by number. Declaring access separately from use would let the two drift.
- **Impact:** Refines [D006](#d006) and replaces registration-order scheduling in [D010](#d010). [D027](#d027) sets when entities appear and disappear, and adds `View` for looking. Systems may capture settings such as a seed. The exact names are open to change in step 02. On 2026-12-23 [D036](#d036) and [D037](#d037) ruled out bricks that handle components or create entities. [D041](#d041) removed `Query`, `View` and `Entities`; the rest of this record holds. On 2026-12-24 [D055](#d055) removed settings: systems may capture only fixed constants.

## D020

- **Title:** Offer default bricks and a default order, never require them
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben's direction on 2026-12-22, after comparing the kernel with [Unity's event function order](https://docs.unity3d.com/Manual/execution-order.html); extends [D001](#d001).
- **Decision:** Keep bricks modular. Marrow provides default bricks and a recommended execution order, which includes the phase each default brick runs in. During import, users accept the defaults or choose their own bricks and assign their phases and order. The kernel runs the chosen schedule.
- **Why:** Defaults give a working game quickly without every user designing a schedule. Fixing them in the kernel would restrict which bricks fit and how a game combines them.
- **Impact:** Defaults live outside the kernel, which must not favour them over a user's choice. Partly built: a brick recommends a phase and order in code, and a game changes either with `adjust`. There are no default bricks yet, and no choice from a file. Data that two systems share still needs some order, but the game picks it. Test one game with the defaults and one with a replaced brick once defaults exist. Still [open](../README.md#decisions-for-ben): ordering within a phase and the default brick list. Ben will decide the default list after work on bricks starts.

## D021

- **Title:** Split each tick into prepare, simulate and react, with a separate draw
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben accepted the suggested structure on 2026-12-22, after comparing the kernel with [Unity's event function order](https://docs.unity3d.com/Manual/execution-order.html).
- **Decision:** Every tick runs three phases in order: `prepare`, `simulate`, `react`. `draw` is separate from the tick and can only read. Each brick comes with a recommended phase, but users can choose or change it, as [D020](#d020) says. A brick uses only the phases it needs, or none.
- **Why:** With one changing slot, bricks can only be ordered by naming each other. Shared phases give a common order without that, for example input before movement and movement before damage. Keeping drawing outside the tick means it cannot change the game.
- **Impact:** Built. Replaces the `fixed_update` and `update` slots in [D010](#d010); `startup` stays. `step` and `run` never draw: the host calls `draw`. The kernel does not enforce a recommended phase, but a system that changes the game cannot run in `draw`. Not settled here: ordering within a phase, the default brick list and how often a window calls `draw`. See [D027](#d027) for entity changes and [D028](#d028) for events.

## D022

- **Title:** Create entities immediately, like Unity's Instantiate
- **Recorded:** 2026-12-22
- **Status:** Superseded
- **Source:** Ben's direction on 2026-12-22 to copy classic GameObject creation, not DOTS command buffers. Unity's [Instantiate](https://docs.unity3d.com/ScriptReference/Object.Instantiate.html), [Awake](https://docs.unity3d.com/ScriptReference/MonoBehaviour.Awake.html) and [Start](https://docs.unity3d.com/ScriptReference/MonoBehaviour.Start.html) pages, read the same day.
- **Decision:** Creating an entity returns it at once, with its components, and the system that created it can use it straight away. It exists in the same tick, so one created in `prepare` is seen in `simulate`. When other systems first run on it is a separate scheduling question.
- **Why:** It is the behavior Unity users know. Unity returns the finished clone and calls `Awake` and `OnEnable` if it is active. `Start` comes later, before the object's first update. Marrow has no per-object callbacks: the components passed at creation do the job of `Awake`, and systems do the rest.
- **Impact:** Built: `spawn` returns the ID and the components, which the creator can read and change until it creates another entity or ends. Unity's pages do not say whether a new object gets its first `Update` in the same frame, or promise when it is first drawn, so neither can be copied. [D027](#d027) settles when others see it and when they may act on it. Copying an existing entity, as Instantiate does, belongs to [prefabs](../lld/05-scenes.md). On 2026-12-23 [D037](#d037) moved creation to the runtime, so there is no creator to use the entity at once. Superseded by [D037](#d037) and [D041](#d041).

## D023

- **Title:** Remove entities within the same tick
- **Recorded:** 2026-12-22
- **Status:** Superseded
- **Source:** Ben's preference on 2026-12-22, accepted the same day with [D025](#d025). First stated before [D022](#d022) chose Unity's behavior for creation only; Unity's [Destroy](https://docs.unity3d.com/ScriptReference/Object.Destroy.html) page.
- **Decision:** Removing an entity takes effect in the same tick, so later phases no longer see it.
- **Why:** Later phases should not act on something already removed.
- **Impact:** Superseded on 2026-12-22 by [D027](#d027): something could already have acted on the entity earlier in that tick. This differs from Unity, where removal always waits until after the current `Update` loop but happens before rendering. Copying that would keep an entity removed in `prepare` visible in `simulate` and `react`.

## D024

- **Title:** Prefer responsiveness over throughput when they conflict
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben's stated priority on 2026-12-22, while discussing the [open timing questions](../README.md#decisions-for-ben).
- **Decision:** When a design choice trades one against the other, choose the one that shows the result of an action sooner, even if less work fits in each tick.
- **Why:** Ben wants games built on Marrow to feel polished, with action and rendering as fast as possible.
- **Impact:** Applies only where the two conflict; it does not excuse avoidable cost or weaken determinism. State the delay and the cost of each option, measured where possible. It does not override the timing rules in [D027](#d027) and [D028](#d028).

## D025

- **Title:** Apply entity changes together at the end of each phase
- **Recorded:** 2026-12-22
- **Status:** Superseded
- **Source:** Ben accepted the recommended timing on 2026-12-22, weighed with [D024](#d024).
- **Decision:** Entities created or removed in a phase change for everyone else when that phase ends. The creator can use its new entity at once ([D022](#d022)). Later systems in the same phase and queries already running do not see the change. `draw` includes changes made in `react` the first time it runs after that tick.
- **Why:** Every system in a phase works from the same entities, so bricks that create them need no order against bricks that only read them. Showing changes within the phase would be sooner, but would force bricks to name each other. Creating in an earlier phase gives the same speed.
- **Impact:** Superseded on 2026-12-22 by [D027](#d027), which keeps the end-of-phase moment for seeing changes but moves acting on a new entity, and removal, to the next tick. An entity created in the wrong phase loses a tick, about 17 ms, so recommended phases matter. Two systems can act on the same entity before it is removed, so bricks must count a kill once. In a test on an M1 Pro, 1,000 creations and removals took 129 microseconds in one batch and 131 in three. Test each phase boundary, a running query, removal and `draw` after `react`.

## D026

- **Title:** Let later phases read events in the same tick
- **Recorded:** 2026-12-22
- **Status:** Superseded
- **Source:** Ben accepted the recommended timing on 2026-12-22, weighed with [D024](#d024); replaces the next-tick rule in [D009](#d009).
- **Decision:** When a phase starts, its readers get every event sent since that phase last started. A hit sent in `simulate` reaches `react` and `draw` without waiting a tick. A reader in the same or an earlier phase gets it on the next tick.
- **Why:** Today a hit in tick 1 causes damage in tick 2 and score in tick 3. Delivering at phase starts removes that wait for later phases and stays repeatable, because the moment never depends on the order of bricks within a phase.
- **Impact:** Never built. Superseded on 2026-12-22 by [D028](#d028): Ben wants a reaction on a different tick from its hit. Every reader still sees each event once, in the order sent. A run that never draws must discard events kept for `draw`. The public article says "on the next tick" and will need an update. Test all phase pairs, two readers, several ticks between draws and a run with no drawing.

## D027

- **Title:** Keep an entity's creation, interaction and removal on separate ticks
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben's direction on 2026-12-22: an entity is created on tick A, shot on a later tick B and removed on a later tick C. Built in the entity adapter and checked by the [kernel tests](../../kernel/eng-core/tests/kernel.rs).
- **Decision:** Seeing an entity and acting on it are different. **Creation:** the creator uses the new entity at once. When the phase ends everyone can see it with `View`, and drawing shows it that tick. `Query`, for acting on entities, finds it from the next tick. **Removal:** a system asks for it. When that phase ends the entity leaves `Query`. It is gone before the next tick starts, so nothing acts on it in the tick it is removed. Later systems in the same phase and queries already running notice neither change.
- **Why:** Removing it in the asking tick would break the rule, because an earlier phase may already have acted on it. Waiting for the tick boundary is the only moment that is always safe. Two parameters make the safe choice the default: a brick has to ask for `View` to notice an entity it may not touch.
- **Impact:** Replaces [D023](#d023) and [D025](#d025). A new entity first moves one tick after it appears, and a dying one is drawn once more, each about 17 ms. `despawn` returns `true` only for the first request, so a brick counts a death or score once however many hits arrive. The kernel cannot stop a brick from using `View` to choose a target, so bricks must pick targets with `Query`. On an M1 Pro the rule adds nothing measurable to moving entities. A tick with 10,000 movers, 1,000 creations and 1,000 removals takes about 0.33 ms, up from 0.20 ms. On 2026-12-23 [D037](#d037) moved creation to the runtime. The separate ticks still hold. `Query` and `View` are gone ([D041](#d041)): an entity reacts from the tick after its creation, and handles nothing after it leaves. Since [D069](#d069) an entity is drawn from the first tick in which it asks for it, which is the one after its creation. Since [D080](#d080) an entity that leaves in a reaction is missing from the picture of that same tick, so a dying one is no longer drawn once more.

## D028

- **Title:** Read every event on the next tick, and draw it once
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben's direction on 2026-12-22 that a hit reaction falls on a different tick from the hit; built in the [event store](../../kernel/eng-core/src/ecs/adapter/system.rs).
- **Decision:** An event sent in any phase reaches every phase of the next tick, never a later phase of the same tick. Drawing gets each event once, after it has arrived, however many ticks or drawings pass. Since [D080](#d080) that last sentence no longer holds: drawing is outside every tick and reads what the latest tick sent.
- **Why:** The hit and its reaction stay separate and repeatable in every phase, so moving a brick to another phase never changes which tick it reacts in. Drawing follows the same rule, so a hit sound and the damage it causes appear together.
- **Impact:** Replaces [D026](#d026) and keeps [D009](#d009). Each step in a chain costs a tick: hit, then damage, then score. The rule covers events only: a brick that writes another entity's component directly takes effect in the same tick, so send hits as events. On 2026-12-23 [D040](#d040) confirmed this and extended it to entities. [D041](#d041) removed the direct writes this record warns about. The drawing half of the decision and its "sound and damage appear together" promise no longer hold: [D051](#d051) supersedes it on 2026-12-24 — a draw system reads the events of the latest tick, the same batch the tick's phases read, however often the host draws — two drawings of one tick match, a frame does not depend on earlier drawings, and the store keeps one tick, so a run without a screen piles nothing up and no bookkeeping tracks what drawing consumed. Built in PR C of [plan 02](../plans/02-close-the-gaps.md). The next-tick delivery half stands. On 2026-12-30 [D080](#d080) replaced [D051](#d051): a draw system reads the events sent during the latest tick, so it is the one reader that does not wait for the next tick.

## D029

- **Title:** Test the kernel through a suite of test bricks
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben's direction on 2026-12-22; [testing suite](kernel.md#the-testing-suite).
- **Decision:** Scenarios that test the kernel are built from bricks in their own `testing-suite` folder, such as a weapon and a health brick. Every test brick supports the testing environment, and all scenario checks live in one `checker` brick.
- **Why:** The kernel exists to connect bricks, so their interaction is the most realistic test of it. Checks inside a brick also use the kernel the way a game does.
- **Impact:** One crate per brick, checked so that no test brick imports another. Bricks log what they do outside the kernel, so a broken kernel cannot hide it. Small tests of a single rule stay in `eng-core`. These bricks are not the default bricks, whose list is still [open](../README.md#decisions-for-ben). On 2026-12-23 [D041](#d041) turned health and score from bricks into entities, and the checker now also reviews the log after the game.

## D030

- **Title:** Require explicit conflicting order and break independent ties by name
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben merged PR 6 and confirmed approval of [LLD 02 ordering](../lld/02-brick-system.md#resolution-and-order) in chat.
- **Decision:** Keep explicit same-phase ordering for actual conflicts. After checking that order, choose the next ready system by brick name, then system name.
- **Why:** Unspecified nonconflicting order is simpler but gives up a stable full trace. Breaking conflicts by name would let a rename change gameplay and hide missing configuration.
- **Impact:** Preserves the conflict guard from [D019](#d019) and game overrides from [D020](#d020). Test both an unconfigured conflict and reproducible plans and traces after shuffling inputs. Built on 2026-12-23: the [scheduler](../../kernel/eng-core/src/ecs/adapter.rs) checks for missing orders first and applies the names after that. Tests compare the plan with what the kernel runs, for several import orders.

## D031

- **Title:** Resolve explicit brick selections against linked manifests
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben merged PR 6 and confirmed approval of the [LLD 02 manifest and registration contract](../lld/02-brick-system.md#manifests-and-registration) in chat.
- **Decision:** Use `brick.toml` for contracts and defaults and `game.toml` for exact versions, selection and overrides. Resolve requirements against selected linked bricks and reject conflicts or cycles before startup. Bind declared config, schemas and access to native types.
- **Why:** Explicit selections make runs easy to reproduce without a package solver or dynamic loader. Dependency edges describe interfaces, not the schedule.
- **Impact:** Provides typed per-run config for any selected brick and leaves package compatibility and distribution to step 14. Exercise version, provider, config and access failures in native fixtures. On 2026-12-23 [D036](#d036) removed requirements between bricks and [D038](#d038) removed them from the manifest. [D041](#d041) removed component schemas. On 2026-12-24 [D055](#d055) removed config from the contract: no defaults, overrides or typed config remain.

## D032

- **Title:** Route typed controls through one bus with a tick boundary for writes
- **Recorded:** 2026-12-22
- **Status:** Accepted
- **Source:** Ben merged PR 6 and confirmed approval of the [LLD 02 control bus contract](../lld/02-brick-system.md#control-bus) in chat.
- **Decision:** Bind calls by brick or resolved capability. Constrain reads to read-only bindings and execute writes from an ordered queue at the opening of the assigned tick.
- **Why:** A single handler works for native and later transport callers. A boundary avoids mutating a running schedule while keeping writes visible in the next assigned tick.
- **Impact:** Depends on declared access and matching signatures. Test provider swaps, read-only bindings, rejected calls and ordered writes; step 03 owns transport admission and pause/step behavior. On 2026-12-23 [D036](#d036) ruled out a brick calling another brick's control, and handlers that change components. The bus needs revising before it is built. [D043](#d043) approves the revised bus, in which a write control only sends an event.

## D033

- **Title:** Build shared brick infrastructure before individual bricks
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat after PR 6: "Delete it all together thus step is the general build infrastructure for the entire bricks system." ([trace](traceability.md#12-day-three-the-brick-system))
- **Decision:** Remove `seed-manager` altogether and defer it until work on the bricks themselves. [LLD 02](../lld/02-brick-system.md) covers only shared infrastructure, exercised with native test fixtures.
- **Why:** Seeded randomness is a feature of a brick, not part of the infrastructure every brick uses.
- **Impact:** Remove the crate, its design and all step 02 integration and checks specific to it. [D018](#d018) still keeps seeded randomness out of the kernel. Step 02 ships no production bricks.

## D034

- **Title:** Validate manifests in `eng-brick`
- **Recorded:** 2026-12-23
- **Status:** Implemented
- **Source:** [LLD 02 manifest contract](../lld/02-brick-system.md#manifests-and-registration) and the [manifest crate](../../kernel/eng-brick/Cargo.toml).
- **Decision:** Decode TOML with `serde` and the parsing features of `toml`. Validate local declarations and defaults while parsing; validate game and launch override values against the brick schema before returning typed config.
- **Why:** A maintained TOML parser handles syntax, duplicates and source locations; typed decoding rejects unknown manifest keys without adding parser dependencies to `eng-core`.
- **Impact:** Run `cargo test --locked -p eng-brick` to check the contract with generic fixtures. Linked bindings, dependency and capability resolution, scheduling and the control bus are separate work. On 2026-12-24 [D055](#d055) removed config: a manifest that declares settings is rejected, and no typed config is returned.

## D035

- **Title:** Record each working conversation, not only its decisions
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23: "everything in this conversation including my questions and the decisions with their reasonings should be part of a traceability and trackers" (spelling corrected); [day three](traceability.md#12-day-three-the-brick-system).
- **Decision:** Extend [D016](#d016). The trace also records Ben's questions and directions and what came of each. Decisions stay in this log, unresolved choices in the open list and work in the checklist.
- **Why:** The log keeps answers. Without the question that led to one, a new contributor cannot tell what was asked, what was only suggested and what is still unanswered.
- **Impact:** Each session updates the current day's section in the trace, in the same change as its work. Summarize faithfully and quote where the wording matters. Leave out secrets and unrelated projects. No check can detect a question nobody wrote down.

## D036

- **Title:** Bricks are independent systems that work through events
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23, while reviewing the [LLD 02](../lld/02-brick-system.md) gaps: "i dont want the bricks to handle any objects or components, entities are using the bricks not the other way around", "they are systems that export events that are getting used by event managers", "the system is modular and dependency free" and "every brick doesn't know anything about another brick, it can only use systems" (spelling corrected).
- **Decision:** A brick is a set of systems. It exports the events it uses, not its Rust types. It handles no objects or components, names no other brick and depends on none. Event managers use the events. Entities use bricks, never the reverse.
- **Why:** A brick that knows nothing outside itself can be added, removed or swapped without touching anything else.
- **Impact:** Ben says this was always the intent. The written rules and code had drifted from it: they gave bricks component queries, component schemas and requirements on other bricks. Corrects [D019](#d019), [D031](#d031) and [D032](#d032). [D038](#d038) enforces independence in the manifest and [D041](#d041) in the code. [D039](#d039) and [D040](#d040) settle how an event changes an entity, and when.

## D037

- **Title:** Only the runtime creates entities, through the ECS
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23, answering how a system should declare what it creates ([gap](traceability.md#gaps-found)): "the runtime is the one that call the ecs to create entities and registrate them with the bricks they are using, brick cannot create entities, so only one place can create entities".
- **Decision:** The runtime asks the ECS to create each entity and registers it with the bricks it uses. Bricks cannot create entities.
- **Why:** One place creates entities, so there is one place to check, order and trace. It also removes the question of declaring what a brick creates.
- **Impact:** Supersedes [D022](#d022) and refines [D027](#d027). Built in [D041](#d041): a brick that tries to define or create an entity does not compile.

## D038

- **Title:** Resolve a game's selection without dependencies between bricks
- **Recorded:** 2026-12-23
- **Status:** Implemented
- **Source:** Ben asked for the resolver on 2026-12-23; [resolver](../../kernel/eng-brick/src/resolve.rs), following [D036](#d036).
- **Decision:** `resolve` turns `game.toml` and the available manifests into a `Plan`: versions, merged config, one provider per capability and every system in order. A `brick.toml` that names another brick or a requirement is rejected. Only the game orders bricks against each other. The kernel exports its order check as `order`, and both use it.
- **Why:** LLD 02 had planned named requirements and a dependency-cycle check. Independent bricks need neither. A second copy of the order rules in `eng-brick` could drift from the kernel's.
- **Impact:** Removes `requires`, `after_bricks` and `cap:` references from `brick.toml`. The plan keeps the declared order apart from the [D030](#d030) tie-break, so a tie-break never hides a conflict. [D044](#d044) starts a game from a plan. The kernel runs systems in the order it shows. Run `cargo test --locked -p eng-brick --test resolve`. On 2026-12-24 [D055](#d055) removed merged config from the plan.

## D039

- **Title:** Events never change, and an entity changes only itself
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23, answering what changes an entity after a brick sends an event ([conversation](traceability.md#conversation)): "events are immutable, the ECS entity is the one that changes the values inside of it", for example "the event of move doesn't change the player, the entity subscribes to the event and changes its own position" (spelling corrected).
- **Decision:** An event is a fact that nobody can edit. An entity subscribes to the events it cares about and changes its own values in response. No brick, event manager or other entity changes them.
- **Why:** Each value has one owner, so there is one place to look when it is wrong. The same event can mean different things to different entities, and a brick needs no knowledge of either.
- **Impact:** Replaces the suggestion that an event manager applies the change. Completes [D036](#d036). Readers already get events as read-only. Built in [D041](#d041). Tests check that a hit changes only the entity it names.

## D040

- **Title:** An entity takes one step per tick
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23: "the change is one per tick at the end of the phase [...] the hit is a change, the subtraction of health is another tick, and the death is another tick, so hitting an enemy and killing it takes 3 ticks" (spelling corrected). Confirms [D027](#d027) and [D028](#d028).
- **Decision:** Each link in a chain of events takes its own tick, and a change takes effect at the end of the phase. A hit in tick 1 takes health in tick 2 and kills in tick 3.
- **Why:** Every step can be seen, replayed and tested on its own, and nothing depends on the order inside a tick.
- **Impact:** Rejects the suggestion to apply an event's change in the tick it is sent, which would have been faster ([D024](#d024)). Each link costs about 17 ms, so keep chains short where a player feels them. Built in [D041](#d041). The old `health` test brick did two steps in one tick and is gone. Read as one step per tick, not one event: several hits that arrive together are handled together, in the order sent.

## D041

- **Title:** Make it impossible for a brick to reach an entity
- **Recorded:** 2026-12-23
- **Status:** Implemented
- **Source:** Ben in chat on 2026-12-23: "I want it to be absolutely clear in the documents and also in the examples and in the code, bricks don't interact with entities, entities subscribe to events that bricks emit and entity handles its own values" (spelling corrected). Built in [runtime.rs](../../kernel/eng-core/src/runtime.rs) and [entity.rs](../../kernel/eng-core/src/ecs/adapter/entity.rs).
- **Decision:** `import` hands a brick a `Brick`, which can only add systems. A system can ask only for `Tick`, `Reader` and `Writer`. A game defines each kind of entity with `RuntimeBuilder::entity`: one Rust type for its values, and a reaction for each event it subscribes to. A reaction gets its own values, the event to read and `Me`, which can send an event or leave. Entities act once per tick, after the bricks. `Query`, `View`, `Entities` and `Component` are gone, and `brick.toml` rejects `components`, `reads` and `writes`.
- **Why:** A rule that only a document states gets broken: the first kernel and its test bricks did so. Code that cannot be written needs no review. One type per kind keeps the API small. Shared components would let kinds reuse a reaction, but no game needs that yet.
- **Impact:** Implements [D036](#d036), [D037](#d037), [D039](#d039) and [D040](#d040). Entities also send events, because nothing else could tell a brick or a scoreboard what happened to them. Compile-fail tests cover a system that asks for an entity, a brick that defines one and a reaction that edits an event. Nine deliberate kernel breaks in a throwaway copy were all caught. On an M1 Pro, 10,000 entities that each change and report every tick take about 0.32 ms of the 16.7 ms available, and 0.38 ms with 1,000 created and 1,000 removed per tick. Bevy now only stores entities and runs schedules, so [D005](#d005) deserves another look if it ever gets in the way. [D042](#d042) also closes off memory inside a brick.

## D042

- **Title:** Bricks have no memory; all state is in entities
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23, asked whether a brick may remember what entities told it: "No. Bricks don't have any kind of memory. Every memory and all state management is inside the entities." Then: "Yes, enforce it in the code. Entities are the only things that manage their own state." Built in [system.rs](../../kernel/eng-core/src/ecs/adapter/system.rs) and the [lint](../../lints/src/lib.rs).
- **Decision:** A brick keeps nothing between ticks but its settings. Systems and reactions must be `Copy`, so a captured counter, list or lock does not compile. The lint `marrow_hidden_memory` rejects statics that can hold state. A brick that needs values asks each tick, and entities answer with events.
- **Why:** State in one place can be saved, replayed and inspected, and a brick can be swapped or reloaded without losing anything. The alternative, a copy inside the brick, sends fewer events but can go out of date.
- **Impact:** Built. Extends [D018](#d018)'s stateless seed to every brick and rules out the state management brick [D017](#d017) allowed. Text settings must be `&'static str`. Entities report every tick; [D041](#d041) has the cost. Limits: state that code deliberately leaks and passes in by reference is not caught. Since [D047](#d047) the lints cover every crate except the named host crates, so new brick crates need no listing. GPU and audio objects belong to the platform layer, to be designed in steps 06 and 07. On 2026-12-24 [D055](#d055) removed the settings exception: a brick keeps nothing between ticks, and there are no `&'static str` text settings.

## D043

- **Title:** Approve the revised brick system design
- **Recorded:** 2026-12-23
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-23, asked to approve the rest of [LLD 02](../lld/02-brick-system.md): "Yes, I approve the rest of the design."
- **Decision:** Build linking and the control bus as LLD 02 describes: start a game from its brick list after checking each Rust brick against its manifest, and let a control send one of its brick's events or answer from the brick's config.
- **Why:** It replaces the parts of the first version that let bricks touch components and each other. A command and a game event then follow one path and replay the same way.
- **Impact:** Replaces the control and binding parts of [D031](#d031) and [D032](#d032). Built: linking in [D044](#d044) and the control bus in [D045](#d045), one PR each. On 2026-12-24 [D055](#d055) removed the config half: a control only sends an event.

## D044

- **Title:** Start a game only if every Rust brick matches its manifest exactly
- **Recorded:** 2026-12-23
- **Status:** Implemented
- **Source:** The linking step Ben approved in [D043](#d043); [link.rs](../../kernel/eng-brick/src/link.rs).
- **Decision:** A native brick carries its own `brick.toml`, so its name and version exist once. `link` compares events, fields, systems, phases, order and settings, and rejects any difference in either direction. The kernel reports which events each system asks for. `publish!` exports an event and is checked by the compiler. An entity that waits for a brick the game left out stops the start.
- **Why:** The manifest is what people, agents and the system graph read, so it must be true. A looser rule, where the manifest quietly wins, would let the two drift. A plain macro needs no extra crate, unlike a derive.
- **Impact:** A phase or order is written twice, in Rust and in `brick.toml`, and must match; the game can still change both. A brick may not name another brick or share its event types, which completes [D036](#d036). The [tests](../../kernel/eng-brick/tests/link.rs) caught each deliberate break of the checks. Review of PR 12 found four gaps, now fixed and tested: an entity could wait for a brick missing from the program, a boxed field passed as its content, a system could be registered twice, and fields named after a Rust keyword never matched. Controls are not linked until the control bus. Text settings are kept for the life of the program, because systems hold only `Copy` settings ([D042](#d042)). On 2026-12-24 [D055](#d055) removed the settings comparison: there is no config to compare, and no text settings to keep.

## D045

- **Title:** Route host write controls through the game's event channel
- **Recorded:** 2026-12-23
- **Status:** Implemented
- **Source:** [D043](#d043) and the approved [control bus design](../lld/02-brick-system.md#control-bus).
- **Decision:** Link read controls to merged config and write controls to published native events. Validate the exact arguments before enqueueing, and deliver the event at the opening of its assigned tick in host order. Bricks cannot call controls.
- **Why:** A command and the equivalent game event must take the same path. Directly calling brick systems or changing entity values would bypass that path and the brick boundaries.
- **Impact:** Completes step 02. `eng-core` exposes only a tick-boundary input for events; lookup, admission, and control binding live in `eng-brick`. Run the [control tests](../../kernel/eng-brick/tests/control.rs) for delivery, provider swaps and rejected calls. Transports and entity inspection remain step 03 work. On 2026-12-24 [D055](#d055) removed read controls: the bus carries writes only, and looking at an entity's values is step 03 work.

## D046

- **Title:** Build with Superpowers for the stages and pstack for the standard
- **Recorded:** 2026-12-24
- **Status:** Superseded
- **Source:** Ben in chat on 2026-12-24: "from now on i want you to use /poteto-help and superpowers [...] in general for all futher builds". Shown the workflow, he answered "looks right, lets make". Written in the [project rules](../../AGENTS.md#how-we-build).
- **Decision:** Every build goes through design, plan, build, review and finish. A change small enough to show whole in one message needs only Ben's yes. Superpowers runs those stages and pstack's `poteto-mode` and principles guide the work inside them. Ben approves the LLD, the plan and the merge. Work stays in the main session, with one fresh reviewer at the end. `AGENTS.md` wins over both plugins.
- **Why:** Both cover planning, testing and review, and they disagree on when to ask, when a test comes first and where designs live. One written answer stops each session from choosing its own. A Marrow skill would be a third thing to maintain, and typing the commands each time is easy to forget. One subagent per task costs more and suits linked work, such as step 03, poorly.
- **Impact:** Adds a plan approval that did not exist before. [`.devin/config.json`](../../.devin/config.json) pins pstack 0.15.51 and Superpowers 7.1.0 by commit, like the other tools ([D014](#d014)), so an upgrade is a reviewed change. pstack is written for Cursor, so its per-role models and Cursor-only steps are skipped. Removes the `CLAUDE.md` advice to give bricks to subagents. Superpowers ships contributor rules that Devin loads into every session, so the project rules say to ignore them. No check proves that an agent followed the stages. Superseded on 2026-12-31 by [D085](#d085): the aba-b stack, itself built on poteto-mode, runs the phases, and the two plugins are no longer pinned.
## D047

- **Title:** Make every stated rule fail a build, a lint or a start
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#13-day-four-how-agents-build)), after a review of the merged kernel: he accepted the guardrail fixes and wants "a tight development envierment so the development cycle would need the least amount of human intervantion".
- **Decision:** The lints cover every crate except the host crates named in `lints/src/lib.rs`. Clippy rejects `HashMap`, `HashSet` and `RandomState` anywhere in the workspace. Release builds stop on overflow instead of wrapping. `checks/mutants.sh` breaks the lines a PR changes and fails when no test notices.
- **Why:** A review catches a mistake once; a gate catches it every time. The review showed each of these rules could be broken without any check noticing: a brick crate outside the lint scope compiled with a static counter and a clock read, a `HashMap` changed event order between runs, and release builds wrapped health to a huge negative number.
- **Impact:** The kernel moves to `BTreeMap` and `BTreeSet`, which iterate in sorted order. `overflow-checks = true` is set under `[profile.release]` and guarded by `architecture.py`. `LinkedRuntime` is `Send`, so `eng serve` can later move a game to its own thread. Each mutation that survived the test suite gained a test. `cargo-mutants` is a development tool, not a shipped dependency.

## D048

- **Title:** Events carry only plain values
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#13-day-four-how-agents-build)): "i want complete decapuling and values should be inmutable, so an event can only carry a new value that would be set in the entity".
- **Decision:** An event field is one of `bool`, `i64`, `u64`, `f32`, `String` or `Entity`, and a game's own event type is defined only through the macro the kernel provides. No references, locks or shared ownership can ride in an event.
- **Why:** An event that carries something two holders can change couples the bricks that hold it and breaks replay, since the value no longer follows the event stream. The review showed this was possible today through a hand-written `impl Event`.
- **Impact:** The kernel seals the value types and the macro is the only constructor. Compile-fail examples cover a lock in an event, a hand-written implementation, and the newtype bypass. Adversarial review proved the first seal was soft in four ways — `Value` itself was implementable downstream, the lint matched trait names instead of identities, it skipped every macro expansion, and crates named like the kernel were exempt — so the final gate is: `Value` itself is sealed, and the lint matches the five sealed traits by full path and accepts only expansions of `event!`, `publish!` and the kernel's own type-defining macros, with no crate exemptions at all. A brick-written macro or an `include!` that writes the impls is rejected. Events the engine already sent did not fit the six types (`Side`, `char`, `Tick`, `Phase`), so those payloads were redesigned as plain values during the build rather than waiting for PR D. Remaining limit: the lint runs on workspace crates only, so a published brick compiled as a dependency is unchecked — the brick packaging and library steps (14 and 15) must run the lints on every brick they accept. Built in PR B of [plan 02](../plans/02-close-the-gaps.md).

## D049

- **Title:** A brick never receives an event it sends
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#13-day-four-how-agents-build)): a brick cannot send to itself; "memory is only in the enteties".
- **Decision:** `RuntimeBuilder::initialize` rejects a brick that subscribes to an event it sends with `brick.sends_to_itself`.
- **Why:** A brick that hears its own events can count or accumulate between ticks, which is exactly the hidden memory the brick rules exist to prevent.
- **Impact:** The `checker` test brick, which relied on this, is rewritten. The check is exact for direct shapes, including split across two systems of one brick and the draw slot. Its limits, both proven by adversarial review: an entity that echoes one event into another lets a brick count across ticks, and one crate imported under two names passes — the kernel compares the import names and cannot know crate identity. Neither matters through `link()`, where the import name is the manifest name and manifests are unique; both are why memory must live in entities the game writes, not in bricks. Built in PR B of [plan 02](../plans/02-close-the-gaps.md).

## D050

- **Title:** Sending to a brick the game left out is a clear error, and bricks cannot name bricks
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#13-day-four-how-agents-build)), accepting both review recommendations.
- **Decision:** An entity or the host that sends an event only an unselected brick declares gets `entity.unknown_event` or `input.unknown_event` with the file and line of the send. Brick methods return a `Recommended` type whose only ordering power is `after` within the brick, and the game's `adjust` rejects moving a startup or draw system to another phase.
- **Why:** Silent drops waste debugging time on a mistake the kernel can name. A brick that names or reorders another brick reaches outside its manifest.
- **Impact:** Sends leave no static trace at startup, so the error surfaces mid-run and permanently poisons the runtime, consistent with the existing failure model. Brick sends stay unchecked, as do kernel-only games that never call `expect_exports` — those exist only in tests, since `link()` always provides the export set. The file and line come from `#[track_caller]` inside `send`, carried per event through the outbox; capturing it any later would point inside the kernel. `expect_exports` accumulates across calls. When several sends fail in one tick, one error surfaces per run: the host path blames the first sent, the entity path the first in kind-name order per event type; fixing it reveals the next. Built in PR B of [plan 02](../plans/02-close-the-gaps.md). Since [D080](#d080) the place of a send is kept only for the first event of each type, which is all that this error needs.

## D051

- **Title:** Drawing shows the latest tick
- **Recorded:** 2026-12-24
- **Status:** Superseded
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#13-day-four-how-agents-build)): "i Accept the recomendation of the drawing on the latest thick".
- **Decision:** `Reader` in a draw system reads the events of the current tick, however often the host draws. The event store keeps one tick and the drawing bookkeeping goes away. This replaces the drawing half of [D028](#d028).
- **Why:** Drawing each event once meant a second draw in one tick showed nothing, so a fast screen flickered; golden frames depended on whether frame one was drawn; and undrawn events piled up without limit. A redraw of the same tick now matches the first draw.
- **Impact:** One-off effects such as a sound need their own rule before step 07. Built in PR C of [plan 02](../plans/02-close-the-gaps.md). Superseded on 2026-12-30 by [D080](#d080): drawing reads the events sent during the latest tick instead of those that arrived for it. The rest of this decision is repeated there.

## D052

- **Title:** The testing suite uses real bricks and stays lean
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#13-day-four-how-agents-build)): "the testing suit should use real bricks but a lean testing breaks so we could test it fast".
- **Decision:** Every test brick gets a `brick.toml` and `publish!`, and scenarios start from a `game.toml` through `link`. Lists of targets and shots become fixed tables in their brick, so settings need no list type. What the kernel tests already cover is removed.
- **Why:** The docs call the suite the example to copy, but its bricks skipped the manifest and linking, so copying it taught the wrong pattern.
- **Impact:** Built in PR D of [plan 02](../plans/02-close-the-gaps.md). The plan's proof overclaimed: the suite did not shrink — linking ceremony and the manifests cost more than removing the kernel-covered scenarios saved (Rust 999 to 1093 lines, plus 252 lines of `brick.toml`). It is no slower: scenarios run in 0.53s against 0.60s. Interrogation found `import order` vacuous — `link` normalizes brick order, so nothing can observe it — and it was removed with the kernel-error scenarios. On 2026-12-24 [D055](#d055) ruled the fixed tables content: they moved out of the bricks into the director entity, and the bricks ask each tick.

## D053

- **Title:** No spelling, macro or attribute gets past the project lints
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben's request to fix the lint-bypass cluster found by the guardrail bypass audit of the kernel hardening ([trace](traceability.md#13-day-four-how-agents-build)); [lints](../../lints/src/lib.rs).
- **Decision:** The project lints identify kernel and `std` items by defining crate and definition path, report inside macros from other crates, and are `forbid`. `unsafe_code` and `clippy::disallowed_types` are `forbid` in the workspace. The handwritten-event lint also covers the host crates; memory and wall-clock lints still exempt them ([D047](#d047)).
- **Why:** Workspace code could pass every gate by renaming a crate with `extern crate ... as`, expanding a macro from another crate, naming a crate or target `eng` or `eng_platform`, or adding `#![allow]`. Printed paths follow the alias, so they cannot identify an item. A source scan for `allow` was rejected: `forbid` is enforced by the compiler, including inside macros.
- **Impact:** No source attribute can lower these lints; an exception needs a change to the lint or the workspace manifest. Moving a sealed trait or a sanctioned macro to another module requires updating its path in the lint; the positive fixtures fail until then. Verify with `checks/test_lint.py` through `bash checks/verify.sh`. Not covered: dependencies outside the workspace ([D048](#d048)), host crate names for memory and clock reads, a crate that takes a kernel crate's name, per-crate `clippy.toml` files and code behind features or targets that are not linted.

## D054

- **Title:** Marrow is released under the MIT license
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24, settling the license question in the [open decisions](../README.md#decisions-for-ben).
- **Decision:** The repository carries the MIT license in [LICENSE](../../LICENSE), with Ben Blum as the copyright holder.
- **Why:** The code now has a public mirror, `marrow-public`. Without a license, people can read it but have no clear right to use it.
- **Impact:** Anyone may use, change and redistribute the code if they keep the copyright and license notice. The crates stay `publish = false`; publishing them still needs Ben's approval.

## D055

- **Title:** Bricks have no settings; settings are entities
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24 ([trace](traceability.md#14-settings-are-entities)): "Bricks have no settings. A brick can't hold a value, and it can't even recommend a default. Settings are an entity like any other. It holds its own values and changes them itself when an event tells it to. If a brick needs a value, it asks with an event and the entity answers with one, the way collision already asks where things are." First values come from the game's code, and whoever launches the game changes them through write controls. Fixed constants a brick's logic is made of stay in its systems; tables of content move into entities.
- **Decision:** Remove `[config]` from `brick.toml`, `[bricks.<name>.config]` from `game.toml` and the launch values. A manifest that declares settings is rejected with `brick.invalid_manifest` and a hint that values belong in entities. Native bricks no longer receive `Settings`; the register closure takes only `&mut Brick`. Read controls are removed; write controls are unchanged and are how a launcher changes a setting.
- **Why:** Settings were the last state outside entities, which broke the rule that all state lives in entities and would have needed saving for replay. A default inside a brick is content a game cannot tune without rebuilding the brick.
- **Impact:** Corrects [D031](#d031), [D034](#d034) and [D038](#d038) (no config to declare, validate or merge), [D042](#d042) (a brick keeps nothing between ticks; no `&'static str` text settings), the settings comparison of [D044](#d044), the read half of [D045](#d045), the approval of both in [D043](#d043), the note in [D019](#d019) that systems may capture settings (fixed constants only), and the fixed tables of [D052](#d052), which move into entities. The `brick.invalid_config` code is retired. The testing suite's director entity shows the pattern.

## D056

- **Title:** Approve LLD 03 and settle inspection, rollout order, and pause/draw rules
- **Recorded:** 2026-12-25
- **Status:** Accepted
- **Source:** Ben merged [PR 27](https://github.com/benforcapita/marrow-public/commit/5971d040e8ff531ce45db4bfb8b7193810519aca) on 2026-12-25 and approved [LLD 03](../lld/03-control-api.md) with its recommendations for Q1–Q3.
- **Decision:** Build step 03 with (Q1) a narrow host-only read snapshot hook on `Runtime`/`LinkedRuntime` fed by `Kind::inspect_with` without exposing entities to bricks, (Q2) a three-PR rollout (`eng-control` + CLI offline/run, then live session + JSON-RPC `eng serve`, then MCP + testing-suite parity), and (Q3) pause strictly between ticks with explicit read-only `draw` allowed while paused.
- **Why:** Zero-tick non-mutating inspection is required for paused debugging (`pause -> ctl -> step -> inspect`) while preserving [D041](#d041) and [kernel.md](kernel.md); staged PRs keep each review focused while using `eng-control` as the single handler layer from PR 1; tick-boundary pausing preserves atomic ticks and [D051](#d051) makes paused `draw` read-only and idempotent.
- **Impact:** Resolves the three step 03 open questions in [open decisions](../README.md#decisions-for-ben). Grants a narrow, strictly host-only read exception in `eng-core`/`eng-brick` (never reachable from `Brick`, `System`, `ReadSystem`, or `Me`). Guides [plan 03](../plans/03-control-api.md), which awaits Ben's approval before coding ([D046](#d046)).

## D057

- **Title:** Approve LLD 04 and settle brick status metadata, planned manifest location, and test-evidence format
- **Recorded:** 2026-12-25
- **Status:** Accepted
- **Source:** Ben merged [PR 33](https://github.com/benforcapita/marrow-public/commit/d3434e035c78665ab36261300cca8c87dfba26ef) on 2026-12-25 and gave the go for [plan 04](../plans/04-system-graph.md) using the [LLD 04](../lld/04-system-graph.md) recommendations for Q1–Q3.
- **Decision:** Build step 04 with (Q1) an optional hyphenated `status` field (`planned`, `lld-written`, `in-progress`, `implemented`, defaulting to `implemented`) on `BrickData`/`BrickManifest` in `eng-brick` plus a `brick.not_implemented` guard in `resolve()` when a selected `planned`/`lld-written` manifest is visible, (Q2) the seven planned MVP bricks stored as manifest-only `bricks/<name>/brick.toml` at the repository root with no placeholder Cargo crates, and (Q3) an optional deterministic JSON test report (`.marrow/test-results.json` or `--test-results`) keyed by `(brick, Version, manifest_sha256)` using pure-`std` SHA-256 for manifest-level staleness without running binaries or wall-clock checks.
- **Why:** Keeping `status` in `brick.toml` matches `AGENTS.md` and avoids sidecar drift while leaving `eng-core` and [kernel.md](kernel.md) untouched; top-level manifest-only `bricks/<name>/brick.toml` avoids placeholder packages ([LLD 00](../lld/00-architecture.md)) and future renames; deterministic SHA-256 JSON test reports distinguish `passing`, `failing`, `stale`, and `missing` before step 12 (`eng test`) lands.
- **Impact:** Resolves the three step 04 open questions in [open decisions](../README.md#decisions-for-ben). Guides [plan 04](../plans/04-system-graph.md), which awaits Ben's approval before coding ([D046](#d046)).

## D058

- **Title:** Approve LLD 05 and settle scene format, first sample, reflection registry, and two-phase startup hook
- **Recorded:** 2026-12-26
- **Status:** Accepted
- **Source:** Ben merged [PR 39](https://github.com/benforcapita/marrow-public/commit/1e6bd73a5f0db1b99a70ae7ca0634bd0dfde9350) on 2026-12-26 and gave the go for [plan 05](../plans/05-scenes.md) using the [LLD 05](../lld/05-scenes.md) recommendations for Q1–Q4.
- **Decision:** Build step 05 with (Q1) UTF-8 JSON scene and prefab files (`.scene.json`, `.prefab.json`, `schema_version = 1`) validated against generated Draft 2020-12 JSON Schemas, (Q2) a 2.5D side-scroller as the first sample game (using neutral fixtures in step 05; sample gameplay arrives in step 11), (Q3) an explicit Marrow `TypeRegistry` in `engine/eng-scene` over the six canonical scalar/entity field types with zero `bevy_reflect` or third-party schema dependencies, and (Q4) a narrow host-only two-phase `StartupPlan` hook in `RuntimeBuilder::initialize()` (with a thin `LinkedGame` passthrough in `eng-brick`) plus `InspectValue::Null` (with non-finite `InspectValue::F32` guarded as `inspect.non_finite_float` in `eng-control`).
- **Why:** JSON with generated Draft 2020-12 schemas adds zero external dependencies, supports explicit `null` clearing in overrides, and matches `eng-control`'s wire format; a 2.5D side-scroller exercises every MVP brick in one vertical slice; an explicit `TypeRegistry` preserves Option B ECS isolation ([D006](#d006), [LLD 01a](../lld/01a-ecs-adapter.md)) and guarantees one source of truth for validation, spawning, saving, and schema export; a host-only two-phase startup hook keeps initial spawning before tick 0 with atomic zero-leak rollback while leaving [kernel.md](kernel.md) untouched.
- **Impact:** Resolves the step 05 open questions (scene format and first sample) in [open decisions](../README.md#decisions-for-ben). Grants a narrow, strictly host-only two-phase startup hook in `eng-core`/`eng-brick` (never reachable from `Brick`, `System`, `ReadSystem`, or `Me`) and adds `engine/eng-scene` outside `kernel/` with `ALLOWED_LOCAL["eng-scene"] = {"eng-core"}`. Guides [plan 05](../plans/05-scenes.md), which awaits Ben's approval before coding ([D046](#d046)).

## D059

- **Title:** Let hosts create a `RuntimeError`
- **Recorded:** 2026-12-27
- **Status:** Accepted
- **Source:** Ben approved it in chat on 2026-12-27, after [PR 41](https://github.com/benforcapita/marrow-public/commit/35f40e6d6824099b83d4e1ddbaa1e6c3bca3b68e) listed it as a change to the kernel's public API.
- **Decision:** `RuntimeError::new` in `eng-core` is public. A host's `StartupPlan` returns the error to stop `initialize()`.
- **Why:** A `StartupPlan` must return a `RuntimeError` to fail, and [plan 05](../plans/05-scenes.md) assumed hosts could create one. Every field was already public, so only the constructor was missing.
- **Impact:** A host can create an error with any code, including one the kernel uses. `eng-scene` keeps its own `SceneError` and returns it through `SceneStartupHandle`, so a caller never has to recognize a scene failure by its kernel code.

## D060

- **Title:** Make the scene schema, loader and prefab grammar agree
- **Recorded:** 2026-12-27
- **Status:** Accepted
- **Source:** Ben ruled in chat on 2026-12-27 that the design wins every disagreement: "i need the design to win in this argument, i need to keep the design so the kernel would be as lean as possible." The design is [LLD 05](../lld/05-scenes.md).
- **Decision:** The exported JSON Schema rejects exactly the IDs the loader rejects: segments literally named `self` fail every pattern, enforced with ECMA-262 negative lookahead while names like `selfish` stay legal. Prefab files may not carry `name`; the parser rejects it with `scene.invalid_format`. `attach_prepared` treats its impossible downcast as an `unreachable!` invariant instead of silently dropping the entity.
- **Why:** Two validators that disagree push the cost onto users: a file passes schema validation and then fails to load. Input the design gives no meaning must fail closed. An impossible state must never pass silently.
- **Impact:** Schema and loader accept the same strings. Prefabs carrying `name` fail fast with a hint. The kernel gains no API and no error path; the invariant is a panic that cannot fire.

## D061

- **Title:** Escape non-UTF-8 brick directory names in the graph
- **Recorded:** 2026-12-27
- **Status:** Accepted
- **Source:** Ben ruled in chat on 2026-12-27: "rewrite it, i need it to work on mac", about `distinct_non_utf8_brick_directories_do_not_collapse` in [graph_model.rs](../../tools/eng-control/tests/graph_model.rs).
- **Decision:** `eng-control` renders brick path segments losslessly: valid UTF-8 passes through, `%` becomes `%25`, and non-UTF-8 bytes become `%XX` escapes, so distinct directory names never collapse into one displayed path. An in-memory injectivity test runs on every platform, including macOS. The end-to-end fixture test runs only on unixes that allow such directory names, strengthened to assert the two bricks get distinct paths.
- **Why:** `to_string_lossy` collapsed distinct non-UTF-8 directories into one `manifest_path`, and the old test never noticed because node IDs come from manifest names. macOS refuses to create such directories at the filesystem layer, so the fixture test could never run there.
- **Impact:** `bash checks/verify.sh` is fully green on macOS for the first time. Graph paths for hostile directory names are ugly but truthful.

## D062

- **Title:** Restoring a saved world replays nothing; pre-tick saves are invalid
- **Recorded:** 2026-12-27
- **Status:** Accepted
- **Source:** Ben ruled in chat on 2026-12-27 on issue 45, about the save rules of [LLD 05](../lld/05-scenes.md#save-rules): adopt the issue's proposal, and let the file mark itself. On the same day he ruled "lets go with A" on the follow-up review finding: restore skips brick startup systems too, and saving before the first tick fails closed.
- **Decision:** Save rule 2 and the round-trip contract of [LLD 05](../lld/05-scenes.md) contradicted each other: saving snapshots every living entity, but reloading re-created the `at_start` entities next to their saved copies. `save_scene` now writes `"restores_world": true` into every saved file. Loading a marked file restores the world: the runtime replays nothing — it skips both `Brick::startup` systems and `Kind::at_start`, because the file already carries everything they generated. Loading an authored scene (no marker) keeps both. Prefab files may not carry the key. Because bricks are memoryless, a startup system's only effect is the events it sends, and those events land on tick 1; a world saved before tick 1 therefore lacks entities that were already scheduled, and restoring it would silently lose them. Saving such a world is invalid: when a `save` command exists it must refuse it. The kernel gain is one host-only flag, `StartupPlan::restoring_world`, checked inside `initialize()`.
- **Why:** Otherwise every save/reload cycle doubles the generated world — first the `at_start` entities, then everything startup events spawn. A self-describing file restores correctly no matter which caller loads it; a caller-supplied mode would let one mistake silently double the world. The pre-tick ban turns the one loss case from silent corruption into a clear error.
- **Impact:** [LLD 05](../lld/05-scenes.md) amended (envelope grammar, save rules 6 and 7, round-trip contract, startup order). `eng-scene` now depends on `serde` (without derive) so parsing can reject repeated JSON keys instead of silently keeping the last write. The pre-tick rule is documentary plus tests until a `save` command exists.

## D063

- **Title:** Make the development process portable: tracked bootstrap, gitignored plugin copies
- **Recorded:** 2026-12-28
- **Status:** Accepted
- **Source:** Ben ruled in chat on 2026-12-28: "i want the entire development process that we use to be written in this folder inclding the skills but in git ignore so we can develop the same way in diffrent engines", and in the same conversation approved a design of vendored copies of the plugins' skills, gitignored. Two later choices: whole-plugin copies instead of skills-only copies, made while building (copying `skills/` alone breaks relative references inside skill files, such as pstack's `poteto-help` links to `../../docs/`) and confirmed by Ben in the review round of [PR 47](https://github.com/benforcapita/marrow-public/commit/f036922c59a68c118cd04a0c835363d0c68c8def) — "Whole plugins are OK" (comment) — and the tracked/untracked split, ruled by Ben in the same round. The affected rule is [How we build](../../AGENTS.md#how-we-build).
- **Decision:** The process is portable in two parts. Tracked: `tools/process/PROCESS.md` (the workflow, harness-neutral, mirroring [How we build](../../AGENTS.md#how-we-build) — AGENTS.md wins where they differ, and a workflow change updates both in the same change; `checks/test_process.py` enforces the mirror for the stage table and the definition of done) and `tools/process/sync.sh`. Gitignored and generated by that script: `.process/` holding whole copies of both pinned plugins (Superpowers and pstack), `.process/pins.json`, `.process/vendored.json`, and copies of the process files so the folder is self-contained. In tracked mode the pins come from `.devin/config.json`; in bundled mode (a copied `.process/` in another project) `pins.json` is the bundle's own record and is never overwritten: entries the receiving project's `.devin/config.json` names override it by name, entries it does not name are kept, and removing an override restores the carried pin — the merge rule was chosen so a copied bundle can neither lose nor silently rewrite what it carries. `vendored.json` records the set the last sync actually installed. Copies are staged, then swapped in; cache entries match on repository + subdirectory + commit, with any doubt falling back to fetching the pinned commit from GitHub; top-level instruction files (`AGENTS.md`, `GEMINI.md`, `CLAUDE.md`) are deleted from each vendored plugin's top folder; plugins that leave the effective set are removed. `--check` verifies all of it — process-file copies, `pins.json` (in tracked mode), per-plugin skills, no extras or leftover staging directories, vendored set equal to the effective pins — and agents prefer `.process/` over a plugin cache only when the check passes. Carrying the process to another project means copying `.process/` and adding `/.process` to that project's `.gitignore`.
- **Why:** The skills previously existed only in the author's local Devin plugin cache, so no other harness or project could follow the same process. Committing the plugins would add ~10 MB of third-party files to this repository and duplicate what the pins already say ([D046](#d046) pins both plugins by commit, the same pinning rule as the toolchains in [D014](#d014)); ignoring the copies keeps the repository clean while the committed pins make them reproducible bit-for-bit. The first-party script and document stay tracked because a fresh checkout or worktree — and this workflow creates a worktree per task — must be able to regenerate the folder; Ben confirmed this split when the review of PR 47 found that a fully ignored folder can never come from the repository. Whole-plugin copies keep every relative reference inside skill files working.
- **Impact:** Agents in any harness read skills from `.process/plugins/<name>/skills/<skill>/SKILL.md` once `bash tools/process/sync.sh --check` passes; a bumped SHA, a missing or extra plugin folder, or a process file edited downstream all fail the check until a re-sync, so stale skills never silently win. Plugin upgrades still land in their own PR. `checks/test_process.py` covers both modes offline — empty-config pin retention, override staleness and revert restoration, per-commit cache identity, incomplete and extra folders, the fetch path, and the PROCESS.md mirror — with rejected and allowed cases demonstrated against the pre-fix script. Verified locally end to end: cache, fetch and pins-fallback paths reproduce identical trees, a fresh worktree regenerates `.process/` from the tracked script alone, and `git check-ignore` confirms nothing under `.process/` is tracked. On 2026-12-31 [D085](#d085) reduced the pinned set to the aba-b stack alone; the machinery and this decision are unchanged.

## D064

- **Title:** GPU access reaches renderers through a runtime-mediated handoff; custody stays host-side
- **Recorded:** 2026-12-28
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-28, directing the shape across the step 06 design discussion ([trace](traceability.md#19-platform-and-gpu-design)). On the handoff: "The game runtime calls a function from the GPU brick, receives the answer, and passes that answer into a function from the renderer brick. The aim is access to GPU resources for rendering while preserving separation and decoupling; settings are entities, the GPU brick does not own GPU state, and drawing calls aren't in the platform." On the proof: "I need proof that the runtime-mediated GPU handoff works. I want it actually in the build. I want a GPU handoff that can control events and draw stuff on the screen. Please keep the proof in the build, not just a throwaway spike."
- **Decision:** GPU access changes hands once, at composition time, before `link()`: the runner calls the GPU provider's factory, receives a fixed `Copy` access handle — live resource access, not facts — and passes it into the renderer brick's constructor; draw systems capture it in their closures, the way `testing-screen` captures the test log. `eng-platform` holds the session objects (device, queue, surface, offscreen target, readback buffer) and drives lifecycle; the GPU layer creates them and performs bookkeeping (configure, submit, present, readback mapping); renderer bricks issue every drawing call. The access types live in an engine crate (`eng-gpu`): a renderer naming types from a GPU brick crate would be a brick-to-brick dependency, which [D036](#d036) and the architecture checks forbid. The kernel is unchanged: `run_with_input` and `Runtime::draw` are the only seams. The GPU facts/entity lane — a GPU entity retaining hardware facts as inspectable, saveable values — is contract-legal but not selected: nothing in the MVP consumes it, it would put machine-dependent values in world state, and deferring it costs nothing. Scope for step 06: audio is define-only (device implementation in step 11), input is capture-as-data (production injection in step 08), and the proof shows device input controlling events and drawn frames through harness-level injection.
- **Why:** Mediation preserves every isolation property of [D036](#d036)–[D042](#d042): no brick-to-brick edges, exactly one owner per piece of state, the kernel untouched. A brick-shaped GPU provider with no systems and no events would stretch the definition of a brick; engine crates are where libraries live. GPU facts inside entities would describe the machine, not the game, and any logic branching on them would make the same seed and input produce different worlds on different hardware, breaking the replay purity step 08 and step 12 rely on.
- **Impact:** Refines [D042](#d042)'s "GPU and audio objects belong to the platform layer": custody is host-side in `eng-platform`, while creation expertise and access types live in `eng-gpu`; the same clarification applies to LLD 07's "eng-platform hold[s] device objects". Guides [LLD 06](../lld/06-platform.md); approved with Q1=B in [D065](#d065).

## D065

- **Title:** Approve LLD 06 and settle GPU provider packaging
- **Recorded:** 2026-12-28
- **Status:** Accepted
- **Source:** Ben approved [LLD 06](../lld/06-platform.md) in chat on 2026-12-28 ("aprove"), following the established pattern of approving an LLD with its stated recommendations (as in [D056](#d056)–[D058](#d058)).
- **Decision:** Build step 06 as [LLD 06](../lld/06-platform.md) specifies, with Q1=B: the GPU layer ships as the engine crate `engine/eng-gpu` — no brick manifest, no capability slot, no graph node. Renderer bricks depend on it directly. Promoting the factory into a brick crate (`bricks/gpu-wgpu` providing `gpu`) stays available and contract-legal the moment a second backend or per-game selection becomes real.
- **Why:** In the settled step-06 scope a GPU brick would carry no systems and no events, stretching the definition of a brick as a set of systems that read and send events ([D036](#d036)). Engine crates are where libraries live, and the runtime-mediated handoff is identical in both packagings, so the lighter form loses nothing now.
- **Impact:** Resolves the step 06 open decision in [open decisions](../README.md#decisions-for-ben) (row removed). Guides [plan 06](../plans/06-platform.md), which Ben approved before coding began ([D046](#d046)). A review asked for the record, and he answered in chat on 2026-12-28: "Yes, I approved it".

## D066

- **Title:** Escalate repeated GPU device loss after 3 losses without 60 clean frames
- **Recorded:** 2026-12-29
- **Status:** Implemented
- **Source:** Issue #51 (filed from [PR 48](https://github.com/benforcapita/marrow-public/commit/d895257fb3d95737857f718789265a72e30acea4) and [PR 49](https://github.com/benforcapita/marrow-public/commit/e5fc71fd9e5721fddf4dad58e3cd67483487613b) review) and PR #52 review round 1.
- **Decision:** `eng-gpu` counts every device-loss recovery at the start of `GpuAccess::frame` (covering losses between frames as well as losses during `acquire`, `draw`, `submit`, or `present`). Up to two recoveries within a window recover silently; a third loss before 60 consecutive clean frames completes returns `platform.device_lost` (and an explicit `Session::recreate()` also resets the counter). For windowed surfaces on a healthy device, `create_windowed` fails immediately with `platform.window_failed` if initial configuration fails; `resize` and `recreate_gpu` leave `configured = false` for the next frame, and `acquire` retries through `ensure_configured` (recreating the surface once) and escalates to `platform.window_failed` after 3 consecutive `surface.configure` or repeated `Lost`-surface recovery failures without acquiring a frame.
- **Why:** A single `Ok(true)` frame does not prove a submitted shader did not hang the GPU asynchronously; resetting on one frame would let a driver reset loop forever without surfacing an error. Requiring 60 clean frames (~1 second at 60 Hz) before resetting the streak catches persistent GPU/shader faults while still allowing sporadic OS resets to recover silently.
- **Impact:** Amends [LLD 06](../lld/06-platform.md) device-loss and diagnostic sections; implemented in `engine/eng-gpu` with regression tests in `engine/eng-gpu/tests/access.rs`.

## D067

- **Title:** Turn the mistakes that reviews kept finding into checks
- **Recorded:** 2026-12-29
- **Status:** Implemented
- **Source:** Ben in a call on 2026-12-29 ([trace](traceability.md#20-review-mistakes-become-checks)): "take all of those bugs and add them to the guardrails because everything that we were having troubles with should be part of a guardrail so it won't happen again." The rules below were chosen while building it, for Ben to approve with the PR.
- **Decision:** Every kind of mistake that the reviews of PRs 10 to 52 found gets a check where one can see it, and [the guardrail guide](../rust-guardrails.md#mistakes-that-reviews-kept-finding) says what it cannot see. Clippy rejects `map_err(|_| ...)` and ten calls outside the functions that own them, and `checks/consistency.py` names those functions. Three project lints reject text as a public error type, an assertion that any failure passes, and a replaced error that drops its cause. `checks/consistency.py` also compares the documents, scripts and gates with the code; an error code, flag, `ENG_*` setting or command counts as documented only when an LLD names it. `checks/architecture.py` lets a crate use only dependencies that the root `Cargo.toml` pins, with `serde`, `serde_json` and `toml` as the named exceptions. The pinned nightly runs the documentation examples, because stable ignores the error code of a `compile_fail` example.
- **Why:** The same kinds came back in round after round: an error that lost its cause, a test that passed on the broken code, a document that described another version. Reviews found them late and one at a time. [D047](#d047) already says that a gate catches a mistake every time.
- **Impact:** Building the checks turned up mistakes that no review had reported: two scene files could be taken for one when a name was not UTF-8 or held a backslash, 32 error codes were in no LLD (four of them only in this wiki, which a first version of the check accepted), and the mutation gate skipped three crates. All are fixed here. `verify.sh` takes longer, since the nightly toolchain builds `eng-gpu` for its examples. `checks/mutants.sh` stays a gate that is run by hand before a PR.

## D068

- **Title:** Renderers get content from a read-only library, and `capture` runs through the testing suite until step 15
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-29: "yes. continue", answering "Are you happy with A for both?" about the two questions in [LLD 07](../lld/07-render-retro.md#approaches) ([trace](traceability.md#21-render-retro-design)).
- **Decision:** (Q1) The host builds a read-only library of images, sprites, tilemaps, meshes and fonts before `link()` and passes a fixed `Copy` handle to the renderer's constructor. Entities name content by ID in small events. (Q2) `capture` is built once in `eng-control` and run by the testing suite, which links its fixture games. Stock `eng capture` returns an error until step 15 can link a project's bricks.
- **Why:** Events hold only single values and bricks hold nothing, so tile grids and meshes would need hundreds of events each tick. The library never changes while a game runs, so it is not memory ([D042](#d042)). Generating a runner per project now would pull part of step 15 into step 07.
- **Impact:** Extends the handoff of [D064](#d064) to a second handle. A tile that changes during play is drawn by an entity over the map. Agents cannot capture their own games before step 15. This approves the two answers, not the rest of LLD 07.

## D069

- **Title:** Entities ask the renderer to draw them; it never asks them
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-29, correcting the first draft of [LLD 07](../lld/07-render-retro.md#who-does-what): "its the oposite then what i want i want each tick the games entities to tell the renderer what it looks right now", "the renderer is a brick" and "its a system that should be agnostic, each entitiry every tick that it wants to get render should call the render and ask it to render it on the screen".
- **Decision:** On every tick that an entity wants to be on the screen, it sends the renderer a request to draw it. The renderer draws the requests that arrive and knows nothing about who sent them. It has no `Refresh` event and sends nothing.
- **Why:** Entities use bricks, never the reverse ([D036](#d036)). Asking also cost an extra event and an extra system.
- **Impact:** An entity acts today only when an event reaches it, so this needs a small kernel addition, `every_tick`, part of LLD 07, approved in [D073](#d073). The testing suite's `screen` and `renderer` bricks still ask; LLD 07 converts them in its first PR. The pattern in [D055](#d055), where a brick asks for a value it needs, stands unless Ben changes it.

## D070

- **Title:** Every design answers the vision before Ben reads it
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-29, after correcting the direction of [LLD 07](../lld/07-render-retro.md) ([trace](traceability.md#21-render-retro-design)): "this oversight should be prevented in the futher, i want a constent check if we write lld that fit the vision and the overwol archhitecture, so i should not constenly check it again".
- **Decision:** [AGENTS.md](../../AGENTS.md#vision-check) holds ten numbered questions about the vision and the architecture. Every LLD from step 07 on answers each one with a link to the part that shows it. `checks/consistency.py` rejects a missing or empty answer, and a brick in `bricks/` that draws and also sends events. A new rule reopens every open design. The script and its tests fail if a rule, the script, its tests or the CI step is removed or switched off.
- **Why:** [D036](#d036) already said that entities use bricks and never the reverse. The first draft of LLD 07 broke it because older documents and test bricks show a brick that asks, and nothing compared the design with the rule before Ben read it.
- **Impact:** An outline needs answers once it is expanded or has a plan. Designs 00 to 06 are exempt. A script can prove that a question was answered, not that the answer is true, so Ben still approves designs. GitHub cannot block a merge on a failed check while the repository is private on the free plan, so a red check still depends on nobody merging it. The wording of the ten rules was chosen while building the check, for Ben to approve with the PR.

## D071

- **Title:** Approve LLD 07 with `every_tick` in the kernel
- **Recorded:** 2026-12-29
- **Status:** Superseded
- **Source:** Ben in chat on 2026-12-29: "yes i aprove the renderer redesgin but its not the issue right now", answering whether he approves the renderer design, "including `every_tick` in the kernel" ([trace](traceability.md#21-render-retro-design)).
- **Decision:** Build step 07 as [LLD 07](../lld/07-render-retro.md) specifies, after its plan is approved.
- **Why:** The design follows [D068](#d068) and [D069](#d069). `every_tick` lets an entity that nothing happened to still ask to be drawn.
- **Impact:** Superseded the same day: Ben asked to "restart all the design and planing of step 07 and give me the new output using this reviewer". The new [LLD 07](../lld/07-render-retro.md) keeps `every_tick` and is approved in [D073](#d073).

## D072

- **Title:** TypeSafe's Jev reviews every design independently
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-29 ([trace](traceability.md#21-render-retro-design)): "the independent reviewer should use typesafe jet model i will provide you an api key" and "create it as a small service cli that will use my api key that i will provide that you will use in the lld step". Then: "you will use it in the planing phase taking the lld that you want to create and comparing it to the general architecture and previous decidions so what i will get is the best version that fit my vision".
- **Decision:** `checks/vision` sends each open design to Jev with one literal yes/no question for each rule of the [vision check](../../AGENTS.md#vision-check), each architecture rule in `AGENTS.md` and each decision in force about the engine. In the design stage it also compares drafts of the alternatives, so that Ben sees the one that fits best. The middle of three answers counts. For a vision question, 0.7 or more fails and 0.3 to 0.7 is unsure. For one architecture rule or decision, 0.9 fails and 0.7 is unsure, because designs that Ben had approved mostly stay under 0.9 there (LLD 05 reached 0.91 once, on "ship fast"). The result is saved in `docs/reviews/` with a fingerprint of the design, rules, questions, architecture and decisions, so a new decision reopens every design. `checks/consistency.py` rejects a design without a current result, so CI needs no key.
- **Why:** The author cannot see its own mistake, and another copy of the same model may share it. Jev is another company's model, returns numbers that a script can act on, and never sees the author's answers.
- **Impact:** It uses only the Python standard library. The key stays outside the repository. Each review sends the design to TypeSafe, which says that it does not train on customer data. Jev does not explain, read code or prove a design right. `checks/vision calibrate` measures the vision questions on ten designs with known answers, the first of them the real mistake; all ten are right with `jev-1.16.0`. The limits were chosen on those ten and on LLDs 02 to 06, so new designs may still surprise. A result edited by hand would pass.

## D073

- **Title:** Approve the restarted LLD 07 and its plan
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-29: "yes, start to build it", answering "Are you happy with the new design and plan?" ([trace](traceability.md#21-render-retro-design)).
- **Decision:** Build step 07 as [LLD 07](../lld/07-render-retro.md) and [plan 07](../plans/07-render-retro.md) describe, in three PRs. The kernel gains `every_tick`.
- **Why:** The independent review ([D072](#d072)) found no conflict in either, and only this approach among four was free of one.
- **Impact:** Replaces [D071](#d071). Each PR still stops for Ben's approval.

## D074

- **Title:** Key events that a tool sends count as the manual keyboard pass
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-29: "Yes, it counts", answering whether the tool's check counts as the manual macOS keyboard check of [plan 06](../plans/06-platform.md) (issue 58, [trace](traceability.md#19-platform-and-gpu-design)).
- **Decision:** The pass in [PR 56](https://github.com/benforcapita/marrow-public/commit/9c132eb38c3c575884b60f1c22242310ff8a9ff4), where a tool sent the key events at the macOS level, completes step 3b of plan 06. Nobody has to type the keys by hand.
- **Why:** The plan asked for a manual pass and did not say whether a tool may press the keys. The documents first said "real arrow keys", which was not what happened.
- **Impact:** The events reached the window through macOS, but no physical keyboard was tested, and left and up were not tried. A record of such a pass says how the keys were sent.

## D075

- **Title:** Settle map size, the 3D floor and the largest content
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben chose the recommended option for each of three questions on 2026-12-29 ([trace](traceability.md#21-render-retro-design)).
- **Decision:** (1) Each map has its own `units_per_pixel`, as sprites do. (2) Maps stand upright in 3D; a floor is a mesh with a repeating image. (3) A map has at most 1,000,000 cells and a mesh at most 1,000,000 triangles, checked in `Library::finish`.
- **Why:** LLD 07 gave maps no size in 3D, its plan asked for a floor map that the design could not lay flat, and content too large for the graphics device would crash the game.
- **Impact:** Adds to [D073](#d073). The size limits hold for 2D as well.

## D076

- **Title:** Keep 2D and 3D in one renderer brick
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben asked "can we split them to 2 bricks ? the 2d and 3d ?" and, after the comparison, chose: "sure, letse continue with one brick" ([trace](traceability.md#21-render-retro-design)).
- **Decision:** `render-retro` draws both. The view that the camera asks for decides which.
- **Why:** A 3D game needs sprites, maps and text as well, so two bricks would share most of their code through a new library. Two bricks used together would share one picture and its depth, and a game may have only one `renderer`.
- **Impact:** Confirms [D004](#d004). A 2D game also links the 3D code.

## D077

- **Title:** Refuse numbers that cannot work, and let sprites lean
- **Recorded:** 2026-12-29
- **Status:** Accepted
- **Source:** Ben chose the recommended option for both questions that the review of [PR 60](https://github.com/benforcapita/marrow-public/commit/ad046315f4786d23c390c6e4f72d2d5267fb0952) raised, on 2026-12-29 ([trace](traceability.md#21-render-retro-design)).
- **Decision:** (1) `Library::finish` refuses a `units_per_pixel` above 1,000, a vertex more than 1,000,000 units from the middle of its mesh, and a normal whose length is not 1. (2) A sprite always faces the camera, so it leans when the camera looks up or down, and a map in the same plane then cuts it. A game keeps the sprite a little in front of the map.
- **Why:** Such numbers overflow or light a mesh wrongly without an error. Upright sprites would look squashed from above and would add to the renderer.
- **Impact:** Adds to [D073](#d073) and [D075](#d075). LLD 07 and the documentation of `DrawSprite` state the limit.

## D078

- **Title:** Link only what outsiders can open
- **Recorded:** 2026-12-30
- **Status:** Implemented
- **Source:** A scheduled Devin session that checked the public mirror on 2026-12-30 ([trace](traceability.md#21-render-retro-design)). Ben has not confirmed the rule.
- **Decision:** Markdown links to this project's repositories go only to `marrow-public`. A merged PR is linked by the commit that carried it there. Issues, CI runs, and PRs or commits that the mirror does not have are named in plain text.
- **Why:** The documents are copied to `marrow-public`, where 114 links into the private repository returned 404. Rewriting links during the copy would hide the problem from whoever writes them.
- **Impact:** A PR cannot link itself or its issue in the documents; its commit can be linked once the mirror has it. `checks/consistency.py` rejects other repositories of the owner and links into gitignored folders, and `test_wiki` now checks the links and headings of every Markdown file that is not gitignored, so a new page is checked before it is committed. The mirror starts with a snapshot, so PRs before 21 have no commit there.

## D079

- **Title:** A startup plan names the kind that it spawns
- **Recorded:** 2026-12-30
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-30: "Approve and build (Recommended)", about issue 65, which was raised by a review of [LLD 05](../lld/05-scenes.md) ([trace](traceability.md#21-render-retro-design)).
- **Decision:** `StartupContext::spawn_prepared` takes the name of the kind together with its values. When the game registered values of that type under another name, startup fails with `startup.kind_mismatch`.
- **Why:** The kind was found by its Rust type alone. A scene of "fighter" started in a game that calls the same type "scout", and every entity became a scout. Only a later save noticed.
- **Impact:** Only hosts can call it, so bricks and entities do not change. Every host that builds a `StartupPlan` passes one more argument. `eng-scene` passes the name in its registry.

## D080

- **Title:** Drawing shows what was sent in the latest tick
- **Recorded:** 2026-12-30
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-30 ([trace](traceability.md#22-input-and-recordreplay-design)): "We don't want to wait another tick after moving the hero. We want to move the hero and then show it", then "Go ahead with the described D051 change and record the decision."
- **Decision:** `Reader` in a draw system reads the events that were sent during the latest tick, however often the host draws. Bricks in a tick and entities still receive every event on the next tick. The event store keeps one tick, and a redraw of a tick matches the first draw.
- **Why:** An entity asks to be drawn after it changed, and the picture then waited one more tick, about 17 ms, for no gain: drawing is outside the tick and cannot change the game. This also wins back the tick that the input brick costs ([D081](#d081), [D024](#d024)). Letting entities hear bricks in the same tick would save it too, but conflicts with [D028](#d028) and [D040](#d040).
- **Impact:** Replaces [D051](#d051). Built on 2026-12-30 in the first PR of [step 08](../lld/08-input-replay.md#pictures-without-a-wait). Pictures of the two sample games are byte for byte the same, one tick sooner. Ten tests that expected the old tick changed. The file and line that each sent event carried are gone, because nothing read them. An event that the host sends straight into a tick, also through a control, no longer reaches `draw`. The review of the first PR found two planned bricks whose controls relied on it, `hud` and `debug`; [D083](#d083) settles what they become. The first picture is at tick 1, and tick numbers of earlier captures move by one. Exchanging the lists took about 0.1 microseconds for each draw on an M1 Pro. It also changes [D027](#d027): an entity that leaves in a tick is not in the picture of that tick.

## D081

- **Title:** A separate input brick turns keys into actions
- **Recorded:** 2026-12-30
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-30 ([trace](traceability.md#22-input-and-recordreplay-design)), choosing among three approaches: "I still want a separate input brick. I'm ready to accept this tradeoff."
- **Decision:** An entity holds the key bindings and sends them on every tick. The `input` brick compares them with the keys that the host reports and announces named actions.
- **Why:** Input mapping is a brick like every other feature, and bindings are an entity's values, so a game can change and save them. Mapping in each entity repeats the work in every game. Mapping in the host keeps settings outside entities.
- **Impact:** An entity reacts one tick, about 17 ms, after the key. [D080](#d080) removes the same time from the picture. This approves the approach, not the rest of [LLD 08](../lld/08-input-replay.md).

## D082

- **Title:** Approve LLD 08
- **Recorded:** 2026-12-30
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-30 ([trace](traceability.md#22-input-and-recordreplay-design)): "yes", answering "Do you approve the design, including those four choices?"
- **Decision:** Build step 08 as [LLD 08](../lld/08-input-replay.md) describes, in three PRs. The four choices: the host reports held keys on every tick; a session always records, so a bug can be saved after it happened; a replay that ends differently is a result and not an error; and a recording has no seed until something draws random numbers.
- **Why:** Reporting only presses and releases would make every entity count held keys. A recording that must be started first misses the bug nobody expected. A fixed bug should end differently.
- **Impact:** Follows [D080](#d080) and [D081](#d081). Ben approved [plan 08](../plans/08-input-replay.md) in chat the same day: "yes, i aprove the plam". The checklist asked for a seed in each recording; that part waits.

## D083

- **Title:** An entity receives a command that changes what is drawn
- **Recorded:** 2026-12-30
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-30 ([trace](traceability.md#22-input-and-recordreplay-design)): "yes entities recive the commends", about the commands of the planned `hud` and `debug` bricks.
- **Decision:** The event of a control that changes what is drawn goes to an entity. The entity keeps the value and asks to be drawn on every tick. A manifest whose control sends an event that the brick's own `draw` reads is rejected.
- **Why:** `draw` does not see what a control sends ([D080](#d080)), and a brick cannot remember it ([D042](#d042)). A saved game then also keeps what is shown.
- **Impact:** `brick.invalid_manifest` names the control. The controls `show-text` of `hud` and `set-overlay` of `debug` are gone from the planned manifests, and step 11 decides how an entity takes their place. The check found a test game of `eng-control` with the same mistake. A comment on PR 68, written by an agent from Ben's account, says that he moved the check from step 11 to this part of step 08.

## D084

- **Title:** A click keeps its place
- **Recorded:** 2026-12-30
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-30 ([trace](traceability.md#22-input-and-recordreplay-design)): "aprove the change put it in merge 69", answering whether PR 69 should let movement after a click wait for the next tick.
- **Decision:** In one tick, the pointer is reported at its last place before the first change of a mouse button. Movement after that change waits for the next tick. A change of a button after waiting movement waits with it. Keys of the keyboard do not wait.
- **Why:** The approved [LLD 08](../lld/08-input-replay.md) reported only the last place in a tick, so a click landed where the mouse went afterwards.
- **Impact:** Changes one rule of [D082](#d082). After a click the pointer is up to one tick, about 17 ms, late. Every further click in another place within that tick adds one more.

## D085

- **Title:** Build with Ben's aba-b stack instead of Superpowers and pstack
- **Recorded:** 2026-12-31
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-31 ([trace](traceability.md#23-the-aba-b-stack-runs-the-builds)): "lets turn off the agents md mandates and replace them with my own stack, i want us to use aba-b stack so we will use it." Asked to choose, he picked "Pin aba-b-stack" for the Devin config and "Keep it" for the portability machinery.
- **Decision:** Development follows the six phases of Ben's aba-b stack — Brainstorming, Blueprint, Build, Break, Merge, Learn — with `aba-b-mode` picking the phase and opening the skills that fit. `.devin/config.json` pins the aba-b stack alone for Devin. The portability machinery of [D063](#d063) stays and now vendors the pinned stack into `.process/`. Marrow keeps its own gates and documents: the vision check and independent review for every LLD ([D070](#d070), [D072](#d072)), Ben's approval of the LLD, the plan and every merge, the failing test first, `checks/verify.sh` as the definition of done, and this decision log. The stack's product files are not adopted: the vision is `AGENTS.md` and the HLD, a blueprint is the LLD plus its plan, and there is no VISION.md, story map or roadmap. Supersedes [D046](#d046).
- **Why:** Ben wrote the stack for this exact loop — one owner, agents build, only the owner merges — and the two third-party plugins pulled every session toward their own commands and contributor rules. The stack is itself built on pstack's poteto-mode, so the engineering standard chosen in [D046](#d046) carries over. Keeping the [D063](#d063) machinery costs little now that it vendors a first-party plugin, and it still carries the process to other projects and harnesses.
- **Impact:** [How we build](../../AGENTS.md#how-we-build) and `tools/process/PROCESS.md` rewritten in the same change; the header of the one unfinished plan (08) names the aba-b phases. `checks/test_process.py` enforces the mirror between them by comparing the phase table's first two columns row by row. The pinned repository is private: fetching it needs GitHub access, and an agent without access follows the table in `PROCESS.md` by hand. A sync reuses a pin whose exact commit is already installed instead of fetching it, and does all fetching before any copy, so a failed refresh leaves the last valid bundle and its pin record intact and `--check` passes again once the failed change is reverted. The guardrail rules ([D047](#d047)), the vision check and the merge rules are unchanged.

## D086

- **Title:** A faster mutation gate that tries the same mutants
- **Recorded:** 2026-12-31
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-31 ([trace](traceability.md#25-a-faster-mutation-gate)), about a mutation gate that took about 40 minutes a run in step 08: "suggest ways to keep the testing tight secure and determenistic but it should be much faster". Asked whether to prepare the slow test, the fix loop and the timeout as one PR, he answered: "yes, but verify it making things faster". To an estimate of about seven minutes a run he answered: "7 minutes is still not fast enough maybe we should break down the mutation process? i need it to be faster yet". Shown the measured runs, he asked: "how can we take this improvment and add it to the repo ?" His words approve the slow test, the fix loop and the timeout, and ask for a gate that is faster still and in the repository. One test program for `eng-control`, four mutants at once, no debug symbols, the fixed command words, the diff written without personal settings and the new checks are the agent's answer to that request, not choices that Ben named. His written approval of the merge of this change's PR decides them. With the PR open he wrote: "merge both, make sure we only touch the testing phase for both ! thats it, the purpose is for us to make the development phase faster! thats it".
- **Decision:** Development and test builds compile `bevy_ecs` and `eng-core` with `opt-level = 2`; debug assertions and overflow checks stay on. The nine test files of `eng-control` build as one test program, `tests/all.rs`. The gate tries four mutants at once and builds them without debug symbols. `bash checks/mutants.sh --missed` starts from the commit that the last run started from, tries only the mutants that run did not catch and what was edited since, and says that it is not the gate. A mutant's tests may take three times as long as the tests of the unbroken code, not five, before they count as a timeout. The words of the gate's command are fixed, and it writes its diff without personal git settings. What the gate is does not change: every mutant of the diff, in a copy of the tree, after the unbroken tests pass.
- **Why:** The tests were never the slow part: the whole workspace runs in 25 seconds. The time was inside each mutant, and it had four causes, found by timing one mutant. First, one test, `it_plays_to_each_tick_and_writes_a_file_for_it`, plays 1,234,567 ticks and took 5.6 seconds without optimisation, and 146 of the 168 mutants of step 08 PR 3 each waited for it. Optimised, it takes 0.28 seconds. Shortening that test would repair one test, and the next long replay would bring the wait back. Optimising every dependency made the test no faster and took a cold build from 20 seconds to 39; these two packages take it to 25. Second, macOS holds each newly built program for about a second on its first run, and a mutant of `eng-control` built ten test programs. As one program it builds two. Third, parallel jobs were refused while a mutant was dear, since they gave 1.5 times at four jobs and less at eight. With a mutant at three seconds they give 2.2 times. Fourth, no test reads debug symbols, and every mutant built them again. A failed fix cost a whole run because the gate had no way to repeat only what was missed. Two faster ways were refused. `--in-place` leaves a broken line in the source when a run is stopped, and one run in step 08 was stopped. `--baseline skip` calls every mutant caught when the tests already fail. A fresh agent then tried to break the change and showed five ways in which the gate could pass without doing its work. The worst is older than this change: with a personal git setting such as `color.ui = always`, cargo-mutants read the diff as empty and the gate passed without trying a mutant. A second fresh agent found the five closed and showed six more of the same kinds, among them a personal git attributes file that calls Rust files binary, with the same result as the colour setting.
- **Impact:** Measured on the 168 mutants of step 08 PR 3, on one Mac, one whole run each: 36 minutes 34 seconds before; 29 minutes 3 seconds with the optimised tick loop, on a machine that had grown busier; 10 minutes 20 seconds with one test program; 4 minutes 41 seconds with four jobs; 3 minutes 36 seconds without debug symbols. Alternating runs of a sample of 14 mutants took 151 and 149 seconds before, 101 and 100 with the tick loop, and 64 and 62 with one test program. After a whole run, `--missed` tried the one mutant that was not caught and no other, in 59 seconds. Every run tried all 168 mutants and found the same 30 unviable and none missed. **One mutant is now reported as a timeout that was reported as caught:** `Recorded::step` replaced by `Ok(())` fails ten tests and makes another never end. Cargo used to stop at the first test file that failed; in one program the test that never ends keeps the process alive. So that diff has two timeouts, not one, and the gate still exits with status 3 on it. A timeout never passes a mutant. To show that four jobs do not turn a missed mutant into a caught one, two test files were switched off in a copy: one job and four jobs both reported 97 caught, 40 missed, 30 unviable and 1 timeout, the same lists. Five tests wrote temporary files under fixed names, which two jobs would have shared; they are now named for their process. New checks, each with a rejected and an accepted case: `checks/architecture.py` rejects a manifest without the two `opt-level` lines, a profile, Cargo setting or compiler flag that undoes them, a profile that turns off debug assertions or overflow checks, a test file that a gathered test program does not name, and a key or second program that could switch the gathered one off. `checks/consistency.py` rejects any word in the gate's command that is not on its list, and a temporary file that is not named with `std::process::id()` or that shares its name with another in the crate. `checks/test_mutants.py` runs the script against a stand-in for Cargo and compares every word, the diff it wrote and the debug setting. Costs: a cold build takes about 5 seconds longer, and stepping through the kernel in a debugger shows less. One file of `eng-control`'s tests now runs as `cargo test -p eng-control --test all replay::`, so the commands in the plans of steps 03, 04, 05 and 08 that name `--test session` and the like no longer run as written. Four jobs load the machine while the gate runs. Not changed: `eng-brick`, `eng-gpu`, `eng-platform` and `render-retro` still build four or five test programs each. A changed file with an accent in its name stops the gate with exit status 6. No check sees a test that writes a fixed path such as `/tmp/name`, since a path that a command must refuse looks the same. Four folders that `scene_integration.rs` makes are left in the temporary folder after each run, as on main. A third fresh agent found the six closed and listed what still gets through. A file that git was told to skip (`git update-index --assume-unchanged`) is not in the diff. A Cargo setting outside the repository can still undo the optimisation. A test file can switch itself off with `#![cfg(any())]`, as on main. Two tests can share a temporary file through one helper called with the same name. And somebody who edits `checks/mutants.sh` to cheat on a path that its tests do not run is not stopped: the checks guard against mistakes, not against intent. The gate still runs by hand, not in CI. Two reviews of the PR found more. After a run of one task from `HEAD`, `--missed` without a base went back to `origin/main` and tried mutants that the task's run never had; a run now keeps the commit it started from inside its results, and `--missed` with another base is refused. Results that a later run leaves in place, because its diff held no mutant, keep their own commit. The check on the gate's command read the assignments of a variable and could miss one; the command now holds the fixed word `${missed:+--iterate}` and no variable. The session tests delete their files through a guard, so a failed test leaves none. And `checks/architecture.py` read the `clippy.toml` of a worktree inside the checkout as an override, so `verify.sh` failed while another session worked there; it now skips a folder that is a checkout of its own.

## D087

- **Title:** The Narrow language is optional and comes last
- **Recorded:** 2026-12-31
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-31 ([trace](traceability.md#24-narrow-leaves-the-critical-path)): "we leave the language interpetor to the end, this is a side project that we will use if we gain enough information and gurdrails based on what we learned on this project, so move it to the last step which is entiery optional", and "lets keep the numbers stable, and move the orders so we start to implement everything other then that, after we are done with all of the rest we will come back see if we have enught for the superset and then we will decide if the work if narrow or no". This matches the [HLD](../hld/marrow-mvp.md) recommendation to start with Rust plus lints and to build the language only when mistakes or compile waits prove the need.
- **Decision:** Steps 09 (the Narrow development interpreter) and 13 (Narrow to Rust generation) leave the main build order and come after step 15, both entirely optional and both in `narrow-lang`. Nothing in the engine needs them: gameplay bricks (11) and the testing harness (12) drop "needs 09", the brick library (14) drops it, and build/export (15) drops "needs 13" — generated Rust joins a build only if Narrow is ever built. LLD numbers are stable identifiers, assigned once like decision IDs; a reorder never renumbers. After step 15, review what the project learned — mistakes that lints cannot stop, compile waits, lints that keep firing — and decide then whether to build Narrow at all.
- **Why:** Narrow is an authoring layer, not a capability: a brick written in Narrow and the same brick written in Rust do the same thing, so deferring it costs the engine nothing. Building a compiler before knowing which mistakes survive the lints risks designing the wrong guardrails.
- **Impact:** Refines [D003](#d003): `narrow-lang` still owns the language if it is built; only its place in the order changes. Historical references to steps 09 to 15 in this log and in the trace stay valid because the numbers do not move. The build-order list in [AGENTS.md](../../AGENTS.md#build-order-llds), the `Needs` lines of LLDs 11, 12, 14 and 15, and [TASKS.md](../TASKS.md) change in the same PR. `eng-script` stays "later". If Narrow is never built, nothing is missing. Since [D088](#d088), later the same day, steps 09 and 13 hold a framework instead of a language, and `eng-script` has no use left; their place, their numbers and the choice after step 15 stay as decided here.

## D088

- **Title:** Narrow is a framework, not a language
- **Recorded:** 2026-12-31
- **Status:** Accepted
- **Source:** Ben in a call on 2026-12-31 ([trace](traceability.md#26-narrow-becomes-a-framework)); speech recognition wrote the words down: "we'll call it narrow, okay? So we are refactoring for it from being a language to being a framework. That have all of those built-in guidelines and guardrails that we already used and already committed to be inside of it", and "We will push it to be on the end of the development". Three parts are the agent's proposals, not choices that Ben named: how the work divides between steps 09 and 13, dropping the planned crate `eng-script`, and no longer counting compile waits as a reason to build Narrow. His written approval of the merge of this change's PR decides them.
- **Decision:** Narrow is a framework in plain Rust with the project's guidelines and guardrails built in as code: APIs, types, lints and checks. It has no syntax, parser, interpreter, bytecode or code generator. Step 09 becomes the framework and step 13 becomes its verification, which runs the checks in any game project. Both stay in `narrow-lang`, optional and last, and no other step moves. The planned crate `eng-script`, the host of the interpreter, leaves the plan.
- **Why:** Ben wants the rules inside what a game is built with, so that the builder does not have to think about them: "If I can just do the verification and the guardrails inside the framework, that would be preferable." A language would need its own compiler, error messages and tools, and agents know Rust but no new language. His example is Dune, the framework of Lauren Tan's team, which [bans `useEffect` in product code and allows it only in places inside its own APIs](https://sozai.app/transcript/all-code-is-slop-lauren-tan-spacexsi/index.md).
- **Impact:** Supersedes [D003](#d003) and keeps two parts of it: Rust bricks come first, and an exported game holds no development tool. [D087](#d087) stands: whether to build Narrow at all is decided after step 15. One of its reasons no longer counts. Compile waits were a reason to build an interpreter, and a framework does not shorten them, so changing a brick's code means a rebuild; reload of scenes and assets stays in step 10. LLDs [09](../lld/09-narrow-framework.md) and [13](../lld/13-narrow-verification.md) are new outlines under their old numbers. LLDs 00, 01a, 03, 05, 14, 15 and 15a no longer describe an interpreter or generated code, so step 15 needs nothing from step 13. This also closes the first point of the review on PR 72. LLDs 01a, 03 and 05 are approved designs; only their words about Narrow change. [D017](#d017) and the second design principle still say that the runtime runs "systems and scripts"; those are Ben's five parts, so the word stays until he says otherwise. The [HLD](../hld/marrow-mvp.md) is kept as written and still says "language", as do older entries here and in the trace. The README and rules of the `narrow-lang` repository need the same change there.

## D089

- **Title:** One test program each for four more crates
- **Recorded:** 2026-12-31
- **Status:** Implemented
- **Source:** [D086](#d086), which gathered the test files of `eng-control` and named these four crates as not changed. The session that prepared D086 handed the work to a second session ([trace](traceability.md#27-one-test-program-for-four-more-crates)). Ben has not confirmed it; the PR asks him.
- **Decision:** `eng-brick`, `eng-gpu`, `eng-platform` and `render-retro` each build their test files as one program, `tests/all.rs`, written as the one of `eng-control` is: `autotests = false`, one `[[test]]` with `name` and `path`, and a file of `mod name;` lines and comments. The four test files of `render-retro` each named the folder `tests/stage/` that they share; the program now names it once, and the files say `use crate::stage::*`. No test, no line of source, no check and no script changes.
- **Why:** The mutation gate builds and starts every test program of a crate again for each mutant, and macOS holds each newly built program for about a second on its first run ([D086](#d086)). These crates built four or five programs each. Each was read first for what one process changes, and nothing stood in the way. No test in them writes a temporary file, sets an environment variable or keeps a static; the logs in `eng-brick` are leaked anew by each test. No file starts with `#![cfg]`. The helper macros of `eng-brick` stay inside the file that defines them. The windowed proof and the tests that set `ENG_GPU_ADAPTER` are in the testing suite, which is not touched; `tests/windowed.rs` of `eng-platform` only parses the setting's values. The GPU tests of one file already ran at once in one process, each with its own session, and a run starts as many tests at once as before: one for each core. A rule that every crate with two test files must gather them was not added: `eng-core`, `eng-scene`, `eng-cli` and the testing suite still have two to ten, and gathering them was not asked for.
- **Impact:** The same tests run. `cargo test --locked -p <crate> -- --list`, with the file name put before each name, gives the same list before and after: 49 names for `eng-brick`, 37 for `eng-gpu`, 40 for `eng-platform` and 63 for `render-retro`, unit tests and doctests included. The gathered GPU programs of `eng-gpu` and `render-retro` then ran 60 times each, eight at once, and passed every time. Measured on one Mac that was also playing music, with the gate's own command run by hand in two copies of the tree, on the mutants of these four crates only. A sample of 124 mutants, every sixth of the 741 in the lines changed since 24 December, alternating: 328 and 311 seconds before, 264 and 278 after, about 15 percent less. All four runs gave the same lists: 84 caught, 23 missed, 17 unviable and no timeout. All 877 mutants of the four crates, one run each: 24 minutes 19 seconds before and 17 minutes 45 seconds after, 27 percent less. Both runs gave the same lists: 601 caught, 143 missed, 133 unviable and no timeout. **No mutant changed from caught to timeout**, or in any other way. In the whole runs the tests of one mutant took 2.3 seconds before and 1.0 after in `eng-brick`, 5.5 and 2.8 in `eng-gpu`, 2.2 and 1.2 in `eng-platform`, and 4.9 and 4.4 in `render-retro`, whose tests draw for about four seconds whatever starts them. Half of the sample was `render-retro`, which is why it gained less than the whole. So the gain is real and smaller than the one in `eng-control`, where nine programs became one and the tests themselves took a second. `checks/architecture.py` already rejected each of the 17 files while its crate had `autotests = false` and no program named it, and accepts them now. The `dead_code` exemption on `tests/stage/` said that each test file uses its own part; in one program the compiler showed the one part that no file used, a number in the stage's entity, and both are gone. Costs: one file's tests now run as `cargo test -p eng-brick --test all resolve::`, so the commands that name `--test manifests`, `--test control`, `--test resolve` and `--test input` in the plans of steps 02, 03 and 08 and in [D038](#d038) no longer run as written. The gate sets a mutant's time limit from the time of the unbroken tests, which fell from about 19 seconds to about 11 for these crates, so the limit fell from about a minute to about half a minute. A mutant that fails one test and makes another never end is a timeout in one program, as [D086](#d086) found. Not changed: `eng-core` and `eng-scene` with three test files each, `eng-cli` with two and the testing suite's scenarios with ten.

## D090

- **Title:** Content may change between ticks
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q1 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q1, option A) Content may change while a game runs. The host publishes whole revisions between ticks, and bricks stay read-only.
- **Why:** Restarting for every change (B) adds nothing but loses the running world. Entities holding the revision number (C) makes it visible but changes every request and entity.
- **Impact:** Changes a reason of [D068](#d068), which says that the library never changes while a game runs. Content may now change while a game runs, but only as whole revisions that the host publishes between ticks, and bricks stay read-only. D068 is otherwise kept as written. Verify with the reload proofs of [LLD 10](../lld/10-assets.md#proof).

## D091

- **Title:** A changed scene applies only to a new world
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q2 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q2, option A) Only a new world uses a changed scene, from tick 0, on `--restart`.
- **Why:** Replaying the recorded calls up to the old tick (B) keeps your place, but a call that names an entity by number can hit another one. Writing into live entities (C) breaks the entity rule.
- **Impact:** A changed scene gives up your place in the running game. Verify that a changed prefab leaves the world until `--restart`.

## D092

- **Title:** Items are named by an ID in `assets.json`
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q3 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q3, option A) An item is named by its ID in `assets.json`.
- **Why:** Naming by path (B) needs no manifest for images, but sprites, maps and fonts have no file of their own. Naming in Rust code (C) allows no reload.
- **Impact:** Moving a file changes no scene. The manifest must list each item.

## D093

- **Title:** The packed form is our own format
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q4 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q4, option A) A pack is our own format: a header, a sorted index and the files.
- **Why:** Zip (B) opens with standard tools but needs a new crate and blanked timestamps. Tar (C) has the same costs and no index.
- **Impact:** About 100 lines of our own code and no new crate. Standard tools cannot open a pack. Verify that one project packed from two folders gives the same bytes.

## D094

- **Title:** The `png` crate reads PNG
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q5 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q5, option A) PNG files are read with the `png` crate.
- **Why:** The `image` crate (B) reads many formats but weighs much more. Our own inflate (C) needs no crate but is new code on untrusted bytes.
- **Impact:** Adds one small, widely used dependency. Only PNG is read.

## D095

- **Title:** The `gltf` crate reads glTF
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q6 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q6, option A) glTF is read with the `gltf` crate without its extras. We check bounds and features.
- **Why:** Our own reader on `serde_json` (B) needs no crate but is about 300 lines of offset arithmetic to get right.
- **Impact:** Adds one dependency, which parses and validates. Verify the refusals of [LLD 10](../lld/10-assets.md#proof), such as an accessor past its end and a node cycle.

## D096

- **Title:** Sounds are 16-bit WAV, read by our own code
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q7 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q7, option A) Sound files are 16-bit WAV, read by our own reader and decoded to samples in `eng-assets`. Step 11 plays them.
- **Why:** The `hound` crate (B) means less code of ours. OGG Vorbis (C) gives smaller files but needs a larger decoder.
- **Impact:** No new dependency. Sound files are larger than compressed ones, and the reader is ours to test.

## D097

- **Title:** Files are watched by polling, only in `play --watch`
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q8 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q8, option A) Files are watched by polling with `std`, only in `play --watch`.
- **Why:** The `notify` crate (B) is faster but brings code per operating system. Watching in live sessions too (C) means less to call, but content changes that the agent did not ask for.
- **Impact:** No new dependency. A live session changes content only when asked. Verify that a delete-and-rename save is taken once and a half-written file is not.

## D098

- **Title:** `record` writes the packs beside the recording
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem, asked about the nine design questions: "I already told the tech architect about my decision and I confirmed it". The answer to Q9 is the design's recommended option A in [LLD 10](../lld/10-assets.md#open-decisions-for-ben). This confirms that answer, not the rest of the LLD or its plan.
- **Decision:** (Q9, option A) `record` writes the packs beside the recording, so a replay uses the recorded content.
- **Why:** Recording only the digest and refusing on a difference (B) is small, but the recording dies with the edit. Using today's files (C) can change pictures silently.
- **Impact:** Replays are exact. Costs disk in proportion to content times changes, and up to 1 GiB of memory in a session. Verify that a recording replays with equal pictures after its files are changed and deleted.

## D099

- **Title:** Approve LLD 10 and plan 10
- **Recorded:** 2027-01-01
- **Status:** Accepted
- **Source:** The build brief for this work, about [LLD 10](../lld/10-assets.md) and [plan 10](../plans/10-assets.md), from the parent of the run: "Tech Architect's approved design for marrow-engine step 10 assets and the six-PR, seventeen-task build plan on branch design/10-assets is approved by Ben. Start the implementation now". Ben on a voice call on 2027-01-01 at about 09:50 Asia/Jerusalem confirmed the answers to the nine design questions and told the team to proceed with the build. Ben's quoted words, about those questions: "I already told the tech architect about my decision and I confirmed it".
- **Decision:** Build step 10 as [LLD 10](../lld/10-assets.md) and [LLD 10a](../lld/10a-asset-compilation.md) describe, in the six PRs of [plan 10](../plans/10-assets.md), with Q1 to Q9 as [D090](#d090) to [D098](#d098).
- **Why:** The plan creates no file before the design and the plan are approved, and the answers to Q1 to Q9 alone did not approve them.
- **Impact:** The build of step 10 starts. Each PR still stops for Ben's approval before it is merged.
