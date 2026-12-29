# LLD 01a: ECS adapter layer

**Decision: Ben approved Option B on 2026-12-21.** Wrap the boundaries
bricks use. Bricks work only through events, so queries, components and spawning
are gone from the public API ([D041](../wiki/decisions.md#d041)). Bevy stores entities and runs
schedules behind it.
Part of step 01 ([Kernel runtime](01-kernel-runtime.md)) and needed before
step 02 ([Brick system](02-brick-system.md)). Follows
[LLD 00](00-architecture.md) and the [Rust rules](../rust-guardrails.md).

## Outcome

Bricks, generated Narrow code, `eng-control` and tests compile against
Marrow's own ECS API in `eng-core` and nothing else. Exactly one private
module inside `eng-core` imports `bevy_ecs`. Upgrading `bevy_ecs` changes that
module and its tests, and no brick.

## Why

Bevy's API changes between releases. If bricks used `bevy_ecs` directly, every
upgrade would break every brick, and agents would have to learn a moving API.
With one adapter, an upgrade is one focused change, and agents learn one small,
steady Marrow API.

## Boundary

| Part | Visibility | May use `bevy_ecs` |
| --- | --- | --- |
| `eng-core::ecs` (Marrow ECS API) | Public | No. No Bevy type appears in any public signature. |
| `eng-core::ecs::adapter` | `pub(crate)` | Yes. The only module that does. |
| `eng-core` runtime (`runtime.rs`, `schedule.rs`) | Private | Only through the adapter. |
| Every other crate, native bricks and generated code | n/a | No. Depending on `bevy_ecs` directly is a forbidden edge. |

## Public surface

Marrow owns all public types. No brick can query, look up, create or remove an
entity. Storage and system execution are left to Bevy.

| Concern | Marrow API (shape, not final names) | Adapter maps to |
| --- | --- | --- |
| Entities | `Entity`, an opaque ID. It says who an event is for and opens nothing | Bevy `Entity` |
| Creating and removing | `Kind::at_start`, `Kind::create_on` and `Me::leave`. Only the runtime acts on them, after the bricks have run | World operations between ticks, never raw Bevy `Commands` |
| An entity's values | Any Rust type, one per kind of entity | One private Bevy component |
| System registration | `register(slot, name, system)` with ordering by brick and system name | One schedule per slot: the declared order, then names (LLD 01) |
| Events | Marrow's own double-buffered events from LLD 01 | Not Bevy events; a private typed store |
| Reactions | `Kind::on(event)`, with the entity's own values, the event and `Me` | A private lookup of that one entity |
| Speaking | `Kind::every_tick`, after all reactions, with the entity's own values to read but not change, and `Me` ([D073](../wiki/decisions.md#d073)) | The same lookup, handed on as a shared reference |

## Adapter depth

| Option | Gain | Cost |
| --- | --- | --- |
| A: re-export and rename | Least code | Bevy types and breaking changes reach bricks |
| **B: wrap the boundaries (selected)** | Marrow owns the API; queries stay familiar | Backend changes may require adapter work |
| C: independent query model | Full control of query semantics | Duplicates more of the backend |

The kernel offers bricks no resource store. All state is in entities
([D042](../wiki/decisions.md#d042)), and nothing beyond them is a kernel concern
([D017](../wiki/decisions.md#d017)).

Native bricks and generated Narrow systems get events and the tick, never an
entity, a raw world or an escape hatch through a public alias. A reaction gets
only its own entity's values.

## Version pinning and upgrades

- Declare `bevy_ecs` once, in the workspace, with an exact version requirement
  (`=X.Y.Z`) and default features off, plus only the features LLD 01 needs.
  The lockfile is committed.
- An upgrade is one PR that changes the version, the adapter and adapter tests
  only. It runs the full definition of done, including replay and golden-frame
  checks. It may not change a brick.
- If an upgrade cannot keep the Marrow API unchanged, stop. Changing the public
  API is a separate, versioned decision for Ben, recorded in that PR.

## Determinism

- MVP schedules run single-threaded. Order comes only from what bricks and the
  game declare (LLD 01), never from registration. Systems that share nothing
  need no order and run by name ([D030](../wiki/decisions.md#d030)).
- Building a schedule with an unresolved ordering ambiguity is an error
  (`ecs.ambiguous_order`), not a warning.
- Marrow owns time. The adapter exposes no Bevy wall-clock time and no
  parallel command APIs.
- Entities act by kind name, then by reaction as listed, then by event as sent,
  then by entity as created, never in storage order.
- Parallel execution is a later change. It may only run systems with no
  conflicting access, and must pass the same replay checks.

## Failure cases

| Failure | Detected by | Diagnostic and fix |
| --- | --- | --- |
| A crate other than `eng-core` depends on `bevy_ecs` | Architecture check on resolved dependencies | `architecture.forbidden_edge`: use the Marrow ECS API from `eng-core` |
| A Bevy type in an `eng-core` public signature | Lint or a public-API check (chosen in implementation) | Wrap the type in the adapter and expose a Marrow type |
| Two systems in one slot without an order | Schedule build | `ecs.ambiguous_order`: name the two systems and the missing `after` |
| An upgrade changes behaviour | Replay and golden-frame tests | Fix the adapter; bricks stay unchanged |

## Tests

- A fixture brick that uses only the Marrow API compiles; one that imports
  `bevy_ecs` is rejected by the architecture check.
- Each adapter mapping has unit tests, so an upgrade shows exactly what broke.
- The 120-tick run from LLD 01 produces the same trace twice.
- The same run with Bevy's schedule randomization turned on in tests still
  produces the same trace, which shows that no hidden ordering is relied on.
- An ambiguous-order fixture fails with `ecs.ambiguous_order`.

## Exit check

`checks/verify.sh` passes; resolving the workspace graph shows `eng-core` as
the only package that depends on `bevy_ecs`; and the 120-tick run's trace is
identical across two runs and the randomized-schedule run.
