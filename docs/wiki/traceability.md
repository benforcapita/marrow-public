# Marrow: from design to a running kernel

**Development trace | 20-21 December 2026 | Baseline 9666c1e**

We started with a question: **Can an agent run a reproducible simulation
without first building a game, a renderer or an editor?** By the third merge,
Marrow could run an empty world for exactly 120 ticks. Test systems showed
that the same seed and schedule reproduced the same sequence of events.

This is a guided review of the first three merges. Follow the numbered
steps for the history, or jump to [one tick in the code](#06-follow-one-tick),
[verification](#08-reproduce-the-evidence) or [remaining work](#09-where-the-evidence-stops).
Section 11 covers [the five-part kernel](#11-the-five-part-kernel) that followed,
section 12 the [brick system](#12-day-three-the-brick-system), and section 13 [how agents build](#13-day-four-how-agents-build).
The [decision log](decisions.md) records individual choices; the
[checklist](../TASKS.md) tracks work. Decision IDs are not chronological.

## 01 Establish the starting point

The initial commit, `7c4c40c`, contained a README and agent instructions, not a Rust engine. Ben's
[research and high-level design](../hld/marrow-mvp.md) supplied the goals,
alternatives and 15-step build order. The shared research link required a
login, so Ben provided the Markdown export. We kept it intact rather than
editing later decisions back into the original proposal.

```mermaid
flowchart LR
    A["20 Dec<br/>Mission and research"] --> B["PR 1<br/>Plan and guardrails"]
    B --> C["PR 2<br/>ECS boundary"]
    C --> D["PR 3<br/>Runtime, CLI and wiki"]
    D -.-> E["Next<br/>Brick contracts"]
```

All three merges were on 21 December. Times are UTC. Each row names
the change as reviewed and the result of the verification run on the merged
commit. PRs before 21 are older than the public repository, so they have no link.

| Merged | Work that entered main | Merge and evidence |
| --- | --- | --- |
| 04:34 | PR 1: `e26434c` plan, then `9a73f85` development checks | `5736381` · CI run 50729060423 passed |
| 08:21 | PR 2: `3dfdfe1` added the ECS adapter design, not the implementation | `f9d4598` · CI run 50759214609 passed |
| 08:50 | PR 3: `458384b` implemented the runtime, recorded Option B and added the wiki | `9666c1e` · CI run 50763843101 passed |

Ben authorized the first merge while its checks were running; they passed
afterward. PRs 2 and 3 had passing checks before merge. A successful merge
does not mean every proposal in its documents was approved or implemented.

## 02 Turn the mission into boundaries

Ben wanted a lightweight engine that could grow without accumulating game
features in its core. We translated that into a first test: if removing every
brick prevents an empty world from running, the kernel owns too much.

| Question | Reasoning and decision | Result at this baseline |
| --- | --- | --- |
| What belongs in the kernel? | Built-in gameplay would couple unrelated games. [D001](decisions.md#d001) puts features in replaceable bricks. | [LLD 00](../lld/00-architecture.md) defines dependencies. The empty runner works; swapping providers is still planned. |
| How does an agent operate it? | An editor would create a second interaction path. [D002](decisions.md#d002) calls for one command set with machine-readable responses. | The CLI runs a bounded simulation. [Live RPC and MCP](../lld/03-control-api.md) are designs only. |
| Does the compiler ship with a game? | Fast reload and small exports require different execution paths. [D003](decisions.md#d003) places language tooling in `narrow-lang`, not the runtime. | Rust callbacks work now. Neither Narrow backend is implemented here. |
| Does simulation require a graphics device? | A renderer tied to the loop would make headless tests depend on graphics. [D004](decisions.md#d004) makes `render-retro` a provider, not a kernel dependency. | The runner needs no display. [Rendering and capture](../lld/07-render-retro.md) remain planned. |

The compiler question led to a separate architecture design and two more
detailed plans for [asset preparation](../lld/10a-asset-compilation.md) and
[build orchestration](../lld/15a-build-orchestration.md). The solid path
below exists. Dotted paths show how the proposed tools would join it.

```mermaid
flowchart TB
    CLI["eng run"] --> K["Marrow runtime"]
    N["Narrow source"] -.-> IR["Checked program"]
    IR -.-> Dev["Development interpreter"]
    IR -.-> Rust["Generated Rust"]
    Rust -.-> Runner["Compiled game runner"]
    Dev -.-> K
    Runner -.-> K
    K --> W["Private ECS world"]
```

The source HLD both includes and defers Rust generation. We followed the
[repository build order](../../AGENTS.md#build-order-llds): step 09 is the
interpreter and step 13 is Rust generation. Neither blocks the first native run.

## 03 Make development mistakes reproducible

Ben asked how repeated errors could improve the development process itself.
The first idea was a new lint for every failure. We kept the goal but changed
the mechanism: a compiler error that already catches a typo does not need a
second detector. A legal Rust program that violates a Marrow invariant does.
That distinction became [D013](decisions.md#d013).

```mermaid
flowchart TD
    F["Reproduce the failure"] --> Q{"Existing check catches<br/>the cause early?"}
    Q -->|Yes| Fix["Fix the caller"]
    Q -->|No or repeated misuse| Guard["Change the API or type first"]
    Guard --> Check["Add a focused lint or regression test as needed"]
    Check --> Pair["Reject the bad case and accept the valid case"]
    Pair --> Verify["Run the original command and shared checks"]
    Fix --> Verify
```

Three concrete problems shaped the first implementation:

| Problem encountered | What changed | How to inspect it |
| --- | --- | --- |
| Rust accepts a swapped seed and frame count if both are plain integers. | Use distinct `Seed` and `FrameCount` types, not a comment about parameter order. | RunReport examples include a valid construction and a compile-fail case. |
| A system can legally call `Instant::now()` or hide it behind an alias. | Resolve the function and owning type in a Dylint rule, scoped to `eng_core`. Platform pacing stays legal. | Lint tests check diagnostic IDs and lines, a valid neighbor and a missing plugin. |
| Dylint 6.7 required a newer compiler than the engine's Rust 1.97.1 pin. | [D014](decisions.md#d014) isolates compiler tooling on a [pinned nightly](https://github.com/benforcapita/marrow-public/blob/06744480f08f20d01f06cd0bce3d574c5c654dd4/lints/rust-toolchain.toml) rather than moving the runtime to nightly. | Compare bootstrap, [local verification](https://github.com/benforcapita/marrow-public/blob/06744480f08f20d01f06cd0bce3d574c5c654dd4/checks/verify.sh) and CI. |

Ben clarified that guardrails apply to every change, including instructions.
We put the workflow in [AGENTS.md](../../AGENTS.md) and [CLAUDE.md](../../CLAUDE.md).
The first guardrails were built before the loop, but maintaining them is
ongoing work, not a completed phase.

## 04 Choose the ECS and the public boundary

Two separate questions came up. **Which backend?** Ben chose standalone
`bevy_ecs` ([D005](decisions.md#d005)): a custom ECS would duplicate storage
and scheduling work, while full Bevy would bring in more engine than needed.
**What do callers see?** PR 2's original design
left that open. This allowed the private scheduler to start before committing
to a public query syntax.

```mermaid
flowchart TD
    Q{"How much should Marrow wrap?"}
    Q --> A["A: re-export Bevy<br/>Upgrades reach every caller"]
    Q --> B["B: own the boundary<br/>Keep familiar queries"]
    Q --> C["C: independent query model<br/>Duplicate backend work"]
    B --> API["Marrow types and declared access"]
    API --> Private["Private adapter"]
    Private --> ECS["bevy_ecs storage and execution"]
    style B fill:#d3f3df,stroke:#187549,color:#143626,stroke-width:3px
```

After comparing the three options, Ben chose **B** ([D006](decisions.md#d006)).
This settled who owns the interface, not the final `Query` signatures.
The [current LLD 01a](../lld/01a-ecs-adapter.md) and [brick LLD](../lld/02-brick-system.md)
carry that distinction forward.

The first dependency test showed that a renamed `bevy_ecs` dependency
outside core was not rejected. [D015](decisions.md#d015) added two checks
because the two ways to leak Bevy are different:

1. **Dependency leak:** inspect Cargo's resolved package identities, not import spelling. Graph tests reject direct normal, development and build edges outside `eng-core`.
2. **Signature leak:** a legal dependency inside core could still expose `World`. The [verification script](https://github.com/benforcapita/marrow-public/blob/06744480f08f20d01f06cd0bce3d574c5c654dd4/checks/verify.sh) enables Cargo's private dependency check and core denies exported private dependencies.

The workspace pins `bevy_ecs` 0.20.1 with defaults off.
The core manifest adds `debug` for test
shuffling only. Neither check alone proves that every private import inside
core stays in the adapter.

## 05 Build the smallest runnable kernel

We turned [LLD 01](../lld/01-kernel-runtime.md) into a bounded experiment.
The rows below are the review order inside `458384b`, not separate commits.
These are implementation choices, not claims of individual sign-off by Ben.

| Decision and constraint | Implementation to review | Evidence |
| --- | --- | --- |
| [D007](decisions.md#d007) Count completed ticks, not elapsed wall time. | Runtime::run checks the whole batch before stepping. `step()` calls `run(1)`. Time is ticks divided by 60. | `overflow_rejects_the_whole_batch_without_poisoning` verifies that a smaller valid request still succeeds. |
| [D008](decisions.md#d008) Independent runs must not share random state. | SplitMix64 uses explicit wrapping arithmetic and one seed per world. | `replay_reference_vector` checks known outputs, not just two copies of the same algorithm. |
| [D009](decisions.md#d009) Two readers must see the same events. | Events swaps current and pending batches. Immediate delivery would depend on registration order. | `batch_and_interleaved_steps_observe_the_same_stream` checks visibility, expiry and independent worlds. |
| [D010](decisions.md#d010) Serial execution alone does not define order. | The builder is consumed on startup. The adapter chains callbacks. FrameView cannot draw randomness. | `unordered_writers_are_rejected`, `shuffled_schedule_preserves_trace` and compile-fail examples cover different failure modes. |
| [D011](decisions.md#d011) A failed system may already have written state. | Typed failures retain context. The runner skips later callbacks and refuses to resume rather than pretending to roll back. | `startup_failure_returns_no_runtime` and `a_failed_tick_cannot_resume_or_reach_later_systems` check both entry points. |
| [D012](decisions.md#d012) Agents need an unambiguous result. | CLI owns argument validation and `serde_json` output. Core has no terminal dependency. | Process tests check stdout, stderr and exit codes. Injected failures test error mapping without a debug flag. |

## 06 Follow one tick

Read the diagram from top to bottom. The command starts an empty world;
the callbacks here come from test fixtures. The distinction matters because
the command's final frame count alone cannot prove correct event delivery.

```mermaid
sequenceDiagram
    participant R as Runtime
    participant A as Adapter
    participant E as Events
    participant S as Systems
    R->>A: Initialize at tick 0
    A->>S: Startup once
    S->>E: Queue 10 and 20
    R->>A: Attempt tick 1
    A->>E: Promote pending batch
    A->>S: FixedUpdate in declared order
    E-->>S: Both readers see 10 and 20
    S->>E: Queue 30 for tick 2
    alt All callbacks succeed
        A->>S: Update with read-only view
        A-->>R: Success
        R->>R: Commit tick 1
    else FixedUpdate fails
        A-->>R: First error, skip later callbacks
        R->>R: Keep count at 0 and reject retries
    end
```

**Code review route:** parse and initialize
→ check the batch
→ advance and dispatch
→ swap buffers
→ limit callback access
→ verify the result.
The [kernel walkthrough](kernel.md) shows the next two ticks.

## 07 Preserve the reasoning

Ben asked that new contributors be able to reconstruct the work without
the conversation. [D016](decisions.md#d016) put the wiki in the same Git
history as the code. We backfilled 16 decisions, distinguishing accepted
direction from choices observed in the implementation. The date a record
was written is not necessarily the date the decision was made.

The [contributor workflow](contributing.md) describes how to add or supersede
a decision. The [PR template](https://github.com/benforcapita/marrow-public/blob/06744480f08f20d01f06cd0bce3d574c5c654dd4/.github/pull_request_template.md) asks
for IDs and evidence. [Wiki checks](https://github.com/benforcapita/marrow-public/blob/06744480f08f20d01f06cd0bce3d574c5c654dd4/checks/test_wiki.py) catch missing
fields, duplicate IDs and broken local links. They cannot detect a decision
that someone never wrote down.

## 08 Reproduce the evidence

These commands belong to the baseline. Later code renamed the tests and dropped
the seed flag, so check the baseline out in its own folder first:

```sh
git worktree add ../marrow-baseline 9666c1e
```

From that folder, after [tool setup](../../README.md#development-checks):

```sh
source checks/env.sh
cargo run -q -p eng-cli -- run --headless --frames 120 --seed 7
cargo test -p eng-core shuffled_schedule_preserves_trace
cargo test -p eng-core batch_and_interleaved_steps_observe_the_same_stream
cargo test -p eng-cli --test headless
bash checks/verify.sh
```

At `9666c1e`, the first command after setup prints `{"frames":120,"seed":7}`.
That means two seconds of simulation, not two seconds of waiting or 120
rendered images. The shuffled test compares 240 ordered records from two
writers over 120 ticks. It advances once more to read the final pending batch.
The interleaved test checks the same stream with batched and individual steps.

The baseline suite passed **23 tests**: 7 kernel tests,
4 CLI tests, 4 Rust documentation examples and 8 Python checks. Formatting,
Clippy and Dylint ran separately. The PR run 50762294494 and the merged run
50763843101 are separate evidence. No sample game or visual capture existed to
test.

## 09 Where the evidence stops

- **Proven for these fixtures:** bounded stepping, repeatable traces, next-tick events, error handling and restricted callback access. This is not proof of determinism for arbitrary future bricks.
- **Proposed, not approved:** a separate kernel validation and benchmarking design, tentatively LLD 01b. Long runs, peak memory, throughput regressions and cross-platform trace equivalence are not established by the current tests.
- **Next planned milestone:** [LLD 02](../lld/02-brick-system.md). The first fixture should copy a readable `Source` into a writable `Target`, reject mutation of `Source` and reject an undeclared resource before startup. No brick-facing query API has shipped.
- **Still open:** [scene format, first sample, collision, library storage and license](../README.md#decisions-for-ben). A recommendation is not a decision.

For a later milestone, append the original question, alternatives, decision
IDs, implementation links, verification evidence and remaining limits.
Keep the baseline commit visible so readers can distinguish later changes
from what the first kernel actually demonstrated.

## 10 What changed after the baseline

Code links above point to the baseline, so they keep matching the text. These
decisions of 22 December changed what it describes:

| Baseline | Now |
| --- | --- |
| The kernel owned the seed and generator ([D008](decisions.md#d008)) | [D018](decisions.md#d018) moved randomness out of the kernel. [D033](decisions.md#d033) removed the early brick implementation and deferred the feature. PR 4 first planned this with a stored generator and was closed unmerged. |
| Scenes, assets, commands and the platform were kernel crates | [D017](decisions.md#d017): the kernel has five parts |
| Systems shared one context and ran in registration order ([D010](decisions.md#d010)) | [D019](decisions.md#d019): systems ask for what they touch, and shared data needs an order |
| One changing slot and one reading slot per tick | [D021](decisions.md#d021): `prepare`, `simulate`, `react` and a separate `draw` |
| No entities for bricks | [D022](decisions.md#d022) and [D027](decisions.md#d027): creation, interaction and removal on separate ticks |
| Events on the next tick ([D009](decisions.md#d009)) | [D028](decisions.md#d028): unchanged for every phase; drawing reads the latest tick since PR C of [plan 02](../plans/02-close-the-gaps.md) |
| Systems could query and create entities | [D041](decisions.md#d041), 23 December: bricks reach entities only through events |
| Test fixtures inside the kernel | [D029](decisions.md#d029): a [testing suite](kernel.md#the-testing-suite) of bricks |

## 11 The five-part kernel

**22 December 2026 | PR 5 | Kernel and suite at 46a8b88**

**Question:** does the kernel hold only what every game needs, and can bricks
really work together through it? A review against Ben's article found that it
could not yet: there were no entities, a missing order was never noticed, and
the kernel owned a random generator.

| Choice | Alternatives considered | Decision |
| --- | --- | --- |
| Five parts, everything else outside | Scenes, assets, commands and platform in the kernel | [D017](decisions.md#d017) |
| Seed as a stateless brick | A stored generator with one shared stream | [D018](decisions.md#d018) |
| Systems state what they touch as parameters | One shared context; access declared separately | [D019](decisions.md#d019) |
| Three phases and a separate draw, all adjustable | Unity's full lifecycle; one changing slot | [D020](decisions.md#d020), [D021](decisions.md#d021) |
| Creation, interaction and removal on separate ticks | Everything at the end of the same phase | [D022](decisions.md#d022), [D027](decisions.md#d027) |
| Events read on the next tick | Later phases read them in the same tick | [D028](decisions.md#d028) |
| Test through bricks with one checker | Fixtures and checks inside the kernel | [D029](decisions.md#d029) |

**The code then** had the builder and ticks in `runtime.rs`, phases and order in
`schedule.rs`, entity changes in `ecs/adapter.rs`, and `Query`, `View` and
`Entities` in `ecs/adapter/query.rs`. [Section 12](#12-day-three-the-brick-system)
replaced much of it.

**Evidence:** `bash checks/verify.sh` passed locally and in CI run 51029963542.
Six scenarios passed. Eight deliberate kernel breaks in a throwaway copy were
each caught by the suite. On an M1 Pro, a tick with 10,000 moving entities, 1,000 creations and
1,000 removals took about 0.33 ms of the 16.7 ms available.

**Limits:**

- Two rules rely on brick authors: choose targets with `Query`, and send hits as events. The kernel cannot stop a brick from changing another entity directly.
- Timings come from one machine, without drawing. Long runs, memory, other platforms and parallel systems are not measured.
- Bricks are chosen in Rust code, not from a file. Device input has no way into a tick yet ([step 08](../lld/08-input-replay.md)).
- A component cannot be added to or removed from an existing entity.
- The test bricks prove the kernel, not future game bricks.

**Next:** [day three](#12-day-three-the-brick-system).

## 12 Day three: the brick system

**23 December 2026 | PR 6, PR 7, PR 8 | main at d7d67c5**

**Question:** how does a game choose its bricks from a file, and how do we know
the choice is valid before anything runs?

| Merged (UTC) | Work that entered main | Main CI |
| --- | --- | --- |
| 04:47 | PR 6: the full [LLD 02](../lld/02-brick-system.md) design | CI run 51250077278 passed |
| 05:08 | PR 7: approval recorded, `seed-manager` removed | CI run 51253388962 passed |
| 08:15 | PR 8: `eng-brick` reads and checks `brick.toml` and `game.toml` | CI run 51284385992 passed |

| Choice | Alternatives considered | Decision |
| --- | --- | --- |
| Conflicting systems need an explicit order; ties go by name | Leave ties unspecified; settle conflicts by name too | [D030](decisions.md#d030) |
| The game lists every brick with an exact version | A package solver; dynamic loading | [D031](decisions.md#d031) |
| One control bus, with writes at the start of a tick | Changing the game while systems run | [D032](decisions.md#d032) |
| Shared infrastructure first, no production bricks | Finishing `seed-manager` in step 02 | [D033](decisions.md#d033) |
| Parse with `serde` and `toml`, in `eng-brick` only | Parser dependencies in `eng-core` | [D034](decisions.md#d034) |
| Bricks are independent and work through events | Bricks that query components and require each other, as the rules and LLD 02 said | [D036](decisions.md#d036) |
| Only the runtime creates entities | Systems that list what they create; a check at creation | [D037](decisions.md#d037) |
| Resolve without dependencies between bricks | Named requirements with a cycle check | [D038](decisions.md#d038) |
| An entity subscribes to events and changes itself | An event manager that applies each change | [D039](decisions.md#d039) |
| One step per tick | Apply an event's change in the tick it is sent | [D040](decisions.md#d040) |
| The code makes it impossible for a brick to reach an entity | State the rule in documents only; check access when the game starts | [D041](decisions.md#d041) |
| A Rust brick must match its manifest exactly | Let the manifest win quietly; a derive macro in its own crate | [D044](decisions.md#d044) |
| Bricks have no memory | A copy inside each brick, with fewer events | [D042](decisions.md#d042) |

### Conversation

| Ben asked or directed | Outcome |
| --- | --- |
| Pull the latest changes, show the status and what is needed to continue | `main` moved from `9cb9261` to `d7d67c5`. Status and next steps are in [where we left off](../TASKS.md#where-we-left-off). |
| Keep the whole conversation, with questions, decisions and reasons, in the trace and trackers for day three | [D035](decisions.md#d035) and this section |
| Keep this session to Marrow only | Other projects are handled separately and not recorded here. |
| Asked how a system should declare what it creates, Ben answered that bricks cannot create entities. The runtime does, through the ECS, and registers them with the bricks they use. | [D037](decisions.md#d037). Neither suggested option was right. |
| Asked how Rust types should publish their fields, Ben answered that they export the events they use, not types. Entities use bricks, not the other way around. | [D036](decisions.md#d036). The suggested `#[derive(Component)]` for bricks is dropped. |
| Commit the resolver and push it, to go over later | [D038](decisions.md#d038), on a branch for review |
| Told that this changes the architecture, Ben disagreed: it is exactly what he wanted bricks to be. | The intent did not change. The written rules and code had drifted from it, and [D036](decisions.md#d036) lists where. |
| The system is modular and dependency free, and no brick knows about another | `brick.toml` can no longer name another brick or a requirement ([D038](decisions.md#d038)). |
| Asked what changes an entity after a brick sends an event, Ben answered that events are immutable and the entity changes itself. | [D039](decisions.md#d039). The suggested event manager was not right. |
| Asked when the change happens, Ben answered one step per tick, as agreed on 22 December: hit, health and death take 3 ticks. | [D040](decisions.md#d040). The suggested faster rule was rejected. |
| Document everything discussed | This table, following [D035](decisions.md#d035). The answers became a revised [LLD 02](../lld/02-brick-system.md). |
| Make it absolutely clear in the documents, the examples and the code: bricks do not interact with entities, entities subscribe to the events bricks send, and each entity handles its own values. | [D041](decisions.md#d041). The kernel, the test suite, `brick.toml` and every page now follow it. Linking and the control bus were left for approval. |
| Asked whether a brick may remember what entities told it, Ben answered no: bricks have no memory of any kind, and all state management is inside the entities. He then asked for the code to enforce it. | [D042](decisions.md#d042), enforced by the compiler and a lint |
| Approve the rest of the brick system design | [D043](decisions.md#d043) |
| Merge PR 9 first, on GitHub and not only locally, then push the rest and open a PR | PR 9 merged as 83a39cc. The rest became PR 10. |
| Merged PR 10 | Work continued with the first approved step, the repeatable order of [D030](decisions.md#d030). |
| Approved and merged PR 11 | Work continued with linking, the second approved step ([D044](decisions.md#d044)). |

### Evidence

`bash checks/verify.sh` passed locally on `d7d67c5`: 38 Rust tests and
documentation examples and 11 Python checks. The six testing suite scenarios
run inside one of those tests.

With the resolver, the same script passes 45 Rust tests and examples.
[Resolver tests](../../kernel/eng-brick/tests/resolve.rs) cover each rejection,
the same plan from shuffled input, and a swap between two providers.
[Manifest tests](../../kernel/eng-brick/tests/manifests.rs) reject every way a
brick could name another one.

[Linking tests](../../kernel/eng-brick/tests/link.rs) start games from a `game.toml`, swap
one provider for another without changing the entity, and reject each way a
Rust brick can differ from its manifest.

### Gaps found

A review of the merged code against LLD 02, using a throwaway program, found:

| Gap | Why it matters | Where it goes |
| --- | --- | --- |
| Three independent systems imported as `a, b, c` ran `c, b, a`. Imported as `c, a, b`, they ran `b, a, c`. | [D030](decisions.md#d030) requires name order. The resolver's plan uses it, and now the [scheduler](../../kernel/eng-core/src/ecs/adapter.rs) follows it. | Fixed after PR 10 |
| `game.toml` accepts the same name twice in `after` and `after_bricks`. | `brick.toml` rejects this, so the two files disagree. | Fixed with the resolver |
| A field type of `banana` is accepted. | No list of valid types exists, and `Component` cannot describe its fields, so a manifest cannot be compared with the Rust type. | Components: gone with [D036](decisions.md#d036). Event fields: fixed with linking ([D044](decisions.md#d044)) |
| `Entities::spawn` takes any components, and nothing in the system's parameters says which. | LLD 02 checks access before startup. A brick could create entities with components its manifest never declares, and the check would miss it. | Fixed with [D041](decisions.md#d041) |
| The `health` test brick takes health and removes the enemy in the same tick. | A kill takes 2 ticks, and [D040](decisions.md#d040) requires 3. | Fixed with [D041](decisions.md#d041) |

An unknown system name in `after` also passes parsing. That is by design: the
resolver checks it. See [LLD 02](../lld/02-brick-system.md#resolution-and-order).

### Proof that bricks and entities are apart

- **It does not compile.** Tests confirm that the compiler rejects a system that asks for an entity's values, a brick that defines an entity and a reaction that edits an event.
- **A brick cannot remember.** A system or reaction that captures a counter does not compile, and a lint rejects six forms of hidden static. The test bricks and kernel tests kept some state this way and were rewritten.
- **It cannot be declared.** A `brick.toml` with components is rejected.
- **The suite would notice a broken kernel.** Nine deliberate breaks in a throwaway copy were caught. One got through at first, an entity that kept reacting after it left, and a [kernel test](../../kernel/eng-core/tests/kernel.rs) now covers it.
- **Limits.** Timings come from one machine, without drawing. An entity that must tell a brick something needs a tick to do so, so a key press takes about 50 ms to reach the screen ([LLD 02](../lld/02-brick-system.md#one-step-per-tick)). A brick could still reach state that someone deliberately leaks and passes in by reference, as the test log does.

**Next:** [day four](#13-day-four-how-agents-build).

## 13 Day four: how agents build

**24 December 2026 | PR 13 | main at 849508b**

**Question:** how do we keep building with two agent frameworks that overlap?

| Ben asked or directed | Outcome |
| --- | --- |
| Update Marrow, then use pstack and Superpowers for all further builds, and work out the workflow | `main` was already current and both plugins were installed. The proposed stages became [D046](decisions.md#d046). |
| "looks right, lets make" | The stages are in the [project rules](../../AGENTS.md#how-we-build), and `.devin/config.json` pins both plugins. |
| Approved PR 13 and asked for an overview of it | Merged as 849508b. Step 02 is complete ([D045](decisions.md#d045)). |
| Approved PR 14 (the workflow write-up) | Merged; the stages and pinned plugins now govern every build. |
| Review the architecture and the merged code against the new frameworks, then suggest changes, without starting step 03 | A full read of the kernel, lint probes in a throwaway copy, 17 deliberate breaks, a mutation run and one fresh reviewer found five silent rule breaks and several behaviors no test pinned. Ben's answers became [D047](decisions.md#d047) to [D052](decisions.md#d052) and [plan 02](../plans/02-close-the-gaps.md). |
| Confirmed LLD 00 ("you can accept the new build") | [LLD 00](../lld/00-architecture.md), the basis of steps 01 and 02, is now marked approved. |

**Evidence:** before the merge, `bash checks/verify.sh` passed on `717fa9c` with 82
Rust tests and examples and 11 Python checks, and all seven testing suite scenarios passed.

**Gap found:** the check failed at first in a new worktree, because the lint tools
live in each checkout's own `target/`. The script already names the fix. The
instructions said "first setup" and now say every new checkout or worktree.

**Review:** a fresh reviewer followed the new rules as if starting step 03. It found five
contradictions, all fixed: `CLAUDE.md` still preferred subagents, the branch came after
the design, choices made while building could skip Ben, pstack's playbooks competed with
the table, and Superpowers' own contributor rules load into Marrow sessions.

**Not tested:** Devin installing the pinned plugins from `.devin/config.json`. A
non-interactive session refuses a folder that nobody has marked as trusted.

**Evidence for the review:** every claimed break was reproduced before it was
reported. A brick crate named `wind` with a static counter and a clock read passed
all gates; looping over a `HashMap` gave a different event order on each run; a
release build wrapped overflow silently; `LinkedRuntime` could not move to another
thread. Five of 17 deliberate breaks passed the tests: control and game-input order,
entity event order, undespawned entities and two error paths. Each survivor of the
mutation run gained a test in PR A of [plan 02](../plans/02-close-the-gaps.md).

**Lint bypasses:** a later audit got sealed impls, statics and clock reads past the
project lints. Ben asked for one focused fix, recorded in [D053](decisions.md#d053).

**Next:** [settings are entities](#14-settings-are-entities).

---

## 14 Settings are entities

**24 December 2026 | branch `brick/no-settings` | main at 7cef5e0**

**Question:** bricks could still hold settings — the last state outside entities. How does the rule "all state lives in entities" close over them before step 03 builds the control API?

| Ben asked or directed | Outcome |
| --- | --- |
| "Bricks have no settings. A brick can't hold a value, and it can't even recommend a default. Settings are an entity like any other." Fix the code, tests and docs before step 03 | [D055](decisions.md#d055) and the second revision of [LLD 02](../lld/02-brick-system.md). |
| Answer first: where does a settings entity get its first values, and how does whoever launches the game change them? | First values come from the game's code; launch-time changes go through write controls, queued for the first tick, so launch and in-game changes take one path and replay the same way. |
| Answer second: can systems hold fixed `Copy` values, like the tables of targets and shots in the test bricks? | Fixed constants a brick's logic is made of stay. The tables are content a game would tune, so they moved into a settings entity. |
| "yes" to the revised LLD 02, then "yes" to the plan | [Plan 02-settings-are-entities](../plans/02-settings-are-entities.md) executed in three commits: read controls removed, settings removed atomically with the suite migration, D055 recorded and every document corrected. |

**What changed:** `[config]` in `brick.toml`, `[bricks.<name>.config]` in
`game.toml` and launch values are rejected with `brick.invalid_manifest`. Native
bricks register without `Settings`, so capturing a value between ticks no longer
compiles. Read controls are gone; write controls are unchanged. The testing
suite's new `director` entity starts with the targets and shots tables in the
game's code, consumes them as events arrive, and answers the spawner, weapon and
checker when they ask. Ask and answer costs two ticks, so the fight shifts two
ticks later uniformly; the totals are unchanged (24 hits, 3 late, 3 deaths,
score 3) and `fight.txt` regenerated.

**Rulings recorded in the session ledger:** the director needs no logging, and
the mine scenario explodes at tick 5 — the plan's estimate of 6 counted one hop
too many in the ask-and-answer chain, which the plan itself anticipated. While
the branch waited, main numbered two other decisions first, so the settings
decision is D055, not the D053 the plan reserved.

**Evidence:** `bash checks/verify.sh` passed before each commit; the golden-frame
diff is a pure two-tick shift with identical composition.

**Next:** [control API and CLI design](#15-control-api-and-cli-design).

---

## 15 Control API and CLI (design)

**24 December 2026 | branch `control/lld-03` | main at 0a553e8**

**Question:** how does step 03 build the shared `eng-control` command set,
entity inspection, unified error mapping and CLI / JSON-RPC / MCP adapters
outside the finished kernel without weakening [D041](decisions.md#d041),
[D045](decisions.md#d045) or [D055](decisions.md#d055)?

| Ben asked or directed | Outcome |
| --- | --- |
| Open step 03 (Control API and CLI) before building anything else; keep the kernel and [kernel.md](kernel.md) untouched; `eng-control` owns the command set while CLI, JSON-RPC and MCP only translate | Revised [LLD 03](../lld/03-control-api.md) drafted (doc-only PR, no code changes). |
| Ask before building: how does `inspect` read entity values without breaking D041 — host reads ECS directly in `eng-control`, or entity answers a query event? | Open in [LLD 03 Q1](../lld/03-control-api.md#q1-how-does-inspect-read-an-entitys-values-without-breaking-d041) and [open decisions](../README.md#decisions-for-ben). Recommended a narrow host-only snapshot hook on `Runtime`/`LinkedRuntime` (flagging the kernel-freeze exception), with event-driven query as the zero-kernel-edit alternative. |
| Ask before building: what order do commands land in, and which transport comes first — CLI alone, or `serve` with JSON-RPC from the start? | Open in [LLD 03 Q2](../lld/03-control-api.md#q2-what-order-do-the-commands-land-in-and-which-transport-comes-first) and [open decisions](../README.md#decisions-for-ben). Recommended `eng-control` + CLI offline commands and `run` in PR 1, live session + JSON-RPC `eng serve` in PR 2, MCP + parity suite in PR 3. |
| Ask before building: what does `pause`/`step` mean exactly — pause between ticks only, and is `draw` part of a paused session? | Open in [LLD 03 Q3](../lld/03-control-api.md#q3-what-does-pausestep-mean-exactly-and-is-draw-part-of-a-paused-session) and [open decisions](../README.md#decisions-for-ben). Recommended pausing strictly between ticks and allowing explicit read-only `draw` while paused ([D051](decisions.md#d051)). |
| Follow [D046](decisions.md#d046): stop for LLD approval, then plan approval, and never merge without a yes | Ben merged [PR 27](https://github.com/benforcapita/marrow-public/commit/5971d040e8ff531ce45db4bfb8b7193810519aca) on 2026-12-25, approving [LLD 03](../lld/03-control-api.md) with its Q1–Q3 recommendations ([D056](decisions.md#d056)), then merged [PR 28](https://github.com/benforcapita/marrow-public/commit/22b7eaa4842fc0be1ae493d0b1bcc631e3076a0a) approving [Plan 03](../plans/03-control-api.md) and merged the 3-PR stack ([PR 29](https://github.com/benforcapita/marrow-public/commit/9ccef2b798592a91c8c97da28c2b3798e4e7979e), [PR 30](https://github.com/benforcapita/marrow-public/commit/f8dd1298cea5f01492996e429ae08a63d852c500), [PR 31](https://github.com/benforcapita/marrow-public/commit/9015b34a1a3da3f67240e6e54904a7d7b8ab7acf)) after adversarial review fixes. [kernel.md](kernel.md) remains untouched. |

**Next:** [system graph design](#16-system-graph-design).

---

## 16 System graph (design)

**25 December 2026 | branch `docs/04-system-graph-lld` | main at 6de4f3f**

**Question:** how does step 04 build a deterministic, read-only `eng graph`
(`graph.json`, escaped `graph.html`, `graph.mmd`, and live `eng-control`
queries) and track the seven planned MVP bricks without binaries, while
enforcing zero `brick -> entity`, `brick -> brick`, or `brick -> control` edges
and leaving [kernel.md](kernel.md) untouched?

| Ben asked or directed | Outcome |
| --- | --- |
| Go ahead with step 04 following [D046](decisions.md#d046): draft revised LLD 04 (doc only, no code, no merging) and surface open decisions with recommendations | Drafted [LLD 04](../lld/04-system-graph.md), revised it to address QA Engineer's 8-point adversarial review (version-qualified event/control IDs, linked-fixture vs stock `eng serve` parity, normalized paths & live mismatch diagnostic, unified hyphenated `status` & `resolve()` guard, `Failed` state & error codes, SHA-256 & duplicate tie-break rules, declaration-only schedule provenance, and fixed `module:*` + default CLI `--out`), and updated [open decisions](../README.md#decisions-for-ben) and [TASKS.md](../TASKS.md#where-we-left-off); [kernel.md](kernel.md) untouched. |
| Q1: Where does a brick's development `status` live (`planned`, `lld-written`, `in-progress`, `implemented`)? | Settled in [D057](decisions.md#d057) (Option A): optional hyphenated `status` field in `brick.toml` (`BrickManifest`, defaulting to `"implemented"`) with `eng-brick::resolve()` rejecting selected `planned`/`lld-written` bricks (`brick.not_implemented`) when manifest-visible. |
| Q2: Where do the seven planned MVP brick manifests live? | Settled in [D057](decisions.md#d057) (Option A): manifest-only `bricks/<name>/brick.toml` at repo root with no placeholder Cargo crates. |
| Q3: How does `eng graph` read test evidence and detect staleness before step 12 (`eng test`)? | Settled in [D057](decisions.md#d057) (Option A): optional deterministic JSON report (`.marrow/test-results.json` or `--test-results`) keyed by `(brick, Version, manifest_sha256)`. |
| Ben merged PR 33 and gave the go for plan 04 using LLD 04 recommendations for Q1–Q3 | Recorded [D057](decisions.md#d057), cleared the three resolved step 04 rows from [open decisions](../README.md#decisions-for-ben), drafted two-PR [plan 04](../plans/04-system-graph.md) awaiting Ben's approval before coding ([D046](decisions.md#d046)), and updated [TASKS.md](../TASKS.md#where-we-left-off); [kernel.md](kernel.md) untouched. |
| Ben gave the go to implement step 04 per [plan 04](../plans/04-system-graph.md) with committed regression tests for every behavior | Implemented the 2-PR stack: PR 1 ([PR 36](https://github.com/benforcapita/marrow-public/commit/edef5af7f18eae0e5f1a03bb1651250bea48bf99)) adds `BrickStatus` and `resolve()` maturity guard in `eng-brick`, seven planned MVP manifests at `bricks/<name>/brick.toml`, pure-`std` SHA-256 + `test-results.json` staleness, canonical `GraphModel`, and JSON/HTML/Mermaid renderers; PR 2 registers `graph` across `eng-control`, JSON-RPC `eng serve`, MCP `eng_graph`, and `eng graph` CLI (including client-local `--connect --out`) with `graph_parity` end-to-end tests. [kernel.md](kernel.md) remains untouched. |

**Next:** [scenes, prefabs and reflection design](#17-scenes-prefabs-and-reflection-design).

---

## 17 Scenes, prefabs and reflection (design)

**26 December 2026 | branch `docs/05-scenes-plan` | main at ddedfa0**

**Question:** how does step 05 map text scenes and prefabs to registered entity
kinds, generate JSON Schemas from one registry, resolve forward/mutual entity
references atomically at startup, and save live worlds deterministically without
leaking ephemeral runtime entity IDs or altering [kernel.md](kernel.md)?

| Ben asked or directed | Outcome |
| --- | --- |
| Go ahead with step 05 following [D046](decisions.md#d046): draft revised LLD 05 (doc only, no code, no merging) and surface open decisions with recommendations | Drafted [LLD 05](../lld/05-scenes.md) on [PR 39](https://github.com/benforcapita/marrow-public/commit/1e6bd73a5f0db1b99a70ae7ca0634bd0dfde9350), revised it through four adversarial QA Engineer reviews (deferred `TypeRegistry::validate()`, structural vs. registry-backed `eng check`, standalone `.prefab.json` partial-schema and root-ref deferral rules, slash-separated saved scene IDs, canonical file identity cycle detection, `SceneStartupHandle` error preservation across `RuntimeBuilder`/`LinkedGame`, and `inspect.non_finite_float` transport error contracts); [kernel.md](kernel.md) untouched. |
| Q1–Q4 (scene format, first sample, reflection registry, two-phase startup hook & `InspectValue::Null`) | Settled in [D058](decisions.md#d058) (all Option A): JSON with Draft 2020-12 JSON Schemas (`.scene.json`/`.prefab.json`), 2.5D side-scroller first sample (neutral fixtures in step 05), explicit `TypeRegistry` in `engine/eng-scene`, and host-only `StartupPlan` hook + `InspectValue::Null`. |
| Ben merged PR 39 and gave the go for plan 05 using LLD 05 recommendations for Q1–Q4 | Recorded [D058](decisions.md#d058), cleared the two resolved step 05 rows from [open decisions](../README.md#decisions-for-ben), drafted two-PR [plan 05](../plans/05-scenes.md) awaiting Ben's approval before coding ([D046](decisions.md#d046)), and updated [TASKS.md](../TASKS.md#where-we-left-off); [kernel.md](kernel.md) untouched. |
| Ben gave the go to implement step 05 per [plan 05](../plans/05-scenes.md), with a committed test for every failure | Built as a 2-PR stack. PR 1 ([PR 41](https://github.com/benforcapita/marrow-public/commit/35f40e6d6824099b83d4e1ddbaa1e6c3bca3b68e)) adds the host-only startup plan, `InspectValue::Null`, `start_scene` and `eng-scene`. PR 2 adds `inspect.non_finite_float`, scene checks in `eng check`, the scene schema export and the [acceptance tests](../../testing-suite/scenarios/tests/scenes.rs). [kernel.md](kernel.md) is unchanged. |
| Ben asked whether step 05 fits the kernel's vision, then approved PR 1 | The kernel gained a general way to create linked entities before tick 0, and nothing that mentions scenes. Recorded the public `RuntimeError::new` as [D059](decisions.md#d059). |
| Ben ruled: rewrite the macOS test so it works on a Mac, and make the design win the three spec disagreements | [D060](decisions.md#d060) tightened the schema's ID patterns to match the loader, made prefabs reject `name`, and turned the impossible `attach_prepared` downcast into an `unreachable!` invariant. [D061](decisions.md#d061) added lossless `%XX` escaping for non-UTF-8 brick directory names with an in-memory injectivity test that runs on macOS; the end-to-end fixture test is now unix-only and asserts distinct paths. `bash checks/verify.sh` is fully green on macOS for the first time. |

## 18 A portable development process

**28 December 2026 | branch `process/vendored-dev-process` | main at 0a3e1ed**

**Question:** how does the workflow in [How we build](../../AGENTS.md#how-we-build)
stop depending on one machine's plugin cache, so any harness in any project —
starting with `narrow-lang` — develops the same way?

| Ben asked or directed | Outcome |
| --- | --- |
| "i want the entire development process that we use to be written in this folder inclding the skills but in git ignore so we can develop the same way in diffrent engines" | Recorded as [D063](decisions.md#d063) and built on [PR 47](https://github.com/benforcapita/marrow-public/commit/f036922c59a68c118cd04a0c835363d0c68c8def): tracked first-party files in `tools/process/` (`PROCESS.md` + `sync.sh`) generate a gitignored `.process/` holding whole copies of both pinned plugins, regenerable bit-for-bit from the committed SHAs in `.devin/config.json`; copying `.process/` into another project carries the process there. |
| Approved the design as skills-only vendored copies, gitignored | While building, vendored whole plugins instead: copying `skills/` alone breaks relative references inside skill files (pstack's `poteto-help` links to `../../docs/`). Disclosed in the PR and recorded in [D063](decisions.md#d063); Ben confirmed the deviation in the review round: "Whole plugins are OK". |
| Review round on PR 47 (verdict "fix before merge"): a fully ignored folder can never come from the repository, and stale copies could silently win over bumped pins | Ben ruled for the tracked/untracked split: `tools/process/` tracked, plugin copies ignored. Added `sync.sh --check` so agents prefer `.process/` only when its pins match `.devin/config.json`; sync deletes the Superpowers contributor `AGENTS.md`/`GEMINI.md` from the vendored copy so no harness auto-loads foreign instructions. Verified: cache, fetch and pins-fallback paths reproduce identical trees; a fresh worktree regenerates `.process/` from the tracked script alone. |
| Second review round: `--check` vouched for more than it checked, removed plugins were never removed, reverting an override lost the carried pin, cache prefixes collided (`pstack` vs `pstack-extra`), and the bundled tests passed even when sync copied nothing | `--check` now verifies files, not just pin records: per-plugin skills present, no extras, process copies identical in tracked mode. Copies are staged and renamed atomically; cache entries must match repository + subdirectory + commit (hex-hash validated, doubt means fetch); `pins.json` is never overwritten by overrides while `vendored.json` records what was installed; instruction files (`AGENTS.md`/`GEMINI.md`/`CLAUDE.md`) are purged from every copy. `checks/test_process.py` runs 13 offline regression tests in `checks/verify.sh`, including a local-git fetch path and the PROCESS.md mirror guard. D063 updated; Ben confirmed "Whole plugins are OK". |

**Next:** [where we left off](../TASKS.md#where-we-left-off).

## 19 Platform and GPU (design)

**28 December 2026 | branch `platform/06-pr1` | main at 5bf10bd**

**Question:** how does step 06 give renderer bricks live GPU access for drawing
without breaking [D036](decisions.md#d036)–[D042](decisions.md#d042), and what
does the build carry as proof that it works?

| Ben asked or directed | Outcome |
| --- | --- |
| The GPU brick interfaces with the computer for GPU state and sends it to the renderer; settings are entities; no drawing calls in the platform | Reassessed on its own terms: events can carry knowledge about the GPU but never the GPU itself, so the renderer needs live access regardless — the only legal channel is a captured `Copy` handle. |
| Clarified: the renderer calls a function exposed by the GPU brick to get access to GPU resources; the GPU brick is an interface, not the owner of GPU state | As two bricks this is the one excluded shape: a direct brick-to-brick crate dependency is the keystone violation of [D036](decisions.md#d036)/[D038](decisions.md#d038). The same physical separation is legal today with the GPU layer as an engine crate. |
| Corrected: not a direct call — the game runtime calls the GPU brick's function, receives the answer and passes it into the renderer brick | The runtime-mediated handoff: legal with no contract changes, provided the answer's type lives in an engine crate both sides may depend on. Mediation happens once, at composition, before `link()`; no host interposes mid-draw. Recorded as [D064](decisions.md#d064). |
| Asked for an entire GPU entity that saves information from the GPU, alongside the handoff | Mechanically legal — entities are the architecture's memory — but the candid verdict: it conflicts with determinism (machine-dependent values in world state break replay purity) and with "lightest possible", no MVP consumer uses it, and deferring it costs nothing. Not selected. |
| "I need proof that the runtime-mediated GPU handoff works. I want it actually in the build" — committed fixtures, not a spike; preserve the runtime-mediated separation | The step 06 proof lives in the testing suite: offscreen readback of a known pattern on a software adapter in CI, device input controlling events through harness-level injection (`run_with_input`), windowed lifecycle, device-loss recovery and simulation-only immunity. Written into the expanded [LLD 06](../lld/06-platform.md). |
| Scope answers: "control events" means device input events; audio is define-only; input is capture-as-data | [D064](decisions.md#d064). The proof's injection is harness-level; production injection (input brick raw event types and action mapping) stays in step 08. |
| Approved [LLD 06](../lld/06-platform.md) with its recommendation for Q1 | Recorded [D065](decisions.md#d065): the GPU layer ships as the engine crate `engine/eng-gpu`; brick promotion stays cheap the moment it earns systems, events or a second backend. Drafted [plan 06](../plans/06-platform.md). |
| Approved [plan 06](../plans/06-platform.md) in chat on 2026-12-28 | Built and merged in two PRs ([D046](decisions.md#d046)). PR 1 ([PR 48](https://github.com/benforcapita/marrow-public/commit/d895257fb3d95737857f718789265a72e30acea4), branch `platform/06-pr1`): `eng-gpu` (session, `Copy` access, frame scoping, keyed store, padding-exact readback, device-loss recovery), the `testing-keys`/`testing-renderer` fixture bricks, and four committed scenario proofs. PR 2 ([PR 49](https://github.com/benforcapita/marrow-public/commit/e5fc71fd9e5721fddf4dad58e3cd67483487613b), branch `platform/06-pr2`): `eng-platform` — lifecycle state machine, fixed-tick pacing with injected clock, raw input capture as data, and `run_windowed` with a pilot seam — plus the windowed lifecycle proof under xvfb (`ENG_WINDOWED_PROOF=1`). Deviations recorded in each PR body: `Session::create(mode, adapter)` signature, `store.rs` folded into `access.rs`, `Frame::pipeline()` naming, `WindowedHooks` replacing the seven-argument call, pilot scripting in frames rather than loop turns, and zero-size suspension scripted as a host fact because X11 requires positive dimensions. |
| Directed batching open Issues #51 (Step 06 follow-ups) and #50 (`tools/process/sync.sh` follow-ups) into one PR from fresh `main` (2026-12-29) | Built on [PR 52](https://github.com/benforcapita/marrow-public/commit/26b14abd366447560bca195f45ba1580e9874daa) (branch `fix/issues-50-51`): suppressed uncaptured wgpu errors only while `lost` is set (keeping live-device errors loud), tracked `configured` across resize/recovery/acquire with retry-and-escalate (`platform.window_failed`), added the 3-loss / 60-clean-frame escalation limit ([D066](decisions.md#d066)), fixed all five `sync.sh` gaps with offline regression tests, and updated Step 06/wiki docs. |
| Directed closing step 06 completely: run the pending manual macOS keyboard pass and open a PR for the closeout (2026-12-29) | Ran `cargo run -p testing-suite -- --manual-keyboard` (a permanent harness flag added for the pass) on macOS: three arrow-key events, injected at the macOS level by the agent's computer-control tool rather than typed by hand, moved the marker exactly from (1,1) to (3,2), the window's close button shut the run down through the lifecycle, the final JSON report printed `{"marker_x":3,"marker_y":2}` and the process exited 0. The scripted windowed proof (`ENG_WINDOWED_PROOF=1`) also passed locally on macOS the same day. One false alarm resolved along the way: the window looks black because the 64x36 fixture world renders unscaled into the 640x360 surface (each cell is one pixel; integer upscaling is render-retro's job in step 07), verified by a green-clear bisect. Merged as [PR 56](https://github.com/benforcapita/marrow-public/commit/9c132eb38c3c575884b60f1c22242310ff8a9ff4), branch `platform/06-closeout`. |
| "Yes, it counts", when asked whether key events that a tool sent count as the manual keyboard pass; then "go over the open issues and lets solve them" (2026-12-29) | Step 3b of [plan 06](../plans/06-platform.md) is ticked with that note, recorded as [D074](decisions.md#d074). Branch `fix/issue-58` closes issue 58: `--manual-keyboard` fails with a JSON diagnostic when it cannot read the marker, a test covers input landing once per batch, and the checks for `grep`, vague assertions and scene file names cover the cases that the reviews of PRs 54 to 56 found. |

**Next:** step 07 ([`render-retro`](../lld/07-render-retro.md)) follows.

## 20 Review mistakes become checks

**29 December 2026 | branch `guardrails/review-findings` | on top of PR 52**

**Question:** which of the bugs that reviews found can a check catch, so that
they never need a review again?

| Ben asked or directed | Outcome |
| --- | --- |
| "take all of those bugs and add them to the guardrails because everything that we were having troubles with should be part of a guardrail so it won't happen again" | Recorded as [D067](decisions.md#d067). The findings on PRs 10 to 52 and issues 45, 50 and 51 fall into [ten kinds](../rust-guardrails.md#mistakes-that-reviews-kept-finding). Nine gained a check, and one stays with the regression tests that came with its fixes. |
| Sent a table of nine gaps in these checks, when asked whether to close them in a new PR | All nine held against the code and are closed on branch `guardrails/nine-findings`. Each has a regression case. [D067](decisions.md#d067) counts a code as documented only when an LLD has it, so the check now reads only those, and [LLD 02](../lld/02-brick-system.md#failures) gained the four codes that only the wiki listed. |

**Evidence:** `checks/consistency.py` takes the root of another checkout. It rejects
`7a3bf15` (`sync.sh` in PR 47), `cbaac93` (`bootstrap.sh` in PR 48) and `5d4b0ce`
(plan 06 built while it awaited approval), and accepts this tree.

## 21 `render-retro` (design)

**29 December 2026 | branch `docs/07-render-retro-lld` | main at 33e9a91**

**Question:** how do entities put pictures, tilemaps and low-poly 3D on the
screen when a brick remembers nothing and an event holds only single values?

| Ben asked or directed | Outcome |
| --- | --- |
| "merge it, now lets see whats the next step", then "lets continue" | Merged [PR 56](https://github.com/benforcapita/marrow-public/commit/9c132eb38c3c575884b60f1c22242310ff8a9ff4), which closed step 06, and started the design of step 07. |
| Agreed to option A for both questions: "yes. continue" | Recorded as [D068](decisions.md#d068): a read-only content library, and `capture` through the testing suite until step 15. [LLD 07](../lld/07-render-retro.md) is written on that basis and open for Ben's review, with the smaller choices listed at its end. |
| Corrected the draft, in which the renderer asked and entities answered: "i want each tick the games entities to tell the renderer what it looks right now", "the renderer is a brick", "its a system that should be agnostic" | Recorded as [D069](decisions.md#d069). An entity sends a draw request on each tick it wants to be seen, and the renderer draws whatever arrives. A trial showed that this needs one kernel addition, `every_tick`, which waits for Ben's approval with the LLD. |
| "i want a constent check if we write lld that fit the vision and the overwol archhitecture, so i should not constenly check it again" | Recorded as [D070](decisions.md#d070): ten rules in `AGENTS.md` that every design must answer, enforced by `checks/consistency.py`. The check first rejected LLD 07 on all ten. Answering them showed that the two test bricks which taught the wrong pattern should be converted. |
| "i need you to make sure the check is always there" | The script and its tests now guard each other: removing a rule, the script, its tests or the CI step fails. GitHub refuses required checks for this private repository on the free plan, so blocking a merge stays open for Ben. |
| "yes i aprove the renderer redesgin", and "the independent reviewer should use typesafe jet model", as "a small service cli [...] that you will use in the lld step" | Recorded as [D071](decisions.md#d071) and [D072](decisions.md#d072). `checks/vision` asks Jev, and a design without a current review fails the checks. |
| "comparing it to the general architecture and previous decidions so what i will get is the best version that fit my vision" | `checks/vision` compares a design with each architecture rule and each decision in force, and `checks/vision compare` tries the alternatives before one is chosen. |
| "if it works, restart all the design and planing of step 07 and give me the new output using this reviewer" | On ten designs with known answers Jev flagged the right vision rule in all ten, the real mistake included. Its answers on single decisions were noisier, so three answers are taken, a decision needs 0.9 to block, and decisions about how we work are left out. Four short drafts were compared; only "entities ask, through `every_tick`" had no conflict. [LLD 07](../lld/07-render-retro.md) and [plan 07](../plans/07-render-retro.md) were written again from it. [D071](decisions.md#d071) is superseded. |
| "yes, start to build it" | [D073](decisions.md#d073) approves both. PR 1 starts on branch `render/07-pr1`. |
| "go over all the open pr's the worktrees, commit and merge anything that can be merged, go over all the issues and adress them [...] then make sure that we are done with everything on step 07" (2026-12-30) | Merged PRs 62 and 63. Every review comment that was still open, from PR 15 on, was checked against `main`. What was left of step 07 is fixed on branch `render/07-closeout`, and what was left of earlier steps on `fix/open-review-comments`. |

**Checked while designing:** with a trial `every_tick`, the first picture is at
tick 2, so the exit check captures frames 2, 60 and 120 instead of 1, 60 and 120.
One draw system can read twelve event types when they are grouped in tuples.

**Built in PR 1:** tasks 1 to 8 of the plan, with these changes to it. The 3D events
arrive with the code that draws them. Maps draw their visible tiles as quads
instead of stored chunks. `Frame::picture` returns an error for a size that the
device cannot hold. In `fight.txt`, an entity that was hit is no longer drawn in
the tick it leaves, because it now asks only after its reactions.

**Reviews of [PR 57](https://github.com/benforcapita/marrow-public/commit/ea9fbf619035a30dec26668b03ec9c0a4f839df8):** thirteen findings, all fixed. The pivot of a
sprite is a point between pixels, and the documents now say so. A device lost
during a copy is drawn again, also where wgpu panics. Every failed capture names
its frame. `test_wiki` checks the links of all documents, and an edit during a
design review voids it.

**While building PR 2:** three gaps in the design went to Ben, who chose the
recommended option for each ([D075](decisions.md#d075)).

Ben also asked whether 2D and 3D could be two bricks, and kept one
([D076](decisions.md#d076)).

**Built in PR 2:** tasks 9 to 11. Things in one plane move a little towards the
camera, one before the other, so the 2D order holds at equal depth. A map at a slant also
moves by a part of a pixel along it: the first version did not, and two maps in
one plane flickered. The mutation run led to the test that found it.

**Reviews of [PR 60](https://github.com/benforcapita/marrow-public/commit/ad046315f4786d23c390c6e4f72d2d5267fb0952):** all findings are fixed. Ben decided the two that change
behavior ([D077](decisions.md#d077)). Sprites at one distance now keep their order
when the camera turns, and sprites no longer push a map forward.

**Built in PR 3:** tasks 12 and 13. The window reads each of its pixels from one
pixel of the picture. Two findings of the last review of PR 60 are fixed too:
sprites at one distance share a place, and no sentence can hide in a link of a
design's status.

**Reviews of [PR 61](https://github.com/benforcapita/marrow-public/commit/abc9a41125de7833d8ee623bf6428445468a6d6b) and PR 62:** answered in PR 62. The real window
is now pictured at [its first size](captures/window-deep.png),
[wide](captures/window-deep-wide.png) and [small](captures/window-deep-small.png),
and once [in 2D](captures/window-flat.png).
Every command of the testing suite refuses a wrong adapter setting with exit code 2,
and an unknown game is reported before a missing adapter. Left as they are: the
windowed proof checks that frames arrive, not what is in them, because a window
cannot be read back; and `--resize` has no decision record, because only that proof
uses it and LLD 07 describes it.

**Closing step 07 (2026-12-30):** what the reviews of PRs 57 to 62 left open is
fixed. A tick that asks for more than one buffer of the graphics device can hold
stops with `render.invalid_draw`, where wgpu panicked before. `--manual-keyboard`
refuses a wrong adapter setting like the other commands, `\r\n` ends a line of
text, and the tolerance for blended pixels is about one step for each blend, which
step 12 needs for its golden images. The lint for vague assertions also rejects
`!result.is_ok()`. Two remarks are left as they are: characters outside the
picture are laid out before they are dropped, which costs little, and the effect
of `capture` in the schema stays `advance_ticks`, because its description now says
that it writes files.

**Review comments on earlier steps (2026-12-30):** 35 were still open on GitHub, on
PRs 15 to 60. Most had been fixed without being closed. These were not, and are
now, each with a test where one can be written:

- An entity that sent an event of a brick the game left out stopped the game only after other reactions had run. The first mistake is now the one reported.
- The JSON Schema of scenes took override names that the loader refuses, and was not valid for a game without kinds of entity.
- A read control or a `config` of any type now gets the hint that says what to do.
- `checks/consistency.py` took a redirection for a part of the word before it.
- `checks/mutants.sh` skipped edits that were not committed, and `checks/bootstrap.sh` accepted any version of Dylint on `PATH`, as did `checks/verify.sh`.

One needed Ben, because its fix changes the kernel's host API. He approved it the
same day ([D079](decisions.md#d079)).

**Links for outsiders (2026-12-30):** a scheduled Devin session checked the public
mirror from a fresh clone, as a newcomer would, and opened PR 63. Ben asked to
merge the open PRs that day; he has not confirmed the rule itself
([D078](decisions.md#d078)). The PR had also removed commit hashes and CI run
numbers together with their links. The review of it found that, and they are back
as plain text.

| Ben asked or directed | Outcome |
| --- | --- |
| "use multiple subagents to work togather, i need the entire repo to be clean, make sure we start the next step with clean slat" (2026-12-30) | Three read-only agents checked the old review comments, step 07 against its design, and the open PR. All old comments but issue 65 were fixed, and step 07 is complete. |
| "Approve and build (Recommended)", for issue 65; "Delete all (Recommended)", for merged branches and replaced stashes (2026-12-30) | [D079](decisions.md#d079) is built. The merged branches and the two stashes are deleted. |


## 22 Input and record/replay (design)

**30 December 2026 | branch `input/08-input-replay` | main at 11f8137**

**Question:** how does a key reach the hero when a brick remembers nothing, and how
is a played game repeated exactly?

| Ben asked or directed | Outcome |
| --- | --- |
| "We need to start planning Step 8 [...] Make sure we start by creating the tests before trying to build anything. Start by explaining in layman's terms" | Three approaches compared with Jev. Only the input brick had no conflict. Each PR of the design starts with its failing tests. |
| "I still want a separate input brick. I'm ready to accept this tradeoff." | [D081](decisions.md#d081). |
| "Please still investigate whether there's an option to keep the game logic and the separate input brick while mitigating the millisecond delay. If not, we're still keeping it." | A trial in a throwaway copy showed that drawing the newest requests wins the tick back without a change to any game. Same-tick delivery to entities was rejected: three conflicts. |
| Asked whether the independent reviewer assessed the drawing change, and what it found | It read a one-page draft, not code or tests. No conflict in two runs, but it gave D051 only 0.08, although the change replaces it. A clean result from Jev does not show that a decision is untouched. |
| "We don't want to wait another tick after moving the hero. We want to move the hero and then show it", then "the reaction and picture should appear on the same tick. Go ahead with the described D051 change and record the decision." | [D080](decisions.md#d080) replaces [D051](decisions.md#d051). It is the first PR of the step. |
| "What are the possible drawbacks of this D051 timing change?" | Tested: `draw` no longer sees an event that the host sends straight into a tick, and ten tests expect the old tick. The order of a hit and the lost health in pictures stays the same. Listed in [D080](decisions.md#d080) and [LLD 08](../lld/08-input-replay.md#pictures-without-a-wait). |
| "yes", when asked to approve the design with its four choices | [D082](decisions.md#d082). [Plan 08](../plans/08-input-replay.md) is written, with its failing tests before the code of each task. |
| "yes, i aprove the plam" | Added to [D082](decisions.md#d082). PR 1 is built. |
| "yes entities recive the commends, you have my permission to merge as i dont see any issues" | [D083](decisions.md#d083), and PR 68 is merged. |

**Built in PR 1:** tasks 1 and 2 of the plan. Six pictures of `flat` and `deep` at ticks
1, 59 and 119 are byte for byte those of 2, 60 and 120 before the change, and
`fight.txt` moved by exactly one line. Two of the new tests first failed for a wrong
reason, because their brick read an event that it sends itself
([D049](decisions.md#d049)). They were corrected before the code was written.

**Review of PR 1:** one fresh reviewer found no fault in the kernel change. It found
that the design was wrong to say that no brick relies on `draw` seeing host events:
controls of the planned `hud` and `debug` bricks do. [D083](decisions.md#d083) settles
what they become. The other findings were
gaps in documents and one missing case, a drawing at tick 0 after `startup`.

**Built in PR 2:** tasks 3 to 5. Each test table of the plan was written before its
code. On macOS, keys that a tool sent through the system walked the hero of `walk` right
and left and [made her jump](captures/window-walk.png), and the window closed cleanly.
Scripted input shows the same [before](captures/walk-before.png) and
[after](captures/walk-after.png) walking 49 pixels to the right, with a click and a jump.
The tool refused to click there, so clicks in a real window are not tried; the tests
cover them from the report of the host to the pixels.

**Review of PR 2:** one fresh reviewer found a mistake that the author had seen and
dismissed: in `walk`, a click landed where the mouse was one tick later. A test shows
it, the order of two reactions fixes it, and LLD 08 now says why the order matters.
It also found that nothing tested how the window divides input among several due ticks,
or that it passes its size on. Both are tested now. The rest were outdated sentences.

**Devin Review of PR 69** raised three points. A click beside the picture took the mark
of `walk` away; fixed, with a test. A press in the very first tick comes before the first
bindings, so it is not a new press; LLD 08 now says so. A click followed by more movement
within the same tick takes the later place, because LLD 08 says that only the last place
counts. Ben answered "aprove the change put it in merge 69": movement after a click now
waits for the next tick ([D084](decisions.md#d084)), and PR 69 may be merged with it.

| Ben asked or directed | Outcome |
| --- | --- |
| "also check if there are any comments and issues" | No issue is open. PRs 68 and 69 each had a review by another agent, posted from Ben's account, that nobody had read. Everything in them is done in PR 69. |

**What those reviews found:** a misspelled key that an agent sends was ignored without an
error, and so was a control whose event only `draw` reads. Both are refused now. The
second check found a test game with the same mistake. `walk` stopped on a window of an
impossible size. D027 and D028 described drawing as it was before D080.

**Built in PR 3:** tasks 6 to 9, record and replay. Each test was written before its
code. A played `walk` of 120 ticks — walking, a jump, a changed binding and a click —
replays without a window with equal entities on every tick and equal pictures, and the
suite, JSON-RPC and MCP return the same JSON and write the same files, byte for byte.
`walk` with a brick that fails on purpose is recorded as it fails, fails again in its
replay, and ends differently without the brick. On macOS, keys that a tool sent through
the system were recorded in a real window (1,689 ticks), the window closed cleanly, and
the replay ended the same. A click in a real window is still not tried: the tool refuses
to click there. The commands of the suite moved into its library so the tests exercise
them in process; the windowed proof spawns the real binary.

**Next:** step 09, the Narrow development interpreter.

## 23 The aba-b stack runs the builds

**31 December 2026 | branch `process/aba-b-stack` | main at 38a3a0b**

**Question:** what governs a build now that Ben has his own stack of skills?

| Ben asked or directed | Outcome |
| --- | --- |
| "lets turn off the agents md mandates and replace them with my own stack, i want us to use aba-b stack so we will use it" | Recorded as [D085](decisions.md#d085). [How we build](../../AGENTS.md#how-we-build) now maps the six aba-b phases onto the LLD, the plan, Break, the merge page and Learn; `.devin/config.json` pins the aba-b stack alone; the header of the one unfinished plan names the phases instead of a Superpowers skill. |
| Chose "Pin aba-b-stack" for the Devin config and "Keep it" for the portability machinery | Both in the same change. The machinery of [D063](decisions.md#d063) now carries a first-party plugin into `.process/`. |
| "fix them in the same pr" — the review findings on PR 70 | `docs/wiki/contributing.md` points at the phases, not the replaced stages. The Learn row puts the guardrail back with the fix; Break findings must be fixed or answered before the merge; the merge row names the PR template; the mirror test compares the phase table's first two columns row by row. The private pin's access requirement is written down, and `sync.sh` resolves every copy before mutating, reuses an installed pin without a fetch, and keeps the last valid bundle when a refresh fails. The re-review of that fix found two more defects in it — newline-carrying paths split in the cleanup queue, a corrupt pin record aborting the recovery sync — fixed with arrays and tolerant loading, each with a test. |

**Next:** the record and replay work of step 08 continues, built through the phases.

## 24 Narrow leaves the critical path

**31 December 2026 | branch `docs/defer-narrow` | main at dd1b225**

**Question:** when does the Narrow language get built?

| Ben asked or directed | Outcome |
| --- | --- |
| "we leave the language interpetor to the end, this is a side project that we will use if we gain enough information and gurdrails based on what we learned on this project, so move it to the last step which is entiery optional" | Recorded as [D087](decisions.md#d087). Steps 09 and 13 are now optional and last; nothing else in the engine needs them. The `Needs` lines of LLDs 11, 12, 14 and 15 lose 09 and 13, and TASKS.md builds in the order 10, 11, 12, 14, 15. |
| "lets keep the numbers stable, and move the orders" | LLD numbers are stable identifiers, like decision IDs: the order changed, the numbers did not. Every reference to a step in this trace and in the decision log still points at the right step. The alternative — renumbering — would have falsified about ten recorded reasons, such as "before step 12 lands" in [D057](decisions.md#d057). |

**Next:** step 10, assets and hot reload.

## 25 A faster mutation gate

**31 December 2026 | branch `checks/faster-mutation-gate` | started from main at dd1b225, merged with main at 9ce1c97**

**Question:** the mutation gate took about 40 minutes a run in step 08. Can it be much faster and still try every mutant?

| Ben asked or directed | Outcome |
| --- | --- |
| "right now the testing for each step could take between 40-120 minutes, i need you to go over it and suggest ways to keep the testing tight secure and determenistic but it should be much faster" | Measured before anything was proposed, on a copy of main with the diff of step 08 PR 3. The whole workspace's tests run in 25 seconds, and `checks/verify.sh` in 1 minute 44. The time was inside each mutant: about 2 seconds of build and 10.5 of tests, of which 5.6 were one test that plays 1,234,567 ticks, and about 4 were macOS holding each newly built test binary for 0.6 seconds on its first run. The tests that catch the mutant take about one second. |
| "yes, but verify it making things faster" — to the slow test, the fix loop and the timeout as one PR | Recorded as [D086](decisions.md#d086). The gate ran in full on the 168 mutants of step 08 PR 3 before and after: 36 minutes 34 seconds, then 29 minutes 3 seconds on a machine that had grown busier. Alternating runs of a sample of 14 mutants were steadier: 151 and 149 seconds before, 101 and 100 after. Every run caught the same mutants. `--missed` after the full run took 59 seconds. The gain is half of what was first estimated: once the slow test was gone, the wait that macOS adds to each new test binary was most of what remained. |
| "7 minutes is still not fast enough maybe we should break down the mutation process? i need it to be faster yet" | Three more causes were timed one at a time, on the same 168 mutants. One test program for `eng-control` in place of nine: 10 minutes 20 seconds a run. Four mutants at once: 4 minutes 41 seconds. No debug symbols: 3 minutes 36 seconds. Before four jobs were used, five tests that wrote temporary files under fixed names were renamed, and a copy with two test files switched off showed the same 40 missed mutants with one job and with four. One mutant that fails ten tests and makes another never end is now reported as a timeout, not as caught. |
| "how can we take this improvment and add it to the repo ?" | One PR from `checks/faster-mutation-gate`, with the checks that keep each gain: a test file that the gathered program does not name, a temporary file not named for its process, a missing `opt-level` line and an unknown word in the gate's command all fail `checks/verify.sh`. |
| A fresh agent tried to break the change, as phase 4 asks | It showed five problems, each now closed with a test that failed first. A personal git colour setting made the gate pass without trying a mutant, which was true before this change too. A quoted flag or one held in a variable passed the check on the gate's command. A shard, a list or a settings file let a run try fewer mutants. A test profile or a Cargo setting could undo the optimisation unseen. A mistyped base gave git's error and no usage line. A second fresh agent found those five closed and showed six more, each closed the same way: a git attributes file that calls Rust binary; a compiler flag in a Cargo setting that undoes the optimisation; keys, a second program or a `main.rs` folder that stop test files of a gathered program from running; edits of the script that its tests did not see, since they never ran it without a base, with a commit after the base, in two crates, or with exit status 4; two tests of one crate with the same temporary file name, and five tests that left their files behind; and a base without shared history that stopped the script without a word. |
| "Turn on Auto-fix" — for the PR, which two reviews had already read | Their findings are closed, each with a test that failed first: `--missed` keeps the base of the run it repeats; the gate's command holds one fixed word in place of a variable; a profile that turns off debug assertions or overflow checks fails `checks/architecture.py`; the session tests delete their files when they fail too. D086 now says which parts Ben approved in words and which the merge decides. A second review comment showed that a run with no mutant left older results under a newer base; the base now stays inside the results it describes |
| "wait we only touch the testing phase, nothing more we dont rewerite anything" — when the rewrite of about 20 plan commands had been started | Nothing was rewritten. The plans of steps 03, 04, 05 and 08 stay as approved, and D086 says that their `--test session` commands now run as `--test all session::` |
| "merge both, make sure we only touch the testing phase for both ! thats it, the purpose is for us to make the development phase faster! thats it" | The change holds checks, tests, test settings and their documents, and no product source. Merged after its checks passed, on these words |

**Refused, with the reason:** `--in-place`, `--baseline skip`, trying only a sample of the mutants, and a second test runner that would stop at the first failing test. `checks/consistency.py` refuses every word that is not on the gate's list.

**Not done:** one test program for the other crates; the gate in CI; a way to count a mutant as caught when it fails one test and hangs another; and a check that times a single test. Running the gate after each task needs no change: `bash checks/mutants.sh HEAD` tries what the task changed.

## 26 Narrow becomes a framework

**31 December 2026 | branch `docs/narrow-framework` | main at 63d8f01**

**Question:** does Narrow have to be a language?

Ben's words are from a call, as speech recognition wrote them down.

| Ben asked or directed | Outcome |
| --- | --- |
| "what I would like to do is to understand what are the steps that are left in the original plan" | Steps 10, 11, 12, 14 and 15, in that order. Steps 09 and 13, both Narrow, are optional and come after them ([D087](decisions.md#d087)). |
| "My idea in there is not like it have to be a language. I think it's about more like a framework." and "If I can just do the verification and the guardrails inside the framework, that would be preferable." His example was the Dune framework of Lauren Tan's team | Checked in a transcript of her talk before it was written down: Dune holds constraints and lint rules, and bans `useEffect` in product code. |
| "we are refactoring for it from being a language to being a framework. That have all of those built-in guidelines and guardrails that we already used and already committed to be inside of it" | Recorded as [D088](decisions.md#d088), which replaces [D003](decisions.md#d003). Steps [09](../lld/09-narrow-framework.md) and [13](../lld/13-narrow-verification.md) are rewritten under their old numbers. |
| "right now, we push all of those narrow steps, the steps for narrow. We will push it to be on the end of the development" | No change to the order of [D087](decisions.md#d087): both steps stay after step 15. |
| "Open a pull request to rewrite the steps in order for us to still have those steps in order" | One PR with documents only. No step moves: 10 is next, and 09 and 13 stay last. |

**Open, not approved in words:**

- How the work divides between steps 09 and 13. The two outlines propose the framework first, then its checks in any game project.
- Dropping the planned crate `eng-script`, which only existed to host the interpreter.
- Compile waits no longer count as a reason to build Narrow, because a framework does not shorten them.
- Whether "scripts" leaves the second design principle and [D017](decisions.md#d017), since nothing in the plan is a script any more. Not changed here.

**Next:** step 10, assets and hot reload.

## 27 One test program for four more crates

**31 December 2026 | branch `checks/gather-test-programs` | main at 427a05c**

**Question:** one test program took the gate on `eng-control` from 29 minutes to 10. What does it give the four crates that [D086](decisions.md#d086) left?

Ben did not ask for this in words that this record has. The session that prepared D086 wrote the task for a second session, and its words are quoted here.

| The first session asked | Outcome |
| --- | --- |
| "Do for `kernel/eng-brick` (5 test files, 1 subfolder), `engine/eng-gpu` (4), `engine/eng-platform` (4) and `bricks/render-retro` (4, 1 subfolder) what PR 73 did for `tools/eng-control`" | Recorded as [D089](decisions.md#d089). Each crate has `autotests = false`, one `[[test]]` and a `tests/all.rs` of `mod` lines. The manifests were changed first, and `checks/architecture.py` rejected all 17 test files until a program named them. |
| "Before changing each crate, record `cargo test --locked -p <crate> -- --list` and compare the test names after (with the file name as prefix): the same tests must run." | The lists are the same: 49, 37, 40 and 63 names. `eng-control` was listed too, as a control, and kept its 89. |
| "Watch for what one process changes: two files using the same temp file name, statics or environment variables shared between files, `#![cfg(...)]` at the top of a file, a `tests/<folder>/` that holds fixtures or helper modules [...], and GPU or window tests that must not run at once." | None of the first three is in these crates. `tests/fixtures/` of `eng-brick` holds two manifests that one file reads with `include_str!`, which does not care who builds it. `tests/stage/` of `render-retro` is a module that each of the four files named with `mod stage;`. Inside one program that line would look for `tests/deep/stage.rs`, so the program names the folder once and the files use `crate::stage`. The exemption from `dead_code` on that module then had no reason, and without it the compiler found a number in the stage's entity that no test read. The GPU tests make a session each and already ran side by side within a file. The gathered programs of `eng-gpu` and `render-retro` ran 60 times each, eight at once, without a failure. |
| "The windowed proof (`ENG_WINDOWED_PROOF=1`) and `ENG_GPU_ADAPTER` handling must behave as before." | Neither is in these files. The proof is a scenario of the testing suite that CI runs with `cargo run -p testing-suite`, and the tests that set `ENG_GPU_ADAPTER` are in `testing-suite/scenarios/tests/`. `tests/windowed.rs` of `eng-platform` gives `parse_adapter_override` its values directly and reads no setting. |
| "Measure before and after, alternating, on a quiet machine [...] Report the measured numbers and whether any mutant changed from caught to timeout" | The gate's command was run by hand in two copies of the tree, one at 009b906 and one with this change on top of it, on the four crates only. Main has since gone from 009b906 to 427a05c without changing a file of these crates. The command: `cargo mutants --no-config --in-diff <diff> --timeout-multiplier 3 --jobs 4 -p eng-brick -p eng-gpu -p eng-platform -p render-retro --output target/mutants -- --locked`, with `CARGO_PROFILE_TEST_DEBUG=none`. The script was not edited. A sample of every sixth mutant (`--shard 1/6 --sharding round-robin`, 124 mutants) of the lines changed since 24 December took 328, 264, 311 and 278 seconds in the order before, after, before, after. Then every mutant of the four crates, 877, with no diff: 24 minutes 19 seconds before and 17 minutes 45 seconds after. All six runs agreed with their pair on every mutant: 84 caught, 23 missed and 17 unviable in the sample, 601 caught, 143 missed and 133 unviable in the whole, and no timeout in any. No mutant changed from caught to timeout. The machine was not quiet: a music player used most of one core throughout. A restart then emptied the folder that held the results of these six runs, so on 1 January the whole run was repeated once on the branch as rebased, for its outcomes and not its time, on a busy machine: 601 caught, 143 missed, 133 unviable and no timeout again. |

**What the numbers say:** the gain is 15 percent on the sample and 27 percent on the whole, far from the three times of `eng-control`. The tests of one mutant take half the time or less in `eng-brick` (2.3 seconds, then 1.0), `eng-gpu` (5.5, then 2.8) and `eng-platform` (2.2, then 1.2). In `render-retro`, which has 380 of the 877 mutants and half of the sample, they take 4.9 seconds, then 4.4: its tests draw pictures for about four seconds, and the wait of three more programs was a small part of that.

**Not done:** one test program for `eng-core`, `eng-scene`, `eng-cli` and the testing suite's scenarios. The whole runs also showed 143 mutants of these four crates that no test notices, the same ones before and after: 45 in `eng-gpu/src/access.rs`, 38 in `eng-gpu/src/session.rs`, 39 in `eng-platform/src/windowed.rs`, which needs a window, and 21 elsewhere. The gate tries only the lines that a branch changes, so it had not shown them together. They are not looked into here.

## 28 Assets and hot reload (design)

**1 January 2027 | branch `design/10-assets` | main at c05619f**

**Question:** how does a game take its content from files, and change it while it
runs, when a brick remembers nothing and only an entity changes its values?

Step 10 is next in the build order ([section 26](#26-narrow-becomes-a-framework)).
The request for its blueprint is not quoted here, because Ben's words for it are
not in this record.

| What happened | Outcome |
| --- | --- |
| [LLD 10](../lld/10-assets.md), [LLD 10a](../lld/10a-asset-compilation.md) and [plan 10](../plans/10-assets.md) were drafted | They await Ben's approval. No code of the step exists. |
| `checks/vision review` read the first draft | No conflict, and one unsure: [D068](decisions.md#d068) at 0.74. It is part of [Q1](../lld/10-assets.md#open-decisions-for-ben). |
| `checks/vision compare` read two drafts for each of the two main choices | Neither chosen draft had a conflict. Both losing drafts had conflicts ([approaches](../lld/10-assets.md#approaches)). |
| An independent reviewer read the design and the plan | It found gaps in the design, and planned tests and file lists that could not work. Both documents were revised. |

**Open, for Ben:** Q1 to Q9 of [LLD 10](../lld/10-assets.md#open-decisions-for-ben).
They were answered the same day ([section 29](#29-assets-and-hot-reload-build)).

## 29 Assets and hot reload (build)

**1 January 2027 | branches `build/10-assets-pr1` to `build/10-assets-pr6` | main at c05619f**

**Question:** does an edited file show in a running game without a restart, and does a
recording still replay after the files changed?

| Ben asked or directed | Outcome |
| --- | --- |
| "I already told the tech architect about my decision and I confirmed it", asked about Q1 to Q9 | Option A of each: [D090](decisions.md#d090) to [D098](decisions.md#d098). |
| Told the team to proceed with the build. The exact words are not in this record | [D099](decisions.md#d099) approves the design and [plan 10](../plans/10-assets.md). |

Each part is a branch on top of the one before. None is merged.

| Part | Built |
| --- | --- |
| 1 | `assets.json`, project paths, PNG images and WAV sounds |
| 2 | glTF meshes, and one checked copy of all files with what uses what |
| 3 | The pack, scene fields that name an asset, `check` of assets, `asset list` and `asset pack` |
| 4 | `reload` and `reload --restart`, and the game [`gallery`](kernel.md#a-game-made-of-files) |
| 5 | `record` keeps the content a run used, and `replay` reads only that |
| 6 | The watcher, `play --watch` and these documents |

**Evidence:** a test for each line of the [proof](../lld/10-assets.md#proof) but the last is named
in [plan 10](../plans/10-assets.md#verification). `a_replaced_image_changes_the_picture` draws the
same tick unchanged after a reload, and the new image one tick later.
`a_replay_needs_no_project_files` deletes the project and replays. The kernel did not change.

The window was tried on a virtual Linux display. An edited image showed without a restart, a
broken one printed one JSON line and left the picture, and a moved hero in the scene restarted
the world.

**Break phase:** a fresh agent attacked the finished step with 81 tests, now in the
`break_*.rs` files. They cut PNG, WAV and glTF files and packs short, damage their bytes and put
hostile values in their fields. No damaged file of these kinds crashed a loader. Five other things
broke, and each was fixed:

| Found | Fixed |
| --- | --- |
| A scene file that appeared while the files were loading was never noticed, so an edit could be lost | The watcher starts from the names that the load saw |
| About 2,000 nested prefabs overflowed the stack and ended the process | More than 128 levels is `scene.invalid_format` |
| Two paths that differ only in letter case were accepted in Greek | One comparison of letter case for every alphabet, used for loose files and packs |
| A prefab named in the wrong case was reported as a duplicate path | It is `asset.missing_file` when only one file is there |
| A scene folder that a link also reaches was listed under the name of the link | Real folders are listed before links |

The review after it found that `play --watch --record` lost the run before an edited scene. Each
part is now saved under [its own name](kernel.md#a-game-made-of-files).

**Not done:** the last line of the proof, the same edit in a window on macOS. The tests also do
not try a mesh from a real modelling tool, a file system that ignores case, a replay on another
system or graphics driver, prefabs that multiply by nesting, or the memory that many IDs of one
large image take.

**Next:** Ben's review of the six parts, then step 11, gameplay bricks.
