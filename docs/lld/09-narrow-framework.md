# LLD 09: Narrow framework

**Outline.** Optional and last in the build order ([D087](../wiki/decisions.md#d087)): build only if the finished engine shows the need. Needs 02, 03, 05. `narrow-lang` owns the framework. Marrow owns the engine API below it.

Narrow is a framework, not a language ([D088](../wiki/decisions.md#d088)). Whoever
builds with it writes plain Rust and does not have to remember the project's
rules, because the framework holds them as code. It has no syntax, parser,
interpreter or code generator.

## Contract and flow

- Start from the rules that already exist: the [rules for brick code](../../AGENTS.md#rules-for-brick-code), the Dylint lints, the calls banned in `clippy.toml`, the architecture and consistency checks, and the table of past failures in the [Rust rules](../rust-guardrails.md). List each one with the form it has today and the form it gets in Narrow. A rule that nothing can enforce stays in the list as a gap.
- Give each rule the strongest form that works: an API that makes the mistake impossible, then a type, then a lint. This is the order of the [guardrails](../../AGENTS.md#guardrails-not-reviews), not a new one.
- Offer one supported way to write a brick, an entity, an event, a control and a scene kind, on the public API of the engine. A misuse of the engine's API is closed in the engine first, for every brick. Narrow wraps only a call that the engine cannot close: it is allowed inside the framework, behind a safe function, and a lint rejects it everywhere else in a project that uses Narrow.
- A brick written with Narrow is an ordinary brick crate with an ordinary `brick.toml`. It uses the same runtime operations, and a game can mix it with other bricks. No Marrow crate depends on Narrow, and Narrow needs no change in the kernel.
- Every message names the correct replacement and where it lives.

## To decide in the full design

- Which rules are for every game, and which are only for this repository. The second kind stays here.
- What Narrow may hide and what it must show, so that an agent still sees what its brick sends and reads.
- What of Narrow is in a release binary, why each dependency is needed, and how a brick in the library names the version of Narrow it was built with.

## Proof

Each rule in the list has a rejected and an accepted example. The rejected one fails to compile or fails a lint, for the expected reason and with the replacement in its message. A brick written with Narrow runs in a game beside one written without it.
