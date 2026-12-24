# Plan 02: Close the gaps in the kernel and the brick system

**Goal:** Make every stated rule fail a build, a lint or a start when it is broken, so agents need Ben less.

**Spec:** [LLD 02](../lld/02-brick-system.md) with [D047](../wiki/decisions.md#d047) onwards. Ben approved the scope in chat on 24 December 2026 after a review of the merged code. The [trace](../wiki/traceability.md#13-day-four-how-agents-build) has his words and the evidence.

**How:** Built in the main session with a failing test first. Four stacked PRs, each green on its own.

## Constraints for every task

- No new dependency in a shipped crate. `cargo-mutants` is a development tool only.
- Exactly one way to do each thing. Move callers and delete the old way in the same PR.
- `bash checks/verify.sh` before each commit.

## Review focus

- An event that carries something two holders can change, through any public API.
- A gate that passes because it did not look: a crate outside a lint's scope, a check that found no files.
- Drawing twice, never, or after a gap.
- An error that names neither the brick nor the event an agent has to fix.

## PR A: Guardrails by default

| Task | Proof that it works |
| --- | --- |
| Lints cover every crate except the host crates listed in `lints/src/lib.rs` | A fixture crate called `wind` with a static counter and a clock read is rejected; `eng_platform` passes |
| Clippy rejects `HashMap`, `HashSet` and `RandomState`; the kernel moves to `BTreeMap` and `BTreeSet` | A fixture that uses each one is rejected; `BTreeMap` passes |
| Release builds stop on overflow, checked by `architecture.py` | Removing the setting fails a test |
| A linked game can move to another thread | A test that needs `LinkedRuntime: Send` |
| Remove `CONTROL_INPUT` and `&'static str` fields. Text in an event is a `String` | The code is gone and controls still pass |
| Tests for the order of game input, controls and entity events, for a panic and for removed entities | Each fails when the behavior is broken by hand |
| `checks/mutants.sh` breaks the changed lines of a PR and fails if no test notices | A new untested function fails it; with a test it passes |
| CI runs once per PR with cached tools. The plan called for two parallel jobs; PR A shipped one `verify` job to keep the CI and local entry point the same. | Compare run times |

## PR B: Events and bricks

| Task | Interface | Proof |
| --- | --- | --- |
| An event holds only plain values | `eng_core::Value`, sealed: `bool`, `i64`, `u64`, `f32`, `String`, `Entity`. `event!(Hurt for enemy { enemy: Entity, left: i64 })` is the only way to define a game's own event; `publish!` does the same for a brick | Compile-fail examples: a lock in an event, a hand-written `impl Event` |
| A brick never receives an event it sends | `RuntimeBuilder::initialize` returns `brick.sends_to_itself` | One brick that does both is rejected; two bricks pass |
| Sending to a brick the game left out is an error | `entity.unknown_event` for an entity send and `input.unknown_event` for a host send. The same code appears on the top-level error and its cause; the cause carries the file and line of the send. | An entity and the host each send one |
| A brick cannot name another brick or move a startup system | Brick methods return `Recommended`, which has only `after`. `adjust` rejects a startup or draw system that changes phase with `schedule.fixed_phase` | Compile-fail example; a kernel test |

## PR C: Drawing shows the latest tick

`Reader` in a draw system reads the events of the current tick, however often the host draws. The store keeps one tick and the drawing bookkeeping goes away. Replaces that half of [D028](../wiki/decisions.md#d028).

Proof: two drawings of one tick match, a frame does not depend on earlier drawings, and storage stays flat after a drawing.

## PR D: A lean testing suite of real bricks

Every test brick gets a `brick.toml` and `publish!`, and scenarios start from a `game.toml` through `link`. Lists of targets and shots become fixed tables in their brick, so settings need no list type. Remove what the kernel tests already cover.

As built, all six scenarios pass, including the new redraw comparison. The
import-order scenario was removed because `link` normalizes brick order. The
suite grew but did not run slower in the PR comparison ([D052](../wiki/decisions.md#d052)).
