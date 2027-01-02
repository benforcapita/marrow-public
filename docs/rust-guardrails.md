# Rust development and failure prevention

**Rule:** Every failed compile, lint, test, build or agent workflow is evidence.
Determine what allowed the mistake and whether the existing check caught it
early enough. The goal is to prevent the same **cause** from escaping again,
not to make every intermediate edit compile or generate one lint per diagnostic.

Run `bash checks/bootstrap.sh` once per checkout or worktree and `bash checks/verify.sh` for the
current gates. These cover workspace formatting, Clippy, resolved host
dependencies, lint inheritance, Dylint fixtures and Rust tests. The first
custom rule, `marrow_simulation_wall_clock`, covers direct `Instant` and
`SystemTime` reads, including aliases. The clock and hidden-memory rules cover
workspace crates by default except the host crates `eng` and `eng_platform`.
New workspace bricks need no scope entry. These rules cannot inspect third-party
internals. Runtime, sample and export checks are requirements for their
respective steps.

`marrow_hidden_memory` rejects statics that can hold state in the same crates:
atomics, locks, lazy values, `static mut` and `thread_local!`. Together with the
`Copy` bound on systems and reactions it keeps all state in entities
([D042](wiki/decisions.md#d042)). It cannot see state that code deliberately leaks and
passes in by reference, as the test log does.

`marrow_handwritten_event` rejects impls of the sealed event traits outside the
kernel's macros, in host crates too. The project lints, `unsafe_code` and
`clippy::disallowed_types` are `forbid`, so source cannot allow them, and the
project lints also report inside macros from other crates ([D053](wiki/decisions.md#d053)).

`marrow_untyped_error` rejects a public signature that returns `String` or
`&str` as its error, outside the testing suite. `marrow_vague_failure` rejects
`assert!(result.is_err())`, `assert!(result.err().is_some())` and
`assert!(matches!(result, Err(_)))`, which pass on any mistake, and the same said
through success, such as `!result.is_ok()` and `result.ok().is_none()`.
`marrow_lost_cause` rejects a `map_err` that ignores its error, under a name or
not, unless the error says nothing: a poisoned lock, a closed channel, a panic
or a failed downcast. The last two apply in every crate, tests included. The first
sees the written type, not one behind an alias.

The architecture check restricts direct `bevy_ecs` edges to `eng-core`, and
restricts direct `wgpu` (and `wgpu-*`) edges to `eng-gpu` and renderer bricks,
enforcing exact `=X.Y.Z` pins with `default-features = false` for every
dependency in the workspace `Cargo.toml`, and that members inherit them instead of naming a version. Only
`serde`, `serde_json` and `toml` keep a range ([LLD 06](lld/06-platform.md), [D065](wiki/decisions.md#d065)).
On Linux hosts without a hardware GPU, headless GPU tests require Mesa's
software Vulkan driver (`mesa-vulkan-drivers` and `libvulkan1`, with
`VK_DRIVER_FILES` pointing at the lavapipe ICD manifest when needed); CI
installs and configures it automatically, and `checks/bootstrap.sh` warns when
no Vulkan ICD manifest is present. The windowed lifecycle proof is gated by
`ENG_WINDOWED_PROOF=1` (unset or `0` skips cleanly) and runs on Linux CI under
`xvfb-run` (requiring `xvfb` and `libxkbcommon-x11-0` for winit's X11 backend)
with both `ENG_GPU_ADAPTER=software` and `ENG_GPU_ADAPTER=none`.
The pinned lint toolchain runs Cargo's `-Zpublic-dependency` check with
`exported_private_dependencies` denied in `eng-core`. If a Bevy type leaks,
wrap it inside `ecs::adapter` and expose only a Marrow type. Stable builds
do not require this nightly flag.

`checks/mutants.sh` is the mutation gate: it breaks every changed line in a copy
of the tree, after the unbroken tests pass, and fails when no test notices.
The words of its command are fixed, and `checks/consistency.py` and
`checks/test_mutants.py` refuse any other: `--in-place`, `--baseline` and
`--iterate` would make it faster by making it believe more, and a shard, a list
or a settings file would let it pass after trying fewer mutants. It writes the
diff itself, without colours or other personal git settings. It tries four
mutants at once, each in its own copy, so a test names its temporary files with
`std::process::id()`. A crate may gather its test files into one program,
`tests/all.rs`, as `eng-control`, `eng-brick`, `eng-gpu`, `eng-platform` and
`render-retro` do, since each mutant starts every test program again;
`checks/architecture.py` rejects a file that the program does not name. What
several test files share is a folder that the program names once, as
`render-retro` does with `mod stage;` ([D089](wiki/decisions.md#d089)). After a
run that missed mutants, `bash checks/mutants.sh --missed`
starts from the same commit and tries only what that run did not catch and what
was edited since; it believes the last run, so finish with a run without it.
Before you commit a task, `bash checks/mutants.sh HEAD` tries only what the
task changed. Tests play the tick loop up to a million times and the gate plays
them again for each mutant, so development builds compile `bevy_ecs` and
`eng-core` with `opt-level = 2`, and the architecture check rejects a manifest
without it, or one that turns off debug assertions or overflow checks
([D086](wiki/decisions.md#d086)).

## When a failure happens

1. **Reproduce.** Keep the smallest failing command, relevant target/features,
   diagnostic code and input. Start with the first causal error, not cascading
   diagnostics. Preserve the first failure even if a retry passes.
2. **Classify.** Is this an ordinary rejected edit, an API that invites misuse,
   a valid program with wrong behavior, a missing build configuration, or a
   broken environment? Group by violated invariant, not compiler error number.
3. **Find the earliest reliable boundary.** If an existing gate already rejects
   the mistake in the normal edit loop, fix the caller and rerun it. No duplicate
   lint or incident file for a typo. If only CI caught it, check why the local
   command missed it. If valid code violated a contract, add protection now.
4. **Close the gap.** Prefer changing the API, then encoding the invariant in
   a type, then a built-in lint or a project lint. For behavioral, dependency
   or environment failures use the appropriate executable check below. On the
   second occurrence of the same misuse, strengthen the boundary even if
   rustc caught both attempts. A comment or a reminder is not a fix.
5. **Prove it.** Show that the old misuse fails for the intended reason and a
   legitimate neighbor passes. For behavior, show a failing regression on
   the old implementation and a passing result on the fix. Do not restore old
   code over someone else's changes to obtain evidence. Rerun the original
   command, then the required gates. A missing tool is a blocker, not a pass.
6. **Keep the evidence with the fix.** For a new gap or repeated misuse, include
   the short record below in the PR. Store the durable example next to its
   test or lint. Search existing fixtures and prior fixes before creating a
   rule. If no reliable check is possible yet, name the uncovered case and
   follow-up explicitly; do not mark the prevention work complete.

```text
Invariant / root cause:
Reproducer and first failing diagnostic:
Existing gate and why it missed or discouraged the correct use:
Change and permanent check (path or test name):
Bad case rejected / good case accepted / commands run:
Remaining gap, if any:
```

## Choose the right protection

| Example failure | Prevention | Evidence |
| --- | --- | --- |
| Misspelled method (`E0599`) | Existing `cargo check`; correct the call | Original target compiles. No new rule. |
| Repeated borrow errors when registering systems after startup | Consume the builder on startup; registration exists only on the builder | A valid startup compiles; post-start registration fails for the expected reason. |
| Tick and frame count silently swapped | Named fields and distinct `Tick` and `FrameCount` types | Assigning the wrong type fails type checking. |
| A system reads wall time | Expose simulation ticks. Reject calls to resolved wall-clock APIs in simulation code, not host pacing | Aliased calls fail; simulation clock and platform pacing pass. |
| Correctly typed code delivers an event twice | Two-reader, two-tick regression test | Both readers see the batch once; the next batch is empty. |
| A brick reaches into an entity | Bricks get a `Brick` with no way to an entity; systems accept only `Tick`, `Reader` and `Writer` | Asking for an entity's values or defining one from a brick fails to compile; sending an event passes. |
| A brick remembers something between ticks | Systems and reactions must be `Copy`, and a lint rejects statics that hold state | A captured counter fails to compile and a static one fails the lint; fixed `Copy` constants pass. |
| A brick reads content for an entity: a game calls its public function and gets a value back | `entity_content_reads` in `checks/consistency.py`: in `src/lib.rs`, a brick that depends on `eng-assets` has no `pub mod`, `pub use` or `pub trait`, and each `pub fn` returns `NativeBrick` | `test_a_brick_cannot_read_content_for_an_entity` rejects eight ways out; `render-retro` passes. Not seen: a method written in a private module on a public type, an impl of another crate's trait, a public constant that holds a function, a macro, and a callback that the host passes to `brick`. |
| A brick imports another brick's internals | Remove that edge; check resolved Cargo package identities and declared interfaces | Renaming the forbidden dependency still fails; a shared contract passes. |
| Release includes a lint, check or build tool | Inspect target normal dependencies and packaged artifacts | Development may include it; a release fixture must not. |
| Code works locally but not on a supported target | Add the failing target/feature combination to the relevant CI job | Reproduce with the same lockfile, toolchain and flags. |
| A missing tool, stale fixture or flaky test blocks the loop | Check prerequisites, isolate inputs and record seed/order; fix the cause | Clean setup works; deliberately missing prerequisites produce a specific remedy. Never retry to green. |
| A waiting branch silently duplicates a decision number or log entry when main appends its own | Merge main into the branch and rerun `checks/verify.sh` before merging the PR; renumber any decision main took first | `test_wiki.py` rejects duplicate decision IDs on the merged tree. |
| A gate is so slow that it runs once, at the end of a step | Time one unit of its work before adding jobs. Remove what every unit waits for, and repeat only what failed while fixing | The same units as before, counted, in less time; the full gate still passes at the end. |
| A hint names a command that does not work where the hint is shown, such as `reload --restart` in a `play --watch` window, which no command can reach | The host that prints the error replaces the hint with an action its user has | `a_full_history_tells_the_window_to_close_and_play_again` rejects the session's hint in the window; `a_full_history_tells_a_session_to_record_and_reload_restart` keeps it for the CLI and JSON-RPC. |
| A PR merges while its checks are still running | Watch `gh pr checks` until every check passes before merging | The merge state is clean, not unstable, at merge time. |

## Mistakes that reviews kept finding

The reviews of PRs 10 to 52 found the same kinds of mistake more than once.
Each kind now fails a check, as far as a check can see it ([D067](wiki/decisions.md#d067)).

| Kind of mistake | What rejects it now | What no check sees |
| --- | --- | --- |
| A test passes on broken code | `marrow_vague_failure`; `compile_fail` codes compared on the pinned nightly; `checks/mutants.sh` covers every product crate, and tries every mutant of the diff | A test that checks the wrong thing exactly, or a vague check spelled another way, such as `if let Err(_)` or `let failed = result.is_err()`. `mutants.sh` runs by hand, and window code needs a display |
| Documents and code disagree | `checks/consistency.py`: every error code, flag, `ENG_*` variable and command is in an LLD, and the files of ticked plan steps and finished tasks exist | Whether a sentence is true, or a manual step was really done. A plan whose steps were never ticked. A code that the documents list and nothing sends, since a design may come first |
| An error loses its cause, code or file | `clippy::map_err_ignore`, `marrow_lost_cause`, `marrow_untyped_error` | `let _ = result`, which is legitimate when a client is already gone. `.ok()`, `.or(...)` and a closure that uses the cause without putting it in the new error |
| A lost GPU device or surface panics inside `wgpu` | `clippy.toml` bans `poll`, `configure`, `get_current_texture` and `request_device` outside one guarded caller each in `eng-gpu`; `checks/consistency.py` lists who may silence the ban | A `wgpu` call that starts to panic in a new version. Read its notes on an upgrade |
| Bad input is accepted or altered | `clippy.toml` bans `to_string_lossy`; tests cover repeated keys, `null`, unknown fields and file names | A new input format. It needs its own malformed cases. `display().to_string()` and `String::from_utf8_lossy` lose the same bytes, and are fine only in a message |
| One setting is read in several places | `clippy.toml` bans `env::var`, `vars` and their `_os` forms outside the function that owns the setting | A setting read by a dependency |
| A dependency is not pinned | `checks/architecture.py`: every dependency is pinned in the root `Cargo.toml` and inherited, a new one included, and nobody turns its default features back on | The three ranges, which `Cargo.lock` pins, and what a dependency itself depends on. A named feature of a dependency that includes its defaults |
| A shell script treats a name as a pattern or splits it | `checks/consistency.py` rejects an unquoted list, `grep` on a variable without `-F`, and `ls` as a test | Other quoting mistakes, and a command written inside quotes, as for `bash -c`. `test_process.py` runs `sync.sh` on hostile names |
| An approval has no source, or code comes before it | `checks/consistency.py`: quoted words or a linked record, and no planned file while its LLD says the plan awaits approval | Whether the quote is real, or belongs to that approval. Six older records whose words were not kept, listed in the script. An approval mentioned elsewhere than in a Source, an LLD or a plan |
| A design works against the vision, such as a brick that asks entities to show themselves | `checks/consistency.py`: every LLD answers each rule of the [vision check](../AGENTS.md#vision-check) with a link, and a brick that draws sends no events ([D070](wiki/decisions.md#d070)). `checks/vision review`: an independent model looks for a broken rule, and a design without a current review fails ([D072](wiki/decisions.md#d072)) | A mistake that no question names, or that the model misses. A saved result that somebody edits by hand. Designs from before the rule |
| A document links what outsiders cannot open | `checks/consistency.py` rejects links to the owner's other repositories and into gitignored folders; `test_wiki` checks every relative link and heading ([D078](wiki/decisions.md#d078)) | A dead link on another site, a private repository of someone else, or a `marrow-public` commit that does not exist or belongs to another PR. Only Markdown is read, without its code blocks, so not a Rust comment or a `Cargo.toml` |
| An interrupted write leaves half a result, a scene rule is missed, work is reported that was not done | The regression test written with each fix | The next one of its kind. Add the case to that test file |

A banned call is allowed only in the function that owns it, marked
`#[expect(clippy::disallowed_methods, reason = "...")]`. A second one belongs in
that function, not under a second `#[expect]`: `checks/consistency.py` rejects an
exemption in any function that its `SANCTIONED` list does not name.

## Rust rules and enforcement

| Boundary | Rule | First enforcement |
| --- | --- | --- |
| Public API | Hide mutable internals. Validate untrusted values once. Use distinct types for interchangeable primitives and enums for exclusive states. | Visibility, constructors, exhaustive matches and compile-fail examples paired with valid examples. |
| Ownership | Borrow for the required scope. Do not add cloning, leaks, global state, locks or `unsafe` just to satisfy the borrow checker. | Narrow the API first. Require an invariant, safety explanation and coverage for any necessary unsafe code. |
| Errors | Return typed errors for recoverable failures. Handle every `Result`. Do not panic on malformed projects, scripts, assets or CLI input. | Deny `unused_must_use`; apply Clippy `unwrap_used`, `expect_used` and `panic` to production paths. Test invalid inputs and diagnostics separately. |
| Determinism | Random numbers come only from a seed. No host time, OS randomness or order-sensitive traversal of unordered data in simulation. | Restricted context, scoped API checks and replay tests with different insertion orders. A lint cannot prove determinism. |
| Dependencies | Kernel code never imports concrete bricks. No full Bevy. Keep development tools out of runtime graphs. | [Architecture checks](lld/00-architecture.md) on resolved dependencies, not text searches. |
| Diagnostics | Engine failures carry a stable code, message, corrective hint and location when available. | Parse real process output, verify exit status and assert no success payload on failure. |
| TCP sessions | Refuse a rival with `session.busy` while the active socket is open, even when idle. After disconnect, accept the next client immediately and keep acknowledged controls queued. A client disconnects by shutting its connection down. Closing the socket is not enough, because a process that is being spawned holds a copy of it until it starts its program. | `clippy.toml` bans `TcpStream::connect` outside `eng_control::jsonrpc::Connection::open`, whose drop shuts the connection down. [JSON-RPC tests](../tools/eng-control/tests/jsonrpc.rs) cover back-to-back requests on separate sockets without delays or retries, a copy of a socket that outlives its client, an idle client and queued controls. The [CLI test](../tools/eng-cli/tests/cli.rs) checks that a rival sending a large request receives `session.busy`. |
| Exceptions | No crate-wide lint silencing, disabled CI jobs, deleted assertions or unreviewed golden updates to make a check pass. | Use the smallest justified `#[expect(..., reason = "...")]` where supported. Deny unfulfilled expectations. Never suppress a mandatory invariant. |

Use workspace lint settings inherited by every member. Test-only ergonomics
belong in test targets, not an exemption covering the library. Keep warnings
fatal in CI. A compiler diagnostic, a lint diagnostic and an engine JSON error
have different consumers; do not wrap rustc errors as engine bugs.

## Project lint contract

- Try rustc, Clippy and its configuration before Dylint. Use Dylint for a
  Marrow-specific restriction that needs semantic context. Keep lint crates
  and their pinned compatible compiler toolchain out of shipped dependencies.
- Give each rule a stable name, scope, rejected construct and safe alternative.
  Resolve symbols, not spelling. Test aliases, re-exports, allowed contexts and
  the nearest valid usage. State any limits such as calls hidden in dependencies.
- Every diagnostic points to the offending span and names the replacement and
  its location. Example: `marrow::simulation_wall_clock: use
  the Tick parameter from eng-core; host pacing belongs in eng-platform`.
- Run positive and negative fixtures separately from production builds. Assert
  the expected rule ID and span, not just a nonzero exit. A missing plugin,
  unrelated syntax error or no discovered fixtures must fail the harness.
- If a rule fires repeatedly, reconsider the API, or note it for the [Narrow framework](lld/09-narrow-framework.md).
  Retire a redundant lint only after equivalent coverage passes.

## Development loop

Guardrails are part of every change, not a separate setup milestone.
Before implementation, name the invariant and its existing check. When
changing agent instructions or tooling, follow the instructions from a fresh
shell, compare them with CI and correct any mismatch in the same change.
Keep shared policy in [AGENTS.md](../AGENTS.md) and link to it from other
agent instructions. Don't replace an executable check with a written rule.
Follow the [decision workflow](wiki/contributing.md#record-every-decision).
The wiki checks validate record structure and local links, not whether the
author remembered to record a new decision.

At workspace bootstrap, verify `rustc -Vv`, `cargo -V`, `cargo fmt --version`,
`cargo clippy --version` and `cargo dylint --version` in the same shell CI
or the agent will use. Distinguish a missing executable on `PATH` from an
absent toolchain. Use a writable build directory for compile fixtures:
rustc may create metadata beside its output, so do not target `/dev/null`.

During an edit, start with `cargo check -p <package> --all-targets` and the
smallest relevant test or lint. For changes to public contracts check consumers
with `cargo check --workspace --all-targets`. Exercise supported feature sets
separately when they are mutually exclusive.

Before committing, run `bash checks/verify.sh`. Before a PR, run the
[definition of done](../AGENTS.md#definition-of-done)
locally and in CI. Include workspace members, doctests, lint fixtures and
affected target checks. A green `cargo check` does not test linking, runtime
behavior or release packaging. Report unavailable commands explicitly.
