# LLD 15a: Compilation and dependency orchestration

**Draft within [LLD 15](15-build-export.md).** One build operation backs
the CLI and live command adapters. It coordinates compilers, not simulation.

## Build plan

1. Read the target and project. Use the LLD 02 resolver once to pin the
   selected providers, versions, registration order and effective config.
   Reject unsupported targets and conflicting providers before code generation.
2. Derive schemas from that selection. Validate scenes and check Narrow
   modules against those schemas. Skip Narrow entirely for native-only games.
3. Generate Rust from checked IR via [LLD 13](13-narrow-rust.md). Prepare
   assets via [LLD 10a](10a-asset-compilation.md). Both use the same project
   snapshot. Neither writes into the game's source tree.
4. Generate a staged runner whose dependencies match the resolved set.
   Register native and generated systems in the resolved order. Invoke Cargo
   for the requested target; Cargo drives `rustc` and linking.
5. Assemble the target files and archive. Check runtime dependencies against
   [LLD 00](00-architecture.md), then expose the completed output directory.
   No signing, deployment or publication.

## Failure contract and proof

Return the failed stage, target, stable diagnostic code, source location when
available and corrective hint. Preserve generated-code diagnostics separately
from user source errors. Never package a partial build.

Build a native-only fixture without Narrow installed, then one with a Narrow
brick. Compare registration order to the build plan. Force a missing asset
and a compile failure independently; the previous output must still launch.
