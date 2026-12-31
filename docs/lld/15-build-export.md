# LLD 15: Build and export

**Outline.** Needs 02, 10. Generated Rust from Narrow bricks (13) joins as an input only if Narrow is ever built. `eng build` produces artifacts, not a deployment.

## Contract and flow

- Validate `game.toml`, resolve the exact brick set, generate the runner, include generated Rust for any Narrow bricks and pack referenced scenes and assets.
- Define target-specific toolchains, output layouts and diagnostics. Use native Windows, macOS and Linux CI runners; specify the web Wasm loader and WebGPU/WebGL2 support.
- Separate staging from finished output so a failed build cannot look successful. Keep signing, publication and store packaging out of scope.

## Target handoff

[LLD 15a](15a-build-orchestration.md) produces a staged runner and packed
data. The export layer defines each target's launch layout: Windows executable,
macOS app bundle, Linux executable or web loader and Wasm module, each with
its required data. Resolve assets relative to the package, not the build
machine's working directory. Smoke-test web output over HTTP, not `file://`.

## Proof

Build one sample for `windows`, `macos`, `linux` and `web`. Start each outside the source tree, load the first scene and exercise a recorded interaction. Verify no unselected brick, interpreter or development path is required.
