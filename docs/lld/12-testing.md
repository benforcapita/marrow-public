# LLD 12: Testing harness

**Outline.** Needs 03, 07, 08, 09. `eng test` runs isolated, repeatable sample and brick tests.

## Contract and flow

- Define test discovery, fixture scene, seed, recorded inputs, tick budget, assertions and capture points. Start each case from fresh state.
- Specify exact state comparison and golden-image tolerance, dimensions, color space and adapter metadata. Distinguish unavailable rendering from a passing image check.
- Report test name, tick, expected/actual values and diff paths as JSON lines. Separate baseline updates from normal test runs.

## Proof

Run a passing fixture, a failing state assertion and a one-pixel mismatch on either side of the tolerance. Repeat in a different case order and compare results. Failures must return a nonzero exit.
