# LLD 13: Narrow to Rust

**Outline.** Optional and last in the build order ([D087](../wiki/decisions.md#d087)): build only if the finished engine shows the need, after 09. Needs 09, 12. `narrow-lang` owns generation. Marrow supplies host bindings and equivalence fixtures.

## Contract and flow

- Lower the interpreter's typed IR into Rust events, systems, reactions and control handlers. Specify how value semantics, arithmetic and event order match development mode.
- Define stable generated names, source maps and runtime registration without a release interpreter.
- Separate user-facing front-end diagnostics from generator defects. Include source spans and the triggering fixture in generator failures.

## Compiler handoff

Input is the [checked IR](09-narrow-interpreter.md), schema identity and
source map. Reject incompatible versions before lowering. Output is Rust
source, a registration entry point and generated-to-original span mappings.
The generator does not invoke Cargo or choose which bricks ship; the
[build orchestrator](15a-build-orchestration.md) owns those decisions.
Generated systems use the same runtime operations as native bricks, not VM calls.

## Proof

Run the same tests in both modes with identical input and seed. Compare state, events and frames, reporting the first differing tick. Verify the release dependency tree excludes the interpreter.
