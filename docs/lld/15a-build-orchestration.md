# LLD 15a: Compilation and dependency orchestration

**Draft within [LLD 15](15-build-export.md).** One build operation backs
the CLI and live command adapters. It coordinates compilers, not simulation.

## Build plan

1. Read the target and project. Use the LLD 02 resolver once to pin the
   selected providers, versions and registration order.
   Reject unsupported targets and conflicting providers before code generation.
2. Derive schemas from that selection. Validate scenes against those schemas.
3. Prepare assets via [LLD 10a](10a-asset-compilation.md), from the same project
   snapshot. Never write into the game's source tree. Bricks written with Narrow
   need no step here: they are Rust crates like any other ([D088](../wiki/decisions.md#d088)).
4. Generate a staged runner whose dependencies match the resolved set.
   Register systems in the resolved order. Invoke Cargo
   for the requested target; Cargo drives `rustc` and linking.
5. Assemble the target files and archive. Check runtime dependencies against
   [LLD 00](00-architecture.md), then expose the completed output directory.
   No signing, deployment or publication.

## Failure contract and proof

Return the failed stage, target, stable diagnostic code, source location when
available and corrective hint. Preserve generated-code diagnostics separately
from user source errors. Never package a partial build.

Build a fixture and compare registration order to the build plan. Force a missing asset
and a compile failure independently; the previous output must still launch.
