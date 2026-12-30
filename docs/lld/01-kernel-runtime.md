# LLD 01: Kernel runtime

**Headless implementation started at Ben's request, 2026-12-21.**
No implementation dependencies. First step of the
[MVP checklist](../TASKS.md). Ben approved standalone `bevy_ecs` on 2026-12-21.

## Outcome

`eng run --headless --frames 120` advances an empty world by exactly
two seconds of simulation time and exits. It needs no game folder, window,
GPU, input device, renderer, server or script runtime.

## Implementation boundary

- `eng-core` uses standalone `bevy_ecs` to store entities and run schedules. Marrow drives those schedules and owns the tick counter, event buffers and structured errors. No CLI parsing, stdout writes or game features.
- `eng-cli` parses the minimal `run` arguments, calls the runtime and serializes results. Step 03 moves command dispatch into `eng-control` without adding a second loop.
- Step 02 registers brick systems into the same slots used by runtime tests. The runtime has no knowledge of manifests, capabilities or controls.

Follow [LLD 00](00-architecture.md) and the [Rust rules](../rust-guardrails.md).
Use `bevy_ecs` with only the features needed for a single-threaded standard
library build. Keep the resolved version in the workspace lockfile. Use the
standard library for flags and tick arithmetic. Use `serde_json` in
the CLI for correct escaping and structured output, not in core. No extra
runtime, parser framework or game feature dependency.

| Module | Responsibility |
| --- | --- |
| `eng-core/src/lib.rs` | Export runtime contracts; keep the ECS adapter private ([LLD 01a](01a-ecs-adapter.md)). |
| `runtime.rs` | Builder, world ownership, lifecycle, checked tick arithmetic, stepping and reporting. |
| `schedule.rs` | Names, ordering rules and their errors. |
| `events.rs` | `Event`, `Reader` and `Writer`. |
| `ecs/adapter/entity.rs` | Kinds of entity, their reactions and `Me`. |
| `error.rs` | Diagnostic codes, payloads and source locations. |
| `eng-cli/src/main.rs` | Parse arguments, invoke core, serialize output and return process status. |

## Runtime state and operations

The **kernel** is the runtime, ECS, scheduler, events and errors
([D017](../wiki/decisions.md#d017)). This LLD covers their first version in
`eng-core`; importing bricks is step 02. The following contracts are the proposed first public surface.

| Owner | State or operation | Invariant |
| --- | --- | --- |
| Runtime builder | Register systems in named slots | Freeze order before startup. No brick resolver in core. |
| Runtime | One ECS world and its schedules per run | Two runs in the same process share no mutable state. |
| Simulation clock | Completed ticks and fixed rate | Tick zero precedes the first tick. No elapsed host time. |
| Event buffers | Sent and arrived lists per event type | Reading an event never consumes it for another reader. |
| Run report | Completed ticks | Count only successful steps. Never report a failed run as complete. |

`initialize()` creates the world and runs startup. `step()` advances
one tick. `run(n)` calls `step()` exactly n times unless it fails. A failed
runtime cannot resume; discard it rather than pretending to undo ECS writes.
Dropping a runtime releases its world, systems and buffers.

### Rust surface

Use distinct numeric types so a tick cannot silently become a frame
count. All bit patterns are valid, including zero. `RunReport` is a snapshot;
its `frames` field is cumulative, not the size of the last batch.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCount(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunReport {
    pub frames: FrameCount,
}
pub const TICKS_PER_SECOND: u32 = 60;
```

The builder starts empty and `initialize` consumes it.

```text
RuntimeBuilder::import(name, register)
Brick::startup(name, system) -> Recommended<'_>
Brick::prepare | simulate | react(name, system) -> Recommended<'_>
Brick::draw(name, reading_system) -> Recommended<'_>
Recommended::after(system)
RuntimeBuilder::entity(name, define)
Kind::uses(brick), at_start(values), create_on(event), on(event), every_tick(speak)
Me::id(), tick(), send(event), leave()
RuntimeBuilder::adjust(brick, system, change)
Registration::phase(phase), after(system), after_brick(brick), unordered()
RuntimeBuilder::initialize(self) -> Result<Runtime, RuntimeError>
Runtime::step() and Runtime::run(FrameCount) -> Result<RunReport, RuntimeError>
Runtime::draw() -> Result<(), RuntimeError>
```

A system is any function or closure returning `Result<(), SystemError>` whose
parameters are `Tick`, `Reader` or `Writer`. A draw system may only use `Tick`
and `Reader`. No system can reach an entity. An entity's reactions get its own
values, one event to read and `Me` ([D041](../wiki/decisions.md#d041)). See
[bricks and entities](../wiki/kernel.md#bricks-and-entities). Keep `World` and schedules private.
Do not ship a no-op renderer.

## Lifecycle

1. Validate the frame count as an unsigned 64-bit integer. Require `--frames` for this bounded run.
2. Construct a fresh world at tick zero. Run `Startup` once, even for zero frames.
3. Check `completed + requested` for overflow before starting a batch. For each requested frame, run one tick at 60 Hz. Systems see the proposed tick `completed + 1`. Derive time as the rational `ticks / 60` seconds, never by accumulating floating-point deltas.
4. In each tick, first deliver events. Then run `prepare`, `simulate` and `react` ([D021](../wiki/decisions.md#d021)). Then let every entity react to what arrived, remove those that left and create new ones ([D040](../wiki/decisions.md#d040)). Never draw from here: the host calls `draw` when it wants a picture.
5. Commit the counter only after all three phases and the entities succeed. Return the completed tick count. A step failure stops the run immediately; do not print a success record or retry a partially mutated world.

### Example trace

A test-only system increments a counter and emits its new value. A second
system records the current event batch. Neither system ships with the kernel.

| After | Counter | Events seen by reader | Pending |
| --- | --- | --- | --- |
| Startup | 0 | none | none |
| `step()` | 1 | none | 1 |
| `step()` | 2 | 1 | 2 |

Starting fresh with `run(2)` must produce that same trace. This tests event
visibility and stepping before any renderer, controls or replay files exist.

## Ordering and events

Systems run one at a time. Order comes only from `after` and `after_brick`,
never from registration. Two systems in a slot that send the same event must have an order; otherwise startup fails with
`ecs.ambiguous_order` naming both. Systems that share nothing run by
brick name, then system name ([D030](../wiki/decisions.md#d030)). The kernel checks for missing orders
before it applies that rule, so a name never hides one. No system reads wall time or global state.

On the first error, skip later systems and all entities, and stop. A new entity
takes part from the tick after its creation. One that left handles nothing more
and is gone before the next tick ([D027](../wiki/decisions.md#d027)).

Deliver startup events on tick 1; a drawing at tick 0 already shows them. An event sent in any phase reaches every
phase of the next tick, in the order sent ([D028](../wiki/decisions.md#d028)). All readers see
the same batch, which also includes host input queued for that tick. A draw
system reads what was sent during the latest tick, however often the host draws. It
does not see host input ([D080](../wiki/decisions.md#d080)).

Each event type has a list of sent and a list of arrived events. At tick start,
move sent to arrived and drop the batch before it. For a drawing the two lists change
places, and change back after it. Nothing is kept for drawing, so storage stays flat however the host draws. Sending never conflicts with reading;
two senders of one type need an order.

## Cost

Headless stepping never sleeps. No frame history or per-tick JSON formatting. Runtime storage scales with active world data,
registered systems and event high-water marks, not elapsed tick count.

## CLI and failure contract

Accept `eng run --headless --frames N`. Flags are order-independent;
reject duplicates, unknown flags, missing values, non-ASCII digits, signs and
overflow before startup. Zero frames runs startup only. Invalid argument
errors leave stdout empty. An I/O failure writing results is not success.

| Code | Behavior and hint |
| --- | --- |
| `run.invalid_frames` | Exit 2; identify the flag and required unsigned decimal range. |
| `run.invalid_args` | Exit 2; show the accepted invocation. |
| `runtime.tick_overflow` | Exit 1; reject the entire batch before mutation and suggest a smaller count. |
| `runtime.system_failed` | Exit 1; preserve the original system error code, message, hint and optional file/line alongside slot, system name and attempted tick. |
| `runtime.entity_failed` | Exit 1; the same details, naming the kind of entity instead of a system. |
| `runtime.failed` | Exit 1; reject further calls, including `run(0)`, after a system failure. Start a new runtime. |
| `run.output_failed` | Exit 1; report a failed output write on stderr if available. |

`SystemError` carries a stable code, message, corrective hint and optional
source location. `RuntimeError` is one shape for every failure, told apart by its code. Initialization failure returns no runtime.
Overflow is a preflight rejection, not a failed system. Unexpected panics
are engine defects; never catch one and continue the world.

Success: exit `0`, one JSON line on stdout. Example:

```json
{"frames":120}
```

Invalid arguments: exit `2`. Runtime failure: exit `1`. Diagnostics go to
stderr as JSON lines with a stable code, message, hint and file/line when known.

```json
{"code":"run.invalid_frames","message":"Invalid frame count: -1","hint":"Pass --frames with a non-negative integer."}
```

## Acceptance tests

| Case | Evidence |
| --- | --- |
| Zero, one and 120 frames | Startup once; exact counts per phase; no drawing. |
| Two identical runs | A test system records identical event order in fresh worlds. |
| One run vs. 120 single steps | Identical traces and final tick; no repeated startup. |
| Two event readers | Both see the same ordered events next tick, neither sees stale events afterward. |
| Missing, negative or overflowing frame count | Exit 2 with a parseable diagnostic before startup. |
| Failing test system | Exit 1, one failure diagnostic, no later systems or success output. |
| Two interleaved worlds | Each world keeps its own ticks and events in debug and release. |
| Registration and access | Compile-fail cases for swapped types, using a consumed builder and drawing with anything but a look. Valid adjacent cases compile. |
| Entity timeline | When a new entity first reacts, and that one that left never reacts again. |
| Separation | Compile-fail cases for a system that asks for an entity, a brick that defines one and a reaction that edits an event. |
| Several hits on one enemy | One death and one score, including a hit that lands as it dies. |
| Failed startup or tick | No later user callback; failed tick uncounted. A second step cannot resume a failed instance. |
| Near `u64::MAX` via private fixture | Oversized batch changes no state. A remaining valid step still succeeds. |
| CLI defaults and bad flags | Reject duplicates, missing values and unknown options. Verify escaped JSON and empty stdout on rejection. |

Test CLI error mapping with injected results, not a production flag that
forces failures. Exercise real process startup for success and parse errors.

## Implementation order after approval

1. Bootstrap the two packages, lockfile, workspace lints and [architecture checks](00-architecture.md). Verify a forbidden dependency fixture fails.
2. Implement the value types, clock and error model with reference tests.
3. Add builder ownership, schedules, event batches and the failure latch. Run trace, isolation and compile-fail cases.
4. Wire the bounded CLI and its process tests. Verify `cargo run -p eng-cli -- run --headless --frames 120` returns the documented report.
5. Run the [development gates](../rust-guardrails.md), record the headless baseline and report any unavailable checks. No platform or brick implementation in this step.
