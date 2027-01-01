# LLD 00: Engine architecture and dependency boundaries

**Approved by Ben on 24 December 2026** ([trace](../wiki/traceability.md#13-day-four-how-agents-build)). Steps 01 and 02 were built on it, and he confirmed the approval when accepting the review follow-up plan.
Its parts about Narrow changed on 31 December 2026, when Narrow became a framework ([D088](../wiki/decisions.md#d088)).
Applies across the [15 milestones](../TASKS.md).
This defines responsibilities, not a new workspace layout or a requirement
to create crates before they have callers.

## Where Narrow fits

Marrow runs registered systems; it does not compile them. Every brick is a
native Rust crate that Cargo and `rustc` build. Development and release run the
same compiled systems, with the same schedules and brick contracts.

```text
Brick on the engine's API ----+
                              +--> Cargo/rustc --> target runner + packed data
Brick written with Narrow ----+
```

Narrow is optional and last ([D087](../wiki/decisions.md#d087)). It is a
framework over the engine's public API, with the project's guidelines and
guardrails built in ([LLD 09](09-narrow-framework.md)). It has no source format,
interpreter or generated code, so it adds no second way to run a brick. A game
can use bricks written either way together, and the engine cannot tell them apart.

## Dependency rules

| Owner | May use | Must not depend on |
| --- | --- | --- |
| `eng-core` | Standalone `bevy_ecs` (only inside the private adapter, [LLD 01a](01a-ecs-adapter.md)), clock, event and diagnostic primitives | Other Marrow crates, game features, compilers, devices or CLI parsing |
| `eng-brick` | Core registration slots, manifests, typed controls and capability resolution | Concrete providers or a game-specific list of bricks |
| `eng-scene`, `eng-assets` | Reflected data, schemas and asset identities | Concrete gameplay types or a renderer implementation |
| `eng-gpu` | `wgpu` adapter/device custody, `GpuAccess` handoff, frame bookkeeping and readback ([D065](../wiki/decisions.md#d065)) | Kernel types, windowing, game rules or drawing passes |
| `eng-platform` | Host lifecycle, device and raw input interfaces | Action mapping, game rules or rendering passes |
| Narrow (`narrow-lang`), if it is built | The public API of `eng-core`, `eng-brick` and `eng-scene`, and its own lints and checks | Private parts of the engine, a concrete brick or a game. No Marrow crate depends on it |
| `eng-control` | Public engine operations and brick controls | CLI parsing or separate implementations per transport |
| Bricks | Their own events and controls, and platform access appropriate to their capability | Entities and their values, another brick or development tools |
| `eng-cli` and build tooling | Shared commands, project resolution, asset preparation and Cargo | A second scheduler, resolver or set of control handlers |

The runner is where concrete providers are selected and linked. It passes
registrations into the kernel, never the reverse. Only `eng-gpu` (custody and
frame bookkeeping) and renderer bricks (drawing calls) name `wgpu`
([LLD 06](06-platform.md), [D065](../wiki/decisions.md#d065)).

## What ships

Kernel membership does not imply inclusion in every binary. For example,
`eng-assets` can own both archive reading and packing without linking a packer
into a game. Separate build-only dependencies from runtime dependencies.
Prefer simple module boundaries; use features or separate tooling crates only
when needed to keep a dependency out of a target.

| Run | Includes | Excludes |
| --- | --- | --- |
| Empty headless run, LLD 01 | Minimal CLI, core and ECS | Compiler, window, GPU, game bricks |
| Exported game | Required kernel paths, resolved bricks, compiled systems and packed data | CLI, RPC/MCP server, compiler, lints, watchers, test harness and unselected bricks |

## Workspace and contracts

Start with a virtual Cargo workspace containing `kernel/eng-core` and
`tools/eng-cli` (binary `eng`). Use Rust 2024, resolver 3, a committed
lockfile and an exact stable toolchain with rustfmt and Clippy. Pin the
compatible Dylint toolchain separately. Record tested versions in the
workspace PR, not guessed versions in this design. No placeholder packages.

| Handoff | Producer -> consumer | Contract |
| --- | --- | --- |
| Execution | Shell or generated runner -> core | Construct a builder, register ordered callbacks, start one runtime, advance it explicitly. |
| Registration | Resolver -> builder | Validate the complete selection before startup. Core sees slots and systems, never manifest names as scheduling rules. |
| Interaction | CLI, JSON-RPC, MCP -> control handlers | Validate once, dispatch once. Return typed results or diagnostics. Transport code owns serialization. |
| Presentation | Simulation -> renderer | Read completed state. Keep device state outside simulation. No render request means no graphics initialization. |
| Build | Toolchain -> runner | Pass selected registrations and packed data, not a compiler or a development server. |

The CLI owns process lifetime and exit codes. The runtime owns one world;
bricks borrow only the data granted by their registration. A clean run must
not rely on a previous run's resources. `eng-core` does not call into the
shell. Source dependency direction and callback execution direction differ.

## Mechanical dependency checks

Use `cargo metadata --format-version 1 --locked` and its resolved package IDs.
For each supported target and feature profile, obtain the corresponding
target-filtered graph. Start at the selected package, not every workspace
member. Inspect edge kinds; exclude dev and host build edges from target
runtime reachability. Inspect host tools separately. Confirm the actual
runner build too: workspace feature unification can overstate its dependencies.

1. In step 01, allow `eng-cli -> eng-core` and no other direct local runtime
   edge. Reject the full `bevy` package anywhere in these runtime graphs,
   and reject `bevy_ecs` as a dependency of any package except `eng-core`.
   Check every member inherits workspace lint settings.
2. As packages land, declare their roles and allowed direct local edges in
   the owning LLD and check them in CI. Reject unknown local packages, reverse
   edges, direct imports of other brick implementations and indirect runtime
   paths into development-only tools. A renamed import must not bypass a rule.
3. Report the violating path, profile and replacement. Example:
   `architecture.forbidden_edge: eng-core -> render-retro; register the
   renderer in the runner through eng-brick instead`.
4. Test a valid minimal graph, a renamed forbidden edge, an indirect tool
   dependency and an allowed build-only dependency. A graph check cannot
   prove source-level API isolation; use visibility and scoped lints there.

Keep these checks in development tooling. Do not add a graph parser or a
lint framework to the game. Follow the [Rust rules](../rust-guardrails.md)
when a new dependency or API misuse is found.

## Verification

1. At LLD 01, inspect `cargo tree -p eng-core -e normal` and run the empty-world fixture without a display. A dependency on `eng-cli` or a brick fails review.
2. At LLD 02, substitute a fixture provider without changing the kernel. Reject duplicate providers before registration.
3. At LLD 13, if Narrow is built, compare one brick written with it and without it, using the same inputs. Check state, events and captures at the first differing tick.
4. At LLD 15, inspect the generated runner's normal dependency graph for each target, separately from host build dependencies. Inspect packaged files and start the artifact without a source tree or toolchain.

Record clean build time, dependency count and release binary size for the
first headless runner, with target, profile and toolchain. Compare like for
like when proposing new dependencies; set budgets only from measured data.
